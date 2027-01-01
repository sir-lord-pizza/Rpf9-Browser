use anyhow::ensure;
use rpfcore::bounds::{glb, read, to_json, Shape, COMPOSITE, MESH};
use serde_json::{json, Value};

type V3 = [f32; 3];

const ID: u64 = 0x4400_1F06_0001_6E3A;

/// A root with one mesh: a triangle, a sphere, a capsule, a box and a cylinder.
fn file() -> Vec<u8> {
    let mut d = vec![0u8; 0x500];
    let mut put = |o: usize, b: &[u8]| d[o..o + b.len()].copy_from_slice(b);
    let ptr = |o: u64| (0x5000_0000 + o).to_le_bytes();
    let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    for (o, kind) in [(0, COMPOSITE), (0xB0, MESH)] {
        put(o + 0x10, &[kind, 1]);
        put(o + 0x14, &floats(&[9.0]));
        put(o + 0x20, &floats(&[106.0, 206.0, 306.0, 0.005]));
        put(o + 0x30, &floats(&[94.0, 194.0, 294.0]));
        put(o + 0x40, &floats(&[100.0, 200.0, 300.0]));
    }
    put(0x70, &ptr(0x200));
    put(0x78, &ptr(0x210));
    put(0x88, &ptr(0x250));
    put(0x98, &1u16.to_le_bytes());
    put(0x200, &ptr(0xB0));
    for k in 0..3 {
        put(0x210 + 0x14 * k, &floats(&[1.0]));
    }
    put(0x250, &[0x3E, 0, 0, 0, 0, 0, 0, 0, 0x40]);
    let c = 0xB0;
    put(c + 0x84, &8u32.to_le_bytes());
    put(c + 0x88, &ptr(0x300));
    put(c + 0x90, &floats(&[0.5, 0.5, 0.5]));
    put(c + 0xA0, &floats(&[100.0, 200.0, 300.0]));
    put(c + 0xB0, &ptr(0x380));
    put(c + 0xD4, &5u32.to_le_bytes());
    put(c + 0xF0, &ptr(0x3C0));
    put(c + 0x118, &ptr(0x3E0));
    put(c + 0x120, &[2]);
    let corners: [[i16; 3]; 8] = [[0, 0, 0], [4, 0, 0], [0, 4, 0], [2, 2, 2], [2, -2, -2], [-2, 2, -2], [-2, -2, 2], [0, 0, 8]];
    put(0x380, &corners.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    let shorts = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    put(0x300, &shorts(&[0, 0, 0, 1, 2, 0xFFFF, 0xFFFF, 0xFFFF]));
    put(0x310, &shorts(&[7, 0x0100]));
    put(0x314, &floats(&[1.5]));
    put(0x320, &shorts(&[0, 0x0200]));
    put(0x324, &floats(&[0.5]));
    put(0x328, &shorts(&[7]));
    put(0x330, &shorts(&[0, 0x0300, 3, 4, 5, 6]));
    put(0x340, &shorts(&[0, 0x0400]));
    put(0x344, &floats(&[2.0]));
    put(0x348, &shorts(&[7]));
    put(0x3C0, &ID.to_le_bytes());
    put(0x3C8, &0x9E0u64.to_le_bytes());
    put(0x3E0, &[0, 0, 0, 1, 1]);
    d
}

#[test]
fn a_file_reads_back() {
    let d = file();
    let b = read(&d, d.len()).unwrap();
    let c = &b.children[0];
    assert_eq!(c.vertices[1], [102.0, 200.0, 300.0]);
    let want = [Shape::Triangle([0, 1, 2]), Shape::Sphere(7, 1.5), Shape::Capsule([0, 7], 0.5), Shape::Box([3, 4, 5, 6]), Shape::Cylinder([0, 7], 2.0)];
    assert_eq!(c.shapes.iter().map(|s| s.0).collect::<Vec<_>>(), want);
    assert_eq!(c.materials, [ID, 0x9E0]);
    assert_eq!(c.flags, Some([0x3E, 0x40]));

    let j: Value = serde_json::from_str(&to_json(&b)).unwrap();
    let c = &j["children"][0];
    assert_eq!(c["vertices"][1], json!([102, 200, 300]));
    assert_eq!(c["materials"][0], json!({ "id": "0x6E3A", "flags": "0x44001F060001" }));
    assert_eq!(c["shapes"][3], json!({ "box": [3, 4, 5, 6], "material": 1 }));
}

fn parts(g: &[u8]) -> (Value, &[u8]) {
    let n = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    (serde_json::from_slice(&g[20..20 + n]).unwrap(), &g[28 + n..])
}

fn area_and_size(shape: Shape) -> (f32, f32) {
    let mut b = read(&file(), 0x500).unwrap();
    b.children[0].shapes = vec![(shape, 0)];
    let g = glb("x", &b).unwrap();
    let (j, bin) = parts(&g);
    let words = |i: usize| -> Vec<u32> {
        let v = &j["bufferViews"][i];
        let (at, len) = (v["byteOffset"].as_u64().unwrap() as usize, v["byteLength"].as_u64().unwrap() as usize);
        bin[at..at + len].chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    };
    let points: Vec<V3> = words(0).chunks_exact(3).map(|p| [p[0], p[1], p[2]].map(f32::from_bits)).collect();
    let sub = |a: V3, b: V3| -> V3 { std::array::from_fn(|k| a[k] - b[k]) };
    words(1).chunks_exact(3).fold((0.0, 0.0), |(area, size), t| {
        let [x, y, z] = [t[0], t[1], t[2]].map(|i| points[i as usize]);
        let (a, b) = (sub(y, x), sub(z, x));
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        (area + dot(n, n).sqrt() / 2.0, size + dot(n, x) / 6.0)
    })
}

/// The volume is only right when no face is missing and every face looks outward.
#[test]
fn solid_shapes_are_closed_and_look_outward() {
    let near = |(area, size): (f32, f32), want: (f32, f32), off: f32| assert!((area / want.0 - 1.0).abs() < off && (size / want.1 - 1.0).abs() < off, "{area} {size} is not {want:?}");
    let pi = std::f32::consts::PI;
    near(area_and_size(Shape::Box([3, 4, 5, 6])), (24.0, 8.0), 0.001);
    near(area_and_size(Shape::Cylinder([0, 7], 2.0)), (24.0 * pi, 16.0 * pi), 0.06);
    near(area_and_size(Shape::Sphere(7, 1.5)), (9.0 * pi, 4.5 * pi), 0.15);
    near(area_and_size(Shape::Capsule([0, 7], 0.5)), (5.0 * pi, 7.0 / 6.0 * pi), 0.1);
}

#[test]
fn a_glb_has_a_primitive_for_each_material() {
    let b = read(&file(), 0x500).unwrap();
    let g = glb("x", &b).unwrap();
    assert_eq!(&g[..4], b"glTF");
    assert_eq!(u32::from_le_bytes(g[8..12].try_into().unwrap()) as usize, g.len());
    let (j, _) = parts(&g);
    assert_eq!(j["meshes"][0]["primitives"].as_array().unwrap().len(), 2);
    assert_eq!(j["nodes"][0]["translation"], json!([100.0, 300.0, -200.0]));
    assert_eq!(j["materials"][1]["name"], "material_6e3a");
}

#[test]
fn broken_files_are_errors() {
    let mut d = file();
    d[0xB0 + 0xD4..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read(&d, d.len()).is_err());
    let mut d = file();
    d[0x304..0x306].copy_from_slice(&99u16.to_le_bytes());
    assert!(read(&d, d.len()).is_err());
    for n in 0..0x400 {
        let _ = read(&file()[..n], n);
    }
}

/// VICERPF_GAME_DIR=... cargo test --release -p rpfcore --test bounds -- --ignored --nocapture
#[test]
#[ignore = "reads the game"]
fn every_file_of_the_game_reads() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use vicerpf_core::{exe::Exe, rpf::Archive};
    let dir = std::path::PathBuf::from(std::env::var_os("VICERPF_GAME_DIR").expect("VICERPF_GAME_DIR"));
    let exe = Exe::load(&dir.join("game_scarlett_master.exe")).unwrap();
    let top = Archive::open(&exe, &dir.join("levels.rpf")).unwrap();
    let inner: Vec<_> = top.entries.iter().filter(|e| top.is_archive(e)).collect();
    let (next, files, other, longest) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let bad = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| while let Some(e) = inner.get(next.fetch_add(1, Relaxed)) {
                let Ok(a) = top.nested(&exe, e, "inner.rpf") else { continue };
                for x in a.entries.iter().filter(|x| x.ty.and_then(|t| exe.ext(t)).is_some_and(|t| t == "zbn")) {
                    files.fetch_add(1, Relaxed);
                    let r = a.read(&exe, x).and_then(|d| {
                        let b = read(&d, x.virt as usize)?;
                        other.fetch_add(b.children.iter().filter(|c| c.kind != MESH).count(), Relaxed);
                        for c in &b.children {
                            let off = |v: &V3| (0..3).any(|k| v[k] < c.extent.min[k] - 0.05 || v[k] > c.extent.max[k] + 0.05);
                            ensure!(!c.vertices.iter().any(off), "a corner outside of the box");
                        }
                        serde_json::from_str::<Value>(&to_json(&b)).map_err(anyhow::Error::from)?;
                        longest.fetch_max(to_json(&b).len(), Relaxed);
                        glb("x", &b)
                    });
                    match r {
                        Ok(g) => _ = longest.fetch_max(g.len(), Relaxed),
                        Err(e) => bad.lock().unwrap().push(format!("{:016x}: {e:#}", x.name)),
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    println!("{files:?} files, {other:?} children of another type, {longest:?} bytes at most, {} bad", bad.len());
    assert!(bad.is_empty(), "{:#?}", &bad[..bad.len().min(20)]);
}
