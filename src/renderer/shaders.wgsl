struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
    point_size: f32,
    camera_distance: f32,
    point_shape: f32,   // 0 точки, 1 квадраты, 2 сферы
    hcut: f32,          // 0 = выкл, иначе порог Z
    hcut_below: f32,    // 1 = скрыть ВЫШЕ порога, 0 = скрыть НИЖЕ
    _pad: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_points(
    @location(0) corner: vec2<f32>,
    @location(1) position: vec3<f32>,
    @location(2) color: vec3<f32>,
) -> PointOut {
    var o: PointOut;
    // Сечение по высоте
    if (u.hcut > 0.0) {
        if ((u.hcut_below > 0.5 && position.z > u.hcut) ||
            (u.hcut_below < 0.5 && position.z < u.hcut)) {
            o.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
            o.color = color; o.uv = vec2<f32>(2.0, 2.0);
            return o;
        }
    }
    let clip = u.view_proj * u.model * vec4<f32>(position, 1.0);
    if (clip.w <= 0.0) {
        o.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        o.color = color; o.uv = vec2<f32>(2.0, 2.0);
        return o;
    }
    let half_ndc = vec2<f32>(u.point_size / max(u.screen_size.x, 1.0),
                             u.point_size / max(u.screen_size.y, 1.0));
    o.clip = vec4<f32>(clip.xy + corner * half_ndc * clip.w, clip.z, clip.w);
    o.color = color;
    o.uv = corner;
    return o;
}

@fragment
fn fs_points(in: PointOut) -> @location(0) vec4<f32> {
    let shape = u.point_shape;
    if (shape < 0.5) {
        if (dot(in.uv, in.uv) > 0.25) { discard; }
        return vec4<f32>(in.color, 1.0);
    }
    if (shape < 1.5) {
        return vec4<f32>(in.color, 1.0);
    }
    let r2 = dot(in.uv, in.uv);
    if (r2 > 1.0) { discard; }
    let nz = sqrt(max(0.0, 1.0 - r2));
    let n = normalize(vec3<f32>(in.uv.x, in.uv.y, nz));
    let l = normalize(vec3<f32>(-0.45, -0.6, 0.66));
    let v = vec3<f32>(0.0, 0.0, 1.0);
    let diff = max(dot(n, l), 0.0);
    let h = normalize(l + v);
    let spec = pow(max(dot(n, h), 0.0), 28.0);
    let shade = 0.38 + diff * 0.72;
    let c = in.color * shade + vec3<f32>(spec * 0.55);
    let edge = smoothstep(1.0, 0.82, sqrt(r2));
    return vec4<f32>(min(c, vec3<f32>(1.0)), edge);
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
    if (u.hcut > 0.0) {
        if ((u.hcut_below > 0.5 && p.z > u.hcut) ||
            (u.hcut_below < 0.5 && p.z < u.hcut)) {
            o.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
            o.color = in.color;
            return o;
        }
    }
    o.clip = u.view_proj * u.model * vec4<f32>(p, 1.0);
    o.color = in.color;
    return o;
}

@fragment
fn fs_lines(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
struct MeshIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) normal: vec3<f32>,
};

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) normal: vec3<f32>,
};

@vertex
fn vs_mesh(in: MeshIn) -> MeshOut {
    var o: MeshOut;
    let wp = u.model * vec4<f32>(in.position, 1.0);
    o.world = wp.xyz;
    o.color = in.color;
    o.normal = normalize((u.model * vec4<f32>(in.normal, 0.0)).xyz);
    o.clip = u.view_proj * wp;
    return o;
}

@fragment
fn fs_mesh(in: MeshOut) -> @location(0) vec4<f32> {
    // Направленный свет по нормали грани: ключевой + контровой.
    let n = normalize(in.normal);
    let light1 = normalize(vec3<f32>(0.45, 0.35, 0.82));
    let light2 = normalize(vec3<f32>(-0.5, -0.4, -0.3));
    let ambient = 0.22;
    let base = ambient
        + max(dot(n, light1), 0.0) * 0.75
        + max(dot(n, light2), 0.0) * 0.25;
    let shade = clamp(base, 0.18, 1.15);
    return vec4<f32>(in.color * shade, 1.0);
}
