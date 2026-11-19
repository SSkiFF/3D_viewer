mod app; mod data; mod loaders; mod renderer; mod tools; mod ui;
use winit::{application::ApplicationHandler, event::WindowEvent, event_loop::{ActiveEventLoop, EventLoop}, window::{Window, WindowId}};
use std::sync::Arc;
use crate::renderer::gpu::RenderState;
use crate::renderer::camera::Camera;

struct State {
    window: Arc<Window>, app: app::App, render_state: Option<RenderState>, camera: Camera,
    egui_state: Option<egui_winit::State>, egui_context: egui::Context,
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(egui_state) = &mut self.egui_state { egui_state.on_window_event(&self.window, &event); }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(physical_size) => {
                if let Some(rs) = &mut self.render_state { rs.resize(physical_size); }
                self.camera.aspect = physical_size.width as f32 / physical_size.height as f32;
                self.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if let Ok(Some(cloud)) = self.app.process_loading() {
                    self.camera.eye = cloud.center() + glam::Vec3::new(0.0, 0.0, cloud.size().length() * 1.5);
                    self.camera.target = cloud.center();
                    if let Some(rs) = &mut self.render_state { rs.update_points(&cloud); }
                    self.app.clouds.push(cloud);
                }
                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                self.egui_context.run(raw_input, |ctx| { self.app.ui(ctx); });
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) { rs.resize(self.window.inner_size()); }
                    }
                }
                self.window.request_redraw();
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) { self.window.request_redraw(); }
}

fn main() -> anyhow::Result<()> {
    env_logger::init();
    let event_loop = EventLoop::new()?;
    let window = Arc::new(event_loop.create_window(Window::default_attributes().with_title("3D Point Cloud Viewer"))?);
    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(egui_context.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None);
    let mut state = State { window, app: app::App::new(), render_state: None, camera: Camera::new(), egui_state: Some(egui_state), egui_context };
    event_loop.run_app(&mut state)?;
    Ok(())
}