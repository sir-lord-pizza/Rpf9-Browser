//! Turns the instructions of one function into code: runs them with names instead of values, and finds the loops and choices.
use crate::abc::{Abc, Instruction, Method, Name, instructions, name_text, quoted};
use crate::expr::*;
use crate::write::print;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

pub type Res<T> = Result<T, String>;

fn fail<T>(why: &str) -> Res<T> {
    Err(why.to_owned())
}

#[derive(Clone, Debug)]
enum End {
    Go(i64),
    If { test: E, yes: i64, no: i64 },
    Switch { e: E, targets: Vec<i64> },
    Stop,
}

struct Block {
    at: i64,
    code: Vec<Instruction>,
    stmts: Vec<Stmt>,
    end: End,
    out: Vec<E>,
    /// What it tests, to see that it is the same value that it leaves for the next one.
    tested: Option<E>,
}

fn binary(op: &str) -> Option<&'static str> {
    Some(match op {
        "add" | "add_i" => "+",
        "subtract" | "subtract_i" => "-",
        "multiply" | "multiply_i" => "*",
        "divide" => "/",
        "modulo" => "%",
        "lshift" => "<<",
        "rshift" => ">>",
        "urshift" => ">>>",
        "bitand" => "&",
        "bitor" => "|",
        "bitxor" => "^",
        "equals" => "==",
        "strictequals" => "===",
        "lessthan" => "<",
        "lessequals" => "<=",
        "greaterthan" => ">",
        "greaterequals" => ">=",
        "instanceof" => "instanceof",
        "istypelate" => "is",
        "astypelate" => "as",
        "in" => "in",
        _ => return None,
    })
}

/// The ones that are turned around jump when the comparison does not hold, which is not the same as the opposite one when a
/// value is not a number.
fn branch(op: &str) -> Option<(&'static str, bool)> {
    Some(match op {
        "ifnlt" => ("<", true),
        "ifnle" => ("<=", true),
        "ifngt" => (">", true),
        "ifnge" => (">=", true),
        "ifeq" => ("==", false),
        "ifne" => ("!=", false),
        "iflt" => ("<", false),
        "ifle" => ("<=", false),
        "ifgt" => (">", false),
        "ifge" => (">=", false),
        "ifstricteq" => ("===", false),
        "ifstrictne" => ("!==", false),
        _ => return None,
    })
}

fn native(op: &str) -> Option<&'static str> {
    Some(match op {
        "convert_i" | "coerce_i" => "int",
        "convert_u" | "coerce_u" => "uint",
        "convert_d" | "coerce_d" => "Number",
        "convert_s" | "coerce_s" => "String",
        "convert_b" | "coerce_b" => "Boolean",
        "convert_o" | "coerce_o" => "Object",
        _ => return None,
    })
}

pub fn is_native(ty: &str) -> bool {
    matches!(ty, "int" | "uint" | "Number" | "String" | "Boolean" | "Object")
}

pub struct Flow<'a> {
    abc: &'a Abc,
    pub temps: usize,
    pub used: BTreeSet<String>,
    blocks: HashMap<i64, Block>,
    order: Vec<i64>,
    rank: HashMap<i64, usize>,
    idom: HashMap<i64, i64>,
    kids: HashMap<i64, Vec<i64>>,
    before: HashMap<i64, Vec<i64>>,
    loops: Vec<(i64, Vec<i64>)>,
    exits: HashMap<i64, Vec<i64>>,
    moved: HashSet<i64>,
    /// Copies of a value. They are kept, so that no other value gets the same address.
    doubles: HashMap<*const Expr, E>,
}

/// What one block has on the stack while it runs.
struct Run {
    stack: Vec<E>,
    stmts: Vec<Stmt>,
}

impl Run {
    fn pop(&mut self) -> Res<E> {
        self.stack.pop().ok_or_else(|| "a value is missing".into())
    }

    fn take(&mut self, n: usize) -> Res<Vec<E>> {
        match self.stack.len().checked_sub(n) {
            Some(at) => Ok(self.stack.split_off(at)),
            None => fail("a value is missing"),
        }
    }
}

impl<'a> Flow<'a> {
    pub fn new(abc: &'a Abc) -> Flow<'a> {
        Flow { abc, temps: 0, used: BTreeSet::new(), blocks: HashMap::new(), order: Vec::new(), rank: HashMap::new(), idom: HashMap::new(), kids: HashMap::new(), before: HashMap::new(), loops: Vec::new(), exits: HashMap::new(), moved: HashSet::new(), doubles: HashMap::new() }
    }

    pub fn run(&mut self, method: &Method) -> Res<Vec<Stmt>> {
        let Some(body) = &method.body else { return Ok(Vec::new()) };
        if body.exceptions > 0 {
            return fail("it uses try and catch, which this page cannot turn into code yet");
        }
        self.split(instructions(&body.code).map_err(|e| e.to_string())?);
        self.sort()?;
        for at in self.order.clone() {
            self.execute(at)?;
        }
        self.join_tests()?;
        self.sort()?;
        self.dominators()?;
        self.tree(self.order[0], &[])
    }

    fn split(&mut self, all: Vec<Instruction>) {
        let mut starts = HashSet::from([0]);
        for i in &all {
            starts.extend(&i.targets);
            if !i.targets.is_empty() || i.op.starts_with("return") || i.op.starts_with("throw") {
                starts.insert(i.next);
            }
        }
        let mut now = 0;
        for i in all {
            if starts.contains(&i.at) {
                now = i.at;
                self.blocks.insert(now, Block { at: now, code: Vec::new(), stmts: Vec::new(), end: End::Go(i.next), out: Vec::new(), tested: None });
            }
            let Some(block) = self.blocks.get_mut(&now) else { continue };
            if let End::Go(to) = &mut block.end {
                *to = i.next;
            }
            match i.op {
                "jump" => block.end = End::Go(i.targets[0]),
                "lookupswitch" => block.end = End::Switch { e: yes(), targets: i.targets[1..].iter().chain(&i.targets[..1]).copied().collect() },
                _ if !i.targets.is_empty() => block.end = End::If { test: yes(), yes: i.targets[0], no: i.next },
                _ if i.op.starts_with("returnv") || i.op.starts_with("throw") => block.end = End::Stop,
                _ => {}
            }
            block.code.push(i);
        }
    }

    fn after(&self, at: i64) -> Vec<i64> {
        let mut out = Vec::new();
        let list = match &self.blocks[&at].end {
            End::Go(to) => vec![*to],
            End::If { yes, no, .. } => vec![*yes, *no],
            End::Switch { targets, .. } => targets.clone(),
            End::Stop => Vec::new(),
        };
        for t in list {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    fn sort(&mut self) -> Res<()> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut stack: Vec<(i64, std::vec::IntoIter<i64>)> = Vec::new();
        let mut enter = Some(0);
        loop {
            if let Some(at) = enter.take() {
                if !self.blocks.contains_key(&at) {
                    return fail("a jump goes to a place outside the code");
                }
                seen.insert(at);
                stack.push((at, self.after(at).into_iter()));
            }
            let Some((at, todo)) = stack.last_mut() else { break };
            match todo.next() {
                None => {
                    out.push(*at);
                    stack.pop();
                }
                Some(next) if !seen.contains(&next) => enter = Some(next),
                Some(_) => {}
            }
        }
        out.reverse();
        self.rank = out.iter().enumerate().map(|(i, at)| (*at, i)).collect();
        self.before = out.iter().map(|at| (*at, Vec::new())).collect();
        for at in &out {
            for t in self.after(*at) {
                self.before.entry(t).or_default().push(*at);
            }
        }
        self.order = out;
        Ok(())
    }

    fn stack_into(&mut self, at: i64) -> Res<Vec<E>> {
        let from = self.before[&at].clone();
        if from.is_empty() {
            return Ok(Vec::new());
        }
        let ready: Vec<i64> = from.iter().copied().filter(|p| self.rank[p] < self.rank[&at]).collect();
        let Some(one) = ready.first().map(|p| self.blocks[p].out.clone()) else { return fail("a loop starts in the middle of a calculation") };
        if ready.len() < from.len() && !one.is_empty() {
            return fail("a loop starts in the middle of a calculation");
        }
        if ready.iter().any(|p| self.blocks[p].out.len() != one.len()) {
            return fail("two paths leave a different number of values");
        }
        if from.len() == 1 {
            return Ok(one);
        }
        let mut out = Vec::new();
        for (i, first) in one.into_iter().enumerate() {
            if ready.iter().all(|p| Rc::ptr_eq(&self.blocks[p].out[i], &first)) {
                out.push(first);
                continue;
            }
            let temp = self.new_temp();
            for p in &ready {
                let Some(block) = self.blocks.get_mut(p) else { continue };
                let value = block.out[i].clone();
                block.stmts.push(Stmt::Set(temp.clone(), value.clone()));
                if let (End::If { test, .. }, Some(tested)) = (&mut block.end, &block.tested) {
                    if Rc::ptr_eq(tested, &value) {
                        *test = temp.clone();
                    }
                }
            }
            out.push(temp);
        }
        Ok(out)
    }

    fn new_temp(&mut self) -> E {
        self.temps += 1;
        Rc::new(Expr::Temp(self.temps - 1))
    }

    fn is_double(&self, e: &E) -> bool {
        self.doubles.contains_key(&Rc::as_ptr(e))
    }

    fn add_double(&mut self, e: &E) {
        self.doubles.insert(Rc::as_ptr(e), e.clone());
    }

    /// Values that wait on the stack get a name of their own, when something happens that they could notice.
    fn spill(&mut self, run: &mut Run, needs: &dyn Fn(&E) -> bool) {
        let Some(last) = run.stack.iter().rposition(needs) else { return };
        for i in 0..=last {
            let e = run.stack[i].clone();
            if matches!(*e, Expr::Temp(_)) || !(acts(&e) || needs(&e)) {
                continue;
            }
            let temp = self.new_temp();
            run.stmts.push(Stmt::Set(temp.clone(), e.clone()));
            for x in &mut run.stack[i..] {
                if Rc::ptr_eq(x, &e) {
                    *x = temp.clone();
                }
            }
        }
    }

    fn act(&mut self, run: &mut Run, s: Stmt) {
        self.spill(run, &|e| acts(e) || reads(e));
        run.stmts.push(s);
    }

    fn target(&mut self, run: &mut Run, name: &Name) -> Res<E> {
        let key = if name.runtime_name { Some(run.pop()?) } else { None };
        if name.runtime_ns && (15..=18).contains(&name.kind) {
            run.pop()?;
        }
        let o = run.pop()?;
        Ok(match key {
            Some(key) => Rc::new(Expr::At(o, key)),
            None => self.member(o, name),
        })
    }

    fn assign(&mut self, run: &mut Run, to: E, e: E) {
        let top = run.stack.last().cloned();
        // a copy that stays behind means that the assignment is itself a value
        if top.as_ref().is_some_and(|t| Rc::ptr_eq(t, &e)) && self.is_double(&e) {
            run.stack.pop();
            if !acts(&to) {
                self.spill(run, &|x| acts(x));
            }
            let value = kept(&to, &e);
            run.stack.push(Rc::new(Expr::Set(to, value)));
            return;
        }
        let stepped = plain(&e);
        if let (Some(top), Expr::Bin(op @ ("+" | "-"), a, b)) = (&top, &*stepped) {
            let a = plain(a);
            if matches!(**b, Expr::Num(1.)) && same(&a, &to) && Rc::ptr_eq(&a, &plain(top)) {
                run.stack.pop();
                run.stack.push(Rc::new(Expr::Step(if *op == "+" { "++" } else { "--" }, to)));
                return;
            }
        }
        match &*to {
            Expr::Local(i) => self.spill(run, &|x| uses_local(x, *i)),
            _ => {
                let touches = |y: &Expr| match (y, &*to) {
                    (Expr::Next(..), _) => true,
                    (Expr::Get(_, n), Expr::Get(_, m)) => n == m,
                    (Expr::At(..), Expr::Get(..)) => false,
                    (Expr::At(..), _) => true,
                    _ => false,
                };
                self.spill(run, &|x| acts(x) || some(x, &touches));
            }
        }
        let value = kept(&to, &e);
        run.stmts.push(Stmt::Set(to, value));
    }

    fn step(&mut self, run: &mut Run, i: usize, op: &'static str) {
        let local = Rc::new(Expr::Local(i));
        if run.stack.last().is_some_and(|t| same(t, &local)) {
            run.stack.pop();
            run.stack.push(Rc::new(Expr::Step(op, local)));
            return;
        }
        self.spill(run, &|x| uses_local(x, i));
        run.stmts.push(Stmt::Do(Rc::new(Expr::Step(op, local))));
    }

    fn execute(&mut self, at: i64) -> Res<()> {
        let mut run = Run { stack: self.stack_into(at)?, stmts: Vec::new() };
        let Some(block) = self.blocks.get_mut(&at) else { return Ok(()) };
        let code = std::mem::take(&mut block.code);
        for index in 0..code.len() {
            self.instruction(at, &code, index, &mut run)?;
        }
        if let Some(block) = self.blocks.get_mut(&at) {
            block.stmts.append(&mut run.stmts);
            (block.out, block.code) = (run.stack, code);
        }
        Ok(())
    }

    fn arguments(&self, run: &mut Run, n: usize) -> Res<Vec<E>> {
        Ok(run.take(n)?.iter().map(argument).collect())
    }

    fn instruction(&mut self, at: i64, code: &[Instruction], index: usize, run: &mut Run) -> Res<()> {
        let abc = self.abc;
        let Instruction { op, args, .. } = &code[index];
        let op = *op;
        let u = args.first().copied().unwrap_or(0);
        let n2 = args.get(1).copied().unwrap_or(0) as usize;
        let index_of = u as usize;
        let name = || abc.names.get(index_of).and_then(|n| n.as_ref()).ok_or_else(|| "a name is missing".to_owned());
        let push = |run: &mut Run, e: Expr| run.stack.push(Rc::new(e));
        if let Some((cmp, is_turned)) = branch(op) {
            let pair = run.take(2)?;
            let [a, b] = [pair[0].clone(), pair[1].clone()];
            if let Some(End::If { test, yes, no }) = self.blocks.get_mut(&at).map(|b| &mut b.end) {
                *test = Rc::new(Expr::Bin(cmp, a, b));
                if is_turned {
                    std::mem::swap(yes, no);
                }
            }
            return Ok(());
        }
        if let Some(sign) = binary(op) {
            let pair = run.take(2)?;
            push(run, Expr::Bin(sign, pair[0].clone(), pair[1].clone()));
            return Ok(());
        }
        if let Some(ty) = native(op) {
            let e = run.pop()?;
            let is_done = match (&*e, ty) {
                (Expr::To(own, _), _) if own == ty => true,
                (_, "Boolean") => is_boolean(&e),
                (Expr::Text(s), "String") => s.starts_with('"'),
                (Expr::Num(v), "int") => v.fract() == 0. && v.abs() < 2f64.powi(31),
                _ => false,
            };
            // a number that goes to a local right after says which type the local has
            let keeps_type = code.get(index + 1).is_some_and(|n| n.op.starts_with("setlocal"));
            let out = if is_done && !keeps_type { e.clone() } else { Rc::new(Expr::To(ty.into(), e.clone())) };
            if self.is_double(&e) {
                self.add_double(&out);
            }
            run.stack.push(out);
            return Ok(());
        }
        let constant = |list: &[f64]| list.get(index_of).copied().unwrap_or(f64::NAN);
        match op {
            "nop" | "label" | "jump" | "kill" | "debug" | "debugline" | "debugfile" | "bkpt" | "bkptline" | "coerce_a" | "checkfilter" | "popscope" => {}
            "pushscope" => drop(run.pop()?),
            "throw" => {
                let e = run.pop()?;
                run.stmts.push(Stmt::Throw(e));
            }
            "returnvoid" => run.stmts.push(Stmt::Return(None)),
            "returnvalue" => {
                let e = plain(&run.pop()?);
                run.stmts.push(Stmt::Return(Some(e)));
            }
            "iftrue" | "iffalse" => {
                if matches!(self.blocks[&at].end, End::If { .. }) {
                    let e = run.pop()?;
                    if let Some(block) = self.blocks.get_mut(&at) {
                        block.tested = Some(e.clone());
                        if let End::If { test, yes, no } = &mut block.end {
                            *test = e;
                            if op == "iffalse" {
                                std::mem::swap(yes, no);
                            }
                        }
                    }
                }
            }
            "lookupswitch" => {
                let value = run.pop()?;
                if let Some(End::Switch { e, .. }) = self.blocks.get_mut(&at).map(|b| &mut b.end) {
                    *e = value;
                }
            }
            "pushnull" => run.stack.push(text("null")),
            "pushundefined" => run.stack.push(text("undefined")),
            "pushtrue" => run.stack.push(yes()),
            "pushfalse" => run.stack.push(no()),
            "pushnan" => run.stack.push(text("NaN")),
            "pushbyte" => push(run, Expr::Num(u as f64)),
            "pushshort" => push(run, Expr::Num(u as i16 as f64)),
            "pushint" => push(run, Expr::Num(constant(&abc.ints))),
            "pushuint" => push(run, Expr::Num(constant(&abc.uints))),
            "pushdouble" => push(run, Expr::Num(constant(&abc.doubles))),
            "pushstring" => run.stack.push(text(quoted(abc.strings.get(index_of).map_or("", |s| s)))),
            "pop" => {
                let e = run.pop()?;
                if !run.stack.iter().any(|x| Rc::ptr_eq(x, &e)) && !self.is_double(&e) && acts(&e) {
                    self.act(run, Stmt::Do(e));
                }
            }
            "dup" => {
                let mut e = run.pop()?;
                let next = code[index + 1..].iter().find(|x| native(x.op).is_none() && !x.op.starts_with("coerce")).map_or("", |x| x.op);
                let is_kept = next.starts_with("setlocal") || next.starts_with("iftrue") || next.starts_with("iffalse");
                if (acts(&e) || makes(&e)) && !is_kept {
                    let temp = self.new_temp();
                    run.stack.push(e.clone());
                    self.spill(run, &|x| Rc::ptr_eq(x, &e));
                    if let Some(top) = run.stack.last_mut().filter(|t| Rc::ptr_eq(t, &e)) {
                        run.stmts.push(Stmt::Set(temp.clone(), e.clone()));
                        *top = temp;
                    }
                    e = run.pop()?;
                }
                let copy = if matches!(*e, Expr::Local(_) | Expr::Temp(_)) {
                    e
                } else {
                    let copy = Rc::new((*e).clone());
                    self.add_double(&copy);
                    copy
                };
                run.stack.extend([copy.clone(), copy]);
            }
            "swap" => {
                let pair = run.take(2)?;
                if acts(&pair[0]) && acts(&pair[1]) {
                    return fail("it swaps two values that both do something");
                }
                run.stack.extend([pair[1].clone(), pair[0].clone()]);
            }
            "getlocal" => push(run, Expr::Local(index_of)),
            "setlocal" => {
                let e = run.pop()?;
                self.assign(run, Rc::new(Expr::Local(index_of)), e);
            }
            "inclocal" | "inclocal_i" => self.step(run, index_of, "++"),
            "declocal" | "declocal_i" => self.step(run, index_of, "--"),
            "increment" | "increment_i" | "decrement" | "decrement_i" => {
                let e = run.pop()?;
                push(run, Expr::Bin(if op.starts_with('i') { "+" } else { "-" }, e, Rc::new(Expr::Num(1.))));
            }
            "negate" | "negate_i" | "bitnot" | "typeof" => {
                let e = run.pop()?;
                push(run, Expr::Un(if op == "bitnot" { "~" } else if op == "typeof" { "typeof " } else { "-" }, e));
            }
            "not" => {
                let e = not(truth(&run.pop()?));
                run.stack.push(e);
            }
            "coerce" => {
                let e = run.pop()?;
                let ty = self.ty(Some(name()?));
                let out = Rc::new(Expr::To(ty, e.clone()));
                if self.is_double(&e) {
                    self.add_double(&out);
                }
                run.stack.push(out);
            }
            "astype" | "istype" => {
                let e = run.pop()?;
                let ty = self.ty(Some(name()?));
                push(run, Expr::Bin(if op == "astype" { "as" } else { "is" }, e, text(ty)));
            }
            "getscopeobject" | "getglobalscope" | "getouterscope" => push(run, Expr::Scope),
            "findpropstrict" | "findproperty" | "finddef" => {
                if name()?.runtime_name {
                    run.pop()?;
                }
                push(run, Expr::Scope);
            }
            "getlex" => {
                let ty = self.ty(Some(name()?));
                run.stack.push(text(ty));
            }
            "getproperty" => {
                let e = self.target(run, name()?)?;
                run.stack.push(e);
            }
            "getsuper" => {
                run.pop()?;
                push(run, Expr::Get(Rc::new(Expr::Super), name()?.name.to_string()));
            }
            "setproperty" | "initproperty" => {
                let e = run.pop()?;
                let to = self.target(run, name()?)?;
                self.assign(run, to, e);
            }
            "setsuper" => {
                let e = run.pop()?;
                run.pop()?;
                let to = Rc::new(Expr::Get(Rc::new(Expr::Super), name()?.name.to_string()));
                self.act(run, Stmt::Set(to, plain(&e)));
            }
            "deleteproperty" => {
                let e = self.target(run, name()?)?;
                push(run, Expr::Call(text("delete"), vec![e]));
            }
            "getslot" => {
                let o = run.pop()?;
                push(run, Expr::Get(o, format!("slot{u}")));
            }
            "setslot" => {
                let e = run.pop()?;
                let o = run.pop()?;
                self.assign(run, Rc::new(Expr::Get(o, format!("slot{u}"))), e);
            }
            "callproperty" | "callproplex" | "callpropvoid" | "constructprop" => {
                let given = self.arguments(run, n2)?;
                let f = self.target(run, name()?)?;
                let e = Rc::new(if op == "constructprop" { Expr::New(f, given) } else { Expr::Call(f, given) });
                if op == "callpropvoid" {
                    self.act(run, Stmt::Do(e));
                } else {
                    run.stack.push(e);
                }
            }
            "callsuper" | "callsupervoid" => {
                let given = self.arguments(run, n2)?;
                run.pop()?;
                let e = Rc::new(Expr::Call(Rc::new(Expr::Get(Rc::new(Expr::Super), name()?.name.to_string())), given));
                if op == "callsupervoid" {
                    self.act(run, Stmt::Do(e));
                } else {
                    run.stack.push(e);
                }
            }
            "constructsuper" => {
                let given = self.arguments(run, index_of)?;
                run.pop()?;
                self.act(run, Stmt::Do(Rc::new(Expr::Call(Rc::new(Expr::Super), given))));
            }
            "call" => {
                let given = self.arguments(run, index_of)?;
                run.pop()?;
                let f = run.pop()?;
                push(run, Expr::Call(f, given));
            }
            "construct" => {
                let given = self.arguments(run, index_of)?;
                let f = run.pop()?;
                push(run, Expr::New(f, given));
            }
            "applytype" => {
                let types = run.take(index_of)?;
                let base = print(&run.pop()?, 20, None);
                let list: Vec<String> = types.iter().map(|e| if matches!(&**e, Expr::Text(s) if s == "null") { "*".into() } else { print(e, 0, None) }).collect();
                run.stack.push(text(format!("{base}.<{}>", list.join(", "))));
            }
            "newarray" => {
                let list = self.arguments(run, index_of)?;
                push(run, Expr::List(list, None));
            }
            "newobject" => {
                let all = run.take(index_of * 2)?;
                push(run, Expr::Object(all.chunks(2).map(|p| (p[0].clone(), argument(&p[1]))).collect()));
            }
            "newclass" => {
                run.pop()?;
                let class = abc.classes.get(index_of).ok_or("a class is missing")?;
                let ty = self.ty(Some(&class.name));
                run.stack.push(text(ty));
            }
            "hasnext2" => push(run, Expr::More(index_of, n2)),
            "nextname" | "nextvalue" => {
                let pair = run.take(2)?;
                push(run, Expr::Next(op == "nextvalue", pair[0].clone(), pair[1].clone()));
            }
            _ => match (op.strip_prefix("getlocal"), op.strip_prefix("setlocal")) {
                (Some(i), _) => push(run, Expr::Local(i.parse().unwrap_or(0))),
                (_, Some(i)) => {
                    let e = run.pop()?;
                    self.assign(run, Rc::new(Expr::Local(i.parse().unwrap_or(0))), e);
                }
                _ => return Err(format!("it uses the instruction {op}, which this page does not know yet")),
            },
        }
        Ok(())
    }

    fn note(&mut self, n: &Name) {
        if let Some(ns) = n.ns.as_ref().filter(|ns| !ns.name.is_empty() && ns.kind == 22) {
            self.used.insert(format!("{}.{}", ns.name, n.name));
        }
    }

    fn ty(&mut self, n: Option<&Name>) -> String {
        if let Some(n) = n {
            self.note(n);
            for a in &n.args {
                self.ty(Some(a));
            }
        }
        name_text(n)
    }

    fn member(&mut self, o: E, n: &Name) -> E {
        if matches!(*o, Expr::Scope) {
            self.note(n);
        }
        Rc::new(Expr::Get(o, name_text(Some(n))))
    }

    /// `a && b` is two tests that share a way out.
    fn join_tests(&mut self) -> Res<()> {
        loop {
            self.sort()?;
            let Some((at, end)) = self.order.iter().find_map(|at| Some((*at, self.joined(*at)?))) else { return Ok(()) };
            if let Some(block) = self.blocks.get_mut(&at) {
                block.end = end;
            }
        }
    }

    fn joined(&self, at: i64) -> Option<End> {
        let End::If { test: x, yes, no } = &self.blocks[&at].end else { return None };
        let (x_yes, x_no) = (*yes, *no);
        if x_yes == x_no {
            return None;
        }
        for (side, other) in [(x_yes, x_no), (x_no, x_yes)] {
            let next = &self.blocks[&side];
            let End::If { test: y, yes, no } = &next.end else { continue };
            if side == at || !next.stmts.is_empty() || self.before[&next.at].len() != 1 {
                continue;
            }
            let both = |op, a: E| Rc::new(Expr::Bin(op, a, y.clone()));
            let is_yes = side == x_yes;
            return Some(match () {
                _ if is_yes && *no == other => End::If { test: both("&&", x.clone()), yes: *yes, no: other },
                _ if is_yes && *yes == other => End::If { test: both("||", not(truth(x))), yes: other, no: *no },
                _ if !is_yes && *yes == other => End::If { test: both("||", x.clone()), yes: other, no: *no },
                _ if !is_yes && *no == other => End::If { test: both("&&", not(truth(x))), yes: *yes, no: other },
                _ => continue,
            });
        }
        None
    }

    fn dominators(&mut self) -> Res<()> {
        let (order, rank) = (self.order.clone(), self.rank.clone());
        let first = order[0];
        let mut idom = HashMap::from([(first, first)]);
        loop {
            let mut is_changed = false;
            for b in &order[1..] {
                let known: Vec<i64> = self.before[b].iter().copied().filter(|p| idom.contains_key(p)).collect();
                let meet = |mut a: i64, mut c: i64| {
                    while a != c {
                        while rank[&a] > rank[&c] {
                            a = idom[&a];
                        }
                        while rank[&c] > rank[&a] {
                            c = idom[&c];
                        }
                    }
                    a
                };
                let Some(best) = known.into_iter().reduce(meet) else { continue };
                is_changed |= idom.insert(*b, best) != Some(best);
            }
            if !is_changed {
                break;
            }
        }
        let is_over = |a: i64, b: i64| {
            let mut x = b;
            loop {
                if x == a {
                    return true;
                }
                if x == first {
                    return false;
                }
                x = idom[&x];
            }
        };
        for b in &order {
            for t in self.after(*b) {
                if rank[&t] > rank[b] {
                    continue;
                }
                if !is_over(t, *b) {
                    return fail("its jumps cannot be written as normal code");
                }
                let place = self.loops.iter().position(|l| l.0 == t).unwrap_or_else(|| {
                    self.loops.push((t, vec![t]));
                    self.loops.len() - 1
                });
                let mut todo = vec![*b];
                while let Some(x) = todo.pop() {
                    if !self.loops[place].1.contains(&x) {
                        self.loops[place].1.push(x);
                        todo.extend(&self.before[&x]);
                    }
                }
            }
        }
        for b in &order[1..] {
            self.kids.entry(idom[b]).or_default().push(*b);
        }
        self.idom = idom;
        self.place_exits();
        Ok(())
    }

    /// Code after a loop belongs behind it, also when only one path leads there.
    fn place_exits(&mut self) {
        for (head, inside) in self.loops.clone() {
            let out: Vec<i64> = inside.iter().flat_map(|x| self.kids.get(x).into_iter().flatten()).copied().filter(|k| !inside.contains(k)).collect();
            let is_end = |at: &i64| matches!(self.blocks[at].end, End::Stop) && self.before[at].len() == 1;
            let mut main: Vec<i64> = out.iter().copied().filter(|k| !is_end(k)).collect();
            let mut ends: Vec<i64> = out.into_iter().filter(is_end).collect();
            ends.sort_by_key(|k| (self.idom[k] != head, std::cmp::Reverse(self.rank[k])));
            if main.is_empty() {
                main.extend(ends.first());
            }
            for k in main {
                let is_outer = self.loops.iter().any(|(h, s)| s.contains(&self.idom[&k]) && !s.contains(&k) && *h != head && self.rank[h] < self.rank[&head]);
                if !is_outer {
                    self.moved.insert(k);
                    self.exits.entry(head).or_default().push(k);
                }
            }
        }
    }

    fn is_merge(&self, at: i64) -> bool {
        self.before[&at].iter().filter(|p| self.rank[p] < self.rank[&at]).count() > 1
    }

    fn tree(&self, at: i64, cases: &[i64]) -> Res<Vec<Stmt>> {
        let b = &self.blocks[&at];
        let own_kids = self.kids.get(&at).cloned().unwrap_or_default();
        let mut later: Vec<i64> = own_kids.iter().copied().filter(|k| self.is_merge(*k) && !self.moved.contains(k)).collect();
        let mut own = b.stmts.clone();
        match &b.end {
            End::Switch { e, targets } => {
                let Some((otherwise, tests)) = targets.split_last() else { return fail("a switch without cases") };
                let mut inside: Vec<i64> = Vec::new();
                let mut all: Vec<i64> = Vec::new();
                for t in targets {
                    if !all.contains(t) {
                        all.push(*t);
                    }
                }
                inside.extend(all.iter().filter(|t| own_kids.contains(t) && !self.moved.contains(t)));
                let has_behind = later.iter().any(|k| !inside.contains(k));
                if !has_behind && later.contains(otherwise) && tests.iter().any(|t| t != otherwise) {
                    inside.retain(|t| t != otherwise);
                }
                inside.sort();
                later.retain(|k| !inside.contains(k));
                let far = all.iter().filter(|t| !inside.contains(t));
                let list = inside.iter().chain(far).map(|t| {
                    Ok(Case {
                        id: format!("c{t}"),
                        tests: tests.iter().enumerate().filter(|(_, x)| *x == t).map(|(i, _)| Rc::new(Expr::Num(i as f64))).collect(),
                        is_otherwise: t == otherwise,
                        body: if inside.contains(t) { self.tree(*t, &inside)? } else { self.go(at, *t, cases)? },
                    })
                });
                own.push(Stmt::Switch { id: format!("s{at}"), e: e.clone(), cases: list.collect::<Res<_>>()? });
            }
            End::If { test, yes, no } => own.push(Stmt::If(truth(test), self.go(at, *yes, cases)?, self.go(at, *no, cases)?)),
            End::Go(to) => own.extend(self.go(at, *to, cases)?),
            End::Stop => {}
        }
        let own = self.wrap(own, later, cases)?;
        if !self.loops.iter().any(|l| l.0 == at) {
            return Ok(own);
        }
        let whole = Stmt::Loop(Box::new(Loop { id: format!("l{at}"), is_do: false, test: None, first: None, last: None, body: own }));
        self.wrap(vec![whole], self.exits.get(&at).cloned().unwrap_or_default(), cases)
    }

    fn wrap(&self, mut out: Vec<Stmt>, mut after: Vec<i64>, cases: &[i64]) -> Res<Vec<Stmt>> {
        after.sort_by_key(|k| self.rank[k]);
        for k in after {
            out = vec![Stmt::Block(format!("b{k}"), out)];
            out.extend(self.tree(k, cases)?);
        }
        Ok(out)
    }

    fn go(&self, from: i64, to: i64, cases: &[i64]) -> Res<Vec<Stmt>> {
        let jump = |kind: char| Ok(vec![Stmt::Jump(format!("{kind}{to}"))]);
        match () {
            _ if self.rank[&to] <= self.rank[&from] => jump('l'),
            _ if cases.contains(&to) => jump('c'),
            _ if self.is_merge(to) || self.moved.contains(&to) => jump('b'),
            _ => self.tree(to, cases),
        }
    }
}

fn kept(to: &E, e: &E) -> E {
    match (&**to, &**e) {
        (Expr::Local(_), _) => e.clone(),
        (Expr::At(..), Expr::To(ty, inner)) if ty != "Boolean" && !matches!(**inner, Expr::Num(_)) => e.clone(),
        _ => plain(e),
    }
}

fn argument(e: &E) -> E {
    match &**e {
        Expr::To(ty, _) if ty == "Boolean" || !is_native(ty) => plain(e),
        _ => e.clone(),
    }
}
