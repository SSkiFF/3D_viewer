struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
    point_size: f32,
    camera_distance: f32,
    round: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

// буфер0 = углы квада (vertex), буфер1 = точки (instance)
@vertex
fn vs_points(
    @location(0) corner: vec2<f32>,
    @location(1) position: vec3<f32>,
    @location(2) color: vec3<f32>,
) -> PointOut {
    var o: PointOut;
    let clip = u.view_proj * u.model * vec4<f32>(position, 1.0);
    if (clip.w <= 0.0) {
        o.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        o.color = color;
        o.uv = corner;
        return o;
    }
    // диаметр = point_size пикселей, смещение в NDC (screen-space)
    let half_ndc = vec2<f32>(u.point_size / max(u.screen_size.x, 1.0),
                             u.point_size / max(u.screen_size.y, 1.0));
    o.clip = vec4<f32>(clip.xy + corner * half_ndc * clip.w, clip.z, clip.w);
    o.color = color;
    o.uv = corner;
    return o;
}

@fragment
fn fs_points(in: PointOut) -> @location(0) vec4<f32> {
    if (u.round > 0.5) {
        if (dot(in.uv, in.uv) > 1.0) {
            discard;
        }
    }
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