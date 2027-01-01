//! Secondary motion: what makes cloth and hair move by itself. `.zsm` holds one piece of it, cloth, strands of hair or
//! the shapes on the bones that they bump into. `.zsmam` says which `.zsm` files a model uses.

use std::fmt::Write;

use anyhow::{bail, ensure, Context, Result};
use half::f16;
use serde_json::{json, Value};

use crate::bounds::{color, list, num};
use crate::clip::{f32_at, ptr, u16_at, u32_at};
use crate::model::pack_glb;
use crate::psin::Dict;

type V3 = [f32; 3];

const POINTS: u8 = 1;
const CLOTH: u8 = 2;
const STRANDS: u8 = 3;
const COLLIDERS: u8 = 5;

const LEVEL: usize = 0x2A0;
const COLLIDER: usize = 0x90;
const SLOTS: usize = 16;
const SIDES: usize = 16;
const RINGS: usize = 4;

#[derive(Debug, PartialEq)]
pub struct Link {
    pub points: [u16; 2],
    pub length: f32,
}

#[derive(Debug, PartialEq)]
pub struct Level {
    /// The fourth number is the inverse mass.
    pub points: Vec<[f32; 4]>,
    pub links: Vec<Link>,
    pub faces: Vec<[u16; 4]>,
}

#[derive(Debug, PartialEq)]
pub struct Group {
    pub id: u8,
    pub strands: usize,
}

#[derive(Debug, PartialEq)]
pub struct Strands {
    pub bones: Vec<u32>,
    pub groups: Vec<Group>,
    /// How many points each strand has.
    pub each: usize,
    /// The fourth number is the thickness.
    pub points: Vec<[f32; 4]>,
}

/// Long shapes lie along y.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Shape {
    Box(V3),
    Sphere(f32),
    Capsule { radii: [f32; 2], half: f32 },
    Cylinder { radii: [f32; 2], half: f32 },
}

#[derive(Debug, PartialEq)]
pub struct Collider {
    pub kind: u32,
    pub bone: Option<u32>,
    pub centre: V3,
    pub rotation: [f32; 4],
    pub min: V3,
    pub max: V3,
    pub shape: Option<Shape>,
}

#[derive(Debug, PartialEq)]
pub enum Motion {
    Points(Level),
    Cloth(Vec<Level>),
    Strands(Strands),
    Colliders(Vec<Collider>),
    Unknown(u8),
}

fn bytes(d: &[u8], at: usize, n: usize, each: usize) -> Result<std::slice::ChunksExact<'_, u8>> {
    let end = n.checked_mul(each).and_then(|len| len.checked_add(at)).context("too many items")?;
    Ok(d.get(at..end).context("a list runs past the end")?.chunks_exact(each))
}

fn u64_at(d: &[u8], o: usize) -> Result<u64> {
    Ok(u32_at(d, o)? as u64 | (u32_at(d, o + 4)? as u64) << 32)
}

fn floats<const N: usize>(d: &[u8], o: usize) -> Result<[f32; N]> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f32_at(d, o + 4 * i)?;
    }
    Ok(out)
}

/// The used slots of a hash map: groups of 16 slots, with a byte for each slot in front that is below 0x80 when it is used.
fn slots(d: &[u8], at: usize, size: usize) -> Result<Vec<usize>> {
    let (groups, count) = (u32_at(d, at)? as usize, u32_at(d, at + 4)? as usize);
    if groups == 0 || count == 0 {
        return Ok(Vec::new());
    }
    let start = ptr(d, at + 8).context("a map that points nowhere")?;
    let each = SLOTS + SLOTS * size;
    let mut out = Vec::new();
    for (g, group) in bytes(d, start, groups, each)?.enumerate() {
        out.extend((0..SLOTS).filter(|&i| group[i] < 0x80).map(|i| start + g * each + SLOTS + i * size));
    }
    ensure!(out.len() == count, "a map of {count} has {} items", out.len());
    Ok(out)
}

pub fn read(d: &[u8], virt: usize) -> Result<Motion> {
    let v = d.get(..virt).context("shorter than its virtual block")?;
    Ok(match *v.get(0x1A).context("too short")? {
        POINTS => Motion::Points(level(v, 0x20, false)?),
        CLOTH => Motion::Cloth((0..2).map(|i| level(v, 0x20 + LEVEL * i, true)).collect::<Result<_>>()?),
        STRANDS => Motion::Strands(strands(v, &d[virt..])?),
        COLLIDERS => Motion::Colliders(colliders(v)?),
        kind => Motion::Unknown(kind),
    })
}

fn level(d: &[u8], at: usize, faces: bool) -> Result<Level> {
    let count = u16_at(d, at + 0x10)? as usize;
    let points = match count {
        0 => Vec::new(),
        _ => bytes(d, ptr(d, at + 8).context("no points")?, count, 16)?.map(|b| floats(b, 0)).collect::<Result<_>>()?,
    };
    let inside = |i: u16| {
        ensure!((i as usize) < count, "point {i} of {count}");
        Ok(i)
    };
    let links = match u16_at(d, at + 0x20)? as usize {
        0 => Vec::new(),
        n => bytes(d, ptr(d, at + 0x18).context("no links")?, n, 16)?
            .map(|b| Ok(Link { points: [inside(u16_at(b, 0)?)?, inside(u16_at(b, 2)?)?], length: f32_at(b, 4)? }))
            .collect::<Result<_>>()?,
    };
    let faces = match if faces { u32_at(d, at + 0x240)? as usize } else { 0 } {
        0 => Vec::new(),
        n => {
            ensure!(n % 4 == 0, "{n} corners do not make faces of four");
            bytes(d, ptr(d, at + 0x248).context("no faces")?, n / 4, 8)?
                .map(|b| Ok([inside(u16_at(b, 0)?)?, inside(u16_at(b, 2)?)?, inside(u16_at(b, 4)?)?, inside(u16_at(b, 6)?)?]))
                .collect::<Result<_>>()?
        }
    };
    Ok(Level { points, links, faces })
}

fn strands(v: &[u8], data: &[u8]) -> Result<Strands> {
    let bones = match u32_at(v, 0x98)? as usize {
        0 => Vec::new(),
        n => bytes(v, ptr(v, 0xA0).context("no bones")?, n, 4)?.map(|b| u32_at(b, 0)).collect::<Result<_>>()?,
    };
    let groups = match u32_at(v, 0xA8)? as usize {
        0 => Vec::new(),
        n => bytes(v, ptr(v, 0xB0).context("no groups")?, n, 12)?
            .map(|b| Ok(Group { id: b[7], strands: u16_at(b, 2)? as usize }))
            .collect::<Result<_>>()?,
    };
    let count = u16_at(v, 0xDE)? as usize;
    let (at, each) = (u32_at(data, 0x44)? as usize, u32_at(data, 0x5C)? as usize);
    let total = count.checked_mul(each).context("too many points")?;
    let points = bytes(data, at, total, 8)?.map(|b| std::array::from_fn(|i| f16::from_le_bytes([b[2 * i], b[2 * i + 1]]).to_f32())).collect();
    Ok(Strands { bones, groups, each, points })
}

fn colliders(d: &[u8]) -> Result<Vec<Collider>> {
    let count = u32_at(d, 0x28)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut out = bytes(d, ptr(d, 0x30).context("no colliders")?, count, COLLIDER)?.map(collider).collect::<Result<Vec<_>>>()?;
    for slot in slots(d, 0x38, 24)? {
        let bone = u32_at(d, slot)?;
        let n = u32_at(d, slot + 8)? as usize;
        if n == 0 {
            continue;
        }
        for i in bytes(d, ptr(d, slot + 16).context("a bone that points nowhere")?, n, 2)? {
            let i = u16_at(i, 0)? as usize;
            out.get_mut(i).with_context(|| format!("collider {i} of {count}"))?.bone = Some(bone);
        }
    }
    Ok(out)
}

fn collider(b: &[u8]) -> Result<Collider> {
    let (kind, [a, c, e]) = (u32_at(b, 0x80)?, floats(b, 0x50)?);
    let (min, max) = (floats(b, 0x60)?, floats(b, 0x70)?);
    let shape = match kind {
        1 | 16 => Some(Shape::Box([a, c, e])),
        2 | 15 => Some(Shape::Sphere(a)),
        3 => Some(Shape::Capsule { radii: [a, a], half: c }),
        4 | 7 | 17 => Some(Shape::Capsule { radii: [a, c], half: e }),
        5 | 6 => Some(Shape::Cylinder { radii: [a, a], half: c }),
        18 | 19 => Some(Shape::Cylinder { radii: [a, c], half: e }),
        _ => None,
    };
    Ok(Collider { kind, bone: None, centre: floats(b, 0)?, rotation: floats(b, 0x10)?, min, max, shape })
}

fn hash32(names: &Dict, h: u32) -> String {
    json!((names.0)(h).unwrap_or_else(|| format!("0x{h:08X}"))).to_string()
}

fn array(pad: &str, rows: impl Iterator<Item = String>) -> String {
    let rows: Vec<String> = rows.map(|r| format!("{pad}  {r}")).collect();
    if rows.is_empty() { "[]".into() } else { format!("[\n{}\n{pad}]", rows.join(",\n")) }
}

fn level_json(l: &Level, pad: &str) -> String {
    let points = array(pad, l.points.iter().map(|p| format!("{{ \"position\": {}, \"inverseMass\": {} }}", list(&p[..3]), num(p[3]))));
    let links = array(pad, l.links.iter().map(|k| format!("{{ \"points\": {:?}, \"length\": {} }}", k.points, num(k.length))));
    let mut out = format!("{pad}\"points\": {points},\n{pad}\"links\": {links}");
    if !l.faces.is_empty() {
        write!(out, ",\n{pad}\"faces\": {}", array(pad, l.faces.iter().map(|f| format!("{f:?}")))).unwrap();
    }
    out
}

pub fn to_json(m: &Motion, names: &Dict) -> String {
    match m {
        Motion::Points(l) => format!("{{\n  \"type\": \"points\",\n{}\n}}\n", level_json(l, "  ")),
        Motion::Cloth(levels) => {
            let levels: Vec<String> = levels.iter().map(|l| format!("    {{\n{}\n    }}", level_json(l, "      "))).collect();
            format!("{{\n  \"type\": \"cloth\",\n  \"detailLevels\": [\n{}\n  ]\n}}\n", levels.join(",\n"))
        }
        Motion::Strands(s) => {
            let bones = array("  ", s.bones.iter().map(|&b| hash32(names, b)));
            let groups = array("  ", s.groups.iter().map(|g| format!("{{ \"id\": {}, \"strands\": {} }}", g.id, g.strands)));
            let strands = array("  ", s.points.chunks(s.each.max(1)).map(|points| {
                let points: Vec<String> = points.iter().map(|p| format!("[{}, {}, {}, {}]", p[0], p[1], p[2], p[3])).collect();
                format!("[{}]", points.join(", "))
            }));
            format!("{{\n  \"type\": \"strands\",\n  \"bones\": {bones},\n  \"groups\": {groups},\n  \"point\": \"x, y, z, thickness\",\n  \"strands\": {strands}\n}}\n")
        }
        Motion::Colliders(all) => {
            let rows = array("  ", all.iter().map(|c| {
                let bone = c.bone.map_or("null".into(), |b| hash32(names, b));
                let round = |name: &str, radii: &[f32; 2], half: f32| match radii[0] == radii[1] {
                    true => format!("\"shape\": \"{name}\", \"radius\": {}, \"halfLength\": {}", num(radii[0]), num(half)),
                    false => format!("\"shape\": \"tapered {name}\", \"radii\": {}, \"halfLength\": {}", list(radii), num(half)),
                };
                let shape = match &c.shape {
                    Some(Shape::Box(half)) => format!("\"shape\": \"box\", \"halfSize\": {}", list(half)),
                    Some(Shape::Sphere(r)) => format!("\"shape\": \"sphere\", \"radius\": {}", num(*r)),
                    Some(Shape::Capsule { radii, half }) => round("capsule", radii, *half),
                    Some(Shape::Cylinder { radii, half }) => round("cylinder", radii, *half),
                    None => format!("\"shape\": null, \"min\": {}, \"max\": {}", list(&c.min), list(&c.max)),
                };
                format!("{{ \"bone\": {bone}, \"kind\": {}, {shape}, \"center\": {}, \"rotation\": {} }}", c.kind, list(&c.centre), list(&c.rotation))
            }));
            format!("{{\n  \"type\": \"colliders\",\n  \"colliders\": {rows}\n}}\n")
        }
        Motion::Unknown(kind) => format!("{{\n  \"type\": {kind},\n  \"note\": \"What is in this type is not known yet\"\n}}\n"),
    }
}

/// The tables of a `.zsmam`. `d` is its virtual block.
pub fn map_json(d: &[u8], names: &Dict) -> Result<String> {
    let mut models = Vec::new();
    for slot in slots(d, 0x10, 32)? {
        let at = ptr(d, slot + 24).context("a model that points nowhere")?;
        // the low three bits count the cloth, the others the rest
        let counts = u32_at(d, at)? as usize;
        let files = bytes(d, at + 4, (counts & 7) + (counts >> 3), 8)?.map(|b| u64_at(b, 0)).collect::<Result<Vec<_>>>()?;
        let (cloth, other) = files.split_at(counts & 7);
        let texts = |l: &[u64]| l.iter().map(|&h| names.text64(h)).collect::<Vec<_>>();
        let mut row = json!({ "model": names.text64(u64_at(d, slot)?), "cloth": texts(cloth), "other": texts(other) });
        if u64_at(d, slot + 8)? != 0 || u64_at(d, slot + 16)? != 0 {
            row["hasMoreData"] = true.into();
        }
        models.push(row);
    }
    let table = |at: usize, long: bool| -> Result<Vec<Value>> {
        let mut out = Vec::new();
        for slot in slots(d, at, 24)? {
            let key = if long { names.text64(u64_at(d, slot)?) } else { (names.0)(u32_at(d, slot)?).unwrap_or_else(|| format!("0x{:08X}", u32_at(d, slot).unwrap_or(0))) };
            let n = u32_at(d, slot + 8)? as usize;
            let items = match n {
                0 => Vec::new(),
                _ => bytes(d, ptr(d, slot + 16).context("a list that points nowhere")?, n, 8)?.map(|b| Ok(names.text64(u64_at(b, 0)?))).collect::<Result<Vec<_>>>()?,
            };
            out.push(json!({ "key": key, "items": items }));
        }
        out.sort_by_key(|v| v["key"].as_str().unwrap_or("").to_string());
        Ok(out)
    };
    models.sort_by_key(|v| v["model"].as_str().unwrap_or("").to_string());
    let mut out = json!({ "models": models });
    for (name, at, long) in [("table2", 0x20, false), ("table3", 0x30, true), ("table4", 0x40, true), ("table5", 0x50, true)] {
        let rows = table(at, long)?;
        if !rows.is_empty() {
            out[name] = rows.into();
        }
    }
    Ok(serde_json::to_string_pretty(&out)?)
}

#[derive(Default)]
struct Piece {
    name: String,
    color: u16,
    lines: bool,
    points: Vec<V3>,
    indices: Vec<u32>,
}

impl Piece {
    fn cuboid(&mut self, min: V3, max: V3, place: &dyn Fn(V3) -> V3) {
        let from = self.points.len() as u32;
        self.points.extend((0..8).map(|i| place(std::array::from_fn(|k| if i >> k & 1 == 1 { max[k] } else { min[k] }))));
        for [a, b, c, d] in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            self.indices.extend([a, b, c, a, c, d].map(|i| from + i));
        }
    }

    /// Rings around the y axis, each with its height and its radius.
    fn round(&mut self, rings: &[[f32; 2]], place: &dyn Fn(V3) -> V3) {
        let (from, n) = (self.points.len() as u32, SIDES as u32);
        for [y, r] in rings {
            self.points.extend((0..SIDES).map(|s| {
                let (sin, cos) = (s as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
                place([sin * r, *y, cos * r])
            }));
        }
        for ring in 0..rings.len() as u32 - 1 {
            let (low, high) = (from + ring * n, from + (ring + 1) * n);
            for s in 0..n {
                let next = (s + 1) % n;
                if rings[ring as usize][1] > 0.0 {
                    self.indices.extend([low + s, low + next, high + next]);
                }
                if rings[ring as usize + 1][1] > 0.0 {
                    self.indices.extend([low + s, high + next, high + s]);
                }
            }
        }
    }

    fn collider(&mut self, c: &Collider) {
        let [x, y, z, w] = c.rotation;
        let place = |p: V3| {
            let t = [2.0 * (y * p[2] - z * p[1]), 2.0 * (z * p[0] - x * p[2]), 2.0 * (x * p[1] - y * p[0])];
            [
                p[0] + w * t[0] + y * t[2] - z * t[1] + c.centre[0],
                p[1] + w * t[1] + z * t[0] - x * t[2] + c.centre[1],
                p[2] + w * t[2] + x * t[1] - y * t[0] + c.centre[2],
            ]
        };
        let cap = |i: usize| (i as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        let capsule = |[a, b]: [f32; 2], half: f32| {
            let low = (0..=RINGS).map(|i| [-half - cap(i).1 * a, cap(i).0 * a]);
            let high = (0..=RINGS).rev().map(|i| [half + cap(i).1 * b, cap(i).0 * b]);
            low.chain(high).collect::<Vec<_>>()
        };
        match c.shape {
            Some(Shape::Box(half)) => self.cuboid(half.map(|v| -v), half, &place),
            Some(Shape::Sphere(r)) => self.round(&capsule([r, r], 0.0), &place),
            Some(Shape::Capsule { radii, half }) => self.round(&capsule(radii, half), &place),
            Some(Shape::Cylinder { radii: [a, b], half }) => self.round(&[[-half, 0.0], [-half, a], [half, b], [half, 0.0]], &place),
            None => self.cuboid(c.min, c.max, &place),
        }
    }
}

fn first(p: &[f32; 4]) -> V3 {
    [p[0], p[1], p[2]]
}

fn level_piece(l: &Level) -> Piece {
    let points = l.points.iter().map(first).collect();
    if l.faces.is_empty() {
        let indices = l.links.iter().filter(|k| k.points[0] != k.points[1]).flat_map(|k| k.points.map(u32::from)).collect();
        return Piece { name: "links".into(), lines: true, points, indices, ..Default::default() };
    }
    let indices = l.faces.iter().flat_map(|&[a, b, c, d]| [a, b, c, a, c, d].map(u32::from)).collect();
    Piece { name: "cloth".into(), points, indices, ..Default::default() }
}

fn strand_pieces(s: &Strands) -> Vec<Piece> {
    let mut strands = s.points.chunks_exact(s.each.max(1));
    let mut out = Vec::new();
    let known: usize = s.groups.iter().map(|g| g.strands).sum();
    // in some files the groups do not count every strand
    let rest = strands.len().saturating_sub(known);
    let groups = s.groups.iter().map(|g| (format!("group_{}", g.id), g.strands)).chain((rest > 0).then(|| ("rest".to_string(), rest)));
    for (i, (name, count)) in groups.enumerate() {
        let mut piece = Piece { name, color: i as u16, lines: true, ..Default::default() };
        for strand in strands.by_ref().take(count) {
            let from = piece.points.len() as u32;
            piece.points.extend(strand.iter().map(first));
            piece.indices.extend((1..strand.len() as u32).flat_map(|k| [from + k - 1, from + k]));
        }
        out.push(piece);
    }
    out
}

/// A piece for each bone. The file does not say where the bones are, so they go next to each other.
fn collider_pieces(all: &[Collider], names: &Dict) -> Vec<Piece> {
    let mut bones: Vec<Option<u32>> = Vec::new();
    for c in all {
        if !bones.contains(&c.bone) {
            bones.push(c.bone);
        }
    }
    let mut out: Vec<Piece> = Vec::new();
    let mut edge: Option<f32> = None;
    for (i, bone) in bones.into_iter().enumerate() {
        let name = bone.map_or("no_bone".into(), |b| (names.0)(b).unwrap_or_else(|| format!("0x{b:08X}")));
        let mut piece = Piece { name, color: i as u16, ..Default::default() };
        all.iter().filter(|c| c.bone == bone).for_each(|c| piece.collider(c));
        let xs = || piece.points.iter().map(|p| p[0]);
        let (low, high) = (xs().fold(f32::MAX, f32::min), xs().fold(f32::MIN, f32::max));
        let move_by = edge.map_or(0.0, |e| e - low);
        edge = Some(high + move_by + (high - low) * 0.25);
        piece.points.iter_mut().for_each(|p| p[0] += move_by);
        out.push(piece);
    }
    out
}

/// glTF binary with a node for each group, bone or piece of cloth. The game's Z-up axes become Y-up ones.
pub fn glb(m: &Motion, names: &Dict) -> Result<Vec<u8>> {
    let (pieces, note) = match m {
        Motion::Points(l) => (vec![level_piece(l)], "The lines join the points that are linked to each other."),
        Motion::Cloth(levels) => (levels.first().map(level_piece).into_iter().collect(), "This is the simple shape that the game moves, not the cloth that you see in the game."),
        Motion::Strands(s) => (strand_pieces(s), "Each line is one guide strand. Each color is one group of strands. The colors are made by this page."),
        Motion::Colliders(all) => (collider_pieces(all, names), "Cloth and hair bump into these shapes. Each color is one bone. The file does not say where the bones are, so this page puts them next to each other."),
        Motion::Unknown(kind) => bail!("type {kind} has no shape that is known"),
    };
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut meshes, mut nodes, mut materials) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for p in pieces.iter().filter(|p| !p.indices.is_empty()) {
        let points: Vec<V3> = p.points.iter().map(|p| [p[0], p[2], -p[1]]).collect();
        ensure!(points.iter().flatten().all(|v| v.is_finite()), "a point that is no number");
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for q in &points {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(q[k]), hi[k].max(q[k]));
            }
        }
        let [r, g, b] = color(p.color);
        materials.push(json!({ "name": p.name, "doubleSided": true, "pbrMetallicRoughness": { "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9 } }));
        let from = bin.len();
        bin.extend(points.iter().flatten().flat_map(|f| f.to_le_bytes()));
        views.push(json!({ "buffer": 0, "byteOffset": from, "byteLength": bin.len() - from, "target": 34962 }));
        accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5126, "count": points.len(), "type": "VEC3", "min": lo, "max": hi }));
        let from = bin.len();
        bin.extend(p.indices.iter().flat_map(|i| i.to_le_bytes()));
        views.push(json!({ "buffer": 0, "byteOffset": from, "byteLength": bin.len() - from, "target": 34963 }));
        accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5125, "count": p.indices.len(), "type": "SCALAR" }));
        let mode = if p.lines { 1 } else { 4 };
        meshes.push(json!({ "name": p.name, "primitives": [{ "attributes": { "POSITION": accessors.len() - 2 }, "indices": accessors.len() - 1, "material": materials.len() - 1, "mode": mode }] }));
        nodes.push(json!({ "name": p.name, "mesh": meshes.len() - 1 }));
    }
    ensure!(!meshes.is_empty(), "no shapes");
    let doc = json!({
        "asset": { "version": "2.0", "generator": "rpf9-browser", "extras": { "note": note } },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes, "meshes": meshes, "materials": materials, "accessors": accessors, "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    pack_glb(&doc, bin)
}
