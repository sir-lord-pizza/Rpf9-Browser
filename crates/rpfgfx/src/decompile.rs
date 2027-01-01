//! Writes the scripts of a menu as code. Works like the end of `src/lib/gfx/decompile.ts` of the website.
use crate::abc::{Abc, Class, Method, Name, Trait, Value, listing, name_text, number_text, quoted};
use crate::expr::*;
use crate::flow::{Flow, Res};
use crate::polish::Polish;
use crate::write::{Names, print, write};
use std::collections::BTreeSet;

pub struct ScriptFile {
    pub name: String,
    pub folder: String,
    pub full: String,
    pub is_interface: bool,
    pub base: String,
    /// Functions that show as instructions, because they could not be turned into code.
    pub listed: usize,
    pub text: String,
    pub instructions: String,
}

fn value_text(v: &Value) -> String {
    match v {
        Value::Undefined => "undefined".into(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_text(*n),
        Value::Text(s) => quoted(s),
    }
}

/// The code of one function, or why there is none.
struct Opened<'a> {
    method: &'a Method,
    names: Names<'a>,
    list: Res<Vec<Stmt>>,
}

struct Writer<'a> {
    abc: &'a Abc,
    used: BTreeSet<String>,
    raw: Vec<String>,
    listed: usize,
}

impl<'a> Writer<'a> {
    fn ty(&mut self, n: Option<&Name>) -> String {
        if let Some(n) = n {
            if let Some(ns) = n.ns.as_ref().filter(|ns| !ns.name.is_empty() && ns.kind == 22) {
                self.used.insert(format!("{}.{}", ns.name, n.name));
            }
            for a in &n.args {
                self.ty(Some(a));
            }
        }
        name_text(n)
    }

    fn open(&mut self, index: usize, title: &str) -> Option<Opened<'a>> {
        let abc = self.abc;
        let method = abc.methods.get(index)?;
        if let Some(body) = &method.body {
            self.raw.push(format!("// {title}"));
            match listing(abc, &body.code) {
                Ok(lines) => self.raw.extend(lines),
                Err(why) => self.raw.push(format!("// {why}")),
            }
            self.raw.push(String::new());
        }
        let mut flow = Flow::new(abc);
        let mut names = Names { method, types: Default::default() };
        let list = flow.run(method).and_then(|list| {
            let mut polish = Polish::new(method.params.len());
            let list = polish.run(list);
            names.types = polish.types(&list);
            write(&list, "", &names).map(|_| list)
        });
        self.used.append(&mut flow.used);
        self.listed += list.is_err() as usize;
        Some(Opened { method, names, list })
    }

    fn body(&self, x: &Opened, pad: &str, list: Option<&[Stmt]>) -> Vec<String> {
        let why = match (&x.list, list) {
            (Ok(all), part) => match write(part.unwrap_or(all), pad, &x.names) {
                Ok(lines) => return lines,
                Err(why) => why,
            },
            (Err(why), _) => why.clone(),
        };
        let mut lines = vec![format!("{pad}// This function shows as instructions: {why}.")];
        match listing(self.abc, x.method.body.as_ref().map_or(&[], |b| &b.code)) {
            Ok(list) => lines.extend(list.into_iter().map(|l| format!("{pad}// {l}"))),
            Err(why) => lines.push(format!("{pad}// {why}")),
        }
        lines
    }

    fn signature(&mut self, m: &Method) -> String {
        let skipped = m.params.len().saturating_sub(m.defaults.len());
        let mut params: Vec<String> = Vec::new();
        for (i, p) in m.params.iter().enumerate() {
            let value = i.checked_sub(skipped).and_then(|k| m.defaults.get(k)).map_or(String::new(), |d| format!(" = {}", value_text(d)));
            let name = m.param_names.get(i).filter(|n| !n.is_empty()).map_or_else(|| format!("arg{}", i + 1), |n| n.to_string());
            params.push(format!("{name}:{}{value}", self.ty(Some(p))));
        }
        if m.flags & 4 != 0 {
            params.push("...rest".into());
        }
        format!("({})", params.join(", "))
    }

    fn fields(&mut self, members: &mut Vec<String>, traits: &[Trait], values: &[(String, String)], is_static: bool) {
        let start = members.len();
        for t in traits.iter().filter(|t| t.kind == 0 || t.kind == 6) {
            let name = name_text(Some(&t.name));
            let given = values.iter().find(|v| v.0 == name).map(|v| v.1.clone());
            let value = given.or_else(|| t.value.as_ref().filter(|v| !matches!(v, Value::Undefined)).map(value_text)).filter(|v| !v.is_empty());
            let ty = self.ty(t.ty.as_ref());
            members.push(format!("        {}{} {name}:{ty}{};", words(t, is_static), if t.kind == 6 { "const" } else { "var" }, value.map_or(String::new(), |v| format!(" = {v}"))));
        }
        if members.len() > start {
            members.push(String::new());
        }
    }

    fn functions(&mut self, members: &mut Vec<String>, traits: &[Trait], is_static: bool, is_interface: bool) {
        for t in traits.iter().filter(|t| t.kind != 4) {
            let Some((index, method)) = t.method.and_then(|i| Some((i, self.abc.methods.get(i)?))) else { continue };
            let what = match t.kind {
                2 => "get ",
                3 => "set ",
                _ => "",
            };
            let signature = self.signature(method);
            let head = format!("function {what}{}{signature}:{}", name_text(Some(&t.name)), self.ty(method.returns.as_ref()));
            if is_interface {
                members.push(format!("        {head};"));
                continue;
            }
            if method.body.is_none() {
                members.extend([format!("        {}native {head};", words(t, is_static)), String::new()]);
                continue;
            }
            let Some(x) = self.open(index, &head) else { continue };
            members.push(format!("        {}{head} {{", words(t, is_static)));
            members.extend(self.body(&x, "            ", None));
            members.extend(["        }".into(), String::new()]);
        }
    }
}

fn words(t: &Trait, is_static: bool) -> String {
    let access = match t.name.ns.as_ref() {
        Some(ns) if ns.kind == 22 || ns.kind == 8 && !ns.name.contains('/') => "public",
        Some(ns) if matches!(ns.kind, 24 | 26) => "protected",
        Some(ns) if ns.kind == 5 => "private",
        _ => "internal",
    };
    format!("{}{access} {}{}", if t.attributes & 2 != 0 { "override " } else { "" }, if is_static { "static " } else { "" }, if t.attributes & 1 != 0 { "final " } else { "" })
}

/// The first values of fields. The compiler puts them at the start of the constructor or of the setup of the class.
fn take_values(x: &Opened, traits: &[Trait], is_static: bool) -> (Vec<(String, String)>, Vec<Stmt>) {
    let Ok(list) = &x.list else { return Default::default() };
    let fields: Vec<String> = traits.iter().filter(|t| t.kind == 0 || t.kind == 6).map(|t| name_text(Some(&t.name))).collect();
    let mut values: Vec<(String, String)> = Vec::new();
    for s in list {
        let Stmt::Set(to, e) = s else { break };
        let Expr::Get(o, name) = &**to else { break };
        let is_own = matches!(**o, Expr::Scope | Expr::Local(0));
        let is_bound = some(e, &|x| matches!(x, Expr::Temp(_)) || matches!(x, Expr::Local(i) if *i != 0 || is_static));
        if !fields.contains(name) || values.iter().any(|v| v.0 == *name) || !is_own || is_bound {
            break;
        }
        values.push((name.clone(), print(e, 1, Some(&x.names))));
    }
    let is_super = |s: &Stmt| matches!(s, Stmt::Do(e) if matches!(&**e, Expr::Call(f, _) if matches!(**f, Expr::Super)));
    if !is_static && list.iter().position(is_super).is_none_or(|at| at < values.len()) {
        return (Vec::new(), list.clone());
    }
    let rest = list[values.len()..].to_vec();
    (values, rest)
}

pub fn class_file(abc: &Abc, c: &Class) -> ScriptFile {
    let mut w = Writer { abc, used: BTreeSet::new(), raw: Vec::new(), listed: 0 };
    let folder = c.name.ns.as_ref().map_or(String::new(), |ns| ns.name.to_string());
    let name = c.name.name.to_string();
    let is_interface = c.flags & 4 != 0;
    let mut members = Vec::new();

    let setup = w.open(c.static_init, "static setup");
    let ctor = if is_interface { None } else { w.open(c.init, &format!("function {name}")) };
    let (fixed, fixed_rest) = setup.as_ref().map(|x| take_values(x, &c.static_traits, true)).unwrap_or_default();
    let (own, own_rest) = ctor.as_ref().map(|x| take_values(x, &c.traits, false)).unwrap_or_default();
    w.fields(&mut members, &c.static_traits, &fixed, true);
    w.fields(&mut members, &c.traits, &own, false);
    if let Some(x) = setup.filter(|x| x.list.is_err() || !fixed_rest.is_empty()) {
        members.push("        {".into());
        members.extend(w.body(&x, "            ", Some(&fixed_rest)));
        members.extend(["        }".into(), String::new()]);
    }
    if let Some(x) = ctor {
        members.push(format!("        public function {name}{} {{", w.signature(x.method)));
        members.extend(w.body(&x, "            ", if own.is_empty() { None } else { Some(&own_rest) }));
        members.extend(["        }".into(), String::new()]);
    }
    w.functions(&mut members, &c.static_traits, true, is_interface);
    w.functions(&mut members, &c.traits, false, is_interface);
    while members.last().is_some_and(String::is_empty) {
        members.pop();
    }

    let base = c.base.as_ref().filter(|b| &*b.name != "Object").map_or(String::new(), |b| w.ty(Some(b)));
    let faces = c.interfaces.iter().map(|n| w.ty(Some(n))).collect::<Vec<_>>().join(", ");
    let kind = match () {
        _ if is_interface => "interface".to_owned(),
        _ => format!("{}{}class", if c.flags & 2 != 0 { "final " } else { "" }, if c.flags & 1 == 0 { "dynamic " } else { "" }),
    };
    let with = |word: &str, text: &str| if text.is_empty() { String::new() } else { format!(" {word} {text}") };
    let extend = if is_interface { with("extends", &faces) } else { with("extends", &base) + &with("implements", &faces) };
    let imports: Vec<String> = w.used.iter().filter(|u| u.rsplit_once('.').map_or("", |p| p.0) != folder).map(|u| format!("    import {u};")).collect();
    let mut lines = vec![format!("package{} {{", with("", &folder).replacen("  ", " ", 1))];
    if !imports.is_empty() {
        lines.extend(imports);
        lines.push(String::new());
    }
    lines.push(format!("    public {kind} {name}{extend} {{"));
    lines.extend(members);
    lines.extend(["    }".into(), "}".into(), String::new()]);
    let space = c.base.as_ref().and_then(|b| b.ns.as_ref()).map_or("", |ns| &ns.name);
    ScriptFile {
        full: if folder.is_empty() { name.clone() } else { format!("{folder}.{name}") },
        base: if base.is_empty() || space.is_empty() { base } else { format!("{space}.{}", c.base.as_ref().map_or("", |b| &b.name)) },
        name,
        folder,
        is_interface,
        listed: w.listed,
        text: lines.join("\n"),
        instructions: w.raw.join("\n"),
    }
}
