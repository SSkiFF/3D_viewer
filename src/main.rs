#![windows_subsystem = "windows"]
#![allow(deprecated)]
mod app;
mod auto_plan;
mod data;
mod segmentation;
mod stl_walls;
mod stl_smooth;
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
use crate::renderer::gpu::{RenderState, plan_tiles};
use crate::renderer::camera::Camera;
use crate::app::{ViewCmd, Tool, SelectMode, SelectState, SectionState};

#[cfg(windows)]
use winit::platform::windows::WindowAttributesExtWindows;

const GRID: f32 = 24.0;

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
    budget: f32,
    mk_count: usize,
    mk_size: f32,
    mk_tail: Option<Vec3>,
    snap_last: Option<Vec3>,
    snap_size: f32,
    ov_key: (usize, bool, bool, usize),
    select_lmb_press_time: Option<Instant>,
    select_lmb_dragging: bool,
    select_orbit_started: bool,
    select_lmb_frame_drag: bool,
    last_select_redraw: Instant,
}

impl State {
    fn project(&self, p: Vec3, ww: f32, wh: f32) -> Option<(f32, f32)> {
        let vp = self.camera.build_view_projection_matrix();
        let c = vp * Vec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 0.0 { return None; }
        Some(((c.x / c.w * 0.5 + 0.5) * ww, (1.0 - (c.y / c.w * 0.5 + 0.5)) * wh))
    }

    fn unproject(&self, sx: f64, sy: f64, ww: f32, wh: f32, depth: f32) -> Option<Vec3> {
        let inv = self.camera.build_view_projection_matrix().inverse();
        let nx = (sx as f32 / ww.max(1.0)) * 2.0 - 1.0;
        let ny = 1.0 - (sy as f32 / wh.max(1.0)) * 2.0;
        let p = inv * Vec4::new(nx, ny, depth, 1.0);
        if p.w.abs() < 1e-9 { return None; }
        Some(Vec3::new(p.x / p.w, p.y / p.w, p.z / p.w))
    }

    fn ray_through(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> (Vec3, Vec3) {
        let eye = self.camera.eye;
        if let (Some(a), Some(b)) = (self.unproject(sx, sy, ww, wh, 0.0), self.unproject(sx, sy, ww, wh, 1.0)) {
            let d = b - a;
            if d.length_squared() > 1e-12 { return (a, d.normalize()); }
        }
        let (syw, cyw) = self.app.view_yaw.sin_cos();
        let (spw, cpw) = self.app.view_pitch.sin_cos();
        let eye_dir = Vec3::new(cpw * cyw, cpw * syw, spw);
        let view_dir = -eye_dir;
        let right = Vec3::new(-syw, cyw, 0.0);
        let up = eye_dir.cross(right).normalize_or_zero();
        let up = if up.length_squared() < 0.5 { Vec3::Z } else { up };
        let tan_h = (self.camera.fovy * 0.5).tan().max(0.01);
        let nx = (sx as f32 / ww.max(1.0)) * 2.0 - 1.0;
        let ny = 1.0 - (sy as f32 / wh.max(1.0)) * 2.0; 
        let dir = (view_dir + right * (nx * tan_h * self.camera.aspect.max(0.01)) + up * (ny * tan_h)).normalize();
        (eye, dir)
    }

    fn ray_ground(&self, o: Vec3, d: Vec3) -> Vec3 {
        if d.z.abs() > 1e-5 {
            let t = (self.app.ground_z - o.z) / d.z;
            if t > 0.0 && t < 1.0e7 { return o + d * t; }
        }
        let n = (self.camera.target - self.camera.eye).normalize_or_zero();
        let den = d.dot(n);
        if den.abs() > 1e-6 {
            let t = (self.camera.target - o).dot(n) / den;
            if t > 0.0 { return o + d * t; }
        }
        o + d * self.camera.distance.max(1.0)
    }

    fn pick_free(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Vec3 {
        let (o1, d1) = self.ray_through(sx, sy, ww, wh);
        let p1 = self.ray_ground(o1, d1);
        if let Some((px, py)) = self.project(p1, ww, wh) {
            let dx = px - sx as f32;
            let dy = py - sy as f32;
            if dx * dx + dy * dy < 3600.0 { return self.clamp_to_grid(p1); }
        }
        let (syw, cyw) = self.app.view_yaw.sin_cos();
        let (spw, cpw) = self.app.view_pitch.sin_cos();
        let eye_dir = Vec3::new(cpw * cyw, cpw * syw, spw);
        let view_dir = -eye_dir;
        let right = Vec3::new(-syw, cyw, 0.0);
        let up = {
            let u = eye_dir.cross(right).normalize_or_zero();
            if u.length_squared() < 0.5 { Vec3::Z } else { u }
        };
        let tan_h = (self.camera.fovy * 0.5).tan().max(0.01);
        let nx = (sx as f32 / ww.max(1.0)) * 2.0 - 1.0;
        let ny = 1.0 - (sy as f32 / wh.max(1.0)) * 2.0; 
        let d2 = (view_dir + right * (nx * tan_h * self.camera.aspect.max(0.01)) + up * (ny * tan_h)).normalize();
        let p2 = self.ray_ground(self.camera.eye, d2);
        if let Some((px, py)) = self.project(p2, ww, wh) {
            let dx = px - sx as f32;
            let dy = py - sy as f32;
            if dx * dx + dy * dy < 3600.0 { return self.clamp_to_grid(p2); }
        }
        self.clamp_to_grid(p2)
    }

    fn clamp_to_grid(&self, p: Vec3) -> Vec3 {
        let Some(c) = self.app.clouds.get(self.app.active) else { return p };
        let (mn, mx) = (c.bounds_min, c.bounds_max);
        if p.x >= mn.x && p.x <= mx.x && p.y >= mn.y && p.y <= mx.y { return p; }
        let ext = (mx.x - mn.x).max(mx.y - mn.y).max(1.0);
        let cell = ext / GRID;
        let cx = (((p.x - mn.x) / cell).floor() + 0.5) * cell + mn.x;
        let cy = (((p.y - mn.y) / cell).floor() + 0.5) * cell + mn.y;
        Vec3::new(cx, cy, self.app.ground_z)
    }

    fn pick_point_d(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Option<(Vec3, f32)> {
    let c = self.app.clouds.get(self.app.active)?;
    if c.points.is_empty() { return None; }
    let vp = self.camera.build_view_projection_matrix();
    // Адаптивный шаг: для малых облаков — все точки, для больших — каждые 50_000
    let step = if c.points.len() < 500_000 { 1 } else { (c.points.len() / 50_000).max(1) };
    let mut best: Option<(f32, [f32; 3])> = None;
    for p in c.points.iter().step_by(step) {
        let clip = vp * Vec4::new(p.position[0], p.position[1], p.position[2], 1.0);
        if clip.w <= 0.0 { continue; }
        let px = (clip.x / clip.w * 0.5 + 0.5) * ww;
        let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * wh;
        let dx = px - sx as f32;
        let dy = py - sy as f32;
        let d2 = dx * dx + dy * dy;
        // Радиус привязки: 20px (400 px²) — стандарт для CAD
        if d2 < 400.0 && best.map(|(b, _)| d2 < b).unwrap_or(true) {
            best = Some((d2, p.position));
        }
    }
    best.map(|(d2, p)| (Vec3::from(p), d2))
}

    fn pick_tool(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Vec3 {
        if self.app.snap_enabled {
            if let Some((p, d2)) = self.pick_point_d(sx, sy, ww, wh) {
                if d2 < 400.0 { return p; }
            }
        }
        self.pick_free(sx, sy, ww, wh)
    }

    fn markers_wanted(&self) -> bool {
        match self.app.tool {
            Tool::Navigate => false,
            _ => true,
        }
    }

    fn reset_view_to_scene(&mut self) {
        if let Some((mn, mx)) = self.app.scene_bounds() {
            let center = (mn + mx) * 0.5;
            let size = (mx - mn).length().max(1e-3);
            self.camera.fit(center, size);
        } else if let Some((c, s)) = self.app.fit_all_visible() {
            self.camera.fit(c, s);
        }
    }

    fn collect_markers(&self) -> Vec<Vec3> {
        let mut v: Vec<Vec3> = Vec::new();
        if !self.markers_wanted() { return v; }
        for p in &self.app.picks { v.push(*p); }
        for (a, b) in &self.app.measurements { v.push(*a); v.push(*b); }
        if self.app.select_mode != SelectMode::Frame {
            match &self.app.select_state {
                SelectState::Drawing(pts) | SelectState::Closed(pts) => v.extend(pts.iter().copied()),
                _ => {}
            }
        }
        if let SectionState::Drawing(pts) = &self.app.section_state { v.extend(pts.iter().copied()); }
        if v.len() > 64 { v.truncate(64); }
        v
    }
}

impl ApplicationHandler for State {
    fn resumed(&mut self, _e: &ActiveEventLoop) {
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.window.clone())));
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(es) = &mut self.egui_state { let _ = es.on_window_event(&self.window, &event); }
        let egui_wants = self.egui_context.wants_pointer_input();
        let (ww, wh) = { let s = self.window.inner_size(); (s.width as f32, s.height as f32) };
        
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::HoveredFile(p) => {
                self.app.say(format!("Отпустите: {}", p.file_name().unwrap_or_default().to_string_lossy()));
            }
            WindowEvent::HoveredFileCancelled => { self.app.say("Отмена"); }
            WindowEvent::DroppedFile(p) => { self.app.request_load(p); }
            
            WindowEvent::KeyboardInput { event, .. } => {
                if !event.repeat {
                    if let PhysicalKey::Code(code) = event.physical_key {
                        if event.state == ElementState::Pressed {
                            let ctrl = self.keys.contains(&KeyCode::ControlLeft) || self.keys.contains(&KeyCode::ControlRight);
                            if ctrl && code == KeyCode::KeyZ { self.app.undo(); }
                            else if code == KeyCode::Delete && self.app.auto_plan.edit_mode {
                                crate::auto_plan::edit::on_delete(&mut self.app);
                            }
                            else if code == KeyCode::F2 {
                                self.app.show_props = !self.app.show_props;
                                self.app.say(if self.app.show_props { "Свойства открыты" } else { "Свойства скрыты" });
                            }
							        else if code == KeyCode::F4 {
                                        self.app.show_hcut = true;
                                        self.app.hcut_on = !self.app.hcut_on;
                                        self.app.say(if self.app.hcut_on { "Сечение по высоте включено (F4)" } else { "Сечение по высоте выключено (F4)" });
                                    }
							else if code == KeyCode::F3 {
    if self.app.tool == Tool::Select {
        self.app.tool = Tool::Navigate;
        self.app.say("Режим: Навигация");
    } else {
        self.app.tool = Tool::Select;
        self.app.say("Режим: Выделение");
    }
}
                            let shift_pressed = self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
                            self.app.magnifier.handle_key(
                                code == KeyCode::ArrowLeft,
                                code == KeyCode::ArrowRight,
                                code == KeyCode::ArrowUp,
                                code == KeyCode::ArrowDown,
                                code == KeyCode::Digit0,
                                shift_pressed,
                            );
                            self.keys.insert(code);
                        } else { self.keys.remove(&code); }
                    }
                }
                self.window.request_redraw();
            }

            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor = (position.x, position.y);
                self.app.cursor_screen = Some(egui::pos2(position.x as f32, position.y as f32));
                if self.app.auto_plan.drag_vertex.is_some() {
                    crate::auto_plan::edit::on_move(&mut self.app, position.x as f32, position.y as f32);
                    self.window.request_redraw();
                }
                if self.camera.is_dragging() {
                    self.camera.handle_move(self.last_cursor);
                    self.window.request_redraw();
                }
                let preview = self.app.section_preview.is_some() || self.app.select_preview.is_some();
                let interval = if preview { 40 } else { 100 };
                if self.last_cursor_pick.elapsed().as_millis() > interval {
                    self.last_cursor_pick = Instant::now();
                    let tool_pt = self.pick_tool(position.x, position.y, ww, wh);
                    self.app.cursor_local = Some(tool_pt.to_array());
                    self.app.cursor_world = if self.app.clouds.get(self.app.active).is_some() {
                        let o = self.app.real_offset();
                        Some([
                            tool_pt.x as f64 + o[0],
                            tool_pt.y as f64 + o[1],
                            tool_pt.z as f64 + o[2],
                        ])
                    } else { None };
                    self.app.snap_marker = None;
                    if self.app.tool == Tool::Select && self.app.select_mode == SelectMode::Frame
                        && self.select_lmb_frame_drag {
                        self.app.select_update_preview(tool_pt);
                    }
                    if self.app.section_preview.is_some() { self.app.section_update_frame(tool_pt); }
                    if self.app.select_preview.is_some() { self.app.select_update_preview(tool_pt); }
                }
                if preview && self.last_select_redraw.elapsed().as_millis() > 33 {
                    self.last_select_redraw = Instant::now();
                    self.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pos = self.last_cursor;
                if state == ElementState::Released {
                    if button == MouseButton::Left { self.app.auto_plan.drag_vertex = None; }
                    self.camera.handle_button(button, ElementState::Released, pos);
                    self.select_lmb_press_time = None;
                    self.select_lmb_dragging = false;
                    self.select_orbit_started = false;
                    self.select_lmb_frame_drag = false;
                    self.window.request_redraw();
                }
                if state == ElementState::Pressed {
                    if button == MouseButton::Middle {
                        let now = Instant::now();
                        let dbl = self.last_middle.map(|p| now.duration_since(p).as_millis() < 450).unwrap_or(false);
                        if dbl {
                            self.reset_view_to_scene();
                            self.last_middle = None;
                        } else { self.last_middle = Some(now); self.camera.handle_button(button, state, pos); }
                        self.window.request_redraw();
                    } else if !egui_wants {
                        let edit_captured = self.app.auto_plan.edit_mode
                            && button == MouseButton::Left
                            && crate::auto_plan::edit::on_click(&mut self.app, pos.0 as f32, pos.1 as f32);
                        if edit_captured { self.window.request_redraw(); }
                        else { match self.app.tool {
                            Tool::Navigate => {
                                if button == MouseButton::Left {
                                    let now = Instant::now();
                                    let dbl = self.last_left.map(|p| now.duration_since(p).as_millis() < 400).unwrap_or(false);
                                    if dbl {
                                        let p = self.pick_tool(pos.0, pos.1, ww, wh);
                                        self.camera.set_pivot(p);
                                        self.app.say("Ось вращения установлена (двойной клик)");
                                        self.last_left = None;
                                    } else {
                                        self.last_left = Some(now);
                                        self.camera.handle_button(button, state, pos);
                                    }
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                            Tool::Measure => {
                                if button == MouseButton::Left {
                                    let p = self.pick_tool(pos.0, pos.1, ww, wh);
                                    self.app.add_pick(p);
                                    self.app.snap_marker = None;
                                } else if button == MouseButton::Right {
                                    self.app.clear_measures();
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                            Tool::Section => {
                                if button == MouseButton::Left {
                                    if self.app.section_axis.is_none() { self.app.say("Сначала выберите ось сечения (X/Y/H)"); }
                                    else {
                                        let p = self.pick_tool(pos.0, pos.1, ww, wh);
                                        if self.app.section_preview.is_some() { self.app.section_finish_frame(p); }
                                        else { self.app.section_start_frame(p); }
                                        self.app.snap_marker = None;
                                    }
                                } else if button == MouseButton::Right {
                                    self.app.section_cancel_frame();
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                            Tool::Select => {
                                if button == MouseButton::Left {
                                    let has_sel = matches!(self.app.select_state, SelectState::Frame { .. } | SelectState::Closed(_));
                                    if has_sel {
                                        self.camera.handle_button(button, state, pos);
                                    } else if self.app.select_mode == SelectMode::Frame {
                                        let p = self.pick_tool(pos.0, pos.1, ww, wh);
										self.app.select_add_point(p);
                                        self.app.snap_marker = None;
                                        self.select_lmb_frame_drag = matches!(self.app.select_state, SelectState::Drawing(_));
                                    } else if self.app.select_mode == SelectMode::Polyline {
                                        let p = self.pick_tool(pos.0, pos.1, ww, wh);
										self.app.select_add_point(p);
                                    }
                                } else if button == MouseButton::Right {
                                    if self.app.select_mode == SelectMode::Polyline
                                        && matches!(self.app.select_state, SelectState::Drawing(_)) {
                                        self.app.show_polyline_menu = true;
                                        self.app.polyline_menu_pos = Some((pos.0 as f32, pos.1 as f32));
                                    } else { self.app.select_cancel(); }
                                } else { self.camera.handle_button(button, state, pos); }
                            }
                        } }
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
                self.app.screen_size = [s.width as f32, s.height as f32];
                self.window.request_redraw();
            }
            
            WindowEvent::RedrawRequested => {
                let frame_ms = self.last_frame.elapsed().as_secs_f32() * 1000.0;
                let dt = (frame_ms / 1000.0).clamp(0.001, 0.1);
                self.last_frame = Instant::now();
                let hw = self.render_state.as_ref().map(|r| r.hardware).unwrap_or(false);
                let frac = if hw { 0.80 } else { 0.60 };
                let cap = if hw { 500_000_000.0 } else { 100_000_000.0 };
                let ram_pts = (self.sys.total_memory() as f64 * frac / 28.0) as f32;
                self.budget = ram_pts.clamp(4_000_000.0, cap);
                
                if !self.keys.is_empty() && !self.egui_context.wants_keyboard_input() {
                    let mut speed = (self.camera.distance * 1.5).clamp(0.5, 60.0);
                    if self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight) { speed *= 4.0; }
                    let mv = speed * dt;
                    if self.keys.contains(&KeyCode::KeyW) { self.camera.dolly(mv); }
                    if self.keys.contains(&KeyCode::KeyS) { self.camera.dolly(-mv); }
                    if self.keys.contains(&KeyCode::KeyA) { self.camera.strafe(-mv); }
                    if self.keys.contains(&KeyCode::KeyD) { self.camera.strafe(mv); }
                    if self.keys.contains(&KeyCode::KeyE) { self.camera.lift(mv); }
                    if self.keys.contains(&KeyCode::KeyQ) { self.camera.lift(-mv); }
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
                        ViewCmd::Fit => { if let Some((c, s)) = self.app.fit_all_visible() { self.camera.fit(c, s); } }
                        ViewCmd::FitCloud(i) => { if let Some(c) = self.app.clouds.get(i) { let center = c.center(); let size = c.size().length().max(1.0); self.camera.fit(center, size); } }
                        ViewCmd::Top => self.camera.set_orientation(0.0, 89.0),
                        ViewCmd::Bottom => self.camera.set_orientation(0.0, -89.0),
                        ViewCmd::Front => self.camera.set_orientation(-90.0, 0.0),
                        ViewCmd::Back => self.camera.set_orientation(90.0, 0.0),
                        ViewCmd::Right => self.camera.set_orientation(0.0, 0.0),
                        ViewCmd::Left => self.camera.set_orientation(180.0, 0.0),
                        ViewCmd::Iso => self.camera.set_orientation(45.0, 35.0),
                    }
                }
                
                if let Some(r) = self.app.poll_load() {
    match r {
        Ok(cloud) => {
            let _ = self.app.add_cloud(cloud);
            let idx = self.app.active;
            let (plan, lines_opt, msg) = {
                let d = &self.app.clouds[idx];
                (plan_tiles(&d.points, d.bounds_min, d.bounds_max),
                 if d.lines.is_empty() { None } else { Some(d.lines.clone()) },
                 if d.lines.is_empty() && d.texts.is_empty() {
                     format!("Загружено: {} точек", d.points.len())
                 } else {
                     format!("Загружено: {} точек, {} CAD-линий, {} подписей, {} слоёв",
                         d.points.len(), d.lines.len(), d.texts.len(), d.cad_layers.len())
                 })
            };
            if let Some(rs) = &mut self.render_state {
                rs.add_cloud(plan);
                if lines_opt.is_some() { let v = self.app.visible_cad_lines(idx); rs.set_cloud_lines(idx, &v); }
            }
            self.reset_view_to_scene();
            self.window.request_redraw();
            self.egui_context.request_repaint();
            self.app.say(msg);
        }
        Err(e) => self.app.say(e),
    }
}
                if !self.app.pending_removals.is_empty() {
                    let rem = std::mem::take(&mut self.app.pending_removals);
                    if let Some(rs) = &mut self.render_state { for i in rem { rs.remove_cloud(i); } }
                }
                
                if self.app.plan_lines_dirty {
                    let idx = self.app.active;
                    let v = self.app.visible_cad_lines(idx);
                    if let Some(rs) = &mut self.render_state { rs.set_cloud_lines(idx, &v); }
                    self.app.plan_lines_dirty = false;
                }
                if self.app.cad_lines_dirty {
                    for i in 0..self.app.clouds.len() {
                        let v = self.app.visible_cad_lines(i);
                        if let Some(rs) = &mut self.render_state { rs.set_cloud_lines(i, &v); }
                    }
                    self.app.cad_lines_dirty = false;
                }
                if self.app.cloud_dirty {
                    let idx = self.app.active;
                    if let Some(d) = self.app.clouds.get(idx) {
                        let plan = plan_tiles(&d.points, d.bounds_min, d.bounds_max);
                           let v = self.app.visible_cad_lines(idx);
                           if let Some(rs) = &mut self.render_state { rs.replace_cloud(idx, plan); rs.set_cloud_lines(idx, &v); }
                    }
                    self.app.cloud_dirty = false;
                }
                
                if self.app.replan_all {
                    for i in 0..self.app.clouds.len() {
                        if let Some(d) = self.app.clouds.get(i) {
                            let plan = plan_tiles(&d.points, d.bounds_min, d.bounds_max);
                            let v = self.app.visible_cad_lines(i);
                            if let Some(rs) = &mut self.render_state { rs.replace_cloud(i, plan); rs.set_cloud_lines(i, &v); }
                        }
                    }
                    self.app.replan_all = false;
                }
                
                if self.app.seg_walls_dirty {
                    let idx = self.app.active;
                    let v = self.app.visible_cad_lines(idx);
                    if let Some(rs) = &mut self.render_state { rs.set_cloud_lines(idx, &v); }
                    self.app.seg_walls_dirty = false;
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
                
                if self.app.section_dirty {
                    self.app.compute_section();
                    self.app.section_dirty = false;
                }
                
                if self.app.section_preview_dirty {
                    if let Some(rs) = &mut self.render_state { rs.update_section_preview(self.app.section_preview); }
                    self.app.section_preview_dirty = false;
                }
                
                if self.app.section_line_dirty {
                    let corners = self.app.section_corners();
                    if let Some(rs) = &mut self.render_state { rs.update_section(corners); }
                    self.app.section_line_dirty = false;
                }
                
                if self.app.select_preview_dirty {
                    let rect_mode = self.app.select_mode == SelectMode::Frame;
                    if let Some(rs) = &mut self.render_state { rs.update_select_preview(self.app.select_preview, rect_mode); }
                    self.app.select_preview_dirty = false;
                }
                
                if self.app.select_line_dirty {
                    if let Some(rs) = &mut self.render_state { rs.update_select_line(&self.app.select_state); }
                    self.app.select_line_dirty = false;
                }
                
                let ov = (self.app.active, self.app.show_bounds, self.app.show_octree, self.app.clouds.len());
                if ov != self.ov_key {
                    let b = if self.app.show_bounds || self.app.show_octree {
                        self.app.clouds.get(self.app.active).map(|c| (c.bounds_min, c.bounds_max))
                    } else { None };
                    if let Some(rs) = &mut self.render_state { rs.update_overlay(b, self.app.show_octree); }
                    self.ov_key = ov;
                }
                
                // Screen-space размер маркеров: ~40 пикселей на любом зуме
				let msize = (self.camera.distance * 0.003 * self.app.point_size).clamp(0.05, 2.0);
                let marks = self.collect_markers();
                let tail = marks.last().copied();
                if marks.len() != self.mk_count || tail != self.mk_tail || (msize - self.mk_size).abs() > self.mk_size * 0.08 {
                    if let Some(rs) = &mut self.render_state { rs.update_markers(&marks, msize); }
                    self.mk_count = marks.len();
                    self.mk_tail = tail;
                    self.mk_size = msize;
                }
                
                let snap = self.app.snap_marker;
                if snap != self.snap_last || (msize - self.snap_size).abs() > self.snap_size * 0.08 {
                    if let Some(rs) = &mut self.render_state { rs.update_snap(snap, msize); }
                    self.snap_last = snap;
                    self.snap_size = msize;
                }
                
                if let Some(rs) = &mut self.render_state {
                    rs.set_budget(self.budget);
                    rs.tick_uploads(&self.app.clouds);
                    if rs.pending() > 0 { self.window.request_redraw(); }
                }
                
                self.camera.ortho = self.app.ortho;
                self.app.view_yaw = self.camera.yaw;
                self.app.view_pitch = self.camera.pitch;
                self.app.view_proj = self.camera.build_view_projection_matrix().to_cols_array_2d();
                self.app.camera_distance = self.camera.distance;
                
                let raw = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let out = self.egui_context.run(raw, |ctx| {
                    self.app.ui(ctx);
                    self.app.properties_panel(ctx);
					self.app.hcut_panel(ctx);
                    let avail = ctx.available_rect();
                    self.app.viewcube(ctx, avail);
                });
                
                let po = out.platform_output;
                let shapes = out.shapes;
                let td = out.textures_delta;
                let ppp = out.pixels_per_point;
                self.egui_state.as_mut().unwrap().handle_platform_output(&self.window, po);
                let jobs = self.egui_context.tessellate(shapes, ppp);
                let ws = self.window.inner_size();
                
                if let Some(rs) = &mut self.render_state {
                                   if let Err(e) = rs.render(&self.camera, td, ppp, &jobs,
                        &self.app.visible, self.app.walls_visible, ws.width, ws.height,
                        self.app.point_size, self.app.point_shape,
                        self.app.hcut_uniform().0, self.app.hcut_uniform().1) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) { rs.resize(ws); }
                    }
                    self.app.shown_points = rs.last_shown;
                }
                
                let want_ui = self.egui_context.wants_pointer_input();
                let hide_cursor = self.app.tool != Tool::Navigate && !want_ui;
                self.window.set_cursor_visible(!hide_cursor);
                self.window.request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _e: &ActiveEventLoop) {
        if self.last_frame.elapsed() >= Duration::from_millis(16) { self.window.request_redraw(); }
    }
}

fn main() -> anyhow::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        let _ = std::fs::write("viewer_crash.log", &msg);
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error)
            .set_title("Ошибка").set_description(&msg).show();
    }));
    
    let event_loop = EventLoop::new()?;
    let attrs = Window::default_attributes()
    .with_title(format!(
        "3D Point Cloud Viewer v{} ({} от {})",
        env!("CARGO_PKG_VERSION"), env!("BUILD_NUMBER"), env!("BUILD_DATE")
    ))
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
    
    #[cfg(windows)]
    let attrs = attrs.with_drag_and_drop(true);
    
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(attrs)?);
    
    const ICON_ICO: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icon.ico"));
    if let Ok(icon_dir) = ico::IconDir::read(std::io::Cursor::new(ICON_ICO)) {
        if let Some(entry) = icon_dir.entries().iter().max_by_key(|e| e.width()) {
            if let Ok(img) = entry.decode() {
                if let Ok(winit_icon) = winit::window::Icon::from_rgba(
                    img.rgba_data().to_vec(),
                    img.width() as u32,
                    img.height() as u32,
                ) {
                    window.set_window_icon(Some(winit_icon));
                }
            }
        }
    }
    
    let egui_context = egui::Context::default();
    let egui_state = egui_winit::State::new(
        egui_context.clone(), egui::ViewportId::ROOT, &window,
        Some(window.scale_factor() as f32), None, None,
    );
    
    let mut state = State {
        window, app: app::App::new(), render_state: None, camera: Camera::new(),
        egui_state: Some(egui_state), egui_context,
        last_middle: None, last_left: None, last_cursor: (0.0, 0.0),
        sys: sysinfo::System::new(), last_stats: Instant::now(), last_cursor_pick: Instant::now(),
        keys: HashSet::new(), last_frame: Instant::now(), budget: 6_000_000.0,
        mk_count: 0, mk_size: 0.0, mk_tail: None, snap_last: None, snap_size: 0.0,
        ov_key: (usize::MAX, false, false, 0),
        select_lmb_press_time: None,
        select_lmb_dragging: false,
        select_orbit_started: false,
        select_lmb_frame_drag: false,
        last_select_redraw: Instant::now(),
    };
    
    event_loop.run_app(&mut state)?;
    Ok(())
}
