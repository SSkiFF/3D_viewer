use wgpu::*;
use wgpu::util::DeviceExt;
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::renderer::camera::Camera;
use glam::Vec3;
use std::sync::Arc;

const STRIDES: [usize; 3] = [16, 4, 1];
const CHUNK_POINTS: usize = 4_000_000;

pub struct RenderState {
    pub surface: Surface<'static>,
    pub device: Device,
    pub queue: Queue,
    pub config: SurfaceConfiguration,
    pub point_pipeline: RenderPipeline,
    pub line_pipeline: RenderPipeline,
    pub uniform_buffer: Buffer,
    pub uniform_bind_group: BindGroup,
    cloud_chunks: Vec<Vec<(Buffer, u32)>>,
    cloud_levels: Vec<usize>,
    detail_chunks: Vec<(Buffer, u32)>,
    selection_chunks: Vec<(Buffer, u32)>,
    wall_line: Option<(Buffer, u32)>,
    measure_line: Option<(Buffer, u32)>,
    pivot_line: Option<(Buffer, u32)>,
    pub last_shown: u64,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl RenderState {
    pub async fn new(window: Arc<winit::window::Window>) -> Self {
        let instance = Instance::new(InstanceDescriptor { backends: Backends::all(), ..Default::default() });
        let surface = instance.create_surface(window.clone()).unwrap();
        let adapter = instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        }).await.expect("adapter");
        let (device, queue) = adapter.request_device(&DeviceDescriptor {
            label: None, required_features: Features::empty(),
            required_limits: adapter.limits(),
            memory_hints: MemoryHints::MemoryUsage,
        }, None).await.expect("device");
        device.on_uncaptured_error(Box::new(|e| {
            let msg = format!("WGPU ERROR: {:?}\n", e);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("viewer_wgpu.log") {
                let _ = std::io::Write::write_all(&mut f, msg.as_bytes());
            }
        }));
        let caps = surface.get_capabilities(&adapter);
        let fmt = caps.formats.iter().find(|f| f.is_srgb()).copied().unwrap_or(caps.formats[0]);
        let present = if caps.present_modes.contains(&PresentMode::Fifo) { PresentMode::Fifo } else { caps.present_modes[0] };
        let max_dim = device.limits().max_texture_dimension_2d;
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT, format: fmt,
            width: window.inner_size().width.max(1).min(max_dim),
            height: window.inner_size().height.max(1).min(max_dim),
            present_mode: present, desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0], view_formats: vec![],
        };
        surface.configure(&device, &config);
        let egui_renderer = egui_wgpu::Renderer::new(&device, fmt, None, 1, false);
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("shader"), source: ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });
        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("uniform"), size: std::mem::size_of::<Uniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("bgl"), entries: &[BindGroupLayoutEntry {
                binding: 0, visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let uniform_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("bg"), layout: &bgl,
            entries: &[BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });
        let pl = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("pl"), bind_group_layouts: &[&bgl], push_constant_ranges: &[],
        });
        let point_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("points"), layout: Some(&pl),
            vertex: VertexState {
                module: &shader, entry_point: "vs_points", compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: std::mem::size_of::<Point>() as u64, step_mode: VertexStepMode::Vertex,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x3 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader, entry_point: "fs_points", compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None, multisample: MultisampleState::default(), multiview: None, cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("lines"), layout: Some(&pl),
            vertex: VertexState {
                module: &shader, entry_point: "vs_lines", compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64, step_mode: VertexStepMode::Instance,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 24, shader_location: 2, format: VertexFormat::Float32x3 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader, entry_point: "fs_lines", compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::LineList, ..Default::default() },
            depth_stencil: None, multisample: MultisampleState::default(), multiview: None, cache: None,
        });
        Self {
            surface, device, queue, config, point_pipeline, line_pipeline,
            uniform_buffer, uniform_bind_group,
            cloud_chunks: Vec::new(), cloud_levels: Vec::new(),
            detail_chunks: Vec::new(), selection_chunks: Vec::new(),
            wall_line: None, measure_line: None, pivot_line: None,
            last_shown: 0, egui_renderer,
        }
    }

    pub fn resize(&mut self, s: winit::dpi::PhysicalSize<u32>) {
        if s.width > 0 && s.height > 0 {
            let max_dim = self.device.limits().max_texture_dimension_2d;
            self.config.width = s.width.max(1).min(max_dim);
            self.config.height = s.height.max(1).min(max_dim);
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn make_buf(&self, pts: &[Point]) -> (Buffer, u32) {
        let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("chunk"), contents: bytemuck::cast_slice(pts), usage: wgpu::BufferUsages::VERTEX,
        });
        (b, pts.len() as u32)
    }

    fn build_chunks(&self, cloud: &PointCloud, lod: usize) -> Vec<(Buffer, u32)> {
        let s = STRIDES[lod.min(2)];
        let mut chunks = Vec::new();
        let mut tmp: Vec<Point> = Vec::with_capacity(CHUNK_POINTS.min(cloud.points.len()).max(1));
        for p in cloud.points.iter().step_by(s) {
            tmp.push(*p);
            if tmp.len() >= CHUNK_POINTS { chunks.push(self.make_buf(&tmp)); tmp.clear(); }
        }
        if !tmp.is_empty() { chunks.push(self.make_buf(&tmp)); }
        chunks
    }

    fn build_chunks_slice(&self, pts: &[Point]) -> Vec<(Buffer, u32)> {
        let mut chunks = Vec::new();
        let mut start = 0;
        while start < pts.len() {
            let end = (start + CHUNK_POINTS).min(pts.len());
            chunks.push(self.make_buf(&pts[start..end]));
            start = end;
        }
        chunks
    }

    pub fn add_cloud(&mut self, cloud: &PointCloud) {
        if cloud.points.is_empty() { return; }
        self.cloud_chunks.push(self.build_chunks(cloud, 0));
        self.cloud_levels.push(0);
    }

    pub fn remove_cloud(&mut self, i: usize) {
        if i < self.cloud_chunks.len() { self.cloud_chunks.remove(i); self.cloud_levels.remove(i); }
    }

    pub fn clear_clouds(&mut self) { self.cloud_chunks.clear(); self.cloud_levels.clear(); }

    pub fn ensure_lod(&mut self, clouds: &[PointCloud], lod: usize) {
        for i in 0..clouds.len().min(self.cloud_chunks.len()) {
            if self.cloud_levels[i] != lod {
                self.cloud_chunks[i] = self.build_chunks(&clouds[i], lod);
                self.cloud_levels[i] = lod;
            }
        }
    }

    pub fn replace_cloud(&mut self, i: usize, cloud: &PointCloud) {
        if i < self.cloud_chunks.len() {
            let lod = self.cloud_levels[i];
            self.cloud_chunks[i] = self.build_chunks(cloud, lod);
        }
    }

    /// Локальная детализация поверх всего облака (при зуме точки добавляются)
    pub fn update_detail(&mut self, pts: &[Point]) { self.detail_chunks = self.build_chunks_slice(pts); }
    pub fn clear_detail(&mut self) { self.detail_chunks.clear(); }

    pub fn update_selection(&mut self, pts: &[Point]) { self.selection_chunks = self.build_chunks_slice(pts); }

    fn lines_buf(&self, v: &[LineVertex]) -> Option<(Buffer, u32)> {
        if v.is_empty() { return None; }
        let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("lines"), contents: bytemuck::cast_slice(v), usage: wgpu::BufferUsages::VERTEX });
        Some((b, v.len() as u32))
    }

    pub fn update_walls(&mut self, walls: &[WallPolyline]) {
        let v: Vec<LineVertex> = walls.iter().map(|w| LineVertex { start: w.start.to_array(), end: w.end.to_array(), color: [1.0, 0.8, 0.0] }).collect();
        self.wall_line = self.lines_buf(&v);
    }

    pub fn update_measures(&mut self, segs: &[(Vec3, Vec3)]) {
        let v: Vec<LineVertex> = segs.iter().map(|(a, b)| LineVertex { start: a.to_array(), end: b.to_array(), color: [1.0, 0.0, 1.0] }).collect();
        self.measure_line = self.lines_buf(&v);
    }

    /// Пивот: сфера + цветные оси X/Y/Z в точке вращения
    pub fn update_pivot(&mut self, center: Vec3, radius: f32) {
        let mut v: Vec<LineVertex> = Vec::with_capacity(120);
        let seg = 32;
        let col = [0.2, 0.9, 1.0];
        for plane in 0..3 {
            for k in 0..seg {
                let a0 = (k as f32 / seg as f32) * std::f32::consts::TAU;
                let a1 = ((k + 1) as f32 / seg as f32) * std::f32::consts::TAU;
                let pt = |a: f32| -> Vec3 {
                    let (c, s) = (a.cos() * radius, a.sin() * radius);
                    match plane { 0 => center + Vec3::new(c, s, 0.0), 1 => center + Vec3::new(c, 0.0, s), _ => center + Vec3::new(0.0, c, s) }
                };
                v.push(LineVertex { start: pt(a0).to_array(), end: pt(a1).to_array(), color: col });
            }
        }
        let ax = radius * 2.5;
        v.push(LineVertex { start: center.to_array(), end: (center + Vec3::X * ax).to_array(), color: [1.0, 0.25, 0.25] });
        v.push(LineVertex { start: center.to_array(), end: (center + Vec3::Y * ax).to_array(), color: [0.25, 1.0, 0.25] });
        v.push(LineVertex { start: center.to_array(), end: (center + Vec3::Z * ax).to_array(), color: [0.3, 0.5, 1.0] });
        self.pivot_line = self.lines_buf(&v);
    }

        pub fn render(&mut self, camera: &Camera, textures_delta: egui::TexturesDelta, ppp: f32, paint_jobs: &[egui::ClippedPrimitive], visible: &[bool], show_walls: bool, win_w: u32, _win_h: u32) -> Result<(), wgpu::SurfaceError> {
        let output = self.surface.get_current_texture()?;
        let view = output.texture.create_view(&TextureViewDescriptor::default());
        let uniforms = Uniforms {
            view_proj: camera.build_view_projection_matrix().to_cols_array_2d(),
            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
            screen_size: [self.config.width as f32, self.config.height as f32],
            _pad: [0.0, 0.0],
        };
        self.queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        for (id, d) in &textures_delta.set { self.egui_renderer.update_texture(&self.device, &self.queue, *id, d); }
        let eff_ppp = ppp * (self.config.width as f32 / win_w.max(1) as f32);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: eff_ppp };
        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("enc") });
        let mut shown: u64 = 0;
        {
            let mut rp = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("3d"),
                color_attachments: &[Some(RenderPassColorAttachment { view: &view, resolve_target: None, ops: Operations { load: LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.10, b: 0.12, a: 1.0 }), store: StoreOp::Store } })],
                depth_stencil_attachment: None, occlusion_query_set: None, timestamp_writes: None,
            });
            rp.set_pipeline(&self.point_pipeline);
            rp.set_bind_group(0, &self.uniform_bind_group, &[]);
            for (i, chunks) in self.cloud_chunks.iter().enumerate() {
                if visible.get(i).copied().unwrap_or(true) {
                    for (b, c) in chunks { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..*c, 0..1); shown += *c as u64; }
                }
            }
            for (b, c) in &self.detail_chunks { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..*c, 0..1); shown += *c as u64; }
            for (b, c) in &self.selection_chunks { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..*c, 0..1); }
            rp.set_pipeline(&self.line_pipeline);
            if show_walls { if let Some((b, c)) = &self.wall_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); } }
            if let Some((b, c)) = &self.measure_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.pivot_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
        }
        self.last_shown = shown;
        if !paint_jobs.is_empty() {
            let _ = self.egui_renderer.update_buffers(&self.device, &self.queue, &mut encoder, paint_jobs, &sd);
            let mut ep = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(RenderPassColorAttachment { view: &view, resolve_target: None, ops: Operations { load: LoadOp::Load, store: StoreOp::Store } })],
                depth_stencil_attachment: None, occlusion_query_set: None, timestamp_writes: None,
            }).forget_lifetime();
            self.egui_renderer.render(&mut ep, paint_jobs, &sd);
        }
        for id in &textures_delta.free { self.egui_renderer.free_texture(id); }
        self.queue.submit(std::iter::once(encoder.finish()));
        output.present();
        Ok(())
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms { view_proj: [[f32; 4]; 4], model: [[f32; 4]; 4], screen_size: [f32; 2], _pad: [f32; 2] }

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex { start: [f32; 3], end: [f32; 3], color: [f32; 3] }