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
    text.lines().filter(|l| !l.is_empty()).map(|l| (hash::joaat(l), l.to_string())).collect()
}

fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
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
