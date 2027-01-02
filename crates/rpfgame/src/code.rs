//! Notes about the C# code of a script, for a file.
use crate::scripts::Lists;
use regex::Regex;
use rpfcode::explain;
use rpfcode::links::natives_in;
use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

const EXAMPLES: usize = 3;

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
    let calls: BTreeSet<(&str, &str)> = natives_in(code).map(|n| (n.1, n.2)).collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_say_each_meaning_one_time() {
        let text = notes("local_1 local_2 local_3 local_4 // local_9\nHash(\"a\")", &Lists::default());
        assert!(text.contains(" *   local_1, local_2, local_3 and 1 more\n") && text.contains(" *   Hash\n") && text.ends_with(" */\n\n"));
        assert_eq!(notes("int x", &Lists::default()), "");
    }
}
