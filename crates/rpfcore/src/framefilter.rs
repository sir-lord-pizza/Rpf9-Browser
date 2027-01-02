//! Frame filters (`.zfd`): how much each bone counts when the game blends one animation into another. A filter
//! is a list of bones and kinds of track, each with a weight; what no entry takes has weight 0. The layout is in
//! docs/FORMAT.md (Type 86). An edited JSON goes back, `from_json`.

use crate::animdict::{text, KINDS};
use crate::clip::{f32_at, ptr, u16_at, u32_at};
use crate::psin::Dict;
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use vicerpf_core::hash::joaat;

/// The bone of an entry that is for any bone.
const ANY: u32 = 0xFFFF_FFFF;

/// The flags of an entry: its bone is picked by the name, the bones below it count too, it does not itself.
const BY_NAME: u8 = 1;
const BELOW: u8 = 2;
const NOT_SELF: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    bone: u32,
    weight: f32,
    /// Names of bones, `*` being any end: the entry's own bones, and those of the ones below that count.
    names: String,
    within: String,
    kind: u32,
    flags: u8,
}

#[derive(Clone, Debug, PartialEq)]
struct Filter {
    /// Without the `pack:/` and `.iff` that are around it in the file. The dictionary has the hash of this.
    name: String,
    signature: u32,
    entries: Vec<Entry>,
}

/// The offsets of the objects of a dictionary at the start of the virtual block `d`, with their name hashes: a `.zfd`
/// and a `.zjd` begin the same way.
pub(crate) fn objects(d: &[u8]) -> Result<Vec<(u32, usize)>> {
    let n = u16_at(d, 0x28)? as usize;
    ensure!(u16_at(d, 0x38)? as usize == n, "{n} name hashes for {} objects", u16_at(d, 0x38)?);
    if n == 0 {
        return Ok(Vec::new());
    }
    let (hashes, at) = (ptr(d, 0x20).context("no name hashes")?, ptr(d, 0x30).context("no objects")?);
    let all: Vec<(u32, usize)> = (0..n).map(|i| Ok((u32_at(d, hashes + 4 * i)?, ptr(d, at + 8 * i).context("an object that points nowhere")?))).collect::<Result<_>>()?;
    ensure!(all.windows(2).all(|w| w[0].0 < w[1].0), "its name hashes are not in order");
    Ok(all)
}

/// Counts `n` more bytes read of a file that has `left` still to read: no part of it is there twice.
pub(crate) fn take(left: &mut usize, n: usize) -> Result<()> {
    *left = left.checked_sub(n).context("its parts are larger than the file")?;
    Ok(())
}

/// A text that may be missing, with its bytes counted.
fn words(d: &[u8], o: usize, left: &mut usize) -> Result<String> {
    if d.get(o..o + 16).context("an entry runs past the end")?.iter().all(|b| *b == 0) {
        return Ok(String::new());
    }
    let s = text(d, o)?;
    take(left, s.len())?;
    Ok(s)
}

fn read(d: &[u8]) -> Result<Vec<Filter>> {
    let mut left = d.len();
    objects(d)?.into_iter().map(|(hash, x)| {
        let name = words(d, x + 0x18, &mut left)?;
        let name = name.strip_prefix("pack:/").and_then(|n| n.strip_suffix(".iff")).with_context(|| format!("the filter {name} is not named pack:/<name>.iff"))?;
        ensure!(joaat(&name) == hash, "the filter {name} has another name's hash");
        filter(d, x, name.into(), &mut left).with_context(|| format!("the filter {name}"))
    }).collect()
}

fn filter(d: &[u8], x: usize, name: String, left: &mut usize) -> Result<Filter> {
    ensure!(u32_at(d, x + 0x10)? == 14, "it is of type {}, not 14", u32_at(d, x + 0x10)?);
    let n = u16_at(d, x + 0x30)? as usize;
    take(left, 0x30 * n)?;
    let at = if n > 0 { ptr(d, x + 0x28).context("entries that point nowhere")? } else { 0 };
    let entries = (0..n).map(|i| {
        let o = at + 0x30 * i;
        let weight = f32_at(d, o + 4)?;
        ensure!(weight.is_finite(), "entry {i} has no number for a weight");
        Ok(Entry { bone: u32_at(d, o)?, weight, names: words(d, o + 8, left)?, within: words(d, o + 0x18, left)?, kind: u32_at(d, o + 0x28)?, flags: *d.get(o + 0x2C).context("cut short")? })
    }).collect::<Result<_>>()?;
    Ok(Filter { name, signature: u32_at(d, x + 0x0C)?, entries })
}

/// The filters of a `.zfd` as JSON, a line for each entry. `d` is its virtual block.
pub fn to_json(d: &[u8], names: &Dict) -> Result<String> {
    let q = |s: &str| Value::from(s).to_string();
    // a name only when it gives the same number back
    let named = |h: u32| (names.0)(h).filter(|n| hash(n).ok() == Some(h)).unwrap_or_else(|| format!("0x{h:08X}"));
    let filters: Vec<String> = read(d)?.iter().map(|f| {
        let entries: Vec<String> = f.entries.iter().map(|e| {
            let mut m = Vec::new();
            if e.bone != ANY {
                m.push(format!("\"bone\": {}", q(&named(e.bone))));
            }
            if !e.names.is_empty() {
                m.push(format!("\"bones\": {}", q(&e.names)));
            }
            if e.kind != 0 {
                m.push(format!("\"kind\": {}", q(&KINDS.iter().find(|k| joaat(k) == e.kind).map_or_else(|| named(e.kind), |k| k.to_string()))));
            }
            if e.flags & BELOW != 0 {
                m.push("\"below\": true".into());
            }
            if !e.within.is_empty() {
                m.push(format!("\"bones_below\": {}", q(&e.within)));
            }
            if e.flags & NOT_SELF != 0 {
                m.push("\"self\": false".into());
            }
            // what the rest of the line does not say
            if e.flags != flags(!e.names.is_empty(), e.flags & BELOW != 0, e.flags & NOT_SELF != 0) {
                m.push(format!("\"flags\": {}", e.flags));
            }
            m.push(format!("\"weight\": {}", e.weight));
            format!("      {{{}}}", m.join(", "))
        }).collect();
        let entries = if entries.is_empty() { "[]".into() } else { format!("[\n{}\n    ]", entries.join(",\n")) };
        format!("    {{\"name\": {}, \"entries\": {entries}}}", q(&f.name))
    }).collect();
    Ok(format!("{{\n  \"filters\": [\n{}\n  ]\n}}\n", filters.join(",\n")))
}

fn flags(by_name: bool, below: bool, not_self: bool) -> u8 {
    by_name as u8 * BY_NAME | below as u8 * BELOW | not_self as u8 * NOT_SELF
}

/// The number of a name, or of `0x` and its eight digits.
fn hash(s: &str) -> Result<u32> {
    match s.strip_prefix("0x") {
        Some(h) if h.len() == 8 => u32::from_str_radix(h, 16).with_context(|| format!("{s} is not a hash")),
        Some(_) => bail!("{s} is not a hash: it takes 0x and eight digits"),
        None => {
            ensure!(!s.is_empty(), "an empty name");
            Ok(joaat(s))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    

}
