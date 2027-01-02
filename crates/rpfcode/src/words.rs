//! What the words in the C# code of scripts mean.
use crate::regex;
use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Shared {
    words: Vec<(String, String)>,
    notes: Vec<String>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/words.json")).expect("our own list reads"));
static WORDS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| SHARED.words.iter().map(|(p, text)| (regex(p), text.as_str())).collect());

/// What a word means that the decompiler had to make.
pub fn explain(word: &str) -> Option<String> {
    WORDS.iter().find_map(|(p, text)| p.captures(word).map(|c| text.replace("$1", c.get(1).map_or("", |m| m.as_str()))))
}

/// The explanation that the decompiler gives with a script, one sentence each.
pub fn sentences(about: &str) -> Vec<String> {
    let text = about.lines().map(|l| l.trim_start_matches("//").trim()).collect::<Vec<_>>().join(" ");
    let Some((_, list)) = text.split_once("words: ") else { return Vec::new() };
    SHARED.notes.iter().cloned().chain(list.trim().trim_end_matches('.').split("; ").map(str::to_owned)).collect()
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
}
