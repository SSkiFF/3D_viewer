#![windows_subsystem = "windows"]

mod app;
mod data;
mod loaders;
mod renderer;
mod tools;
mod ui;

use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use std::sync::Arc;
use std::time::Instant;
use crate::renderer::gpu::RenderState;
use crate::renderer::camera::Camera;
use crate::app::ViewCmd;
use winit::platform::windows::WindowAttributesExtWindows;

struct State {
    window: Arc<Window>,
    app: app::App,
    render_state: Option<RenderState>,
    camera: Camera,
    egui_state: Option<egui_winit::State>,
    egui_context: egui::Context,
    last_middle: Option<Instant>,
    last_cursor: (f64, f64),
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(egui_state) = &mut self.egui_state {
            egui_state.on_window_event(&self.window, &event);
        }
        let egui_wants = self.egui_context.wants_pointer_input();

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::HoveredFile(path) => {
                self.app.status_message = format!("Отпустите файл: {}", path.file_name().unwrap_or_default().to_string_lossy());
            }
            WindowEvent::HoveredFileCancelled => { self.app.status_message = "Отмена".to_string(); }
            WindowEvent::DroppedFile(path) => { self.app.request_load(path); }

            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor = (position.x, position.y);
                if self.camera.is_dragging() || !egui_wants {
                    self.camera.handle_move(self.last_cursor);
                    self.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Pressed {
                    if !egui_wants {
                        self.camera.handle_button(button, state, self.last_cursor);
                    }
                    if button == MouseButton::Middle {
                        let now = Instant::now();
                        let double = self.last_middle.map(|p| now.duration_since(p).as_millis() < 400).unwrap_or(false);
                        if double {
                            if let Some((c, s)) = self.app.center_active() { self.camera.fit(c, s); }
                            self.last_middle = None;
                        } else {
                            self.last_middle = Some(now);
                        }
                    }
                } else {
                    self.camera.handle_button(button, state, self.last_cursor);
                }
                self.window.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !egui_wants {
                    self.camera.handle_scroll(delta);
                    self.window.request_redraw();
                }
            }

            WindowEvent::Resized(physical_size) => {
                if let Some(rs) = &mut self.render_state { rs.resize(physical_size); }
                self.camera.aspect = physical_size.width as f32 / physical_size.height.max(1) as f32;
                self.window.request_redraw();
            }

            WindowEvent::RedrawRequested => {
                if let Some(cmd) = self.app.view_cmd.take() {
                    match cmd {
                        ViewCmd::Fit => { if let Some((c, s)) = self.app.center_active() { self.camera.fit(c, s); } }
                        ViewCmd::Top => self.camera.set_orientation(0.0, 89.0),
                        ViewCmd::Front => self.camera.set_orientation(-90.0, 0.0),
                        ViewCmd::Iso => self.camera.set_orientation(45.0, 35.0),
                    }
                }

                if let Some(result) = self.app.poll_load() {
                    match result {
                        Ok(cloud) => {
                            let (center, size) = self.app.add_cloud(cloud);
                            if let Some(rs) = &mut self.render_state {
                                rs.add_cloud(&self.app.clouds[self.app.active]);
                            }
                            self.camera.fit(center, size);
                            self.app.status_message = format!("Загружено: {} точек", self.app.clouds[self.app.active].points.len());
                        }
                        Err(e) => { self.app.status_message = e; }
                    }
                }

                if self.app.walls_dirty {
                    if let Some(rs) = &mut self.render_state { rs.update_walls(&self.app.walls); }
                    self.app.walls_dirty = false;
                }

                // Уровень LOD по расстоянию камеры к активному облаку
                let active_size = self.app.clouds.get(self.app.active)
                    .map(|c| c.size().length().max(1.0)).unwrap_or(1.0);
                let ratio = self.camera.distance / active_size;
                let lod_level = if ratio > 1.0 { 0 } else if ratio > 0.35 { 1 } else { 2 };

                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let full_output = self.egui_context.run(raw_input, |ctx| { self.app.ui(ctx); });
                let platform_output = full_output.platform_output;
                let shapes = full_output.shapes;
                let textures_delta = full_output.textures_delta;
                let pixels_per_point = full_output.pixels_per_point;
                self.egui_state.as_mut().unwrap().handle_platform_output(&self.window, platform_output);
                let paint_jobs = self.egui_context.tessellate(shapes, pixels_per_point);

                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera, textures_delta, pixels_per_point, &paint_jobs, &self.app.visible, self.app.walls_visible, lod_level) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) {
                            rs.resize(self.window.inner_size());
                        }
                    }
                }
                self.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        self.window.request_redraw();
    }
}

fn main() -> anyhow::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        let _ = std::fs::write("viewer_crash.log", &msg);
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Ошибка").set_description(&msg).show();
    }));

    let event_loop = EventLoop::new()?;
    let window_attributes = Window::default_attributes()
        .with_title("3D Point Cloud Viewer")
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
        .with_drag_and_drop(true);

    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(window_attributes)?);

    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(egui_context.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None);

    let mut state = State {
        window, app: app::App::new(), render_state: None, camera: Camera::new(),
        egui_state: Some(egui_state), egui_context, last_middle: None, last_cursor: (0.0, 0.0),
    };

    event_loop.run_app(&mut state)?;
    Ok(())
}