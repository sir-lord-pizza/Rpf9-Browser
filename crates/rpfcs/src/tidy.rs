//! Makes the text of the decompiler shorter to read. Nothing here changes what the code says, only how it is written.

use std::collections::{BTreeSet, HashSet};

const DEEPEST: u32 = 64;

const SPACES: [&str; 6] = ["System.Collections.Generic", "System.Collections", "System.Threading.Tasks", "System.Threading", "System.Reflection", "System.Runtime.CompilerServices"];

/// `label` gives a readable name for the hash of a type, and `types` are the names that types of the scripts have.
pub fn tidy(code: &str, label: &dyn Fn(u64) -> Option<String>, types: &HashSet<String>) -> String {
    let text = rewrite(&casts(code), 0);
    let text = lines(&cell_zero(&text));
    let text = short_names(&text, types);
    relabel(&text, label)
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Where the text or comment that starts at `at` ends, or `at` when none does.
fn quiet(b: &[u8], at: usize) -> usize {
    let find = |from: usize, end: &[u8]| b[from..].windows(end.len()).position(|w| w == end).map_or(b.len(), |n| from + n);
    match (b[at], b.get(at + 1)) {
        (b'/', Some(b'/')) => find(at, b"\n"),
        (b'/', Some(b'*')) => (find(at + 2, b"*/") + 2).min(b.len()),
        (quote @ (b'"' | b'\''), _) => {
            let mut i = at + 1;
            while i < b.len() && b[i] != quote && b[i] != b'\n' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            (i + 1).min(b.len())
        }
        _ => at,
    }
}

/// The place of the bracket that closes the one at `open`.
fn close_of(b: &[u8], open: usize) -> Option<usize> {
    let (mut depth, mut i) = (0u32, open);
    while i < b.len() {
        let end = quiet(b, i);
        if end > i {
            i = end;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn split_arguments(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut out, mut from, mut i) = (Vec::new(), 0, 0);
    while i < b.len() {
        let end = quiet(b, i);
        if end > i {
            i = end;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => i = close_of(b, i).unwrap_or(b.len() - 1),
            b',' => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&s[from..]);
    out
}

/// Whether nothing in `e` can come apart when something is written directly before or after it.
fn is_whole(e: &str) -> bool {
    let b = e.as_bytes();
    let mut i = 0;
    if !b.first().is_some_and(|c| is_word(*c) || *c == b'(') || e.starts_with("new ") {
        return false;
    }
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => {
                let Some(close) = close_of(b, i) else { return false };
                // a cast, and not a value in brackets
                if i == 0 && b[i] == b'(' && b.get(close + 1).is_some_and(|c| !matches!(c, b'.' | b'[' | b'-')) {
                    return false;
                }
                i = close + 1;
            }
            b'-' if b.get(i + 1) == Some(&b'>') => i += 2,
            c if is_word(c) || c == b'.' => i += 1,
            b'<' => match b[i..].iter().position(|c| *c == b'>') {
                Some(n) if b[i..i + n].iter().all(|c| is_word(*c) || matches!(c, b'<' | b'.' | b',' | b' ' | b'[' | b']')) => i += n + 1,
                _ => return false,
            },
            _ => return false,
        }
    }
    true
}

fn whole(e: &str) -> String {
    if is_whole(e) { e.to_owned() } else { format!("({e})") }
}

/// The value at byte `offset` of what `pointer` points at, in the way the decompiler writes it too.
fn field(pointer: &str, offset: &str) -> Option<String> {
    let offset = match offset.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => offset.parse().ok()?,
    };
    let arrow = if pointer.starts_with('&') { "->" } else { "." };
    Some(format!("{}{arrow}f_{offset:X}", whole(pointer)))
}

fn number_type(bytes: &str) -> Option<&'static str> {
    Some(match bytes {
        "1" => "byte",
        "2" => "ushort",
        "4" => "uint",
        "8" => "",
        "16" => "Cells2",
        _ => return None,
    })
}

/// Whether `out` ends with a cast that already says how many bytes are read.
fn says_size(out: &str, bytes: &str) -> bool {
    let casts: &[&str] = match bytes {
        "1" => &["(byte)", "(sbyte)", "(bool)"],
        "2" => &["(ushort)", "(short)"],
        "4" => &["(uint)", "(int)"],
        "16" => &["(Cells2)"],
        _ => return false,
    };
    casts.iter().any(|cast| out.ends_with(cast))
}

struct Call<'a> {
    name: &'a str,
    /// What stands between `<` and `>`.
    of: &'a str,
    args: &'a [String],
    before: &'a str,
    after: &'a str,
}

impl Call<'_> {
    /// `text`, which is an operation, with brackets where it does not stand alone.
    fn grouped(&self, text: String) -> String {
        let before = self.before.trim_end();
        let after = self.after.trim_start();
        let alone = before.is_empty() || before.ends_with(['(', ',', '[']) || ends_an_assignment(before) || before.ends_with("return");
        if alone && (after.is_empty() || after.starts_with([',', ')', ']', ';'])) { text } else { format!("({text})") }
    }

    fn cast(&self, to: &str, value: &str) -> String {
        let text = format!("({to}){}", whole(value));
        if self.goes_on() { format!("({text})") } else { text }
    }

    fn goes_on(&self) -> bool {
        self.after.starts_with(['.', '[']) || self.after.starts_with("->")
    }

    fn replaced(&self) -> Option<String> {
        let args: Vec<&str> = self.args.iter().map(|a| a.trim()).collect();
        let pairs = |s: &str| s.starts_with('(') && split_arguments(&s[1..s.len().max(2) - 1]).len() > 1;
        Some(match (self.name, args.as_slice()) {
            ("addr", [x]) => {
                let at = format!("&{}", x.strip_prefix("ref ")?);
                if self.goes_on() { format!("({at})") } else { at }
            }
            ("load_bytes", [pointer, offset, bytes]) => {
                let (value, to) = (field(pointer, offset)?, number_type(bytes)?);
                if to.is_empty() || says_size(self.before, bytes) { value } else { self.cast(to, &value) }
            }
            ("store_bytes", [pointer, offset, bytes, value]) if self.after.starts_with([';', ')']) => {
                let to = number_type(bytes)?;
                let said = to.is_empty() || value.starts_with('(') || value.starts_with("Hash(") || value.starts_with("default") || value.starts_with(|c: char| c.is_ascii_digit());
                let value = if said { (*value).to_owned() } else { format!("({to}){}", whole(value)) };
                format!("{} = {value}", field(pointer, offset)?)
            }
            ("byte_offset_cell" | "byte_offset", [pointer, offset]) => {
                let at = format!("&{}", field(pointer, offset)?);
                if self.goes_on() { format!("({at})") } else { at }
            }
            ("unchecked", [x]) => x.strip_prefix("(int)").filter(|n| n.starts_with("0x"))?.to_owned(),
            ("del", [_, ..]) => {
                let all = self.args.join(",");
                let all = untyped(all.trim());
                if self.goes_on() { format!("({all})") } else { all }
            }
            ("box_at", [x]) => {
                let value = format!("({}){}", self.of, whole(x.strip_prefix('&').unwrap_or(x)));
                if self.goes_on() { format!("({value})") } else { format!("(object){value}") }
            }
            ("box", [x]) => {
                let value = format!("({}){}", self.of, whole(x));
                if self.goes_on() { format!("({value})") } else { format!("(object){value}") }
            }
            ("box", [_, ..]) => format!("(object)({})({})", self.of, args.join(", ")),
            ("packed_vector_subtract", [a, b]) if !pairs(a) && !pairs(b) => self.grouped(format!("{} - {}", operand(a), operand(b))),
            ("packed_vector_add", [a, b]) if !pairs(a) && !pairs(b) => self.grouped(format!("{} + {}", operand(a), operand(b))),
            ("packed_vector_scale", [a, b]) if !pairs(a) && !pairs(b) => self.grouped(format!("{} * {}", operand(a), operand(b))),
            ("packed_vector_dot3", [a, b]) => format!("Vector3.Dot({a}, {b})"),
            ("packed_vector_from_xyz", [x, y, z]) => format!("new Vector3({x}, {y}, {z})"),
            ("i32_to_f32" | "f64_to_f32", [x]) => self.cast("float", x),
            ("i32_to_f64" | "f32_to_f64", [x]) => self.cast("double", x),
            ("i32_to_i64", [x]) => self.cast("long", x),
            ("f32_to_i32" | "f64_to_i32", [x]) => self.cast("int", x),
            ("max_i32" | "max_f32", [a, b]) => format!("Math.Max({a}, {b})"),
            ("min_i32" | "min_f32", [a, b]) => format!("Math.Min({a}, {b})"),
            ("clamp_i32" | "clamp_f32", [x, low, high]) => format!("Math.Clamp({x}, {low}, {high})"),
            ("abs_i32" | "abs_f32", [x]) => format!("Math.Abs({x})"),
            ("sqrtf", [x]) => format!("MathF.Sqrt({x})"),
            _ => return None,
        })
    }
}

fn ends_an_assignment(before: &str) -> bool {
    before.ends_with(" =") || before.ends_with("+=") || before.ends_with("-=")
}

/// A side of an operation. A cast holds stronger than any operation, so it needs no brackets.
fn operand(e: &str) -> String {
    let mut rest = e;
    while let Some(close) = rest.starts_with('(').then(|| close_of(rest.as_bytes(), 0)).flatten() {
        let inside = &rest[1..close];
        if close + 1 == rest.len() || !inside.bytes().all(|b| is_word(b) || matches!(b, b'.' | b'*' | b'[' | b']')) {
            break;
        }
        rest = &rest[close + 1..];
    }
    let value = rest.strip_prefix("new ").or(rest.strip_prefix('-')).unwrap_or(rest);
    if is_whole(value) { e.to_owned() } else { format!("({e})") }
}

/// A small function without the types of its arguments, when they say nothing.
fn untyped(function: &str) -> String {
    let named = || {
        let close = close_of(function.as_bytes(), 0).filter(|_| function.starts_with('('))?;
        let rest = function[close + 1..].trim_start();
        let names = function[1..close].split(',').map(|p| p.trim().strip_prefix("Cell ")).collect::<Option<Vec<_>>>()?;
        rest.starts_with("=>").then(|| format!("({}) {rest}", names.join(", ")))
    };
    named().unwrap_or_else(|| function.to_owned())
}

/// A value in a box that is compared with nothing, and how much of the text after it that takes.
fn null_test(call: &Call) -> Option<(String, usize)> {
    let value = match call.args {
        [x] => whole(x.trim()),
        all => format!("({})", all.join(",").trim()),
    };
    let test = [" != 0", " == 0"].into_iter().find(|t| call.name == "box" && call.after.starts_with(t))?;
    let rest = &call.after[test.len()..];
    (!rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '.')).then(|| (format!("({}){value}{}null", call.of, &test[..4]), test.len()))
}

const CALLS: &[&str] = &[
    "addr", "load_bytes", "store_bytes", "byte_offset_cell", "byte_offset", "unchecked", "del", "box", "box_at", "packed_vector_subtract", "packed_vector_add", "packed_vector_scale", "packed_vector_dot3",
    "packed_vector_from_xyz", "i32_to_f32", "f64_to_f32", "i32_to_f64", "f32_to_f64", "i32_to_i64", "f32_to_i32", "f64_to_i32", "max_i32", "max_f32", "min_i32", "min_f32", "clamp_i32", "clamp_f32", "abs_i32",
    "abs_f32", "sqrtf",
];

fn rewrite(s: &str, depth: u32) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut from, mut i) = (0, 0);
    while i < b.len() {
        let end = quiet(b, i);
        if end > i {
            i = end;
            continue;
        }
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        let end = i + b[i..].iter().position(|c| !is_word(*c)).unwrap_or(b.len() - i);
        let name = &s[i..end];
        let member = i > 0 && b[i - 1] == b'.';
        let mut open = end;
        if !member && name.starts_with("box") && b.get(end) == Some(&b'<') {
            open = s[end..].find(">(").map_or(b.len(), |n| end + n + 1);
        }
        let close = (!member && depth < DEEPEST && b.get(open) == Some(&b'(') && CALLS.contains(&name)).then(|| close_of(b, open)).flatten();
        let Some(close) = close else {
            i = end;
            continue;
        };
        out.push_str(&s[from..i]);
        let args: Vec<String> = split_arguments(&s[open + 1..close]).into_iter().map(|a| rewrite(a, depth + 1)).collect();
        let of = s[end..open].trim_start_matches('<');
        let call = Call { name, of: of.strip_suffix('>').unwrap_or(of), args: &args, before: &out, after: &s[close + 1..] };
        if let Some((test, end)) = null_test(&call) {
            out.push_str(&test);
            from = close + 1 + end;
            i = from;
            continue;
        }
        let new = call.replaced().unwrap_or_else(|| format!("{}({})", &s[i..open], args.join(",")));
        out.push_str(&new);
        from = close + 1;
        i = from;
    }
    out + &s[from..]
}

/// Casts that only tell the C# compiler to believe the value.
fn casts(s: &str) -> String {
    s.replace("(void*)(Cell)(object)", "").replace("(Cell)(object)", "").replace("(object)(Cell)", "")
}

/// `((Cell*)(void*)&x)->f_0` is `x`.
fn cell_zero(s: &str) -> String {
    const START: &str = "((Cell*)(void*)&";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(START) {
        out.push_str(&rest[..at]);
        let found = &rest[at..];
        let end = close_of(found.as_bytes(), 0);
        let after = end.and_then(|end| found[end + 1..].strip_prefix("->f_0")).filter(|after| !after.starts_with(|c: char| c.is_ascii_alphanumeric()));
        match (end, after) {
            (Some(end), Some(after)) if is_whole(&found[START.len()..end]) => {
                out.push_str(&found[START.len()..end]);
                rest = after;
            }
            _ => {
                out.push_str(START);
                rest = &found[START.len()..];
            }
        }
    }
    out + rest
}

/// `unsafe` and what else is only there for the C# compiler.
fn lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut open: Vec<String> = Vec::new();
    let mut all = s.split_inclusive('\n').peekable();
    let mut last = "";
    while let Some(line) = all.next() {
        let bare = line.trim_end();
        if bare.trim_start().starts_with("// no functions of the program: ") {
            // declarations without code, which are only there so that the text compiles
            let depth = |l: &str| l.len() - l.trim_start().len();
            while all.next_if(|next| !next.trim().is_empty() && depth(next) >= depth(line)).is_some() {}
            if out.ends_with("\n\n") {
                out.pop();
            }
            continue;
        }
        if bare.trim_start() == "unsafe" {
            let indent = &bare[..bare.len() - "unsafe".len()];
            if all.peek().is_some_and(|next| next.trim_end() == format!("{indent}{{")) {
                all.next();
                open.push(format!("{indent}}}"));
                continue;
            }
        }
        if open.last().is_some_and(|close| *close == bare) {
            open.pop();
            continue;
        }
        if cleared_twice(last, bare.trim_start()) {
            continue;
        }
        last = bare.trim_start();
        let line = (0..open.len()).fold(line, |line, _| line.strip_prefix("    ").unwrap_or(line));
        out.push_str(&head(line));
    }
    out
}

/// Whether `line` clears what the line before it just made empty.
fn cleared_twice(before: &str, line: &str) -> bool {
    let cleared = || {
        let (name, bytes) = line.strip_prefix("zero_bytes(&")?.strip_suffix(");")?.split_once(", ")?;
        let (ty, names) = before.strip_suffix(';')?.split_once(' ')?;
        let cells: u32 = ty.strip_prefix("Cells")?.parse().ok()?;
        let made = names.split(", ").any(|n| n.strip_suffix(" = default") == Some(name));
        Some(made && bytes.parse::<u32>().ok()? <= cells * 8)
    };
    cleared().unwrap_or(false)
}

fn head(line: &str) -> std::borrow::Cow<'_, str> {
    let start = line.trim_start();
    let words = ["internal ", "public ", "private ", "protected ", "static ", "unsafe ", "class ", "struct ", "enum "];
    // the end of a head that is longer than one line
    if start.starts_with(|c: char| c.is_ascii_alphabetic()) && line.trim_end().ends_with("// base System.ValueType") {
        return line.replacen(" // base System.ValueType", "", 1).into();
    }
    if !words.iter().any(|w| start.starts_with(w)) {
        return line.into();
    }
    let mut new = line.replacen("unsafe ", "", 1);
    if ["class ", "struct ", "enum ", "interface "].iter().any(|kind| new.contains(kind)) {
        new = new.replacen(" // base System.Enum; implements System.IComparable", "", 1);
        new = new.replacen(" : object, ", " : ", 1);
        new = new.replacen(" : object\n", "\n", 1).replacen(" : object //", " //", 1);
    }
    new.into()
}

/// Types of .NET without their namespace, which goes to the top of the file.
fn short_names(s: &str, types: &HashSet<String>) -> String {
    let b = s.as_bytes();
    let mut used = BTreeSet::new();
    let mut out = String::with_capacity(s.len());
    let (mut from, mut i) = (0, 0);
    while i < b.len() {
        let end = quiet(b, i);
        if end > i {
            i = end;
            continue;
        }
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        let end = i + b[i..].iter().position(|c| !is_word(*c) && *c != b'.').unwrap_or(b.len() - i);
        let path = &s[i..end];
        let line = &s[s[..i].rfind('\n').map_or(0, |n| n + 1)..i];
        if path.starts_with("System.") && !line.starts_with("using") && !line.ends_with('.') {
            let space = SPACES.iter().copied().chain(["System"]).find(|space| path.strip_prefix(space).is_some_and(|rest| rest.starts_with('.')));
            if let Some(space) = space {
                let rest = &path[space.len() + 1..];
                let ty = rest.split('.').next().unwrap_or(rest);
                if ty.starts_with(|c: char| c.is_ascii_uppercase()) && !types.contains(ty) {
                    out.push_str(&s[from..i]);
                    from = end - rest.len();
                    used.insert(space);
                }
            }
        }
        i = end;
    }
    out.push_str(&s[from..]);
    let lacking: String = used.into_iter().map(|space| format!("using {space};\n")).filter(|line| !s.lines().take_while(|l| l.is_empty() || l.starts_with("using") || l.starts_with("//")).any(|l| l == line.trim_end())).collect();
    if lacking.is_empty() { out } else { with_usings(&out, &lacking) }
}

fn with_usings(s: &str, lacking: &str) -> String {
    match s.starts_with("using ").then_some(0).or_else(|| s.find("\nusing ").map(|n| n + 1)) {
        Some(at) => {
            let end = s[at..].find("\n\n").map_or(s.len(), |n| at + n + 1);
            let mut all: Vec<&str> = s[at..end].lines().chain(lacking.lines()).collect();
            all.sort_by_key(|l| (l.starts_with("using static"), l.trim_end_matches(';')));
            format!("{}{}\n{}", &s[..at], all.join("\n"), &s[end..])
        }
        None => format!("{lacking}\n{s}"),
    }
}

/// `type_` and a hash, with a word that says what kind of type it is.
pub fn relabel(s: &str, label: &dyn Fn(u64) -> Option<String>) -> String {
    const START: &str = "type_";
    let mut out = String::with_capacity(s.len());
    let mut from = 0;
    for (at, _) in s.match_indices(START) {
        let hash = s.get(at + START.len()..).map(|rest| rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().unwrap_or(""));
        let Some(hash) = hash.filter(|h| h.len() == 16 || h.len() == 8) else { continue };
        if at > 0 && is_word(s.as_bytes()[at - 1]) {
            continue;
        }
        if let Some(new) = u64::from_str_radix(hash, 16).ok().and_then(label) {
            out.push_str(&s[from..at]);
            out.push_str(&new);
            from = at + START.len() + hash.len();
        }
    }
    out + &s[from..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(code: &str) -> String {
        tidy(code, &|_| None, &HashSet::new())
    }

    fn all(rows: &[(&str, &str)]) {
        for (before, after) in rows {
            assert_eq!(plain(before), *after, "{before}");
        }
    }

    #[test]
    fn addresses_are_written_as_csharp_does() {
        all(&[
            ("f(addr(ref f_8.f_2C), 1);", "f(&f_8.f_2C, 1);"),
            ("x = addr(ref a[f(1, 2)]).b;", "x = (&a[f(1, 2)]).b;"),
            ("f(byte_offset_cell(local_1, 116));", "f(&local_1.f_74);"),
            ("f(byte_offset_cell(addr(ref local_26), 8));", "f(&(&local_26)->f_8);"),
            ("f(byte_offset(a, i * 8));", "f(byte_offset(a, i * 8));"),
            ("((Cell*)(void*)addr(ref f_2B0[f_29C]))->f_0 = 0;", "f_2B0[f_29C] = 0;"),
            ("((Cell*)(void*)addr(ref f_2B0))->f_08 = 0;", "((Cell*)(void*)&f_2B0)->f_08 = 0;"),
            ("x.addr(ref y);", "x.addr(ref y);"),
        ]);
    }

    #[test]
    fn bytes_that_are_read_or_written_are_fields() {
        all(&[
            ("a = load_bytes(load_bytes(b.f_8, 0x10, 8), 0x18, 8);", "a = b.f_8.f_10.f_18;"),
            ("a = (int)load_bytes(b[0], 0xC, 4) + 1;", "a = (int)b[0].f_C + 1;"),
            ("a = load_bytes(b, 0x4, 4);", "a = (uint)b.f_4;"),
            ("a = load_bytes(b, 0x4, 4).c;", "a = ((uint)b.f_4).c;"),
            ("a = (int)load_bytes(b, 0x4, 1);", "a = (int)(byte)b.f_4;"),
            ("a = load_bytes((Cell)b, 0x4, 8);", "a = ((Cell)b).f_4;"),
            ("a = load_bytes(*(Cell*)p2, 0x8, 8)[1];", "a = (*(Cell*)p2).f_8[1];"),
            ("a = load_bytes(b, 0x8, 12);", "a = load_bytes(b, 0x8, 12);"),
            ("a = load_bytes(b, i, 8);", "a = load_bytes(b, i, 8);"),
            ("store_bytes(addr(ref Global_30), 0x0, 4, 0x290C10C4);", "(&Global_30)->f_0 = 0x290C10C4;"),
            ("store_bytes(a.f_8, 0x1B8, 8, local_24);", "a.f_8.f_1B8 = local_24;"),
            ("store_bytes(a, 0x4, 4, b + 1);", "a.f_4 = (uint)(b + 1);"),
            ("store_bytes(a, 0x4, 12, b);", "store_bytes(a, 0x4, 12, b);"),
        ]);
    }

    #[test]
    fn small_functions_lose_what_says_nothing() {
        all(&[
            ("f(del((Cell p1) =>\n{\n    g(del(() => h()));\n}), 1);", "f((p1) =>\n{\n    g(() => h());\n}, 1);"),
            ("f(del((void* p1) => 1));", "f((void* p1) => 1);"),
            ("f(del((Cell p1, Cell p2) => 1));", "f((p1, p2) => 1);"),
            ("x = del(this.func_0A401B);", "x = this.func_0A401B;"),
        ]);
    }

    #[test]
    fn helpers_are_written_as_the_operation() {
        all(&[
            ("a = packed_vector_subtract(new Vector3(-1f, 2f, 3f), b);", "a = new Vector3(-1f, 2f, 3f) - b;"),
            ("a = packed_vector_dot3(packed_vector_subtract(a, b), packed_vector_subtract(a, b)) < 2;", "a = Vector3.Dot(a - b, a - b) < 2;"),
            ("a = packed_vector_scale(0.1f, packed_vector_scale((int)b, c));", "a = 0.1f * ((int)b * c);"),
            ("a = packed_vector_subtract(b, (c[0], c[1]));", "a = packed_vector_subtract(b, (c[0], c[1]));"),
            ("a = i32_to_f32(b.c()) / 2f;", "a = (float)b.c() / 2f;"),
            ("a = i32_to_f32(b + 1);", "a = (float)(b + 1);"),
            ("a = max_i32(T() + 1, 1);", "a = Math.Max(T() + 1, 1);"),
            ("a = unchecked((int)0xF0317049);", "a = 0xF0317049;"),
            ("a = unchecked(b + 1);", "a = unchecked(b + 1);"),
            ("a = box_at<type_1>(&p1).GetHashCode();", "a = ((type_1)p1).GetHashCode();"),
            ("a = box<type_1>(p1) != 0;", "a = (type_1)p1 != null;"),
            ("a = box<T>(p1, p2) == 0;", "a = (T)(p1, p2) == null;"),
            ("a.b = (void*)(Cell)(object)new X();", "a.b = new X();"),
        ]);
    }

    #[test]
    fn texts_and_comments_stay() {
        let same = "f(\"addr(ref x) \\\" (\"); // addr(ref x)\ng('\"'); /* del(x) System.Array */\n// System.Array\n";
        assert_eq!(plain(same), same);
        assert_eq!(plain("f(\")\", addr(ref x));"), "f(\")\", &x);");
        // half a line of code is not a reason to stop
        for broken in ["addr(ref x", "box<", "load_bytes(", "\"", "/*", "del(()", "((Cell*)(void*)&", "unsafe\n{", ")", "type_", "'"] {
            plain(broken);
        }
    }

    #[test]
    fn unsafe_goes_away_with_its_block() {
        all(&[
            ("    unsafe\n    {\n        f();\n        if (a)\n        {\n        }\n    }\n    g();\n", "    f();\n    if (a)\n    {\n    }\n    g();\n"),
            ("    internal unsafe static void func_000001()\n", "    internal static void func_000001()\n"),
            ("    internal unsafe class type_1 : object, IDisposable\n", "    internal class type_1 : IDisposable\n"),
            ("    internal class type_1 : object // a closure\n", "    internal class type_1 // a closure\n"),
            ("    internal struct type_1 // base System.ValueType\n", "    internal struct type_1\n"),
            ("struct type_1 : IDisposable,\n    IEnumerator // base System.ValueType\n", "struct type_1 : IDisposable,\n    IEnumerator\n"),
            ("{\n    f();\n\n    // no functions of the program: what\n    object a => throw null;\n    int this[int i]\n    {\n        get => throw null;\n    }\n    bool b() => throw null;\n}\n", "{\n    f();\n}\n"),
            ("Cells5 a = default, b = default;\nzero_bytes(&b, 36);\n", "Cells5 a = default, b = default;\n"),
            ("Cells2 a = default;\nzero_bytes(&a, 36);\n", "Cells2 a = default;\nzero_bytes(&a, 36);\n"),
        ]);
    }

    #[test]
    fn namespaces_go_to_the_top() {
        let code = "// about\n\nusing System;\nusing static x;\n\nSystem.Array a = System.Collections.Generic.List<System.Type>.Of(b.System.c);\n";
        let after = "// about\n\nusing System;\nusing System.Collections.Generic;\nusing static x;\n\nArray a = List<Type>.Of(b.System.c);\n";
        assert_eq!(plain(code), after);
        let types = HashSet::from(["Array".to_owned()]);
        assert_eq!(tidy("using System;\n\nSystem.Array a;", &|_| None, &types), "using System;\n\nSystem.Array a;");
    }

    #[test]
    fn a_label_keeps_the_hash() {
        let label = |hash: u64| (hash == 0xEDE4878D4051A04B).then(|| format!("enum_{hash:016X}"));
        assert_eq!(tidy("type_EDE4878D4051A04B a = b.type_EDE4878D4051A04B1 + type_2717911FE47C35F4;", &label, &HashSet::new()), "enum_EDE4878D4051A04B a = b.type_EDE4878D4051A04B1 + type_2717911FE47C35F4;");
    }
}
