use wgpu::*;
use wgpu::util::DeviceExt;
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::renderer::camera::Camera;
use crate::app::SelectState;
use glam::{Mat4, Vec3, Vec4};
use rayon::prelude::*;
use std::sync::Arc;

const GRID: usize = 24;
const UPLOAD_CELLS_PER_FRAME: usize = 10;

pub struct TilePlan { cells: Vec<Vec<u32>> }

pub fn plan_tiles(points: &[Point], min: Vec3, max: Vec3) -> TilePlan {
    let nx = GRID;
    let ncell = nx * nx;
    let extent = (max.x - min.x).max(max.y - min.y).max(1.0);
    let cell = extent / nx as f32;
    let idx = |p: &Point| -> usize {
        let ix = (((p.position[0] - min.x) / cell).floor() as usize).min(nx - 1);
        let iy = (((p.position[1] - min.y) / cell).floor() as usize).min(nx - 1);
        iy * nx + ix
    };
    let chunk = (points.len() / 16).max(1);
    let parts: Vec<Vec<Vec<u32>>> = points.par_chunks(chunk).enumerate().map(|(ci, ch)| {
        let mut v: Vec<Vec<u32>> = (0..ncell).map(|_| Vec::new()).collect();
        let base = (ci * chunk) as u32;
        for (k, p) in ch.iter().enumerate() { v[idx(p)].push(base + k as u32); }
        v
    }).collect();
    let mut cells: Vec<Vec<u32>> = (0..ncell).map(|_| Vec::new()).collect();
    for part in parts {
        for (i, mut v) in part.into_iter().enumerate() { cells[i].append(&mut v); }
    }
    let mut rng = fastrand::Rng::with_seed(0xC0FFEE);
    for c in cells.iter_mut() { rng.shuffle(c); }
    TilePlan { cells }
}

struct Tile { min: Vec3, max: Vec3, buffer: Buffer, count: u32, bg: BindGroup }

fn frustum(m: &Mat4) -> [Vec4; 6] {
    let row = |i: usize| Vec4::new(m.col(0)[i], m.col(1)[i], m.col(2)[i], m.col(3)[i]);
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let mut p = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
    for pl in p.iter_mut() {
        let l = pl.truncate().length();
        if l > 0.0 { *pl /= l; }
    }
    p
}

fn aabb_visible(pl: &[Vec4; 6], mn: Vec3, mx: Vec3) -> bool {
    for p in pl {
        let vx = if p.x >= 0.0 { mx.x } else { mn.x };
        let vy = if p.y >= 0.0 { mx.y } else { mn.y };
        let vz = if p.z >= 0.0 { mx.z } else { mn.z };
        if p.x * vx + p.y * vy + p.z * vz + p.w < 0.0 { return false; }
    }
    true
}

fn seg(a: Vec3, b: Vec3, color: [f32; 3]) -> LineVertex {
    LineVertex { start: a.to_array(), end: b.to_array(), color }
}

fn rect_verts(a: Vec3, b: Vec3, color: [f32; 3]) -> Vec<LineVertex> {
    let z = a.z.min(b.z);
    let p = [
        Vec3::new(a.x, a.y, z), Vec3::new(b.x, a.y, z),
        Vec3::new(b.x, b.y, z), Vec3::new(a.x, b.y, z),
    ];
    let mut v = Vec::with_capacity(4);
    for i in 0..4 { v.push(seg(p[i], p[(i + 1) % 4], color)); }
    v
}

fn poly_verts(pts: &[Vec3], color: [f32; 3]) -> Vec<LineVertex> {
    let mut v = Vec::new();
    for i in 0..pts.len().saturating_sub(1) { v.push(seg(pts[i], pts[i + 1], color)); }
    v
}

fn box_verts(mn: Vec3, mx: Vec3, color: [f32; 3]) -> Vec<LineVertex> {
    let c = [
        Vec3::new(mn.x, mn.y, mn.z), Vec3::new(mx.x, mn.y, mn.z),
        Vec3::new(mx.x, mx.y, mn.z), Vec3::new(mn.x, mx.y, mn.z),
        Vec3::new(mn.x, mn.y, mx.z), Vec3::new(mx.x, mn.y, mx.z),
        Vec3::new(mx.x, mx.y, mx.z), Vec3::new(mn.x, mx.y, mx.z),
    ];
    let e = [(0,1),(1,2),(2,3),(3,0),(4,5),(5,6),(6,7),(7,4),(0,4),(1,5),(2,6),(3,7)];
    e.iter().map(|&(a, b)| seg(c[a], c[b], color)).collect()
}

fn target_verts(p: Vec3, s: f32, color: [f32; 3]) -> Vec<LineVertex> {
    let mut v = Vec::with_capacity(27);
    v.push(seg(p - Vec3::X * s, p + Vec3::X * s, color));
    v.push(seg(p - Vec3::Y * s, p + Vec3::Y * s, color));
    v.push(seg(p - Vec3::Z * s, p + Vec3::Z * s, color));
    let n = 24;
    for k in 0..n {
        let a0 = (k as f32 / n as f32) * std::f32::consts::TAU;
        let a1 = ((k + 1) as f32 / n as f32) * std::f32::consts::TAU;
        v.push(seg(
            p + Vec3::new(a0.cos() * s * 0.6, a0.sin() * s * 0.6, 0.0),
            p + Vec3::new(a1.cos() * s * 0.6, a1.sin() * s * 0.6, 0.0), color));
    }
    v
}

pub struct RenderState {
    pub surface: Surface<'static>,
    pub device: Device,
    pub queue: Queue,
    pub config: SurfaceConfiguration,
    pub hardware: bool,
    point_pipeline: RenderPipeline,
    line_pipeline: RenderPipeline,
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    storage_bgl: BindGroupLayout,
    tiles: Vec<Vec<Tile>>,
    plans: Vec<Option<TilePlan>>,
    cursors: Vec<usize>,
    budget: f32,
    point_size: f32,
    round_points: bool,
    selection_chunks: Vec<(Buffer, u32, BindGroup)>,
    wall_line: Option<(Buffer, u32)>,
    measure_line: Option<(Buffer, u32)>,
    section_line: Option<(Buffer, u32)>,
    section_preview_line: Option<(Buffer, u32)>,
    select_line: Option<(Buffer, u32)>,
    select_preview_line: Option<(Buffer, u32)>,
    marker_line: Option<(Buffer, u32)>,
    snap_line: Option<(Buffer, u32)>,
    overlay_line: Option<(Buffer, u32)>,
    pivot_line: Option<(Buffer, u32)>,
    pivot_key: (u64, u32),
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
        let info = adapter.get_info();
        let hardware = matches!(info.device_type, DeviceType::DiscreteGpu | DeviceType::IntegratedGpu);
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
        let ws = window.inner_size();
        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT, format: fmt,
            width: ws.width.max(1).min(max_dim),
            height: ws.height.max(1).min(max_dim),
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
                binding: 0, visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let storage_bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("storage_bgl"), entries: &[BindGroupLayoutEntry {
                binding: 0, visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer { ty: BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let uniform_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("bg"), layout: &bgl,
            entries: &[BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });
        let pl_points = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("pl_points"), bind_group_layouts: &[&bgl, &storage_bgl], push_constant_ranges: &[],
        });
        let pl_lines = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("pl_lines"), bind_group_layouts: &[&bgl], push_constant_ranges: &[],
        });
        let point_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("points"), layout: Some(&pl_points),
            vertex: VertexState {
                module: &shader, entry_point: "vs_points",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader, entry_point: "fs_points",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None, multisample: MultisampleState::default(), multiview: None, cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("lines"), layout: Some(&pl_lines),
            vertex: VertexState {
                module: &shader, entry_point: "vs_lines",
                compilation_options: PipelineCompilationOptions::default(),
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
                module: &shader, entry_point: "fs_lines",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::LineList, ..Default::default() },
            depth_stencil: None, multisample: MultisampleState::default(), multiview: None, cache: None,
        });
        Self {
            surface, device, queue, config, hardware,
            point_pipeline, line_pipeline,
            uniform_buffer, uniform_bind_group, storage_bgl,
            tiles: Vec::new(), plans: Vec::new(), cursors: Vec::new(),
            budget: 6_000_000.0, point_size: 1.0, round_points: false,
            selection_chunks: Vec::new(),
            wall_line: None, measure_line: None,
            section_line: None, section_preview_line: None,
            select_line: None, select_preview_line: None,
            marker_line: None, snap_line: None,
            overlay_line: None, pivot_line: None, pivot_key: (u64::MAX, 0),
            last_shown: 0, egui_renderer,
        }
    }

    pub fn set_budget(&mut self, b: f32) { self.budget = b.clamp(4_000_000.0, 500_000_000.0); }

    pub fn set_point_style(&mut self, size: f32, round: bool) {
        self.point_size = size.clamp(1.0, 12.0);
        self.round_points = round;
    }

    pub fn resize(&mut self, s: winit::dpi::PhysicalSize<u32>) {
        if s.width > 0 && s.height > 0 {
            let max_dim = self.device.limits().max_texture_dimension_2d;
            self.config.width = s.width.max(1).min(max_dim);
            self.config.height = s.height.max(1).min(max_dim);
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn point_bg(&self, buf: &Buffer) -> BindGroup {
        self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("pt_bg"), layout: &self.storage_bgl,
            entries: &[BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }],
        })
    }

    pub fn add_cloud(&mut self, plan: TilePlan) {
        self.tiles.push(Vec::new());
        self.plans.push(Some(plan));
        self.cursors.push(0);
    }

    pub fn replace_cloud(&mut self, i: usize, plan: TilePlan) {
        if i < self.tiles.len() { self.tiles[i].clear(); self.plans[i] = Some(plan); self.cursors[i] = 0; }
    }

    pub fn remove_cloud(&mut self, i: usize) {
        if i < self.tiles.len() { self.tiles.remove(i); self.plans.remove(i); self.cursors.remove(i); }
    }

    pub fn pending(&self) -> usize {
        self.plans.iter().enumerate()
            .map(|(i, p)| p.as_ref().map(|pl| pl.cells.len().saturating_sub(self.cursors[i])).unwrap_or(0))
            .sum()
    }

    pub fn tick_uploads(&mut self, clouds: &[PointCloud]) {
        let mut done = 0;
        for ci in 0..clouds.len().min(self.plans.len()) {
            let Some(plan) = self.plans[ci].take() else { continue };
            let pts = &clouds[ci].points;
            while self.cursors[ci] < plan.cells.len() && done < UPLOAD_CELLS_PER_FRAME {
                let k = self.cursors[ci];
                self.cursors[ci] += 1;
                done += 1;
                let idxs = &plan.cells[k];
                if idxs.is_empty() { continue; }
                let mut buf: Vec<Point> = Vec::with_capacity(idxs.len());
                let mut mn = Vec3::splat(f32::MAX);
                let mut mx = Vec3::splat(f32::MIN);
                for &i in idxs {
                    if let Some(p) = pts.get(i as usize) {
                        let v = Vec3::from(p.position);
                        mn = mn.min(v); mx = mx.max(v);
                        buf.push(*p);
                    }
                }
                if buf.is_empty() { continue; }
                let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile"), contents: bytemuck::cast_slice(&buf),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
                });
                let bg = self.point_bg(&b);
                let count = buf.len() as u32;
                self.tiles[ci].push(Tile { min: mn, max: mx, buffer: b, count, bg });
            }
            self.plans[ci] = Some(plan);
        }
    }

    pub fn update_selection(&mut self, pts: &[Point]) {
        const CH: usize = 4_000_000;
        let mut v = Vec::new();
        let mut s = 0;
        while s < pts.len() {
            let e = (s + CH).min(pts.len());
            let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sel"), contents: bytemuck::cast_slice(&pts[s..e]),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            });
            let bg = self.point_bg(&b);
            v.push((b, (e - s) as u32, bg));
            s = e;
        }
        self.selection_chunks = v;
    }

    fn lines_buf(&self, v: &[LineVertex]) -> Option<(Buffer, u32)> {
        if v.is_empty() { return None; }
        let b = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lines"), contents: bytemuck::cast_slice(v), usage: wgpu::BufferUsages::VERTEX,
        });
        Some((b, v.len() as u32))
    }

    pub fn update_walls(&mut self, walls: &[WallPolyline]) {
        let v: Vec<LineVertex> = walls.iter().map(|w| seg(w.start, w.end, [1.0, 0.8, 0.0])).collect();
        self.wall_line = self.lines_buf(&v);
    }

    pub fn update_measures(&mut self, segs: &[(Vec3, Vec3)]) {
        let v: Vec<LineVertex> = segs.iter().map(|(a, b)| seg(*a, *b, [1.0, 0.0, 1.0])).collect();
        self.measure_line = self.lines_buf(&v);
    }

    pub fn update_section(&mut self, corners: Option<[Vec3; 4]>) {
        let v = match corners {
            Some(c) => {
                let col = [0.2, 1.0, 0.4];
                let mut t = Vec::with_capacity(4);
                for i in 0..4 { t.push(seg(c[i], c[(i + 1) % 4], col)); }
                t
            }
            None => Vec::new(),
        };
        self.section_line = self.lines_buf(&v);
    }

    pub fn update_section_preview(&mut self, line: Option<(Vec3, Vec3)>) {
        match line {
            Some((a, b)) => { self.section_preview_line = self.lines_buf(&[seg(a, b, [1.0, 0.55, 0.0])]); }
            None => self.section_preview_line = None,
        }
    }

    pub fn update_select_line(&mut self, state: &SelectState) {
        let col = [0.0, 1.0, 1.0];
        let v = match state {
            SelectState::Frame { a, b } => rect_verts(*a, *b, col),
            SelectState::Drawing(pts) | SelectState::Closed(pts) => poly_verts(pts, col),
            SelectState::None => Vec::new(),
        };
        self.select_line = self.lines_buf(&v);
    }

    pub fn update_select_preview(&mut self, line: Option<(Vec3, Vec3)>, rect_mode: bool) {
        match line {
            Some((a, b)) => {
                let col = [0.4, 1.0, 1.0];
                let v = if rect_mode { rect_verts(a, b, col) } else { vec![seg(a, b, col)] };
                self.select_preview_line = self.lines_buf(&v);
            }
            None => self.select_preview_line = None,
        }
    }

    pub fn update_markers(&mut self, pts: &[Vec3], size: f32) {
        let mut v = Vec::new();
        for &p in pts { v.extend(target_verts(p, size, [1.0, 0.9, 0.2])); }
        self.marker_line = self.lines_buf(&v);
    }

    pub fn update_snap(&mut self, p: Option<Vec3>, size: f32) {
        match p {
            Some(p) => { self.snap_line = self.lines_buf(&target_verts(p, size * 1.25, [1.0, 1.0, 1.0])); }
            None => self.snap_line = None,
        }
    }

    /// Габариты активного облака + сетка тайлов
    pub fn update_overlay(&mut self, bounds: Option<(Vec3, Vec3)>, grid: bool) {
        let mut v = Vec::new();
        if let Some((mn, mx)) = bounds {
            v.extend(box_verts(mn, mx, [0.2, 0.8, 1.0]));
            if grid {
                let col = [0.32, 0.34, 0.40];
                let n = GRID as f32;
                for i in 0..=GRID {
                    let t = i as f32 / n;
                    let x = mn.x + (mx.x - mn.x) * t;
                    let y = mn.y + (mx.y - mn.y) * t;
                    v.push(seg(Vec3::new(x, mn.y, mn.z), Vec3::new(x, mx.y, mn.z), col));
                    v.push(seg(Vec3::new(mn.x, y, mn.z), Vec3::new(mx.x, y, mn.z), col));
                }
            }
        }
        self.overlay_line = self.lines_buf(&v);
    }

    pub fn render(
        &mut self, camera: &Camera, textures_delta: egui::TexturesDelta, ppp: f32,
        paint_jobs: &[egui::ClippedPrimitive], visible: &[bool], show_walls: bool,
        win_w: u32, _win_h: u32,
    ) -> Result<(), wgpu::SurfaceError> {
        let output = self.surface.get_current_texture()?;
        let view = output.texture.create_view(&TextureViewDescriptor::default());
        let vp = camera.build_view_projection_matrix();
        let uniforms = Uniforms {
            view_proj: vp.to_cols_array_2d(),
            model: Mat4::IDENTITY.to_cols_array_2d(),
            screen: [self.config.width as f32, self.config.height as f32],
            point_size: self.point_size * ppp.max(0.5),
            round_pts: if self.round_points { 1.0 } else { 0.0 },
        };
        self.queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        for (id, d) in &textures_delta.set { self.egui_renderer.update_texture(&self.device, &self.queue, *id, d); }
        let eff_ppp = ppp * (self.config.width as f32 / win_w.max(1) as f32);
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height], pixels_per_point: eff_ppp,
        };

        // гизмо оси вращения
        let gs = (camera.distance * 0.03).clamp(0.05, 6.0);
        let key = ((camera.target.x.to_bits() as u64) ^ (camera.target.y.to_bits() as u64).rotate_left(21)
            ^ (camera.target.z.to_bits() as u64).rotate_left(42), (gs * 50.0) as u32);
        if key != self.pivot_key {
            let t = camera.target;
            let mut v = Vec::new();
            v.push(seg(t, t + Vec3::X * gs, [1.0, 0.25, 0.25]));
            v.push(seg(t, t + Vec3::Y * gs, [0.25, 1.0, 0.25]));
            v.push(seg(t, t + Vec3::Z * gs, [0.35, 0.55, 1.0]));
            let n = 28;
            for k in 0..n {
                let a0 = (k as f32 / n as f32) * std::f32::consts::TAU;
                let a1 = ((k + 1) as f32 / n as f32) * std::f32::consts::TAU;
                v.push(seg(
                    t + Vec3::new(a0.cos() * gs * 0.45, a0.sin() * gs * 0.45, 0.0),
                    t + Vec3::new(a1.cos() * gs * 0.45, a1.sin() * gs * 0.45, 0.0),
                    [1.0, 0.85, 0.2]));
            }
            self.pivot_line = self.lines_buf(&v);
            self.pivot_key = key;
        }

        let planes = frustum(&vp);
        let sh = self.config.height as f32;
        let tan_half = (camera.fovy * 0.5).tan().max(0.01);
        let mut list: Vec<(usize, usize, f32, u32)> = Vec::with_capacity(512);
        let mut total0 = 0.0f32;
        for (ci, tiles) in self.tiles.iter().enumerate() {
            if !visible.get(ci).copied().unwrap_or(true) { continue; }
            for (ti, t) in tiles.iter().enumerate() {
                if !aabb_visible(&planes, t.min, t.max) { continue; }
                let near = Vec3::new(
                    t.min.x.max(camera.eye.x).min(t.max.x),
                    t.min.y.max(camera.eye.y).min(t.max.y),
                    t.min.z.max(camera.eye.z).min(t.max.z),
                );
                let dist = (near - camera.eye).length().max(0.5);
                let extent = (t.max - t.min).length().max(0.1);
                let px = extent * sh / (2.0 * dist * tan_half);
                let want = px * px * 0.5;
                let d0 = (want / t.count as f32).min(1.0).max(0.0);
                total0 += t.count as f32 * d0;
                list.push((ci, ti, d0, t.count));
            }
        }
        let m = if total0 < 4_000_000.0 { 4_000_000.0 / total0.max(1.0) }
                else if total0 > self.budget { self.budget / total0 }
                else { 1.0 };

        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("enc") });
        let mut shown: u64 = 0;
        {
            let mut rp = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("3d"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: Operations { load: LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.10, b: 0.12, a: 1.0 }), store: StoreOp::Store },
                })],
                depth_stencil_attachment: None, occlusion_query_set: None, timestamp_writes: None,
            });
            rp.set_pipeline(&self.point_pipeline);
            rp.set_bind_group(0, &self.uniform_bind_group, &[]);
            for (ci, ti, d0, count) in &list {
                let d = (d0 * m).min(1.0);
                let n = ((*count as f32 * d) as u32).min(*count).max(1);
                let tile = &self.tiles[*ci][*ti];
                rp.set_bind_group(1, &tile.bg, &[]);
                rp.draw(0..6, 0..n);
                shown += n as u64;
            }
            for (_b, c, bg) in &self.selection_chunks {
                rp.set_bind_group(1, bg, &[]);
                rp.draw(0..6, 0..*c);
            }
            rp.set_pipeline(&self.line_pipeline);
            if show_walls { if let Some((b, c)) = &self.wall_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); } }
            if let Some((b, c)) = &self.overlay_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.measure_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.section_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.section_preview_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.select_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.select_preview_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.marker_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.snap_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.pivot_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
        }
        self.last_shown = shown;

        if !paint_jobs.is_empty() {
            let _ = self.egui_renderer.update_buffers(&self.device, &self.queue, &mut encoder, paint_jobs, &sd);
            let mut ep = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
                })],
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
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    screen: [f32; 2],
    point_size: f32,
    round_pts: f32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex { start: [f32; 3], end: [f32; 3], color: [f32; 3] }