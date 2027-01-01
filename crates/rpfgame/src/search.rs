use crate::scripts::Lists;
use crate::{FileId, Game, Item, Kind, Progress, guard};
use anyhow::{Context, Result};
use rayon::prelude::*;
use regex::Regex;
use rpfcore::script::Wanted;
use rpfcore::vicerpf::hash::{joaat, name64};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

/// Larger files are not converted to look for a hash in them.
const CONVERT_LIMIT: usize = 32 << 20;
const BEFORE: usize = 80;
const AFTER: usize = 120;

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    pub is_regex: bool,
    pub match_case: bool,
    /// Look in the files, and not at their names.
    pub in_files: bool,
    /// Patterns like `*.meta`, with a comma between them.
    pub include: String,
    pub exclude: String,
    pub most_per_file: usize,
}

#[derive(Clone, Debug)]
pub struct Match {
    /// The line, or 0 when it is not in a text.
    pub line: usize,
    pub preview: String,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub path: String,
    pub item: Item,
    pub matches: Vec<Match>,
    /// There is more than `matches` has.
    pub more: bool,
}

/// Patterns for paths, where `*` stands for anything in one name and `**` for anything.
struct Globs(Vec<(bool, Regex)>);

impl Globs {
    fn new(text: &str) -> Result<Globs> {
        let one = |p: &str| {
            let p = p.trim().replace('\\', "/");
            let p = p.trim_start_matches('/');
            let re = regex::escape(p).replace(r"\*\*/", ".*").replace(r"\*\*", ".*").replace(r"\*", "[^/]*").replace(r"\?", "[^/]");
            Ok((p.contains('/'), Regex::new(&format!("(?i)^(?:{re})$"))?))
        };
        Ok(Globs(text.split([',', ';', '\n']).filter(|p| !p.trim().is_empty()).map(one).collect::<Result<_>>()?))
    }

    fn fits(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        let tails = || std::iter::once(path).chain(path.match_indices('/').map(|(i, _)| &path[i + 1..]));
        self.0.iter().any(|(is_deep, re)| if *is_deep { tails().any(|t| re.is_match(t)) } else { re.is_match(name) })
    }
}

/// A hash as people and the files of the game write one.
#[derive(Debug, PartialEq)]
struct HashText {
    size: usize,
    values: Vec<u64>,
}

fn hash_text(text: &str) -> Option<HashText> {
    let t = text.trim();
    let bare = t.trim_start_matches('_');
    let (hex, has_mark) = bare.strip_prefix("0x").or(bare.strip_prefix("0X")).map_or((bare, false), |h| (h, true));
    let is_hex = hex.bytes().all(|b| b.is_ascii_hexdigit()) && (matches!(hex.len(), 8 | 16) || has_mark && (5..=16).contains(&hex.len()));
    let (mut size, mut values) = (4, Vec::new());
    if is_hex {
        size = if hex.len() > 8 { 8 } else { 4 };
        values.push(u64::from_str_radix(hex, 16).ok()?);
    }
    let digits = t.strip_prefix('-').unwrap_or(t);
    if (7..=20).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
        let n: i128 = t.parse().ok()?;
        if n < 1 << 64 && n >= -(1 << 63) {
            if !is_hex {
                size = if n < 1 << 32 && n >= -(1 << 31) { 4 } else { 8 };
            }
            values.push(if size == 4 { n as u32 as u64 } else { n as u64 });
        }
    }
    (!values.is_empty()).then_some(HashText { size, values })
}

impl HashText {
    // both orders of bytes are used in the files of the game
    fn bytes(&self) -> Vec<u8> {
        let both = |v: &u64| {
            let b = &v.to_be_bytes()[8 - self.size..];
            b.iter().rev().chain(b).copied().collect::<Vec<_>>()
        };
        self.values.iter().flat_map(both).collect()
    }

    /// Every way to write it, never as a part of something longer.
    fn pattern(&self) -> Result<fancy_regex::Regex> {
        let (mut hex, mut numbers) = (Vec::new(), Vec::new());
        for v in &self.values {
            let full = format!("{v:0width$x}", width = self.size * 2);
            let back: String = (0..self.size).rev().map(|i| &full[i * 2..i * 2 + 2]).collect();
            hex.extend([format!("(?:0x)?{full}"), format!("0x0*{v:x}"), back]);
            numbers.extend([v.to_string(), if self.size == 4 { (*v as i32).to_string() } else { (*v as i64).to_string() }]);
        }
        Ok(fancy_regex::Regex::new(&format!("(?i)(?<![0-9a-f])(?:{})(?![0-9a-f])|(?<![0-9a-z_.-])(?:{})(?![0-9a-z_.])", hex.join("|"), numbers.join("|")))?)
    }
}

struct Search<'a> {
    query: &'a Query,
    re: Regex,
    hash: Option<(HashText, fancy_regex::Regex)>,
    wanted: Wanted,
    natives: HashMap<u32, String>,
}

impl Search<'_> {
    fn new<'a>(query: &'a Query, lists: Option<&Lists>) -> Result<Search<'a>> {
        let source = if query.is_regex { query.text.clone() } else { regex::escape(query.text.trim()) };
        let re = regex::RegexBuilder::new(&source).case_insensitive(!query.match_case).build().context("this is not a good regular expression")?;
        let hash = if query.is_regex { None } else { hash_text(&query.text) };
        let text = query.text.trim();
        let is_name = hash.is_none() && !query.is_regex && text.len() > 2 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@.:-".contains(&b));
        let of_size = |size| hash.as_ref().filter(|h| h.size == size).map(|h| h.values.clone()).unwrap_or_default();
        let mut wanted = Wanted {
            hashes: if is_name { vec![joaat(text)] } else { of_size(4).into_iter().map(|v| v as u32).collect() },
            hashes64: if is_name { [name64(text)].into_iter().collect() } else { of_size(8).into_iter().collect() },
            natives: Default::default(),
            text: if query.is_regex { String::new() } else if query.match_case { text.to_owned() } else { text.to_lowercase() },
            exact: query.match_case,
        };
        let mut natives = HashMap::new();
        for (at, name, all) in lists.into_iter().flat_map(|l| l.names.places()) {
            // other tools write the name with ::
            let fits = |n: &str| re.is_match(n) || re.is_match(&n.replace('.', "::"));
            if text.len() > 2 && (fits(&name) || all.iter().any(|n| fits(n))) {
                wanted.natives.extend([at]);
            }
            natives.insert(at, name);
        }
        let hash = hash.map(|h| h.pattern().map(|p| (h, p))).transpose()?;
        Ok(Search { query, re, hash, wanted, natives })
    }

    fn in_text(&self, data: &[u8]) -> (Vec<Match>, bool) {
        let text = String::from_utf8_lossy(data);
        lines_of(&text, self.re.find_iter(&text).map(|m| m.range()), self.query.most_per_file)
    }

    fn in_file(&self, game: &Game, item: &Item) -> Result<(Vec<Match>, bool)> {
        let file = item.file.as_ref().context("not a file")?;
        let FileId::Entry(id, i) = file else {
            return Ok(self.in_text(&game.read(file)?));
        };
        let h = game.handle(id)?;
        if item.is_script() {
            let f = game.engine().find_in_script(h, *i, &self.wanted, &self.natives, self.query.most_per_file)?;
            if !f.found.is_empty() {
                let show = |f: &rpfcore::script::Found| Match { line: 0, preview: if f.does.is_empty() { f.what.to_string() } else { format!("{} in {}", f.what, f.does) } };
                return Ok((f.found.iter().map(show).collect(), f.more));
            }
        }
        // the fast search only knows upper and lower case for the letters a to z
        if self.query.is_regex || !self.query.match_case && !self.query.text.is_ascii() {
            return Ok(self.in_text(&game.read(file)?));
        }
        let (bytes, size) = self.hash.as_ref().map_or((Vec::new(), 0), |(h, _)| (h.bytes(), h.size));
        let found = game.engine().find(h, *i, self.query.text.trim().as_bytes(), !self.query.match_case, &bytes, size)?;
        if let Some(data) = found.data {
            return Ok(self.in_text(&data));
        }
        let Some((at, (_, pattern))) = found.hash_at.zip(self.hash.as_ref()) else { return Ok((Vec::new(), false)) };
        // a hash is only text after the file is converted, as the preview does
        if found.size <= CONVERT_LIMIT {
            for part in game.view(file).unwrap_or_default().iter().filter(|p| p.kind == "text") {
                let text = String::from_utf8_lossy(&part.bytes);
                let found = lines_of(&text, pattern.find_iter(&text).filter_map(|m| Some(m.ok()?.range())), self.query.most_per_file);
                if !found.0.is_empty() {
                    return Ok(found);
                }
            }
        }
        Ok((vec![Match { line: 0, preview: format!("As raw bytes, at 0x{at:X}") }], false))
    }
}

fn lines_of(text: &str, found: impl Iterator<Item = std::ops::Range<usize>>, most: usize) -> (Vec<Match>, bool) {
    let (mut out, mut line, mut scanned) = (Vec::new(), 1, 0);
    for m in found.filter(|m| !m.is_empty()) {
        if out.len() >= most {
            return (out, true);
        }
        line += text.as_bytes()[scanned..m.start].iter().filter(|b| **b == b'\n').count();
        scanned = m.start;
        let start = text[..m.start].rfind('\n').map_or(0, |i| i + 1);
        let end = text[m.end..].find('\n').map_or(text.len(), |i| m.end + i);
        let from = (start.max(m.start.saturating_sub(BEFORE))..=m.start).find(|i| text.is_char_boundary(*i)).unwrap_or(m.start);
        let to = (m.end..=end.min(m.end + AFTER)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(m.end);
        let preview = text[from..to].trim().chars().map(|c| if c.is_control() && c != '\t' { '·' } else { c }).collect();
        out.push(Match { line, preview });
    }
    (out, false)
}

/// Looks through every one of `files`, which `Game::walk` gives, with all threads. Each file with a match goes to `hit`.
pub fn search(game: &Game, files: &[(String, Item)], query: &Query, lists: Option<&Lists>, progress: &Progress, hit: &(dyn Fn(Hit) + Sync)) -> Result<()> {
    let search = Search::new(query, lists)?;
    let (include, exclude) = (Globs::new(&query.include)?, Globs::new(&query.exclude)?);
    progress.total.store(files.len(), Ordering::Relaxed);
    files.par_iter().for_each(|(path, item)| {
        if progress.is_stopped() {
            return;
        }
        let is_wanted = (include.0.is_empty() || include.fits(path)) && !exclude.fits(path);
        if is_wanted && !query.in_files && search.re.is_match(item.name.rsplit('/').next().unwrap_or(&item.name)) {
            hit(Hit { path: path.clone(), item: item.clone(), matches: Vec::new(), more: false });
        }
        if is_wanted && query.in_files && item.kind == Kind::File {
            // a file that can not be read has nothing to find
            if let Ok((matches, more)) = guard(|| search.in_file(game, item)) {
                if !matches.is_empty() {
                    hit(Hit { path: path.clone(), item: item.clone(), matches, more });
                }
            }
        }
        progress.add_done();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_read_in_every_way_to_write_it() {
        assert_eq!(hash_text("0x0EE2DFB2"), Some(HashText { size: 4, values: vec![0x0EE2DFB2] }));
        assert_eq!(hash_text("-1718321218"), Some(HashText { size: 4, values: vec![(-1718321218i32) as u32 as u64] }));
        assert_eq!(hash_text("0123456789abcdef").unwrap().size, 8);
        assert!(hash_text("hello").is_none() && hash_text("12345").is_none());
        let pattern = hash_text("0x0EE2DFB2").unwrap().pattern().unwrap();
        for (text, fits) in [("a 249749426 b", true), ("0xEE2DFB2", true), ("1249749426", false), ("b2dfe20e", true), ("x0EE2DFB2F", false)] {
            assert_eq!(pattern.is_match(text).unwrap(), fits, "{text}");
        }
    }

    #[test]
    fn patterns_fit_names_and_paths() {
        let fits = |p: &str, path: &str| Globs::new(p).unwrap().fits(path);
        assert!(fits("*.META, *.xml", "a/b/c.meta") && !fits("*.meta", "a/b.meta/c.txt"));
        assert!(fits("b/*.txt", "a/b/c.txt") && !fits("b/*.txt", "a/b/d/c.txt") && fits("a/**/c.txt", "a/b/d/c.txt"));
        assert!(!fits("", "a"));
    }

    #[test]
    fn a_match_knows_its_line() {
        let text = "one\ntwo é three\nthree";
        let (found, more) = lines_of(text, text.match_indices("three").map(|(i, m)| i..i + m.len()), 1);
        assert_eq!((found[0].line, found[0].preview.as_str(), more), (2, "two é three", true));
    }
}
