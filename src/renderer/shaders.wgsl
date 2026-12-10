struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
    point_size: f32,
    camera_distance: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct PointIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @builtin(point_size) point_size: f32,
};

@vertex
fn vs_points(in: PointIn) -> PointOut {
    var o: PointOut;
    o.clip = u.view_proj * u.model * vec4<f32>(in.position, 1.0);
    o.color = in.color;
    o.point_size = u.point_size;
    return o;
}

@fragment
fn fs_points(in: PointOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}

struct LineIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_lines(in: LineIn, @builtin(vertex_index) vi: u32) -> LineOut {
    var o: LineOut;
    let p = select(in.a, in.b, vi == 1u);
    o.clip = u.view_proj * u.model * vec4<f32>(p, 1.0);
    o.color = in.color;
    return o;
}

@fragment
fn fs_lines(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
// Instanced quads для DX12 (где point_size не поддерживается)
struct QuadIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) offset: vec2<f32>,
};

struct QuadOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_point_quad(in: QuadIn) -> QuadOut {
    var o: QuadOut;
    let size = u.point_size * 0.5;
    let pos = in.position + vec3<f32>(in.offset * size, 0.0);
    o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    o.color = in.color;
    return o;
}

@fragment
fn fs_point_quad(in: QuadOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}