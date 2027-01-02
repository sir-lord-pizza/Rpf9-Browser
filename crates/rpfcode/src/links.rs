//! Where the words in the C# code of a script come from. 
use crate::regex;
use regex::Regex;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

/// What a word in the code points to. An empty `script` is the script itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Function { script: String, at: u32 },
    Value { script: String, name: String },
    Type { name: String },
}

const KEYWORDS: &str = " abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long nameof namespace new null object operator out override params partial private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile when where while yield get set value add remove ";
const MOST: usize = 200;

fn is_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'))
}

fn hash_of_type(name: &str) -> Option<&str> {
    let at = name.len().checked_sub(17).filter(|at| *at > 0 && name.is_char_boundary(*at))?;
    (name.as_bytes()[0].is_ascii_alphabetic() && name.as_bytes()[at] == b'_' && is_hex(&name[at + 1..])).then(|| &name[at..])
}

fn is_cell(name: &str) -> bool {
    name.strip_prefix("Global_").or(name.strip_prefix("Static_")).is_some_and(is_hex)
}

fn function_of(name: &str) -> Option<u32> {
    name.strip_prefix("func_").filter(|h| h.len() == 6 && is_hex(h)).and_then(|h| u32::from_str_radix(h, 16).ok())
}

/// Texts and comments have no links in them.
fn is_code(line: &str, column: usize) -> bool {
    static SKIP: LazyLock<Regex> = LazyLock::new(|| regex(r#""(?:[^"\\]|\\.)*"|/\*.*?\*/|//.*"#));
    !SKIP.find_iter(line).any(|m| m.range().contains(&column))
}

fn word_at(line: &str, column: usize) -> Option<Range<usize>> {
    let b = line.as_bytes();
    let (mut from, mut to) = (column.min(b.len()), column.min(b.len()));
    while from > 0 && is_part(b[from - 1]) {
        from -= 1;
    }
    while to < b.len() && is_part(b[to]) {
        to += 1;
    }
    (from < to).then_some(from..to)
}

/// The link under the mouse, and its place in the line.
pub fn link_at(line: &str, column: usize, is_script: &dyn Fn(&str) -> bool, is_type: &dyn Fn(&str) -> bool) -> Option<(Range<usize>, Link)> {
    static REST: LazyLock<Regex> = LazyLock::new(|| regex(r"^\.(func_[0-9A-F]{6}|(?:Global|Static)_[0-9A-F]+)\b"));
    static LABEL: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*[(:]"));
    let b = line.as_bytes();
    let Range { start: from, end: to } = word_at(line, column).filter(|w| is_code(line, w.start))?;
    let word = &line[from..to];
    let mut start = from;
    while start > 0 && (is_part(b[start - 1]) || b[start - 1] == b'.') {
        start -= 1;
    }
    let before = line[start..from].strip_suffix('.').unwrap_or(&line[start..from]);
    let ahead = &line[..from];
    let is_member = !before.is_empty() || ahead.ends_with("->") || ahead.strip_suffix('.').unwrap_or(ahead).ends_with([')', ']', '>']);
    let script = if is_script(before) { before.to_owned() } else { String::new() };
    let whole_from = if script.is_empty() { from } else { start };
    // a method of a value has its place in its name too
    if let Some(at) = function_of(word) {
        return Some((whole_from..to, Link::Function { script, at }));
    }
    if is_cell(word) {
        return (!is_member || !script.is_empty()).then(|| (whole_from..to, Link::Value { script, name: word.to_owned() }));
    }
    let whole = &line[start..to];
    if let Some(rest) = REST.captures(&line[to..]).filter(|_| is_script(whole)) {
        let (range, script) = (start..to + rest[0].len(), whole.to_owned());
        return Some((range, match function_of(&rest[1]) {
            Some(at) => Link::Function { script, at },
            None => Link::Value { script, name: rest[1].to_owned() },
        }));
    }
    if hash_of_type(word).is_some() || is_type(word) {
        return Some((from..to, Link::Type { name: word.to_owned() }));
    }
    let is_local = matches!(b[from], b'a'..=b'z' | b'_') && !KEYWORDS.contains(&format!(" {word} ")) && !word.strip_prefix("f_").is_some_and(is_hex);
    (!is_member && is_local && !is_script(word) && !LABEL.is_match(&line[to..])).then(|| (from..to, Link::Value { script: String::new(), name: word.to_owned() }))
}

fn line_start(text: &str, at: usize) -> usize {
    text.as_bytes()[..at].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)
}

fn line_from(text: &str, start: usize) -> &str {
    let rest = &text[start..];
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

fn word_places<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let b = text.as_bytes();
    text.match_indices(word).map(|m| m.0).filter(move |at| (*at == 0 || !is_part(b[at - 1])) && b.get(at + word.len()).is_none_or(|c| !is_part(*c)))
}

/// How far the start of a method is to the right.
fn method_head(line: &str) -> Option<usize> {
    static OWN: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:internal|public|private|protected|static|async)\b[^;=]*\("));
    // one that belongs to an interface has no other words in front
    static BARE: LazyLock<Regex> = LazyLock::new(|| regex(r"^\w[\w<>\[\],*]* ([\w.<>]+)\([^;]*\)(?: //.*)?$"));
    let depth = line.bytes().take_while(|b| *b == b' ').count();
    let rest = &line[depth..];
    let is_other = ["else", "return", "await", "new", "case", "throw", "goto", "yield"].iter().any(|w| rest.starts_with(w));
    (depth >= 4 && (OWN.is_match(rest) || !is_other && BARE.captures(rest).is_some_and(|c| !c[1].starts_with("inlined_")))).then_some(depth)
}

fn method_end(text: &str, start: usize, depth: usize) -> usize {
    let (rest, space) = (&text[start..], " ".repeat(depth));
    let next = rest.find("\n\n");
    let has_body = rest.find(&format!("\n{space}{{")).is_some_and(|open| next.is_none_or(|n| open < n));
    let end = if has_body { rest.find(&format!("\n{space}}}")).map(|i| i + depth + 2) } else { None };
    end.or(rest.find('\n')).map_or(text.len(), |i| start + i)
}

fn method_around(text: &str, at: usize) -> Option<Range<usize>> {
    let mut start = line_start(text, at);
    loop {
        if let Some(end) = method_head(line_from(text, start)).map(|depth| method_end(text, start, depth)).filter(|end| at <= *end) {
            return Some(start..end);
        }
        if start == 0 {
            return None;
        }
        start = line_start(text, start - 1);
    }
}

/// If the words in front of a function say that it is called there.
fn is_call(before: &str) -> bool {
    matches!(before.split(' ').next(), Some("return" | "await" | "else" | "throw" | "new" | "yield" | "case"))
}

/// Where a function starts in the text.
pub fn function_place(text: &str, at: u32) -> Option<usize> {
    static DECLARED: LazyLock<Regex> = LazyLock::new(|| regex(r"^ +([\w.<>\[\],][\w.<>\[\], ]*) $"));
    let name = format!("func_{at:06X}");
    word_places(text, &name).find_map(|place| {
        let start = line_start(text, place);
        let before = &text[start..place];
        if text[place + name.len()..].starts_with('(') && DECLARED.captures(before).is_some_and(|c| !is_call(&c[1])) {
            return Some(start);
        }
        before.ends_with("// ").then(|| method_around(text, start).map_or(start, |m| m.start))
    })
}

/// Where a type starts in the text. Its hash is enough, because the word in front of it is ours.
pub fn type_place(text: &str, name: &str) -> Option<usize> {
    static BEFORE: LazyLock<Regex> = LazyLock::new(|| regex(r"^ *(?:[a-z]+ )*(?:class|struct|enum|interface|delegate \S+) $"));
    let (hash, b) = (hash_of_type(name).unwrap_or(name), text.as_bytes());
    text.match_indices(hash).map(|m| m.0).filter(|at| b.get(at + hash.len()).is_none_or(|c| !is_part(*c))).find_map(|at| {
        let mut place = at;
        while place > 0 && is_part(b[place - 1]) {
            place -= 1;
        }
        let start = line_start(text, place);
        ((hash != name || place == at) && BEFORE.is_match(&text[start..place])).then_some(start)
    })
}

/// Where a value is made. From there, the places that change it.
pub fn value_places(text: &str, name: &str, pos: usize) -> Vec<usize> {
    static CHANGED: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?: (?:[^\w\s=!<>]{1,2}|<<|>>>?)?= |\+\+|--)"));
    static GIVEN: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:\b(?:ref|out) |&|\+\+|--)$"));
    let is_everywhere = is_cell(name);
    let room = if is_everywhere { None } else { method_around(text, pos) }.unwrap_or(0..text.len());
    let own = || word_places(&text[room.clone()], name).map(|at| room.start + at).filter(|at| *at == 0 || !matches!(text.as_bytes()[at - 1], b'.' | b'>'));
    let Some(first) = own().next() else { return Vec::new() };
    if !is_everywhere && !(first..=first + name.len()).contains(&pos) {
        return vec![first];
    }
    let is_change = |at: &usize| CHANGED.is_match(line_from(text, at + name.len())) || GIVEN.is_match(&text[line_start(text, *at)..*at]);
    let list: Vec<usize> = own().filter(is_change).take(MOST).filter(|at| *at != first).collect();
    if list.is_empty() { vec![first] } else { list }
}

/// The functions in the text, by their place in the game, and where the line starts that names them.
pub fn heads(text: &str) -> impl Iterator<Item = (u32, usize)> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| regex(r"(?m)^ +([\w.<>\[\],][\w.<>\[\], ]*) func_([0-9A-F]{6})\(|// func_([0-9A-F]{6})\b"));
    HEAD.captures_iter(text).filter(|c| !c.get(1).is_some_and(|m| is_call(m.as_str()))).filter_map(|c| Some((u32::from_str_radix(c.get(2).or(c.get(3))?.as_str(), 16).ok()?, c.get(0)?.start())))
}

/// The function that holds the instruction at `at`, and where it is in the text. The functions are not in the order of the game.
pub fn function_around(text: &str, at: u32) -> Option<(u32, Range<usize>)> {
    let (best, place) = heads(text).filter(|h| h.0 <= at).max_by_key(|h| (h.0, std::cmp::Reverse(h.1)))?;
    let line = line_start(text, place);
    Some((best, method_around(text, place).unwrap_or(line..line + line_from(text, line).len())))
}

/// The functions that have a place in the game, with that place, in the order of the text.
pub fn methods(text: &str) -> Vec<(u32, Range<usize>)> {
    // one time through the lines, because the largest scripts have many megabytes. `last` is the furthest end so far
    let mut all: Vec<(Range<usize>, usize)> = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        if let Some(depth) = method_head(line) {
            let end = method_end(text, start, depth);
            all.push((start..end, all.last().map_or(end, |a| a.1.max(end))));
        }
        start += line.len() + 1;
    }
    let around = |place: usize| {
        let before = &all[..all.partition_point(|m| m.0.start <= place)];
        before.iter().rev().take_while(|m| m.1 >= place).find(|m| m.0.end >= place).map(|m| m.0.clone())
    };
    let mut seen = HashSet::new();
    let mut out: Vec<_> = heads(text).filter_map(|(at, place)| around(place).filter(|_| seen.insert(at)).map(|m| (at, m))).collect();
    out.sort_by_key(|m| m.1.start);
    out
}

/// The call of a native at a place in a line, as its group and its name.
pub fn native_at(line: &str, column: usize) -> Option<(Range<usize>, &str, &str)> {
    natives_in(line).find(|n| n.0.start <= column && column <= n.0.end)
}

pub fn natives_in(line: &str) -> impl Iterator<Item = (Range<usize>, &str, &str)> {
    static CALL: LazyLock<Regex> = LazyLock::new(|| regex(r"\b([A-Z][A-Z0-9_]*)(?:\.|::)(\w+)\("));
    CALL.captures_iter(line).filter_map(|c| Some((c.get(0)?.start()..c.get(2)?.end(), c.get(1)?.as_str(), c.get(2)?.as_str())))
}

/// What the word at a place in a line means, when the decompiler had to make it.
pub fn meaning_at(line: &str, column: usize) -> Option<(Range<usize>, String)> {
    if line.get(..column)?.contains("//") {
        return None;
    }
    let word = word_at(line, column)?;
    Some((word.clone(), crate::explain(&line[word])?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "namespace a\n{\n    internal static class main\n    {\n        static int func_000200(int p0, ref int p1)\n        {\n            int num = p0;\n            num += Static_10;\n            shared.func_000300(num, Other_00000000000000AB.x);\n            return func_000100(1);\n        }\n\n        public int Method_1() // func_000100\n        {\n            return 0;\n        }\n    }\n\n    struct Thing_00000000000000AB\n    {\n    }\n}";

    fn link(line: &str, word: &str) -> Option<(String, Link)> {
        link_at(line, line.find(word).unwrap() + 1, &|s| s == "shared", &|t| t == "Vector3").map(|(r, l)| (line[r].to_owned(), l))
    }

    #[test]
    fn words_become_links() {
        let value = |script: &str, name: &str| Link::Value { script: script.into(), name: name.into() };
        assert_eq!(link("  shared.func_000300(num)", "func"), Some(("shared.func_000300".into(), Link::Function { script: "shared".into(), at: 0x300 })));
        assert_eq!(link("  shared.Static_1F = 2;", "shared"), Some(("shared.Static_1F".into(), value("shared", "Static_1F"))));
        assert_eq!(link("  int num = p0;", "num"), Some(("num".into(), value("", "num"))));
        assert_eq!(link("  Vector3 x", "Vec"), Some(("Vector3".into(), Link::Type { name: "Vector3".into() })));
        assert_eq!(link("  Foo_0123456789ABCDEF x", "Foo").unwrap().1, Link::Type { name: "Foo_0123456789ABCDEF".into() });
        for (line, word) in [("  return x.num;", "num"), ("  int a; // num", "num"), ("  Say(\"num\");", "num"), ("  return 1;", "return"), ("  f_10 = 1;", "f_10"), ("  call(1);", "call")] {
            assert_eq!(link(line, word), None, "{line}");
        }
    }

    #[test]
    fn places_are_found() {
        let line = |at: Option<usize>| at.map(|a| CODE[..a].matches('\n').count() + 1);
        assert_eq!([line(function_place(CODE, 0x200)), line(function_place(CODE, 0x100)), line(function_place(CODE, 0x999))], [Some(5), Some(13), None]);
        assert_eq!([line(type_place(CODE, "Other_00000000000000AB")), line(type_place(CODE, "main")), line(type_place(CODE, "num"))], [Some(19), Some(3), None]);
        let (made, used) = (CODE.find("num = p0").unwrap(), CODE.find("num, Other").unwrap());
        assert_eq!((value_places(CODE, "num", used), value_places(CODE, "num", made)), (vec![made], vec![CODE.find("num += ").unwrap()]));
    }

    #[test]
    fn a_call_is_not_the_start_of_a_function() {
        let code = "    void func_000001()\n    {\n        func_000002(1);\n        return func_000002(2);\n    }\n\n    int func_000002(int p0)\n    {\n    }";
        assert_eq!(heads(code).map(|h| h.0).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(function_place(code, 2), code.find("    int func"));
    }

    #[test]
    fn functions_have_a_place() {
        let words = |r: &Range<usize>| CODE[r.clone()].split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        let list = methods(CODE);
        assert_eq!(list.iter().map(|m| (m.0, words(&m.1))).collect::<Vec<_>>(), [(0x200, "static int func_000200(int".into()), (0x100, "public int Method_1()".into())]);
        assert!(list.iter().all(|m| CODE[m.1.clone()].ends_with('}')));
        let at = |at| function_around(CODE, at).map(|f| (f.0, words(&f.1)));
        assert_eq!([at(0x150), at(0x999), at(0x50)], [Some((0x100, "public int Method_1()".into())), Some((0x200, "static int func_000200(int".into())), None]);
    }

    #[test]
    fn natives_and_words_are_found() {
        let line = "  ENTITY.GET_X(local_1); // local_1";
        assert_eq!(native_at(line, 10), Some((2..14, "ENTITY", "GET_X")));
        assert!(native_at(line, 20).is_none() && meaning_at(line, 17).is_some() && meaning_at(line, 31).is_none());
    }
}
