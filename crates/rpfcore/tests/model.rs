use rpfcore::model::{glb, Alpha, Drawable, Geometry};
use serde_json::Value;

fn triangle(shader: usize) -> Geometry {
    let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    Geometry { positions, uvs: Some(vec![[0.0; 2]; 3]), more_uvs: Vec::new(), normals: Vec::new(), indices: vec![0, 1, 2], shader, joints: Vec::new(), weights: Vec::new() }
}

#[test]
fn the_name_of_a_shader_says_how_see_through_it_is() {
    let of = ["Standard", "standard_dirt_cutout", "standard_decal", "vehicle_glass", "decalmaker"].map(Alpha::of);
    assert_eq!(of, [Alpha::Solid, Alpha::Holes, Alpha::Blend, Alpha::Blend, Alpha::Solid]);
}

#[test]
fn only_the_textures_of_used_materials_are_asked_for() {
    let d = Drawable {
        geometries: vec![triangle(0), triangle(1)],
        diffuse: vec![Some(1), Some(2), Some(3)],
        alpha: vec![Alpha::Holes, Alpha::Blend, Alpha::Solid],
        bump: vec![None, Some(4), Some(5)],
        bones: Vec::new(),
        name: String::new(),
    };
    let mut asked = Vec::new();
    let out = glb("a", &[d], &mut |h| {
        asked.push(h);
        None
    });
    assert_eq!(asked, [1, 2, 4]);
    let out = out.unwrap();
    let len = u32::from_le_bytes(out[12..16].try_into().unwrap()) as usize;
    let doc: Value = serde_json::from_slice(&out[20..20 + len]).unwrap();
    let modes: Vec<&str> = doc["materials"].as_array().unwrap().iter().map(|m| m["alphaMode"].as_str().unwrap()).collect();
    assert_eq!(modes, ["MASK", "BLEND"]);
}
