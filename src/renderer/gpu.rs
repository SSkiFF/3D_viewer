use wgpu::*;
use wgpu::util::DeviceExt;
use crate::data::point_cloud::{Point, PointCloud};
use crate::stl_walls::mesh::{tri_normal, Tri};
use crate::data::wall::WallPolyline;
use crate::renderer::camera::Camera;
use crate::app::SelectState;
use crate::app::PointShape;
use glam::{Mat4, Vec3, Vec4};
use rayon::prelude::*;
use std::sync::Arc;

const GRID: usize = 24;
const UPLOAD_CELLS_PER_FRAME: usize = 10;

/// Жёсткий лимит одновременно нарисованных точек на Android: телефон
/// не тянет больше, поэтому детализация растёт при приближении (ближние
/// тайлы идут с полным шагом, дальние разрежаются), а суммарно не больше 1.5 млн.
pub const ANDROID_DISPLAY_LIMIT: f32 = 1_500_000.0;

/// Лимит показа точек для текущей платформы.
fn display_limit() -> f32 {
    if cfg!(target_os = "android") { ANDROID_DISPLAY_LIMIT } else { f32::INFINITY }
}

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

struct Tile { min: Vec3, max: Vec3, buffer: Buffer, count: u32 }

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

fn ring(center: Vec3, u: Vec3, v: Vec3, r: f32, color: [f32; 3], n: usize) -> Vec<LineVertex> {
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let a0 = (k as f32 / n as f32) * std::f32::consts::TAU;
        let a1 = ((k + 1) as f32 / n as f32) * std::f32::consts::TAU;
        let p0 = center + u * (a0.cos() * r) + v * (a0.sin() * r);
        let p1 = center + u * (a1.cos() * r) + v * (a1.sin() * r);
        out.push(seg(p0, p1, color));
    }
    out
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

fn marker_verts(p: Vec3, s: f32, _base: [f32; 3]) -> Vec<LineVertex> {
    // Зелёный прицел: перекрестие + круг
    let col = [0.0, 1.0, 0.0];
    let mut v = Vec::with_capacity(32);
    v.push(seg(p - Vec3::X * s * 0.5, p + Vec3::X * s * 0.5, col));
    v.push(seg(p - Vec3::Y * s * 0.5, p + Vec3::Y * s * 0.5, col));
    v.push(seg(p - Vec3::Z * s * 0.5, p + Vec3::Z * s * 0.5, col));
    v.extend(ring(p, Vec3::X, Vec3::Y, s * 0.55, col, 32));
    v
}

pub struct RenderState {
    pub cloud_lines: Vec<Option<(Buffer, u32)>>,
    pub instance: Instance,
    pub surface: Surface<'static>,
    pub device: Device,
    pub queue: Queue,
    pub config: SurfaceConfiguration,
    pub hardware: bool,
    point_pipeline: RenderPipeline,
    line_pipeline: RenderPipeline,
    mesh_pipeline: RenderPipeline,
    map_pipeline: RenderPipeline,
    map_tex_bgl: BindGroupLayout,
    map_texs: std::collections::HashMap<u64, BindGroup>,
    map_quads: Vec<(u64, [[f32; 3]; 4], f32)>,
    map_vbuf: Option<(Buffer, u32)>,
    map_epoch: u64,
    /// Подложка включена (источник не «Выкл»): проход тайлов пропускается.
    map_enabled: bool,
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    depth_texture: Texture,
    tiles: Vec<Vec<Tile>>,
    plans: Vec<Option<TilePlan>>,
    cursors: Vec<usize>,
    budget: f32,
    selection_chunks: Vec<(Buffer, u32)>,
    wall_line: Option<(Buffer, u32)>,
    measure_line: Option<(Buffer, u32)>,
    section_line: Option<(Buffer, u32)>,
    section_preview_line: Option<(Buffer, u32)>,
    select_line: Option<(Buffer, u32)>,
    select_preview_line: Option<(Buffer, u32)>,
    marker_line: Option<(Buffer, u32)>,
    snap_line: Option<(Buffer, u32)>,
    overlay_line: Option<(Buffer, u32)>,
    preview_mesh: Option<(Buffer, u32)>,
    preview_edges: Option<(Buffer, u32)>,
    /// Объединённая геометрия видимых 3D-мешей проекта (дерево «3D-модели»).
    project_mesh: Option<(Buffer, u32)>,
    pub last_shown: u64,
    pub egui_renderer: egui_wgpu::Renderer,
    quad_corner_buffer: Buffer,
}

impl RenderState {
    fn make_depth(device: &Device, w: u32, h: u32) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some("depth"),
            size: Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: TextureDimension::D2,
            format: TextureFormat::Depth32Float,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    }

    pub async fn new(window: Arc<winit::window::Window>) -> Self {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::all(),
            ..Default::default()
        });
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
            eprintln!("{}", msg);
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
                binding: 0,
                visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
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
        let depth_points = DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: true.into(),
            depth_compare: CompareFunction::LessEqual,
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        };
        let depth_lines = DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: false.into(),
            depth_compare: CompareFunction::Always,
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        };

        // Точки: инстансированные квады (4 вершины × N точек). Работает на любом бэкенде.
        let point_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("points"), layout: Some(&pl),
            vertex: VertexState {
                module: &shader, entry_point: "vs_points",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[
                    VertexBufferLayout {
                        array_stride: 8,
                        step_mode: VertexStepMode::Vertex,
                        attributes: &[VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x2 }],
                    },
                    VertexBufferLayout {
                        array_stride: std::mem::size_of::<Point>() as u64,
                        step_mode: VertexStepMode::Instance,
                        attributes: &[
                            VertexAttribute { offset: 0, shader_location: 1, format: VertexFormat::Float32x3 },
                            VertexAttribute { offset: 12, shader_location: 2, format: VertexFormat::Float32x3 },
                        ],
                    },
                ],
            },
            fragment: Some(FragmentState {
                module: &shader, entry_point: "fs_points",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: Some(depth_points),
            multisample: MultisampleState::default(), multiview: None, cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("lines"), layout: Some(&pl),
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
            depth_stencil: Some(depth_lines),
            multisample: MultisampleState::default(), multiview: None, cache: None,
        });

        let mesh_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("mesh"), layout: Some(&pl),
            vertex: VertexState {
                module: &shader, entry_point: "vs_mesh",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: 36,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 24, shader_location: 2, format: VertexFormat::Float32x3 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader, entry_point: "fs_mesh",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: true.into(),
                depth_compare: CompareFunction::LessEqual,
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            multisample: MultisampleState::default(), multiview: None, cache: None,
        });

        // Подложка карты: текстурированные квады в том же проходе, что и облако,
        // поэтому карта рисуется как «земля» — точки всегда поверх неё.
        let map_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("map_shader"),
            source: ShaderSource::Wgsl(include_str!("map.wgsl").into()),
        });
        let map_tex_bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("map_tex_bgl"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let map_pl = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("map_pl"),
            bind_group_layouts: &[&bgl, &map_tex_bgl],
            push_constant_ranges: &[],
        });
        let map_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("map"),
            layout: Some(&map_pl),
            vertex: VertexState {
                module: &map_shader,
                entry_point: "vs_map",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: 24,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x2 },
                        VertexAttribute { offset: 20, shader_location: 2, format: VertexFormat::Float32 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &map_shader,
                entry_point: "fs_map",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: config.format,
                    blend: Some(BlendState::ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: true.into(),
                depth_compare: CompareFunction::LessEqual,
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            multisample: MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // 4 угла квада для TriangleStrip: (-1,-1),(1,-1),(-1,1),(1,1)
        let corners: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        let quad_corner_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("quad_corners"),
            contents: bytemuck::cast_slice(&corners),
            usage: BufferUsages::VERTEX,
        });

        let depth_texture = Self::make_depth(&device, config.width, config.height);
        Self {
            instance, surface, device, queue, config, hardware,
            point_pipeline, line_pipeline,
            mesh_pipeline,
            map_pipeline, map_tex_bgl,
            map_texs: std::collections::HashMap::new(),
            map_quads: Vec::new(),
            map_vbuf: None,
            map_epoch: u64::MAX,
            map_enabled: true,
            uniform_buffer, uniform_bind_group, depth_texture,
            tiles: Vec::new(), plans: Vec::new(), cursors: Vec::new(),
            budget: 6_000_000.0f32.min(display_limit()),
            selection_chunks: Vec::new(),
            wall_line: None, measure_line: None,
            section_line: None, section_preview_line: None,
            select_line: None, select_preview_line: None,
            marker_line: None, snap_line: None, overlay_line: None,
            preview_mesh: None, preview_edges: None, project_mesh: None,
            cloud_lines: Vec::new(),
            last_shown: 0, egui_renderer,
            quad_corner_buffer,
        }
    }

    pub fn set_budget(&mut self, b: f32) {
        self.budget = b.clamp(4_000_000.0, 500_000_000.0).min(display_limit());
    }

    /// Пересоздаёт wgpu surface из актуального окна (после сворачивания/потери поверхности)
    /// и применяет текущий конфиг (формат/размер).
    pub fn recreate_surface(&mut self, window: Arc<winit::window::Window>, s: winit::dpi::PhysicalSize<u32>) {
        if let Ok(new_surface) = self.instance.create_surface(window) {
            self.surface = new_surface;
        }
        // Всегда конфигурируем реальный (ненулевой) размер: после create_surface
        // surface без configure даёт панику "Surface was not configured".
        let max_dim = self.device.limits().max_texture_dimension_2d;
        let w = s.width.max(1).min(max_dim);
        let h = s.height.max(1).min(max_dim);
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.depth_texture = Self::make_depth(&self.device, w, h);
    }

    pub fn resize(&mut self, s: winit::dpi::PhysicalSize<u32>) {
        if s.width > 0 && s.height > 0 {
            let max_dim = self.device.limits().max_texture_dimension_2d;
            self.config.width = s.width.max(1).min(max_dim);
            self.config.height = s.height.max(1).min(max_dim);
            self.surface.configure(&self.device, &self.config);
            self.depth_texture = Self::make_depth(&self.device, self.config.width, self.config.height);
        }
    }

    pub fn add_cloud(&mut self, plan: TilePlan) {
        self.tiles.push(Vec::new());
        self.plans.push(Some(plan));
        self.cursors.push(0);
		self.cloud_lines.push(None);
    }

    pub fn replace_cloud(&mut self, i: usize, plan: TilePlan) {
        if i < self.tiles.len() { self.tiles[i].clear(); self.plans[i] = Some(plan); self.cursors[i] = 0; }
    }

    pub fn remove_cloud(&mut self, i: usize) {
        if i < self.tiles.len() { self.tiles.remove(i); self.plans.remove(i); self.cursors.remove(i); }
        if i < self.cloud_lines.len() { self.cloud_lines.remove(i); }
    }

    pub fn pending(&self) -> usize {
        self.plans.iter().enumerate()
            .map(|(i, p)| p.as_ref().map(|pl| pl.cells.len().saturating_sub(self.cursors[i])).unwrap_or(0))
            .sum()
    }

    pub fn tick_uploads(&mut self, clouds: &[PointCloud]) {
        let mut done = 0;
        for ci in 0..clouds.len().min(self.plans.len()) {
            let Some(plan) = self.plans[ci].take() else { continue; };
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
                    label: Some("tile"), contents: bytemuck::cast_slice(&buf), usage: wgpu::BufferUsages::VERTEX,
                });
                let count = buf.len() as u32;
                self.tiles[ci].push(Tile { min: mn, max: mx, buffer: b, count });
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
                label: Some("sel"), contents: bytemuck::cast_slice(&pts[s..e]), usage: wgpu::BufferUsages::VERTEX,
            });
            v.push((b, (e - s) as u32));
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

    /// Загружает сетку предпросмотра (мировые координаты) для отрисовки.
    pub fn set_preview_mesh(&mut self, tris: &[Tri], colors: &[[f32; 3]], contour: &[[f32; 3]]) {
        if tris.is_empty() {
            self.preview_mesh = None;
            self.preview_edges = None;
            return;
        }
        let fallback = [0.843f32, 0.824, 0.784];
        let per_vertex = colors.len() == tris.len() * 3;
        let mut verts: Vec<[f32; 9]> = Vec::with_capacity(tris.len() * 3);
        let mut edges: Vec<LineVertex> = Vec::with_capacity(tris.len() * 3);
        for (ti, t) in tris.iter().enumerate() {
            let n = tri_normal(t);
            for (vi, p) in [t.a, t.b, t.c].iter().enumerate() {
                let c = if per_vertex {
                    colors.get(ti * 3 + vi).copied().unwrap_or(fallback)
                } else {
                    colors.get(ti).copied().unwrap_or(fallback)
                };
                verts.push([p[0], p[1], p[2], n[0], n[1], n[2], c[0], c[1], c[2]]);
            }
            let col = [0.24, 0.23, 0.20];
            edges.push(LineVertex { start: t.a, end: t.b, color: col });
            edges.push(LineVertex { start: t.b, end: t.c, color: col });
            edges.push(LineVertex { start: t.c, end: t.a, color: col });
        }
        let bright = [1.0f32, 0.75, 0.08];
        for w in contour.windows(2) {
            edges.push(LineVertex { start: w[0], end: w[1], color: bright });
        }
        let mb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview_mesh"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX,
        });
        self.preview_mesh = Some((mb, verts.len() as u32));
        self.preview_edges = self.lines_buf(&edges);
    }

    pub fn clear_preview_mesh(&mut self) {
        self.preview_mesh = None;
        self.preview_edges = None;
    }

    /// Загружает объединённую геометрию видимых мешей проекта (мировые координаты).
    pub fn set_project_mesh(&mut self, tris: &[Tri], colors: &[[f32; 3]]) {
        if tris.is_empty() { self.project_mesh = None; return; }
        let fallback = [0.80f32, 0.78, 0.74];
        let per_vertex = colors.len() == tris.len() * 3;
        let per_tri = colors.len() == tris.len();
        let mut verts: Vec<[f32; 9]> = Vec::with_capacity(tris.len() * 3);
        for (ti, t) in tris.iter().enumerate() {
            let n = tri_normal(t);
            for (vi, p) in [t.a, t.b, t.c].iter().enumerate() {
                let c = if per_vertex {
                    colors.get(ti * 3 + vi).copied().unwrap_or(fallback)
                } else if per_tri {
                    colors.get(ti).copied().unwrap_or(fallback)
                } else {
                    fallback
                };
                verts.push([p[0], p[1], p[2], n[0], n[1], n[2], c[0], c[1], c[2]]);
            }
        }
        let mb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("project_mesh"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX,
        });
        self.project_mesh = Some((mb, verts.len() as u32));
    }

    pub fn clear_project_mesh(&mut self) { self.project_mesh = None; }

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
            SelectState::Frame { .. } => Vec::new(),
            SelectState::Drawing(pts) | SelectState::Closed(pts) => poly_verts(pts, col),
            SelectState::None => Vec::new(),
        };
        self.select_line = self.lines_buf(&v);
    }

    pub fn update_select_preview(&mut self, line: Option<(Vec3, Vec3)>, rect_mode: bool) {
        match line {
            Some((a, b)) => {
                let col = [0.4, 1.0, 1.0];
                let v = if rect_mode { Vec::new() } else { vec![seg(a, b, col)] };
                self.select_preview_line = self.lines_buf(&v);
            }
            None => self.select_preview_line = None,
        }
    }

    pub fn update_markers(&mut self, pts: &[Vec3], size: f32) {
        let mut v = Vec::new();
        for &p in pts { v.extend(marker_verts(p, size, [1.0, 0.9, 0.25])); }
        self.marker_line = self.lines_buf(&v);
    }

    pub fn update_snap(&mut self, p: Option<Vec3>, size: f32) {
        match p {
            Some(p) => {
                let s = size * 1.2;
                let mut v = Vec::with_capacity(5);
                v.push(seg(p - Vec3::X * s * 0.5, p + Vec3::X * s * 0.5, [1.0, 0.4, 0.4]));
                v.push(seg(p - Vec3::Y * s * 0.5, p + Vec3::Y * s * 0.5, [0.4, 1.0, 0.5]));
                v.push(seg(p - Vec3::Z * s * 0.5, p + Vec3::Z * s * 0.5, [0.5, 0.75, 1.0]));
                let d = s * 0.14;
                v.push(seg(p - Vec3::new(d, d, 0.0), p + Vec3::new(d, d, 0.0), [1.0, 1.0, 1.0]));
                v.push(seg(p - Vec3::new(-d, d, 0.0), p + Vec3::new(-d, d, 0.0), [1.0, 1.0, 1.0]));
                self.snap_line = self.lines_buf(&v);
            }
            None => self.snap_line = None,
        }
    }

    pub fn set_cloud_lines(&mut self, i: usize, lines: &[crate::data::point_cloud::CadLine]) {
        let brighten = |c: [f32; 3]| -> [f32; 3] {
            let max_c = c[0].max(c[1]).max(c[2]);
            if max_c < 1e-4 { return [1.0, 1.0, 1.0]; }
            // Поднимаем тёмные цвета, сохраняя оттенок (иначе синий/красный
            // превращались в белый и «раскладка по цветам» терялась).
            if max_c < 0.55 { let k = 0.55 / max_c; [c[0] * k, c[1] * k, c[2] * k] } else { c }
        };
        let v: Vec<LineVertex> = lines
            .iter()
            // Ни одна координата вершины не должна быть NaN/inf (КПТ/битые
            // файлы): битую координату обнуляем, линию не выбрасываем —
            // иначе импортированный плоский чертёж пропадал из сцены целиком.
            .map(|l| {
                let san = |p: [f32; 3]| -> [f32; 3] {
                    [
                        if p[0].is_finite() { p[0] } else { 0.0 },
                        if p[1].is_finite() { p[1] } else { 0.0 },
                        if p[2].is_finite() { p[2] } else { 0.0 },
                    ]
                };
                (san(l.start), san(l.end), l.color)
            })
            .filter(|(a, b, _)| a != b)
            .map(|(a, b, c)| seg(Vec3::from(a), Vec3::from(b), brighten(c)))
            .collect();
        if i < self.cloud_lines.len() { self.cloud_lines[i] = self.lines_buf(&v); }
    }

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

    /// Смена «поколения» тайлов (смена источника): сбрасываем текстуры.
    pub fn map_epoch(&mut self, epoch: u64) {
        if epoch != self.map_epoch {
            self.map_epoch = epoch;
            self.clear_map();
        }
    }

    /// Включение/выключение подложки. При «Выкл» активные GPU-тайлы и bind
    /// groups сразу освобождаются, проход отрисовки тайлов пропускается.
    pub fn set_map_enabled(&mut self, on: bool) {
        if self.map_enabled == on {
            return;
        }
        self.map_enabled = on;
        if !on {
            self.clear_map();
        }
    }

    /// Сброс всех GPU-ресурсов подложки (текстуры, bind groups, вершины квадов).
    pub fn clear_map(&mut self) {
        self.map_texs.clear();
        self.map_quads.clear();
        self.map_vbuf = None;
    }

    /// Загрузка тайла карты в GPU-текстуру.
    pub fn set_map_texture(&mut self, key: u64, w: u32, h: u32, rgba: &[u8]) {
        let size = Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        };
        if rgba.len() < (4 * size.width * size.height) as usize {
            return;
        }
        let tex = self.device.create_texture(&TextureDescriptor {
            label: Some("map_tile"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            ImageCopyTexture {
                texture: &tex,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            rgba,
            ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let view = tex.create_view(&TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let bg = self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("map_tile_bg"),
            layout: &self.map_tex_bgl,
            entries: &[
                BindGroupEntry { binding: 0, resource: BindingResource::TextureView(&view) },
                BindGroupEntry { binding: 1, resource: BindingResource::Sampler(&sampler) },
            ],
        });
        if self.map_texs.len() > 400 {
            self.map_texs.clear();
        }
        self.map_texs.insert(key, bg);
    }

    /// Список квадов подложки (ключ тайла + 4 угла в координатах сцены).
    pub fn set_map_quads(&mut self, quads: &[(u64, [[f32; 3]; 4], f32)]) {
        if !self.map_enabled {
            if !self.map_quads.is_empty() || self.map_vbuf.is_some() {
                self.clear_map();
            }
            return;
        }
        let same = self.map_quads.len() == quads.len()
            && self
                .map_quads
                .iter()
                .zip(quads.iter())
                .all(|(a, b)| a.0 == b.0 && a.1 == b.1 && a.2 == b.2);
        if same {
            return;
        }
        self.map_quads = quads.to_vec();
        if quads.is_empty() {
            self.map_vbuf = None;
            return;
        }
        let mut v: Vec<f32> = Vec::with_capacity(quads.len() * 36);
        let uv = [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for (_, c, alpha) in quads {
            for idx in [0usize, 1, 2, 0, 2, 3] {
                let p = c[idx];
                let t = uv[idx];
                v.push(p[0]);
                v.push(p[1]);
                v.push(p[2]);
                v.push(t.0);
                v.push(t.1);
                v.push(alpha.clamp(0.0, 1.0));
            }
        }
        let buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("map_quads"),
            contents: bytemuck::cast_slice(&v),
            usage: BufferUsages::VERTEX,
        });
        self.map_vbuf = Some((buf, quads.len() as u32));
    }

    pub fn render(
        &mut self, camera: &Camera, textures_delta: egui::TexturesDelta, ppp: f32,
        paint_jobs: &[egui::ClippedPrimitive], visible: &[bool], show_walls: bool,
            win_w: u32, _win_h: u32, point_size: f32, shape: PointShape,
    hcut: f32, hcut_below: bool,
    ) -> Result<(), wgpu::SurfaceError> {
        if self.config.width == 0 || self.config.height == 0 { return Ok(()); }
        let output = match self.surface.get_current_texture() {
            Ok(o) => o,
            Err(_) => {
                // Поверхность потеряла конфигурацию (сворачивание/outdated):
                // переконфигурируем и пробуем ещё раз.
                if self.config.width == 0 || self.config.height == 0 { return Ok(()); }
                self.surface.configure(&self.device, &self.config);
                self.surface.get_current_texture()?
            }
        };
        let view = output.texture.create_view(&TextureViewDescriptor::default());
        let depth_view = self.depth_texture.create_view(&TextureViewDescriptor::default());
        let vp = camera.build_view_projection_matrix();
        let shape_val = match shape {
            PointShape::Points => 0.0,
            PointShape::Squares => 1.0,
            PointShape::Spheres => 2.0,
        };
                let uniforms = Uniforms {
            view_proj: vp.to_cols_array_2d(),
            model: Mat4::IDENTITY.to_cols_array_2d(),
            screen_size: [self.config.width as f32, self.config.height as f32],
            point_size,
            camera_distance: camera.distance,
            point_shape: shape_val,
            hcut,
            hcut_below: if hcut_below { 1.0 } else { 0.0 },
            _pad: 0.0,
        };
        self.queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        for (id, d) in &textures_delta.set { self.egui_renderer.update_texture(&self.device, &self.queue, *id, d); }
        let eff_ppp = ppp * (self.config.width as f32 / win_w.max(1) as f32);
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height], pixels_per_point: eff_ppp,
        };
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
        // На Android self.budget уже ограничен 1.5 млн: ближние тайлы получают
        // полный шаг, дальние разрежаются, суммарно не больше лимита.
        let budget = self.budget.min(display_limit());
        let target = 4_000_000.0f32.min(budget);
        let m = if total0 <= 0.0 { 1.0 }
        else if total0 > budget { budget / total0 }
        else { (target / total0).max(1.0) };
        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("enc") });
        let mut shown: u64 = 0;
        {
            let mut rp = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("3d"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: Operations { load: LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.10, b: 0.12, a: 1.0 }), store: StoreOp::Store },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(Operations { load: LoadOp::Clear(1.0), store: StoreOp::Store }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None, timestamp_writes: None,
            });
            // Подложка карты — «земля» под облаком. При «Выкл» проход пропускается.
            if self.map_enabled && !self.map_quads.is_empty() {
                if let Some((buf, n)) = &self.map_vbuf {
                    rp.set_pipeline(&self.map_pipeline);
                    rp.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rp.set_vertex_buffer(0, buf.slice(..));
                    for i in 0..(*n as usize).min(self.map_quads.len()) {
                        if let Some(bg) = self.map_texs.get(&self.map_quads[i].0) {
                            rp.set_bind_group(1, bg, &[]);
                            rp.draw(i as u32 * 6..i as u32 * 6 + 6, 0..1);
                        }
                    }
                }
            }
            rp.set_pipeline(&self.point_pipeline);
            rp.set_bind_group(0, &self.uniform_bind_group, &[]);
            rp.set_vertex_buffer(0, self.quad_corner_buffer.slice(..));
            let limit: u64 = budget.max(1.0) as u64;
            for (ci, ti, d0, count) in &list {
                let remaining = limit.saturating_sub(shown).min(u32::MAX as u64) as u32;
                if remaining == 0 { break; }
                let d = (d0 * m).min(1.0);
                let n = ((*count as f32 * d) as u32).min(*count).max(1).min(remaining);
                rp.set_vertex_buffer(1, self.tiles[*ci][*ti].buffer.slice(..));
                rp.draw(0..4, 0..n);
                shown += n as u64;
            }
            for (b, c) in &self.selection_chunks {
                rp.set_vertex_buffer(1, b.slice(..));
                rp.draw(0..4, 0..*c);
            }
            if let Some((b, c)) = &self.preview_mesh {
                rp.set_pipeline(&self.mesh_pipeline);
                rp.set_vertex_buffer(0, b.slice(..));
                rp.draw(0..*c, 0..1);
            }
            if let Some((b, c)) = &self.project_mesh {
                rp.set_pipeline(&self.mesh_pipeline);
                rp.set_vertex_buffer(0, b.slice(..));
                rp.draw(0..*c, 0..1);
            }
            rp.set_pipeline(&self.line_pipeline);
            if show_walls { if let Some((b, c)) = &self.wall_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); } }
            if let Some((b, c)) = &self.preview_edges { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.overlay_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
                        for (ci, cl) in self.cloud_lines.iter().enumerate() {
                if !visible.get(ci).copied().unwrap_or(true) { continue; }
                if let Some((b, c)) = cl {
                    rp.set_vertex_buffer(0, b.slice(..));
                    rp.draw(0..2, 0..*c);
                    // CAD-сцены состоят из линий: без этого «Показано: 0».
                    shown += (*c as u64) / 2;
                }
            }
            if let Some((b, c)) = &self.measure_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.section_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.section_preview_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.select_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.select_preview_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.marker_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
            if let Some((b, c)) = &self.snap_line { rp.set_vertex_buffer(0, b.slice(..)); rp.draw(0..2, 0..*c); }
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
    screen_size: [f32; 2],
    point_size: f32,
    camera_distance: f32,
    point_shape: f32,
    hcut: f32,
    hcut_below: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex { start: [f32; 3], end: [f32; 3], color: [f32; 3] }