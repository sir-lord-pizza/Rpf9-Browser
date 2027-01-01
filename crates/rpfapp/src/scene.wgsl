struct View {
    matrix: mat4x4<f32>,
    // 1 when textures are on
    textures: f32,
};

struct Look {
    color: vec4<f32>,
    cutoff: f32,
    unlit: f32,
    textured: f32,
};

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<uniform> look: Look;
@group(1) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(2) var smooth_sampler: sampler;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

@vertex
fn corner(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) uv: vec2<f32>, @location(3) color: vec4<f32>) -> Out {
    return Out(view.matrix * vec4(position, 1.0), normal, uv, color);
}

@fragment
fn pixel(in: Out, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var color = look.color * in.color;
    let found = textureSample(picture, smooth_sampler, in.uv);
    if look.textured * view.textures > 0.5 {
        color *= found;
    }
    if color.a < look.cutoff {
        discard;
    }
    if look.unlit > 0.5 || dot(in.normal, in.normal) < 0.01 {
        return color;
    }
    var n = normalize(in.normal);
    if !is_front {
        n = -n;
    }
    let sky = mix(vec3(0.16, 0.14, 0.21), vec3(1.0), n.y * 0.5 + 0.5) * 0.5;
    let sun = max(dot(n, normalize(vec3(1.0, 2.0, 1.5))), 0.0) * 0.7;
    let fill = max(dot(n, normalize(vec3(-1.5, 1.0, -1.0))), 0.0) * vec3(0.72, 0.78, 1.0) * 0.25;
    return vec4(color.rgb * (sky + sun + fill), color.a);
}
