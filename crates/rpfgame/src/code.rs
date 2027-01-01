//! What the words in the C# code of scripts mean, and where things are in it.
use crate::scripts::Lists;
use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

const EXAMPLES: usize = 3;

#[derive(Deserialize)]
struct Shared {
    words: Vec<(String, String)>,
    notes: Vec<String>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/words.json")).expect("our own list reads"));
static WORDS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| SHARED.words.iter().map(|(p, text)| (Regex::new(p).expect("a good pattern"), text.as_str())).collect());
static NATIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([A-Z][A-Z0-9_]*)(?:\.|::)(\w+)\(").expect("a good pattern"));

/// What a word means that the decompiler had to make.
pub fn explain(word: &str) -> Option<String> {
    WORDS.iter().find_map(|(p, text)| p.captures(word).map(|c| text.replace("$1", c.get(1).map_or("", |m| m.as_str()))))
}

/// The explanation that the decompiler gives with a script, one sentence each.
pub(crate) fn sentences(about: &str) -> Vec<String> {
    let text = about.lines().map(|l| l.trim_start_matches("//").trim()).collect::<Vec<_>>().join(" ");
    let Some((_, list)) = text.split_once("words: ") else { return Vec::new() };
    SHARED.notes.iter().cloned().chain(list.trim().trim_end_matches('.').split("; ").map(str::to_owned)).collect()
}

/// The meaning of words and the other names of natives, as a comment for the top of a file.
pub fn notes(code: &str, lists: &Lists) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"//[^\n]*|\w+").expect("a good pattern"));
    let mut seen = HashSet::new();
    let mut meanings: Vec<(String, Vec<&str>, usize)> = Vec::new();
    for word in WORD.find_iter(code).map(|m| m.as_str()).filter(|w| !w.starts_with("//") && seen.insert(*w)) {
        let is_size = |start: &str| word.strip_prefix(start).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        // one line for all sizes together
        let text = match () {
            _ if is_size("Cells") => Some("Values of 8 bytes next to each other. The number says how many. It is not known what they are.".to_owned()),
            _ if is_size("Bytes") => Some("A field. The number says how many bytes it has. It is not known what kind of value it is.".to_owned()),
            _ => explain(word),
        };
        let Some(text) = text else { continue };
        match meanings.iter_mut().find(|m| m.0 == text) {
            None => meanings.push((text, vec![word], 0)),
            Some(m) if m.1.len() < EXAMPLES => m.1.push(word),
            Some(m) => m.2 += 1,
        }
    }
    let mut lines = Vec::new();
    if !meanings.is_empty() {
        lines.extend([String::new(), "WORDS".into()]);
    }
    for (text, words, more) in meanings {
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        lines.extend([format!("  {}{more}", words.join(", ")), format!("      {text}")]);
    }
    let calls: BTreeSet<(&str, &str)> = NATIVE.captures_iter(code).filter_map(|c| Some((c.get(1)?.as_str(), c.get(2)?.as_str()))).collect();
    let natives: Vec<String> = calls
        .into_iter()
        .filter_map(|(space, name)| {
            let others = lists.names.other_names(space, name);
            let head = format!("  {space}.{name}{}", if name.starts_with("_0x") { " has no known name, but may be" } else { "" });
            (!others.is_empty()).then(|| std::iter::once(head).chain(others.iter().map(|x| format!("      {} ({}, {})", x.name, x.source, x.sure))).collect::<Vec<_>>().join("\n"))
        })
        .collect();
    if !natives.is_empty() {
        lines.extend([String::new(), "OTHER NAMES FOR NATIVES".into()]);
        lines.extend(natives);
    }
    if lines.is_empty() {
        return String::new();
    }
    let text = lines.join("\n").replace("*/", "* /");
    format!("/*\n * NOTES\n{}\n */\n\n", text.lines().map(|l| format!(" * {l}").trim_end().to_owned()).collect::<Vec<_>>().join("\n"))
}

/// The line of the function that holds the instruction at `at`. The functions are not in the order of the game.
pub fn place_in_code(code: &str, at: u32) -> Option<usize> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^ +([\w.<>\[\], ]+) func_([0-9A-F]{6})\(|// func_([0-9A-F]{6})\b").expect("a good pattern"));
    let is_call = |c: &regex::Captures| c.get(1).is_some_and(|m| matches!(m.as_str().split(' ').next(), Some("return" | "await" | "else" | "throw" | "new" | "yield" | "case")));
    let heads = HEAD.captures_iter(code).filter(|c| !is_call(c)).filter_map(|c| Some((u32::from_str_radix(c.get(2).or(c.get(3))?.as_str(), 16).ok()?, c.get(0)?.start())));
    let (_, place) = heads.filter(|h| h.0 <= at).max_by_key(|h| (h.0, std::cmp::Reverse(h.1)))?;
    let start = place + code[place..].find(|c| c != '\n').unwrap_or(0);
    Some(code.as_bytes()[..start].iter().filter(|b| **b == b'\n').count() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_explained() {
        assert!(explain("Cells3").unwrap().starts_with("3 values"));
        assert!(explain("func_00AB12").is_some() && explain("hello").is_none());
        assert!(SHARED.notes.len() > 1);
    }

    #[test]
    fn a_place_is_in_the_function_before_it() {
        let code = "class a\n{\n    static void func_000200(int p0)\n    {\n        return func_000100(1);\n    }\n\n    public int Method_1() // func_000100\n}";
        assert_eq!([place_in_code(code, 0x150), place_in_code(code, 0x200), place_in_code(code, 0x50)], [Some(8), Some(3), None]);
    }

    #[test]
    fn notes_say_each_meaning_one_time() {
        let text = notes("local_1 local_2 local_3 local_4 // local_9\nHash(\"a\")", &Lists::default());
        assert!(text.contains(" *   local_1, local_2, local_3 and 1 more\n") && text.contains(" *   Hash\n") && text.ends_with(" */\n\n"));
        assert_eq!(notes("int x", &Lists::default()), "");
    }
}
