//! Reads the compiled scripts of a menu (ActionScript 3). Works like `src/lib/gfx/abc.ts` of the website.
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

#[derive(Clone, Debug, PartialEq)]
pub struct Namespace {
    pub kind: u8,
    pub name: Arc<str>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    pub kind: u8,
    pub name: Arc<str>,
    pub ns: Option<Namespace>,
    /// Parts that the code gives while it runs.
    pub runtime_name: bool,
    pub runtime_ns: bool,
    pub args: Vec<Name>,
}

#[derive(Clone, Debug)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Text(Arc<str>),
}

#[derive(Clone, Debug)]
pub struct Method {
    pub params: Vec<Name>,
    pub returns: Option<Name>,
    pub flags: u8,
    pub defaults: Vec<Value>,
    pub param_names: Vec<Arc<str>>,
    pub body: Option<Body>,
}

#[derive(Clone, Debug)]
pub struct Trait {
    pub name: Name,
    pub kind: u8,
    pub attributes: u8,
    pub ty: Option<Name>,
    pub value: Option<Value>,
    /// The place of its function in the list of all functions.
    pub method: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: Name,
    pub base: Option<Name>,
    pub flags: u8,
    pub interfaces: Vec<Name>,
    pub init: usize,
    pub traits: Vec<Trait>,
    pub static_init: usize,
    pub static_traits: Vec<Trait>,
}

#[derive(Clone, Debug)]
pub struct Body {
    pub code: Vec<u8>,
    pub exceptions: usize,
}

#[derive(Debug, Default)]
pub struct Abc {
    pub ints: Vec<f64>,
    pub uints: Vec<f64>,
    pub doubles: Vec<f64>,
    pub strings: Vec<Arc<str>>,
    pub names: Vec<Option<Name>>,
    pub methods: Vec<Method>,
    pub classes: Vec<Class>,
}

struct Bytes<'a> {
    d: &'a [u8],
    at: usize,
}

const SHORT: &str = "the script ends too early";

impl<'a> Bytes<'a> {
    fn u8(&mut self) -> Result<u8> {
        self.at += 1;
        self.d.get(self.at - 1).copied().context(SHORT)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let out = self.at.checked_add(n).and_then(|end| self.d.get(self.at..end)).context(SHORT)?;
        self.at += n;
        Ok(out)
    }
    fn number(&mut self) -> Result<u32> {
        let mut v = 0u64;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            v += ((b & 127) as u64) << shift;
            if b < 128 {
                break;
            }
        }
        Ok(v as u32)
    }
    fn index(&mut self) -> Result<usize> {
        Ok(self.number()? as usize)
    }
    fn many<T>(&mut self, mut read: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        (0..self.number()?).map(|_| read(self)).collect()
    }
    /// A list whose first value is not in the file.
    fn pool<T>(&mut self, first: T, mut read: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut out = vec![first];
        for _ in 1..self.number()?.max(1) {
            out.push(read(self)?);
        }
        Ok(out)
    }
}

fn get<T: Clone>(list: &[T], i: usize) -> Result<T> {
    list.get(i).cloned().context("the script points to something that is not there")
}

fn any() -> Name {
    Name { kind: 7, name: "*".into(), ..Name::default() }
}

impl Abc {
    fn constant(&self, spaces: &[Option<Namespace>], index: usize, kind: u8) -> Result<Value> {
        Ok(match kind {
            3 => Value::Number(get(&self.ints, index)?),
            4 => Value::Number(get(&self.uints, index)?),
            6 => Value::Number(get(&self.doubles, index)?),
            1 => Value::Text(get(&self.strings, index)?),
            10 | 11 => Value::Bool(kind == 11),
            12 => Value::Null,
            0 => Value::Undefined,
            _ => Value::Text(spaces.get(index).and_then(|s| s.as_ref()).map_or("".into(), |s| s.name.clone())),
        })
    }

    fn name(&self, i: usize) -> Result<Name> {
        get(&self.names, i)?.context("something in the script has no name")
    }

    fn traits(&self, r: &mut Bytes, spaces: &[Option<Namespace>]) -> Result<Vec<Trait>> {
        r.many(|r| {
            let name = self.name(r.index()?)?;
            let k = r.u8()?;
            let mut out = Trait { name, kind: k & 15, attributes: k >> 4, ty: None, value: None, method: None };
            r.number()?;
            let index = r.index()?;
            if out.kind == 0 || out.kind == 6 {
                out.ty = get(&self.names, index)?;
                let v = r.index()?;
                if v > 0 {
                    let kind = r.u8()?;
                    out.value = Some(self.constant(spaces, v, kind)?);
                }
            } else if out.kind != 4 {
                out.method = Some(index);
            }
            if out.attributes & 4 != 0 {
                r.many(Bytes::number)?;
            }
            Ok(out)
        })
    }
}

pub fn read_abc(d: &[u8]) -> Result<Abc> {
    let r = &mut Bytes { d, at: 4 };
    let ints = r.pool(0., |r| Ok(r.number()? as i32 as f64))?;
    let uints = r.pool(0., |r| Ok(r.number()? as f64))?;
    let doubles = r.pool(f64::NAN, |r| Ok(f64::from_le_bytes(r.take(8)?.try_into()?)))?;
    let strings: Vec<Arc<str>> = r.pool("".into(), |r| {
        let n = r.index()?;
        Ok(String::from_utf8_lossy(r.take(n)?).as_ref().into())
    })?;
    let spaces = r.pool(None, |r| Ok(Some(Namespace { kind: r.u8()?, name: get(&strings, r.index()?)? })))?;
    let sets = r.pool(Vec::new(), |r| r.many(|r| get(&spaces, r.index()?)))?;
    let mut generic = Vec::new();
    let mut at = 0;
    let names = r.pool(None, |r| {
        at += 1;
        let kind = r.u8()?;
        let mut out = Name { kind, ..Name::default() };
        let named = |r: &mut Bytes| -> Result<Arc<str>> {
            let i = r.index()?;
            if i > 0 { get(&strings, i) } else { Ok("*".into()) }
        };
        match kind {
            7 | 13 => {
                out.ns = get(&spaces, r.index()?)?;
                out.name = named(r)?;
            }
            15 | 16 => (out.name, out.runtime_ns) = (named(r)?, true),
            17 | 18 => (out.runtime_name, out.runtime_ns) = (true, true),
            9 | 14 => {
                out.name = named(r)?;
                let set = get(&sets, r.index()?)?;
                out.ns = if let [one] = &set[..] { one.clone() } else { None };
            }
            27 | 28 => {
                r.number()?;
                out.runtime_name = true;
            }
            29 => generic.push((at, r.index()?, r.many(Bytes::index)?)),
            _ => bail!("a name of unknown kind {kind}"),
        }
        Ok(Some(out))
    })?;
    let mut abc = Abc { ints, uints, doubles, strings, names, ..Abc::default() };
    for (at, base, args) in generic {
        let args = args.into_iter().map(|a| Ok(get(&abc.names, a)?.unwrap_or_else(any))).collect::<Result<Vec<_>>>()?;
        let base = get(&abc.names, base)?;
        if let Some(out) = &mut abc.names[at] {
            (out.name, out.ns, out.args) = (base.as_ref().map_or("*".into(), |b| b.name.clone()), base.and_then(|b| b.ns), args);
        }
    }

    abc.methods = r.many(|r| {
        let n = r.number()?;
        let returns = get(&abc.names, r.index()?)?;
        let params = (0..n).map(|_| Ok(get(&abc.names, r.index()?)?.unwrap_or_else(any))).collect::<Result<Vec<_>>>()?;
        r.number()?;
        let flags = r.u8()?;
        let one = |r: &mut Bytes| {
            let index = r.index()?;
            let kind = r.u8()?;
            abc.constant(&spaces, index, kind)
        };
        let defaults = if flags & 8 != 0 { r.many(one)? } else { Vec::new() };
        let param_names = if flags & 128 != 0 { params.iter().map(|_| get(&abc.strings, r.index()?)).collect::<Result<_>>()? } else { Vec::new() };
        Ok(Method { params, returns, flags, defaults, param_names, body: None })
    })?;
    r.many(|r| {
        r.number()?;
        for _ in 0..r.number()? * 2 {
            r.number()?;
        }
        Ok(())
    })?;
    let count = r.number()?;
    let mut classes = Vec::new();
    for _ in 0..count {
        let name = abc.name(r.index()?)?;
        let base = get(&abc.names, r.index()?)?;
        let flags = r.u8()?;
        if flags & 8 != 0 {
            r.number()?;
        }
        let interfaces = r.many(|r| abc.name(r.index()?))?;
        classes.push(Class { name, base, flags, interfaces, init: r.index()?, traits: abc.traits(r, &spaces)?, static_init: 0, static_traits: Vec::new() });
    }
    for c in &mut classes {
        c.static_init = r.index()?;
        c.static_traits = abc.traits(r, &spaces)?;
    }
    r.many(|r| {
        r.number()?;
        abc.traits(r, &spaces)
    })?;
    let bodies = r.many(|r| {
        let method = r.index()?;
        for _ in 0..4 {
            r.number()?;
        }
        let size = r.index()?;
        let code = r.take(size)?.to_vec();
        let exceptions = r.many(|r| (0..5).try_for_each(|_| r.number().map(drop)))?.len();
        abc.traits(r, &spaces)?;
        Ok((method, Body { code, exceptions }))
    })?;
    for (method, body) in bodies {
        abc.methods.get_mut(method).context("a function that is not there")?.body = Some(body);
    }
    abc.classes = classes;
    Ok(abc)
}

const TABLE: &str = "01 bkpt,02 nop,03 throw,04 getsuper n,05 setsuper n,06 dxns s,07 dxnslate,08 kill u,09 label,0c ifnlt j,0d ifnle j,0e ifngt j,0f ifnge j,10 jump j,11 iftrue j,12 iffalse j,13 ifeq j,14 ifne j,15 iflt j,16 ifle j,17 ifgt j,18 ifge j,19 ifstricteq j,1a ifstrictne j,1b lookupswitch w,1c pushwith,1d popscope,1e nextname,1f hasnext,20 pushnull,21 pushundefined,23 nextvalue,24 pushbyte b,25 pushshort u,26 pushtrue,27 pushfalse,28 pushnan,29 pop,2a dup,2b swap,2c pushstring s,2d pushint i,2e pushuint U,2f pushdouble d,30 pushscope,31 pushnamespace u,32 hasnext2 u u,40 newfunction u,41 call u,42 construct u,43 callmethod u u,44 callstatic u u,45 callsuper n u,46 callproperty n u,47 returnvoid,48 returnvalue,49 constructsuper u,4a constructprop n u,4c callproplex n u,4e callsupervoid n u,4f callpropvoid n u,53 applytype u,55 newobject u,56 newarray u,57 newactivation,58 newclass u,59 getdescendants n,5a newcatch u,5d findpropstrict n,5e findproperty n,5f finddef n,60 getlex n,61 setproperty n,62 getlocal u,63 setlocal u,64 getglobalscope,65 getscopeobject b,66 getproperty n,67 getouterscope u,68 initproperty n,6a deleteproperty n,6c getslot u,6d setslot u,6e getglobalslot u,6f setglobalslot u,70 convert_s,71 esc_xelem,72 esc_xattr,73 convert_i,74 convert_u,75 convert_d,76 convert_b,77 convert_o,78 checkfilter,80 coerce n,81 coerce_b,82 coerce_a,83 coerce_i,84 coerce_d,85 coerce_s,86 astype n,87 astypelate,88 coerce_u,89 coerce_o,90 negate,91 increment,92 inclocal u,93 decrement,94 declocal u,95 typeof,96 not,97 bitnot,a0 add,a1 subtract,a2 multiply,a3 divide,a4 modulo,a5 lshift,a6 rshift,a7 urshift,a8 bitand,a9 bitor,aa bitxor,ab equals,ac strictequals,ad lessthan,ae lessequals,af greaterthan,b0 greaterequals,b1 instanceof,b2 istype n,b3 istypelate,b4 in,c0 increment_i,c1 decrement_i,c2 inclocal_i u,c3 declocal_i u,c4 negate_i,c5 add_i,c6 subtract_i,c7 multiply_i,d0 getlocal0,d1 getlocal1,d2 getlocal2,d3 getlocal3,d4 setlocal0,d5 setlocal1,d6 setlocal2,d7 setlocal3,ef debug b u b u,f0 debugline u,f1 debugfile s,f2 bkptline u";

static OPS: LazyLock<HashMap<u8, (&str, Vec<&str>)>> = LazyLock::new(|| {
    TABLE
        .split(',')
        .filter_map(|x| {
            let mut parts = x.split(' ');
            let code = u8::from_str_radix(parts.next()?, 16).ok()?;
            Some((code, (parts.next()?, parts.collect())))
        })
        .collect()
});

#[derive(Clone, Debug)]
pub struct Instruction {
    pub at: i64,
    pub next: i64,
    pub op: &'static str,
    pub args: Vec<i64>,
    pub targets: Vec<i64>,
}

pub fn instructions(code: &[u8]) -> Result<Vec<Instruction>> {
    let r = &mut Bytes { d: code, at: 0 };
    let far = |r: &mut Bytes| -> Result<i64> {
        let b = r.take(3)?;
        Ok((i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as i64)
    };
    let mut out = Vec::new();
    while r.at < code.len() {
        let start = r.at;
        let byte = r.u8()?;
        let Some((op, kinds)) = OPS.get(&byte) else { bail!("an unknown instruction 0x{byte:x}") };
        let (mut args, mut targets) = (Vec::new(), Vec::new());
        for kind in kinds {
            match *kind {
                "b" => args.push(r.u8()? as i8 as i64),
                "j" => {
                    let to = far(r)?;
                    targets.push(to + r.at as i64);
                }
                "w" => {
                    targets.push(start as i64 + far(r)?);
                    for _ in 0..r.number()? as u64 + 1 {
                        targets.push(start as i64 + far(r)?);
                    }
                }
                _ => args.push(r.number()? as i64),
            }
        }
        out.push(Instruction { at: start as i64, next: r.at as i64, op, args, targets });
    }
    Ok(out)
}

/// A number as JavaScript writes it.
pub fn number_text(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0. { "Infinity" } else { "-Infinity" }.into();
    }
    if v == 0. {
        return "0".into();
    }
    if (1e-6..1e21).contains(&v.abs()) {
        return format!("{v}");
    }
    let text = format!("{v:e}");
    match text.split_once('e') {
        Some((digits, power)) if !power.starts_with('-') => format!("{digits}e+{power}"),
        _ => text,
    }
}

/// A text as JavaScript writes it in code.
pub fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

pub fn name_text(n: Option<&Name>) -> String {
    let Some(n) = n else { return "*".into() };
    let own = if n.runtime_name { "[given by the code]" } else { &n.name };
    if n.args.is_empty() { own.to_owned() } else { format!("{own}.<{}>", n.args.iter().map(|a| name_text(Some(a))).collect::<Vec<_>>().join(", ")) }
}

pub fn listing(abc: &Abc, code: &[u8]) -> Result<Vec<String>> {
    let one = |i: Instruction| {
        let kinds = OPS[&code[i.at as usize]].1.iter().filter(|k| !matches!(**k, "j" | "w"));
        let mut all: Vec<String> = i
            .args
            .iter()
            .zip(kinds)
            .map(|(v, kind)| {
                let at = *v as usize;
                let missing = || "undefined".to_owned();
                match *kind {
                    "n" => name_text(abc.names.get(at).and_then(|n| n.as_ref())),
                    "s" => abc.strings.get(at).map_or_else(missing, |s| quoted(s)),
                    "i" => abc.ints.get(at).map_or_else(missing, |v| number_text(*v)),
                    "U" => abc.uints.get(at).map_or_else(missing, |v| number_text(*v)),
                    "d" => abc.doubles.get(at).map_or_else(missing, |v| number_text(*v)),
                    _ => v.to_string(),
                }
            })
            .collect();
        all.extend(i.targets.iter().map(|t| format!("{t:04x}")));
        format!("{:04x}  {:<15} {}", i.at, i.op, all.join(", ")).trim_end().to_owned()
    };
    Ok(instructions(code)?.into_iter().map(one).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_like_in_javascript() {
        let list = [1., -0.5, 0., -0., 1e21, 1.5e-7, 123456789012345680000., f64::NAN, 0.1];
        assert_eq!(list.map(number_text), ["1", "-0.5", "0", "0", "1e+21", "1.5e-7", "123456789012345680000", "NaN", "0.1"]);
        assert_eq!(quoted("a\"b\n\u{1}"), "\"a\\\"b\\n\\u0001\"");
    }

    #[test]
    fn jumps_know_where_they_go() {
        let list = instructions(&[0x10, 1, 0, 0, 0x02, 0x24, 0xFF, 0x10, 0xF4, 0xFF, 0xFF]).unwrap();
        assert_eq!((list[0].targets[0], list[2].args[0], list[3].targets[0]), (5, -1, -1));
        assert!(instructions(&[0xFE]).is_err() && instructions(&[0x10, 1]).is_err());
    }
}
