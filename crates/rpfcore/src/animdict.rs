//! Animation dictionaries (`.zad`, type 78), and the one a clip (`.zcd`, type 67) carries, to JSON. The format is
//! in docs/FORMAT.md, "Types 78, 69, 109 and 67, 70, 102"; in short:
//!
//! - The root: the name at +0x38 (a pointer, length u16 +0x40; or, when the byte +0x47 is negative, the text itself,
//!   its length in that byte's low 7 bits), buckets at +0x48 (u32 +0x50 of them), each a chain of nodes `{ u32 key, u32, pointer, pointer to the next }`, the number
//!   of nodes at +0x58, the joaat of the name at +0x68.
//! - A node's object: the root at +0x18, the name at +0x30 (ends at a zero byte), and an animation as a clip has it (src/clip.rs), 0x10 bytes in.
//! - A clip's root has the same fields for its own nodes, and items at +0x70 (16 bytes, count u16 +0x78): a pointer
//!   and, at +0x0C, a byte that is 1 when the pointer is to a dictionary of this kind inside the clip.

use crate::clip::{animation, ptr, u16_at, u32_at, Animation};
use crate::psin::Dict;
use anyhow::{ensure, Context, Result};
use vicerpf_core::hash::joaat;

/// One dictionary: its name, and each animation's name and place (what `clip::animation` takes).
pub struct AnimDict {
    pub name: String,
    pub anims: Vec<(String, usize)>,
}

/// The kinds of track that have a name (docs/FORMAT.md, Clips).
pub(crate) const KINDS: [&str; 16] = [
    "bonerotation", "bonetranslation", "bonescale", "genericcontrol", "generictranslation", "genericrotation", "cameratranslation", "camerarotation",
    "footcyclephase", "facialtranslation", "moverabsolutetranslation", "moverabsoluterotation", "moverabsolutescale", "moverdeltatranslation",
    "moverdeltarotation", "moverdeltascale",
];

/// The text of the 16 bytes at `o`: a pointer and a length, or a short text itself with its length in the last byte.
pub(crate) fn text(d: &[u8], o: usize) -> Result<String> {
    let last = *d.get(o + 15).context("a name runs past the end")?;
    let (at, n) = if last & 0x80 != 0 { (o, (last & 0x7F) as usize) } else { (ptr(d, o).context("a name that points nowhere")?, u16_at(d, o + 8)? as usize) };
    ensure!(at != o || n < 16, "a name of {n} bytes in the place of 15");
    let b = d.get(at..at + n).context("a name runs past the end")?;
    Ok(std::str::from_utf8(b).context("a name that is not text")?.to_string())
}

/// The dictionary whose root is at `at` of the virtual block `d`.
pub fn read(d: &[u8], at: usize) -> Result<AnimDict> {
    let name = text(d, at + 0x38)?;
    ensure!(u32_at(d, at + 0x68)? == joaat(&name), "the dictionary {name} has another name's hash");
    let (buckets, count) = (u32_at(d, at + 0x50)? as usize, u32_at(d, at + 0x58)? as usize);
    ensure!(buckets <= d.len() / 8 && count <= d.len() / 24, "the dictionary {name}: {buckets} buckets, {count} animations");
    let mut anims = Vec::new();
    if buckets > 0 {
        let pb = ptr(d, at + 0x48).context("a dictionary without its buckets")?;
        for b in 0..buckets {
            let mut next = ptr(d, pb + 8 * b);
            while let Some(n) = next {
                ensure!(anims.len() < count, "the dictionary {name} has more animations than its count, {count}");
                let key = u32_at(d, n)?;
                ensure!(key as usize % buckets == b, "the dictionary {name}: an animation in another's bucket");
                let o = ptr(d, n + 8).context("an animation that points nowhere")?;
                ensure!(ptr(d, o + 0x18) == Some(at), "an animation of another dictionary");
                let at = ptr(d, o + 0x30).context("an animation whose name points nowhere")?;
                let len = d[at..].iter().position(|&b| b == 0).context("an animation's name runs past the end")?;
                let path = std::str::from_utf8(&d[at..at + len]).context("an animation's name that is not text")?.to_string();
                let file = path.rsplit(['/', ':']).next().unwrap_or(&path);
                ensure!(joaat(file.trim_end_matches(".anim")) == key, "the animation {path} has another name's key");
                anims.push((path, o + 0x10));
                next = ptr(d, n + 16);
            }
        }
    }
    ensure!(anims.len() == count, "the dictionary {name} has {} animations, its count says {count}", anims.len());
    Ok(AnimDict { name, anims })
}

/// The dictionaries a clip carries.
pub fn of_clip(d: &[u8]) -> Result<Vec<AnimDict>> {
    let n = u16_at(d, 0x78)? as usize;
    if n == 0 {
        return Ok(Vec::new());
    }
    let items = ptr(d, 0x70).context("a clip without its items")?;
    let mut out = Vec::new();
    for i in 0..n {
        let o = items + 16 * i;
        if d.get(o + 12).context("an item past the end")? & 1 != 0 {
            out.push(read(d, ptr(d, o).context("an item that points nowhere")?)?);
        }
    }
    Ok(out)
}

/// A number as JSON has it: the shortest text that reads back the same, null for a value no channel sets.
fn num(v: f32) -> String {
    if v.is_finite() { format!("{v}") } else { "null".into() }
}

/// Track `i`'s values: one when no frame changes it, else one for each frame.
fn values(a: &Animation, i: usize, format: u32) -> (bool, String) {
    let n = match format { 0 => 4, 2 => 3, _ => 1 };
    let one = |r: &[f32]| if n == 1 { num(r[0]) } else { format!("[{}]", r.iter().map(|v| num(*v)).collect::<Vec<_>>().join(",")) };
    let rows: Vec<&[f32]> = a.slots.iter().map(|r| &r[4 * i..4 * i + n]).collect();
    let still = rows.windows(2).all(|w| w[0].iter().zip(w[1]).all(|(x, y)| x.to_bits() == y.to_bits()));
    match rows.first() {
        Some(r) if still => (true, one(r)),
        _ => (false, format!("[{}]", rows.iter().map(|r| one(r)).collect::<Vec<_>>().join(","))),
    }
}

/// The dictionaries as JSON, a line for each track.
pub fn to_json(d: &[u8], dicts: &[AnimDict], names: &Dict) -> Result<String> {
    let kinds: Vec<(u32, &str)> = KINDS.iter().map(|k| (joaat(k), *k)).collect();
    let q = |s: &str| serde_json::Value::from(s).to_string();
    let named = |h: u32| (names.0)(h).unwrap_or_else(|| format!("0x{h:08X}"));
    let (mut out, mut size) = (Vec::new(), 0);
    for dict in dicts {
        let mut anims = Vec::new();
        for (path, x) in &dict.anims {
            let a = animation(d, *x).with_context(|| path.clone())?;
            crate::clip::add(&mut size, &a)?;
            let tracks: Vec<String> = a.tracks.iter().enumerate().map(|(i, &(bone, kind, format))| {
                let kind = kinds.iter().find(|k| k.0 == kind).map_or_else(|| named(kind), |k| k.1.to_string());
                let bone = if bone == 0 { String::new() } else { named(bone) };
                let (still, v) = values(&a, i, format);
                format!("        {{\"bone\": {}, \"kind\": {}, \"{}\": {v}}}", q(&bone), q(&kind), if still { "value" } else { "values" })
            }).collect();
            anims.push(format!("      {{\"name\": {}, \"frames\": {}, \"seconds\": {}, \"tracks\": [\n{}\n      ]}}", q(path), a.frames, num(a.duration), tracks.join(",\n")));
        }
        out.push(format!("    {{\"name\": {}, \"animations\": [\n{}\n    ]}}", q(&dict.name), anims.join(",\n")));
    }
    Ok(format!("{{\n  \"dictionaries\": [\n{}\n  ]\n}}\n", out.join(",\n")))
}
