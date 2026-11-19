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
// Импорт для поддержки Drag-and-Drop на Windows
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
            // Инициализация wgpu (автоматически выберет лучшую доступную видеокарту или WARP)
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Передаем события в egui для обработки UI
        if let Some(egui_state) = &mut self.egui_state {
            let response = egui_state.on_window_event(&self.window, &event);
            if response.consumed {
                return; // Если egui обработал событие (например, клик по кнопке), не делаем ничего другого
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            
            // --- DRAG AND DROP SUPPORT ---
            WindowEvent::HoveredFile(path) => {
                self.app.status_message = format!("Перетащите файл: {}", path.file_name().unwrap_or_default().to_string_lossy());
            }
            WindowEvent::HoveredFileCancelled => {
                self.app.status_message = "Отмена перетаскивания".to_string();
            }
            WindowEvent::DroppedFile(path) => {
                self.app.file_to_load = Some(path);
            }

            // --- CAMERA CONTROLS ---
            WindowEvent::CursorMoved { position, .. } => {
                self.camera.handle_mouse_move((position.x, position.y));
                self.window.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    // Передаем состояние нажатия (Pressed/Released)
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
                self.camera.aspect = physical_size.width as f32 / physical_size.height as f32;
                self.window.request_redraw();
            }

            // --- RENDERING LOOP ---
            WindowEvent::RedrawRequested => {
                // 1. Обработка загрузки файла (если есть новый файл)
                if let Ok(Some(mut cloud)) = self.app.process_loading() {
                    cloud.build_octree(); // Строим дерево сразу после загрузки
                    
                    // Центрируем камеру на новом облаке
                    let center = cloud.center();
                    let size = cloud.size().length();
                    self.camera.target = center;
                    self.camera.distance = size * 1.5;
                    self.camera.eye = self.camera.target + glam::Vec3::new(0.0, 0.0, self.camera.distance); // Обновляем позицию глаза
                    
                    if let Some(rs) = &mut self.render_state {
                        rs.update_points_lod(&cloud, self.camera.eye);
                    }
                    self.app.clouds.push(cloud);
                }

                // 2. Обновление стен в рендерере (если алгоритм нашел новые)
                if let Some(rs) = &mut self.render_state {
                    // Обновляем точки с учетом текущей позиции камеры для LOD
                    if !self.app.clouds.is_empty() {
                        rs.update_points_lod(&self.app.clouds[0], self.camera.eye);
                    }
                    rs.update_walls(&self.app.walls);
                }

                // 3. Отрисовка UI через egui
                let raw_input = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                self.egui_context.run(raw_input, |ctx| {
                    self.app.ui(ctx);
                });

                // 4. Отрисовка 3D сцены через wgpu
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera) {
                        // Пересоздание поверхности при потере контекста (сворачивание/разворачивание окна)
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) {
                            rs.resize(self.window.inner_size());
                        }
                    }
                }
                
                // Запрашиваем следующий кадр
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
    
    // Настройка атрибутов окна
    let window_attributes = Window::default_attributes()
        .with_title("3D Point Cloud Viewer - Optimized")
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
        .with_drag_and_drop(true); // Включаем поддержку DnD на уровне ОС

    let window = Arc::new(event_loop.create_window(window_attributes)?);

    let egui_context = egui::Context::default();
    
    // Инициализация состояния egui-winit (6 аргументов для версии 0.29)
    let egui_state = egui_winit::State::new(
        egui_context.clone(),
        egui::ViewportId::ROOT,
        &window,
        Some(window.scale_factor() as f32),
        None,
        None, // Дополнительный параметр для максимальной ширины шрифта (опционально)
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