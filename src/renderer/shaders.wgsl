struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct LineVertex {
    @location(0) start: vec3<f32>,
    @location(1) end: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

// --- ТОЧКИ ---
@vertex
fn vs_points(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = uniforms.view_proj * uniforms.model * vec4<f32>(input.position, 1.0);
    out.color = input.color;
    return out;
}

@fragment
fn fs_points(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}

// --- ЛИНИИ (стены) ---
@vertex
fn vs_lines(@builtin(vertex_index) vertex_index: u32, input: LineVertex) -> VertexOutput {
    var out: VertexOutput;
    let t = f32(vertex_index % 2u); // 0 = начало линии, 1 = конец
    let pos = mix(input.start, input.end, t);
    out.position = uniforms.view_proj * uniforms.model * vec4<f32>(pos, 1.0);
    out.color = input.color;
    return out;
}

@fragment
fn fs_lines(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}