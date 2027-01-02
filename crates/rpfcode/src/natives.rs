use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

/// A name of a native from one list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OtherName {
    pub name: String,
    pub source: String,
    /// How sure that list is, in a few words.
    pub sure: &'static str,
}

fn how_sure(confidence: &str) -> &'static str {
    let has = |words: &[&str]| words.iter().any(|w| confidence.contains(w));
    match () {
        _ if has(&["conflict"]) => "probably wrong",
        _ if has(&["verified", "behaviour", "official", "consensus", "adjudicated"]) => "checked in the game",
        _ if has(&["corroborated", "high"]) => "very likely",
        _ if has(&["inferred", "medium", "layout", "exe", "model"]) => "likely",
        _ => "not checked",
    }
}

/// The name without what is in front of it.
fn bare(name: &str) -> &str {
    name.rsplit(['.', ':']).next().unwrap_or(name).trim_start_matches('_')
}

struct Native {
    space: String,
    name: String,
    /// The place in the game, or 0.
    at: u32,
    /// Every name that a list has for it.
    all: Vec<OtherName>,
    row: Map<String, Value>,
}

/// The names of natives, the functions of the game that scripts call, from more than one list.
#[derive(Default)]
pub struct Natives(BTreeMap<String, Native>, OnceLock<HashMap<(String, String), String>>);

fn is_unnamed(name: &str) -> bool {
    name.starts_with("_0x")
}

fn has_types(row: &Map<String, Value>) -> bool {
    row.get("params").and_then(|p| p.get(0)).is_some_and(Value::is_object)
}

impl Natives {
    /// Adds a list. The first list goes first, except where it only has a made up number. `false` when this is no list.
    pub fn add(&mut self, json: &[u8], source: &str) -> bool {
        let Ok(Value::Object(all)) = serde_json::from_slice(json) else { return false };
        self.1 = OnceLock::new();
        // ViceHook has one list with a namespace in each native, OpenRage has a list for each namespace
        if let Some(Value::Object(own)) = all.get("natives") {
            for (name, row) in own {
                let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
                self.add_one(text("namespace"), name.clone(), text("id"), row, source);
            }
            return true;
        }
        for (space, list) in &all {
            for (hash, row) in list.as_object().into_iter().flatten() {
                self.add_one(space.clone(), row["name"].as_str().unwrap_or_default().to_owned(), hash.clone(), row, source);
            }
        }
        true
    }

    fn add_one(&mut self, space: String, name: String, hash: String, row: &Value, source: &str) {
        let hash = hash.to_lowercase();
        let digits = hash.strip_prefix("0x").unwrap_or_default();
        let (Some(row), false) = (row.as_object(), name.is_empty() || digits.is_empty() || digits.len() > 16 || !digits.bytes().all(|b| b.is_ascii_hexdigit())) else { return };
        let at = row.get("rva").and_then(Value::as_str).and_then(|t| u32::from_str_radix(t.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
        let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
        let one = |name: String, sure| OtherName { name, source: source.to_owned(), sure };
        let all = match text("estimate") {
            _ if !is_unnamed(&name) => vec![one(if space.is_empty() { name.clone() } else { format!("{space}::{name}") }, how_sure(text("confidence")))],
            "" => Vec::new(),
            guess => vec![one(guess.to_owned(), "a guess")],
        };
        let Some(old) = self.0.get_mut(&hash) else {
            self.0.insert(hash, Native { space, name, at, all, row: row.clone() });
            return;
        };
        if is_unnamed(&old.name) && !is_unnamed(&name) {
            (old.name, old.space) = (name, space);
        }
        // only OpenRage has parameters that are objects, with a type and a name
        if !has_types(&old.row) && has_types(row) {
            old.row = row.clone();
        }
        old.at = if old.at == 0 { at } else { old.at };
        old.all.extend(all);
    }

    /// One list for the C# decompiler, in the form of OpenRage.
    pub fn to_json(&self) -> Option<Vec<u8>> {
        let mut out: Map<String, Value> = Map::new();
        for (hash, n) in &self.0 {
            let mut row = n.row.clone();
            if !has_types(&row) {
                row.remove("params");
            }
            row.insert("name".into(), n.name.clone().into());
            let space = if n.space.is_empty() { "UNKNOWN" } else { &n.space };
            out.entry(space).or_insert_with(|| Value::Object(Map::new()))[hash] = Value::Object(row);
        }
        (!out.is_empty()).then(|| serde_json::to_vec(&out).unwrap_or_default())
    }

    /// The place, the name and every name of each native that has a place.
    pub fn places(&self) -> impl Iterator<Item = (u32, String, &[OtherName])> {
        self.0.values().filter(|n| n.at != 0).map(|n| (n.at, if n.space.is_empty() { n.name.clone() } else { format!("{}.{}", n.space, n.name) }, &n.all[..]))
    }
}

/// A native for the page.
#[derive(Serialize)]
pub struct Row<'a> {
    /// The place in the game, or 0.
    at: u32,
    space: &'a str,
    name: &'a str,
    all: &'a [OtherName],
    /// The names that are really different from its own.
    others: Vec<&'a OtherName>,
}

impl Native {
    fn others(&self) -> Vec<&OtherName> {
        let mut seen = vec![bare(&self.name)];
        self.all.iter().filter(|x| !seen.contains(&bare(&x.name)) && { seen.push(bare(&x.name)); true }).collect()
    }
}

impl Natives {
    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        self.0.values().map(|n| Row { at: n.at, space: &n.space, name: &n.name, all: &n.all, others: n.others() })
    }

    /// The other names of a native, by its name as the code writes it.
    pub fn other_names(&self, space: &str, name: &str) -> Vec<&OtherName> {
        let hashes = self.1.get_or_init(|| {
            let mut out = HashMap::new();
            for (hash, n) in &self.0 {
                let space = if n.space.is_empty() { "UNKNOWN" } else { &n.space };
                out.entry((space.to_owned(), n.name.clone())).or_insert_with(|| hash.clone());
            }
            out
        });
        hashes.get(&(space.to_owned(), name.to_owned())).and_then(|h| self.0.get(h)).map(Native::others).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lists_become_one() {
        let mut natives = Natives::default();
        natives.add(br#"{"ENTITY": {"0xAB": {"name": "_0xAB", "rva": "0x10", "params": [{"type": "int", "name": "a"}], "estimate": "GUESS"}}}"#, "one");
        natives.add(br#"{"natives": {"GET_IT": {"id": "0xab", "namespace": "ENTITY", "params": ["int"]}, "bad": {"id": "xyz"}}}"#, "two");
        assert_eq!(natives.places().map(|(at, name, all)| (at, name, all.len())).collect::<Vec<_>>(), [(0x10, "ENTITY.GET_IT".into(), 2)]);
        assert_eq!(natives.other_names("ENTITY", "GET_IT").iter().map(|x| (x.name.as_str(), x.sure)).collect::<Vec<_>>(), [("GUESS", "a guess")]);
        let out: Value = serde_json::from_slice(&natives.to_json().unwrap()).unwrap();
        assert_eq!(out["ENTITY"]["0xab"]["name"], "GET_IT");
        assert!(out["ENTITY"]["0xab"]["params"][0].is_object());
    }
}
