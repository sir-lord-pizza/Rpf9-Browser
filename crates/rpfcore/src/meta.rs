use crate::psin::{Dict, PsinContainer};
use anyhow::{bail, Result};
use std::collections::HashMap;
use std::fmt::Write as _;
use vicerpf_core::{hash, names, names::Names};

const CHUNK: u64 = 16 << 20;

pub fn exe_strings(read: &dyn Fn(u64, usize) -> Result<Vec<u8>>, size: u64) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let mut off = 0;
    while off < size {
        // overlap the chunks so a string across a boundary is still seen whole
        let len = (CHUNK + 256).min(size - off) as usize;
        let Ok(data) = read(off, len) else { break };
        names::tokens(&data, |t| {
            if t.len() < 64 && !t.contains(' ') && name_like(t) {
                map.entry(hash::joaat(t)).or_insert_with(|| t.to_string());
                map.entry(joaat_exact(t)).or_insert_with(|| t.to_string());
            }
        });
        off += CHUNK;
    }
    map
}

fn name_like(t: &str) -> bool {
    t.len() >= 3 && t.len() < 64 && t.bytes().any(|b| b.is_ascii_alphabetic()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@.:-".contains(&b))
}

pub fn listed(names: &Names) -> HashMap<u32, String> {
    let mut listed: HashMap<u32, &str> = HashMap::new();
    for n in names.all() {
        for part in n.split('/') {
            for t in [part, part.split('.').next().unwrap_or(part)] {
                if name_like(t) {
                    let has = listed.entry(hash::joaat(t)).or_insert(t);
                    if (t.contains('.'), t) < (has.contains('.'), *has) {
                        *has = t;
                    }
                }
            }
        }
    }
    listed.into_iter().map(|(h, t)| (h, t.to_string())).collect()
}

pub fn join(map: &HashMap<u32, String>) -> Vec<u8> {
    let mut v: Vec<&str> = map.values().map(String::as_str).collect();
    v.sort_unstable();
    v.join("\n").into_bytes()
}

pub fn split(text: &str) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for l in text.lines().filter(|l| !l.is_empty()) {
        map.entry(hash::joaat(l)).or_insert_with(|| l.to_string());
        map.entry(joaat_exact(l)).or_insert_with(|| l.to_string());
    }
    map
}

/// Jenkins one-at-a-time of `s` as written: the game's parser hashes its member names with their case.
pub fn joaat_exact(s: &str) -> u32 {
    let mut h: u32 = 0;
    for &c in s.as_bytes() {
        h = h.wrapping_add(c as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub enum Format {
    Paths,
    Words,
    Table,
    Json,
}

impl Format {
    pub fn of(n: u32) -> Format {
        match n {
            1 => Format::Words,
            2 => Format::Table,
            3 => Format::Json,
            _ => Format::Paths,
        }
    }
}

fn add_file_name(names: &mut Names, name: &str) -> bool {
    // hash lists write a resource's type as `.#dr`, `.#td`: the entry's name is what comes before it
    let stem = name.split(".#").next().unwrap_or(name).trim();
    !stem.is_empty() && stem.len() < 200 && !stem.contains(' ') && names.add(stem)
}

fn add_hash_name(hashes: &mut HashMap<u32, String>, h: u32, name: &str) -> bool {
    let name = name.split(" | ").next().unwrap_or(name).trim();
    if name.is_empty() {
        return false;
    }
    let mut added = false;
    hashes.entry(h).or_insert_with(|| {
        added = true;
        name.to_string()
    });
    added
}

fn hex32(s: &str) -> Option<u32> {
    let s = s.trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    (s.len() == 8).then(|| u32::from_str_radix(s, 16).ok()).flatten()
}

/// Adds a name list of `format` to the file names and the hash names; returns how many of each were new.
pub fn load_source(text: &str, format: Format, names: &mut Names, hashes: &mut HashMap<u32, String>) -> Result<(usize, usize)> {
    let (mut files, mut found) = (0, 0);
    match format {
        Format::Paths => {
            for l in text.lines() {
                let n = l.split('\t').next().unwrap_or("").trim();
                if !n.is_empty() && !n.starts_with('#') && names.add(n) {
                    files += 1;
                }
            }
        }
        Format::Words => {
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                found += add_hash_name(hashes, joaat_exact(l), l) as usize;
                found += add_hash_name(hashes, hash::joaat(l), l) as usize;
            }
        }
        Format::Table => {
            for l in text.lines() {
                let mut cols = l.split('\t');
                let (Some(h), Some(name)) = (cols.next().and_then(hex32), cols.next()) else { continue };
                found += add_hash_name(hashes, h, name) as usize;
                for n in name.split(" | ") {
                    files += add_file_name(names, n) as usize;
                }
            }
        }
        Format::Json => {
            let map: HashMap<String, Vec<String>> = serde_json::from_str(text)?;
            for (k, list) in map {
                let Some(h) = hex32(&k) else { continue };
                if let Some(first) = list.first() {
                    found += add_hash_name(hashes, h, first) as usize;
                }
                for n in &list {
                    files += add_file_name(names, n) as usize;
                }
            }
        }
    }
    Ok((files, found))
}

/// Candidate names from an audio pack's `config/chunklist.txt`, which lists the pack's audio settings files.
pub fn chunklist_names(text: &str, mut f: impl FnMut(&str)) {
    for token in text.split(|c: char| c.is_whitespace() || c == ':' || c == ',' || c == ';' || c == '"').filter(|t| t.len() > 2) {
        names::variants(token, &mut f);
        let base = token.rsplit(['/', '\\']).next().unwrap_or(token);
        names::variants(&format!("config/{base}"), &mut f);
    }
}

fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `to_xml`, then again with names made from the texts in the file and the folders it is in: a hash value often is
/// the hash of a path that the same file holds as text.
pub fn to_xml_local(d: &[u8], virt: u64, dict: &Dict, context: &[&str]) -> Result<String> {
    // without the long names, because those are no texts of the file itself
    let first = to_xml(d, virt, &Dict::short(dict.0))?;
    let local = local_names(&first, context);
    if local.is_empty() {
        return to_xml(d, virt, dict);
    }
    let local64: HashMap<u64, &String> = local.values().map(|n| (hash::name64(n), n)).collect();
    let both = |h: u32| (dict.0)(h).or_else(|| local.get(&h).cloned());
    let both64 = |h: u64| (dict.1)(h).or_else(|| local64.get(&h).map(|n| n.to_string()));
    to_xml(d, virt, &Dict(&both, &both64))
}

fn local_names(xml: &str, context: &[&str]) -> HashMap<u32, String> {
    let mut prefixes: Vec<String> = Vec::new();
    for c in context {
        let parts: Vec<&str> = c.split('/').filter(|p| !p.is_empty()).collect();
        for (i, p) in parts.iter().enumerate() {
            let stem = p.split('.').next().unwrap_or(p);
            if !stem.is_empty() && !prefixes.iter().any(|x| x == stem) {
                prefixes.push(stem.to_string());
            }
            if i + 1 < parts.len() {
                let dir = parts[..=i].iter().map(|p| p.split('.').next().unwrap_or(p)).collect::<Vec<_>>().join("/");
                if !prefixes.contains(&dir) {
                    prefixes.push(dir);
                }
            }
        }
    }
    let mut texts: Vec<&str> = Vec::new();
    for piece in xml.split('>').skip(1) {
        let t = piece.split('<').next().unwrap_or("").trim();
        if t.len() >= 3 && t.len() < 200 && t.bytes().any(|b| b.is_ascii_alphabetic()) && !t.starts_with("0x") && !t.contains(' ') && !matches!(t, "true" | "false") {
            texts.push(t);
        }
    }
    texts.sort_unstable();
    texts.dedup();
    let mut map = HashMap::new();
    let mut add = |s: &str| {
        map.entry(hash::joaat(s)).or_insert_with(|| s.to_string());
        map.entry(joaat_exact(s)).or_insert_with(|| s.to_string());
    };
    for t in texts.iter().take(20_000) {
        let t = t.replace('\\', "/");
        let mut forms = vec![t.clone()];
        let mut cut = t.as_str();
        while let Some((stem, _)) = cut.rsplit_once('.') {
            if stem.is_empty() || stem.ends_with('/') {
                break;
            }
            forms.push(stem.to_string());
            cut = stem;
        }
        for f in &forms {
            add(f);
            let mut rest = f.as_str();
            while let Some((_, r)) = rest.split_once('/') {
                add(r);
                rest = r;
            }
            for p in &prefixes {
                add(&format!("{p}/{f}"));
            }
        }
    }
    map
}

pub fn to_xml(d: &[u8], virt: u64, dict: &Dict) -> Result<String> {
    if d.starts_with(b"RBF0") {
        return crate::rbf::to_xml(d);
    }
    if let Some(x) = crate::pso::to_xml(d, virt, dict)? {
        return Ok(x);
    }
    if !d.starts_with(b"PSIN") {
        bail!("this file is not PSO, PSIN or RBF0 data");
    }
    let c = PsinContainer::parse(d)?;
    if let Some(dom) = &c.dom {
        return Ok(dom.to_xml(dict));
    }
    let name = |h: u32| attr(&(dict.0)(h).unwrap_or_else(|| format!("0x{h:08X}")));
    let mut x = String::from("<?xml version=\"1.0\"?>\n<!-- PSIN schema: the instance data is not decoded -->\n<psin>\n");
    for s in &c.structs {
        let _ = writeln!(x, "  <struct name=\"{}\" size=\"{}\">", name(s.name_hash), s.size);
        for m in &s.members {
            let _ = writeln!(x, "    <member name=\"{}\" offset=\"{}\" type=\"{}\" />", name(m.name_hash), m.offset, m.type_code);
        }
        x.push_str("  </struct>\n");
    }
    for e in &c.enums {
        let _ = writeln!(x, "  <enum name=\"{}\">", name(e.name_hash));
        for (v, n) in &e.values {
            let _ = writeln!(x, "    <value name=\"{}\" value=\"{v}\" />", name(*n as u32));
        }
        x.push_str("  </enum>\n");
    }
    x.push_str("</psin>\n");
    Ok(x)
}
