//! Script programs as C-like text (from vicerpf's src/decompile.rs, commit 8f56fb0b).
//!
//! The VM is a stack machine of 8-byte cells. A function runs from its `enter` (or, with no arguments and no
//! locals, from where it is called) to the next function. Each instruction's stack effect is read from its
//! interpreter case (`FX`; the type-sized ones from the type record's size, +0x70). Calls take their callee's
//! argument cells (its `enter`) and result cells (its returns); a virtual call takes the result count every
//! method it can reach agrees on (the type's vtable at +0x58, its interface map at +0x60, the types derived from
//! it by their base at +0x20). What no instruction states (a builtin method's results, the default value of a
//! builtin type, an element of an array of structs) is solved from the package: a function is consistent only
//! when each instruction is reached at one depth and each return leaves its result cells, so one unknown in a
//! function is often fixed by it, and the next round sees more.
//!
//! A function then becomes blocks, each block's stack code becomes statements and expressions, and the blocks
//! become `if`/`else`, `while`, `switch`, `break` and `continue` from dominators and post-dominators; what does
//! not fit gets a label and a `goto`. A function with an instruction of no known effect comes out as its listing.

use crate::script::{Ins, Program, NAMES};
use anyhow::{bail, Result};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::rc::Rc;
use vicerpf_core::hash::{joaat, murmur3_lo};

const BASE: u64 = 0x5000_0000;
const ENTER: [usize; 3] = [131, 132, 398];

// ---- instructions --------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct I {
    at: usize,
    op: usize,
    len: usize,
    o: [u8; 16],
}

impl I {
    fn b(&self, k: usize) -> usize {
        self.o[k] as usize
    }
    fn w(&self, k: usize) -> usize {
        u16::from_le_bytes([self.o[k], self.o[k + 1]]) as usize
    }
    fn d(&self, k: usize) -> u32 {
        u32::from_le_bytes(self.o[k..k + 4].try_into().unwrap())
    }
    fn kind(&self) -> char {
        match self.op {
            156 | 157 => 'J',
            158 => 'W',
            159..=196 => 'B',
            144..=146 => 'R',
            505 => 'T',
            _ => 'S',
        }
    }
    fn target(&self) -> Option<usize> {
        let imm = match self.op {
            157 | 160 | 163 => self.o[0] as i8 as i64,
            156 | 159..=196 => self.d(0) as i32 as i64,
            _ => return None,
        };
        usize::try_from(self.at as i64 + 2 + imm).ok()
    }
    fn name(&self) -> String {
        if NAMES[self.op].is_empty() { format!("op{}", self.op) } else { NAMES[self.op].to_string() }
    }
}

fn walk(p: &Program, from: usize, to: usize) -> Vec<Option<I>> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        match p.decode(at) {
            Ok((op, len, o)) => {
                out.push(Some(I { at, op, len, o }));
                at += len;
            }
            Err(_) => {
                out.push(None);
                at += 2;
            }
        }
    }
    out
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}
fn u64_at(d: &[u8], o: usize) -> u64 {
    d.get(o..o + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
}
fn ptr(p: u64) -> Option<usize> {
    (p >= BASE).then(|| (p - BASE) as usize)
}
fn cells(n: usize) -> i32 {
    n.div_ceil(8) as i32
}

// ---- stack effects read from the interpreter's cases ---------------------------------------------------------

/// Each opcode's net change in cells: a number, or a sum of terms in its operand bytes (b<k> a byte, w<k> a
/// u16 at byte k, cells(..) that many bytes in cells). Empty: not known, or by type, call or solve.
const FX: [&str; 530] = include!("decompile_fx.in");

#[derive(Clone, Copy)]
enum Term {
    One,
    B(usize),
    W(usize),
    CellsB(usize),
    CellsW(usize),
}

fn formulas() -> &'static Vec<Option<Vec<(i32, Term)>>> {
    static F: std::sync::OnceLock<Vec<Option<Vec<(i32, Term)>>>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        FX.iter()
            .map(|f| {
                if f.is_empty() {
                    return None;
                }
                let s = f.replace(' ', "");
                let mut terms = Vec::new();
                let mut rest = s.as_str();
                while !rest.is_empty() {
                    let (sign, r) = match rest.as_bytes()[0] {
                        b'-' => (-1, &rest[1..]),
                        b'+' => (1, &rest[1..]),
                        _ => (1, rest),
                    };
                    let end = r[1..].find(['+', '-']).map_or(r.len(), |k| k + 1);
                    let (t, next) = r.split_at(end);
                    rest = next;
                    let (num, var) = t.split_once('*').map_or((t, None), |(n, v)| (n, Some(v)));
                    let c = sign * num.parse::<i32>().ok()?;
                    let term = match var {
                        None => Term::One,
                        Some(v) => {
                            let inner = v.strip_prefix("cells(").and_then(|x| x.strip_suffix(')'));
                            let (cl, v) = inner.map_or((false, v), |x| (true, x));
                            let k: usize = v[1..].parse().ok()?;
                            match (cl, &v[..1]) {
                                (false, "b") => Term::B(k),
                                (false, "w") => Term::W(k),
                                (true, "b") => Term::CellsB(k),
                                (true, "w") => Term::CellsW(k),
                                _ => return None,
                            }
                        }
                    };
                    terms.push((c, term));
                }
                Some(terms)
            })
            .collect()
    })
}

fn formula(i: &I) -> Option<i32> {
    // a global stored from the stack: at least one cell
    if i.op == 459 {
        return Some(-cells(i.w(5)).max(1));
    }
    if i.op == 138 {
        return builtin_method(i).map(|m| m.2 as i32 - m.1 as i32);
    }
    let f = formulas()[i.op].as_ref()?;
    Some(f.iter().map(|(c, t)| c * match *t {
        Term::One => 1,
        Term::B(k) => i.b(k) as i32,
        Term::W(k) => i.w(k) as i32,
        Term::CellsB(k) => cells(i.b(k)),
        Term::CellsW(k) => cells(i.w(k)),
    }).sum())
}

/// A method of a built-in type: its name, the cells it takes and gives, and whether it is static.
type Method = (&'static str, u8, u8, bool);

/// The engine's built-in types by their number. The executable registers them when it starts, with hashes of the names:
/// joaat for a method, MurmurHash3 for a type. The names are .NET's that have those hashes.
const BUILTINS: &[(usize, &str, &[Method])] = include!("builtins.in");

fn builtin(ty: usize) -> Option<&'static (usize, &'static str, &'static [Method])> {
    BUILTINS.binary_search_by_key(&ty, |b| b.0).ok().map(|k| &BUILTINS[k])
}
fn builtin_name(ty: usize) -> String {
    builtin(ty).map_or(format!("builtin{ty}"), |b| b.1.to_string())
}
fn method_name(i: &I) -> String {
    format!("{}.{}", builtin_name(i.b(1)), builtin_method(i).map_or(format!("m{}", i.b(0)), |m| m.0.trim_start_matches('.').to_string()))
}
fn builtin_method(i: &I) -> Option<&'static Method> {
    builtin(i.b(1))?.2.get(i.b(0))
}

/// Type-sized opcodes: the change for a type of `c` cells.
fn typed(op: usize, c: i32) -> Option<i32> {
    Some(match op {
        375 => -(1 + c), // a struct stored through an address
        379 => 0,
        150 => 1 - c, // box
        371 => c - 1, // unbox.any
        _ => return None,
    })
}

/// A stack effect no instruction states: one integer per shape, solved over the package.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Key {
    /// a virtual call of a slot of a type (program hash, type index, slot): its result cells
    Virt(u32, u32, u16),
    /// a virtual call through a token no type resolves (calling program, token, slot)
    VirtTok(u32, u32, u16),
    /// a virtual call of a builtin type's slot
    VirtBuiltin(u32, u16),
    /// a builtin method (method, type) or an opcode by its operand bytes: its whole effect
    Builtin(u8, u8),
    Op(u16, u64),
    /// an element of an array of structs, per site (program hash, code offset)
    Elem(u32, u32),
}

// ---- the package ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Code(u32, u32),
    Abstract,
    Builtin,
}

/// Names for constants: the joaat and the 64-bit MurmurHash3 of a known string, and text labels with their text.
#[derive(Default)]
pub struct Consts {
    pub joaat: HashMap<u32, String>,
    pub murmur64: HashMap<u64, String>,
    pub labels: HashMap<u32, String>,
}

/// A float; one too small to be meant as one is a whole number.
fn float(bits: u32) -> String {
    let f = f32::from_bits(bits);
    match f.is_subnormal() {
        true if bits >> 31 == 0 => bits.to_string(),
        true => format!("0x{bits:x}"),
        false => format!("{f:?}f"),
    }
}

fn name_code(methods: &mut HashMap<(u32, u32), u32>, at: (u32, u32), name: u32) {
    let had = methods.entry(at).or_insert(name);
    if *had != name {
        *had = 0;
    }
}

/// Whether a native's name is only its id (`_0x...`).
fn is_id(name: &str) -> bool {
    name.rsplit("::").next().is_some_and(|n| n.starts_with("_0x"))
}

/// The one-at-a-time hash of a name as it is written: method names have case.
fn joaat_exact(s: &str) -> u32 {
    let h = s.bytes().fold(0u32, |h, c| {
        let h = h.wrapping_add(c as u32);
        let h = h.wrapping_add(h << 10);
        h ^ (h >> 6)
    });
    let h = h.wrapping_add(h << 3);
    let h = h ^ (h >> 11);
    h.wrapping_add(h << 15)
}

/// A .NET type name as code has it: `System.Collections.Generic.Dictionary`2+Enumerator<int, bool>` is
/// `Dictionary.Enumerator<int, bool>`.
fn short_type(name: &str) -> String {
    let (mut out, mut word) = (String::new(), String::new());
    for c in name.chars().chain(['\0']) {
        match c {
            '.' => word.clear(),
            c if c.is_alphanumeric() || c == '_' || c == '`' => word.push(c),
            c => {
                out.push_str(word.split('`').next().unwrap_or(""));
                word.clear();
                match c {
                    '+' => out.push('.'),
                    '\0' => {}
                    c => out.push(c),
                }
            }
        }
    }
    out
}

fn may_be_hash(v: i32) -> bool {
    v.unsigned_abs() >= 0x10000
}

/// Numbers that can be a hash.
#[derive(Debug, Default, PartialEq)]
pub struct Constants {
    pub short: BTreeSet<u32>,
    pub long: BTreeSet<u64>,
}

fn constants(p: &Program) -> Constants {
    let mut out = Constants::default();
    for i in walk(p, 0, p.size).iter().flatten() {
        match i.op {
            46 if may_be_hash(i.d(0) as i32) => drop(out.short.insert(i.d(0))),
            235 => out.short.extend([i.d(0), i.d(4)].into_iter().filter(|v| may_be_hash(*v as i32))),
            48 => drop(out.long.insert(long(&i.o))),
            236 => out.long.extend([long(&i.o), long(&i.o[8..])]),
            _ => {}
        }
    }
    out
}

/// Whether an expression does something: the name of a hash looks like a call, but is only a number.
fn calls(t: &str) -> bool {
    t.replace("joaat(\"", "").replace("murmur64(\"", "").contains('(')
}

fn long(o: &[u8]) -> u64 {
    u64::from_le_bytes(o[..8].try_into().unwrap())
}

/// A 64-bit constant: `murmur64("name")` when it is the hash of a known name, else the number.
fn konst64(v: u64, c: &Consts) -> String {
    c.murmur64.get(&v).map_or_else(|| format!("0x{v:x}"), |n| format!("murmur64(\"{n}\")"))
}

/// The numbers in the code of a program that can be a hash, of 32 bits and of 64.
pub fn constants_of(d: &[u8]) -> Result<Constants> {
    Ok(constants(&Program::new(d)?))
}

/// Whether `name` reads as one that a script can use.
pub fn is_name(name: &str) -> bool {
    name.len() >= 3 && name.bytes().any(|b| b.is_ascii_alphabetic()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@.:-".contains(&b))
}

/// Whether `name` can stand for the constant `h`: it reads as a name and has that hash. Name lists also hold other
/// hashes, and names no one checked.
pub fn names_constant(h: u32, name: &str) -> bool {
    name.len() < 64 && is_name(name) && joaat(name) == h
}

/// A 32-bit constant as it reads best: `joaat("name")` when it is the hash of a known name, else the number, and with its
/// text when it is a text label, a float when its bits are a short one (-1082130432 is -1.0f), else the number.
pub fn konst(v: i32, c: Option<&Consts>) -> String {
    let u = v as u32;
    if may_be_hash(v) {
        let name = c.and_then(|c| c.joaat.get(&u)).map(|n| format!("joaat(\"{n}\")"));
        if let Some(t) = c.and_then(|c| c.labels.get(&u)) {
            let cut = if t.chars().nth(60).is_some() { "..." } else { "" };
            let t: String = t.chars().take(60).collect::<String>().replace("*/", "* /").replace(['\r', '\n'], " ");
            return format!("{} /* \"{t}{cut}\" */", name.unwrap_or_else(|| v.to_string()));
        }
        if let Some(n) = name {
            return n;
        }
        let f = f32::from_bits(u);
        if f.is_finite() && (1e-3..1e7).contains(&f.abs()) {
            let t = format!("{f:?}");
            if t.trim_start_matches('-').len() <= 8 {
                return format!("{t}f");
            }
        }
    }
    v.to_string()
}

/// An entry's name without `.zscript`, its folders apart by `/`.
fn entry_path(name: &str) -> String {
    let n = name.replace('\\', "/");
    let end = n.len().saturating_sub(".zscript".len());
    if n.get(end..).is_some_and(|x| x.eq_ignore_ascii_case(".zscript")) { n[..end].to_string() } else { n }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The name each program has in the text: its file name up to the first dot. Where several share that (`shared` and
/// `shared.story000`), each has its whole file name, and where that is shared too, its hash after it.
fn shown(paths: &[String], hashes: &[u32]) -> Vec<String> {
    fn stem(p: &str) -> &str {
        file_name(p).split('.').next().unwrap_or(p)
    }
    let alone = |of: fn(&str) -> &str, p: &str| paths.iter().filter(|x| of(x).eq_ignore_ascii_case(of(p))).count() == 1;
    paths.iter().zip(hashes).map(|(p, h)| match p {
        p if alone(stem, p) => stem(p).to_string(),
        p if alone(file_name, p) => file_name(p).to_string(),
        p => format!("{}_{h:08x}", file_name(p)),
    }).collect()
}

/// A virtual method as its type states it: the cells it takes and gives, and the hash of its name.
#[derive(Clone, Copy)]
struct Stated {
    takes: u8,
    gives: u8,
    name: u32,
}

/// Every program of a script archive, with what one needs from the others: function signatures, types, vtables.
pub struct Package<'a> {
    progs: Vec<Program<'a>>,
    /// per program: the name the text shows ([`shown`]), one of its own
    names: Vec<String>,
    by_hash: HashMap<u32, usize>,
    /// per program: each function's first and last-plus-one code offsets
    funcs: Vec<Vec<(usize, usize)>>,
    /// (program hash, code offset) -> (argument cells, result cells)
    sig: HashMap<(u32, u32), (u8, u8)>,
    sub: HashMap<(u32, u32), Vec<(u32, u32)>>,
    imp: HashMap<(u32, u32), Vec<(u32, u32, u32)>>,
    /// (program hash, type, virtual slot) -> what the type's methods state of it
    stated: HashMap<(u32, u32, u16), Stated>,
    solved: HashMap<Key, i32>,
    /// per entry given to `new`: its program, or why it has none
    slots: Vec<std::result::Result<usize, String>>,
    /// (program hash, code offset) -> the hash of the method's name, 0 where methods of several names share the code
    methods: HashMap<(u32, u32), u32>,
    /// (program hash, type) -> its name
    type_names: HashMap<(u32, u32), String>,
    /// a method's name by its hash
    method_names: HashMap<u32, String>,
    natives: HashMap<u32, String>,
    /// the handler addresses the programs call
    called: HashSet<u32>,
    consts: Consts,
}

impl<'a> Package<'a> {
    /// The programs (name, bytes). Solves the package's unknown stack effects.
    pub fn new(entries: &'a [(String, Vec<u8>)]) -> Self {
        let mut pk = Self::parse(entries);
        pk.index();
        pk.solve();
        pk
    }

    fn parse(entries: &'a [(String, Vec<u8>)]) -> Self {
        let mut progs = Vec::new();
        let mut paths = Vec::new();
        let mut slots = Vec::new();
        for (n, d) in entries {
            slots.push(match Program::new(d) {
                Ok(p) => {
                    progs.push(p);
                    paths.push(entry_path(n));
                    Ok(progs.len() - 1)
                }
                Err(e) => Err(format!("{e:#}")),
            });
        }
        let names = shown(&paths, &progs.iter().map(|p| p.hash).collect::<Vec<_>>());
        let by_hash = progs.iter().enumerate().map(|(i, p)| (p.hash, i)).collect();
        Package { progs, names, by_hash, funcs: Vec::new(), sig: HashMap::new(), sub: HashMap::new(), imp: HashMap::new(), stated: HashMap::new(), solved: HashMap::new(), slots, methods: HashMap::new(), type_names: HashMap::new(), method_names: HashMap::new(), natives: HashMap::new(), called: HashSet::new(), consts: Consts::default() }
    }

    /// Names natives by their handler's address. An address means something in one build of the game only: a table
    /// that lacks more than 1 in 20 of the addresses these programs call is another build's, and is not used. A table
    /// added later only names what the ones before have no name for.
    pub fn add_natives(&mut self, table: HashMap<u32, String>) -> bool {
        let found = self.called.iter().filter(|a| table.contains_key(a)).count();
        if found * 20 < self.called.len() * 19 {
            return false;
        }
        for (at, name) in table {
            match self.natives.entry(at) {
                Entry::Vacant(e) => {
                    e.insert(name);
                }
                Entry::Occupied(mut e) => {
                    if is_id(e.get()) && !is_id(&name) {
                        e.insert(name);
                    }
                }
            }
        }
        true
    }

    /// Names types and methods with one of OpenRage's lists, a hash and a name on each line, and says how many names it
    /// took: only those that have the hash.
    pub fn add_names(&mut self, list: &str) -> usize {
        let (mut types, mut n) = (HashMap::new(), 0);
        for l in list.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            let hash = |k: usize| f.get(k).and_then(|x| x.strip_prefix("0x")).and_then(|x| u64::from_str_radix(x, 16).ok());
            let Some(h) = hash(0) else { continue };
            match (f[0].len(), f.get(1), f.get(2)) {
                (18, _, Some(name)) if murmur3_lo(name.as_bytes()) == h => {
                    types.insert(h, short_type(name));
                    n += 1;
                }
                (10, Some(name), _) if joaat_exact(name) as u64 == h => {
                    self.method_names.insert(h as u32, name.trim_start_matches('.').to_string());
                    n += 1;
                }
                _ => {}
            }
        }
        for p in &self.progs {
            let mut taken: HashMap<&str, u32> = HashMap::new();
            for k in 0..p.ntypes as u32 {
                let Some(name) = types.get(&u64_at(p.d, p.types + 0x88 * k as usize + 0x10)) else { continue };
                // names are shown without their namespace: the second of two alike has its number too
                let shown = if taken.insert(name, k).is_some() { format!("{name}_T{k}") } else { name.clone() };
                self.type_names.insert((p.hash, k), shown);
            }
        }
        n
    }

    /// A function's name in the text: its code offset, and its method's name when that is known.
    fn function_name(&self, program: u32, at: usize) -> String {
        match self.methods.get(&(program, at as u32)).and_then(|h| self.method_names.get(h)) {
            Some(n) => format!("f_{at:x}_{n}"),
            None => format!("f_{at:x}"),
        }
    }

    /// A virtual method in the text: its type, and its name or its slot.
    fn virtual_name(&self, p: usize, tok: u32, slot: usize) -> String {
        let ty = self.tokname(p, tok);
        match self.resolve(p, tok).and_then(|t| self.states(t, slot)).and_then(|s| self.method_names.get(&s.name)) {
            Some(n) => format!("{ty}.{n}"),
            None => format!("{ty}_v{slot}"),
        }
    }

    /// How many different natives the programs call.
    pub fn called(&self) -> usize {
        self.called.len()
    }

    /// The name that each entry given to `new` has in the text; None for one that could not be read.
    pub fn shown_names(&self) -> Vec<Option<&str>> {
        self.slots.iter().map(|s| s.as_ref().ok().map(|&p| self.names[p].as_str())).collect()
    }

    /// How many programs could be read.
    pub fn programs(&self) -> usize {
        self.progs.len()
    }

    /// The constants of the program of entry `i` that may be the hash of a name.
    pub fn constants(&self, i: usize) -> Result<Constants> {
        Ok(constants(&self.progs[self.at(i)?]))
    }

    /// Names constants with `c` (see [`konst`]).
    pub fn set_consts(&mut self, c: Consts) {
        self.consts = c;
    }

    fn module_hash(&self, p: usize, m: usize) -> Option<u32> {
        let p = &self.progs[p];
        if m == 0 { Some(p.hash) } else { p.imports.get(m).copied() }
    }

    fn index(&mut self) {
        // functions start at an `enter`, and also where they are called, taken by ldftn or put in a vtable
        let mut extra: HashMap<u32, HashSet<usize>> = HashMap::new();
        let mut called = HashSet::new();
        for (pi, p) in self.progs.iter().enumerate() {
            for i in walk(p, 0, p.size).into_iter().flatten() {
                if i.op == 139 {
                    called.insert(i.d(0));
                }
                if matches!(i.op, 133 | 134 | 126) {
                    let t = if i.op == 134 { i.w(1) } else { i.d(1) as usize };
                    if let Some(h) = self.module_hash(pi, i.b(0)) {
                        extra.entry(h).or_default().insert(t);
                    }
                }
            }
            for k in 0..p.ntypes {
                let r = p.types + 0x88 * k;
                let (vt, cnt) = (u64_at(p.d, r + 0x58), u32_at(p.d, r + 0x7E) & 0xFFFF);
                let Some(vt) = ptr(vt) else { continue };
                for s in 0..cnt as usize {
                    if u32_at(p.d, vt + 8 * s + 4) == 0 {
                        extra.entry(p.hash).or_default().insert(u32_at(p.d, vt + 8 * s) as usize);
                    }
                }
            }
        }
        self.called = called;
        for (pi, p) in self.progs.iter().enumerate() {
            let none = HashSet::new();
            let ex = extra.get(&p.hash).unwrap_or(&none);
            let ins = walk(p, 0, p.size);
            let mut starts: BTreeSet<usize> = ins.iter().flatten().filter(|i| ENTER.contains(&i.op) || ex.contains(&i.at)).map(|i| i.at).collect();
            // code after a return that no branch of its function reaches is another function too (one the runtime
            // runs, such as a type's initializer: no `enter`, not called)
            let mut reach = 0;
            let mut added = Vec::new();
            for i in ins.iter().flatten() {
                if starts.contains(&i.at) {
                    reach = 0;
                }
                if let Some(t) = i.target() {
                    reach = reach.max(t);
                }
                if i.kind() == 'W' {
                    let ins = Ins { op: i.op, len: i.len, ops: i.o[..i.len - 2].to_vec() };
                    reach = reach.max(p.cases(i.at, &ins).ok().and_then(|c| c.into_iter().max()).unwrap_or(0));
                }
                let next = i.at + i.len;
                if matches!(i.kind(), 'R' | 'T') && next < p.size && reach < next && starts.insert(next) {
                    added.push(next);
                }
            }
            // ... unless that code branches back before it (dead code the compiler left after the return)
            for s in added {
                let end = starts.range(s + 1..).next().copied().unwrap_or(p.size);
                if walk(p, s, end).iter().flatten().any(|i| i.target().is_some_and(|t| t < s)) {
                    starts.remove(&s);
                }
            }
            let starts: Vec<usize> = starts.into_iter().collect();
            let mut f = Vec::new();
            for (k, &s) in starts.iter().enumerate() {
                f.push((s, starts.get(k + 1).copied().unwrap_or(p.size)));
            }
            for &(s, e) in &f {
                let body = walk(p, s, e);
                let Some(Some(first)) = body.first() else { continue };
                let argc = match first.op {
                    398 => first.b(0),
                    131 | 132 => first.b(0) >> 4,
                    _ => 0,
                };
                let rets: BTreeSet<usize> = body.iter().flatten().filter_map(|i| match i.op {
                    144 => Some(0),
                    145 => Some(1),
                    146 => Some(i.b(0)),
                    _ => None,
                }).collect();
                if rets.len() == 1 {
                    self.sig.insert((p.hash, s as u32), (argc as u8, *rets.first().unwrap() as u8));
                }
            }
            self.funcs.push(f);
            let _ = pi;
        }
        // types derived from each type, and the types implementing each interface (with their first slot for it)
        for (pi, p) in self.progs.iter().enumerate() {
            for k in 0..p.ntypes {
                let r = p.types + 0x88 * k;
                if let Some(b) = self.resolve(pi, u32_at(p.d, r + 0x20)) {
                    self.sub.entry(b).or_default().push((p.hash, k as u32));
                }
                // its methods: 32 bytes each, +0x12 the virtual slot, +0x14 the result cells, +0x15 the argument cells
                if let Some(ms) = ptr(u64_at(p.d, r + 0x28)) {
                    for m in p.d.get(ms..).unwrap_or(&[]).chunks_exact(0x20).take(u32_at(p.d, r + 0x30) as usize) {
                        let slot = u16::from_le_bytes([m[0x12], m[0x13]]);
                        let name = u32_at(m, 0);
                        if slot != u16::MAX {
                            self.stated.insert((p.hash, k as u32, slot), Stated { takes: m[0x15], gives: m[0x14] & 0x7F, name });
                        }
                        let at = u32_at(m, 4);
                        if at != u32::MAX {
                            name_code(&mut self.methods, (p.hash, at), name);
                        }
                    }
                }
                let (im, n) = (u64_at(p.d, r + 0x60), u32_at(p.d, r + 0x80) & 0xFFFF);
                let Some(im) = ptr(im) else { continue };
                for j in 0..n as usize {
                    if let Some(t) = self.resolve(pi, u32_at(p.d, im + 8 * j)) {
                        self.imp.entry(t).or_default().push((p.hash, k as u32, u32_at(p.d, im + 8 * j + 4)));
                    }
                }
            }
        }
        // a method that takes the place of another in a type's vtable has its name
        let mut over = Vec::new();
        for p in &self.progs {
            for k in 0..p.ntypes as u32 {
                let slots = u32_at(p.d, p.types + 0x88 * k as usize + 0x7E) & 0xFFFF;
                for slot in 0..slots as usize {
                    if let (Some(Slot::Code(h, at)), Some(s)) = (self.slot(p.hash, k, slot), self.states((p.hash, k), slot)) {
                        over.push(((h, at), s.name));
                    }
                }
            }
        }
        for (at, name) in over {
            name_code(&mut self.methods, at, name);
        }
    }

    /// (program hash, type index) of type token `tok` as program `p` sees it.
    fn resolve(&self, p: usize, tok: u32) -> Option<(u32, u32)> {
        if tok & 0x8000_0000 != 0 {
            return None;
        }
        let pr = &self.progs[p];
        if (tok as usize) < pr.ntypes {
            return Some((pr.hash, tok));
        }
        for (k, &(first, end)) in pr.ranges.iter().enumerate().skip(1) {
            if first <= tok && tok < end {
                let h = pr.imports[k];
                return self.by_hash.contains_key(&h).then_some((h, tok - first));
            }
        }
        None
    }

    fn type_cells(&self, p: usize, tok: u32) -> Option<i32> {
        let (h, i) = self.resolve(p, tok)?;
        let q = &self.progs[self.by_hash[&h]];
        Some(cells((u32_at(q.d, q.types + 0x88 * i as usize + 0x70) & 0xFFFF) as usize))
    }

    fn slot(&self, h: u32, i: u32, slot: usize) -> Option<Slot> {
        let q = &self.progs[*self.by_hash.get(&h)?];
        let r = q.types + 0x88 * i as usize;
        let (vt, cnt) = (ptr(u64_at(q.d, r + 0x58))?, (u32_at(q.d, r + 0x7E) & 0xFFFF) as usize);
        if slot >= cnt {
            return None;
        }
        let (lo, hi) = (u32_at(q.d, vt + 8 * slot), u32_at(q.d, vt + 8 * slot + 4));
        match hi {
            0 => Some(Slot::Code(h, lo)),
            0xFFFF_FFFF => Some(Slot::Abstract),
            0xFF => Some(Slot::Builtin),
            n if (n as usize) < q.imports.len() => Some(Slot::Code(q.imports[n as usize], lo)),
            _ => None,
        }
    }

    /// Every method a virtual call (token, slot) of program `p` can reach; None when one of them is not known.
    fn targets(&self, p: usize, tok: u32, slot: usize) -> Option<BTreeSet<(u32, u32)>> {
        let t = self.resolve(p, tok)?;
        let mut todo: Vec<((u32, u32), usize)> = match self.imp.get(&t) {
            Some(v) if !v.is_empty() => v.iter().map(|&(h, i, s)| ((h, i), s as usize + slot)).collect(),
            _ => vec![(t, slot)],
        };
        let (mut out, mut seen) = (BTreeSet::new(), HashSet::new());
        while let Some((ty, sl)) = todo.pop() {
            if !seen.insert((ty, sl)) {
                continue;
            }
            match self.slot(ty.0, ty.1, sl) {
                Some(Slot::Code(h, o)) => {
                    out.insert((h, o));
                }
                Some(Slot::Builtin) => return None,
                _ => {}
            }
            if let Some(s) = self.sub.get(&ty) {
                todo.extend(s.iter().map(|&u| (u, sl)));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// What the method of a virtual slot takes and gives, as the type or one it comes from states it.
    fn states(&self, mut ty: (u32, u32), slot: usize) -> Option<Stated> {
        for _ in 0..64 {
            if let Some(s) = self.stated.get(&(ty.0, ty.1, slot as u16)) {
                return Some(*s);
            }
            let q = *self.by_hash.get(&ty.0)?;
            let p = &self.progs[q];
            ty = self.resolve(q, u32_at(p.d, p.types + 0x88 * ty.1 as usize + 0x20))?;
        }
        None
    }

    /// The result cells every method a virtual call can reach agrees on.
    fn virt_ret(&self, p: usize, tok: u32, slot: usize) -> Option<i32> {
        if let Some((h, i)) = self.resolve(p, tok) {
            if let Some(Slot::Code(h, o)) = self.slot(h, i, slot) {
                if let Some(s) = self.sig.get(&(h, o)) {
                    return Some(s.1 as i32);
                }
            }
        }
        if let Some(s) = self.resolve(p, tok).and_then(|t| self.states(t, slot)) {
            return Some(s.gives as i32);
        }
        let ts = self.targets(p, tok, slot)?;
        let mut r = None;
        for t in ts {
            let v = self.sig.get(&t)?.1 as i32;
            if r.is_some_and(|x| x != v) {
                return None;
            }
            r = Some(v);
        }
        r
    }

    fn key(&self, p: usize, i: &I) -> Option<(Key, i32)> {
        Some(match i.op {
            135..=137 => {
                let (tok, slot) = vtok(i);
                let k = if tok & 0x8000_0000 != 0 {
                    Key::VirtBuiltin(tok & 0x3FFF_FFFF, slot as u16)
                } else if let Some((h, t)) = self.resolve(p, tok) {
                    Key::Virt(h, t, slot as u16)
                } else {
                    Key::VirtTok(self.progs[p].hash, tok, slot as u16)
                };
                (k, -(i.b(0) as i32))
            }
            138 => (Key::Builtin(i.o[0], i.o[1]), 0),
            367 | 369 | 98 | 376 => {
                let n = (i.len - 2).min(8);
                let mut b = [0u8; 8];
                b[..n].copy_from_slice(&i.o[..n]);
                (Key::Op(i.op as u16, u64::from_le_bytes(b)), 0)
            }
            387 => (Key::Elem(self.progs[p].hash, i.at as u32), 0),
            _ => return None,
        })
    }

    /// The net stack change of an instruction of program `p`, when it is known.
    fn net(&self, p: usize, i: &I) -> Option<i32> {
        match i.op {
            133 | 134 => {
                let t = if i.op == 133 { i.d(1) } else { i.w(1) as u32 };
                let (a, r) = *self.sig.get(&(self.module_hash(p, i.b(0))?, t))?;
                return Some(r as i32 - a as i32);
            }
            374 => return Some(0), // boxed where it is
            375 | 379 | 150 | 371 => return typed(i.op, self.type_cells(p, i.d(0))?),
            _ => {}
        }
        if let Some(v) = formula(i) {
            return Some(v);
        }
        if (135..=137).contains(&i.op) {
            let (tok, slot) = vtok(i);
            if let Some(r) = self.virt_ret(p, tok, slot) {
                return Some(r - i.b(0) as i32);
            }
        }
        let (k, base) = self.key(p, i)?;
        self.solved.get(&k).map(|v| v + base)
    }

    fn body(&self, p: usize, f: usize) -> Vec<Option<I>> {
        let (s, e) = self.funcs[p][f];
        walk(&self.progs[p], s, e)
    }

    /// One function walked with at most one shape of no known effect: the shape, what its joins say
    /// (value as numerator and denominator) and what its returns say.
    fn constraints(&self, p: usize, body: &[Option<I>], known: &HashMap<Key, i32>) -> Option<Found> {
        let ins: Vec<I> = body.iter().map(|x| x.as_ref().copied()).collect::<Option<_>>()?;
        let at: HashMap<usize, usize> = ins.iter().enumerate().map(|(k, i)| (i.at, k)).collect();
        let (first, last) = (ins[0].at, ins.last().map(|i| i.at + i.len)?);
        let mut depth: HashMap<usize, (i64, i64)> = HashMap::new();
        let mut todo = vec![(0usize, 0i64, 0i64)];
        let (mut open, mut hard, mut votes) = (None, Vec::new(), Vec::new());
        while let Some((mut k, mut a, mut n)) = todo.pop() {
            while k < ins.len() {
                let i = &ins[k];
                if let Some(&(a2, n2)) = depth.get(&i.at) {
                    if n != n2 {
                        hard.push((a2 - a, n - n2));
                    } else if a != a2 {
                        return None;
                    }
                    break;
                }
                depth.insert(i.at, (a, n));
                if i.kind() == 'R' {
                    let need = match i.op { 144 => 0, 145 => 1, _ => i.b(0) as i64 };
                    if n != 0 {
                        votes.push((need - a, n));
                    }
                    break;
                }
                let mut eff = None;
                if matches!(i.op, 133 | 134 | 374 | 375 | 379 | 150 | 371) || formula(i).is_some() {
                    eff = Some(self.net(p, i)?);
                } else {
                    let (kk, base) = self.key(p, i)?;
                    let mut rv = None;
                    if (135..=137).contains(&i.op) && !known.contains_key(&kk) {
                        let (tok, slot) = vtok(i);
                        rv = self.virt_ret(p, tok, slot);
                    }
                    if let Some(r) = rv {
                        eff = Some(r - i.b(0) as i32);
                    } else if let Some(v) = known.get(&kk) {
                        eff = Some(v + base);
                    } else {
                        if open.is_some_and(|o| o != kk) {
                            return None;
                        }
                        open = Some(kk);
                        a += base as i64;
                        n += 1;
                    }
                }
                if let Some(e) = eff {
                    a += e as i64;
                }
                match i.kind() {
                    'B' | 'J' => {
                        let t = i.target()?;
                        if !(first..last).contains(&t) {
                            return None;
                        }
                        let tk = *at.get(&t)?;
                        if i.kind() == 'J' {
                            k = tk;
                            continue;
                        }
                        todo.push((tk, a, n));
                    }
                    'W' => {
                        for t in self.cases(p, i)? {
                            todo.push((*at.get(&t)?, a, n));
                        }
                    }
                    'T' => break,
                    _ => {}
                }
                k += 1;
            }
        }
        Some((open?, hard, votes))
    }

    /// The cells of the value that instruction `i` takes off the stack as one: what comes right before it gave that.
    fn takes_whole(&self, p: usize, i: &I) -> Option<i32> {
        Some(match i.op {
            9 | 23..=30 | 396 | 121..=124 | 159..=164 => 1,
            10 | 31 => i.b(1) as i32,
            397 => i.w(2) as i32,
            491 | 493 => 2,
            73..=79 | 503 => i.b(0) as i32,
            415 | 417 => i.w(0) as i32,
            125 => cells(i.b(2)),
            // stores through an object, a pointer or an array: the value is on top
            99..=103 | 107 | 109..=111 | 113..=117 | 148 | 388..=391 => 1,
            104 | 112 | 118 => cells(i.b(1)),
            105 | 106 | 119 | 120 => i.b(1) as i32,
            392 => i.b(0) as i32,
            439 | 445 => cells(i.w(2)),
            375 => self.type_cells(p, i.d(0))?,
            150 => self.type_cells(p, i.d(0))?,
            _ => return None,
        })
    }

    fn cases(&self, p: usize, i: &I) -> Option<Vec<usize>> {
        let pr = &self.progs[p];
        let ins = Ins { op: i.op, len: i.len, ops: i.o[..i.len - 2].to_vec() };
        pr.cases(i.at, &ins).ok()
    }

    /// The shapes of function `f` of program `p` that no signature or type settles.
    fn open_keys(&self, p: usize, f: usize) -> Vec<Key> {
        let mut out = Vec::new();
        for i in self.body(p, f).iter().flatten() {
            if matches!(i.op, 133 | 134 | 374 | 375 | 379 | 150 | 371) || formula(i).is_some() {
                continue;
            }
            let Some((k, _)) = self.key(p, i) else { continue };
            if out.contains(&k) {
                continue;
            }
            let (tok, slot) = vtok(i);
            if !(135..=137).contains(&i.op) || self.virt_ret(p, tok, slot).is_none() {
                out.push(k);
            }
        }
        out
    }

    /// The size of an array's element as the instruction after it takes it. Not for calls: one that gives nothing may
    /// have the same instruction after it, which then takes an older value.
    fn hints(&self) -> HashMap<Key, i32> {
        let mut out = first_known();
        for p in 0..self.progs.len() {
            for f in 0..self.funcs[p].len() {
                for w in self.body(p, f).windows(2) {
                    let (Some(a), Some(b)) = (&w[0], &w[1]) else { continue };
                    if a.op != 387 {
                        continue;
                    }
                    let (Some(n), Some((k, _))) = (self.takes_whole(p, b), self.key(p, a)) else { continue };
                    // the array and the index come off
                    out.insert(k, n - 2);
                }
            }
        }
        out
    }

    /// The open element sizes of function `f`, when every array element it writes and every one with a known size agree.
    /// This is a guess, so it is only for what solving leaves open.
    fn guesses(&self, p: usize, f: usize, known: &HashMap<Key, i32>) -> Vec<(Key, i32)> {
        let body = self.body(p, f);
        let elems: Vec<Key> = body.iter().flatten().filter(|i| i.op == 387).filter_map(|i| Some(self.key(p, i)?.0)).collect();
        // the array and the index come off
        let written: BTreeSet<i32> = body.iter().flatten().filter(|i| i.op == 392).map(|i| i.b(0) as i32 - 2).collect();
        let read: BTreeSet<i32> = elems.iter().filter_map(|k| known.get(k).copied()).collect();
        if written.len() != 1 || read != written {
            return Vec::new();
        }
        elems.into_iter().filter(|k| !known.contains_key(k)).flat_map(|k| written.iter().map(move |&n| (k, n))).collect()
    }

    /// vicerpf walks every function each round. Only one with an open shape can say something, and it says the same
    /// until one of its shapes is solved, so only those are walked: a browser has one thread for this.
    fn solve(&mut self) {
        let mut known = self.hints();
        let mut open = Vec::new();
        for p in 0..self.progs.len() {
            for f in 0..self.funcs[p].len() {
                let keys = self.open_keys(p, f);
                if !keys.is_empty() {
                    let found = self.constraints(p, &self.body(p, f), &known);
                    open.push((p, f, keys, found));
                }
            }
        }
        let mut guessed = false;
        loop {
            for _ in 0..ROUNDS {
                // other functions use what is not an element too, so a guess may not settle that
                let found = open.iter().filter_map(|o| o.3.as_ref()).filter(|x| !guessed || matches!(x.0, Key::Elem(..)));
                let new = settle(found, &mut known);
                if new.is_empty() {
                    break;
                }
                self.walk_again(&mut open, &new, &known);
            }
            if guessed {
                break;
            }
            guessed = true;
            let new: HashMap<Key, i32> = open.iter().flat_map(|o| self.guesses(o.0, o.1, &known)).collect();
            known.extend(&new);
            self.walk_again(&mut open, &new.into_keys().collect(), &known);
        }
        self.solved = known;
    }

    fn walk_again(&self, open: &mut [(usize, usize, Vec<Key>, Option<Found>)], new: &HashSet<Key>, known: &HashMap<Key, i32>) {
        for (p, f, keys, found) in open {
            if keys.iter().any(|k| new.contains(k)) {
                *found = self.constraints(*p, &self.body(*p, *f), known);
            }
        }
    }

    /// The way vicerpf solves: every function in every round.
    #[cfg(test)]
    fn solve_all(&self) -> HashMap<Key, i32> {
        let mut known = self.solve_all_from(self.hints(), true);
        let new: Vec<_> = self.every().iter().flat_map(|&(p, f)| self.guesses(p, f, &known)).collect();
        known.extend(new);
        self.solve_all_from(known, false)
    }

    #[cfg(test)]
    fn solve_all_from(&self, mut known: HashMap<Key, i32>, shared: bool) -> HashMap<Key, i32> {
        for _ in 0..ROUNDS {
            let found: Vec<_> = self.every().iter().filter_map(|&(p, f)| self.constraints(p, &self.body(p, f), &known)).filter(|x| shared || matches!(x.0, Key::Elem(..))).collect();
            if settle(found.iter(), &mut known).is_empty() {
                break;
            }
        }
        known
    }

    #[cfg(test)]
    fn every(&self) -> Vec<(usize, usize)> {
        (0..self.progs.len()).flat_map(|p| (0..self.funcs[p].len()).map(move |f| (p, f))).collect()
    }

    /// The program of entry `i` of those given to `new`.
    fn at(&self, i: usize) -> Result<usize> {
        match self.slots.get(i) {
            Some(Ok(p)) => Ok(*p),
            Some(Err(e)) => bail!("{e}"),
            None => bail!("no such script program"),
        }
    }

    /// The program of entry `i`, as text; `only` keeps one function (its code offset).
    pub fn program(&self, i: usize, only: Option<usize>) -> Result<String> {
        let p = self.at(i)?;
        let mut out = String::new();
        let (mut done, mut listed) = (0, 0);
        let mut text = String::new();
        for f in 0..self.funcs[p].len() {
            if only.is_some_and(|o| o != self.funcs[p][f].0) {
                continue;
            }
            match self.function(p, f) {
                Ok((t, _)) => {
                    text.push_str(&t);
                    done += 1;
                }
                Err(e) => {
                    text.push_str(&self.listing(p, f, &e.to_string()));
                    listed += 1;
                }
            }
            text.push('\n');
        }
        if let Some(o) = only {
            if done + listed == 0 {
                bail!("{} has no function that starts at 0x{o:x}", self.names[p]);
            }
        } else {
            let pr = &self.progs[p];
            let _ = writeln!(out, "// program {:08x} ({}): {} functions, {} as code, {} as listings", pr.hash, self.names[p], done + listed, done, listed);
            let _ = writeln!(out);
        }
        out.push_str(&text);
        Ok(out)
    }

    fn listing(&self, p: usize, f: usize, why: &str) -> String {
        let pr = &self.progs[p];
        let mut s = format!("// f_{:x}: {why}; its listing:\n", self.funcs[p][f].0);
        for i in self.body(p, f) {
            match i {
                Some(i) => {
                    let ins = Ins { op: i.op, len: i.len, ops: i.o[..i.len - 2].to_vec() };
                    let t = pr.text(i.at, &ins, &self.natives).unwrap_or_else(|_| i.name());
                    let _ = writeln!(s, "//   {:7x}  {t}", i.at);
                }
                None => s.push_str("//   ??\n"),
            }
        }
        s
    }

    fn label(&self, h: u32) -> String {
        self.by_hash.get(&h).map_or(format!("{h:08x}"), |&i| self.names[i].clone())
    }

    fn tokname(&self, p: usize, tok: u32) -> String {
        if tok & 0x8000_0000 != 0 {
            return builtin_name((tok & 0x3FFF_FFFF) as usize);
        }
        match self.resolve(p, tok) {
            Some((h, i)) => {
                let name = self.type_names.get(&(h, i)).cloned().unwrap_or_else(|| format!("T{i}"));
                if h == self.progs[p].hash { name } else { format!("{}.{name}", self.label(h)) }
            }
            None => format!("tok{tok}"),
        }
    }

    fn modprefix(&self, p: usize, m: usize) -> String {
        if m == 0 { String::new() } else { self.module_hash(p, m).map_or(format!("m{m}."), |h| format!("{}.", self.label(h))) }
    }

    fn string(&self, p: usize, off: usize) -> Option<String> {
        string_at(&self.progs[p], off)
    }
}

/// A string literal of the data section, when it reads as one (the object's header is not fully known: the
/// text is looked for after it, UTF-16 first).
pub(crate) fn string_at(pr: &Program, off: usize) -> Option<String> {
    let o = pr.data + off;
    let raw = pr.d.get(o..(o + 0x200).min(pr.d.len()))?;
    for h in [0x10, 0x18, 0x20, 0x28, 0x14, 0x1C, 0xC, 8] {
        let s = raw.get(h..)?;
        let mut t: Vec<u8> = s.windows(2).position(|w| w == [0, 0]).map_or(s.to_vec(), |k| s[..k].to_vec());
        if t.len() % 2 == 1 {
            t.push(0);
        }
        let u: Vec<u16> = t.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        if let Ok(u) = String::from_utf16(&u) {
            if !u.is_empty() && u.chars().all(|c| (' '..'\x7f').contains(&c)) {
                return Some(u);
            }
        }
        let a = &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())];
        if a.len() >= 2 && a.iter().all(|&b| (32..0x7f).contains(&b)) {
            return Some(String::from_utf8_lossy(a).into_owned());
        }
    }
    None
}

/// A shape, what the joins of one function say of it, and what its returns say.
type Found = (Key, Vec<(i64, i64)>, Vec<(i64, i64)>);

const ROUNDS: usize = 12;

fn first_known() -> HashMap<Key, i32> {
    // op98 01 pushes the default value of builtin type 1: one cell (a hypothesis the depth check over the
    // package holds up; f_192a of 015c2a29d83811da makes a 3-argument builtin call from it and args 1-2)
    HashMap::from([(Key::Op(98, 1), 1)])
}

/// Adds the shapes that `found` agrees on to `known`, and says which.
fn settle<'f>(found: impl Iterator<Item = &'f Found>, known: &mut HashMap<Key, i32>) -> HashSet<Key> {
    let mut hardv: HashMap<Key, BTreeMap<(i64, i64), usize>> = HashMap::new();
    let mut votev: HashMap<Key, BTreeMap<(i64, i64), usize>> = HashMap::new();
    for (k, hard, votes) in found {
        for &(num, den) in hard {
            *hardv.entry(*k).or_default().entry(frac(num, den)).or_default() += 1;
        }
        for &(num, den) in votes {
            *votev.entry(*k).or_default().entry(frac(num, den)).or_default() += 1;
        }
    }
    let mut new = HashSet::new();
    let keys: BTreeSet<Key> = hardv.keys().chain(votev.keys()).copied().collect();
    for k in keys {
        if known.contains_key(&k) {
            continue;
        }
        let v = match hardv.get(&k) {
            Some(h) if !h.is_empty() => {
                if h.len() != 1 {
                    continue; // joins disagree: left open
                }
                *h.keys().next().unwrap()
            }
            _ => {
                let vs = &votev[&k];
                let (v, n) = vs.iter().max_by_key(|(v, n)| (**n, std::cmp::Reverse(**v))).map(|(v, n)| (*v, *n)).unwrap();
                if n < 2 && vs.len() > 1 {
                    continue;
                }
                v
            }
        };
        // a call cannot give less than nothing
        if v.0 < 0 && matches!(k, Key::Virt(..) | Key::VirtTok(..) | Key::VirtBuiltin(..)) {
            continue;
        }
        if v.1 == 1 {
            known.insert(k, v.0 as i32);
            new.insert(k);
        }
    }
    new
}

fn frac(num: i64, den: i64) -> (i64, i64) {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { a.abs() } else { gcd(b, a % b) }
    }
    let g = gcd(num, den).max(1);
    let (n, d) = (num / g, den / g);
    if d < 0 { (-n, -d) } else { (n, d) }
}

fn vtok(i: &I) -> (u32, usize) {
    match i.op {
        137 => (i.o[1] as u32 | 0x8000_0000, i.b(2)),
        136 => (i.o[1] as u32 | (i.o[2] as u32) << 8, i.b(3)),
        _ => (i.d(1), i.w(5)),
    }
}

// ---- expressions ---------------------------------------------------------------------------------------------

/// What an expression reads, or a statement writes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    /// an argument (true) or a local, by its byte
    Local(bool, usize),
    /// a static, or a global (true), of a module, by its byte
    Static(usize, bool, usize),
    /// a field of an object by its offset, or an element of an array
    Field(Option<usize>),
    Ptr,
    /// a temporary whose address is taken
    Temp(usize),
    /// a stack slot left by the block before
    Slot(usize),
    Any,
}
/// A place and its bytes.
type Read = (Place, usize);

impl Place {
    fn plus(self, off: usize) -> Place {
        match self {
            Place::Local(a, x) => Place::Local(a, x + off),
            Place::Static(m, g, x) => Place::Static(m, g, x + off),
            Place::Field(Some(x)) => Place::Field(Some(x + off)),
            p => p,
        }
    }
}

/// The arguments and locals whose address the function takes: a call or a pointer may change them, and what comes
/// after them, since how long they are is not known.
type Exposed = Vec<(bool, usize)>;

fn called_changes(r: &Read, exposed: &Exposed) -> bool {
    match r.0 {
        Place::Slot(_) => false,
        Place::Local(arg, at) => exposed.iter().any(|&(a, start)| a == arg && start < at + r.1),
        _ => true,
    }
}

fn store_changes(s: &Read, r: &Read, exposed: &Exposed) -> bool {
    let meet = |a: usize, b: usize| a < b + r.1 && b < a + s.1;
    match (s.0, r.0) {
        (_, Place::Slot(_)) => false,
        (Place::Any, _) | (_, Place::Any) => true,
        (Place::Local(a, x), Place::Local(b, y)) => a == b && meet(x, y),
        (Place::Static(m, g, x), Place::Static(n, h, y)) => (m, g) == (n, h) && meet(x, y),
        (Place::Field(Some(x)), Place::Field(Some(y))) => meet(x, y),
        (Place::Temp(x), Place::Temp(y)) => x == y,
        (Place::Field(None), Place::Field(None)) => true,
        (Place::Ptr, _) => called_changes(r, exposed),
        (_, Place::Ptr) => called_changes(s, exposed),
        _ => false,
    }
}

/// What a statement does to values read before it.
#[derive(Clone, Copy, Default)]
struct Effect {
    call: bool,
    store: Option<Read>,
}

struct E {
    t: String,
    /// precedence: 99 an atom, 98 a unary operator
    p: u8,
    /// calls a function (has side effects)
    fx: bool,
    op: Option<&'static str>,
    l: Option<X>,
    r: Option<X>,
    reads: Vec<Read>,
    /// what an address (`&x`) points at
    place: Option<Place>,
    /// the value a pointer points into, where it is: what is written through the pointer is seen here
    home: Option<Read>,
}
type X = Rc<E>;

impl E {
    fn at(&self, p: u8) -> String {
        if self.p >= p { self.t.clone() } else { format!("({})", self.t) }
    }
    /// What reading `len` bytes through this pointer reads.
    fn through(&self, off: usize, len: usize) -> Read {
        (self.place.map_or(Place::Ptr, |p| p.plus(off)), len)
    }
}

const MAX_READS: usize = 24;

fn make(t: String, p: u8, fx: bool, from: &[&X], more: &[Read]) -> E {
    let mut reads: Vec<Read> = Vec::new();
    for r in from.iter().flat_map(|x| x.reads.iter().chain(&x.home)).chain(more) {
        if !reads.contains(r) {
            reads.push(*r);
        }
    }
    if reads.len() > MAX_READS {
        reads = vec![(Place::Any, 1)];
    }
    E { t, p, fx, op: None, l: None, r: None, reads, place: None, home: None }
}
/// An expression made of others.
fn ex(t: String, p: u8, fx: bool, from: &[&X]) -> X {
    Rc::new(make(t, p, fx, from, &[]))
}
fn atom(t: impl Into<String>) -> X {
    ex(t.into(), 99, false, &[])
}
fn load(t: impl Into<String>, r: Read) -> X {
    Rc::new(make(t.into(), 99, false, &[], &[r]))
}
fn home(t: &str, r: Read) -> X {
    Rc::new(E { home: Some(r), ..make(t.to_string(), 99, false, &[], &[]) })
}
/// Another cell with the value `x` has now.
fn copy(x: &X) -> X {
    x.home.map_or(x.clone(), |r| load(x.t.clone(), r))
}
fn address(of: &str, place: Option<Place>, fx: bool, from: &[&X]) -> X {
    Rc::new(E { place, ..make(format!("&{of}"), 98, fx, from, &[]) })
}

fn prec(op: &str) -> u8 {
    match op {
        "||" => 2,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "==" | "!=" => 7,
        "<" | ">" | "<=" | ">=" => 8,
        "<<" | ">>" => 9,
        "+" | "-" => 10,
        _ => 11,
    }
}

fn binop(a: &X, op: &'static str, b: &X) -> X {
    let p = prec(op);
    Rc::new(E { op: Some(op), l: Some(a.clone()), r: Some(b.clone()), ..make(format!("{} {op} {}", a.at(p), b.at(p + 1)), p, a.fx || b.fx, &[a, b], &[]) })
}

/// An operation on numbers without a sign: one operand says so.
fn unsigned(a: &X, op: &'static str, b: &X, wide: bool) -> X {
    // compilers write a != 0 as a > 0 without a sign
    match op {
        ">" if b.t == "0" => return binop(a, "!=", b),
        "<=" if b.t == "0" => return binop(a, "==", b),
        _ => {}
    }
    if a.t.parse::<i64>().is_ok() { binop(a, op, &cast(b, wide)) } else { binop(&cast(a, wide), op, b) }
}

fn cast(x: &X, wide: bool) -> X {
    let ty = if wide { "(ulong)" } else { "(uint)" };
    Rc::new(E { op: Some(ty), l: Some(x.clone()), ..make(format!("{ty}{}", x.at(98)), 98, x.fx, &[x], &[]) })
}

fn uncast(x: &X) -> &X {
    match (x.op, &x.l) {
        (Some("(ulong)" | "(uint)"), Some(l)) => l,
        _ => x,
    }
}

fn negop(op: &str) -> Option<&'static str> {
    Some(match op {
        "==" => "!=",
        "!=" => "==",
        ">" => "<=",
        ">=" => "<",
        "<" => ">=",
        "<=" => ">",
        _ => return None,
    })
}

/// !e: comparisons flip, ! goes away, && and || by De Morgan.
fn neg(e: &X) -> X {
    match e.op {
        Some(op) if negop(op).is_some() => binop(e.l.as_ref().unwrap(), negop(op).unwrap(), e.r.as_ref().unwrap()),
        Some("!") => e.l.clone().unwrap(),
        Some(op @ ("&&" | "||")) => binop(&neg(e.l.as_ref().unwrap()), if op == "&&" { "||" } else { "&&" }, &neg(e.r.as_ref().unwrap())),
        _ => Rc::new(E { op: Some("!"), l: Some(e.clone()), ..make(format!("!{}", e.at(98)), 98, e.fx, &[e], &[]) }),
    }
}

/// One 8-byte cell of the stack: cell `k` of a value of `w` cells.
#[derive(Clone)]
struct Cell {
    e: X,
    k: usize,
    w: usize,
}

/// A builtin call's (cells popped, cells pushed) from its net change `ne` and the stack it runs on.
fn builtin_shape(st: &[Cell], ne: i32) -> (usize, usize) {
    if ne >= 1 {
        return (0, ne as usize);
    }
    if st.len() as i32 + ne <= 0 {
        return ((-ne) as usize, 0);
    }
    for p in [1i32, 0] {
        let pops = p - ne;
        if pops < 0 || pops as usize > st.len() {
            continue;
        }
        // the cut must fall between values, not inside one
        let cut = st.len() - pops as usize;
        if cut == st.len() || st[cut].k == 0 {
            return (pops as usize, p as usize);
        }
    }
    ((1 - ne) as usize, 1)
}

/// The text of one cell on its own: cell k of local_N is local_(N+k).
fn part(x: &Cell) -> String {
    if x.w == 1 {
        return x.e.t.clone();
    }
    for pre in ["local_", "arg"] {
        if let Some(n) = x.e.t.strip_prefix(pre).and_then(|n| n.parse::<usize>().ok()) {
            return format!("{pre}{}", n + x.k);
        }
    }
    format!("{}[{}]", x.e.at(99), x.k)
}

fn alone(x: &Cell) -> X {
    if x.w == 1 { x.e.clone() } else { Rc::new(make(part(x), 99, x.e.fx, &[&x.e], x.e.home.as_slice())) }
}

/// The text of obj.f_off, or obj->f_off through a pointer; through &x it is x (offset 0) or x.f_off.
fn field_text(obj: &X, off: usize, ind: bool) -> String {
    if ind && obj.p == 98 && obj.t.starts_with('&') {
        let x = &obj.t[1..];
        return if off == 0 { x.to_string() } else { format!("{x}.f_{off:x}") };
    }
    format!("{}{}f_{off:x}", obj.at(99), if ind { "->" } else { "." })
}

/// The place of that field.
fn field_place(obj: &X, off: usize, ind: bool, len: usize) -> Read {
    if ind { obj.through(off, len) } else { (Place::Field(Some(off)), len) }
}

fn field(obj: &X, off: usize, ind: bool, len: usize) -> X {
    Rc::new(make(field_text(obj, off, ind), 99, obj.fx, &[obj], &[field_place(obj, off, ind, len)]))
}

/// What a pointer points at: x for &x, else *p.
fn target_text(a: &X) -> String {
    if a.p == 98 && a.t.starts_with('&') { a.t[1..].to_string() } else { format!("*{}", a.at(98)) }
}

fn deref(a: &X, len: usize) -> X {
    let t = target_text(a);
    let p = if t.starts_with('*') { 98 } else { 99 };
    Rc::new(make(t, p, a.fx, &[a], &[a.through(0, len)]))
}

// ---- one function --------------------------------------------------------------------------------------------

struct Block {
    ins: Vec<I>,
    succ: Vec<usize>,
    pred: Vec<usize>,
    depth: Option<usize>,
    stmts: Vec<String>,
    cond: Option<X>,
    /// values left for the next block: (slot, text)
    slots: Vec<(usize, String)>,
    /// entry slots this block never uses (it drops them)
    dead_in: HashSet<usize>,
}

struct Func<'p, 'a> {
    pk: &'p Package<'a>,
    p: usize,
    tmp: usize,
}

/// A compare's operator: 201-204 ==, 205-210 >, 211-216 <, 217-220 !=, 221-226 >=, 227-232 <= (by i32,
/// unsigned, i64, unsigned i64, float, double; a is the value pushed first).
fn cmp_op(op: usize) -> Option<&'static str> {
    Some(match op {
        201..=204 => "==",
        205..=210 => ">",
        211..=216 => "<",
        217..=220 => "!=",
        221..=226 => ">=",
        227..=232 => "<=",
        _ => return None,
    })
}

/// Value operations read from their cases: name, the widths they pop (first pushed first), the width they push.
fn value_op(op: usize) -> Option<(&'static str, &'static [usize], usize)> {
    Some(match op {
        310 => ("sqr", &[1], 1),
        311 => ("ipow", &[1, 1], 1),
        313 => ("mathf313", &[1, 1], 1),
        314 => ("sin", &[1], 1),
        315 => ("mathf315", &[1], 1),
        316 => ("cos", &[1], 1),
        317 => ("mathf317", &[1], 1),
        318 => ("mathf318", &[1], 1),
        319 => ("mathf319", &[1], 1),
        320 => ("mathf320", &[1, 1], 1),
        331 => ("round", &[1], 1),
        332 => ("floor", &[1], 1),
        333 => ("ceil", &[1], 1),
        336 => ("clamp", &[1, 1, 1], 1),
        337 => ("lerp", &[1, 1, 1], 1),
        340 => ("sign", &[1], 1),
        481 => ("*", &[1, 2], 2),
        485 => ("splat", &[1], 2),
        487 => ("normalize", &[2], 2),
        470 => ("stackalloc", &[1], 1),
        480 => ("lerp", &[2, 2, 2], 2),
        334 => ("clamp", &[1, 1, 1], 1),
        335 => ("clamp_un", &[1, 1, 1], 1),
        477 => ("min", &[2, 2], 2),
        478 => ("max", &[2, 2], 2),
        479 => ("clamp", &[2, 2, 2], 2),
        484 => ("vec484", &[2], 2),
        483 => ("dot4", &[2, 2], 1),
        486 => ("dot", &[2, 2], 1),
        488 => ("vector", &[1, 1, 1], 2),
        _ => return None,
    })
}

struct Stack<'s> {
    st: Vec<Cell>,
    out: &'s mut Vec<String>,
    at: usize,
    exposed: &'s Exposed,
}

impl Stack<'_> {
    fn push(&mut self, e: X, w: usize) {
        for k in 0..w {
            self.st.push(Cell { e: e.clone(), k, w });
        }
    }

    /// Before a statement runs, the values still on the stack that it would change go to temporaries, and so do
    /// those with a call in them, which ran before it.
    fn settle(&mut self, does: Effect, tmp: &mut usize) {
        let mut save = vec![false; self.st.len()];
        let mut call = does.call;
        for (k, x) in self.st.iter().enumerate().rev() {
            save[k] = x.e.fx || x.e.reads.iter().any(|r| (call && called_changes(r, self.exposed)) || does.store.is_some_and(|s| store_changes(&s, r, self.exposed)));
            call |= x.e.fx;
        }
        self.save(&save, tmp);
    }

    fn save(&mut self, which: &[bool], tmp: &mut usize) {
        let mut done: Vec<(*const E, X)> = Vec::new();
        for (i, _) in which.iter().enumerate().filter(|x| *x.1) {
            let x = self.st[i].clone();
            let t = match done.iter().find(|(p, _)| *p == Rc::as_ptr(&x.e)) {
                Some((_, t)) => t.clone(),
                None => {
                    *tmp += 1;
                    let t = atom(format!("t{tmp}"));
                    self.out.push(format!("t{tmp} = {};", x.e.t));
                    done.push((Rc::as_ptr(&x.e), t.clone()));
                    t
                }
            };
            self.st[i] = Cell { e: t, k: x.k, w: x.w };
        }
    }

    /// Values with side effects still on the stack go to temporaries.
    fn spill(&mut self, tmp: &mut usize) {
        self.settle(Effect::default(), tmp);
    }

    fn stmt(&mut self, s: String, does: Effect, tmp: &mut usize) {
        self.settle(does, tmp);
        self.out.push(s);
    }

    /// The place on the stack `n` cells down, with no call left to run in the cells from there on.
    fn down(&mut self, n: usize, tmp: &mut usize) -> Result<usize> {
        if n == 0 || self.st.len() < n {
            bail!("+0x{:x} reaches {n} down from {}", self.at, self.st.len());
        }
        let k = self.st.len() - n;
        if self.st[k..].iter().any(|x| x.e.fx) {
            self.spill(tmp);
        }
        Ok(k)
    }

    /// Pop w cells as one value.
    fn pop(&mut self, w: usize, tmp: &mut usize) -> Result<X> {
        if w == 0 {
            return Ok(atom("{}"));
        }
        if self.st.len() < w {
            bail!("+0x{:x} pops {w} from {}", self.at, self.st.len());
        }
        let n = self.st.len();
        let whole = |cs: &[Cell]| cs[0].k == 0 && cs[0].w == w && cs.iter().enumerate().all(|(k, x)| Rc::ptr_eq(&x.e, &cs[0].e) && x.k == k);
        if !whole(&self.st[n - w..]) && self.st[n - w..].iter().any(|x| x.e.fx) {
            self.spill(tmp);
        }
        let cs: Vec<Cell> = self.st.drain(n - w..).collect();
        if whole(&cs) {
            return Ok(cs[0].e.clone());
        }
        let (mut parts, mut i) = (Vec::new(), 0);
        while i < w {
            let x = &cs[i];
            if x.k == 0 && i + x.w <= w && (0..x.w).all(|j| Rc::ptr_eq(&cs[i + j].e, &x.e)) {
                parts.push(x.e.t.clone());
                i += x.w;
            } else {
                parts.push(part(x));
                i += 1;
            }
        }
        let t = if parts.len() == 1 { parts.pop().unwrap() } else { format!("{{{}}}", parts.join(", ")) };
        Ok(ex(t, 99, false, &cs.iter().map(|x| &x.e).collect::<Vec<_>>()))
    }

    /// Pop n cells as a list of values: a whole multi-cell value stays one.
    fn popvals(&mut self, n: usize, tmp: &mut usize) -> Result<Vec<X>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        if self.st.len() < n {
            bail!("+0x{:x} pops {n} from {}", self.at, self.st.len());
        }
        let len = self.st.len();
        let group = |cs: &[Cell]| {
            let (mut g, mut i) = (Vec::new(), 0);
            while i < cs.len() {
                let x = &cs[i];
                if x.k == 0 && i + x.w <= cs.len() && (0..x.w).all(|j| Rc::ptr_eq(&cs[i + j].e, &x.e) && cs[i + j].k == j) {
                    g.push((x.clone(), true));
                    i += x.w;
                } else {
                    g.push((x.clone(), false));
                    i += 1;
                }
            }
            g
        };
        if group(&self.st[len - n..]).iter().any(|(c, whole)| !whole && c.e.fx) {
            self.spill(tmp);
        }
        let g = group(&self.st[len - n..]);
        self.st.truncate(len - n);
        Ok(g.into_iter().map(|(c, whole)| if whole { c.e } else { alone(&c) }).collect())
    }
}

impl Func<'_, '_> {
    fn local(&self, arg: bool, n: usize) -> String {
        if arg { format!("arg{n}") } else { format!("local_{n}") }
    }

    fn statics(&self, m: usize, off: usize, global: bool) -> String {
        format!("{}{}_{off:x}", self.pk.modprefix(self.p, m), if global { "global" } else { "static" })
    }

    fn callname(&self, m: usize, t: usize) -> String {
        let program = self.pk.module_hash(self.p, m).unwrap_or(0);
        format!("{}{}", self.pk.modprefix(self.p, m), self.pk.function_name(program, t))
    }

    /// One instruction on the symbolic stack. Returns a branch's condition (taken when true) or a switch's value.
    /// One whose meaning is not known is an error, so that its function stays a listing.
    fn step(&mut self, s: &mut Stack, i: &I, ne: i32) -> Result<Option<X>> {
        const C: usize = 8;
        let op = i.op;
        let m = i.name();
        let base0 = m.split('.').next().unwrap_or("").to_string();
        let base = base0.strip_suffix("64").unwrap_or(&base0).to_string();
        let (un, wide) = (m.contains(".un"), m.ends_with("64"));
        let b = |k: usize| i.b(k);
        let mut tmp = self.tmp;
        macro_rules! pop {
            ($w:expr) => {
                s.pop($w, &mut tmp)?
            };
        }
        // a statement that may call: the expressions in it
        macro_rules! stmt {
            ($t:expr, $($x:expr),*) => {
                s.stmt($t, Effect { call: false $(|| $x.fx)*, store: None }, &mut tmp)
            };
        }
        // a statement that stores: the place, then the expressions in it
        macro_rules! store {
            ($t:expr, $r:expr, $($x:expr),*) => {
                s.stmt($t, Effect { call: false $(|| $x.fx)*, store: Some($r) }, &mut tmp)
            };
        }
        macro_rules! temp {
            () => {{
                tmp += 1;
                (format!("t{tmp}"), Place::Temp(tmp))
            }};
        }
        let var = |arg: bool, n: usize, w: usize| (Place::Local(arg, C * n), C * w);
        let mut cond = None;
        match op {
            0 | 131 | 132 | 398 | 349 | 156 | 157 => {}
            // these compare a value with where it is about to go, for the game's change tracking: nothing moves
            461..=464 | 467 | 468 => {}
            1..=8 | 490 => {
                let (n, w) = match op { 1 => (b(0), 1), 2..=6 => (op - 2, 1), 490 => (b(0), 2), _ => (b(0), b(1)) };
                s.push(load(self.local(true, n), var(true, n, w)), w);
            }
            12..=21 | 393 | 394 | 492 => {
                let (n, w) = match op { 12 => (b(0), 1), 13..=19 => (op - 13, 1), 393 => (i.w(0), 1), 394 => (i.w(0), i.w(2)), 492 => (b(0), 2), _ => (b(0), b(1)) };
                s.push(load(self.local(false, n), var(false, n, w)), w);
            }
            11 | 22 | 395 => {
                let n = if op == 395 { i.w(0) } else { b(0) };
                s.push(address(&self.local(op == 11, n), Some(Place::Local(op == 11, C * n)), false, &[]), 1);
            }
            9 | 10 | 23..=32 | 396 | 397 | 491 | 493 | 494 => {
                let arg = matches!(op, 9 | 10 | 491);
                let (n, w) = match op { 24..=30 => (op - 24, 1), 10 | 31 => (b(0), b(1)), 396 => (i.w(0), 1), 397 => (i.w(0), i.w(2)), 491 | 493 | 494 => (b(0), 2), _ => (b(0), 1) };
                let v = pop!(w);
                store!(format!("{} = {};", self.local(arg, n), v.t), var(arg, n, w), v);
                if matches!(op, 32 | 494) {
                    s.push(load(self.local(arg, n), var(arg, n, w)), w);
                }
            }
            33..=42 => s.push(atom((op - 33).to_string()), 1),
            43 => s.push(atom("-1"), 1),
            44 => s.push(atom("1.0f"), 1),
            45 => s.push(atom(b(0).to_string()), 1),
            46 => s.push(atom(konst(i.d(0) as i32, Some(&self.pk.consts))), 1),
            47 => s.push(atom(float(i.d(0))), 1),
            48 => s.push(atom(konst64(long(&i.o), &self.pk.consts)), 1),
            51 => s.push(atom((1u64 << (b(0) & 63)).to_string()), 1),
            49 => {
                for k in 0..4 {
                    s.push(atom(b(k).to_string()), 1);
                }
            }
            50 => {
                for k in 0..4 {
                    s.push(atom(float(i.d(4 * k))), 1);
                }
            }
            52 => {
                let off = i.d(0) as usize;
                let t = self.pk.string(self.p, off).map_or(format!("str_{off:x}"), |x| format!("\"{}\"", x.replace('\\', "\\\\").replace('"', "\\\"")));
                s.push(atom(t), 1);
            }
            98 => {
                if ne < 0 {
                    bail!("+0x{:x} {m}: takes {}", i.at, -ne);
                }
                s.push(atom(format!("default({})", builtin_name(b(0)))), ne as usize);
            }
            53 if s.st.last().is_some_and(|x| x.e.home.is_some()) => {
                let c = copy(&alone(&s.st[s.st.len() - 1]));
                s.push(c, 1);
            }
            53 => {
                let mut v = pop!(1);
                if v.p != 99 || v.fx || !v.t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    let (t, _) = temp!();
                    stmt!(format!("{t} = {};", v.t), v);
                    v = atom(t);
                }
                let c = copy(&v);
                s.push(v, 1);
                s.push(c, 1);
            }
            54 => {
                if b(0) > 0 {
                    let k = s.down(b(0), &mut tmp)?;
                    let top: Vec<Cell> = s.st[k..].iter().map(|x| Cell { e: copy(&x.e), k: x.k, w: x.w }).collect();
                    s.st.extend(top);
                }
            }
            55 => {
                let k = s.down(b(0) + 1, &mut tmp)?;
                let x = copy(&alone(&s.st[k]));
                s.push(x, 1);
            }
            // the top cell goes under the b0 - 1 before it
            130 => {
                if b(0) > 1 {
                    let k = s.down(b(0), &mut tmp)?;
                    s.st[k..].rotate_right(1);
                }
            }
            // the pointer b0 cells down becomes what it points at
            249 | 373 | 374 => {
                let k = s.down(b(match op { 249 => 0, 373 => 1, _ => 4 }), &mut tmp)?;
                let v = deref(&alone(&s.st[k]), C);
                let e = match op {
                    249 => v,
                    373 => ex(format!("box<{}>({})", builtin_name(b(0)), v.t), 99, v.fx, &[&v]),
                    _ => ex(format!("box<{}>({})", self.pk.tokname(self.p, i.d(0)), v.t), 99, v.fx, &[&v]),
                };
                s.st[k] = Cell { e, k: 0, w: 1 };
            }
            // the address of the top b0 cells: they get a name
            472 => {
                s.down(b(0), &mut tmp)?;
                let v = pop!(b(0));
                let (t, place) = temp!();
                stmt!(format!("{t} = {};", v.t), v);
                s.push(home(&t, (place, C * b(0))), b(0));
                s.push(address(&t, Some(place), false, &[]), 1);
            }
            379 => {
                let v = pop!(1);
                s.push(ex(format!("({}){}", self.pk.tokname(self.p, i.d(0)), v.at(98)), 98, v.fx, &[&v]), 1);
            }
            // the top value when the third is not 0, else the second
            233 => {
                if s.st.iter().rev().take(2).any(|x| x.e.fx) {
                    s.spill(&mut tmp);
                }
                let (yes, no, c) = (pop!(1), pop!(1), pop!(1));
                s.push(ex(format!("{} ? {} : {}", c.at(2), yes.at(2), no.at(2)), 1, c.fx, &[&c, &no, &yes]), 1);
            }
            234..=236 => {
                let either = |v: u64| if self.pk.consts.murmur64.contains_key(&v) { konst64(v, &self.pk.consts) } else { (v as i64).to_string() };
                let (no, yes) = match op {
                    234 => (b(0).to_string(), b(1).to_string()),
                    235 => (konst(i.d(0) as i32, Some(&self.pk.consts)), konst(i.d(4) as i32, Some(&self.pk.consts))),
                    _ => (either(long(&i.o)), either(long(&i.o[8..]))),
                };
                let c = pop!(1);
                s.push(ex(format!("{} ? {yes} : {no}", c.at(2)), 1, c.fx, &[&c]), 1);
            }
            378 => {
                let (r, l, n) = (pop!(1), pop!(1), i.w(0));
                s.push(Rc::new(make(format!("memcmp({}, {}, {n}) == 0", l.t, r.t), 7, l.fx || r.fx, &[&l, &r], &[l.through(0, n), r.through(0, n)])), 1);
            }
            501 | 504 => {
                let off = i.d(1) as usize;
                s.push(load(self.statics(b(0), off, op == 504), (Place::Static(b(0), op == 504, off), 16)), 2);
            }
            502 => {
                let v = pop!(2);
                let off = i.d(1) as usize;
                store!(format!("{} = {};", self.statics(b(0), off, false), v.t), (Place::Static(b(0), false, off), 16), v);
            }
            459 => {
                let v = pop!(-ne as usize);
                let off = i.d(1) as usize;
                store!(format!("{} = {};", self.statics(b(0), off, true), v.t), (Place::Static(b(0), true, off), C * -ne as usize), v);
            }
            473..=476 => {
                let r = pop!(2);
                let l = pop!(2);
                s.push(binop(&l, ["+", "-", "*", "/"][op - 473], &r), 2);
            }
            482 => {
                let (c, b, a) = (pop!(2), pop!(2), pop!(2));
                s.push(binop(&a, "+", &binop(&b, "*", &c)), 2);
            }
            489 => {
                let f: Vec<String> = (0..3).map(|k| float(i.d(4 * k))).collect();
                s.push(atom(format!("vector({})", f.join(", "))), 2);
            }
            155 | 471 => {
                let ix = pop!(1);
                let a = pop!(1);
                s.push(address(&format!("{}[{}]", a.at(99), ix.t), Some(Place::Field(None)), a.fx || ix.fx, &[&a, &ix]), 1);
            }
            _ if value_op(op).is_some() => {
                let (name, ws, pw) = value_op(op).unwrap();
                let mut args = Vec::new();
                for &w in ws.iter().rev() {
                    args.push(pop!(w));
                }
                args.reverse();
                if name == "*" {
                    s.push(binop(&args[0], "*", &args[1]), pw);
                } else {
                    let fx = args.iter().any(|a| a.fx);
                    s.push(ex(format!("{name}({})", join(&args)), 99, fx, &args.iter().collect::<Vec<_>>()), pw);
                }
            }
            495 | 499 | 424 => {
                let (off, w) = if op == 424 { (i.w(0), cells(i.w(2)) as usize) } else { (b(0), 2) };
                let o = pop!(1);
                s.push(field(&o, off, op != 495, C * w), w);
            }
            _ if m.starts_with("ldflda") || m.starts_with("addp") => {
                let off = if m.contains(".w") { i.w(0) } else if m == "addp8" { 8 } else { b(0) };
                let o = pop!(1);
                let ind = m.starts_with("addp");
                let place = if ind { o.place.map(|p| p.plus(off)) } else { Some(Place::Field(Some(off))) };
                s.push(address(&field_text(&o, off, ind), place, o.fx, &[&o]), 1);
            }
            _ if m.starts_with("ldfld") || m.starts_with("ldind") || m.starts_with("ldthis") => {
                let wide = m.contains(".w.");
                let off = if wide { i.w(0) } else { b(0) };
                let w = if m.ends_with(".n") { cells(if wide { i.w(2) } else { b(1) }) as usize } else { 1 };
                let o = if m.contains("this") { load("arg0", var(true, 0, 1)) } else { pop!(1) };
                s.push(field(&o, off, m.contains("ind"), C * w), w);
            }
            // a field of a value on the stack
            503 | 415 | 417 | 73..=79 => {
                let (n, off, w) = match op {
                    503 => (b(0), b(1), 2),
                    415 => (i.w(0), i.w(2), 1),
                    417 => (i.w(0), i.w(2), cells(i.w(4)) as usize),
                    _ => (b(0), b(1), if m.ends_with(".n") { cells(b(2)) as usize } else { 1 }),
                };
                let v = pop!(n);
                s.push(ex(format!("{}.f_{off:x}", v.at(99)), 99, v.fx, &[&v]), w);
            }
            433 | 458 | 97 => {
                let off = if op == 97 { b(1) } else { i.d(1) as usize };
                s.push(address(&self.statics(b(0), off, op == 458), Some(Place::Static(b(0), op == 458, off)), false, &[]), 1);
            }
            _ if m.starts_with("ldsfld") || m.starts_with("ldgfld") => {
                let g = m.starts_with("ldgfld");
                let wide = m.contains(".w.") || g;
                let off = if wide { i.d(1) as usize } else { b(1) };
                let w = if m.ends_with(".n") { cells(if wide { i.w(5) } else { b(2) }) as usize } else { 1 };
                s.push(load(self.statics(b(0), off, g), (Place::Static(b(0), g, off), C * w)), w);
            }
            496 | 500 | 439 | 445 => {
                let (off, w) = if op < 460 { (i.w(0), cells(i.w(2)) as usize) } else { (b(0), 2) };
                let v = pop!(w);
                let o = pop!(1);
                let ind = matches!(op, 500 | 445);
                store!(format!("{} = {};", field_text(&o, off, ind), v.t), field_place(&o, off, ind, C * w), o, v);
            }
            _ if m.starts_with("stfld") || m.starts_with("stind") => {
                let wide = m.contains(".w.");
                let off = if wide { i.w(0) } else { b(0) };
                let w = if m.ends_with(".n4") || m.ends_with(".nref") || m.ends_with(".nb") { b(1) } else if m.ends_with(".n") { cells(b(1)) as usize } else { 1 };
                let v = pop!(w);
                let o = pop!(1);
                let ind = m.contains("ind");
                store!(format!("{} = {};", field_text(&o, off, ind), v.t), field_place(&o, off, ind, C * w), o, v);
            }
            _ if m.starts_with("stsfld") => {
                let wide = m.contains(".w.");
                let off = if wide { i.d(1) as usize } else { b(1) };
                let w = if m.ends_with(".n") { cells(if wide { i.w(5) } else { b(2) }) as usize } else { 1 };
                let v = pop!(w);
                store!(format!("{} = {};", self.statics(b(0), off, false), v.t), (Place::Static(b(0), false, off), C * w), v);
            }
            401 => s.push(address(&method_name(i), None, false, &[]), 1),
            126 => s.push(address(&self.callname(b(0), i.d(1) as usize), None, false, &[]), 1),
            127 => {
                let o = pop!(1);
                s.push(address(&format!("{}->{}", o.at(99), self.pk.virtual_name(self.p, i.d(0), b(4))), None, o.fx, &[&o]), 1);
            }
            128 | 129 => {
                for _ in 0..if op == 128 { 1 } else { b(0) } {
                    let v = pop!(1);
                    if v.fx {
                        stmt!(format!("{};", v.t), v);
                    }
                }
            }
            133 | 134 | 135..=137 | 139 | 140 => {
                let (argc, retc, name, virt) = match op {
                    133 | 134 => {
                        let t = if op == 133 { i.d(1) as usize } else { i.w(1) };
                        let h = self.pk.module_hash(self.p, b(0)).unwrap_or(0);
                        let (a, r) = self.pk.sig[&(h, t as u32)];
                        (a as usize, r as usize, self.callname(b(0), t), None)
                    }
                    139 => {
                        let h = i.d(0);
                        (b(4), b(5), self.pk.natives.get(&h).cloned().unwrap_or_else(|| format!("native_{h:x}")), None)
                    }
                    140 => (i.w(0), i.w(2), "invoke".to_string(), None),
                    _ => {
                        let r = ne + b(0) as i32;
                        if r < 0 {
                            bail!("+0x{:x} {m}: gives {r}", i.at);
                        }
                        (b(0), r as usize, String::new(), Some(vtok(i)))
                    }
                };
                let args = s.popvals(argc, &mut tmp)?;
                let e = match virt {
                    Some((tok, slot)) => {
                        let this = args.first().map_or("?".to_string(), |x| x.at(99));
                        format!("{this}->{}({})", self.pk.virtual_name(self.p, tok, slot), join(args.get(1..).unwrap_or(&[])))
                    }
                    None => format!("{name}({})", join(&args)),
                };
                self.called(s, e, &args, retc, &mut tmp);
            }
            144..=146 => {
                let k = match op { 144 => 0, 145 => 1, _ => b(0) };
                if k > 0 {
                    let v = pop!(k);
                    stmt!(format!("return {};", v.t), v);
                } else {
                    stmt!("return;".to_string(),);
                }
            }
            505 => stmt!(format!("goto_tail(0x{});", i.o[..i.len - 2].iter().map(|b| format!("{b:02x}")).collect::<String>()),),
            159..=196 => {
                if base == "brfalse" || base == "brtrue" {
                    let v = pop!(1);
                    cond = Some(if base == "brtrue" { v } else { neg(&v) });
                } else {
                    let r = pop!(1);
                    let l = pop!(1);
                    let o = match base.as_str() { "beq" => "==", "bne" => "!=", "bgt" => ">", "bge" => ">=", "blt" => "<", _ => "<=" };
                    cond = Some(if un { unsigned(&l, o, &r, wide) } else { binop(&l, o, &r) });
                }
            }
            158 => cond = Some(pop!(1)),
            _ if cmp_op(op).is_some() => {
                let r = pop!(1);
                let l = pop!(1);
                let o = cmp_op(op).unwrap();
                s.push(if un { unsigned(&l, o, &r, wide) } else { binop(&l, o, &r) }, 1);
            }
            _ if ne == -1 && matches!(base.as_str(), "add" | "sub" | "mul" | "div" | "rem" | "and" | "or" | "xor" | "shl" | "shr") => {
                let r = pop!(1);
                let l = pop!(1);
                let o = match base.as_str() {
                    "add" => "+", "sub" => "-", "mul" => "*", "div" => "/", "rem" => "%", "and" => "&", "or" => "|", "xor" => "^",
                    "shl" => "<<", _ => ">>",
                };
                s.push(if base == "shr" && un { binop(&cast(&l, wide), o, &r) } else if un { unsigned(&l, o, &r, wide) } else { binop(&l, o, &r) }, 1);
            }
            _ if ne == -1 && matches!(base.as_str(), "max" | "min" | "fmod") => {
                let r = pop!(1);
                let mut l = pop!(1);
                if un {
                    l = cast(&l, wide);
                }
                s.push(ex(format!("{base}({}, {})", l.t, r.t), 99, l.fx || r.fx, &[&l, &r]), 1);
            }
            _ if ne == 0 && matches!(base.as_str(), "not" | "bnot" | "neg") => {
                let v = pop!(1);
                let u = match base.as_str() { "not" => "!", "bnot" => "~", _ => "-" };
                s.push(ex(format!("{u}{}", v.at(98)), 98, v.fx, &[&v]), 1);
            }
            _ if ne == 0 && base == "bool" => {
                let v = pop!(1);
                s.push(ex(format!("{} != 0", v.at(8)), 7, v.fx, &[&v]), 1);
            }
            258 | 265 => {
                let v = pop!(1);
                s.push(binop(&v, if op == 258 { "+" } else { "-" }, &atom("1")), 1);
            }
            259 | 260 | 266 | 267 => {
                let arg = matches!(op, 259 | 266);
                store!(format!("{}{};", self.local(arg, b(0)), if op < 265 { "++" } else { "--" }), var(arg, b(0), 1),);
            }
            261 | 262 | 268 | 269 => {
                let o = pop!(1);
                let ind = matches!(op, 262 | 269);
                store!(format!("{}{};", field_text(&o, b(0), ind), if op < 265 { "++" } else { "--" }), field_place(&o, b(0), ind, C), o);
            }
            263 | 264 | 270 | 271 => {
                let arg = matches!(op, 263 | 270);
                let (t, _) = temp!();
                store!(format!("{t} = {}{};", self.local(arg, b(0)), if op < 265 { "++" } else { "--" }), var(arg, b(0), 1),);
                s.push(atom(t), 1);
            }
            243 => {
                let a = pop!(1);
                let w = cells(i.w(0)) as usize;
                s.push(deref(&a, C * w), w);
            }
            375 | 150 | 371 | 376 => {
                let tok = i.d(0);
                let c = if op == 376 { -ne - 1 } else { self.pk.type_cells(self.p, tok).unwrap_or(1) };
                if c < 0 {
                    bail!("+0x{:x} {m}: takes {c}", i.at);
                }
                let c = c as usize;
                match op {
                    375 | 376 => {
                        let v = pop!(c);
                        let a = pop!(1);
                        store!(format!("{} = {};", target_text(&a), v.t), a.through(0, C * c), a, v);
                    }
                    150 => {
                        let v = pop!(c);
                        s.push(ex(format!("box<{}>({})", self.pk.tokname(self.p, tok), v.t), 99, v.fx, &[&v]), 1);
                    }
                    _ => {
                        let v = pop!(1);
                        s.push(ex(format!("unbox<{}>({})", self.pk.tokname(self.p, tok), v.t), 99, v.fx, &[&v]), c);
                    }
                }
            }
            377 => {
                let a = pop!(1);
                store!(format!("initobj({}, {});", a.t, i.w(0)), a.through(0, i.w(0)), a);
            }
            151 => {
                // a new object, two references to it put under the top b4 - 1 cells (one for its constructor)
                let n = b(4).saturating_sub(1);
                if s.st.len() < n {
                    bail!("+0x{:x} newstruct under {n} from {}", i.at, s.st.len());
                }
                let keep = s.st.split_off(s.st.len() - n);
                let (t, _) = temp!();
                stmt!(format!("{t} = new {}();", self.pk.tokname(self.p, i.d(0))),);
                s.push(atom(t.clone()), 1);
                s.push(atom(t), 1);
                s.st.extend(keep);
            }
            152 => s.push(ex("newtask()".to_string(), 99, true, &[]), 1),
            153 => s.push(ex(format!("new {}()", self.pk.tokname(self.p, i.d(0))), 99, true, &[]), 1),
            368 => {
                // a zeroed temporary of b0 cells and a pointer to it, put under the top b1 - 1 cells
                let n = b(1).saturating_sub(1);
                if s.st.len() < n {
                    bail!("+0x{:x} reserve under {n} from {}", i.at, s.st.len());
                }
                let keep = s.st.split_off(s.st.len() - n);
                let (t, place) = temp!();
                stmt!(format!("{t} = {{}};"),);
                s.push(home(&t, (place, C * b(0))), b(0));
                s.push(address(&t, Some(place), false, &[]), 1);
                s.st.extend(keep);
            }
            _ if (m.starts_with("conv") || matches!(m.as_str(), "abs" | "abs64" | "abs.f" | "sqrt.f" | "castclass" | "castbuiltin" | "box.builtin" | "unbox.builtin" | "conv.builtin" | "addref" | "ldlen" | "ldlen64")) && ne == 0 => {
                let v = pop!(1);
                let e = if m == "castclass" {
                    ex(format!("({}){}", self.pk.tokname(self.p, i.d(0)), v.at(98)), 98, v.fx, &[&v])
                } else if matches!(m.as_str(), "addref" | "conv.nop") {
                    v
                } else if let Some(t) = m.strip_prefix("conv.") {
                    ex(format!("({t}){}", v.at(98)), 98, v.fx, &[&v])
                } else {
                    ex(format!("{}({})", m.replace('.', "_"), v.t), 99, v.fx, &[&v])
                };
                s.push(e, 1);
            }
            // an element: of an array of structs its cells are worked out from the function around it
            _ if m.starts_with("ldelem") => {
                if ne < -2 {
                    bail!("+0x{:x} {m}: gives {}", i.at, ne + 2);
                }
                let w = (ne + 2) as usize;
                let ix = pop!(1);
                let a = pop!(1);
                s.push(Rc::new(make(format!("{}[{}]", a.at(99), ix.t), 99, a.fx || ix.fx, &[&a, &ix], &[(Place::Field(None), C * w)])), w);
            }
            _ if m.starts_with("stelem") => {
                let v = pop!(if m == "stelem.n" { b(0) } else { 1 });
                let ix = pop!(1);
                let a = pop!(1);
                store!(format!("{}[{}] = {};", a.at(99), ix.t, v.t), (Place::Field(None), 1), a, ix, v);
            }
            _ if m.starts_with("ldi.") && ne == 0 => {
                let a = pop!(1);
                s.push(deref(&a, C), 1);
            }
            _ if m.starts_with("sti.") => {
                let v = pop!(1);
                let a = pop!(1);
                store!(format!("{} = {};", target_text(&a), v.t), a.through(0, C), a, v);
            }
            // a string of the program's table is copied to where the first value points
            380 => {
                let ix = pop!(1);
                let a = pop!(1);
                s.stmt(format!("ldstr_idx({}, {});", a.t, ix.t), Effect { call: true, store: None }, &mut tmp);
            }
            138 if builtin_method(i).is_some() => {
                let &(name, takes, gives, is_static) = builtin_method(i).unwrap();
                let args = s.popvals(takes as usize, &mut tmp)?;
                let t = match args.split_first() {
                    // on an object, or through the address of a value
                    Some((this, rest)) if !is_static && name != ".ctor" => {
                        let this = if this.t.starts_with('&') { ex(target_text(this), 99, false, &[]).at(99) } else { this.at(99) };
                        format!("{this}.{name}({})", join(rest))
                    }
                    _ => format!("{}({})", method_name(i), join(&args)),
                };
                self.called(s, t, &args, gives as usize, &mut tmp);
            }
            // a new object, or a new value (as many cells as solving finds) from a constructor
            367 | 369 if builtin_method(i).is_some_and(|m| m.0 == ".ctor" && m.1 > 0) => {
                let takes = builtin_method(i).unwrap().1 as usize - 1;
                let gives = usize::try_from(ne + takes as i32).ok().filter(|g| *g > 0);
                let Some(gives) = gives else { bail!("+0x{:x} {m}: gives {}", i.at, ne + takes as i32) };
                let args = s.popvals(takes, &mut tmp)?;
                self.called(s, format!("new {}({})", builtin_name(b(1)), join(&args)), &args, gives, &mut tmp);
            }
            138 | 367 | 369 => {
                // a builtin method: what it returns is not in the instruction. Nothing left after it: it returns
                // nothing. Else one value, unless taking that many cells would split a value of several (an
                // entity compared with null takes 2 + 2 cells and returns 1).
                let (pops, pushes) = builtin_shape(&s.st, ne);
                let args = s.popvals(pops, &mut tmp)?;
                let name = if op == 138 { method_name(i) } else { format!("{}_{:02x}{:02x}", m.replace('.', "_"), b(0), b(1)) };
                self.called(s, format!("{name}({})", join(&args)), &args, pushes, &mut tmp);
            }
            _ => bail!("+0x{:x} {m}: not known what it does", i.at),
        }
        self.tmp = self.tmp.max(tmp);
        Ok(cond)
    }

    fn called(&self, s: &mut Stack, t: String, args: &[X], gives: usize, tmp: &mut usize) {
        if gives == 0 {
            s.stmt(format!("{t};"), Effect { call: true, store: None }, tmp);
        } else {
            s.push(ex(t, 99, true, &args.iter().collect::<Vec<_>>()), gives);
        }
    }
}

fn join(args: &[X]) -> String {
    args.iter().map(|a| a.t.as_str()).collect::<Vec<_>>().join(", ")
}

impl Package<'_> {
    /// One function as text, and how many `goto`s it needed; an error says why it stays a listing.
    fn function(&self, p: usize, f: usize) -> Result<(String, usize)> {
        let body: Vec<I> = self.body(p, f).into_iter().collect::<Option<_>>().ok_or_else(|| anyhow::anyhow!("an instruction that does not decode"))?;
        let first = body[0];
        let argc = match first.op { 398 => first.b(0), 131 | 132 => first.b(0) >> 4, _ => 0 };
        let rets: BTreeSet<usize> = body.iter().filter_map(|i| match i.op { 144 => Some(0), 145 => Some(1), 146 => Some(i.b(0)), _ => None }).collect();
        let mut fun = Func { pk: self, p, tmp: 0 };
        let (mut blocks, order) = self.lift(&mut fun, &body)?;
        let (lines, gotos) = structure(self, p, &mut blocks, order)?;
        let rt = match (rets.len(), rets.first()) {
            (1, Some(0)) => "void".to_string(),
            (1, Some(1)) | (0, _) => "var".to_string(),
            (_, Some(n)) => format!("var{n}"),
            _ => "var".to_string(),
        };
        let mut s = format!("{rt} {}({})  // +0x{:x}\n{{\n", self.function_name(self.progs[p].hash, first.at), (0..argc).map(|k| format!("arg{k}")).collect::<Vec<_>>().join(", "), first.at);
        for l in lines {
            s.push_str(&l);
            s.push('\n');
        }
        s.push_str("}\n");
        Ok((s, gotos))
    }

    fn lift(&self, fun: &mut Func, body: &[I]) -> Result<(BTreeMap<usize, Block>, Vec<usize>)> {
        let p = fun.p;
        let at: HashSet<usize> = body.iter().map(|i| i.at).collect();
        let end = body.last().map_or(0, |i| i.at + i.len);
        let succs = |i: &I| -> Result<Vec<usize>> {
            Ok(match i.kind() {
                'J' => vec![i.target().unwrap_or(usize::MAX)],
                'B' => vec![i.at + i.len, i.target().unwrap_or(usize::MAX)],
                'W' => {
                    let mut v = vec![i.at + i.len];
                    v.extend(self.cases(p, i).ok_or_else(|| anyhow::anyhow!("+0x{:x}: a switch table that does not read", i.at))?);
                    v
                }
                'R' | 'T' => vec![],
                _ => vec![i.at + i.len],
            })
        };
        let mut leaders: BTreeSet<usize> = BTreeSet::from([body[0].at]);
        for i in body {
            if matches!(i.kind(), 'B' | 'J' | 'R' | 'T' | 'W') {
                for s in succs(i)? {
                    if !at.contains(&s) && s != end {
                        bail!("+0x{:x} leaves its function", i.at);
                    }
                    if at.contains(&s) {
                        leaders.insert(s);
                    }
                }
                if at.contains(&(i.at + i.len)) {
                    leaders.insert(i.at + i.len);
                }
            }
        }
        let mut b: BTreeMap<usize, Block> = BTreeMap::new();
        let mut cur = 0;
        for i in body {
            if leaders.contains(&i.at) {
                cur = i.at;
                b.insert(cur, Block { ins: Vec::new(), succ: Vec::new(), pred: Vec::new(), depth: None, stmts: Vec::new(), cond: None, slots: Vec::new(), dead_in: HashSet::new() });
            }
            b.get_mut(&cur).unwrap().ins.push(*i);
        }
        let exposed: Exposed = body.iter().filter_map(|i| match i.op {
            11 | 22 => Some((i.op == 11, 8 * i.b(0))),
            395 => Some((false, 8 * i.w(0))),
            _ => None,
        }).collect::<BTreeSet<_>>().into_iter().collect();
        let order: Vec<usize> = b.keys().copied().collect();
        for (k, &s) in order.iter().enumerate() {
            let last = *b[&s].ins.last().unwrap();
            if matches!(last.kind(), 'B' | 'W') && succs(&last)?.iter().any(|x| !b.contains_key(x)) {
                bail!("+0x{:x} goes past the end of its function", last.at);
            }
            let sc: Vec<usize> = if matches!(last.kind(), 'B' | 'J' | 'R' | 'T' | 'W') {
                succs(&last)?.into_iter().filter(|x| b.contains_key(x)).collect()
            } else {
                order.get(k + 1).map(|&x| vec![x]).unwrap_or_default()
            };
            for &x in &sc {
                b.get_mut(&x).unwrap().pred.push(s);
            }
            b.get_mut(&s).unwrap().succ = sc;
        }
        b.get_mut(&order[0]).unwrap().depth = Some(0);
        let (mut seen, mut todo) = (HashSet::new(), vec![order[0]]);
        while let Some(s) = todo.pop() {
            if !seen.insert(s) {
                continue;
            }
            let d = b[&s].depth.unwrap();
            let mut out = Vec::new();
            let mut cond = None;
            let ins = b[&s].ins.clone();
            let mut st = Stack { st: (0..d).map(|k| Cell { e: load(format!("s{k}"), (Place::Slot(k), 8)), k: 0, w: 1 }).collect(), out: &mut out, at: 0, exposed: &exposed };
            for i in &ins {
                let ne = if matches!(i.kind(), 'R' | 'T') {
                    0
                } else {
                    self.net(p, i).ok_or_else(|| anyhow::anyhow!("+0x{:x} {}: no known stack effect", i.at, i.name()))?
                };
                let before = st.st.len() as i32;
                st.at = i.at;
                if let Some(c) = fun.step(&mut st, i, ne)? {
                    cond = Some(c);
                }
                if !matches!(i.kind(), 'R' | 'T') && st.st.len() as i32 != before + ne {
                    bail!("+0x{:x} {}: rendered {}, its effect {ne}", i.at, i.name(), st.st.len() as i32 - before);
                }
            }
            // values left for the next block go to the stack slots s0.. it starts with
            if st.st.iter().any(|x| x.e.fx && x.w > 1) {
                st.spill(&mut fun.tmp);
            }
            let moved = |st: &Stack| -> Vec<bool> { st.st.iter().enumerate().map(|(k, x)| part(x) != format!("s{k}")).collect() };
            // the slots are written one after the other: what reads one that is written before it goes first
            let reads = |e: &X, moved: &[bool], below: usize| e.reads.iter().any(|r| match r.0 {
                Place::Slot(k) => k < below && moved.get(k) == Some(&true),
                Place::Any => moved.iter().take(below).any(|x| *x),
                _ => false,
            });
            if let Some(c) = cond.clone().filter(|c| reads(c, &moved(&st), usize::MAX)) {
                fun.tmp += 1;
                let t = format!("t{}", fun.tmp);
                st.stmt(format!("{t} = {};", c.t), Effect { call: c.fx, store: None }, &mut fun.tmp);
                cond = Some(atom(t));
            }
            let m = moved(&st);
            if (0..m.len()).any(|k| reads(&st.st[k].e, &m, k)) {
                st.spill(&mut fun.tmp);
                let m = moved(&st);
                let which: Vec<bool> = (0..m.len()).map(|k| reads(&st.st[k].e, &m, k)).collect();
                st.save(&which, &mut fun.tmp);
            }
            // a slot is a copy: a value and a pointer into it cannot both be handed on
            if st.st.iter().any(|x| x.e.home.is_some_and(|h| st.st.iter().any(|y| y.e.home.is_none() && y.e.place == Some(h.0)))) {
                bail!("+0x{:x}: a value and its address go on to the next block", st.at);
            }
            let left: Vec<Cell> = st.st.clone();
            drop(st);
            let mut slots = Vec::new();
            for (k, x) in left.iter().enumerate() {
                let t = part(x);
                if t != format!("s{k}") {
                    slots.push((k, t));
                }
            }
            // an entry slot that no statement, condition or value left behind mentions was dropped here
            let used = |k: usize| {
                let w = format!("s{k}");
                out.iter().chain(cond.iter().map(|c| &c.t)).chain(slots.iter().map(|x| &x.1)).any(|t| has_word(t, &w))
                    || left.get(k).is_some_and(|x| part(x) == w)
            };
            let dead_in = (0..d).filter(|&k| !used(k)).collect();
            let n = left.len();
            let blk = b.get_mut(&s).unwrap();
            blk.stmts = out;
            blk.cond = cond;
            blk.slots = slots;
            blk.dead_in = dead_in;
            for x in blk.succ.clone() {
                let nb = b.get_mut(&x).unwrap();
                match nb.depth {
                    None => nb.depth = Some(n),
                    Some(d) if d != n => bail!("block 0x{x:x} entered at depth {d} and {n}"),
                    _ => {}
                }
                todo.push(x);
            }
        }
        // a value left in a slot that every next block drops is not written (a call in it still runs)
        let keys: Vec<usize> = b.keys().copied().collect();
        for s in keys {
            let slots = std::mem::take(&mut b.get_mut(&s).unwrap().slots);
            let succ = b[&s].succ.clone();
            for (k, t) in slots {
                let line = if !succ.is_empty() && succ.iter().all(|x| b[x].dead_in.contains(&k)) {
                    if calls(&t) { Some(format!("{t};")) } else { None }
                } else {
                    Some(format!("s{k} = {t};"))
                };
                b.get_mut(&s).unwrap().stmts.extend(line);
            }
        }
        // blocks never reached from the entry (dead code) are left out
        let dead: Vec<usize> = order.iter().copied().filter(|x| !seen.contains(x)).collect();
        for x in &dead {
            for y in b[x].succ.clone() {
                if let Some(nb) = b.get_mut(&y) {
                    nb.pred.retain(|p| p != x);
                }
            }
            b.remove(x);
        }
        let order = order.into_iter().filter(|x| seen.contains(x)).collect();
        Ok((b, order))
    }
}

// ---- structure -----------------------------------------------------------------------------------------------

/// Immediate dominators (Cooper, Harvey and Kennedy) of the nodes reachable from `entry`.
fn idoms(entry: usize, succ: &dyn Fn(usize) -> Vec<usize>) -> HashMap<usize, usize> {
    let (mut post, mut seen) = (Vec::new(), HashSet::from([entry]));
    let mut stack = vec![(entry, succ(entry), 0usize)];
    while let Some(top) = stack.last_mut() {
        if top.2 < top.1.len() {
            let x = top.1[top.2];
            top.2 += 1;
            if seen.insert(x) {
                let sx = succ(x);
                stack.push((x, sx, 0));
            }
        } else {
            post.push(top.0);
            stack.pop();
        }
    }
    let num: HashMap<usize, usize> = post.iter().enumerate().map(|(i, &n)| (n, i)).collect();
    let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
    for &n in &post {
        for x in succ(n) {
            preds.entry(x).or_default().push(n);
        }
    }
    let mut idom = HashMap::from([(entry, entry)]);
    let mut changed = true;
    while changed {
        changed = false;
        for &n in post.iter().rev() {
            if n == entry {
                continue;
            }
            let ps: Vec<usize> = preds.get(&n).map_or(Vec::new(), |v| v.iter().copied().filter(|p| idom.contains_key(p)).collect());
            let Some(&first) = ps.first() else { continue };
            let mut new = first;
            for &p in &ps[1..] {
                let (mut a, mut b) = (new, p);
                while a != b {
                    while num[&a] < num[&b] {
                        a = idom[&a];
                    }
                    while num[&b] < num[&a] {
                        b = idom[&b];
                    }
                }
                new = a;
            }
            if idom.get(&n) != Some(&new) {
                idom.insert(n, new);
                changed = true;
            }
        }
    }
    idom
}

const EXIT: usize = usize::MAX;

fn postdoms(b: &BTreeMap<usize, Block>, order: &[usize]) -> HashMap<usize, Option<usize>> {
    let exits: Vec<usize> = order.iter().copied().filter(|s| b[s].succ.is_empty()).collect();
    let ipd = idoms(EXIT, &|n| if n == EXIT { exits.clone() } else { b[&n].pred.clone() });
    order.iter().map(|&s| (s, ipd.get(&s).copied().filter(|&x| x != EXIT))).collect()
}

fn dominates(idom: &HashMap<usize, usize>, a: usize, mut b: usize) -> bool {
    while b != a {
        match idom.get(&b) {
            Some(&nb) if nb != b => b = nb,
            _ => return false,
        }
    }
    true
}

fn is_cond(bl: &Block) -> bool {
    bl.ins.last().is_some_and(|i| i.kind() == 'B') && bl.succ.len() == 2 && bl.succ[0] != bl.succ[1] && bl.cond.is_some()
}

/// Blocks with no statements that only go on to one other block are skipped.
fn thread_jumps(b: &mut BTreeMap<usize, Block>, order: &mut Vec<usize>, fwd: &mut HashMap<usize, usize>) {
    for j in order[1..].to_vec() {
        let jb = &b[&j];
        if !jb.stmts.is_empty() || jb.succ.len() != 1 || jb.succ[0] == j || jb.cond.is_some() {
            continue;
        }
        let t = jb.succ[0];
        let preds = jb.pred.clone();
        fwd.insert(j, t);
        for p in &preds {
            let pb = b.get_mut(p).unwrap();
            for x in pb.succ.iter_mut() {
                if *x == j {
                    *x = t;
                }
            }
        }
        let tb = b.get_mut(&t).unwrap();
        tb.pred.retain(|&p| p != j);
        for p in preds {
            if !tb.pred.contains(&p) {
                tb.pred.push(p);
            }
        }
        b.remove(&j);
        order.retain(|&x| x != j);
    }
}

/// Whether the condition of `x` only keeps values without a case out of the switch `w`, whose default is `other`.
fn is_range_check(x: &Block, w: &Block, other: usize) -> bool {
    let (Some(c), Some(v), Some(table)) = (&x.cond, &w.cond, w.ins.last()) else { return false };
    let (Some(l), Some(r)) = (&c.l, &c.r) else { return false };
    if c.fx {
        return false;
    }
    let slot = v.t.strip_prefix('s').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let set = format!("{} = ", v.t);
    let held = x.stmts.iter().rev().filter(|_| slot).find_map(|t| t.strip_prefix(&set)?.strip_suffix(';')).unwrap_or(&v.t);
    let Ok(n) = r.t.parse::<u32>() else { return false };
    let first_out = match (c.op, x.succ.get(1) == Some(&other)) {
        (Some(">"), true) | (Some("<="), false) => n as u64 + 1,
        (Some(">="), true) | (Some("<"), false) => n as u64,
        _ => return false,
    };
    uncast(l).t == held && first_out >= table.d(0) as u64
}

/// `if (x > n) goto D; switch (x) {... default: D}`: the range check is the switch's own.
fn switch_bounds(b: &mut BTreeMap<usize, Block>, order: &mut Vec<usize>) {
    for x in order.clone() {
        let Some(xb) = b.get(&x) else { continue };
        if !is_cond(xb) || !matches!(xb.cond.as_ref().and_then(|c| c.op), Some(">" | ">=" | "<" | "<=")) {
            continue;
        }
        for w in xb.succ.clone() {
            let xb = &b[&x];
            let other = *xb.succ.iter().find(|&&y| y != w).unwrap();
            let wb = &b[&w];
            if wb.ins.last().map(|i| i.op) != Some(158) || wb.pred != [x] || !wb.stmts.is_empty() || wb.succ.first() != Some(&other) {
                continue;
            }
            if !is_range_check(xb, wb, other) {
                continue;
            }
            let wb = b.remove(&w).unwrap();
            order.retain(|&y| y != w);
            for &z in wb.succ.iter().collect::<BTreeSet<_>>() {
                let zb = b.get_mut(&z).unwrap();
                zb.pred.retain(|&p| p != w);
                if !zb.pred.contains(&x) {
                    zb.pred.push(x);
                }
            }
            let xb = b.get_mut(&x).unwrap();
            xb.ins.extend(wb.ins);
            xb.cond = wb.cond;
            xb.succ = wb.succ;
            break;
        }
    }
}

/// `if (p) {if (q) A else B} else B` -> `if (p && q) A else B`, and the || forms.
fn short_circuit(b: &mut BTreeMap<usize, Block>, order: &mut Vec<usize>) {
    let mut changed = true;
    while changed {
        changed = false;
        'outer: for &x in order.iter() {
            let Some(xb) = b.get(&x) else { continue };
            if !is_cond(xb) {
                continue;
            }
            for &y in &xb.succ {
                let yb = &b[&y];
                if y == x || !is_cond(yb) || !yb.stmts.is_empty() || yb.pred != [x] || y == order[0] {
                    continue;
                }
                let (p, a, bb) = (xb.cond.clone().unwrap(), xb.succ[1], xb.succ[0]);
                let (q, c, d) = (yb.cond.clone().unwrap(), yb.succ[1], yb.succ[0]);
                let (cond, t, f) = if y == bb && c == a {
                    (binop(&p, "||", &q), a, d)
                } else if y == bb && d == a {
                    (binop(&p, "||", &neg(&q)), a, c)
                } else if y == a && d == bb {
                    (binop(&p, "&&", &q), c, bb)
                } else if y == a && c == bb {
                    (binop(&p, "&&", &neg(&q)), d, bb)
                } else {
                    continue;
                };
                let yb = b.remove(&y).unwrap();
                for z in [c, d] {
                    b.get_mut(&z).unwrap().pred.retain(|&w| w != y);
                }
                for z in [t, f] {
                    let zb = b.get_mut(&z).unwrap();
                    if !zb.pred.contains(&x) {
                        zb.pred.push(x);
                    }
                }
                let xb = b.get_mut(&x).unwrap();
                xb.cond = Some(cond);
                xb.succ = vec![f, t];
                xb.ins.extend(yb.ins);
                let yy = y;
                order.retain(|&z| z != yy);
                changed = true;
                break 'outer;
            }
        }
    }
}

/// Loop header -> (its blocks, the block it leaves to): a back edge goes to a block that dominates it.
fn natural_loops(b: &BTreeMap<usize, Block>, order: &[usize], ipd: &HashMap<usize, Option<usize>>) -> HashMap<usize, (HashSet<usize>, Option<usize>)> {
    let idom = idoms(order[0], &|n| b[&n].succ.clone());
    let mut l: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &s in order {
        for &h in &b[&s].succ {
            if idom.contains_key(&s) && dominates(&idom, h, s) {
                let body = l.entry(h).or_insert_with(|| HashSet::from([h]));
                let mut todo = vec![s];
                while let Some(x) = todo.pop() {
                    if body.insert(x) {
                        todo.extend(b[&x].pred.iter().copied());
                    }
                }
            }
        }
    }
    l.into_iter()
        .map(|(h, body)| {
            let exits: BTreeSet<usize> = body.iter().flat_map(|x| b[x].succ.iter().copied()).filter(|y| !body.contains(y)).collect();
            let mut x = ipd.get(&h).copied().flatten();
            while let Some(v) = x.filter(|v| body.contains(v)) {
                x = ipd.get(&v).copied().flatten();
            }
            let ex = match x {
                Some(v) if exits.contains(&v) => Some(v),
                _ => exits.first().copied(),
            };
            (h, (body, ex))
        })
        .collect()
}

/// How deep blocks may nest: the text is written by recursion, and a browser's stack is small.
const MAX_NEST: usize = 200;

enum Line {
    Text(String),
    Label(usize),
}

struct Out<'b> {
    b: &'b BTreeMap<usize, Block>,
    ipd: HashMap<usize, Option<usize>>,
    loops: HashMap<usize, (Rc<HashSet<usize>>, Option<usize>)>,
    fwd: HashMap<usize, usize>,
    /// each switch block's case targets
    cases: HashMap<usize, Vec<usize>>,
    lines: Vec<Line>,
    labels: HashSet<usize>,
    done: HashSet<usize>,
    gotos: usize,
    nest: usize,
    too_deep: bool,
}

/// Where a loop's `continue` and `break` go, and its blocks.
#[derive(Clone)]
struct Ctx {
    hdr: Option<usize>,
    ex: Option<usize>,
    body: Option<Rc<HashSet<usize>>>,
    /// inside a switch of that loop, where `break` would only leave the switch
    in_switch: bool,
}

fn ends_jump(ls: &[Line]) -> bool {
    ls.iter().rev().find_map(|l| match l {
        Line::Text(t) => Some(["return", "break;", "continue;", "goto "].iter().any(|k| t.trim_start().starts_with(k))),
        Line::Label(_) => None,
    }).unwrap_or(false)
}

impl Out<'_> {
    fn w(&mut self, ind: usize, t: impl AsRef<str>) {
        self.lines.push(Line::Text(format!("{}{}", "    ".repeat(ind), t.as_ref())));
    }

    fn fwd(&self, mut x: usize) -> usize {
        while let Some(&y) = self.fwd.get(&x) {
            x = y;
        }
        x
    }

    fn jump(&mut self, ind: usize, x: usize, ctx: &Ctx) {
        if Some(x) == ctx.hdr {
            self.w(ind, "continue;");
        } else if Some(x) == ctx.ex && !ctx.in_switch {
            self.w(ind, "break;");
        } else if self.b.get(&x).is_some_and(|bl| bl.succ.is_empty() && bl.stmts.len() <= 3) {
            // a short block that ends the function: repeated here
            for t in self.b[&x].stmts.clone() {
                self.w(ind, t);
            }
        } else {
            self.w(ind, format!("goto L_{x:x};"));
            self.labels.insert(x);
            self.gotos += 1;
        }
    }

    fn seq(&mut self, s: Option<usize>, stop: Option<usize>, ind: usize, ctx: &Ctx) {
        if self.nest == MAX_NEST {
            self.too_deep = true;
        }
        if self.too_deep {
            return;
        }
        self.nest += 1;
        self.level(s, stop, ind, ctx);
        self.nest -= 1;
    }

    fn level(&mut self, mut s: Option<usize>, stop: Option<usize>, ind: usize, ctx: &Ctx) {
        while let Some(x) = s {
            if Some(x) == stop {
                return;
            }
            if self.done.contains(&x) || Some(x) == ctx.hdr || Some(x) == ctx.ex {
                self.jump(ind, x, ctx);
                return;
            }
            if let Some((body, ex)) = self.loops.get(&x).map(|(b, e)| (b.clone(), *e)) {
                let inner = Ctx { hdr: Some(x), ex, body: Some(body), in_switch: false };
                let bl = &self.b[&x];
                if bl.stmts.is_empty() && bl.ins.last().is_some_and(|i| i.kind() == 'B') && ex.is_some_and(|e| bl.succ.contains(&e)) && bl.succ.len() == 2 && bl.succ[0] != bl.succ[1] {
                    self.done.insert(x);
                    self.lines.push(Line::Label(x));
                    let stay = *bl.succ.iter().find(|&&y| Some(y) != ex).unwrap();
                    let c = bl.cond.clone().unwrap();
                    let cond = if bl.succ[1] == stay { c } else { neg(&c) };
                    self.w(ind, format!("while ({}) {{", cond.t));
                    self.seq(Some(stay), None, ind + 1, &inner);
                } else {
                    self.w(ind, "while (true) {");
                    let n = self.one(x, ind + 1, &inner, None);
                    self.seq(n, None, ind + 1, &inner);
                }
                self.w(ind, "}");
                s = ex;
                continue;
            }
            s = self.one(x, ind, ctx, stop);
        }
    }

    /// Block s and its branches; returns where this level goes on.
    fn one(&mut self, s: usize, ind: usize, ctx: &Ctx, stop: Option<usize>) -> Option<usize> {
        self.done.insert(s);
        self.lines.push(Line::Label(s));
        let bl = &self.b[&s];
        for t in bl.stmts.clone() {
            self.w(ind, t);
        }
        let last = *bl.ins.last().unwrap();
        let inside = |j: Option<usize>| j.filter(|j| ctx.body.as_ref().is_none_or(|b| b.contains(j)));
        let nxt;
        if last.kind() == 'B' && bl.succ.len() == 2 && bl.succ[0] != bl.succ[1] {
            let (fall, tgt) = (bl.succ[0], bl.succ[1]);
            let j = inside(self.ipd.get(&s).copied().flatten());
            let c = bl.cond.clone().unwrap();
            let (mut then_s, mut else_s, mut cnd) = (Some(fall), Some(tgt), neg(&c));
            if then_s == j {
                (then_s, else_s, cnd) = (Some(tgt), None, c);
            } else if else_s == j {
                else_s = None;
            }
            if else_s.is_some() && cnd.op == Some("!") {
                (then_s, else_s, cnd) = (else_s, then_s, neg(&cnd));
            }
            let start = self.lines.len();
            self.w(ind, format!("if ({}) {{", cnd.t));
            if then_s != j {
                self.seq(then_s, j, ind + 1, ctx);
            }
            let mid = self.lines.len();
            match else_s {
                None => self.w(ind, "}"),
                Some(_) if ends_jump(&self.lines[start + 1..mid]) => {
                    // the then part never falls through: the else part goes on at this level
                    self.w(ind, "}");
                    self.seq(else_s, j, ind, ctx);
                }
                Some(_) => {
                    self.w(ind, "} else {");
                    self.seq(else_s, j, ind + 1, ctx);
                    if ends_jump(&self.lines[mid + 1..]) {
                        // the else part never falls through: it goes first, the then part after at this level
                        let else_l: Vec<Line> = self.lines.drain(mid + 1..).collect();
                        let then_l: Vec<Line> = self.lines.drain(start + 1..mid).collect();
                        self.lines.truncate(start);
                        self.w(ind, format!("if ({}) {{", neg(&cnd).t));
                        self.lines.extend(else_l);
                        self.w(ind, "}");
                        self.lines.extend(then_l.into_iter().map(|l| match l {
                            Line::Text(t) => Line::Text(t.strip_prefix("    ").unwrap_or(&t).to_string()),
                            l => l,
                        }));
                    } else {
                        self.w(ind, "}");
                    }
                }
            }
            nxt = j;
        } else if last.op == 158 {
            let j = inside(self.ipd.get(&s).copied().flatten());
            let cond = bl.cond.clone().unwrap();
            let cases = self.cases.get(&s).cloned().unwrap_or_default();
            let mut by: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for (k, &t) in cases.iter().enumerate() {
                by.entry(self.fwd(t)).or_default().push(k);
            }
            self.w(ind, format!("switch ({}) {{", cond.t));
            let sctx = if j.is_some() { Ctx { hdr: ctx.hdr, ex: j, body: ctx.body.clone(), in_switch: false } } else { Ctx { in_switch: true, ..ctx.clone() } };
            for (t, ks) in by {
                for k in ks {
                    self.w(ind, format!("case {k}:"));
                }
                if Some(t) != j {
                    self.seq(Some(t), j, ind + 1, &sctx);
                }
                self.w(ind + 1, "break;");
            }
            let def = self.fwd(last.at + last.len);
            if Some(def) != j {
                self.w(ind, "default:");
                self.seq(Some(def), j, ind + 1, &sctx);
            }
            self.w(ind, "}");
            nxt = j;
        } else if matches!(last.kind(), 'R' | 'T') {
            return None;
        } else {
            // both ways of a branch go to one place: what its condition calls still runs
            if let Some(c) = bl.cond.as_ref().filter(|c| c.fx) {
                let c = if c.op == Some("!") { c.l.as_ref().unwrap() } else { c };
                self.w(ind, format!("{};", c.t));
            }
            nxt = bl.succ.first().copied();
        }
        let n = nxt?;
        if Some(n) == stop {
            return Some(n);
        }
        if Some(n) == ctx.hdr || Some(n) == ctx.ex || self.done.contains(&n) {
            self.jump(ind, n, ctx);
            return None;
        }
        Some(n)
    }
}

fn structure(pk: &Package, p: usize, b: &mut BTreeMap<usize, Block>, mut order: Vec<usize>) -> Result<(Vec<String>, usize)> {
    let mut fwd = HashMap::new();
    thread_jumps(b, &mut order, &mut fwd);
    switch_bounds(b, &mut order);
    short_circuit(b, &mut order);
    let ipd = postdoms(b, &order);
    let loops = natural_loops(b, &order, &ipd).into_iter().map(|(h, (body, ex))| (h, (Rc::new(body), ex))).collect();
    let mut cases = HashMap::new();
    for (&s, bl) in b.iter() {
        if let Some(i) = bl.ins.last().filter(|i| i.op == 158) {
            cases.insert(s, pk.cases(p, i).unwrap_or_default());
        }
    }
    let mut o = Out { b, ipd, loops, fwd, cases, lines: Vec::new(), labels: HashSet::new(), done: HashSet::new(), gotos: 0, nest: 0, too_deep: false };
    let top = Ctx { hdr: None, ex: None, body: None, in_switch: false };
    o.seq(Some(order[0]), None, 1, &top);
    if o.too_deep {
        bail!("blocks nest more than {MAX_NEST} deep");
    }
    // every block reached from the entry must be in the text, else code went missing
    let (mut reach, mut todo) = (HashSet::new(), vec![order[0]]);
    while let Some(x) = todo.pop() {
        if reach.insert(x) {
            todo.extend(o.b[&x].succ.iter().copied());
        }
    }
    let missing: BTreeSet<usize> = reach.iter().copied().filter(|x| !o.done.contains(x)).collect();
    if !missing.is_empty() {
        bail!("blocks {missing:x?} not placed");
    }
    let mut out = Vec::new();
    for l in &o.lines {
        match l {
            Line::Label(x) if o.labels.contains(x) => out.push(format!("L_{x:x}:")),
            Line::Label(_) => {}
            Line::Text(t) => out.push(t.clone()),
        }
    }
    // a `continue;` that ends a loop's body, and a jump right after another at the same depth, go
    let ind = |l: &str| l.len() - l.trim_start().len();
    let mut keep: Vec<String> = Vec::new();
    for (i, l) in out.iter().enumerate() {
        let t = l.trim();
        if t == "continue;" {
            if let Some(nx) = out.get(i + 1) {
                if nx.trim() == "}" && ind(nx) + 4 == ind(l) && closes_loop(&out, i + 1) {
                    continue;
                }
            }
        }
        if ["break;", "continue;", "return;"].contains(&t) && keep.last().is_some_and(|k| ["break;", "continue;"].contains(&k.trim()) && ind(k) == ind(l)) {
            continue;
        }
        keep.push(l.clone());
    }
    Ok((unread_slots(keep), o.gotos))
}

fn has_word(t: &str, w: &str) -> bool {
    let b = t.as_bytes();
    t.match_indices(w).any(|(k, _)| {
        let before = k == 0 || !(b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_');
        let after = b.get(k + w.len()).is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'_'));
        before && after
    })
}

/// Stack slots (`s0`, `s1`, ...) given a value that nothing reads (a value dropped on the way: `dup` then `pop`)
/// lose their assignment; a value with a call stays as a statement.
fn unread_slots(lines: Vec<String>) -> Vec<String> {
    let word = has_word;
    let slot = |l: &str| -> Option<(String, String)> {
        let (lhs, rhs) = l.trim_start().split_once(" = ")?;
        (lhs.starts_with('s') && lhs.len() > 1 && lhs[1..].bytes().all(|c| c.is_ascii_digit())).then(|| (lhs.to_string(), rhs.to_string()))
    };
    let slots: BTreeSet<String> = lines.iter().filter_map(|l| slot(l).map(|x| x.0)).collect();
    let unread: BTreeSet<&String> = slots.iter().filter(|sl| !lines.iter().any(|l| {
        let body = slot(l).filter(|(lhs, _)| lhs == *sl).map_or(l.as_str(), |_| l.split_once(" = ").unwrap().1);
        word(body, sl)
    })).collect();
    lines.into_iter().filter_map(|l| match slot(&l) {
        Some((lhs, rhs)) if unread.contains(&lhs) => calls(&rhs).then(|| format!("{}{rhs}", &l[..l.len() - l.trim_start().len()])),
        _ => Some(l),
    }).collect()
}

/// Whether the `}` at out[i] closes a while loop.
fn closes_loop(out: &[String], i: usize) -> bool {
    let ind = |l: &str| l.len() - l.trim_start().len();
    let d = ind(&out[i]);
    for l in out[..i].iter().rev() {
        if ind(l) == d && l.trim_end().ends_with('{') {
            return l.trim_start().starts_with("while");
        }
        if ind(l) < d {
            return false;
        }
    }
    false
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    enum A {
        I(u16, Vec<u8>),
        /// a branch or jmp to a label
        Br(u16, &'static str),
        L(&'static str),
        /// a switch: its case labels (its table goes in the data)
        Sw(Vec<&'static str>),
    }

    /// Code and data (switch tables) of a made-up function, labels resolved.
    fn asm(items: &[A]) -> (Vec<u8>, Vec<u8>) {
        let len = |a: &A| match a {
            A::I(_, o) => 2 + o.len(),
            A::Br(..) => 6,
            A::L(_) => 0,
            A::Sw(_) => 10,
        };
        let mut at = HashMap::new();
        let mut o = 0;
        for a in items {
            if let A::L(n) = a {
                at.insert(*n, o);
            }
            o += len(a);
        }
        let (mut code, mut data) = (Vec::new(), Vec::new());
        for a in items {
            let here = code.len() as i64;
            match a {
                A::I(op, ops) => {
                    assert_eq!(2 + ops.len(), crate::script::len_of(*op as usize), "opcode {op}");
                    code.extend(op.to_le_bytes());
                    code.extend(ops);
                }
                A::Br(op, l) => {
                    code.extend(op.to_le_bytes());
                    code.extend(((at[l] as i64 - here - 2) as i32).to_le_bytes());
                }
                A::Sw(ls) => {
                    code.extend(158u16.to_le_bytes());
                    code.extend((ls.len() as u32).to_le_bytes());
                    code.extend((data.len() as u32).to_le_bytes());
                    for l in ls {
                        data.extend(((at[l] as i64 - here - 2) as i32).to_le_bytes());
                    }
                }
                A::L(_) => {}
            }
        }
        (code, data)
    }

    /// An uncoded program: its hash, code, data and the programs it imports (after itself).
    pub(crate) fn program(hash: u32, (code, data): (Vec<u8>, Vec<u8>), imports: &[u32]) -> Vec<u8> {
        let mut d = vec![0u8; 0x410 + code.len() + data.len()];
        d[0x10..0x14].copy_from_slice(&hash.to_le_bytes());
        d[0x1C..0x24].copy_from_slice(&0x5936_CAB2_EADB_CE67u64.to_le_bytes());
        let (c, dt, im) = (0x400, 0x400 + code.len(), 0x200);
        d[0xE8..0xF0].copy_from_slice(&(BASE + c as u64).to_le_bytes());
        d[0xF0..0xF8].copy_from_slice(&(BASE + dt as u64).to_le_bytes());
        d[0xF8..0xFC].copy_from_slice(&(code.len() as u32).to_le_bytes());
        d[0x144..0x148].copy_from_slice(&(1 + imports.len() as u32).to_le_bytes());
        d[0x148..0x150].copy_from_slice(&(BASE + im as u64).to_le_bytes());
        for (k, h) in std::iter::once(&hash).chain(imports).enumerate() {
            d[im + 24 * k + 8..im + 24 * k + 12].copy_from_slice(&h.to_le_bytes());
        }
        d[c..c + code.len()].copy_from_slice(&code);
        d[dt..dt + data.len()].copy_from_slice(&data);
        d
    }

    fn text(progs: &[(String, Vec<u8>)], i: usize) -> String {
        let mut pk = Package::new(progs);
        pk.add_natives([(0x1234, "NS::SET_THING".to_string())].into());
        pk.program(i, Some(0)).unwrap()
    }

    fn one(items: &[A]) -> String {
        text(&[("t.zscript".to_string(), program(1, asm(items), &[]))], 0)
    }

    fn join<const N: usize>(parts: [Vec<A>; N]) -> Vec<A> {
        parts.into_iter().flatten().collect()
    }

    const THREADS: usize = 4;
    const ENTER1: [u8; 1] = [0x10];

    #[test]
    fn constants_read_as_names_labels_or_floats() {
        let c = Consts { joaat: HashMap::from([(vicerpf_core::hash::joaat("jason"), "Jason".to_string())]), labels: HashMap::from([(0x1234_5678, "Easter Egg VH".to_string())]), ..Default::default() };
        assert_eq!(konst(vicerpf_core::hash::joaat("jason") as i32, Some(&c)), "joaat(\"Jason\")");
        let both = Consts { labels: HashMap::from([(vicerpf_core::hash::joaat("jason"), format!("Jason */\n{}", "x".repeat(80)))]), joaat: c.joaat.clone(), ..Default::default() };
        assert_eq!(konst(vicerpf_core::hash::joaat("jason") as i32, Some(&both)), format!("joaat(\"Jason\") /* \"Jason * / {}...\" */", "x".repeat(51)));
        assert_eq!(konst(0x1234_5678, Some(&c)), "305419896 /* \"Easter Egg VH\" */");
        assert_eq!(konst(-1_082_130_432, Some(&c)), "-1.0f");
        assert_eq!(konst(1_127_481_344, None), "180.0f");
        assert_eq!(konst(20000, Some(&c)), "20000", "a small number stays a number");
        assert_eq!(konst(-1_292_674_011, Some(&c)), "-1292674011", "a hash nothing names stays the number");
    }

    #[test]
    fn a_64_bit_constant_reads_as_its_name() {
        let c = Consts { murmur64: HashMap::from([(murmur3_lo(b"kamacho"), "kamacho".to_string())]), ..Default::default() };
        assert_eq!(konst64(murmur3_lo(b"kamacho"), &c), "murmur64(\"kamacho\")");
        assert_eq!(konst64(0x1234_5678_9ABC, &c), "0x123456789abc");
        assert!(!calls("murmur64(\"kamacho\")") && !calls("joaat(\"jason\")") && calls("f_10(joaat(\"jason\"))"));
    }

    #[test]
    fn if_else_and_returns() {
        use A::*;
        let t = one(&[I(131, ENTER1.to_vec()), I(2, vec![]), Br(159, "else"), I(34, vec![]), I(145, vec![]), L("else"), I(35, vec![]), I(145, vec![])]);
        assert_eq!(t, "var f_0(arg0)  // +0x0\n{\n    if (arg0) {\n        return 1;\n    }\n    return 2;\n}\n\n");
    }

    #[test]
    fn a_loop_with_its_test_first() {
        use A::*;
        let t = one(&[
            I(131, vec![0x11]), I(33, vec![]), I(24, vec![]),
            L("top"), I(13, vec![]), I(2, vec![]), Br(179, "end"), I(260, vec![0]), Br(156, "top"),
            L("end"), I(13, vec![]), I(145, vec![]),
        ]);
        assert_eq!(t, "var f_0(arg0)  // +0x0\n{\n    local_0 = 0;\n    while (local_0 < arg0) {\n        local_0++;\n    }\n    return local_0;\n}\n\n");
    }

    #[test]
    fn a_switch() {
        use A::*;
        let t = one(&[
            I(131, ENTER1.to_vec()), I(2, vec![]), Sw(vec!["a", "b", "a"]), I(33, vec![]), I(145, vec![]),
            L("a"), I(45, vec![10]), I(145, vec![]), L("b"), I(45, vec![20]), I(145, vec![]),
        ]);
        assert!(t.contains("    switch (arg0) {\n    case 0:\n    case 2:\n        return 10;\n        break;\n    case 1:\n        return 20;\n        break;\n    default:\n        return 0;\n    }\n"), "{t}");
    }

    #[test]
    fn and_of_two_tests_and_a_native() {
        use A::*;
        // if (arg0 && arg1) SET_THING(arg0, 5); return;
        let t = one(&[
            I(131, vec![0x20]), I(2, vec![]), Br(159, "end"), I(3, vec![]), Br(159, "end"),
            I(2, vec![]), I(45, vec![5]), I(139, vec![0x34, 0x12, 0, 0, 2, 0]),
            L("end"), I(144, vec![]),
        ]);
        assert_eq!(t, "void f_0(arg0, arg1)  // +0x0\n{\n    if (arg0 && arg1) {\n        NS::SET_THING(arg0, 5);\n    }\n    return;\n}\n\n");
    }

    #[test]
    fn a_call_into_another_program_takes_its_signature() {
        use A::*;
        // b's f_0 takes 2 arguments and returns 1; a calls it and returns what it gives
        let b = program(2, asm(&[I(131, vec![0x20]), I(2, vec![]), I(3, vec![]), I(250, vec![]), I(145, vec![])]), &[]);
        let a = program(1, asm(&[I(131, ENTER1.to_vec()), I(2, vec![]), I(45, vec![7]), I(133, vec![1, 0, 0, 0, 0]), I(145, vec![])]), &[2]);
        let progs = [("x/a.zscript".to_string(), a), ("x/b.zscript".to_string(), b)];
        assert_eq!(text(&progs, 0), "var f_0(arg0)  // +0x0\n{\n    return b.f_0(arg0, 7);\n}\n\n");
        assert_eq!(text(&progs, 1), "var f_0(arg0, arg1)  // +0x0\n{\n    return arg0 + arg1;\n}\n\n");
    }

    /// Entries whose names differ only after the first dot are programs of their own, and a call says which one it
    /// goes to.
    #[test]
    fn programs_with_one_first_name_stay_apart() {
        use A::*;
        let gives = |hash, op| program(hash, asm(&[I(131, vec![0x00]), I(op, vec![]), I(145, vec![])]), &[]);
        let calls = |m| asm(&[I(131, vec![0x00]), I(133, vec![m, 0, 0, 0, 0]), I(145, vec![])]);
        let progs = [
            ("x/lib.zscript".to_string(), gives(1, 34)),
            ("x/lib.extra.zscript".to_string(), gives(2, 35)),
            ("x/one.zscript".to_string(), program(3, calls(1), &[1, 2])),
            ("x/two.zscript".to_string(), program(4, calls(2), &[1, 2])),
        ];
        assert!(text(&progs, 0).contains("return 1;"));
        assert!(text(&progs, 1).contains("return 2;"));
        assert!(text(&progs, 2).contains("return lib.f_0();"), "{}", text(&progs, 2));
        assert!(text(&progs, 3).contains("return lib.extra.f_0();"), "{}", text(&progs, 3));
    }

    /// An entry is found by its place, also where names are the same and where an entry before it does not read.
    #[test]
    fn a_damaged_entry_does_not_move_the_others() {
        use A::*;
        let gives = |hash, op| program(hash, asm(&[I(131, vec![0x00]), I(op, vec![]), I(145, vec![])]), &[]);
        let mut bad = gives(9, 34);
        bad[0xF8..0xFC].copy_from_slice(&u32::MAX.to_le_bytes());
        let progs = [("lib.zscript".to_string(), gives(1, 34)), ("bad.zscript".to_string(), bad), ("text.zscript".to_string(), b"hello".to_vec()), ("lib.zscript".to_string(), gives(2, 35))];
        let pk = Package::new(&progs);
        assert!(pk.program(0, None).unwrap().contains("return 1;"));
        assert!(pk.program(3, None).unwrap().contains("return 2;"));
        assert!(pk.program(1, None).unwrap_err().to_string().contains("code runs past"));
        assert!(pk.program(2, None).unwrap_err().to_string().contains("not a script program"));
        assert!(pk.program(4, None).unwrap_err().to_string().contains("no such script program"));
    }

    #[test]
    fn a_program_without_code_has_its_header_line() {
        let progs = [("empty.zscript".to_string(), program(1, (vec![], vec![]), &[]))];
        // a pointer to the end of the file is out of range, so there is something after the code
        let progs = progs.map(|(n, mut d)| { d.extend([0; 16]); (n, d) });
        assert_eq!(Package::new(&progs).program(0, None).unwrap(), "// program 00000001 (empty): 0 functions, 0 as code, 0 as listings\n\n");
    }

    #[test]
    fn blocks_that_nest_too_deep_stay_a_listing() {
        use A::*;
        let nested = |n: usize| {
            let mut v = vec![I(131, ENTER1.to_vec())];
            for _ in 0..n {
                v.extend([I(2, vec![]), Br(159, "end"), I(2, vec![]), I(45, vec![5]), I(139, vec![0x34, 0x12, 0, 0, 2, 0])]);
            }
            v.extend([L("end"), I(2, vec![]), I(2, vec![]), I(2, vec![]), I(2, vec![]), I(139, vec![0x34, 0x12, 0, 0, 4, 0]), I(144, vec![])]);
            one(&v)
        };
        assert!(nested(100).starts_with("void f_0(arg0)"));
        assert!(nested(5000).starts_with("// f_0: blocks nest more than 200 deep; its listing:"), "{}", &nested(5000)[..200]);
    }

    #[test]
    fn a_builtin_call_returns_its_value_or_stands_alone() {
        use A::*;
        // two 2-cell values compared by a builtin (4 cells in, 1 out): its value is returned, the values stay whole
        let t = one(&[I(131, vec![0x04]), I(20, vec![0, 2]), I(20, vec![2, 2]), I(138, vec![4, 21]), I(145, vec![])]);
        assert_eq!(t, "var f_0()  // +0x0\n{\n    return Guid.op_Equality(local_0, local_2);\n}\n\n");
        // a builtin that leaves the stack empty returns nothing: a statement
        let t = one(&[I(131, ENTER1.to_vec()), I(2, vec![]), I(138, vec![5, 200]), I(144, vec![])]);
        assert_eq!(t, "void f_0(arg0)  // +0x0\n{\n    builtin200.m5(arg0);\n    return;\n}\n\n");
    }

    #[test]
    fn a_function_with_an_unknown_effect_is_its_listing() {
        use A::*;
        // two builtin method calls: one function cannot tell both effects (one alone it solves from the return)
        let t = one(&[I(131, ENTER1.to_vec()), I(2, vec![]), I(138, vec![3, 200]), I(138, vec![5, 200]), I(145, vec![])]);
        assert!(t.starts_with("// f_0: +0x5 callbuiltin: no known stack effect; its listing:\n//         0  enter"), "{t}");
    }

    #[test]
    fn a_native_table_of_another_build_is_not_used() {
        use A::*;
        let calls = |n: u32| {
            let mut v = vec![I(131, vec![0x00])];
            v.extend((0..n).map(|k| I(139, [&(0x1000 + k).to_le_bytes()[..], &[0, 0]].concat())));
            v.push(I(144, vec![]));
            [("t.zscript".to_string(), program(1, asm(&v), &[]))]
        };
        let table = |n: u32| -> HashMap<u32, String> { (0..n).map(|k| (0x1000 + k, format!("NS::N{k}"))).collect() };
        let twenty = calls(20);
        let mut pk = Package::new(&twenty);
        assert_eq!(pk.called(), 20);
        assert!(pk.add_natives(table(19)));
        let t = pk.program(0, None).unwrap();
        assert!(t.contains("NS::N18();") && t.contains("native_1013();"), "{t}");
        assert!(!pk.add_natives(table(18)));
        assert!(pk.program(0, None).unwrap().contains("NS::N18();"), "the table before stays");
        assert!(!Package::new(&twenty).add_natives(table(18)));
        let none = calls(0);
        assert!(Package::new(&none).add_natives(HashMap::new()), "no natives called: nothing is wrong");
        assert!(crate::script::natives(b"{}").is_err() && crate::script::natives(b"<html>").is_err());
    }

    #[test]
    fn a_second_native_table_fills_the_gaps_of_the_first() {
        use A::*;
        let one = crate::script::natives(br#"{"natives": {"GOOD": {"rva": "0x1000", "namespace": "A"}, "_0xAB": {"rva": "0x1001", "namespace": "_UNNAMED"}, "_0xCD": {"rva": "0x1002", "namespace": "_UNNAMED"}}}"#).unwrap();
        let two = crate::script::natives(br#"{"build": "x", "B": {"0x1": {"name": "OTHER", "rva": "0x1000"}, "0xAB": {"name": "_FOUND", "rva": "0x01001"}}, "UNKNOWN": {"0xCD": {"name": "_0xCD", "rva": "0x1002"}}}"#).unwrap();
        assert!(crate::script::natives(br#"{"build": "x"}"#).is_err());
        let call = |k: u32| I(139, [&(0x1000 + k).to_le_bytes()[..], &[0, 0]].concat());
        let progs = [("t.zscript".to_string(), program(1, asm(&[I(131, vec![0]), call(0), call(1), call(2), I(144, vec![])]), &[]))];
        let mut pk = Package::new(&progs);
        assert!(pk.add_natives(one) && pk.add_natives(two));
        let t = pk.program(0, None).unwrap();
        assert!(t.contains("    A::GOOD();\n    B::_FOUND();\n    _UNNAMED::_0xCD();\n"), "{t}");
    }

    #[test]
    fn type_names_are_short() {
        for (long, short) in [
            ("TutorialData", "TutorialData"),
            ("System.Span`1<int>", "Span<int>"),
            ("System.Collections.Generic.Dictionary`2+KeyCollection+Enumerator<HashString, System.ValueTuple`2<bool, A.B>>", "Dictionary.KeyCollection.Enumerator<HashString, ValueTuple<bool, B>>"),
        ] {
            assert_eq!(short_type(long), short);
        }
    }

    #[test]
    fn constants_that_may_be_hashes_are_listed() {
        use A::*;
        let c = |v: i32| I(46, v.to_le_bytes().to_vec());
        let progs = [("t.zscript".to_string(), program(1, asm(&[I(131, vec![0x00]), c(7), c(-7), c(0x12345678), c(-2), c(0x12345678), I(48, 0xF57B_B1C9_7ED1_48F6u64.to_le_bytes().to_vec()), I(236, [5u64.to_le_bytes(), 0x42DC_813E_B4C3_3611u64.to_le_bytes()].concat()), c(-1_292_674_011), I(129, vec![6]), I(144, vec![])]), &[]))];
        let pk = Package::new(&progs);
        assert_eq!(pk.constants(0).unwrap(), Constants { short: [0x12345678, -1_292_674_011i32 as u32].into(), long: [5, 0x42DC_813E_B4C3_3611, 0xF57B_B1C9_7ED1_48F6].into() });
        assert!(pk.constants(1).is_err());
    }

    #[test]
    fn a_name_must_have_the_hash_and_read_as_a_name() {
        assert!(names_constant(joaat("jason"), "Jason"));
        assert!(!names_constant(joaat("jason") ^ 1, "Jason"));
        for t in ["ab", "1234", "two words", "folder/file"] {
            assert!(!names_constant(joaat(t), t), "{t}");
        }
    }

    /// The body of a made-up function, without its first and last lines.
    fn body(items: &[A]) -> String {
        let t = one(items);
        assert!(!t.starts_with("//"), "{t}");
        t.lines().skip(2).take_while(|l| *l != "}").map(|l| format!("{}\n", l.strip_prefix("    ").unwrap_or(l))).collect()
    }
    fn native(args: u8, ret: u8) -> A {
        A::I(139, vec![0x34, 0x12, 0, 0, args, ret])
    }

    #[test]
    fn a_value_read_before_a_store_keeps_its_old_value() {
        use A::*;
        let e = || I(131, vec![0x12]);
        // a swap of two locals
        assert_eq!(body(&[e(), I(13, vec![]), I(14, vec![]), I(24, vec![]), I(25, vec![]), I(144, vec![])]), "t1 = local_0;\nlocal_0 = local_1;\nlocal_1 = t1;\nreturn;\n");
        // x++ by hand: the value before is used
        assert_eq!(body(&[e(), I(13, vec![]), I(53, vec![]), I(258, vec![]), I(24, vec![]), I(145, vec![])]), "t1 = local_0;\nlocal_0 = local_0 + 1;\nreturn t1;\n");
        // another local is not in the way
        assert_eq!(body(&[e(), I(13, vec![]), I(33, vec![]), I(25, vec![]), I(145, vec![])]), "local_1 = 0;\nreturn local_0;\n");
        // a static, changed by a store to it or by a call, not by a store to another
        let st = |o: u8| I(94, vec![0, o]);
        assert_eq!(body(&[e(), st(16), I(33, vec![]), I(123, vec![0, 16]), I(145, vec![])]), "t1 = static_10;\nstatic_10 = 0;\nreturn t1;\n");
        assert_eq!(body(&[e(), st(16), native(0, 0), I(145, vec![])]), "t1 = static_10;\nNS::SET_THING();\nreturn t1;\n");
        assert_eq!(body(&[e(), st(16), I(33, vec![]), I(123, vec![0, 24]), I(145, vec![])]), "static_18 = 0;\nreturn static_10;\n");
        // a call as a later argument is read from left to right: nothing to save
        assert_eq!(body(&[e(), st(16), native(0, 1), native(2, 0), I(144, vec![])]), "NS::SET_THING(static_10, NS::SET_THING());\nreturn;\n");
        // a field of a local through its address is that local
        assert_eq!(body(&[e(), I(14, vec![]), I(22, vec![0]), I(33, vec![]), I(115, vec![8]), I(145, vec![])]), "t1 = local_1;\nlocal_0.f_8 = 0;\nreturn t1;\n");
        // a native may write a local whose address was given away
        assert_eq!(body(&[e(), I(13, vec![]), I(22, vec![0]), native(1, 0), I(145, vec![])]), "t1 = local_0;\nNS::SET_THING(&local_0);\nreturn t1;\n");
    }

    #[test]
    fn a_value_that_a_pointer_fills_is_not_copied_before() {
        use A::*;
        let e = || I(131, vec![0x01]);
        // a zeroed value and its address, kept in local_0 and written through
        let fill = || vec![e(), I(368, vec![1, 1]), I(24, vec![]), I(13, vec![]), I(40, vec![]), I(115, vec![0])];
        let mut v = fill();
        v.push(I(145, vec![]));
        assert_eq!(body(&v), "t1 = {};\nlocal_0 = &t1;\nlocal_0->f_0 = 7;\nreturn t1;\n");
        // so does a sum made of it before the write
        let t = body(&[e(), I(368, vec![1, 1]), I(24, vec![]), I(38, vec![]), I(250, vec![]), I(13, vec![]), I(40, vec![]), I(115, vec![0]), I(145, vec![])]);
        assert_eq!(t, "t1 = {};\nlocal_0 = &t1;\nt2 = t1 + 5;\nlocal_0->f_0 = 7;\nreturn t2;\n");
        // a copy made before the write keeps what it had
        let t = body(&[e(), I(368, vec![1, 1]), I(24, vec![]), I(53, vec![]), I(13, vec![]), I(40, vec![]), I(115, vec![0]), native(2, 0), I(144, vec![])]);
        assert!(t.contains("t2 = t1;\nlocal_0->f_0 = 7;\nNS::SET_THING(t1, t2);\n"), "{t}");
    }

    #[test]
    fn a_copied_cell_of_a_filled_value_leaves_the_value_alone() {
        use A::*;
        let t = body(&[I(131, vec![0x01]), I(368, vec![2, 1]), I(24, vec![]), I(53, vec![]), I(13, vec![]), I(40, vec![]), I(115, vec![8]), native(3, 0), I(144, vec![])]);
        assert_eq!(t, "t1 = {};\nlocal_0 = &t1;\nt2 = t1[1];\nlocal_0->f_8 = 7;\nNS::SET_THING(t1, t2);\nreturn;\n");
    }

    #[test]
    fn whole_numbers_do_not_read_as_tiny_floats() {
        use A::*;
        let f = |bits: u32| body(&[I(131, vec![0x00]), I(47, bits.to_le_bytes().to_vec()), I(145, vec![])]);
        assert_eq!(f(62), "return 62;\n");
        assert_eq!(f(0x8000_000B), "return 0x8000000b;\n");
        assert_eq!(f(1.5f32.to_bits()), "return 1.5f;\n");
        assert_eq!(f(0), "return 0.0f;\n");
    }

    #[test]
    fn stack_slots_are_written_as_if_at_once() {
        use A::*;
        // s0 and s1 swap places over a branch, by a slide
        let t = body(&[
            I(131, vec![0x10]), I(34, vec![]), I(35, vec![]), Br(156, "top"),
            L("top"), I(130, vec![2]), I(2, vec![]), Br(162, "top"),
            I(250, vec![]), I(145, vec![]),
        ]);
        assert!(t.contains("t1 = s0;\n    s0 = s1;\n    s1 = t1;\n") || t.contains("t1 = s0;\ns0 = s1;\ns1 = t1;\n"), "{t}");
    }

    #[test]
    fn select_picks_one_of_two_values() {
        use A::*;
        assert_eq!(body(&[I(131, vec![0x30]), I(2, vec![]), I(3, vec![]), I(4, vec![]), I(233, vec![]), I(145, vec![])]), "return arg0 ? arg2 : arg1;\n");
        assert_eq!(body(&[I(131, vec![0x10]), I(2, vec![]), I(234, vec![7, 9]), I(145, vec![])]), "return arg0 ? 9 : 7;\n");
        assert_eq!(body(&[I(131, vec![0x10]), I(2, vec![]), I(235, [7i32.to_le_bytes(), (-9i32).to_le_bytes()].concat()), I(34, vec![]), I(250, vec![]), I(145, vec![])]), "return (arg0 ? -9 : 7) + 1;\n");
    }

    #[test]
    fn instructions_read_as_the_interpreter_runs_them() {
        use A::*;
        let e = || I(131, vec![0x32]);
        let args = || [I(2, vec![]), I(3, vec![]), I(4, vec![])];
        let run = |x: Vec<A>| body(&std::iter::once(e()).chain(args()).chain(x).collect::<Vec<_>>());
        assert_eq!(run(vec![I(334, vec![]), I(145, vec![])]), "return clamp(arg0, arg1, arg2);\n");
        assert_eq!(run(vec![I(130, vec![3]), native(3, 0), I(144, vec![])]), "NS::SET_THING(arg2, arg0, arg1);\nreturn;\n");
        assert_eq!(run(vec![I(129, vec![2]), I(243, vec![16, 0]), I(146, vec![2])]), "return *arg0;\n");
        assert_eq!(run(vec![I(249, vec![3]), native(3, 0), I(144, vec![])]), "NS::SET_THING(*arg0, arg1, arg2);\nreturn;\n");
        assert_eq!(run(vec![I(392, vec![1]), I(144, vec![])]), "arg0[arg1] = arg2;\nreturn;\n");
        assert_eq!(run(vec![I(128, vec![]), I(155, vec![]), I(145, vec![])]), "return &arg0[arg1];\n");
        assert_eq!(run(vec![I(128, vec![]), I(378, vec![8, 0]), I(145, vec![])]), "return memcmp(arg0, arg1, 8) == 0;\n");
        // these only look at the values, for the game's change tracking
        assert_eq!(run(vec![I(462, vec![8, 0, 8, 0]), native(3, 0), I(144, vec![])]), "NS::SET_THING(arg0, arg1, arg2);\nreturn;\n");
    }

    #[test]
    fn a_condition_before_a_switch_is_kept_when_it_is_not_its_range_check() {
        use A::*;
        let sw = |test: A, n: u8, value: A| body(&[
            I(131, vec![0x10]), test, I(45, vec![n]), Br(173, "d"), value, Sw(vec!["a", "b"]), Br(156, "d"),
            L("a"), I(34, vec![]), I(145, vec![]), L("b"), I(35, vec![]), I(145, vec![]), L("d"), I(33, vec![]), I(145, vec![]),
        ]);
        let st = || I(94, vec![0, 16]);
        assert!(sw(I(2, vec![]), 1, st()).starts_with("if (arg0 > 1) {\n"), "another value");
        assert!(sw(I(2, vec![]), 0, I(2, vec![])).starts_with("if (arg0 > 0) {\n"), "another range");
        assert!(sw(I(2, vec![]), 1, I(2, vec![])).starts_with("switch (arg0) {\n"));
        assert!(sw(st(), 1, st()).starts_with("switch (static_10) {\n"));
        // two calls that read the same are still two calls
        assert!(sw(native(0, 1), 1, native(0, 1)).starts_with("if (NS::SET_THING() > 1) {\n"));
    }

    #[test]
    fn a_call_is_written_once() {
        use A::*;
        // two cells of one call over a branch
        let t = body(&[I(131, vec![0x10]), native(0, 2), I(2, vec![]), Br(159, "x"), native(0, 0), L("x"), I(146, vec![2])]);
        assert!(t.starts_with("t1 = NS::SET_THING();\ns0 = t1[0];\ns1 = t1[1];\n"), "{t}");
        let t = body(&[I(131, vec![0x00]), native(0, 1), I(55, vec![0]), I(250, vec![]), I(145, vec![])]);
        assert_eq!(t, "t1 = NS::SET_THING();\nreturn t1 + t1;\n");
        // a condition with a call and nothing behind it
        let t = body(&[I(131, vec![0x00]), native(0, 1), Br(159, "x"), Br(156, "x"), L("x"), I(144, vec![])]);
        assert_eq!(t, "NS::SET_THING();\nreturn;\n");
    }

    #[test]
    fn a_wide_static_address_keeps_its_offset() {
        use A::*;
        assert_eq!(body(&[I(131, vec![0x00]), I(433, vec![0, 0x34, 0x12, 0, 0]), I(145, vec![])]), "return &static_1234;\n");
    }

    #[test]
    fn a_switch_that_leaves_a_loop_does_not_say_break() {
        use A::*;
        let t = body(&[
            I(131, vec![0x10]), L("top"), I(2, vec![]), Sw(vec!["a", "b"]), Br(156, "top"),
            L("a"), native(0, 0), native(0, 0), native(0, 0), native(0, 0), I(33, vec![]), I(145, vec![]),
            L("b"), I(34, vec![]), I(145, vec![]),
        ]);
        let case = t.split("case 0:\n").nth(1).unwrap().trim_start();
        assert!(case.starts_with("goto L_"), "{t}");
        let label = format!("\n{}:\n", case[5..].split(';').next().unwrap());
        assert!(t.split("\n}\n").nth(1).is_some_and(|after| format!("\n{after}").contains(&label)), "after the loop: {t}");
    }

    #[test]
    fn unsigned_compares_say_so() {
        use A::*;
        let two = |op: u16| body(&[I(131, vec![0x20]), I(2, vec![]), I(3, vec![]), I(op, vec![]), I(145, vec![])]);
        assert_eq!(two(205), "return arg0 > arg1;\n");
        assert_eq!(two(206), "return (uint)arg0 > arg1;\n");
        assert_eq!(two(208), "return (ulong)arg0 > arg1;\n");
        assert_eq!(two(277), "return (uint)arg0 / arg1;\n");
        assert_eq!(two(299), "return (uint)arg0 >> arg1;\n");
        // a > 0 without a sign is what compilers write for a != 0
        assert_eq!(body(&[I(131, vec![0x10]), I(2, vec![]), I(33, vec![]), I(206, vec![]), I(145, vec![])]), "return arg0 != 0;\n");
        let t = body(&[I(131, vec![0x20]), I(2, vec![]), I(3, vec![]), Br(174, "x"), native(0, 0), L("x"), I(144, vec![])]);
        assert!(t.starts_with("if ((uint)arg0 <= arg1) {\n"), "{t}");
    }

    #[test]
    fn a_result_of_less_than_nothing_is_not_taken() {
        use A::*;
        let v = I(137, vec![1, 3, 4]);
        let t = one(&[I(131, vec![0x20]), I(2, vec![]), I(3, vec![]), v, I(144, vec![])]);
        assert!(t.starts_with("// f_0: ") && t.contains("no known stack effect"), "{t}");
    }

    #[test]
    fn globals_and_vectors_read_as_the_interpreter_runs_them() {
        use A::*;
        let e = || I(131, vec![0x60]);
        let g = |op: u16, more: &[u8]| I(op, [&[0, 0x34, 0x12, 0, 0][..], more].concat());
        assert_eq!(body(&[e(), g(504, &[]), I(146, vec![2])]), "return global_1234;\n");
        assert_eq!(body(&[e(), I(490, vec![0]), g(459, &[16, 0]), I(144, vec![])]), "global_1234 = arg0;\nreturn;\n");
        assert_eq!(body(&[e(), I(2, vec![]), g(459, &[0, 0]), I(144, vec![])]), "global_1234 = arg0;\nreturn;\n");
        let v = || [I(490, vec![0]), I(490, vec![2]), I(490, vec![4])];
        let three = |op: u16| body(&std::iter::once(e()).chain(v()).chain([I(op, vec![]), I(146, vec![2])]).collect::<Vec<_>>());
        assert_eq!(three(482), "return arg0 + arg2 * arg4;\n");
        assert_eq!(three(479), "return clamp(arg0, arg2, arg4);\n");
        let two = |op: u16| body(&[e(), I(490, vec![0]), I(490, vec![2]), I(op, vec![]), I(146, vec![2])]);
        assert_eq!((two(476), two(477), two(478)), ("return arg0 / arg2;\n".into(), "return min(arg0, arg2);\n".into(), "return max(arg0, arg2);\n".into()));
        assert_eq!(body(&[e(), I(401, vec![4, 21]), I(145, vec![])]), "return &Guid.op_Equality;\n");
    }

    #[test]
    fn built_in_methods_have_their_names_and_counts() {
        use A::*;
        let n = |ty: &str, m: &str, takes: u8| { let b = BUILTINS.iter().find(|b| b.1 == ty).unwrap(); (b.2.iter().position(|x| x.0 == m && x.1 == takes).unwrap() as u8, b.0 as u8) };
        let call = |ty: &str, m: &str, takes: u8| { let (m, t) = n(ty, m, takes); I(138, vec![m, t]) };
        let e = || I(131, vec![0x32]);
        assert_eq!(body(&[e(), I(2, vec![]), I(3, vec![]), call("String", "Concat", 2), I(145, vec![])]), "return String.Concat(arg0, arg1);\n");
        assert_eq!(body(&[e(), I(2, vec![]), I(3, vec![]), call("Object", "Finalize", 1), I(145, vec![])]), "arg1.Finalize();\nreturn arg0;\n");
        // through the address of a local, and a local by itself
        assert_eq!(body(&[e(), I(22, vec![0]), call("Int32", "ToString", 1), I(145, vec![])]), "return local_0.ToString();\n");
        let (m, t) = n("Random", ".ctor", 2);
        assert_eq!(body(&[e(), I(2, vec![]), I(367, vec![m, t]), I(145, vec![])]), "return new Random(arg0);\n");
        assert!(BUILTINS.windows(2).all(|w| w[0].0 < w[1].0), "they are looked up by number");
    }

    /// `op374` boxes what a pointer down the stack points at, and leaves the rest.
    #[test]
    fn a_value_is_boxed_where_it_is() {
        use A::*;
        let t = body(&[I(131, vec![0x30]), I(2, vec![]), I(3, vec![]), I(4, vec![]), I(374, vec![0, 0, 0, 0x80, 2]), native(3, 0), I(144, vec![])]);
        assert_eq!(t, "NS::SET_THING(arg0, box<Object>(*arg1), arg2);\nreturn;\n");
    }

    /// A type states what its methods take and give, also for one no code is there for (the engine has it).
    #[test]
    fn a_virtual_call_takes_its_counts_from_the_types_methods() {
        use A::*;
        // two calls of unknown results in one function: nothing could be solved from it
        let call = |slot: u8| I(136, vec![1, 1, 0, slot]);
        let code = asm(&[I(131, vec![0x10]), I(2, vec![]), call(0), I(2, vec![]), call(1), I(144, vec![])]);
        let mut d = program(1, code, &[]);
        let types = d.len();
        d.resize(types + 0x88 * 2 + 0x20 * 2, 0);
        let put = |d: &mut Vec<u8>, at: usize, b: &[u8]| d[at..at + b.len()].copy_from_slice(b);
        put(&mut d, 0x2C, &2u32.to_le_bytes());
        put(&mut d, 0x30, &(BASE + types as u64).to_le_bytes());
        let methods = types + 0x88 * 2;
        // type 0 has the methods, type 1 comes from it
        for (k, base) in [(0, u32::MAX), (1, 0u32)] {
            put(&mut d, types + 0x88 * k + 0x20, &base.to_le_bytes());
        }
        put(&mut d, types + 0x28, &(BASE + methods as u64).to_le_bytes());
        put(&mut d, types + 0x30, &2u32.to_le_bytes());
        for (slot, gives) in [(0u16, 1u8), (1, 0)] {
            let m = methods + 0x20 * slot as usize;
            put(&mut d, m + 4, &u32::MAX.to_le_bytes());
            put(&mut d, m + 0x12, &slot.to_le_bytes());
            put(&mut d, m + 0x14, &[gives | 0x80, 1]);
        }
        let t = text(&[("t.zscript".to_string(), d.clone())], 0);
        assert!(t.ends_with("{\n    t1 = arg0->T1_v0();\n    arg0->T1_v1();\n    return;\n}\n\n") || t.contains("arg0->T1_v0();\n    arg0->T1_v1();\n    return;"), "{t}");
        // with names: the type's by its hash, the methods' by theirs, and only names that have the hash
        put(&mut d, types + 0x88 + 0x10, &murmur3_lo(b"Some.Space.Thing`1<int>").to_le_bytes());
        put(&mut d, types + 0x10, &0x1234u64.to_le_bytes());
        put(&mut d, methods, &joaat_exact("GetFloat").to_le_bytes());
        // the second method is this function
        put(&mut d, methods + 0x20, &joaat_exact(".ctor").to_le_bytes());
        put(&mut d, methods + 0x24, &0u32.to_le_bytes());
        let progs = [("t.zscript".to_string(), d.clone())];
        let mut pk = Package::new(&progs);
        let types_list = format!("type_hash64\ttype_hash32\tname\tevidence\n0x{:016X}\t0x0\tSome.Space.Thing`1<int>\tx\n0x0000000000001234\t0x0\tWrong\tx\n", murmur3_lo(b"Some.Space.Thing`1<int>"));
        let methods_list = format!("method_hash32\tname\n0x{:08X}\tGetFloat\t0\n0x{:08X}\t.ctor\t0\n0x00000007\tWrong\t0\n", joaat_exact("GetFloat"), joaat_exact(".ctor"));
        assert_eq!((pk.add_names(&types_list), pk.add_names(&methods_list), pk.add_names("<html>\n0x\n")), (1, 2, 0));
        let t = pk.program(0, None).unwrap();
        assert!(t.contains("void f_0_ctor(arg0)  // +0x0\n") && t.contains("arg0->Thing<int>.GetFloat();") && t.contains("arg0->Thing<int>.ctor();"), "{t}");
        // a count of methods past the end of the file does no harm
        put(&mut d, types + 0x30, &u32::MAX.to_le_bytes());
        text(&[("t.zscript".to_string(), d)], 0);
    }

    /// Solving only what can change gives what solving everything gives: here a virtual call's result needs two rounds.
    #[test]
    fn the_short_way_to_solve_gives_the_same() {
        use A::*;
        let v = |t: u8, s: u8| I(137, vec![1, t, s]);
        let progs = [
            ("a.zscript".to_string(), program(1, asm(&[I(131, ENTER1.to_vec()), I(2, vec![]), v(3, 4), I(145, vec![])]), &[])),
            ("b.zscript".to_string(), program(2, asm(&[I(131, ENTER1.to_vec()), I(2, vec![]), v(3, 4), v(5, 6), I(145, vec![])]), &[])),
            ("c.zscript".to_string(), program(3, asm(&[I(131, ENTER1.to_vec()), I(2, vec![]), I(138, vec![3, 200]), I(138, vec![5, 200]), I(145, vec![])]), &[])),
            ("d.zscript".to_string(), program(4, asm(&[I(131, ENTER1.to_vec()), I(2, vec![]), I(145, vec![])]), &[])),
        ];
        let pk = Package::new(&progs);
        assert_eq!(pk.solved, pk.solve_all());
        assert_eq!(pk.solved.get(&Key::VirtBuiltin(5, 6)), Some(&1), "{:?}", pk.solved);
        assert!(!pk.solved.contains_key(&Key::Builtin(3, 200)));
    }

    #[test]
    fn an_element_of_unknown_size_is_as_big_as_the_others_in_its_function() {
        use A::*;
        let elem = |index: u16| vec![I(2, vec![]), I(index, vec![]), I(387, vec![])];
        // says the size of one element: arg0[arg1] = arg0[arg2]
        let copy = |cells: u8| join([vec![I(2, vec![]), I(3, vec![])], elem(4), vec![I(392, vec![cells])]]);
        let run = |code: Vec<A>| one(&join([vec![I(131, vec![0x32])], code, vec![I(144, vec![])]]));
        let two = |cells: u8| join([elem(3), elem(4), vec![native(cells, 0)]]);
        let listed = |t: &str| t.contains("its listing");
        assert!(listed(&run(two(4))));
        let t = run(join([copy(2), two(4)]));
        assert!(!listed(&t) && t.contains("arg0[arg1] = arg0[arg2];") && t.contains("NS::SET_THING(arg0[arg1]"), "{t}");
        assert!(listed(&run(join([copy(2), copy(3), two(4)]))));
        // a guess does not settle what other functions use too
        let t = run(join([copy(2), two(4), vec![I(2, vec![]), I(138, vec![3, 200])]]));
        assert!(listed(&t), "{t}");
        // what the stack says goes before the guess
        let t = run(join([copy(2), elem(3), vec![native(3, 0)]]));
        assert!(!listed(&t) && t.contains("NS::SET_THING(arg0[arg1]"), "{t}");
    }

    /// With VICERPF_GAME_DIR: every function of the story package decompiles or is a listing for a stack effect not
    /// known (the counts only go down), and a known function reads as it was checked against its listing: a binary
    /// search of 015c2a29d83811da (f_29ee), a static comparer made on first use.
    #[test]
    #[ignore = "reads the package: VICERPF_GAME_DIR=... cargo test --release -p rpfscript -- --ignored --nocapture"]
    fn every_script_function_decompiles() {
        let Some(progs) = crate::tests::story() else { return };
        assert_eq!(progs.len(), 745);
        let t = std::time::Instant::now();
        let mut pk = Package::parse(&progs);
        pk.index();
        let indexed = t.elapsed();
        pk.solve();
        let solved = t.elapsed() - indexed;
        println!("indexed in {indexed:?}, solved {} shapes in {solved:?}", pk.solved.len());
        let all = pk.every();
        let results: Vec<Result<usize, String>> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..THREADS).map(|t| {
                let (pk, all) = (&pk, &all);
                s.spawn(move || all.iter().skip(t).step_by(THREADS).map(|&(p, f)| pk.function(p, f).map(|x| x.1).map_err(|e| e.to_string())).collect::<Vec<_>>())
            }).collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        let (n, done, gotos) = (results.len(), results.iter().filter(|r| r.is_ok()).count(), results.iter().filter(|r| r.as_ref().is_ok_and(|g| *g > 0)).count());
        println!("{n} functions, {done} as code ({gotos} with a goto), {} as listings", n - done);
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        for e in results.iter().filter_map(|r| r.as_ref().err()) {
            // without its numbers: an address makes every one of them look like a reason of its own
            let words: Vec<&str> = e.split([' ', '(', ':']).filter(|w| !w.is_empty() && !w.starts_with(|c: char| c == '+' || c.is_ascii_digit())).collect();
            *why.entry(words.join(" ")).or_default() += 1;
        }
        let mut why: Vec<_> = why.into_iter().collect();
        why.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (w, c) in why.iter().take(12) {
            println!("{c:8}  {w}");
        }
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for k in pk.solved.keys() {
            *kinds.entry(format!("{k:?}").split('(').next().unwrap().to_string()).or_default() += 1;
        }
        println!("solved by kind: {kinds:?}");
        assert!(n >= 569_893, "{n} functions");
        assert!(n - done <= 1_000, "{} listings", n - done);
    }

    /// Where solving finds an element's size without the instruction after it, that instruction says the same.
    #[test]
    #[ignore = "reads the package: VICERPF_GAME_DIR=... cargo test --release -p rpfscript -- --ignored --nocapture"]
    fn the_next_instruction_takes_the_whole_element() {
        let Some(progs) = crate::tests::story() else { return };
        let mut pk = Package::parse(&progs);
        pk.index();
        let hints = pk.hints();
        pk.solved = pk.solve_all_from(first_known(), true);
        let (mut same, mut other) = (0, Vec::new());
        for (k, v) in &hints {
            match pk.solved.get(k) {
                Some(x) if matches!(k, Key::Elem(..)) => if x == v { same += 1 } else { other.push((k, x, v)) },
                _ => {}
            }
        }
        println!("elements: {same} of {} hints known without them and the same, not: {other:?}", hints.len());
        assert!(same > 1000 && other.is_empty());
    }

    /// What the types state of their virtual methods is what solving finds without it, and what the calls pass.
    #[test]
    #[ignore = "reads the package: VICERPF_GAME_DIR=... cargo test --release -p rpfscript -- --ignored --nocapture"]
    fn the_types_state_what_solving_finds() {
        let Some(progs) = crate::tests::story() else { return };
        let mut pk = Package::parse(&progs);
        pk.index();
        let stated = std::mem::take(&mut pk.stated);
        pk.solve();
        let solved: Vec<_> = pk.solved.iter().filter_map(|(k, v)| match k { Key::Virt(h, t, s) => Some(((*h, *t), *s, *v)), _ => None }).collect();
        pk.stated = stated;
        let (mut same, mut other, mut silent) = (BTreeMap::<i32, usize>::new(), Vec::new(), 0);
        for (t, slot, v) in solved {
            match pk.states(t, slot as usize) {
                Some(x) if x.gives as i32 == v => *same.entry(v).or_default() += 1,
                Some(x) => other.push((t, slot, v, x.gives)),
                None => silent += 1,
            }
        }
        println!("stated as solved, by result cells: {same:?}; not: {} {:x?}; not stated: {silent}", other.len(), &other[..other.len().min(6)]);
        let (mut right, mut wrong, mut open) = (0, 0, BTreeMap::<String, usize>::new());
        for (p, f) in pk.every() {
            for i in pk.body(p, f).iter().flatten().filter(|i| (135..=137).contains(&i.op)) {
                let (tok, slot) = vtok(i);
                match pk.resolve(p, tok).and_then(|t| pk.states(t, slot)) {
                    Some(x) if x.takes as usize == i.b(0) => right += 1,
                    Some(_) => wrong += 1,
                    None if pk.virt_ret(p, tok, slot).is_none() => {
                        let base = pk.resolve(p, tok).map(|(h, t)| { let q = &pk.progs[pk.by_hash[&h]]; u32_at(q.d, q.types + 0x88 * t as usize + 0x20) });
                        *open.entry(format!("op{} type {:?} base {base:x?} slot {slot}", i.op, tok >> 31)).or_default() += 1;
                    }
                    None => {}
                }
            }
        }
        let mut open: Vec<_> = open.into_iter().collect();
        open.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("arguments at calls: {right} as stated, {wrong} not; not stated and open: {:?}", &open[..open.len().min(12)]);
        assert!(other.len() * 50 < same.values().sum::<usize>() && wrong * 1000 < right);
    }

    #[test]
    #[ignore = "reads the package: VICERPF_GAME_DIR=... cargo test --release -p rpfscript -- --ignored --nocapture"]
    fn known_functions_read_as_checked_by_hand() {
        let Some(progs) = crate::tests::story() else { return };
        let pk = Package::new(&progs);
        // the speech request's defaults (`native`, 48391b87), as read by hand for V35: +10 -1, +14 0xA7D938A5, +1C 4,
        // +20 2, the ped's 16 bytes at +24, +34 2, +38 2, +3C..3F 1 1 1 0, +40 0
        let native = pk.by_hash[&0x4839_1B87];
        assert_eq!(pk.program(native, Some(0x1BB42)).unwrap(), "void f_1bb42(arg0)  // +0x1bb42
{
    arg0.f_8 = 0;
    initobj(&local_0, 4);
    arg0.f_c = local_0;
    arg0.f_10 = -1;
    arg0.f_14 = -1478936411;
    arg0.f_18 = 0;
    arg0.f_1c = 4;
    arg0.f_20 = 2;
    initobj(&arg0.f_24, 16);
    arg0.f_34 = 2;
    arg0.f_38 = 2;
    arg0.f_3c = 1;
    arg0.f_3e = 1;
    arg0.f_3d = 1;
    arg0.f_3f = 0;
    arg0.f_40 = 0;
    initobj(&arg0.f_44, 4);
    return;
}

");
        // a builtin's value in a condition (V47): an entity compared with a null one, 2 + 2 cells in and 1 out
        let headerdata = pk.by_hash[&0xB6CB_0CEB];
        assert_eq!(pk.program(headerdata, Some(0xCC66D)).unwrap(), "var f_cc66d(arg0, arg1)  // +0xcc66d
{
    initobj(&local_0, 16);
    if (Guid.op_Equality(arg0, local_0)) {
        return 0;
    }
    return native_3c07510(arg0);
}

");
        let f = pk.program(progs.iter().position(|p| p.0 == "015c2a29d83811da.zscript").unwrap(), Some(0x29ee)).unwrap();
        assert_eq!(f, "var f_29ee(arg0, arg1, arg2, arg3, arg4, arg5)  // +0x29ee
{
    if (!arg5) {
        local_0 = static_10;
        if (!local_0) {
            t1 = new T17();
            local_0 = t1;
            static_10 = local_0;
        }
        arg5 = local_0;
    }
    local_1 = arg2;
    local_2 = arg2 + arg3 - 1;
    while (true) {
        if (local_1 > local_2) {
            return ~local_1;
        }
        local_3 = local_1 + (local_2 - local_1 >> 1);
        local_4 = arg5->T22_v0(arg1[local_3], arg4);
        if (local_4) {
            if (local_4 < 0) {
                local_1 = local_3 + 1;
            } else {
                local_2 = local_3 - 1;
            }
            continue;
        }
        break;
    }
    return local_3;
}

");
    }
}
