//! Finds its way in the C# code of scripts. The website and the desktop app both use it.
pub mod hashes;
pub mod links;
pub mod models;
pub mod natives;
mod notes;
mod numbers;
mod words;

pub use notes::notes;
pub use numbers::{long_names, with_long_names, with_texts};
pub use words::{explain, sentences};

/// Makes a pattern where `\w`, `\d`, `\s`, `\S` and `\b` only know plain letters, like in JavaScript. The tables for all other
/// alphabets would make the website a lot larger.
fn regex(text: &str) -> regex::Regex {
    let (mut out, mut signs) = (String::new(), text.chars());
    while let Some(c) = signs.next() {
        match (c, if c == '\\' { signs.next() } else { None }) {
            (_, Some('w')) => out += "[0-9A-Za-z_]",
            (_, Some('d')) => out += "[0-9]",
            (_, Some('s')) => out += r"[\t-\r ]",
            (_, Some('S')) => out += r"[^\t-\r ]",
            (_, Some('b')) => out += r"(?-u:\b)",
            (c, next) => out.extend([c].into_iter().chain(next)),
        }
    }
    regex::Regex::new(&out).expect("a good pattern")
}
