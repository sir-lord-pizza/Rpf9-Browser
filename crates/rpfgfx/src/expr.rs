//! The pieces of code that the decompiler works with. Works like the start of `src/lib/gfx/decompile.ts` of the website.
use std::rc::Rc;

pub type E = Rc<Expr>;

#[derive(Clone, Debug)]
pub enum Expr {
    Text(String),
    Num(f64),
    Local(usize),
    Temp(usize),
    /// The object that a name was found on: a bare name in the code.
    Scope,
    Super,
    Un(&'static str, E),
    Bin(&'static str, E, E),
    Cond(E, E, E),
    Get(E, String),
    At(E, E),
    Call(E, Vec<E>),
    New(E, Vec<E>),
    List(Vec<E>, Option<String>),
    Object(Vec<(E, E)>),
    Set(E, E),
    /// Adds or takes away one, after the value is used.
    Step(&'static str, E),
    To(String, E),
    More(usize, usize),
    /// The next name of an object, or its next value.
    Next(bool, E, E),
}

impl PartialEq for Expr {
    fn eq(&self, other: &Expr) -> bool {
        use Expr::*;
        match (self, other) {
            (Text(a), Text(b)) => a == b,
            (Num(a), Num(b)) => a == b || a.is_nan() && b.is_nan(),
            (Local(a), Local(b)) | (Temp(a), Temp(b)) => a == b,
            (Scope, Scope) | (Super, Super) => true,
            (Un(a, x), Un(b, y)) | (Step(a, x), Step(b, y)) => a == b && same(x, y),
            (Bin(a, x, v), Bin(b, y, w)) => a == b && same(x, y) && same(v, w),
            (Cond(a, b, c), Cond(x, y, z)) => same(a, x) && same(b, y) && same(c, z),
            (Get(a, n), Get(b, m)) => n == m && same(a, b),
            (At(a, b), At(x, y)) | (Set(a, b), Set(x, y)) => same(a, x) && same(b, y),
            (Call(f, a), Call(g, b)) | (New(f, a), New(g, b)) => same(f, g) && a == b,
            (List(a, x), List(b, y)) => x == y && a == b,
            (Object(a), Object(b)) => a == b,
            (To(a, x), To(b, y)) => a == b && same(x, y),
            (More(a, b), More(x, y)) => a == x && b == y,
            (Next(a, x, v), Next(b, y, w)) => a == b && same(x, y) && same(v, w),
            _ => false,
        }
    }
}

thread_local! {
    static YES: E = Rc::new(Expr::Text("true".into()));
    static NO: E = Rc::new(Expr::Text("false".into()));
}

// the same two values everywhere, because `not` only turns these around
pub fn yes() -> E {
    YES.with(Rc::clone)
}
pub fn no() -> E {
    NO.with(Rc::clone)
}
pub fn this() -> E {
    Rc::new(Expr::Local(0))
}
pub fn text(s: impl Into<String>) -> E {
    Rc::new(Expr::Text(s.into()))
}

pub fn level(op: &str) -> i32 {
    match op {
        "||" => 3,
        "&&" => 4,
        "|" => 5,
        "^" => 6,
        "&" => 7,
        "==" | "!=" | "===" | "!==" => 8,
        "<" | "<=" | ">" | ">=" | "in" | "instanceof" | "is" | "as" => 9,
        "<<" | ">>" | ">>>" => 10,
        "+" | "-" => 11,
        _ => 12,
    }
}

fn opposite(op: &str) -> Option<&'static str> {
    Some(match op {
        "==" => "!=",
        "!=" => "==",
        "===" => "!==",
        "!==" => "===",
        _ => return None,
    })
}

pub fn children(e: &Expr) -> Vec<&E> {
    use Expr::*;
    match e {
        Un(_, a) | To(_, a) | Get(a, _) | Step(_, a) => vec![a],
        Bin(_, a, b) | At(a, b) | Set(a, b) | Next(_, a, b) => vec![a, b],
        Cond(a, b, c) => vec![a, b, c],
        Call(f, list) | New(f, list) => std::iter::once(f).chain(list).collect(),
        List(list, _) => list.iter().collect(),
        Object(pairs) => pairs.iter().flat_map(|(a, b)| [a, b]).collect(),
        Text(_) | Num(_) | Local(_) | Temp(_) | Scope | Super | More(..) => Vec::new(),
    }
}

pub fn map(e: &E, f: &mut dyn FnMut(E) -> E) -> E {
    use Expr::*;
    let new = match &**e {
        Un(op, a) => Un(op, map(a, f)),
        To(ty, a) => To(ty.clone(), map(a, f)),
        Get(a, n) => Get(map(a, f), n.clone()),
        Step(op, a) => Step(op, map(a, f)),
        Bin(op, a, b) => Bin(op, map(a, f), map(b, f)),
        At(a, b) => At(map(a, f), map(b, f)),
        Set(a, b) => Set(map(a, f), map(b, f)),
        Next(value, a, b) => Next(*value, map(a, f), map(b, f)),
        Cond(a, b, c) => Cond(map(a, f), map(b, f), map(c, f)),
        Call(g, list) => Call(map(g, f), list.iter().map(|x| map(x, f)).collect()),
        New(g, list) => New(map(g, f), list.iter().map(|x| map(x, f)).collect()),
        List(list, of) => List(list.iter().map(|x| map(x, f)).collect(), of.clone()),
        Object(pairs) => Object(pairs.iter().map(|(a, b)| (map(a, f), map(b, f))).collect()),
        Text(_) | Num(_) | Local(_) | Temp(_) | Scope | Super | More(..) => return f(e.clone()),
    };
    f(Rc::new(new))
}

pub fn some(e: &Expr, test: &dyn Fn(&Expr) -> bool) -> bool {
    test(e) || children(e).into_iter().any(|c| some(c, test))
}

pub fn same(a: &E, b: &E) -> bool {
    Rc::ptr_eq(a, b) || **a == **b
}

pub fn acts(e: &Expr) -> bool {
    some(e, &|x| matches!(x, Expr::Call(..) | Expr::New(..) | Expr::Set(..) | Expr::Step(..) | Expr::More(..)))
}
pub fn makes(e: &Expr) -> bool {
    some(e, &|x| matches!(x, Expr::List(..) | Expr::Object(_)))
}
pub fn reads(e: &Expr) -> bool {
    some(e, &|x| match x {
        Expr::Get(o, _) => !matches!(**o, Expr::Super),
        _ => matches!(x, Expr::At(..) | Expr::Next(..)),
    })
}
pub fn uses_local(e: &Expr, i: usize) -> bool {
    some(e, &|x| matches!(x, Expr::Local(k) if *k == i))
}

pub fn not(e: E) -> E {
    match &*e {
        Expr::Un("!", a) => return a.clone(),
        Expr::Bin(op, a, b) => {
            if let Some(op) = opposite(op) {
                return Rc::new(Expr::Bin(op, a.clone(), b.clone()));
            }
        }
        _ => {}
    }
    match () {
        _ if Rc::ptr_eq(&e, &yes()) => no(),
        _ if Rc::ptr_eq(&e, &no()) => yes(),
        _ => Rc::new(Expr::Un("!", e)),
    }
}

pub fn truth(e: &E) -> E {
    match &**e {
        Expr::To(ty, a) if ty == "Boolean" => truth(a),
        Expr::Un("!", a) => not(truth(a)),
        Expr::Bin(op @ ("&&" | "||"), a, b) => Rc::new(Expr::Bin(op, truth(a), truth(b))),
        Expr::Cond(c, a, b) if same(a, &yes()) && same(b, &no()) => truth(c),
        Expr::Cond(c, a, b) if same(a, &no()) && same(b, &yes()) => not(truth(c)),
        _ => e.clone(),
    }
}

pub fn is_boolean(e: &Expr) -> bool {
    match e {
        Expr::Text(s) => s == "true" || s == "false",
        Expr::To(ty, _) => ty == "Boolean",
        Expr::Un(op, _) => *op == "!",
        Expr::Bin(op, a, b) => matches!(level(op), 8 | 9) && *op != "as" || level(op) < 5 && is_boolean(a) && is_boolean(b),
        _ => false,
    }
}

/// A value that goes into a place with a type needs no conversion in the text.
pub fn plain(e: &E) -> E {
    match &**e {
        Expr::To(ty, a) if ty == "Boolean" => truth(a),
        Expr::To(_, a) => plain(a),
        _ => e.clone(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub id: String,
    pub tests: Vec<E>,
    pub is_otherwise: bool,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    pub id: String,
    /// The test is at the end.
    pub is_do: bool,
    pub test: Option<E>,
    pub first: Option<Stmt>,
    pub last: Option<Stmt>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Do(E),
    Set(E, E),
    Return(Option<E>),
    Throw(E),
    Jump(String),
    If(E, Vec<Stmt>, Vec<Stmt>),
    Block(String, Vec<Stmt>),
    Loop(Box<Loop>),
    Each { id: String, has_values: bool, to: E, of: E, body: Vec<Stmt> },
    Switch { id: String, e: E, cases: Vec<Case> },
}

/// Every value in the code, also the ones in tests and in the head of a loop.
pub fn any_expr(list: &[Stmt], test: &dyn Fn(&Expr) -> bool) -> bool {
    let one = |e: &E| some(e, test);
    list.iter().any(|s| match s {
        Stmt::Do(e) | Stmt::Throw(e) => one(e),
        Stmt::Set(to, e) => one(to) || one(e),
        Stmt::Return(e) => e.as_ref().is_some_and(one),
        Stmt::Jump(_) => false,
        Stmt::If(c, a, b) => one(c) || any_expr(a, test) || any_expr(b, test),
        Stmt::Block(_, body) => any_expr(body, test),
        Stmt::Loop(l) => l.test.as_ref().is_some_and(one) || any_expr(l.first.as_slice(), test) || any_expr(l.last.as_slice(), test) || any_expr(&l.body, test),
        Stmt::Each { to, of, body, .. } => one(to) || one(of) || any_expr(body, test),
        Stmt::Switch { e, cases, .. } => one(e) || cases.iter().any(|c| c.tests.iter().any(one) || any_expr(&c.body, test)),
    })
}

pub fn has_jump(list: &[Stmt]) -> bool {
    list.iter().any(|s| match s {
        Stmt::Jump(_) => true,
        Stmt::If(_, a, b) => has_jump(a) || has_jump(b),
        Stmt::Block(_, body) | Stmt::Each { body, .. } => has_jump(body),
        Stmt::Loop(l) => has_jump(l.first.as_slice()) || has_jump(l.last.as_slice()) || has_jump(&l.body),
        Stmt::Switch { cases, .. } => cases.iter().any(|c| has_jump(&c.body)),
        _ => false,
    })
}
