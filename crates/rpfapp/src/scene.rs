//! Reads a model into plain lists of corners that a graphics card can draw.
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec2, Vec3};
use gltf::material::AlphaMode;
use gltf::mesh::Mode;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Triangles,
    Lines,
    Points,
}

pub struct Mesh {
    pub shape: Shape,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub color: [f32; 4],
    /// The place of its picture in `Scene::images`.
    pub image: Option<usize>,
    /// Everything less solid than this is a hole.
    pub cutoff: f32,
    /// You can look through it.
    pub is_glass: bool,
    /// Has its own color, whatever the light is.
    pub is_unlit: bool,
    /// The middle, to draw what is far away first.
    pub middle: Vec3,
    /// The number of the material, which only collision shapes have.
    pub material: Option<u16>,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA, 8 bits each.
    pub pixels: Vec<u8>,
}

pub struct Scene {
    pub meshes: Vec<Mesh>,
    pub images: Vec<Image>,
    pub low: Vec3,
    pub high: Vec3,
    /// Something that the maker of the model wants to say.
    pub note: String,
}

impl Scene {
    pub fn center(&self) -> Vec3 {
        (self.low + self.high) / 2.0
    }

    pub fn radius(&self) -> f32 {
        ((self.high - self.low).length() / 2.0).max(0.01)
    }

    pub fn count(&self, shape: Shape) -> usize {
        let per = match shape {
            Shape::Triangles => 3,
            Shape::Lines => 2,
            Shape::Points => 1,
        };
        self.meshes.iter().filter(|m| m.shape == shape).map(|m| m.indices.len() / per).sum()
    }

    /// The number, the color and the triangles of each material, with the most used one first.
    pub fn legend(&self) -> Vec<(u16, u32, usize)> {
        let mut out: Vec<(u16, u32, usize)> = Vec::new();
        for m in &self.meshes {
            let Some(id) = m.material else { continue };
            let count = m.indices.len() / 3;
            match out.iter_mut().find(|k| k.0 == id) {
                Some(kind) => kind.2 += count,
                None => out.push((id, screen_color(m.color), count)),
            }
        }
        out.sort_by_key(|k| (std::cmp::Reverse(k.2), k.0));
        out
    }

    pub fn read(glb: &[u8]) -> Result<Scene> {
        let (doc, buffers, images) = gltf::import_slice(glb).context("reading the model")?;
        let note = doc.as_json().asset.extras.as_ref().and_then(|x| serde_json::from_str::<serde_json::Value>(x.get()).ok()).and_then(|x| Some(x.get("note")?.as_str()?.to_owned()));
        let mut out = Scene { meshes: Vec::new(), images: images.into_iter().map(rgba).collect::<Result<_>>()?, low: Vec3::INFINITY, high: Vec3::NEG_INFINITY, note: note.unwrap_or_default() };
        let mut todo: Vec<(gltf::Node, Mat4)> = doc.scenes().flat_map(|s| s.nodes().map(|n| (n, Mat4::IDENTITY)).collect::<Vec<_>>()).collect();
        while let Some((node, before)) = todo.pop() {
            let at = before * Mat4::from_cols_array_2d(&node.transform().matrix());
            if let Some(mesh) = node.mesh() {
                // the bones of a skin are in their first pose, where they move nothing
                let at = if node.skin().is_some() { Mat4::IDENTITY } else { at };
                mesh.primitives().filter_map(|p| read_part(&p, &buffers, at)).for_each(|m| out.add(m));
            }
            todo.extend(node.children().map(|n| (n, at)));
        }
        anyhow::ensure!(!out.meshes.is_empty(), "this model has nothing to show");
        Ok(out)
    }

    fn add(&mut self, mut mesh: Mesh) {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for v in &mesh.vertices {
            let p = Vec3::from(v.position);
            if p.is_finite() {
                (low, high) = (low.min(p), high.max(p));
            }
        }
        if low.x > high.x {
            return;
        }
        mesh.middle = (low + high) / 2.0;
        (self.low, self.high) = (self.low.min(low), self.high.max(high));
        self.meshes.push(mesh);
    }
}

/// From the numbers for light in a model to the ones of a screen.
fn screen_color(color: [f32; 4]) -> u32 {
    color[..3].iter().fold(0, |all, c| {
        let c = if *c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        all << 8 | (c.clamp(0.0, 1.0) * 255.0).round() as u32
    })
}

fn rgba(data: gltf::image::Data) -> Result<Image> {
    use gltf::image::Format;
    let p = &data.pixels;
    let pixels = match data.format {
        Format::R8G8B8A8 => data.pixels,
        Format::R8G8B8 => p.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        Format::R8 => p.iter().flat_map(|c| [*c, *c, *c, 255]).collect(),
        Format::R8G8 => p.as_chunks::<2>().0.iter().flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        Format::R16G16B16A16 => p.as_chunks::<8>().0.iter().flat_map(|c| [c[1], c[3], c[5], c[7]]).collect(),
        Format::R16G16B16 => p.as_chunks::<6>().0.iter().flat_map(|c| [c[1], c[3], c[5], 255]).collect(),
        other => anyhow::bail!("a picture of the model has the unknown form {other:?}"),
    };
    Ok(Image { width: data.width, height: data.height, pixels })
}

fn read_part(p: &gltf::Primitive, buffers: &[gltf::buffer::Data], at: Mat4) -> Option<Mesh> {
    let shape = match p.mode() {
        Mode::Triangles => Shape::Triangles,
        Mode::Lines => Shape::Lines,
        Mode::Points => Shape::Points,
        _ => return None,
    };
    let reader = p.reader(|b| buffers.get(b.index()).map(|b| &b.0[..]));
    let positions: Vec<Vec3> = reader.read_positions()?.map(|x| at.transform_point3(x.into())).collect();
    let count = positions.len() as u32;
    let mut indices: Vec<u32> = match reader.read_indices() {
        Some(list) => list.into_u32().collect(),
        None => (0..count).collect(),
    };
    if indices.iter().any(|i| *i >= count) {
        return None;
    }
    if shape == Shape::Triangles {
        indices.truncate(indices.len() / 3 * 3);
    }
    let turn = Mat3::from_mat4(at).inverse().transpose();
    let normals: Vec<Vec3> = match reader.read_normals() {
        Some(list) => list.map(|n| (turn * Vec3::from(n)).normalize_or_zero()).collect(),
        None if shape == Shape::Triangles => smooth(&positions, &indices),
        None => Vec::new(),
    };
    let uvs: Vec<Vec2> = reader.read_tex_coords(0).map(|t| t.into_f32().map(Vec2::from).collect()).unwrap_or_default();
    let colors: Vec<[f32; 4]> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect()).unwrap_or_default();
    let vertices = positions
        .iter()
        .enumerate()
        .map(|(i, p)| Vertex {
            position: p.to_array(),
            normal: normals.get(i).copied().unwrap_or_default().to_array(),
            uv: uvs.get(i).copied().unwrap_or_default().to_array(),
            color: colors.get(i).copied().unwrap_or([1.0; 4]),
        })
        .collect();
    let m = p.material();
    let pbr = m.pbr_metallic_roughness();
    let cutoff = if m.alpha_mode() == AlphaMode::Mask { m.alpha_cutoff().unwrap_or(0.5) } else { 0.0 };
    Some(Mesh {
        shape,
        vertices,
        indices,
        color: pbr.base_color_factor(),
        image: pbr.base_color_texture().map(|t| t.texture().source().index()),
        cutoff,
        is_glass: m.alpha_mode() == AlphaMode::Blend,
        is_unlit: m.unlit() || shape != Shape::Triangles,
        middle: Vec3::ZERO,
        material: m.name().and_then(|n| n.strip_prefix("material_")).filter(|n| n.len() == 4).and_then(|n| u16::from_str_radix(n, 16).ok()),
    })
}

/// A direction for each corner, from the triangles around it.
fn smooth(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| positions[i as usize]);
        let n = (b - a).cross(c - a);
        t.iter().for_each(|i| out[*i as usize] += n);
    }
    out.iter().map(|n| n.normalize_or_zero()).collect()
}

/// The edges of triangles, each one time.
pub fn edges(indices: &[u32]) -> Vec<u32> {
    let mut all: Vec<[u32; 2]> = indices.as_chunks::<3>().0.iter().flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]).map(|[a, b]| [a.min(b), a.max(b)]).collect();
    all.sort_unstable();
    all.dedup();
    all.into_flattened()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_triangles_have_five_edges() {
        assert_eq!(edges(&[0, 1, 2, 2, 1, 3]), [0, 1, 0, 2, 1, 2, 1, 3, 2, 3]);
    }

    #[test]
    fn a_flat_triangle_looks_up() {
        let up = smooth(&[Vec3::ZERO, Vec3::Z, Vec3::X], &[0, 1, 2]);
        assert!(up.iter().all(|n| n.abs_diff_eq(Vec3::Y, 1e-6)));
    }

    #[test]
    fn a_legend_has_each_material_one_time() {
        let mesh = |material, color, triangles: usize| Mesh { shape: Shape::Triangles, vertices: Vec::new(), indices: vec![0; triangles * 3], color, image: None, cutoff: 0.0, is_glass: false, is_unlit: false, middle: Vec3::ZERO, material };
        let (red, grey) = ([1.0, 0.0, 0.0, 1.0], [0.2158605, 0.2158605, 0.2158605, 1.0]);
        let scene = Scene { meshes: vec![mesh(Some(1), red, 2), mesh(Some(0x74CE), grey, 4), mesh(Some(1), red, 1), mesh(None, red, 9)], images: Vec::new(), low: Vec3::ZERO, high: Vec3::ONE, note: String::new() };
        assert_eq!(scene.legend(), [(0x74CE, 0x808080, 4), (1, 0xff0000, 3)]);
    }

    #[test]
    fn what_is_no_model_is_an_error() {
        assert!(Scene::read(b"glTF").is_err() && Scene::read(b"").is_err());
    }
}
