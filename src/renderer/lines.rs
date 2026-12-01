use wgpu::util::DeviceExt;
use glam::Vec3;

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineVertex {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 3],
}

/// Набор линий в GPU. Один instance = один отрезок (2 вершины).
pub struct LineSet {
    buffer: Option<wgpu::Buffer>,
    count: u32,
}

impl LineSet {
    pub fn new() -> Self { Self { buffer: None, count: 0 } }

    pub fn set(&mut self, device: &wgpu::Device, verts: &[LineVertex]) {
        if verts.is_empty() { self.clear(); return; }
        let b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lines"),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        self.buffer = Some(b);
        self.count = verts.len() as u32;
    }

    pub fn clear(&mut self) { self.buffer = None; self.count = 0; }

    pub fn draw<'a>(&'a self, rp: &mut wgpu::RenderPass<'a>) {
        if self.count == 0 { return; }
        if let Some(b) = &self.buffer {
            rp.set_vertex_buffer(0, b.slice(..));
            rp.draw(0..2, 0..self.count);
        }
    }
}

pub fn seg(a: Vec3, b: Vec3, color: [f32; 3]) -> LineVertex {
    LineVertex { start: a.to_array(), end: b.to_array(), color }
}

/// Прямоугольник по диагонали a-b (в плане XY), 4 отрезка.
pub fn rect(a: Vec3, b: Vec3, color: [f32; 3]) -> Vec<LineVertex> {
    let z = a.z.min(b.z);
    let p = [
        Vec3::new(a.x, a.y, z),
        Vec3::new(b.x, a.y, z),
        Vec3::new(b.x, b.y, z),
        Vec3::new(a.x, b.y, z),
    ];
    let mut v = Vec::with_capacity(4);
    for i in 0..4 { v.push(seg(p[i], p[(i + 1) % 4], color)); }
    v
}

/// Ломаная по точкам. closed = добавить замыкающий отрезок.
pub fn polyline(pts: &[Vec3], color: [f32; 3], closed: bool) -> Vec<LineVertex> {
    if pts.len() < 2 { return Vec::new(); }
    let mut v = Vec::with_capacity(pts.len());
    for i in 0..pts.len() - 1 { v.push(seg(pts[i], pts[i + 1], color)); }
    if closed && pts.len() >= 3 { v.push(seg(pts[pts.len() - 1], pts[0], color)); }
    v
}