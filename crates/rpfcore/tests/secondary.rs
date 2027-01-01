use half::f16;
use rpfcore::psin::Dict;
use rpfcore::secondary::{glb, map_json, read, to_json, Motion, Shape};
use serde_json::{json, Value};

const NONE: Dict = Dict(&|_| None, &|_| None);

fn put(d: &mut [u8], o: usize, b: &[u8]) {
    d[o..o + b.len()].copy_from_slice(b);
}

fn ptr(o: u64) -> [u8; 8] {
    (0x5000_0000 + o).to_le_bytes()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn shorts(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn ints(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One square of cloth in the first level, nothing in the second.
fn cloth() -> Vec<u8> {
    let mut d = vec![0u8; 0x700];
    d[0x1A] = 2;
    put(&mut d, 0x28, &ptr(0x600));
    put(&mut d, 0x30, &shorts(&[4, 4]));
    put(&mut d, 0x38, &ptr(0x640));
    put(&mut d, 0x40, &shorts(&[1, 1]));
    put(&mut d, 0x260, &ints(&[4, 4]));
    put(&mut d, 0x268, &ptr(0x650));
    put(&mut d, 0x600, &floats(&[0.0, 0.0, 0.0, 3.0, 1.0, 0.0, 0.0, 3.0, 1.0, 0.0, 2.0, 3.0, 0.0, 0.0, 2.0, 3.0]));
    put(&mut d, 0x640, &shorts(&[0, 1]));
    put(&mut d, 0x644, &floats(&[1.0]));
    put(&mut d, 0x650, &shorts(&[0, 1, 2, 3]));
    d
}

/// Three strands of two points. The only group counts two of them.
fn strands() -> (Vec<u8>, usize) {
    let virt = 0x120;
    let mut d = vec![0u8; virt + 0x60 + 48];
    d[0x1A] = 3;
    put(&mut d, 0x98, &ints(&[1, 1]));
    put(&mut d, 0xA0, &ptr(0x100));
    put(&mut d, 0xA8, &ints(&[1, 1]));
    put(&mut d, 0xB0, &ptr(0x110));
    put(&mut d, 0xDE, &shorts(&[3]));
    put(&mut d, 0x100, &ints(&[0x1234_5678]));
    put(&mut d, 0x110, &shorts(&[9, 2, 9, 0x0700]));
    put(&mut d, virt + 0x44, &ints(&[0x60]));
    put(&mut d, virt + 0x5C, &ints(&[2]));
    let points: Vec<u8> = (0..24).flat_map(|i| f16::from_f32(i as f32 * 0.5).to_le_bytes()).collect();
    put(&mut d, virt + 0x60, &points);
    (d, virt)
}

/// A box and a tapered capsule, each on its own bone.
fn colliders() -> Vec<u8> {
    let mut d = vec![0u8; 0x320];
    d[0x1A] = 5;
    put(&mut d, 0x28, &ints(&[2, 2]));
    put(&mut d, 0x30, &ptr(0x1E0));
    put(&mut d, 0x38, &ints(&[1, 2]));
    put(&mut d, 0x40, &ptr(0x50));
    put(&mut d, 0x50, &[0x80; 16]);
    for (i, bone) in [0x11u32, 0x22].into_iter().enumerate() {
        d[0x50 + i] = bone as u8;
        let slot = 0x60 + 24 * i;
        put(&mut d, slot, &ints(&[bone, 0, 1, 1]));
        put(&mut d, slot + 16, &ptr(0x300 + 2 * i as u64));
        put(&mut d, 0x300 + 2 * i, &shorts(&[i as u16]));
    }
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for (i, (kind, size, turn)) in [(1u32, [1.0f32, 2.0, 3.0], [0.0, 0.0, 0.0, 1.0]), (4, [0.5, 0.25, 2.0], [0.0, 0.0, half, half])].into_iter().enumerate() {
        let o = 0x1E0 + 0x90 * i;
        put(&mut d, o, &floats(&[10.0, 0.0, 0.0]));
        put(&mut d, o + 0x10, &floats(&turn));
        put(&mut d, o + 0x50, &floats(&size));
        put(&mut d, o + 0x80, &kind.to_le_bytes());
    }
    d
}

fn doc(g: &[u8]) -> Value {
    let n = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&g[20..20 + n]).unwrap()
}

fn text(m: &Motion) -> Value {
    serde_json::from_str(&to_json(m, &NONE)).unwrap()
}

#[test]
fn cloth_reads_as_faces() {
    let m = read(&cloth(), 0x700).unwrap();
    let j = text(&m);
    assert_eq!(j["type"], "cloth");
    assert_eq!(j["detailLevels"][0]["faces"], json!([[0, 1, 2, 3]]));
    assert_eq!(j["detailLevels"][0]["links"], json!([{ "points": [0, 1], "length": 1 }]));
    assert_eq!(j["detailLevels"][0]["points"][2], json!({ "position": [1, 0, 2], "inverseMass": 3 }));
    let g = doc(&glb(&m, &NONE).unwrap());
    assert_eq!(g["meshes"][0]["primitives"][0]["mode"], 4);
    assert_eq!(g["accessors"][1]["count"], 6);
    assert_eq!(g["accessors"][0]["max"], json!([1.0, 2.0, 0.0]));
}

#[test]
fn strands_read_as_lines() {
    let (d, virt) = strands();
    let m = read(&d, virt).unwrap();
    let j = text(&m);
    assert_eq!(j["bones"], json!(["0x12345678"]));
    assert_eq!(j["groups"], json!([{ "id": 7, "strands": 2 }]));
    assert_eq!(j["strands"][1], json!([[4, 4.5, 5, 5.5], [6, 6.5, 7, 7.5]]));
    let g = doc(&glb(&m, &NONE).unwrap());
    let names: Vec<&str> = g["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["group_7", "rest"]);
    assert_eq!(g["meshes"][0]["primitives"][0]["mode"], 1);
    assert_eq!(g["accessors"][1]["count"], 4);
}

#[test]
fn colliders_read_with_their_bones() {
    let m = read(&colliders(), 0x320).unwrap();
    let Motion::Colliders(all) = &m else { panic!("not colliders") };
    assert_eq!(all[0].bone, Some(0x11));
    assert_eq!(all[1].bone, Some(0x22));
    assert_eq!(all[1].shape, Some(Shape::Capsule { radii: [0.5, 0.25], half: 2.0 }));
    assert_eq!(text(&m)["colliders"][1]["shape"], "tapered capsule");

    let g = doc(&glb(&m, &NONE).unwrap());
    let near = |v: &Value, want: [f64; 3]| (0..3).for_each(|k| assert!((v[k].as_f64().unwrap() - want[k]).abs() < 1e-4, "{v} is not {want:?}"));
    near(&g["accessors"][0]["min"], [9.0, -3.0, -2.0]);
    near(&g["accessors"][0]["max"], [11.0, 3.0, 2.0]);
    // turned a quarter around z, so it lies along x, and next to the box
    near(&g["accessors"][2]["min"], [11.5, -0.5, -0.5]);
    near(&g["accessors"][2]["max"], [16.25, 0.5, 0.5]);
}

#[test]
fn a_map_lists_the_files_of_a_model() {
    let mut d = vec![0u8; 0x300];
    put(&mut d, 0x10, &ints(&[1, 1]));
    put(&mut d, 0x18, &ptr(0x60));
    put(&mut d, 0x60, &[0x80; 16]);
    d[0x63] = 0x2A;
    let slot = 0x70 + 32 * 3;
    put(&mut d, slot, &0xAAu64.to_le_bytes());
    put(&mut d, slot + 24, &ptr(0x280));
    put(&mut d, 0x280, &ints(&[2 << 3 | 1]));
    for (i, h) in [1u64, 2, 3].into_iter().enumerate() {
        put(&mut d, 0x284 + 8 * i, &h.to_le_bytes());
    }
    let j: Value = serde_json::from_str(&map_json(&d, &NONE).unwrap()).unwrap();
    assert_eq!(j, json!({ "models": [{ "model": "0x00000000000000AA", "cloth": ["0x0000000000000001"], "other": ["0x0000000000000002", "0x0000000000000003"] }] }));
    d[0x64] = 1;
    assert!(map_json(&d, &NONE).is_err());
}

#[test]
fn broken_files_do_not_panic() {
    let (s, virt) = strands();
    for (d, virt) in [(cloth(), 0x700), (s, virt), (colliders(), 0x320)] {
        for n in 0..d.len() {
            for (v, len) in [(virt, n), (n, d.len())] {
                if let Ok(m) = read(&d[..len], v) {
                    let _ = (to_json(&m, &NONE), glb(&m, &NONE));
                }
            }
            for v in [0, 0x7F, 0xFF] {
                let mut b = d.clone();
                b[n] = v;
                if let Ok(m) = read(&b, virt) {
                    let _ = (to_json(&m, &NONE), glb(&m, &NONE));
                }
            }
        }
    }
}

/// VICERPF_GAME_DIR=... cargo test --release -p rpfcore --test secondary -- --ignored --nocapture
#[test]
#[ignore = "reads the game"]
fn every_file_of_the_game_reads() {
    use std::collections::BTreeMap;
    use std::sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Mutex};
    use vicerpf_core::{exe::Exe, rpf::Archive};
    let dir = std::path::PathBuf::from(std::env::var_os("VICERPF_GAME_DIR").expect("VICERPF_GAME_DIR"));
    let exe = Exe::load(&dir.join("game_scarlett_master.exe")).unwrap();
    let (bad, seen) = (Mutex::new(Vec::new()), Mutex::new(BTreeMap::<String, usize>::new()));
    for file in ["packs.rpf", "pack/core_restofworld/core_restofworld.rpf"] {
        let top = Archive::open(&exe, &dir.join(file)).unwrap();
        for e in top.entries.iter().filter(|e| top.is_archive(e)) {
            let Ok(a) = top.nested(&exe, e, "inner.rpf") else { continue };
            let files: Vec<_> = a.entries.iter().filter(|x| x.ty.and_then(|t| exe.ext(t)).is_some_and(|t| t == "zsm" || t == "zsmam")).collect();
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..8 {
                    s.spawn(|| while let Some(x) = files.get(next.fetch_add(1, Relaxed)) {
                        let r = a.read(&exe, x).and_then(|d| {
                            if x.ty.and_then(|t| exe.ext(t)).is_some_and(|t| t == "zsmam") {
                                map_json(&d, &NONE)?;
                                return Ok("map".to_string());
                            }
                            let m = read(&d, x.virt as usize)?;
                            let j: Value = serde_json::from_str(&to_json(&m, &NONE))?;
                            Ok(format!("{}, 3D view: {}", j["type"], glb(&m, &NONE).map_or_else(|e| format!("{e:#}"), |_| "yes".into())))
                        });
                        match r {
                            Ok(kind) => *seen.lock().unwrap().entry(kind).or_default() += 1,
                            Err(e) => bad.lock().unwrap().push(format!("{:016x}: {e:#}", x.name)),
                        }
                    });
                }
            });
        }
    }
    let bad = bad.into_inner().unwrap();
    println!("{:#?}, {} bad", seen.into_inner().unwrap(), bad.len());
    assert!(bad.is_empty(), "{:#?}", &bad[..bad.len().min(20)]);
}
