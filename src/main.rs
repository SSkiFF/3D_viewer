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
use glam::Vec3;
use crate::renderer::gpu::RenderState;
use crate::renderer::camera::Camera;
use crate::app::{ViewCmd, Tool};
use crate::tools::interact;
use winit::platform::windows::WindowAttributesExtWindows;

struct State {
    window: Arc<Window>,
    app: app::App,
    render_state: Option<RenderState>,
    camera: Camera,
    egui_state: Option<egui_winit::State>,
    egui_context: egui::Context,
    last_middle: Option<Instant>,
    last_left: Option<Instant>,
    last_cursor: (f64, f64),
    sys: sysinfo::System,
    last_stats: Instant,
    last_cursor_pick: Instant,
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _e: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(es) = &mut self.egui_state { es.on_window_event(&self.window, &event); }
        let egui_wants = self.egui_context.wants_pointer_input();
        let (ww, wh) = { let s = self.window.inner_size(); (s.width as f32, s.height as f32) };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::HoveredFile(p) => { self.app.status_message = format!("Отпустите: {}", p.file_name().unwrap_or_default().to_string_lossy()); }
            WindowEvent::HoveredFileCancelled => { self.app.status_message = "Отмена".to_string(); }
            WindowEvent::DroppedFile(p) => { self.app.request_load(p); }

            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor = (position.x, position.y);
                if let Some((a, _)) = self.app.rect {
                    self.app.rect = Some((a, (position.x as f32, position.y as f32)));
                    self.window.request_redraw();
                } else if self.camera.is_dragging() || !egui_wants {
                    self.camera.handle_move(self.last_cursor);
                    self.window.request_redraw();
                }
                if self.last_cursor_pick.elapsed().as_millis() > 100 {
                    self.last_cursor_pick = Instant::now();
                    if let Some(c) = self.app.clouds.get(self.app.active) {
                        let (o, d) = interact::screen_to_ray(&self.camera, ww, wh, position.x, position.y);
                        let mut best: Option<(f32, [f32; 3])> = None;
                        for p in c.points.iter().step_by(64) {
                            let v = Vec3::from(p.position) - o;
                            let t = v.dot(d);
                            if t <= 0.0 { continue; }
                            let perp = (v - d * t).length();
                            let thr = (t * 0.01).max(0.05);
                            if perp < thr && best.map(|(b, _)| perp < b).unwrap_or(true) {
                                best = Some((perp, p.position));
                            }
                        }
                        self.app.cursor_world = best.map(|(_, p)| [
                            p[0] as f64 + c.origin[0],
                            p[1] as f64 + c.origin[1],
                            p[2] as f64 + c.origin[2],
                        ]);
                    }
                }
            }

            WindowEvent::MouseInput { state, button, .. } => {
                let pos = self.last_cursor;
                if state == ElementState::Pressed {
                    if !egui_wants {
                        match self.app.tool {
                            Tool::Navigate => {
                                if button == MouseButton::Left {
                                    let now = Instant::now();
                                    let dbl = self.last_left.map(|p| now.duration_since(p).as_millis() < 400).unwrap_or(false);
                                    if dbl {
                                        if let Some(c) = self.app.clouds.get(self.app.active) {
                                            let (o, d) = interact::screen_to_ray(&self.camera, ww, wh, pos.0, pos.1);
                                            if let Some(i) = interact::pick(c, o, d) {
                                                self.camera.fly_to(Vec3::from(c.points[i].position));
                                                self.app.status_message = "Полёт к точке".to_string();
                                            }
                                        }
                                        self.last_left = None;
                                    } else {
                                        self.last_left = Some(now);
                                        self.camera.handle_button(button, state, pos);
                                    }
                                } else {
                                    self.camera.handle_button(button, state, pos);
                                }
                            }
                            Tool::Measure => {
                                if button == MouseButton::Left {
                                    if let Some(c) = self.app.clouds.get(self.app.active) {
                                        let (o, d) = interact::screen_to_ray(&self.camera, ww, wh, pos.0, pos.1);
                                        if let Some(i) = interact::pick(c, o, d) {
                                            self.app.add_pick(Vec3::from(c.points[i].position));
                                        }
                                    }
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                            Tool::Select => {
                                if button == MouseButton::Left {
                                    self.app.rect = Some(((pos.0 as f32, pos.1 as f32), (pos.0 as f32, pos.1 as f32)));
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                        }
                    }
                    if button == MouseButton::Middle {
                        let now = Instant::now();
                        let dbl = self.last_middle.map(|p| now.duration_since(p).as_millis() < 400).unwrap_or(false);
                        if dbl { if let Some((c, s)) = self.app.center_active() { self.camera.fit(c, s); } self.last_middle = None; }
                        else { self.last_middle = Some(now); }
                    }
                } else {
                    if self.app.tool == Tool::Select && button == MouseButton::Left {
                        if let Some(((x0, y0), (x1, y1))) = self.app.rect.take() {
                            if let Some(c) = self.app.clouds.get(self.app.active) {
                                let idx = interact::select_rect(c, &self.camera, ww, wh, x0, y0, x1, y1);
                                self.app.finish_select(idx);
                            }
                        }
                    } else {
                        self.camera.handle_button(button, state, pos);
                    }
                }
                self.window.request_redraw();
            }

            WindowEvent::MouseWheel { delta, .. } => {
                if !egui_wants { self.camera.handle_scroll(delta); self.window.request_redraw(); }
            }

            WindowEvent::Resized(s) => {
                if let Some(rs) = &mut self.render_state { rs.resize(s); }
                self.camera.aspect = s.width as f32 / s.height.max(1) as f32;
                self.window.request_redraw();
            }

            WindowEvent::RedrawRequested => {
                if self.last_stats.elapsed().as_millis() > 500 {
                    self.last_stats = Instant::now();
                    self.sys.refresh_cpu_usage();
                    self.sys.refresh_memory();
                    let cpus = self.sys.cpus();
                    self.app.cpu_usage = if cpus.is_empty() { 0.0 } else { cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpus.len() as f32 };
                    self.app.mem_used = self.sys.used_memory();
                    self.app.mem_total = self.sys.total_memory();
                }

                if let Some(cmd) = self.app.view_cmd.take() {
                    match cmd {
                        ViewCmd::Fit => { if let Some((c, s)) = self.app.center_active() { self.camera.fit(c, s); } }
                        ViewCmd::Top => self.camera.set_orientation(0.0, 89.0),
                        ViewCmd::Front => self.camera.set_orientation(-90.0, 0.0),
                        ViewCmd::Iso => self.camera.set_orientation(45.0, 35.0),
                    }
                }

                if let Some(r) = self.app.poll_load() {
                    match r {
                        Ok(cloud) => {
                            let (c, s) = self.app.add_cloud(cloud);
                            if let Some(rs) = &mut self.render_state { rs.add_cloud(&self.app.clouds[self.app.active]); }
                            self.camera.fit(c, s);
                            self.app.status_message = format!("Загружено: {} точек", self.app.clouds[self.app.active].points.len());
                        }
                        Err(e) => self.app.status_message = e,
                    }
                }

                if self.app.cloud_dirty {
                    if let Some(rs) = &mut self.render_state { rs.replace_cloud(self.app.active, &self.app.clouds[self.app.active]); }
                    self.app.cloud_dirty = false;
                }
                if self.app.walls_dirty {
                    if let Some(rs) = &mut self.render_state { rs.update_walls(&self.app.walls); }
                    self.app.walls_dirty = false;
                }
                if self.app.selection_dirty {
                    let pts = self.app.selected_points();
                    if let Some(rs) = &mut self.render_state { rs.update_selection(&pts); }
                    self.app.selection_dirty = false;
                }
                if self.app.measure_dirty {
                    if let Some(rs) = &mut self.render_state { rs.update_measures(&self.app.measurements); }
                    self.app.measure_dirty = false;
                }

                let active_size = self.app.clouds.get(self.app.active).map(|c| c.size().length().max(1.0)).unwrap_or(1.0);
                let ratio = self.camera.distance / active_size;
                let lod = if ratio > 1.0 { 0 } else if ratio > 0.35 { 1 } else { 2 };
                if let Some(rs) = &mut self.render_state { rs.ensure_lod(&self.app.clouds, lod); }

                let raw = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let out = self.egui_context.run(raw, |ctx| { self.app.ui(ctx); });
                let po = out.platform_output; let shapes = out.shapes; let td = out.textures_delta; let ppp = out.pixels_per_point;
                self.egui_state.as_mut().unwrap().handle_platform_output(&self.window, po);
                let jobs = self.egui_context.tessellate(shapes, ppp);

                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera, td, ppp, &jobs, &self.app.visible, self.app.walls_visible) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) { rs.resize(self.window.inner_size()); }
                    }
                    self.app.shown_points = rs.last_shown;
                }
                self.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _e: &ActiveEventLoop) { self.window.request_redraw(); }
}

fn main() -> anyhow::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        let _ = std::fs::write("viewer_crash.log", &msg);
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Ошибка").set_description(&msg).show();
    }));
    let event_loop = EventLoop::new()?;
    let attrs = Window::default_attributes().with_title("3D Point Cloud Viewer").with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0)).with_drag_and_drop(true);
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(attrs)?);
    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(egui_context.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None);
    let mut state = State {
        window, app: app::App::new(), render_state: None, camera: Camera::new(),
        egui_state: Some(egui_state), egui_context, last_middle: None, last_left: None, last_cursor: (0.0, 0.0),
        sys: sysinfo::System::new(), last_stats: Instant::now(), last_cursor_pick: Instant::now(),
    };
    event_loop.run_app(&mut state)?;
    Ok(())
}