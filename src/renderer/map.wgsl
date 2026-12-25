// Подложка карты: текстурированный квад в 3D-проходе (под облаком точек).

struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
    point_size: f32,
    camera_distance: f32,
    point_shape: f32,
    hcut: f32,
    hcut_below: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@group(1) @binding(0) var tile_tex: texture_2d<f32>;
@group(1) @binding(1) var tile_sampler: sampler;

struct MapOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
};

@vertex
fn vs_map(@location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) alpha: f32) -> MapOut {
    var o: MapOut;
    o.clip = u.view_proj * vec4<f32>(pos, 1.0);
    o.uv = uv;
    o.alpha = alpha;
    return o;
}

@fragment
fn fs_map(in: MapOut) -> @location(0) vec4<f32> {
    // Прозрачность тайла (альфа PNG НСПД) умножается на прозрачность слоя.
    var c = textureSample(tile_tex, tile_sampler, in.uv);
    c.a = c.a * in.alpha;
    return c;
}
