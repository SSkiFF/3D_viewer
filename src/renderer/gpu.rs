use wgpu::*;
use wgpu::util::DeviceExt;
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::renderer::camera::Camera;
use std::sync::Arc;

pub struct RenderState {
    pub surface: Surface<'static>,
    pub device: Device,
    pub queue: Queue,
    pub config: SurfaceConfiguration,
    pub point_pipeline: RenderPipeline,
    pub line_pipeline: RenderPipeline,
    pub uniform_buffer: Buffer,
    pub uniform_bind_group: BindGroup,
    /// на каждое облако — 3 уровня LOD: [обзор, средний, полный]
    pub cloud_buffers: Vec<Vec<(Buffer, u32)>>,
    pub line_buffer: Option<Buffer>,
    pub line_count: u32,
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
        }).await.expect("Failed to find adapter");

        let (device, queue) = adapter.request_device(&DeviceDescriptor {
            label: None,
            required_features: Features::empty(),
            required_limits: Limits::downlevel_webgl2_defaults(),
            memory_hints: MemoryHints::MemoryUsage,
        }, None).await.expect("Failed to create device");

        device.on_uncaptured_error(Box::new(|e| {
            let msg = format!("WGPU ERROR: {:?}\n", e);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("viewer_wgpu.log") {
                let _ = std::io::Write::write_all(&mut f, msg.as_bytes());
            }
        }));

        let surface_caps = surface.get_capabilities(&adapter);
        let surface_format = surface_caps.formats.iter().find(|f| f.is_srgb()).copied().unwrap_or(surface_caps.formats[0]);

        let config = SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width: window.inner_size().width.max(1),
            height: window.inner_size().height.max(1),
            present_mode: surface_caps.present_modes[0],
            desired_maximum_frame_latency: 2,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        let egui_renderer = egui_wgpu::Renderer::new(&device, surface_format, None, 1, false);

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Main Shader"),
            source: ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("Uniform Buffer"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Bind Group Layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });

        let uniform_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Uniform Bind Group"),
            layout: &bind_group_layout,
            entries: &[BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Pipeline Layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let point_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Point Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: "vs_points",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: std::mem::size_of::<Point>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x3 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: "fs_points",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::PointList, ..Default::default() },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Line Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: "vs_lines",
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: VertexStepMode::Instance,
                    attributes: &[
                        VertexAttribute { offset: 0, shader_location: 0, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 12, shader_location: 1, format: VertexFormat::Float32x3 },
                        VertexAttribute { offset: 24, shader_location: 2, format: VertexFormat::Float32x3 },
                    ],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: "fs_lines",
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState { format: config.format, blend: Some(BlendState::REPLACE), write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState { topology: PrimitiveTopology::LineList, ..Default::default() },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            surface, device, queue, config, point_pipeline, line_pipeline,
            uniform_buffer, uniform_bind_group,
            cloud_buffers: Vec::new(),
            line_buffer: None, line_count: 0,
            egui_renderer,
        }
    }

    pub fn resize(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if new_size.width > 0 && new_size.height > 0 {
            self.config.width = new_size.width;
            self.config.height = new_size.height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Строит 3 уровня LOD и загружает их в GPU один раз
    pub fn add_cloud(&mut self, cloud: &PointCloud) {
        if cloud.points.is_empty() { return; }
        let strides = [16usize, 4, 1];
        let mut levels = Vec::with_capacity(3);
        for s in strides {
            let pts: Vec<Point> = if s == 1 {
                cloud.points.clone()
            } else {
                cloud.points.iter().step_by(s).copied().collect()
            };
            let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Cloud LOD Buffer"),
                contents: bytemuck::cast_slice(&pts),
                usage: wgpu::BufferUsages::VERTEX,
            });
            levels.push((buffer, pts.len() as u32));
        }
        self.cloud_buffers.push(levels);
    }

    pub fn update_walls(&mut self, walls: &[WallPolyline]) {
        if walls.is_empty() { self.line_buffer = None; self.line_count = 0; return; }
        let line_vertices: Vec<LineVertex> = walls.iter().map(|w| LineVertex {
            start: w.start.to_array(),
            end: w.end.to_array(),
            color: [1.0, 0.8, 0.0],
        }).collect();
        let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Line Buffer"),
            contents: bytemuck::cast_slice(&line_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        self.line_buffer = Some(buffer);
        self.line_count = walls.len() as u32;
    }

    pub fn render(
        &mut self,
        camera: &Camera,
        textures_delta: egui::TexturesDelta,
        pixels_per_point: f32,
        paint_jobs: &[egui::ClippedPrimitive],
        visible_clouds: &[bool],
        show_walls: bool,
        lod_level: usize,
    ) -> Result<(), wgpu::SurfaceError> {
        let output = self.surface.get_current_texture()?;
        let view = output.texture.create_view(&TextureViewDescriptor::default());

        let uniforms = Uniforms {
            view_proj: camera.build_view_projection_matrix().to_cols_array_2d(),
            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
            screen_size: [self.config.width as f32, self.config.height as f32],
            _pad: [0.0, 0.0],
        };
        self.queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        for (id, delta) in &textures_delta.set {
            self.egui_renderer.update_texture(&self.device, &self.queue, *id, delta);
        }

        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };

        let mut encoder = self.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("Render Encoder") });

        {
            let mut render_pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("3D Pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: Operations { load: LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.10, b: 0.12, a: 1.0 }), store: StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });

            render_pass.set_pipeline(&self.point_pipeline);
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            for (i, levels) in self.cloud_buffers.iter().enumerate() {
                if visible_clouds.get(i).copied().unwrap_or(true) {
                    let (buf, count) = &levels[lod_level.min(levels.len() - 1)];
                    render_pass.set_vertex_buffer(0, buf.slice(..));
                    render_pass.draw(0..*count, 0..1);
                }
            }

            if show_walls {
                render_pass.set_pipeline(&self.line_pipeline);
                if let Some(ref lb) = self.line_buffer {
                    render_pass.set_vertex_buffer(0, lb.slice(..));
                    render_pass.draw(0..2, 0..self.line_count);
                }
            }
        }

        if !paint_jobs.is_empty() {
            let _ = self.egui_renderer.update_buffers(&self.device, &self.queue, &mut encoder, paint_jobs, &screen_descriptor);
            let mut egui_pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("egui Pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            }).forget_lifetime();
            self.egui_renderer.render(&mut egui_pass, paint_jobs, &screen_descriptor);
        }

        for id in &textures_delta.free {
            self.egui_renderer.free_texture(id);
        }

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