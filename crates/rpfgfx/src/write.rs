//! Writes the code of a function as text.
use crate::abc::{Method, number_text};
use crate::expr::*;
use crate::flow::{Res, is_native};
use crate::polish::leaves;
use std::collections::{HashMap, HashSet};

/// What the locals of a function are called, and the types that are known.
pub struct Names<'a> {
    pub method: &'a Method,
    pub types: HashMap<usize, String>,
}

impl Names<'_> {
    fn local(&self, i: usize) -> String {
        let (count, flags) = (self.method.params.len(), self.method.flags);
        match i {
            0 => "this".into(),
            _ if i <= count => self.method.param_names.get(i - 1).filter(|n| !n.is_empty()).map_or_else(|| format!("arg{i}"), |n| n.to_string()),
            _ if i == count + 1 && flags & 4 != 0 => "rest".into(),
            _ if i == count + 1 && flags & 1 != 0 => "arguments".into(),
            _ => format!("loc{i}"),
        }
    }

    fn is_own(&self, i: usize) -> bool {
        let count = self.method.params.len();
        i > count && !(i == count + 1 && self.method.flags & 5 != 0)
    }
}

/// `least` is how strong the signs around it are, which says when brackets are needed.
pub fn print(e: &E, least: i32, names: Option<&Names>) -> String {
    let p = |e: &E, least: i32| print(e, least, names);
    let wrap = |own: i32, s: String| if own < least { format!("({s})") } else { s };
    let list = |l: &[E]| l.iter().map(|x| p(x, 2)).collect::<Vec<_>>().join(", ");
    let object = |e: &E| if matches!(**e, Expr::Num(_)) { format!("({})", p(e, 0)) } else { p(e, 18) };
    let local = |i: usize| names.map_or_else(|| format!("loc{i}"), |n| n.local(i));
    match &**e {
        Expr::Text(s) => s.clone(),
        Expr::Num(v) => wrap(if *v < 0. { 14 } else { 20 }, number_text(*v)),
        Expr::Local(i) => local(*i),
        Expr::Temp(i) => format!("temp{}", i + 1),
        Expr::Scope => "this".into(),
        Expr::Super => "super".into(),
        Expr::Un(op, a) => wrap(14, format!("{op}{}", p(a, 14))),
        Expr::Bin(op, a, b) => {
            let own = level(op);
            wrap(own, format!("{} {op} {}", p(a, own), p(b, own + 1)))
        }
        Expr::Cond(c, a, b) => wrap(2, format!("{} ? {} : {}", p(c, 3), p(a, 2), p(b, 2))),
        Expr::Get(o, n) if matches!(**o, Expr::Scope) => n.clone(),
        Expr::Get(o, n) => format!("{}.{n}", object(o)),
        Expr::At(o, key) => format!("{}[{}]", object(o), p(key, 0)),
        Expr::Call(f, args) if matches!(&**f, Expr::Text(s) if s == "delete") => wrap(14, format!("delete {}", args.first().map_or(String::new(), |a| p(a, 14)))),
        Expr::Call(f, args) => format!("{}({})", p(f, 18), list(args)),
        Expr::New(f, args) => format!("new {}({})", p(f, 19), list(args)),
        Expr::List(items, of) => format!("{}[{}]", of.as_ref().map_or(String::new(), |of| format!("new <{of}>")), list(items)),
        Expr::Object(pairs) if pairs.is_empty() => "{}".into(),
        Expr::Object(pairs) => format!("{{ {} }}", pairs.iter().map(|(k, v)| format!("{}: {}", p(k, 2), p(v, 2))).collect::<Vec<_>>().join(", ")),
        Expr::Set(to, value) => {
            let is_known = match (&**to, &**value) {
                (Expr::Local(i), Expr::To(ty, _)) => names.and_then(|n| n.types.get(i)).is_some_and(|t| t == ty),
                (_, Expr::To(..)) => true,
                _ => false,
            };
            let value = if is_known { plain(value) } else { value.clone() };
            if let Expr::Bin(op @ ("+" | "-"), a, b) = &*value {
                if matches!(**b, Expr::Num(1.)) && same(&plain(a), to) && !acts(to) {
                    return wrap(15, format!("{op}{op}{}", p(to, 15)));
                }
            }
            wrap(1, format!("{} = {}", p(to, 15), p(&value, 1)))
        }
        Expr::Step(op, to) => wrap(15, format!("{}{op}", p(to, 15))),
        Expr::To(ty, a) if ty != "Object" && is_native(ty) => format!("{ty}({})", p(a, 0)),
        Expr::To(_, a) => p(a, least),
        Expr::More(o, i) => format!("hasNext({}, {})", local(*o), local(*i)),
        Expr::Next(has_values, o, i) => format!("next{}({}, {})", if *has_values { "Value" } else { "Name" }, p(o, 0), p(i, 0)),
    }
}

struct Writer<'a> {
    names: &'a Names<'a>,
    out: Vec<String>,
    declared: HashSet<String>,
    labels: HashMap<String, String>,
}

pub fn write(list: &[Stmt], indent: &str, names: &Names) -> Res<Vec<String>> {
    let mut w = Writer { names, out: Vec::new(), declared: HashSet::new(), labels: HashMap::new() };
    w.write(list, indent, "", "")?;
    Ok(w.out)
}

impl Writer<'_> {
    fn p(&self, e: &E, least: i32) -> String {
        print(e, least, Some(self.names))
    }

    fn set(&mut self, to: &E, given: &E) -> String {
        let params = &self.names.method.params;
        let ty = match **to {
            Expr::Local(0) => None,
            Expr::Local(i) if i <= params.len() => Some(params[i - 1].name.to_string()),
            Expr::Local(i) => self.names.types.get(&i).cloned(),
            _ => None,
        };
        let e = match &**given {
            _ if ty.as_deref() == Some("Boolean") => truth(given),
            Expr::To(own, _) if Some(own) == ty.as_ref() => plain(given),
            _ => given.clone(),
        };
        let place = self.p(to, 15);
        let is_own = match **to {
            Expr::Local(i) => self.names.is_own(i),
            Expr::Temp(_) => true,
            _ => false,
        };
        if is_own && self.declared.insert(place.clone()) {
            return format!("var {place}{} = {}", ty.filter(|t| !t.is_empty()).map_or(String::new(), |t| format!(":{t}")), self.p(&e, 1));
        }
        if let Expr::Bin(op, a, b) = &*e {
            if level(op) >= 5 && !matches!(level(op), 8 | 9) && same(&plain(a), to) && !acts(to) {
                if matches!(**b, Expr::Num(1.)) && matches!(*op, "+" | "-") {
                    return format!("{place}{op}{op}");
                }
                return format!("{place} {op}= {}", self.p(b, 1));
            }
        }
        format!("{place} = {}", self.p(&e, 1))
    }

    fn simple(&mut self, s: &Stmt) -> String {
        match s {
            Stmt::Set(to, e) => self.set(to, e),
            Stmt::Do(e) => self.p(e, 0),
            _ => String::new(),
        }
    }

    fn label_of(&mut self, id: &str) -> String {
        let next = format!("outer{}", self.labels.len() + 1);
        self.labels.entry(id.to_owned()).or_insert(next).clone()
    }

    fn label(&mut self, id: &str, at: usize, pad: &str) {
        if let Some(label) = self.labels.get(id) {
            self.out.insert(at, format!("{pad}{label}:"));
        }
    }

    /// `breaks` and `continues` are what a plain break and a plain continue would mean here.
    fn write(&mut self, list: &[Stmt], pad: &str, breaks: &str, continues: &str) -> Res<()> {
        for s in list {
            let open = self.out.len();
            let inner = format!("{pad}    ");
            match s {
                Stmt::Do(_) | Stmt::Set(..) => {
                    let text = self.simple(s);
                    self.out.push(format!("{pad}{text};"));
                }
                Stmt::Return(e) => self.out.push(format!("{pad}return{};", e.as_ref().map_or(String::new(), |e| format!(" {}", self.p(e, 0))))),
                Stmt::Throw(e) => self.out.push(format!("{pad}throw {};", self.p(e, 0))),
                Stmt::Jump(to) => {
                    let (kind, rest) = to.split_at(1);
                    let text = match kind {
                        _ if to == breaks => "break".into(),
                        _ if to == continues || *to == format!("n{continues}") => "continue".into(),
                        "l" => format!("continue {}", self.label_of(to)),
                        "n" => format!("continue {}", self.label_of(rest)),
                        "x" => format!("break {}", self.label_of(rest)),
                        "b" => format!("break {}", self.label_of(to)),
                        _ => return Err("a case of its switch goes on in another one that is not the next".into()),
                    };
                    self.out.push(format!("{pad}{text};"));
                }
                Stmt::If(c, a, b) => {
                    self.out.push(format!("{pad}if ({}) {{", self.p(c, 0)));
                    self.write(a, &inner, breaks, continues)?;
                    let mut rest = b;
                    while let [Stmt::If(c, a, b)] = &rest[..] {
                        self.out.push(format!("{pad}}} else if ({}) {{", self.p(c, 0)));
                        self.write(a, &inner, breaks, continues)?;
                        rest = b;
                    }
                    if !rest.is_empty() {
                        self.out.push(format!("{pad}}} else {{"));
                        self.write(rest, &inner, breaks, continues)?;
                    }
                    self.out.push(format!("{pad}}}"));
                }
                Stmt::Block(id, body) => {
                    self.out.push(format!("{pad}{{"));
                    self.write(body, &inner, breaks, continues)?;
                    self.out.push(format!("{pad}}}"));
                    self.label(id, open, pad);
                }
                Stmt::Loop(l) => {
                    let test = l.test.as_ref().map_or("true".into(), |c| self.p(c, 0));
                    self.out.push(match () {
                        _ if l.is_do => format!("{pad}do {{"),
                        _ if l.last.is_some() => String::new(),
                        _ => format!("{pad}while ({test}) {{"),
                    });
                    let at = self.out.len() - 1;
                    let first = l.first.as_ref().map_or(String::new(), |s| self.simple(s));
                    self.write(&l.body, &inner, &format!("x{}", l.id), &l.id)?;
                    if let Some(last) = &l.last {
                        let last = self.simple(last);
                        self.out[at] = format!("{pad}for ({first}; {test}; {last}) {{");
                    }
                    self.out.push(if l.is_do { format!("{pad}}} while ({test});") } else { format!("{pad}}}") });
                    self.label(&l.id, open, pad);
                }
                Stmt::Each { id, has_values, to, of, body } => {
                    let place = self.p(to, 15);
                    let own = if let Expr::Local(i) = **to { Some(i) } else { None };
                    let is_new = self.declared.insert(place.clone()) && own.is_some_and(|i| self.names.is_own(i));
                    let ty = own.and_then(|i| self.names.types.get(&i)).filter(|_| is_new).map_or(String::new(), |t| format!(":{t}"));
                    self.out.push(format!("{pad}for {}({}{place}{ty} in {}) {{", if *has_values { "each " } else { "" }, if is_new { "var " } else { "" }, self.p(of, 0)));
                    self.write(body, &inner, &format!("x{id}"), id)?;
                    self.out.push(format!("{pad}}}"));
                    self.label(id, open, pad);
                }
                Stmt::Switch { id, e, cases } => {
                    self.out.push(format!("{pad}switch ({}) {{", self.p(e, 0)));
                    let out = format!("x{id}");
                    for (i, c) in cases.iter().enumerate() {
                        let is_exit = matches!(&c.body[..], [Stmt::Jump(to)] if *to == out);
                        if c.tests.is_empty() && (!c.is_otherwise || is_exit) {
                            continue;
                        }
                        for t in &c.tests {
                            self.out.push(format!("{inner}case {}:", self.p(t, 0)));
                        }
                        if c.is_otherwise {
                            self.out.push(format!("{inner}default:"));
                        }
                        self.write(&c.body, &format!("{inner}    "), &out, continues)?;
                        if i + 1 == cases.len() && !c.body.is_empty() && !leaves(&c.body) {
                            self.out.push(format!("{inner}    break;"));
                        }
                    }
                    self.out.push(format!("{pad}}}"));
                    self.label(id, open, pad);
                }
            }
        }
        Ok(())
    }
}
