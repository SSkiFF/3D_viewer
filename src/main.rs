mod app;
mod data;
mod loaders;
mod renderer;
mod tools;
mod ui;

use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    window::{Window, WindowId},
};
use std::sync::Arc;

struct State {
    window: Arc<Window>,
    app: app::App,
    // В следующих шагах добавим: surface, device, queue, egui renderer
    egui_state: Option<egui_winit::State>,
    egui_context: egui::Context,
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {
        // Уже создано в new()
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Передаём событие в egui
        if let Some(egui_state) = &mut self.egui_state {
            let _response = egui_state.on_window_event(&self.window, &event);
        }

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => {
                // Рисуем egui
                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let full_output = self.egui_context.run(raw_input, |ctx| {
                    self.app.ui(ctx);
                });
                self.egui_state.as_mut().unwrap()
                    .handle_platform_output(&self.window, full_output.platform_output);

                // В следующих шагах здесь будет рендеринг сцены через wgpu
                // Пока просто запрашиваем следующий кадр
                self.window.request_redraw();
            }
            WindowEvent::Resized(physical_size) => {
                // В следующих шагах: пересоздаём surface texture
                let _ = physical_size;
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
    env_logger::init();

    let event_loop = EventLoop::new()?;
    let window = Arc::new(event_loop.create_window(Window::default_attributes().with_title("3D Point Cloud Viewer"))?);

    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(
        egui_context.clone(),
        egui::ViewportId::ROOT,
        &window,
        Some(window.scale_factor() as f32),
        None,
    );

    let mut state = State {
        window,
        app: app::App::new(),
        egui_state: Some(egui_state),
        egui_context,
    };

    event_loop.run_app(&mut state)?;
    Ok(())
}