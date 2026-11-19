struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct LineVertex {
    @location(0) start: vec3<f32>,
    @location(1) end: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct TextVertex {
    @location(0) pos: vec2<f32>, // 2D позиция на экране
    @location(1) char_code: f32, // Код символа
    @location(2) color: vec3<f32>,
};

struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    screen_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;

// --- POINTS ---
@vertex
fn vs_points(input: VertexInput) -> @builtin(position) vec4<f32> {
    return uniforms.view_proj * uniforms.model * vec4<f32>(input.position, 1.0);
}

@fragment
fn fs_points(@location(0) color: vec3<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(color, 1.0);
}

// --- LINES ---
@vertex
fn vs_lines(@builtin(vertex_index) vertex_index: u32, input: LineVertex) -> @builtin(position) vec4<f32> {
    let t = f32(vertex_index % 2u); // 0.0 или 1.0 для начала и конца линии
    let pos = mix(input.start, input.end, t);
    return uniforms.view_proj * uniforms.model * vec4<f32>(pos, 1.0);
}

@fragment
fn fs_lines(@location(0) color: vec3<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(color, 1.0);
}

// --- TEXT (Упрощенный биллборд) ---
@vertex
fn vs_text(input: TextVertex) -> @builtin(position) vec4<f32> {
    // Простая проекция: преобразуем 3D точку в экранную 2D
    let world_pos = uniforms.model * vec4<f32>(input.pos.x, input.pos.y, 0.0, 1.0);
    let clip_pos = uniforms.view_proj * world_pos;
    return clip_pos;
}

@fragment
fn fs_text(@location(0) color: vec3<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(color, 1.0);
}