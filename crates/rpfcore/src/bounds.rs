//! `.zbn` (resource type 6): collision shapes. A root holds children, and each child is a mesh of triangles, spheres,
//! capsules, boxes and cylinders. The corners are 16-bit integers with a scale and a centre for each child.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use anyhow::{ensure, Context, Result};
use serde_json::json;

use crate::model::{pack_glb, R};

pub const COMPOSITE: u8 = 6;
pub const MESH: u8 = 5;
const NOTE: &str = "Each color is one kind of material, such as stone or wood. The game does not show these shapes, so the colors are made by this page.";
const SIDES: usize = 12;
const RINGS: usize = 3;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Shape {
    Triangle([u16; 3]),
    Sphere(u16, f32),
    Capsule([u16; 2], f32),
    /// Four corners that share no edge. The other four lie opposite of them.
    Box([u16; 4]),
    Cylinder([u16; 2], f32),
}

pub struct Extent {
    pub radius: f32,
    pub margin: f32,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub centre: [f32; 3],
    pub mass: [f32; 3],
}

pub struct Child {
    pub kind: u8,
    pub extent: Extent,
    /// Two sets of bits: what the shape is, and what it collides with.
    pub flags: Option<[u64; 2]>,
    /// The low 16 bits are the number of the material. What the others are for is not known.
    pub materials: Vec<u64>,
    pub vertices: Vec<[f32; 3]>,
    /// Each with its place in `materials`.
    pub shapes: Vec<(Shape, u8)>,
}

pub struct Bounds {
    pub extent: Extent,
    pub children: Vec<Child>,
}

pub fn read(d: &[u8], virt: usize) -> Result<Bounds> {
    ensure!(virt <= d.len(), "virtual block past the end");
    let r = R { d, virt };
    let kind = *d.get(0x10).context("too short")?;
    ensure!(kind == COMPOSITE, "the root has the type {kind}, which is not known");
    let (list, count) = (r.v(0x70).context("no children")?, r.u16(0x98)? as usize);
    let (places, flags) = (r.v(0x78), r.v(0x88));
    let mut children = Vec::with_capacity(count);
    for i in 0..count {
        let Some(c) = r.v(list + 8 * i) else { continue };
        let flags = match flags {
            Some(f) => Some([r.u64(f + 16 * i)?, r.u64(f + 16 * i + 8)?]),
            None => None,
        };
        let mut child = child(&r, c, flags).with_context(|| format!("child {i}"))?;
        if let Some(p) = places {
            let m: Vec<[f32; 3]> = (0..4).map(|k| vector(&r, p + 0x40 * i + 16 * k)).collect::<Result<_>>()?;
            for v in &mut child.vertices {
                *v = std::array::from_fn(|k| v[0] * m[0][k] + v[1] * m[1][k] + v[2] * m[2][k] + m[3][k]);
            }
        }
        children.push(child);
    }
    Ok(Bounds { extent: extent(&r, 0)?, children })
}

fn vector(r: &R, o: usize) -> Result<[f32; 3]> {
    Ok([r.f32(o)?, r.f32(o + 4)?, r.f32(o + 8)?])
}

fn extent(r: &R, o: usize) -> Result<Extent> {
    Ok(Extent { radius: r.f32(o + 0x14)?, max: vector(r, o + 0x20)?, margin: r.f32(o + 0x2C)?, min: vector(r, o + 0x30)?, centre: vector(r, o + 0x40)?, mass: vector(r, o + 0x50)? })
}

fn child(r: &R, c: usize, flags: Option<[u64; 2]>) -> Result<Child> {
    let mut out = Child { kind: *r.d.get(c + 0x10).context("past the end")?, extent: extent(r, c)?, flags, materials: Vec::new(), vertices: Vec::new(), shapes: Vec::new() };
    if out.kind != MESH {
        return Ok(out);
    }
    let part = |what: &str, at: usize, n: usize, size: usize| -> Result<&[u8]> {
        let from = r.v(c + at).with_context(|| format!("no {what}"))?;
        n.checked_mul(size).and_then(|len| r.d.get(from..from.checked_add(len)?)).with_context(|| format!("the {what} run past the end"))
    };
    let (vertices, shapes, materials) = (r.u32(c + 0x84)? as usize, r.u32(c + 0xD4)? as usize, r.d.get(c + 0x120).copied().context("past the end")? as usize);
    let (scale, centre) = (vector(r, c + 0x90)?, vector(r, c + 0xA0)?);
    let short = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    if vertices > 0 {
        out.vertices = part("vertices", 0xB0, vertices, 6)?.chunks_exact(6).map(|b| std::array::from_fn(|k| short(b, 2 * k) as i16 as f32 * scale[k] + centre[k])).collect();
    }
    if materials > 0 {
        out.materials = part("materials", 0xF0, materials, 8)?.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect();
    }
    if shapes == 0 {
        return Ok(out);
    }
    let of = part("materials of the shapes", 0x118, shapes, 1)?;
    for (i, (b, &material)) in part("shapes", 0x88, shapes, 16)?.chunks_exact(16).zip(of).enumerate() {
        let radius = f32::from_le_bytes(b[4..8].try_into().unwrap());
        let ends = [short(b, 0), short(b, 8)];
        let shape = match b[3] {
            0 => Shape::Triangle([short(b, 4), short(b, 6), short(b, 8)]),
            1 => Shape::Sphere(ends[0], radius),
            2 => Shape::Capsule(ends, radius),
            3 => Shape::Box([short(b, 4), short(b, 6), short(b, 8), short(b, 10)]),
            4 => Shape::Cylinder(ends, radius),
            k => anyhow::bail!("shape {i} has the type {k}, which is not known"),
        };
        ensure!(corners(&shape).iter().all(|&v| (v as usize) < vertices), "shape {i} has a corner that does not exist");
        out.shapes.push((shape, material));
    }
    Ok(out)
}

fn corners(s: &Shape) -> &[u16] {
    match s {
        Shape::Triangle(v) => v,
        Shape::Sphere(v, _) => std::slice::from_ref(v),
        Shape::Capsule(v, _) | Shape::Cylinder(v, _) => v,
        Shape::Box(v) => v,
    }
}

pub(crate) fn num(v: f32) -> String {
    if !v.is_finite() {
        return "null".into();
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

pub(crate) fn list(v: &[f32]) -> String {
    format!("[{}]", v.iter().map(|&f| num(f)).collect::<Vec<_>>().join(", "))
}

fn extent_json(e: &Extent, pad: &str) -> String {
    let rows = [("min", list(&e.min)), ("max", list(&e.max)), ("center", list(&e.centre)), ("centerOfMass", list(&e.mass)), ("radius", num(e.radius)), ("margin", num(e.margin))];
    rows.map(|(k, v)| format!("{pad}\"{k}\": {v}")).join(",\n")
}

fn rows(out: &mut String, name: &str, rows: impl Iterator<Item = String>) {
    let rows: Vec<String> = rows.map(|r| format!("        {r}")).collect();
    match rows.is_empty() {
        true => write!(out, ",\n      \"{name}\": []").unwrap(),
        false => write!(out, ",\n      \"{name}\": [\n{}\n      ]", rows.join(",\n")).unwrap(),
    }
}

/// A corner or a shape has a line of its own, so that a big mesh stays readable.
pub fn to_json(b: &Bounds) -> String {
    let mut out = format!("{{\n{},\n  \"children\": [", extent_json(&b.extent, "  "));
    for (i, c) in b.children.iter().enumerate() {
        out.push_str(if i == 0 { "\n    {\n" } else { ",\n    {\n" });
        let kind = if c.kind == MESH { "\"mesh\"".to_string() } else { c.kind.to_string() };
        write!(out, "      \"type\": {kind},\n{}", extent_json(&c.extent, "      ")).unwrap();
        if let Some([is, with]) = c.flags {
            write!(out, ",\n      \"typeFlags\": \"0x{is:016X}\",\n      \"collidesWith\": \"0x{with:016X}\"").unwrap();
        }
        if c.kind == MESH {
            rows(&mut out, "materials", c.materials.iter().map(|m| format!("{{ \"id\": \"0x{:04X}\", \"flags\": \"0x{:012X}\" }}", m & 0xFFFF, m >> 16)));
            rows(&mut out, "vertices", c.vertices.iter().map(|v| list(v)));
            rows(&mut out, "shapes", c.shapes.iter().map(|(s, m)| {
                let shape = match s {
                    Shape::Triangle(v) => format!("\"triangle\": {v:?}"),
                    Shape::Sphere(v, r) => format!("\"sphere\": {v}, \"radius\": {}", num(*r)),
                    Shape::Capsule(v, r) => format!("\"capsule\": {v:?}, \"radius\": {}", num(*r)),
                    Shape::Box(v) => format!("\"box\": {v:?}"),
                    Shape::Cylinder(v, r) => format!("\"cylinder\": {v:?}, \"radius\": {}", num(*r)),
                };
                format!("{{ {shape}, \"material\": {m} }}")
            }));
        }
        out.push_str("\n    }");
    }
    out.push_str(if b.children.is_empty() { "]\n}\n" } else { "\n  ]\n}\n" });
    out
}

type V3 = [f32; 3];

fn add(a: V3, b: V3, by: f32) -> V3 {
    std::array::from_fn(|k| a[k] + b[k] * by)
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V3) -> Option<V3> {
    let len = dot(a, a).sqrt();
    (len > 1e-9).then(|| a.map(|v| v / len))
}

#[derive(Default)]
struct Mesh {
    points: Vec<V3>,
    indices: Vec<u32>,
    shared: HashMap<u16, u32>,
}

impl Mesh {
    fn corner(&mut self, all: &[V3], v: u16) -> u32 {
        *self.shared.entry(v).or_insert_with(|| {
            self.points.push(all[v as usize]);
            self.points.len() as u32 - 1
        })
    }

    fn block(&mut self, all: &[V3], v: &[u16; 4]) {
        let p = v.map(|i| all[i as usize]);
        let middle: V3 = std::array::from_fn(|k| p.iter().map(|q| q[k]).sum::<f32>() / 4.0);
        let from = self.points.len() as u32;
        self.points.extend(p);
        self.points.extend(p.map(|q| std::array::from_fn(|k| 2.0 * middle[k] - q[k])));
        for (a, b, c, d) in [(0, 1, 2, 3), (0, 2, 1, 3), (0, 3, 1, 2), (1, 2, 0, 3), (1, 3, 0, 2), (2, 3, 0, 1)] {
            // two of the stored corners, and between them the two that lie opposite of the others
            let face = [a, c + 4, b, d + 4].map(|i| from + i);
            let [x, y, z] = [face[0], face[1], face[2]].map(|i| self.points[i as usize]);
            let out = dot(cross(add(y, x, -1.0), add(z, x, -1.0)), add(x, middle, -1.0)) >= 0.0;
            let [x, y, z, w] = face;
            self.indices.extend(if out { [x, y, z, x, z, w] } else { [x, z, y, x, w, z] });
        }
    }

    /// Rings around a line, each with its middle and its radius.
    fn round(&mut self, axis: V3, rings: &[(V3, f32)]) {
        let side = if axis[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let x = unit(cross(side, axis)).unwrap_or([1.0, 0.0, 0.0]);
        let y = cross(axis, x);
        let from = self.points.len() as u32;
        for (at, r) in rings {
            for s in 0..SIDES {
                let (sin, cos) = (s as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
                self.points.push(add(add(*at, x, cos * r), y, sin * r));
            }
        }
        let n = SIDES as u32;
        for ring in 0..rings.len() - 1 {
            let (low, high) = (from + ring as u32 * n, from + (ring as u32 + 1) * n);
            for s in 0..n {
                let next = (s + 1) % n;
                if rings[ring].1 > 0.0 {
                    self.indices.extend([low + s, low + next, high + next]);
                }
                if rings[ring + 1].1 > 0.0 {
                    self.indices.extend([low + s, high + next, high + s]);
                }
            }
        }
    }

    fn capsule(&mut self, a: V3, b: V3, r: f32) {
        let axis = unit(add(b, a, -1.0)).unwrap_or([0.0, 0.0, 1.0]);
        let cap = |i: usize| (i as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        let mut rings = Vec::with_capacity(2 * RINGS + 2);
        for i in 0..=RINGS {
            let (sin, cos) = cap(i);
            rings.push((add(a, axis, -cos * r), sin * r));
        }
        for i in (0..=RINGS).rev() {
            let (sin, cos) = cap(i);
            rings.push((add(b, axis, cos * r), sin * r));
        }
        self.round(axis, &rings);
    }

    fn add(&mut self, all: &[V3], s: &Shape) {
        let at = |v: u16| all[v as usize];
        match s {
            Shape::Triangle(v) => {
                let v = v.map(|v| self.corner(all, v));
                self.indices.extend(v);
            }
            Shape::Sphere(v, r) => self.capsule(at(*v), at(*v), *r),
            Shape::Capsule([a, b], r) => self.capsule(at(*a), at(*b), *r),
            Shape::Box(v) => self.block(all, v),
            Shape::Cylinder([a, b], r) => {
                let (a, b) = (at(*a), at(*b));
                self.round(unit(add(b, a, -1.0)).unwrap_or([0.0, 0.0, 1.0]), &[(a, 0.0), (a, *r), (b, *r), (b, 0.0)]);
            }
        }
    }
}

/// The same number has the same color in every file.
pub(crate) fn color(material: u16) -> [f32; 3] {
    let hue = (material as f64 * 0.618_033_988_75).fract() as f32 * 6.0;
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + hue) % 6.0;
        let srgb = 0.88 - 0.88 * 0.55 * k.min(4.0 - k).clamp(0.0, 1.0);
        srgb.powf(2.2)
    })
}

/// glTF binary: a node for each child, and in it a primitive for each material. The game's Z-up axes become Y-up ones.
pub fn glb(name: &str, b: &Bounds) -> Result<Vec<u8>> {
    let up = |p: V3| [p[0], p[2], -p[1]];
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut meshes, mut nodes, mut materials) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut slots: HashMap<u16, usize> = HashMap::new();
    for (ci, c) in b.children.iter().enumerate() {
        let mut parts: BTreeMap<u16, Mesh> = BTreeMap::new();
        for (s, m) in &c.shapes {
            parts.entry(c.materials.get(*m as usize).copied().unwrap_or(0) as u16).or_default().add(&c.vertices, s);
        }
        let mut prims = Vec::new();
        for (id, mesh) in parts {
            // near the middle, because the map is so large that small numbers get lost in it
            let points: Vec<V3> = mesh.points.iter().map(|&p| up(add(p, b.extent.centre, -1.0))).collect();
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &points {
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
            let slot = *slots.entry(id).or_insert_with(|| {
                let [r, g, b] = color(id);
                materials.push(json!({ "name": format!("material_{id:04x}"), "doubleSided": true, "pbrMetallicRoughness": { "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9 } }));
                materials.len() - 1
            });
            let from = bin.len();
            bin.extend(points.iter().flatten().flat_map(|f| f.to_le_bytes()));
            views.push(json!({ "buffer": 0, "byteOffset": from, "byteLength": bin.len() - from, "target": 34962 }));
            accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5126, "count": points.len(), "type": "VEC3", "min": lo, "max": hi }));
            let from = bin.len();
            bin.extend(mesh.indices.iter().flat_map(|i| i.to_le_bytes()));
            views.push(json!({ "buffer": 0, "byteOffset": from, "byteLength": bin.len() - from, "target": 34963 }));
            accessors.push(json!({ "bufferView": views.len() - 1, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR" }));
            prims.push(json!({ "attributes": { "POSITION": accessors.len() - 2 }, "indices": accessors.len() - 1, "material": slot }));
        }
        if !prims.is_empty() {
            meshes.push(json!({ "name": format!("{name}_{ci}"), "primitives": prims }));
            nodes.push(json!({ "name": format!("{name}_{ci}"), "mesh": meshes.len() - 1, "translation": up(b.extent.centre) }));
        }
    }
    ensure!(!meshes.is_empty(), "no shapes");
    let doc = json!({
        "asset": { "version": "2.0", "generator": "rpf9-browser", "extras": { "note": NOTE } },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes, "meshes": meshes, "materials": materials, "accessors": accessors, "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    pack_glb(&doc, bin)
}
