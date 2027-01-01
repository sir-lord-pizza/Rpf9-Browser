//! Our own 3D renderer. It draws with DirectX 12, Vulkan or Metal into a picture, because GPUI can not show a texture of another
//! graphics device yet.
use crate::scene::{Mesh, Scene, Shape, Vertex, edges};
use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use glam::camera::rh;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::sync::{Arc, OnceLock};
use wgpu::util::DeviceExt;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const BACKGROUND: wgpu::Color = wgpu::Color { r: 0.0065, g: 0.0056, b: 0.0103, a: 1.0 };
const GRID_LINES: i32 = 20;
const FIELD: f32 = std::f32::consts::FRAC_PI_4;
const MOST_SIDE: u32 = 4096;

/// Looks at a point from some distance, as if the model is in your hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    pub distance: f32,
    /// Around the model, and up or down, in radians.
    pub yaw: f32,
    pub pitch: f32,
    radius: f32,
}

impl Camera {
    pub fn new(scene: &Scene) -> Camera {
        let radius = scene.radius();
        let from = Vec3::new(1.0, 0.7, 1.2).normalize();
        Camera { target: scene.center(), distance: radius * 2.6, yaw: from.x.atan2(from.z), pitch: from.y.asin(), radius }
    }

    fn turn(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch)
    }

    fn eye(&self) -> Vec3 {
        self.target + self.turn() * Vec3::Z * self.distance
    }

    /// Turns one time around for the whole height of the picture, like the website.
    pub fn orbit(&mut self, x: f32, y: f32) {
        self.yaw -= x * TAU;
        self.pitch = (self.pitch + y * TAU).clamp(-1.55, 1.55);
    }

    /// Moves the model by a part of the height of the picture.
    pub fn pan(&mut self, x: f32, y: f32) {
        let step = 2.0 * self.distance * (FIELD / 2.0).tan();
        self.target += self.turn() * Vec3::new(-x, y, 0.0) * step;
    }

    /// By steps of the wheel, with the speed of the website.
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.95f32.powf(steps)).clamp(self.radius / 50.0, self.radius * 40.0);
    }

    fn matrix(&self, width: u32, height: u32) -> Mat4 {
        let near = (self.distance / 100.0).min(self.radius / 20.0);
        rh::proj::directx::perspective(FIELD, width as f32 / height as f32, near, self.distance + self.radius * 10.0) * rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub textures: bool,
    pub wireframe: bool,
    pub grid: bool,
    pub axes: bool,
}

impl Default for Looks {
    fn default() -> Looks {
        Looks { textures: true, wireframe: false, grid: true, axes: false }
    }
}

/// BGRA, 8 bits each, which is what GPUI draws.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The graphics card. All models share it.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    view_layout: wgpu::BindGroupLayout,
    look_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    blank: wgpu::TextureView,
    triangles: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    points: wgpu::RenderPipeline,
    pub name: String,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct View {
    matrix: [[f32; 4]; 4],
    textures: f32,
    empty: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Look {
    color: [f32; 4],
    cutoff: f32,
    unlit: f32,
    textured: f32,
    empty: f32,
}

struct Part {
    shape: Shape,
    is_glass: bool,
    middle: Vec3,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    look: wgpu::BindGroup,
    /// Its edges, made when they are needed.
    wires: OnceLock<(wgpu::Buffer, u32)>,
    source: Vec<u32>,
}

struct Target {
    width: u32,
    height: u32,
    smooth: wgpu::TextureView,
    picture: wgpu::Texture,
    depth: wgpu::TextureView,
    out: wgpu::Buffer,
    row: u32,
}

/// One model on the graphics card.
pub struct Renderer {
    gpu: Arc<Gpu>,
    parts: Vec<Part>,
    grid: Part,
    axes: Part,
    view: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    target: Option<Target>,
}

impl Gpu {
    /// The graphics card of this computer, which is only opened one time.
    pub fn get() -> Result<Arc<Gpu>> {
        static GPU: OnceLock<std::result::Result<Arc<Gpu>, String>> = OnceLock::new();
        GPU.get_or_init(|| Gpu::open().map(Arc::new).map_err(|e| format!("{e:#}"))).clone().map_err(anyhow::Error::msg)
    }

    fn open() -> Result<Gpu> {
        let instance = wgpu::Instance::default();
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options)).context("no graphics card was found that can draw 3D")?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() }))?;
        let info = adapter.get_info();
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform(0, both)] });
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let picture = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let entries = [
            uniform(0, both),
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: fragment, ty: picture, count: None },
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: fragment, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
        ];
        let look_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&view_layout), Some(&look_layout)], ..Default::default() });
        let pipeline = |topology, is_glass: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("corner"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4] })],
                },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(!is_glass), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("pixel"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: COLOR, blend: is_glass.then_some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::COLOR })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blank = upload(&device, &queue, 1, 1, &[255; 4]);
        Ok(Gpu {
            triangles: pipeline(wgpu::PrimitiveTopology::TriangleList, false),
            glass: pipeline(wgpu::PrimitiveTopology::TriangleList, true),
            lines: pipeline(wgpu::PrimitiveTopology::LineList, false),
            points: pipeline(wgpu::PrimitiveTopology::PointList, false),
            name: format!("{} ({:?})", info.name, info.backend),
            view_layout,
            look_layout,
            sampler,
            blank,
            device,
            queue,
        })
    }

    fn buffer(&self, contents: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
    }

    fn part(&self, mesh: &Mesh, images: &[Option<wgpu::TextureView>]) -> Part {
        let image = mesh.image.and_then(|i| images.get(i)?.as_ref());
        let look = Look { color: mesh.color, cutoff: mesh.cutoff, unlit: mesh.is_unlit as u32 as f32, textured: image.is_some() as u32 as f32, empty: 0.0 };
        let look = self.buffer(bytes_of(&look), wgpu::BufferUsages::UNIFORM);
        let entries = [
            wgpu::BindGroupEntry { binding: 0, resource: look.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(image.unwrap_or(&self.blank)) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ];
        Part {
            shape: mesh.shape,
            is_glass: mesh.is_glass,
            middle: mesh.middle,
            vertices: self.buffer(cast_slice(&mesh.vertices), wgpu::BufferUsages::VERTEX),
            indices: self.buffer(cast_slice(&mesh.indices), wgpu::BufferUsages::INDEX),
            count: mesh.indices.len() as u32,
            look: self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.look_layout, entries: &entries }),
            wires: OnceLock::new(),
            source: if mesh.shape == Shape::Triangles { mesh.indices.clone() } else { Vec::new() },
        }
    }

    fn target(&self, width: u32, height: u32) -> Target {
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = |format, sample_count, usage| self.device.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[], texture_binding_view_dimension: None });
        let draw = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        Target {
            width,
            height,
            smooth: texture(COLOR, SAMPLES, draw).create_view(&Default::default()),
            picture: texture(COLOR, 1, draw | wgpu::TextureUsages::COPY_SRC),
            depth: texture(DEPTH, SAMPLES, draw).create_view(&Default::default()),
            out: self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: row as u64 * height as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }),
            row,
        }
    }
}

/// Puts a picture on the graphics card, with smaller copies of itself for when it is far away.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, pixels: &[u8]) -> wgpu::TextureView {
    let levels = width.max(height).ilog2() + 1;
    let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let (mut w, mut h, mut level_pixels) = (width, height, std::borrow::Cow::Borrowed(pixels));
    for mip_level in 0..levels {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &level_pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        level_pixels = half(&level_pixels, w, h).into();
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    texture.create_view(&Default::default())
}

fn half(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let at = |x: u32, y: u32, c: usize| pixels[((y.min(height - 1) * width + x.min(width - 1)) * 4) as usize + c] as u32;
    (0..h).flat_map(|y| (0..w).flat_map(move |x| (0..4).map(move |c| ((at(x * 2, y * 2, c) + at(x * 2 + 1, y * 2, c) + at(x * 2, y * 2 + 1, c) + at(x * 2 + 1, y * 2 + 1, c)) / 4) as u8))).collect()
}

fn grid(scene: &Scene) -> Mesh {
    let (center, size) = (scene.center(), scene.radius() * 2.0);
    let mut vertices = Vec::new();
    for i in 0..=GRID_LINES {
        let at = (i as f32 / GRID_LINES as f32 * 2.0 - 1.0) * size;
        let shade = if i == GRID_LINES / 2 { [0.042, 0.033, 0.067, 1.0] } else { [0.023, 0.018, 0.036, 1.0] };
        for (x, z) in [(at, -size), (at, size), (-size, at), (size, at)] {
            vertices.push(Vertex { position: [center.x + x, scene.low.y, center.z + z], normal: [0.0; 3], uv: [0.0; 2], color: shade });
        }
    }
    lines(vertices, center)
}

fn lines(vertices: Vec<Vertex>, middle: Vec3) -> Mesh {
    let indices = (0..vertices.len() as u32).collect();
    Mesh { shape: Shape::Lines, vertices, indices, color: [1.0; 4], image: None, cutoff: 0.0, is_glass: false, is_unlit: true, middle, material: None }
}

/// The axes of the game, where Z is up: red is X, green is Y and blue is Z. The dark half is the negative direction.
fn axes(scene: &Scene) -> Mesh {
    let (center, size) = (scene.center(), scene.radius() * 2.0);
    let all = [(Vec3::X, [1.0, 0.074, 0.112]), (Vec3::NEG_Z, [0.112, 0.745, 0.144]), (Vec3::Y, [0.074, 0.266, 1.0])];
    let corner = |at: Vec3, color: [f32; 3], light: f32| Vertex { position: at.into(), normal: [0.0; 3], uv: [0.0; 2], color: [color[0] * light, color[1] * light, color[2] * light, 1.0] };
    let vertices = all.iter().flat_map(|(way, color)| [(size, 1.0), (-size, 0.2)].map(|(far, light)| [corner(center, *color, light), corner(center + *way * far, *color, light)])).flatten().collect();
    lines(vertices, center)
}

impl Renderer {
    pub fn new(gpu: Arc<Gpu>, scene: &Scene) -> Renderer {
        let most = gpu.device.limits().max_texture_dimension_2d;
        let images: Vec<_> = scene.images.iter().map(|i| (i.width > 0 && i.height > 0 && i.width.max(i.height) <= most).then(|| upload(&gpu.device, &gpu.queue, i.width, i.height, &i.pixels))).collect();
        let view = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: size_of::<View>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let view_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &gpu.view_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: view.as_entire_binding() }] });
        let parts = scene.meshes.iter().filter(|m| !m.indices.is_empty()).map(|m| gpu.part(m, &images)).collect();
        Renderer { parts, grid: gpu.part(&grid(scene), &[]), axes: gpu.part(&axes(scene), &[]), view, view_group, target: None, gpu }
    }

    /// Draws one picture. This waits for the graphics card, so do not use it on the thread of the window.
    pub fn draw(&mut self, camera: &Camera, looks: Looks, width: u32, height: u32) -> Result<Picture> {
        let (width, height) = (width.clamp(1, MOST_SIDE), height.clamp(1, MOST_SIDE));
        if self.target.as_ref().is_none_or(|t| (t.width, t.height) != (width, height)) {
            self.target = Some(self.gpu.target(width, height));
        }
        let (gpu, target) = (&self.gpu, self.target.as_ref().context("no picture to draw in")?);
        let view = View { matrix: camera.matrix(width, height).to_cols_array_2d(), textures: looks.textures as u32 as f32, empty: [0.0; 3] };
        gpu.queue.write_buffer(&self.view, 0, bytes_of(&view));
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let picture = target.picture.create_view(&Default::default());
        {
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target.smooth, depth_slice: None, resolve_target: Some(&picture), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(BACKGROUND), store: wgpu::StoreOp::Discard } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &target.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.view_group, &[]);
            if looks.grid {
                self.put(&mut pass, &self.grid, false);
            }
            if looks.axes {
                self.put(&mut pass, &self.axes, false);
            }
            let (mut glass, solid): (Vec<&Part>, Vec<&Part>) = self.parts.iter().partition(|p| p.is_glass && !looks.wireframe);
            solid.into_iter().for_each(|p| self.put(&mut pass, p, looks.wireframe));
            let eye = camera.eye();
            glass.sort_by(|a, b| b.middle.distance_squared(eye).total_cmp(&a.middle.distance_squared(eye)));
            glass.into_iter().for_each(|p| self.put(&mut pass, p, false));
        }
        commands.copy_texture_to_buffer(
            target.picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &target.out, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(target.row), rows_per_image: None } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([commands.finish()]);
        let (tell, done) = std::sync::mpsc::channel();
        target.out.slice(..).map_async(wgpu::MapMode::Read, move |r| drop(tell.send(r)));
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        done.recv()??;
        let pixels = {
            let all = target.out.slice(..).get_mapped_range()?;
            let mut pixels = Vec::with_capacity((width * height * 4) as usize);
            all.chunks(target.row as usize).for_each(|row| pixels.extend_from_slice(&row[..width as usize * 4]));
            pixels
        };
        target.out.unmap();
        Ok(Picture { width, height, pixels })
    }

    fn put(&self, pass: &mut wgpu::RenderPass, part: &Part, wireframe: bool) {
        pass.set_bind_group(1, &part.look, &[]);
        pass.set_vertex_buffer(0, part.vertices.slice(..));
        let (indices, count) = if wireframe && part.shape == Shape::Triangles {
            let (buffer, count) = part.wires.get_or_init(|| {
                let list = edges(&part.source);
                (self.gpu.buffer(cast_slice(&list), wgpu::BufferUsages::INDEX), list.len() as u32)
            });
            pass.set_pipeline(&self.gpu.lines);
            (buffer, *count)
        } else {
            pass.set_pipeline(match part.shape {
                Shape::Triangles if part.is_glass => &self.gpu.glass,
                Shape::Triangles => &self.gpu.triangles,
                Shape::Lines => &self.gpu.lines,
                Shape::Points => &self.gpu.points,
            });
            (&part.indices, part.count)
        };
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..count, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_copy_is_the_mean_of_four_pixels() {
        let pixels: Vec<u8> = [0u8, 100, 200, 100].iter().flat_map(|v| [*v, 0, 0, 255]).collect();
        assert_eq!(half(&pixels, 2, 2), [100, 0, 0, 255]);
        assert_eq!(half(&pixels, 4, 1).len(), 8);
    }

    #[test]
    fn ten_steps_of_the_wheel_go_as_far_as_on_the_website() {
        let mut camera = Camera { target: Vec3::ZERO, distance: 10.0, yaw: 0.0, pitch: 0.0, radius: 4.0 };
        (0..10).for_each(|_| camera.zoom(1.0));
        assert!((camera.distance - 5.987).abs() < 0.001);
        camera.zoom(-10.0);
        assert!((camera.distance - 10.0).abs() < 0.001);
    }

    #[test]
    fn a_triangle_is_in_the_middle_of_the_picture() {
        let Ok(gpu) = Gpu::get() else { return };
        let corner = |x: f32, y: f32| Vertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.0; 2], color: [1.0; 4] };
        let mesh = Mesh { shape: Shape::Triangles, vertices: vec![corner(-1.0, -1.0), corner(1.0, -1.0), corner(0.0, 1.0)], indices: vec![0, 1, 2], color: [1.0, 0.0, 0.0, 1.0], image: None, cutoff: 0.0, is_glass: false, is_unlit: true, middle: Vec3::ZERO, material: None };
        let scene = Scene { meshes: vec![mesh], images: Vec::new(), low: Vec3::new(-1.0, -1.0, 0.0), high: Vec3::new(1.0, 1.0, 0.0), note: String::new() };
        let mut renderer = Renderer::new(gpu, &scene);
        let looks = Looks { textures: true, wireframe: false, grid: false, axes: false };
        let p = renderer.draw(&Camera::new(&scene), looks, 101, 77).unwrap();
        let at = |x: u32, y: u32| &p.pixels[((y * 101 + x) * 4) as usize..][..3];
        assert_eq!((p.pixels.len(), at(50, 38), at(0, 0)[2] < 40), (101 * 77 * 4, &[0, 0, 255][..], true));
    }

    #[test]
    fn the_blue_axis_goes_up() {
        let scene = Scene { meshes: Vec::new(), images: Vec::new(), low: Vec3::splat(-1.0), high: Vec3::ONE, note: String::new() };
        let mesh = axes(&scene);
        let end = |i: usize| (Vec3::from(mesh.vertices[i].position).normalize().round(), mesh.vertices[i].color);
        let (x, y, z) = (end(1), end(5), end(9));
        assert_eq!((x.0, y.0, z.0), (Vec3::X, Vec3::NEG_Z, Vec3::Y));
        assert!(x.1[0] > 0.9 && y.1[1] > 0.7 && z.1[2] > 0.9 && end(11).1[2] < 0.3);
    }
}
