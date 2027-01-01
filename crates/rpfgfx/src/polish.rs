//! Makes the code of a function nicer: loops with a head, choices without jumps, and no names that are used one time.
use crate::expr::*;
use crate::write::print;
use std::collections::HashMap;
use std::rc::Rc;

const ROUNDS: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum First {
    Read,
    Set,
    Nothing,
}

impl First {
    /// For code that does not always run.
    fn maybe(self) -> First {
        if self == First::Read { First::Read } else { First::Nothing }
    }
    fn or(self, next: impl FnOnce() -> First) -> First {
        if self == First::Nothing { next() } else { self }
    }
}

pub struct Polish {
    pub params: usize,
    each_types: HashMap<String, String>,
}

fn jumps(list: &[Stmt], to: &str) -> usize {
    list.iter()
        .map(|s| match s {
            Stmt::Jump(t) => (t == to) as usize,
            Stmt::If(_, a, b) => jumps(a, to) + jumps(b, to),
            Stmt::Switch { cases, .. } => cases.iter().map(|c| jumps(&c.body, to)).sum(),
            Stmt::Block(_, body) | Stmt::Each { body, .. } => jumps(body, to),
            Stmt::Loop(l) => jumps(&l.body, to),
            _ => 0,
        })
        .sum()
}

fn redirect(list: &mut [Stmt], from: &str, to: &str) {
    for s in list {
        match s {
            Stmt::Jump(t) if t == from => *t = to.to_owned(),
            Stmt::If(_, a, b) => {
                redirect(a, from, to);
                redirect(b, from, to);
            }
            Stmt::Switch { cases, .. } => cases.iter_mut().for_each(|c| redirect(&mut c.body, from, to)),
            Stmt::Block(_, body) | Stmt::Each { body, .. } => redirect(body, from, to),
            Stmt::Loop(l) => redirect(&mut l.body, from, to),
            _ => {}
        }
    }
}

/// Whether the code never goes on after this.
pub fn leaves(list: &[Stmt]) -> bool {
    match list.last() {
        Some(Stmt::Return(_) | Stmt::Throw(_) | Stmt::Jump(_)) => true,
        Some(Stmt::If(_, a, b)) => leaves(a) && leaves(b),
        _ => false,
    }
}

/// A jump to what comes right after a loop is a break.
fn breaks(mut body: Vec<Stmt>, after: &[String], id: &str) -> Vec<Stmt> {
    for to in after.iter().filter(|t| *t != "return") {
        redirect(&mut body, to, &format!("x{id}"));
    }
    body
}

/// Leaves out jumps to where the code goes anyway.
fn tails(list: Vec<Stmt>, next: &[String]) -> Vec<Stmt> {
    let mut out = Vec::new();
    let heads: Vec<Vec<String>> = list
        .iter()
        .skip(1)
        .map(|n| match n {
            Stmt::Jump(to) => vec![to.clone()],
            Stmt::Return(None) => vec!["return".into()],
            _ => Vec::new(),
        })
        .collect();
    let with = |list: &[String], more: String| list.iter().cloned().chain([more]).collect::<Vec<_>>();
    for (i, s) in list.into_iter().enumerate() {
        let here = heads.get(i).map_or(next, |h| h);
        match s {
            Stmt::Jump(to) => {
                if !next.contains(&to) {
                    out.push(Stmt::Jump(to));
                }
                break;
            }
            Stmt::Return(None) if next.iter().any(|n| n == "return") => break,
            Stmt::If(c, a, b) => out.push(Stmt::If(c, tails(a, here), tails(b, here))),
            Stmt::Block(id, body) => {
                let after = with(here, id.clone());
                out.push(Stmt::Block(id, tails(body, &after)));
            }
            Stmt::Loop(mut l) => {
                let after = if !l.is_do && l.last.is_none() { l.id.clone() } else { format!("n{}", l.id) };
                l.body = tails(breaks(l.body, here, &l.id), &[after]);
                out.push(Stmt::Loop(l));
            }
            Stmt::Each { id, has_values, to, of, body } => {
                let body = tails(breaks(body, here, &id), &[id.clone()]);
                out.push(Stmt::Each { id, has_values, to, of, body });
            }
            Stmt::Switch { id, e, mut cases } => {
                let ids: Vec<String> = cases.iter().skip(1).map(|c| c.id.clone()).collect();
                for (k, c) in cases.iter_mut().enumerate() {
                    let after = ids.get(k).map_or_else(|| with(here, format!("x{id}")), |n| vec![n.clone()]);
                    c.body = tails(breaks(std::mem::take(&mut c.body), here, &id), &after);
                }
                out.push(Stmt::Switch { id, e, cases });
            }
            s => {
                let is_end = matches!(s, Stmt::Return(_) | Stmt::Throw(_));
                out.push(s);
                if is_end {
                    break;
                }
            }
        }
    }
    out
}

fn local_set(s: &Stmt) -> Option<(usize, &E)> {
    match s {
        Stmt::Set(to, e) => match **to {
            Expr::Local(i) => Some((i, e)),
            _ => None,
        },
        _ => None,
    }
}

fn temp_set(s: &Stmt) -> Option<(usize, &E, &E)> {
    match s {
        Stmt::Set(to, e) => match **to {
            Expr::Temp(i) => Some((i, to, e)),
            _ => None,
        },
        _ => None,
    }
}

fn is_temp(e: &Expr) -> bool {
    some(e, &|x| matches!(x, Expr::Temp(_)))
}

impl Polish {
    pub fn new(params: usize) -> Polish {
        Polish { params, each_types: HashMap::new() }
    }

    pub fn run(&mut self, mut list: Vec<Stmt>) -> Vec<Stmt> {
        for _ in 0..ROUNDS {
            let was = list.clone();
            list = tails(list, &["return".into()]);
            list = self.shapes(list);
            list = inline(list);
            list = self.copies(list);
            list = aliases(list, &|_| true);
            if list == was {
                break;
            }
        }
        list
    }

    fn shapes(&mut self, list: Vec<Stmt>) -> Vec<Stmt> {
        let mut out = Vec::new();
        for raw in list {
            match self.shape(raw) {
                Stmt::Block(id, mut body) => {
                    if jumps(&body, &id) == 0 {
                        out.append(&mut body);
                        continue;
                    }
                    let inner = match &body[..] {
                        [Stmt::Loop(l)] => Some(l.id.clone()),
                        [Stmt::Switch { id, .. } | Stmt::Each { id, .. }] => Some(id.clone()),
                        _ => None,
                    };
                    match inner {
                        Some(inner) => {
                            redirect(&mut body, &id, &format!("x{inner}"));
                            out.append(&mut body);
                        }
                        None => out.push(Stmt::Block(id, body)),
                    }
                }
                Stmt::If(c, mut a, mut b) => {
                    if a.is_empty() && b.is_empty() {
                        if acts(&c) {
                            out.push(Stmt::Do(c));
                        }
                        continue;
                    }
                    let has_both = !a.is_empty() && !b.is_empty();
                    if a.is_empty() {
                        out.push(Stmt::If(not(c), b, Vec::new()));
                    } else if has_both && leaves(&a) {
                        out.push(Stmt::If(c, a, Vec::new()));
                        out.append(&mut b);
                    } else if has_both && leaves(&b) {
                        out.push(Stmt::If(not(c), b, Vec::new()));
                        out.append(&mut a);
                    } else {
                        out.push(Stmt::If(c, a, b));
                    }
                }
                Stmt::Loop(l) if !l.is_do && l.test.is_some() => {
                    let found = match self.each(&mut out, &l) {
                        Some(each) => Some(each),
                        None => counted(&mut out, &l),
                    };
                    out.push(found.unwrap_or(Stmt::Loop(l)));
                }
                s => out.push(s),
            }
        }
        values(out)
    }

    fn shape(&mut self, s: Stmt) -> Stmt {
        match s {
            Stmt::If(c, a, b) => Stmt::If(c, self.shapes(a), self.shapes(b)),
            Stmt::Block(id, body) => Stmt::Block(id, self.shapes(body)),
            Stmt::Each { id, has_values, to, of, body } => Stmt::Each { id, has_values, to, of, body: self.shapes(body) },
            Stmt::Switch { id, e, mut cases } => {
                for c in &mut cases {
                    c.body = self.shapes(std::mem::take(&mut c.body));
                }
                named_cases(id, e, cases)
            }
            Stmt::Loop(mut l) => {
                l.body = self.shapes(std::mem::take(&mut l.body));
                if l.test.is_none() && !l.is_do {
                    find_test(&mut l);
                }
                Stmt::Loop(l)
            }
            s => s,
        }
    }

    /// `for each` and `for in` keep their object and their place in two locals of their own.
    fn each(&mut self, done: &mut Vec<Stmt>, l: &Loop) -> Option<Stmt> {
        let Expr::More(object, place) = **l.test.as_ref()? else { return None };
        let Some(Stmt::Set(to, first)) = l.body.first() else { return None };
        let Expr::Next(has_values, ..) = *plain(first) else { return None };
        let start = done.len().saturating_sub(3);
        let find = |i: usize| done[start..].iter().position(|s| local_set(s).is_some_and(|x| x.0 == i)).map(|k| start + k);
        let (o, i) = (find(object)?, find(place)?);
        let of = local_set(&done[o])?.1.clone();
        let mut at = 0;
        done.retain(|_| {
            at += 1;
            at - 1 != o && at - 1 != i
        });
        if let Expr::To(ty, _) = &**first {
            self.each_types.insert(l.id.clone(), ty.clone());
        }
        Some(Stmt::Each { id: l.id.clone(), has_values, to: to.clone(), of, body: l.body[1..].to_vec() })
    }

    /// Copies of this are always this.
    fn copies(&self, list: Vec<Stmt>) -> Vec<Stmt> {
        fn look(list: &[Stmt], values: &mut Vec<(usize, Vec<E>)>) {
            for s in list {
                if let Some((i, e)) = local_set(s) {
                    match values.iter_mut().find(|v| v.0 == i) {
                        Some(v) => v.1.push(e.clone()),
                        None => values.push((i, vec![e.clone()])),
                    }
                }
                match s {
                    Stmt::If(_, a, b) => {
                        look(a, values);
                        look(b, values);
                    }
                    Stmt::Switch { cases, .. } => cases.iter().for_each(|c| look(&c.body, values)),
                    Stmt::Block(_, body) | Stmt::Each { body, .. } => look(body, values),
                    Stmt::Loop(l) => look(&l.body, values),
                    _ => {}
                }
            }
        }
        let mut values = Vec::new();
        look(&list, &mut values);
        let me = this();
        let is_local = |e: &E, i: usize| matches!(**e, Expr::Local(k) if k == i);
        let found: Vec<usize> = values
            .into_iter()
            .filter(|(i, from)| *i > self.params && from.iter().all(|e| same(e, &me)))
            .map(|v| v.0)
            .filter(|i| {
                !any_expr(&list, &|x| match x {
                    Expr::Set(to, _) | Expr::Step(_, to) => is_local(to, *i),
                    Expr::More(o, _) => o == i,
                    _ => false,
                })
            })
            .collect();
        if found.is_empty() {
            return list;
        }
        let mut swap = |e: &E| map(e, &mut |x| if matches!(*x, Expr::Local(k) if found.contains(&k)) { me.clone() } else { x });
        list.into_iter().map(|s| change(s, &mut swap)).collect()
    }

    /// A local only shows a type when everything that goes into it has that type.
    pub fn types(&self, list: &[Stmt]) -> HashMap<usize, String> {
        let mut seen: HashMap<usize, Vec<String>> = HashMap::new();
        self.look_types(list, &mut seen);
        seen.into_iter().filter(|(_, types)| types.len() == 1 && types[0] != "?").map(|(i, mut types)| (i, types.remove(0))).collect()
    }

    fn look_types(&self, list: &[Stmt], seen: &mut HashMap<usize, Vec<String>>) {
        fn add(seen: &mut HashMap<usize, Vec<String>>, i: usize, e: &Expr) {
            let list = seen.entry(i).or_default();
            let ty = match e {
                Expr::To(ty, _) => ty.as_str(),
                Expr::Num(_) => return,
                Expr::Text(s) if matches!(s.as_str(), "null" | "undefined" | "NaN" | "true" | "false") => return,
                Expr::Bin(op, ..) if level(op) >= 5 && uses_local(e, i) => return,
                _ => "?",
            };
            if !list.iter().any(|t| t == ty) {
                list.push(ty.to_owned());
            }
        }
        fn inside(seen: &mut HashMap<usize, Vec<String>>, e: &Expr) {
            if let Expr::Set(to, value) = e {
                if let Expr::Local(i) = **to {
                    add(seen, i, value);
                }
            }
            children(e).into_iter().for_each(|c| inside(seen, c));
        }
        for s in list {
            if let Some((i, e)) = local_set(s) {
                add(seen, i, e);
            }
            match s {
                Stmt::Do(e) | Stmt::Throw(e) | Stmt::Set(_, e) | Stmt::Return(Some(e)) => inside(seen, e),
                Stmt::If(c, a, b) => {
                    inside(seen, c);
                    self.look_types(a, seen);
                    self.look_types(b, seen);
                }
                Stmt::Block(_, body) => self.look_types(body, seen),
                Stmt::Each { id, to, body, .. } => {
                    if let Expr::Local(i) = **to {
                        match self.each_types.get(id) {
                            Some(ty) => add(seen, i, &Expr::To(ty.clone(), yes())),
                            None => add(seen, i, &yes()),
                        }
                    }
                    self.look_types(body, seen);
                }
                Stmt::Loop(l) => {
                    self.look_types(l.first.as_slice(), seen);
                    self.look_types(l.last.as_slice(), seen);
                    l.test.iter().for_each(|c| inside(seen, c));
                    self.look_types(&l.body, seen);
                }
                Stmt::Switch { e, cases, .. } => {
                    inside(seen, e);
                    cases.iter().for_each(|c| self.look_types(&c.body, seen));
                }
                _ => {}
            }
        }
    }
}

/// Finds the test of an endless loop, at its start or at its end.
fn find_test(l: &mut Loop) {
    let out = format!("x{}", l.id);
    let is_exit = |list: &[Stmt]| matches!(list, [Stmt::Jump(to)] if *to == out);
    let again = |s: Option<&Stmt>| matches!(s, Some(Stmt::Jump(to)) if *to == l.id);
    if let Some(Stmt::If(c, a, b)) = l.body.first() {
        if is_exit(a) && b.is_empty() {
            (l.test, l.body) = (Some(not(c.clone())), l.body[1..].to_vec());
            return;
        }
        if is_exit(b) {
            (l.test, l.body) = (Some(c.clone()), a.iter().chain(&l.body[1..]).cloned().collect());
            return;
        }
        if l.body.len() == 2 && is_exit(&l.body[1..]) && b.is_empty() {
            if again(a.last()) {
                (l.test, l.body) = (Some(c.clone()), a[..a.len() - 1].to_vec());
                return;
            }
            if leaves(a) {
                (l.test, l.body) = (Some(c.clone()), a.clone());
                return;
            }
        }
    }
    let count = l.body.len();
    if let Some(Stmt::If(c, a, b)) = l.body.last() {
        if is_exit(a) && b.is_empty() && jumps(&l.body, &l.id) == 0 {
            (l.is_do, l.test) = (true, Some(not(c.clone())));
            l.body.truncate(count - 1);
            return;
        }
    }
    if count > 1 && is_exit(&l.body[count - 1..]) {
        if let Stmt::If(c, a, b) = &l.body[count - 2] {
            if b.is_empty() && a.len() == 1 && again(a.first()) && jumps(&l.body, &l.id) == 1 {
                (l.is_do, l.test) = (true, Some(c.clone()));
                l.body.truncate(count - 2);
            }
        }
    }
}

fn counted(done: &mut Vec<Stmt>, l: &Loop) -> Option<Stmt> {
    if l.last.is_some() {
        return None;
    }
    let last = l.body.last()?;
    let to = match last {
        Stmt::Set(to, _) => to,
        Stmt::Do(e) => match &**e {
            Expr::Step(_, to) => to,
            _ => return None,
        },
        _ => return None,
    };
    let Expr::Local(i) = **to else { return None };
    if !uses_local(l.test.as_ref()?, i) || jumps(&l.body, &l.id) > 0 {
        return None;
    }
    let mut body = l.body[..l.body.len() - 1].to_vec();
    // a continue goes to the step at the end
    let has_block = matches!(body.last(), Some(Stmt::Block(..)));
    let starts = done.last().is_some_and(|s| local_set(s).is_some_and(|x| x.0 == i));
    if !starts && !has_block {
        return None;
    }
    if let Some(Stmt::Block(id, mut inner)) = body.pop_if(|_| has_block) {
        redirect(&mut inner, &id, &format!("n{}", l.id));
        body.append(&mut inner);
    }
    let first = if starts { done.pop() } else { None };
    Some(Stmt::Loop(Box::new(Loop { first, last: Some(last.clone()), body, ..l.clone() })))
}

/// The compiler first turns the value into the number of a case, with a row of tests.
fn named_cases(id: String, whole: E, cases: Vec<Case>) -> Stmt {
    let mut tests: Vec<(f64, E)> = Vec::new();
    let mut value: Option<E> = None;
    let mut e = plain(&whole);
    let rest = loop {
        let (c, a, b) = match &*e {
            Expr::Num(v) => break *v,
            Expr::Cond(c, a, b) => match &**c {
                Expr::Bin("!==", x, y) => ((x.clone(), y.clone()), b.clone(), a.clone()),
                Expr::Bin("===", x, y) => ((x.clone(), y.clone()), a.clone(), b.clone()),
                _ => return Stmt::Switch { id, e: whole, cases },
            },
            _ => return Stmt::Switch { id, e: whole, cases },
        };
        let Expr::Num(number) = *a else { return Stmt::Switch { id, e: whole, cases } };
        if value.as_ref().is_some_and(|v| !same(v, &c.1)) {
            return Stmt::Switch { id, e: whole, cases };
        }
        value = Some(c.1);
        tests.retain(|t| t.0 != number);
        tests.push((number, c.0));
        e = plain(&b);
    };
    let Some(value) = value else { return Stmt::Switch { id, e: whole, cases } };
    let numbers = |c: &Case| c.tests.iter().map(|t| if let Expr::Num(v) = **t { v } else { -1. }).collect::<Vec<_>>();
    let is_rest = |c: &Case| c.tests.iter().any(|t| matches!(**t, Expr::Num(v) if v == rest));
    let has_rest = cases.iter().any(is_rest);
    let mut out: Vec<Case> = cases
        .iter()
        .map(|c| {
            let own = numbers(c);
            Case {
                tests: own.iter().filter_map(|n| tests.iter().find(|t| t.0 == *n).map(|t| t.1.clone())).collect(),
                is_otherwise: if c.is_otherwise { own.is_empty() || rest < 0. || !has_rest || own.contains(&rest) } else { own.contains(&rest) },
                ..c.clone()
            }
        })
        .collect();
    if out.iter().filter(|c| c.is_otherwise).count() > 1 {
        for (c, old) in out.iter_mut().zip(&cases) {
            c.is_otherwise &= is_rest(old);
        }
    }
    Stmt::Switch { id, e: value, cases: out }
}

/// Turns an if that only picks a value back into `a ? b : c`, `a && b` or `a || b`.
fn values(list: Vec<Stmt>) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let only = |l: &[Stmt]| match l {
        [one] => temp_set(one).map(|(i, to, e)| (i, to.clone(), e.clone())),
        _ => None,
    };
    for (at, s) in list.iter().enumerate() {
        if let Some(e) = filled_list(&out, &list, at, s) {
            if let Some(Stmt::Set(_, old)) = out.last_mut() {
                *old = e;
                continue;
            }
        }
        if let Stmt::If(c, a, b) = s {
            if let Some((i, to, one)) = only(a) {
                if let Some((_, _, two)) = only(b).filter(|b| b.0 == i) {
                    let both = match (&*one, &*two) {
                        (Expr::To(x, _), Expr::To(y, _)) if x == y && x != "Boolean" => Some(x.clone()),
                        _ => None,
                    };
                    let e = match both {
                        Some(ty) => Rc::new(Expr::To(ty, Rc::new(Expr::Cond(c.clone(), plain(&one), plain(&two))))),
                        None => {
                            let pick = Rc::new(Expr::Cond(c.clone(), one.clone(), two.clone()));
                            if is_boolean(&one) && is_boolean(&two) { truth(&pick) } else { pick }
                        }
                    };
                    out.push(Stmt::Set(to, e));
                    continue;
                }
                let is_it = |e: &Expr| matches!(e, Expr::Temp(k) if *k == i);
                let op = match &*truth(c) {
                    x if is_it(x) => Some("&&"),
                    Expr::Un("!", x) if is_it(x) => Some("||"),
                    _ => None,
                };
                let has_last = b.is_empty() && out.last().and_then(temp_set).is_some_and(|l| l.0 == i);
                if let (Some(op), true, Some(Stmt::Set(_, old))) = (op, has_last, out.last_mut()) {
                    *old = Rc::new(Expr::Bin(op, old.clone(), one));
                    continue;
                }
            }
        }
        out.push(s.clone());
    }
    out
}

/// A list that is filled one place after the other, right after it was made.
fn filled_list(out: &[Stmt], list: &[Stmt], at: usize, s: &Stmt) -> Option<E> {
    let Stmt::Set(to, e) = s else { return None };
    let Expr::At(o, key) = &**to else { return None };
    let (Expr::Temp(_), Expr::Num(key)) = (&**o, &**key) else { return None };
    let Some(Stmt::Set(last, into)) = out.last() else { return None };
    if is_temp(e) || !same(last, o) {
        return None;
    }
    match &**into {
        Expr::New(f, args) => {
            let [size] = &args[..] else { return None };
            let Expr::Num(size) = **size else { return None };
            let name = print(f, 0, None);
            let of = name.strip_prefix("Vector.<")?.strip_suffix('>')?;
            (size > 0. && *key == 0. && is_filled(list, at, o, size)).then(|| Rc::new(Expr::List(vec![e.clone()], Some(of.to_owned()))))
        }
        Expr::List(items, Some(of)) if *key == items.len() as f64 => Some(Rc::new(Expr::List(items.iter().chain([e]).cloned().collect(), Some(of.clone())))),
        _ => None,
    }
}

fn is_filled(list: &[Stmt], from: usize, temp: &E, size: f64) -> bool {
    (0..size as usize).all(|i| match list.get(from + i) {
        Some(Stmt::Set(to, e)) => matches!(&**to, Expr::At(o, key) if same(o, temp) && matches!(**key, Expr::Num(v) if v == i as f64)) && !is_temp(e),
        _ => false,
    })
}

/// How many times a name is used, and how many times it gets a value.
fn count(list: &[Stmt], i: usize, sets: &mut usize) -> usize {
    fn look(e: &Expr, i: usize) -> usize {
        matches!(e, Expr::Temp(k) if *k == i) as usize + children(e).into_iter().map(|c| look(c, i)).sum::<usize>()
    }
    let mut n = 0;
    for s in list {
        n += match s {
            Stmt::Set(to, e) => {
                let own = match **to {
                    Expr::Temp(k) => {
                        *sets += (k == i) as usize;
                        0
                    }
                    _ => look(to, i),
                };
                own + look(e, i)
            }
            Stmt::Do(e) | Stmt::Throw(e) | Stmt::Return(Some(e)) => look(e, i),
            Stmt::If(c, a, b) => look(c, i) + count(a, i, sets) + count(b, i, sets),
            Stmt::Switch { e, cases, .. } => look(e, i) + cases.iter().map(|c| count(&c.body, i, sets)).sum::<usize>(),
            Stmt::Block(_, body) => count(body, i, sets),
            Stmt::Each { to, of, body, .. } => look(to, i) + look(of, i) + count(body, i, sets),
            Stmt::Loop(l) => l.test.as_ref().map_or(0, |c| look(c, i)) + count(&l.body, i, sets),
            _ => 0,
        };
    }
    n
}

fn first_in(e: &Expr, i: usize) -> First {
    match e {
        Expr::Local(k) => if *k == i { First::Read } else { First::Nothing },
        Expr::More(a, b) => if *a == i || *b == i { First::Read } else { First::Nothing },
        Expr::Set(to, value) if matches!(**to, Expr::Local(_)) => first_in(value, i).or(|| if matches!(**to, Expr::Local(k) if k == i) { First::Set } else { First::Nothing }),
        Expr::Cond(c, a, b) => first_in(c, i).or(|| first_in(a, i).maybe()).or(|| first_in(b, i).maybe()),
        Expr::Bin(op, a, b) if level(op) < 5 => first_in(a, i).or(|| first_in(b, i).maybe()),
        _ => children(e).into_iter().fold(First::Nothing, |x, c| x.or(|| first_in(c, i))),
    }
}

/// What happens first with a local in this code: it is read, it gets a new value, or neither.
fn first(list: &[Stmt], i: usize) -> First {
    list.iter().fold(First::Nothing, |x, s| x.or(|| first_of(s, i)))
}

fn first_of(s: &Stmt, i: usize) -> First {
    match s {
        Stmt::Do(e) | Stmt::Throw(e) | Stmt::Return(Some(e)) => first_in(e, i),
        Stmt::Set(to, e) => match **to {
            Expr::Local(k) => first_in(e, i).or(|| if k == i { First::Set } else { First::Nothing }),
            _ => first_in(to, i).or(|| first_in(e, i)),
        },
        Stmt::If(c, a, b) => first_in(c, i).or(|| match (first(a, i), first(b, i)) {
            (First::Read, _) | (_, First::Read) => First::Read,
            (First::Set, First::Set) => First::Set,
            _ => First::Nothing,
        }),
        Stmt::Loop(l) => first(l.first.as_slice(), i).or(|| l.test.as_ref().map_or(First::Nothing, |c| first_in(c, i)).maybe()).or(|| first(&l.body, i).or(|| first(l.last.as_slice(), i)).maybe()),
        Stmt::Each { to, of, body, .. } => first_in(of, i).or(|| first_of(&Stmt::Set(to.clone(), yes()), i).or(|| first(body, i)).maybe()),
        Stmt::Switch { e, cases, .. } => first_in(e, i).or(|| {
            let reads = |c: &Case| c.tests.iter().any(|t| first_in(t, i) == First::Read) || first(&c.body, i) == First::Read;
            if cases.iter().any(reads) { First::Read } else { First::Nothing }
        }),
        Stmt::Block(_, body) => first(body, i).maybe(),
        _ => First::Nothing,
    }
}

/// Whether nothing reads the value that a local has after `list[k]`.
fn is_dead(list: &[Stmt], k: usize, i: usize, after: &dyn Fn(usize) -> bool) -> bool {
    let rest = list.get(k + 1..).unwrap_or_default();
    match first(rest, i) {
        First::Read => false,
        First::Set if !has_jump(rest) => true,
        _ => after(i),
    }
}

fn is_step(e: &Expr, of: &E) -> Option<&'static str> {
    match e {
        Expr::Bin(op @ ("+" | "-"), a, b) if matches!(**b, Expr::Num(1.)) && same(&plain(a), of) && !acts(of) => Some(op),
        _ => None,
    }
}

/// The compiler copies objects and values to spare locals for things like `a.b += 1` and `a = b = c`.
fn aliases(list: Vec<Stmt>, after: &dyn Fn(usize) -> bool) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = list
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let next = |i: usize| is_dead(&list, k, i, after);
            match s.clone() {
                Stmt::If(c, a, b) => Stmt::If(c, aliases(a, &next), aliases(b, &next)),
                Stmt::Switch { id, e, cases } => {
                    let new = cases.iter().enumerate().map(|(n, c)| {
                        let is_free = |i: usize| next(i) && cases[n + 1..].iter().all(|x| first(&x.body, i) != First::Read);
                        Case { body: aliases(c.body.clone(), &is_free), ..c.clone() }
                    });
                    Stmt::Switch { id, e, cases: new.collect() }
                }
                Stmt::Loop(mut l) => {
                    let whole = [Stmt::Loop(Box::new(Loop { first: None, ..(*l).clone() }))];
                    let is_free = |i: usize| next(i) && first(&whole, i) != First::Read && first(&l.body, i) != First::Read && first(l.last.as_slice(), i) != First::Read;
                    let body = aliases(l.body.clone(), &is_free);
                    l.body = body;
                    Stmt::Loop(l)
                }
                Stmt::Each { id, has_values, to, of, body } => {
                    let is_free = |i: usize| next(i) && first(&list[k..=k], i) != First::Read && first(&body, i) != First::Read;
                    let new = aliases(body.clone(), &is_free);
                    Stmt::Each { id, has_values, to, of, body: new }
                }
                Stmt::Block(id, body) => Stmt::Block(id, aliases(body, &next)),
                s => s,
            }
        })
        .collect();
    let mut k = 0;
    while k < out.len() {
        let Stmt::Set(to, e) = out[k].clone() else {
            k += 1;
            continue;
        };
        let own = if let Expr::Local(i) = *to { Some(i) } else { None };
        if own.is_some() && same(&to, &e) {
            out.remove(k);
            continue;
        }
        let Some(Stmt::Set(next_to, next_e)) = out.get(k + 1).cloned() else {
            k += 1;
            continue;
        };
        if let Some(i) = own {
            let value = plain(&e);
            // x = a.b + 1; a.b = x
            if !matches!(*next_to, Expr::Local(_)) && same(&next_e, &to) && is_step(&value, &next_to).is_some() && !uses_local(&next_to, i) && is_dead(&out, k + 1, i, after) {
                out.splice(k..k + 2, [Stmt::Set(next_to, value)]);
                k += 1;
                continue;
            }
            // x = a.b + 1; old = a.b; a.b = x
            if let (Expr::Temp(_), Some(Stmt::Set(third_to, third_e))) = (&*next_to, out.get(k + 2).cloned()) {
                if let Some(op) = is_step(&value, &third_to).filter(|_| same(&third_e, &to) && same(&plain(&next_e), &third_to)) {
                    if !uses_local(&third_to, i) && is_dead(&out, k + 2, i, after) {
                        let step = Rc::new(Expr::Step(if op == "+" { "++" } else { "--" }, third_to));
                        out.splice(k..k + 3, [Stmt::Set(next_to, step)]);
                        k += 1;
                        continue;
                    }
                }
            }
        }
        if let (Expr::Set(inner, value), Expr::Local(i)) = (&*e, &*next_e) {
            let is_same = matches!(**inner, Expr::Local(k) if k == *i);
            if is_same && !uses_local(&next_to, *i) && !uses_local(&to, *i) && is_dead(&out, k + 1, *i, after) {
                let joined = if matches!(*to, Expr::Temp(_)) { Stmt::Set(to, Rc::new(Expr::Set(next_to, value.clone()))) } else { Stmt::Set(next_to, Rc::new(Expr::Set(to, value.clone()))) };
                out.splice(k..k + 2, [joined]);
            }
        }
        k += 1;
    }
    out
}

fn change(s: Stmt, f: &mut dyn FnMut(&E) -> E) -> Stmt {
    fn list(l: Vec<Stmt>, f: &mut dyn FnMut(&E) -> E) -> Vec<Stmt> {
        l.into_iter().map(|s| change(s, f)).collect()
    }
    match s {
        Stmt::Do(e) => Stmt::Do(f(&e)),
        Stmt::Throw(e) => Stmt::Throw(f(&e)),
        Stmt::Set(to, e) => Stmt::Set(f(&to), f(&e)),
        Stmt::Return(e) => Stmt::Return(e.map(|e| f(&e))),
        Stmt::If(c, a, b) => Stmt::If(f(&c), list(a, f), list(b, f)),
        Stmt::Block(id, body) => Stmt::Block(id, list(body, f)),
        Stmt::Loop(l) => {
            let Loop { id, is_do, test, first, last, body } = *l;
            Stmt::Loop(Box::new(Loop { id, is_do, test: test.map(|c| f(&c)), first: first.map(|s| change(s, f)), last: last.map(|s| change(s, f)), body: list(body, f) }))
        }
        Stmt::Each { id, has_values, to, of, body } => Stmt::Each { id, has_values, to: f(&to), of: f(&of), body: list(body, f) },
        Stmt::Switch { id, e, cases } => {
            let e = f(&e);
            Stmt::Switch { id, e, cases: cases.into_iter().map(|c| Case { tests: c.tests.iter().map(&mut *f).collect(), body: list(c.body, f), ..c }).collect() }
        }
        s => s,
    }
}

/// A value that is used one time, right after, goes back to where it is used.
fn inline(all: Vec<Stmt>) -> Vec<Stmt> {
    fn walk(list: &[Stmt], all: &[Stmt]) -> Vec<Stmt> {
        let mut out: Vec<Stmt> = Vec::new();
        for raw in list {
            let mut s = raw.clone();
            while let Some((i, _, value)) = out.last().and_then(temp_set) {
                let mut sets = 0;
                let uses = count(all, i, &mut sets);
                if (sets, uses) != (1, 1) {
                    break;
                }
                let mut is_done = false;
                let mut swap = |e: &E| {
                    map(e, &mut |x| {
                        if !matches!(*x, Expr::Temp(k) if k == i) {
                            return x;
                        }
                        is_done = true;
                        value.clone()
                    })
                };
                let next = match &s {
                    Stmt::If(c, a, b) => Stmt::If(truth(&swap(c)), a.clone(), b.clone()),
                    Stmt::Switch { id, e, cases } => Stmt::Switch { id: id.clone(), e: swap(e), cases: cases.clone() },
                    Stmt::Set(to, e) => {
                        let to = if matches!(**to, Expr::Temp(_)) { to.clone() } else { swap(to) };
                        Stmt::Set(to, swap(e))
                    }
                    Stmt::Do(e) => Stmt::Do(swap(e)),
                    Stmt::Return(Some(e)) => Stmt::Return(Some(swap(e))),
                    Stmt::Throw(e) => Stmt::Throw(swap(e)),
                    Stmt::Each { id, has_values, to, of, body } => Stmt::Each { id: id.clone(), has_values: *has_values, to: to.clone(), of: swap(of), body: body.clone() },
                    _ => break,
                };
                if !is_done {
                    break;
                }
                out.pop();
                s = next;
            }
            out.push(match s {
                Stmt::If(c, a, b) => Stmt::If(c, walk(&a, all), walk(&b, all)),
                Stmt::Switch { id, e, cases } => Stmt::Switch { id, e, cases: cases.into_iter().map(|c| Case { body: walk(&c.body, all), ..c }).collect() },
                Stmt::Block(id, body) => Stmt::Block(id, walk(&body, all)),
                Stmt::Each { id, has_values, to, of, body } => Stmt::Each { id, has_values, to, of, body: walk(&body, all) },
                Stmt::Loop(mut l) => {
                    l.body = walk(&l.body, all);
                    Stmt::Loop(l)
                }
                s => s,
            });
        }
        out
    }
    walk(&all, &all)
}
