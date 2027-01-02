//! Names and texts for the hashes in the C# code of scripts.
use std::collections::HashMap;
use vicerpf_core::hash::{joaat, name64};

/// More of a text than this does not help to read the code.
const LONGEST: usize = 60;

/// Reads the list of names with hashes of 64 bits. A name that does not fit its hash is left out.
pub fn long_names(list: &[u8]) -> HashMap<u64, String> {
    let name = |line: &str| {
        let (hash, rest) = line.split_once('\t')?;
        let (hash, text) = (u64::from_str_radix(hash.trim_start_matches("0x"), 16).ok()?, rest.split('\t').next()?);
        (name64(text) == hash).then(|| (hash, text.to_owned()))
    };
    String::from_utf8_lossy(list).lines().skip(1).filter_map(name).collect()
}

/// Calls `change` for each number in the code. Comments and texts in quotes stay as they are, but `change` also gets
/// `Hash("...")`. This is made by hand, because a library for patterns makes the website a lot larger.
fn each_number(code: &str, change: impl Fn(Number) -> Option<String>) -> String {
    let b = code.as_bytes();
    let is_word = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.');
    let mut out = String::with_capacity(code.len() + code.len() / 16);
    // everything before `done` is in `out`
    let (mut at, mut done) = (0, 0);
    while at < b.len() {
        let start = at;
        if b[at] == b'"' {
            at = text_end(b, at).unwrap_or(at + 1);
            continue;
        }
        if (at == 0 || b[at - 1] == b'\n') && code[at..].trim_start_matches(' ').starts_with("//") {
            at = code[at..].find('\n').map_or(b.len(), |i| at + i);
            continue;
        }
        if !is_word(&b[at]) {
            at += 1;
            continue;
        }
        at += b[at..].iter().take_while(|c| is_word(c)).count();
        let word = &code[start..at];
        let new = if word == "Hash" && code[at..].starts_with("(\"") {
            let Some(end) = text_end(b, at + 1).filter(|end| b.get(*end) == Some(&b')') && *end > at + 3) else { continue };
            let text = &code[at + 2..end - 1];
            if text.contains('\\') {
                continue;
            }
            at = end + 1;
            change(Number::Word(text))
        } else if b[start].is_ascii_digit() {
            let minus = code[..start].ends_with('-') && !(start > 1 && is_word(&b[start - 2]));
            change(word.strip_prefix("0x").map_or_else(|| Number::Decimal(minus, word.trim_end_matches(['U', 'L'])), Number::Hex))
        } else {
            None
        };
        if let Some(new) = new {
            out += &code[done..start];
            out += &new;
            done = at;
        }
    }
    out + &code[done..]
}

/// Where a text in quotes ends, if it does so in the same line.
fn text_end(b: &[u8], from: usize) -> Option<usize> {
    let mut at = from + 1;
    loop {
        match b.get(at)? {
            b'"' => return Some(at + 1),
            b'\n' => return None,
            b'\\' if b.get(at + 1) != Some(&b'\n') => at += 2,
            b'\\' => return None,
            _ => at += 1,
        }
    }
}

enum Number<'a> {
    Word(&'a str),
    Hex(&'a str),
    /// Whether there is a minus in front, and the digits.
    Decimal(bool, &'a str),
}

/// Puts the names of hashes of 64 bits in the code. The decompiler only names shorter ones, and writes the others as numbers.
pub fn with_long_names(code: &str, names: &HashMap<u64, String>) -> String {
    if names.is_empty() {
        return code.to_owned();
    }
    let out = each_number(code, |n| {
        let hash = match n {
            Number::Hex(h) if h.len() > 8 => u64::from_str_radix(h, 16).ok()?,
            Number::Decimal(minus, d) if d.len() >= 10 => d.parse::<u64>().ok().map(|v| if minus { v.wrapping_neg() } else { v })?,
            _ => return None,
        };
        let minus = if matches!(n, Number::Decimal(true, _)) { "\u{1}" } else { "" };
        names.get(&hash).map(|name| format!("{minus}Hash64(\"{name}\")"))
    });
    // the minus belonged to the number that is now a name
    out.replace("-\u{1}", "")
}

/// Puts the English text of the game behind each hash.
pub fn with_texts(code: &str, texts: &HashMap<u32, String>) -> String {
    if texts.is_empty() {
        return code.to_owned();
    }
    each_number(code, |n| {
        let (hash, all) = match n {
            Number::Word(w) => (joaat(w), format!("Hash(\"{w}\")")),
            Number::Hex(h) if h.len() == 8 => (u32::from_str_radix(h, 16).ok()?, format!("0x{h}")),
            Number::Decimal(minus, d) if (6..=10).contains(&d.len()) => (d.parse::<u64>().ok().map(|v| if minus { v.wrapping_neg() } else { v } as u32)?, d.to_owned()),
            _ => return None,
        };
        let text = texts.get(&hash).filter(|t| !t.is_empty())?;
        let mut short: String = text.chars().take(LONGEST).collect();
        if short.len() < text.len() {
            short += "...";
        }
        Some(format!("{all} /* \"{}\" */", short.replace("*/", "* /").split(['\r', '\n']).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_stand_behind_their_hash() {
        let texts = HashMap::from([(0x1234ABCD, "a\r\ntext".to_owned()), (joaat("word"), "x".repeat(70)), (4_294_967_295 - 999_999, "minus".to_owned())]);
        let code = "// 0x1234ABCD\na(0x1234ABCD, \"0x1234ABCD\", Hash(\"word\"), -1000000, b.1234567);";
        let out = with_texts(code, &texts);
        assert_eq!(out, format!("// 0x1234ABCD\na(0x1234ABCD /* \"a text\" */, \"0x1234ABCD\", Hash(\"word\") /* \"{}...\" */, -1000000 /* \"minus\" */, b.1234567);", "x".repeat(60)));
    }

    #[test]
    fn long_hashes_become_names() {
        let names = HashMap::from([(0xF234_5678_9ABC_DEF0u64, "some_name".to_owned())]);
        let signed = (0xF234_5678_9ABC_DEF0u64 as i64).to_string();
        assert_eq!(with_long_names(&format!("a(0xF23456789ABCDEF0, {signed}, {signed}L, 0x12);"), &names), "a(Hash64(\"some_name\"), Hash64(\"some_name\"), Hash64(\"some_name\"), 0x12);");
    }
}
