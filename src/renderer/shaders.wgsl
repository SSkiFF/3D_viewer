struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
    point_size: f32,
    round: f32,
    gamma: f32,
    brightness: f32,
    _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct PointIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};
struct QuadIn { @location(2) quad: vec2<f32> };
struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_points(in: PointIn, q: QuadIn) -> PointOut {
    var o: PointOut;
    let clip = u.view_proj * u.model * vec4<f32>(in.position, 1.0);
    let half = u.point_size * 0.5;
    let off = q.quad * half * 2.0 / u.screen_size;
    o.clip = vec4<f32>(clip.xy + off * clip.w, clip.z, clip.w);
    o.color = in.color;
    o.uv = q.quad;
    return o;
}

@fragment
fn fs_points(in: PointOut) -> @location(0) vec4<f32> {
    if (u.round > 0.5 && dot(in.uv, in.uv) > 1.0) { discard; }
    var c = max(in.color * u.brightness, vec3<f32>(0.0));
    c = pow(c, vec3<f32>(u.gamma));
    return vec4<f32>(c, 1.0);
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