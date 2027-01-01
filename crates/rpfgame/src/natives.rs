use serde_json::{Map, Value};
use std::collections::BTreeMap;

struct Native {
    space: String,
    name: String,
    /// The place in the game, or 0.
    at: u32,
    /// Every name that a list has for it.
    all: Vec<String>,
    row: Map<String, Value>,
}

/// The names of natives, the functions of the game that scripts call, from more than one list.
#[derive(Default)]
pub struct Natives(BTreeMap<String, Native>);

fn is_unnamed(name: &str) -> bool {
    name.starts_with("_0x")
}

fn has_types(row: &Map<String, Value>) -> bool {
    row.get("params").and_then(|p| p.get(0)).is_some_and(Value::is_object)
}

impl Natives {
    /// Adds a list. The first list goes first, except where it only has a made up number.
    pub fn add(&mut self, json: &[u8]) {
        let Ok(Value::Object(all)) = serde_json::from_slice(json) else { return };
        // ViceHook has one list with a namespace in each native, OpenRage has a list for each namespace
        if let Some(Value::Object(own)) = all.get("natives") {
            for (name, row) in own {
                let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
                self.add_one(text("namespace"), name.clone(), text("id"), row);
            }
            return;
        }
        for (space, list) in &all {
            for (hash, row) in list.as_object().into_iter().flatten() {
                self.add_one(space.clone(), row["name"].as_str().unwrap_or_default().to_owned(), hash.clone(), row);
            }
        }
    }

    fn add_one(&mut self, space: String, name: String, hash: String, row: &Value) {
        let hash = hash.to_lowercase();
        let digits = hash.strip_prefix("0x").unwrap_or_default();
        let (Some(row), false) = (row.as_object(), name.is_empty() || digits.is_empty() || digits.len() > 16 || !digits.bytes().all(|b| b.is_ascii_hexdigit())) else { return };
        let at = row.get("rva").and_then(Value::as_str).and_then(|t| u32::from_str_radix(t.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
        let all = if is_unnamed(&name) { Vec::new() } else { vec![format!("{space}.{name}")] };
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
    pub fn places(&self) -> impl Iterator<Item = (u32, String, &[String])> {
        self.0.values().filter(|n| n.at != 0).map(|n| (n.at, if n.space.is_empty() { n.name.clone() } else { format!("{}.{}", n.space, n.name) }, &n.all[..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lists_become_one() {
        let mut natives = Natives::default();
        natives.add(br#"{"ENTITY": {"0xAB": {"name": "_0xAB", "rva": "0x10", "params": [{"type": "int", "name": "a"}]}}}"#);
        natives.add(br#"{"natives": {"GET_IT": {"id": "0xab", "namespace": "ENTITY", "params": ["int"]}, "bad": {"id": "xyz"}}}"#);
        assert_eq!(natives.places().map(|(at, name, all)| (at, name, all.len())).collect::<Vec<_>>(), [(0x10, "ENTITY.GET_IT".into(), 1)]);
        let out: Value = serde_json::from_slice(&natives.to_json().unwrap()).unwrap();
        assert_eq!(out["ENTITY"]["0xab"]["name"], "GET_IT");
        assert!(out["ENTITY"]["0xab"]["params"][0].is_object());
    }
}
