#![windows_subsystem = "windows"] // Убирает чёрное окно консоли при запуске

mod app;
mod data;
mod loaders;
mod renderer;
mod tools;
mod ui;

use winit::{
    application::ApplicationHandler,
    event::{MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use std::sync::Arc;
use crate::renderer::gpu::RenderState;
use crate::renderer::camera::Camera;
use winit::platform::windows::WindowAttributesExtWindows;

struct State {
    window: Arc<Window>,
    app: app::App,
    render_state: Option<RenderState>,
    camera: Camera,
    egui_state: Option<egui_winit::State>,
    egui_context: egui::Context,
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(egui_state) = &mut self.egui_state {
            let response = egui_state.on_window_event(&self.window, &event);
            if response.consumed {
                return;
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }

            // --- DRAG AND DROP ---
            WindowEvent::HoveredFile(path) => {
                self.app.status_message = format!("Перетащите файл: {}", path.file_name().unwrap_or_default().to_string_lossy());
            }
            WindowEvent::HoveredFileCancelled => {
                self.app.status_message = "Отмена перетаскивания".to_string();
            }
            WindowEvent::DroppedFile(path) => {
                self.app.file_to_load = Some(path);
            }

            // --- КАМЕРА ---
            WindowEvent::CursorMoved { position, .. } => {
                self.camera.handle_mouse_move((position.x, position.y));
                self.window.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    self.camera.handle_mouse_input(state, (0.0, 0.0));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.camera.handle_scroll(delta);
                self.window.request_redraw();
            }

            // --- RESIZE ---
            WindowEvent::Resized(physical_size) => {
                if let Some(rs) = &mut self.render_state {
                    rs.resize(physical_size);
                }
                self.camera.aspect = physical_size.width as f32 / physical_size.height.max(1) as f32;
                self.window.request_redraw();
            }

            // --- ГЛАВНЫЙ ЦИКЛ ОТРИСОВКИ ---
            WindowEvent::RedrawRequested => {
                // 1. Загрузка файла
                if let Ok(Some(mut cloud)) = self.app.process_loading() {
                    cloud.build_octree();
                    let center = cloud.center();
                    let size = cloud.size().length();
                    self.camera.target = center;
                    self.camera.distance = size * 1.5;
                    self.camera.eye = center + glam::Vec3::new(0.0, 0.0, self.camera.distance);
                    if let Some(rs) = &mut self.render_state {
                        rs.update_points_lod(&cloud, self.camera.eye);
                    }
                    self.app.clouds.push(cloud);
                }

                // 2. Обновление буферов сцены
                if let Some(rs) = &mut self.render_state {
                    if !self.app.clouds.is_empty() {
                        rs.update_points_lod(&self.app.clouds[0], self.camera.eye);
                    }
                    rs.update_walls(&self.app.walls);
                }

                // 3. egui: собираем интерфейс и превращаем его в примитивы отрисовки
                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let full_output = self.egui_context.run(raw_input, |ctx| {
                    self.app.ui(ctx);
                });
                let platform_output = full_output.platform_output;
                let shapes = full_output.shapes;
                let textures_delta = full_output.textures_delta;
                let pixels_per_point = full_output.pixels_per_point;

                self.egui_state.as_mut().unwrap().handle_platform_output(&self.window, platform_output);
                let paint_jobs = self.egui_context.tessellate(shapes, pixels_per_point);

                // 4. Рендеринг: сначала 3D-сцена, затем интерфейс поверх
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera, textures_delta, pixels_per_point, &paint_jobs) {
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
    let event_loop = EventLoop::new()?;
    let window_attributes = Window::default_attributes()
        .with_title("3D Point Cloud Viewer - Optimized")
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
        .with_drag_and_drop(true);

    let window = Arc::new(event_loop.active_event_loop().unwrap().create_window(window_attributes)?);

    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(
        egui_context.clone(),
        egui::ViewportId::ROOT,
        &window,
        Some(window.scale_factor() as f32),
        None,
        None,
    );

    let mut state = State {
        window,
        app: app::App::new(),
        render_state: None,
        camera: Camera::new(),
        egui_state: Some(egui_state),
        egui_context,
    };

    event_loop.run_app(&mut state)?;
    Ok(())
}