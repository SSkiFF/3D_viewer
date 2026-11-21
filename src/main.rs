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
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use glam::{Vec3, Vec4};
use rayon::prelude::*;
use crate::data::point_cloud::Point;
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
    keys: HashSet<KeyCode>,
    last_frame: Instant,
    view_active: bool,
    view_center: Vec3,
    view_radius: f32,
    last_pivot: Option<(Vec3, f32)>,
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

            WindowEvent::KeyboardInput { event, .. } => {
                if !event.repeat {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        if event.state == ElementState::Pressed { self.keys.insert(code); }
                        else { self.keys.remove(&code); }
                    }
                }
                self.window.request_redraw();
            }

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
                        let vp = self.camera.build_view_projection_matrix();
                        let len = c.points.len();
                        let step = (len / 120_000).max(1);
                        let mut best: Option<(f32, [f32; 3])> = None;
                        for p in c.points.iter().step_by(step) {
                            let clip = vp * Vec4::new(p.position[0], p.position[1], p.position[2], 1.0);
                            if clip.w <= 0.0 { continue; }
                            let sx = (clip.x / clip.w * 0.5 + 0.5) * ww;
                            let sy = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * wh;
                            let dx = sx - position.x as f32;
                            let dy = sy - position.y as f32;
                            let d2 = dx * dx + dy * dy;
                            if d2 < 576.0 && best.map(|(b, _)| d2 < b).unwrap_or(true) {
                                best = Some((d2, p.position));
                            }
                        }
                        self.app.cursor_world = best.map(|(_, p)| [
                            p[0] as f64 + c.origin[0],
                            p[1] as f64 + c.origin[1],
                            p[2] as f64 + c.origin[2],
                        ]);
                    } else {
                        self.app.cursor_world = None;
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
                                    let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
                                    if ctrl {
                                        // Ctrl+ЛКМ — поставить пивот (точку вращения) на точку под курсором
                                        if let Some(c) = self.app.clouds.get(self.app.active) {
                                            let (o, d) = interact::screen_to_ray(&self.camera, ww, wh, pos.0, pos.1);
                                            if let Some(i) = interact::pick(c, o, d) {
                                                self.camera.set_pivot(Vec3::from(c.points[i].position));
                                                self.app.status_message = "Пивот установлен на точке".to_string();
                                            }
                                        }
                                    } else {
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
                let dt = (self.last_frame.elapsed().as_secs_f32()).clamp(0.001, 0.1);
                self.last_frame = Instant::now();

                // Клавиатурный полёт
                if !self.keys.is_empty() && !self.egui_context.wants_keyboard_input() {
                    let mut speed = (self.camera.distance * 1.5).clamp(0.5, 60.0);
                    if self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight) { speed *= 4.0; }
                    let mv = speed * dt;
                    let mut moved = false;
                    if self.keys.contains(&KeyCode::KeyW) { self.camera.dolly(mv); moved = true; }
                    if self.keys.contains(&KeyCode::KeyS) { self.camera.dolly(-mv); moved = true; }
                    if self.keys.contains(&KeyCode::KeyA) { self.camera.strafe(-mv); moved = true; }
                    if self.keys.contains(&KeyCode::KeyD) { self.camera.strafe(mv); moved = true; }
                    if self.keys.contains(&KeyCode::KeyE) { self.camera.lift(mv); moved = true; }
                    if self.keys.contains(&KeyCode::KeyQ) { self.camera.lift(-mv); moved = true; }
                    if moved { self.window.request_redraw(); }
                }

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
                            if let Some(rs) = &mut self.render_state {
                                rs.add_cloud(&self.app.clouds[self.app.active]);
                                rs.clear_detail();
                            }
                            self.camera.fit(c, s);
                            self.view_active = false;
                            self.app.status_message = format!("Загружено: {} точек", self.app.clouds[self.app.active].points.len());
                        }
                        Err(e) => self.app.status_message = e,
                    }
                }

                // Контекст (всё облако) + локальная детализация ПОВЕРХ при приближении
                let active_size = self.app.clouds.get(self.app.active).map(|c| c.size().length().max(1.0)).unwrap_or(1.0);
                let ratio = self.camera.distance / active_size;
                let ctx_level = if ratio > 1.0 { 0usize } else if ratio > 0.35 { 1 } else { 0 };
                if ratio < 0.35 {
                    if let Some(disp) = self.app.clouds.get(self.app.active) {
                        let radius = (self.camera.distance * 3.0).clamp(2.0, 300.0);
                        let rr = self.view_radius.max(0.001);
                        let need = !self.view_active
                            || (self.view_center - self.camera.target).length() > self.view_radius * 0.3
                            || (self.camera.distance / rr) < 0.7
                            || (self.camera.distance / rr) > 1.4;
                        if need {
                            let center = self.camera.target;
                            let r2 = radius * radius;
                            let budget = 2_000_000usize;
                            let src = &disp.points;
                            let chunk = (src.len() / 16).max(1);
                            let parts: Vec<Vec<Point>> = src.par_chunks(chunk).map(|ch| {
                                let mut v = Vec::new();
                                for p in ch {
                                    let dx = p.position[0] - center.x;
                                    let dy = p.position[1] - center.y;
                                    if dx * dx + dy * dy <= r2 {
                                        v.push(*p);
                                        if v.len() >= budget { break; }
                                    }
                                }
                                v
                            }).collect();
                            let mut pts: Vec<Point> = Vec::new();
                            for mut v in parts {
                                let take = budget.saturating_sub(pts.len());
                                if take == 0 { break; }
                                if v.len() > take { v.truncate(take); }
                                pts.append(&mut v);
                            }
                            if let Some(rs) = &mut self.render_state { rs.update_detail(&pts); }
                            self.view_active = true;
                            self.view_center = center;
                            self.view_radius = radius;
                        }
                    }
                } else if self.view_active {
                    self.view_active = false;
                    if let Some(rs) = &mut self.render_state { rs.clear_detail(); }
                }
                if let Some(rs) = &mut self.render_state { rs.ensure_lod(&self.app.clouds, ctx_level); }

                if !self.app.pending_removals.is_empty() {
                    let rem = std::mem::take(&mut self.app.pending_removals);
                    if let Some(rs) = &mut self.render_state {
                        for i in rem { rs.remove_cloud(i); }
                        rs.clear_detail();
                    }
                    self.view_active = false;
                }

                if self.app.cloud_dirty {
                    if let Some(rs) = &mut self.render_state {
                        if let Some(disp) = self.app.clouds.get(self.app.active) { rs.replace_cloud(self.app.active, disp); }
                        rs.clear_detail();
                    }
                    self.app.cloud_dirty = false;
                    self.view_active = false;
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

                // Пивот: сфера + оси в точке вращения
                let pr = (self.camera.distance * 0.03).clamp(0.02, 5.0);
                let need_pivot = match self.last_pivot {
                    Some((c, r)) => (c - self.camera.target).length() > r * 0.1 || (r - pr).abs() > r * 0.1,
                    None => true,
                };
                if need_pivot {
                    if let Some(rs) = &mut self.render_state { rs.update_pivot(self.camera.target, pr); }
                    self.last_pivot = Some((self.camera.target, pr));
                }

                self.app.view_yaw = self.camera.yaw;
                self.app.view_pitch = self.camera.pitch;

                let raw = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let out = self.egui_context.run(raw, |ctx| { self.app.ui(ctx); });
                let po = out.platform_output; let shapes = out.shapes; let td = out.textures_delta; let ppp = out.pixels_per_point;
                self.egui_state.as_mut().unwrap().handle_platform_output(&self.window, po);
                let jobs = self.egui_context.tessellate(shapes, ppp);

                let ws = self.window.inner_size();
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(&self.camera, td, ppp, &jobs, &self.app.visible, self.app.walls_visible, ws.width, ws.height) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) { rs.resize(ws); }
                    }
                    self.app.shown_points = rs.last_shown;
                }
                self.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _e: &ActiveEventLoop) {
        if self.last_frame.elapsed() >= Duration::from_millis(33) {
            self.window.request_redraw();
        }
    }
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
        egui_state: Some(egui_state), egui_context,
        last_middle: None, last_left: None, last_cursor: (0.0, 0.0),
        sys: sysinfo::System::new(), last_stats: Instant::now(), last_cursor_pick: Instant::now(),
        keys: HashSet::new(), last_frame: Instant::now(),
        view_active: false, view_center: Vec3::ZERO, view_radius: 0.0, last_pivot: None,
    };
    event_loop.run_app(&mut state)?;
    Ok(())
}