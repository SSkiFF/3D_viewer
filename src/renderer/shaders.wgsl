struct U {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen: vec2<f32>,
    point_size: f32,
    round_pts: f32,
};

@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var<storage, read> pdata: array<u32>;

struct POut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_points(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> POut {
    let base = ii * 7u;
    let p = vec3<f32>(
        bitcast<f32>(pdata[base + 0u]),
        bitcast<f32>(pdata[base + 1u]),
        bitcast<f32>(pdata[base + 2u]));
    let c = vec3<f32>(
        bitcast<f32>(pdata[base + 3u]),
        bitcast<f32>(pdata[base + 4u]),
        bitcast<f32>(pdata[base + 5u]));

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0)
    );
    let q = corners[vi];

    var clip = u.view_proj * u.model * vec4<f32>(p, 1.0);
    let half_px = max(u.point_size, 1.0) * 0.5;
    clip.x = clip.x + q.x * half_px * 2.0 / max(u.screen.x, 1.0) * clip.w;
    clip.y = clip.y + q.y * half_px * 2.0 / max(u.screen.y, 1.0) * clip.w;

    var o: POut;
    o.pos = clip;
    o.color = c;
    o.uv = q;
    return o;
}

@fragment
fn fs_points(i: POut) -> @location(0) vec4<f32> {
    if (u.round_pts > 0.5) {
        if (dot(i.uv, i.uv) > 1.0) { discard; }
    }
    return vec4<f32>(i.color, 1.0);
}

struct LIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct LOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_lines(in: LIn, @builtin(vertex_index) vi: u32) -> LOut {
    var o: LOut;
    let p = select(in.a, in.b, vi == 1u);
    o.pos = u.view_proj * u.model * vec4<f32>(p, 1.0);
    o.color = in.color;
    return o;
}

@fragment
fn fs_lines(i: LOut) -> @location(0) vec4<f32> {
    return vec4<f32>(i.color, 1.0);
}