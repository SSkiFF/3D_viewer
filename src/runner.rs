#![allow(deprecated)]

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
/// Экранный радиус выбора точки облака, пиксели.
const PICK_RADIUS_PX: f32 = 12.0;

#[cfg(target_os = "android")]
#[derive(Default)]
struct TouchTracker {
    points: Vec<(u64, (f64, f64))>,
    pinch: Option<(f64, (f64, f64))>,
}

pub struct State {
    #[cfg(target_os = "android")]
    android_first_resume: Option<std::time::Instant>,
    paused: bool,
    resume_frames: u32,
    window: Option<Arc<Window>>,
    app: crate::app::App,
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
    mk_sig: f32,
    snap_last: Option<Vec3>,
    snap_size: f32,
    ov_key: (usize, bool, bool, usize),
    select_lmb_press_time: Option<Instant>,
    select_lmb_dragging: bool,
    select_orbit_started: bool,
    select_lmb_frame_drag: bool,
    last_select_redraw: Instant,
    georef_press: Option<(f64, f64)>,
    /// Нажатие для выбора точки поиска тайлов кликом по сцене.
    map_pt_press: Option<(f64, f64)>,
    #[cfg(target_os = "android")]
    touch: TouchTracker,
}

impl State {
    fn base() -> Self {
        State {
            window: None,
            app: crate::app::App::new(),
            render_state: None,
            #[cfg(target_os = "android")]
            android_first_resume: None,
            paused: false,
            resume_frames: 0,
            camera: Camera::new(),
            egui_state: None,
            egui_context: egui::Context::default(),
            last_middle: None,
            last_left: None,
            last_cursor: (0.0, 0.0),
            sys: sysinfo::System::new(),
            last_stats: Instant::now(),
            last_cursor_pick: Instant::now(),
            keys: HashSet::new(),
            last_frame: Instant::now(),
            budget: 6_000_000.0,
            mk_count: 0,
            mk_size: 0.0,
            mk_tail: None,
            mk_sig: 0.0,
            snap_last: None,
            snap_size: 0.0,
            ov_key: (usize::MAX, false, false, 0),
            select_lmb_press_time: None,
            select_lmb_dragging: false,
            select_orbit_started: false,
            select_lmb_frame_drag: false,
            last_select_redraw: Instant::now(),
            georef_press: None,
            map_pt_press: None,
            #[cfg(target_os = "android")]
            touch: TouchTracker::default(),
        }
    }

    pub fn new_desktop() -> Self {
        Self::base()
    }

    #[cfg(target_os = "android")]
    pub fn new_mobile() -> Self {
        Self::base()
    }

    fn win(&self) -> &Arc<Window> {
        self.window.as_ref().expect("window not created")
    }

    fn ensure_window(&mut self, e: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let attrs = Window::default_attributes()
            .with_title(format!(
                "3D Point Cloud Viewer v{} ({} от {})",
                env!("CARGO_PKG_VERSION"), env!("BUILD_NUMBER"), env!("BUILD_DATE")
            ))
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));

        #[cfg(windows)]
        let attrs = attrs.with_drag_and_drop(true);

        // Иконка окна (ViewportBuilder::with_icon) — сразу при создании окна.
        let icon_ico: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icon.ico"));
        let mut win_icon: Option<winit::window::Icon> = None;
        if let Ok(icon_dir) = ico::IconDir::read(std::io::Cursor::new(icon_ico)) {
            // Берём самый крупный слой (256×256) для панели задач и заголовка.
            if let Some(entry) = icon_dir.entries().iter().max_by_key(|entry| (entry.width(), entry.height())) {
                if let Ok(img) = entry.decode() {
                    if let Ok(wi) = winit::window::Icon::from_rgba(
                        img.rgba_data().to_vec(),
                        img.width() as u32,
                        img.height() as u32,
                    ) {
                        win_icon = Some(wi);
                    }
                }
            }
        }

        let attrs = if let Some(icon) = win_icon {
            attrs.with_window_icon(Some(icon))
        } else {
            attrs
        };

        #[allow(deprecated)]
        let window = Arc::new(e.create_window(attrs).expect("create window"));

        #[cfg(target_os = "windows")]
        apply_windows_icon(&window);

        #[cfg(target_os = "android")]
        {
            // Автоматическое масштабирование интерфейса под экран смартфона/планшета:
            // размеры egui задаются в логических точках (dp), поэтому подгоняем
            // масштаб так, чтобы короткая сторона экрана была примерно 400 dp.
            let s = window.inner_size();
            let sf = (window.scale_factor() as f32).max(0.1);
            let short = (s.width as f32 / sf).min(s.height as f32 / sf);
            if short > 1.0 {
                let zoom = (short / 400.0).clamp(0.6, 1.2);
                self.egui_context.set_zoom_factor(zoom);
            }
        }

        let egui_state = egui_winit::State::new(
            self.egui_context.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        self.egui_state = Some(egui_state);
        self.window = Some(window);
    }

    #[cfg(target_os = "android")]
    fn handle_touch(&mut self, touch: &winit::event::Touch, egui_wants: bool) {
        use winit::event::TouchPhase;
        let pos = (touch.location.x, touch.location.y);
        let ppp = (self.win().scale_factor() as f32).max(0.1);
        let logical = egui::pos2(touch.location.x as f32 / ppp, touch.location.y as f32 / ppp);
        let (ww, wh) = { let s = self.win().inner_size(); (s.width as f32, s.height as f32) };
        match touch.phase {
            TouchPhase::Started => {
                // Виртуальный курсор: касание шайбы в правом нижнем углу захватывает её.
                let captured = crate::virtual_cursor::on_touch_start(touch.id, logical);
                self.touch.points.retain(|(id, _)| *id != touch.id);
                if !captured {
                    self.touch.points.push((touch.id, pos));
                }
                self.touch.pinch = None;
            }
            TouchPhase::Moved => {
                if crate::virtual_cursor::on_touch_move(touch.id, logical)
                    || crate::virtual_cursor::is_captured(touch.id)
                {
                    if let Some(tip) = crate::virtual_cursor::tip_pos() {
                        let tx = (tip.x * ppp) as f64;
                        let ty = (tip.y * ppp) as f64;
                        self.last_cursor = (tx, ty);
                        self.app.cursor_screen = Some(tip);
                        if !crate::virtual_cursor::is_parked() {
                            let tool_pt = self.pick_tool(tx, ty, ww, wh);
                            self.app.cursor_local = Some(tool_pt.to_array());
                            self.app.cursor_world = self.cursor_world_of(tool_pt);
                        }
                    }
                    self.win().request_redraw();
                    return;
                }
                if let Some(p) = self.touch.points.iter_mut().find(|(id, _)| *id == touch.id) {
                    let prev = p.1;
                    p.1 = pos;
                    if !egui_wants {
                        if self.touch.points.len() == 1 {
                            // Один палец — вращение (орбита)
                            self.camera.orbit_by((pos.0 - prev.0) as f32, (pos.1 - prev.1) as f32);
                        } else if self.touch.points.len() >= 2 {
                            // Два пальца — щипок (зум) и панорамирование
                            let a = self.touch.points[0].1;
                            let b = self.touch.points[1].1;
                            let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                            let dist = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt().max(1.0);
                            if let Some((prev_dist, prev_mid)) = self.touch.pinch {
                                if prev_dist > 1.0 && dist > 1.0 {
                                    self.camera.zoom_by((prev_dist / dist) as f32);
                                }
                                self.camera.pan_pixels(
                                    (mid.0 - prev_mid.0) as f32,
                                    (mid.1 - prev_mid.1) as f32,
                                );
                            }
                            self.touch.pinch = Some((dist, mid));
                        }
                    }
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if touch.phase == TouchPhase::Cancelled {
                    crate::virtual_cursor::cancel_touch(touch.id);
                } else if let Some(click) = crate::virtual_cursor::on_touch_end(touch.id, logical) {
                    // Клик кончиком стрелки: одиночный = элементарный клик,
                    // двойной = центрирование/фокус на объекте под стрелкой.
                    if let Some(tip) = crate::virtual_cursor::tip_pos() {
                        let tx = (tip.x * ppp) as f64;
                        let ty = (tip.y * ppp) as f64;
                        self.last_cursor = (tx, ty);
                        self.app.cursor_screen = Some(tip);
                        let p = self.pick_tool(tx, ty, ww, wh);
                        match click {
                            crate::virtual_cursor::ClickKind::Single => {
                                match self.app.tool {
                                    Tool::Measure => { self.app.add_pick(p); }
                                    Tool::Navigate => {
                                        self.camera.set_pivot(p);
                                        self.app.say("Ось вращения установлена (курсор)");
                                    }
                                    _ => {
                                        if self.app.snap_enabled {
                                            self.app.snap_marker = Some(p);
                                        }
                                    }
                                }
                            }
                            crate::virtual_cursor::ClickKind::Double => {
                                self.camera.set_pivot(p);
                                self.app.say("Фокус на точке под курсором (двойной клик)");
                            }
                        }
                    }
                }
                self.touch.points.retain(|(id, _)| *id != touch.id);
                self.touch.pinch = None;
                self.win().request_redraw();
            }
        }
    }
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

    /// Координаты курсора в реальных метрах. Ни одна компонента не должна быть
    /// inf/NaN (плоский КПТ/CAD без Z): битую приводим к 0.0.
    fn cursor_world_of(&self, tool_pt: Vec3) -> Option<[f64; 3]> {
        self.app.clouds.get(self.app.active)?;
        let o = self.app.real_offset();
        let fin = |v: f64| -> f64 { if v.is_finite() { v } else { 0.0 } };
        Some([
            fin(tool_pt.x as f64 + o[0]),
            fin(tool_pt.y as f64 + o[1]),
            fin(tool_pt.z as f64 + o[2]),
        ])
    }

    fn ray_ground(&self, o: Vec3, d: Vec3) -> Vec3 {
        let gz = if self.app.ground_z.is_finite() { self.app.ground_z } else { 0.0 };
        if d.z.abs() > 1e-5 {
            let t = (gz - o.z) / d.z;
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
        if !p.is_finite() {
            // Битая точка (плоский КПТ/CAD): отдаём центр габаритов на Z плоскости.
            let gz = if self.app.ground_z.is_finite() { self.app.ground_z } else { 0.0 };
            let cx = if (mn.x + mx.x).is_finite() { (mn.x + mx.x) * 0.5 } else { 0.0 };
            let cy = if (mn.y + mx.y).is_finite() { (mn.y + mx.y) * 0.5 } else { 0.0 };
            return Vec3::new(cx, cy, gz);
        }
        if p.x >= mn.x && p.x <= mx.x && p.y >= mn.y && p.y <= mx.y {
            return Vec3::new(p.x, p.y, if p.z.is_finite() { p.z } else { c.bounds_min.z });
        }
        let ext = (mx.x - mn.x).max(mx.y - mn.y).max(1.0);
        let cell = ext / GRID;
        let cx = (((p.x - mn.x) / cell).floor() + 0.5) * cell + mn.x;
        let cy = (((p.y - mn.y) / cell).floor() + 0.5) * cell + mn.y;
        let gz = if self.app.ground_z.is_finite() { self.app.ground_z } else { c.bounds_min.z };
        Vec3::new(cx, cy, if gz.is_finite() { gz } else { 0.0 })
    }

    /// Ближайшая к курсору точка облака. Точки всех видимых облаков
    /// проецируются той же матрицей ViewProj и в том же (уже сдвинутом на
    /// global_offset) пространстве, что и при рендере. Точки за камерой
    /// отбрасываются, а среди попавших в экранный радиус выбирается самая
    /// близкая по глубине — видимая поверхность облака под курсором.
    fn pick_point_d(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Option<(Vec3, f32)> {
        self.pick_point_r(sx, sy, ww, wh, PICK_RADIUS_PX)
    }

    fn pick_point_r(&self, sx: f64, sy: f64, ww: f32, wh: f32, radius: f32) -> Option<(Vec3, f32)> {
        let vp = self.camera.build_view_projection_matrix();
        let fwd = (self.camera.target - self.camera.eye).normalize_or_zero();
        let r2 = radius * radius;
        let mut best: Option<(f32, f32, [f32; 3])> = None;
        for (ci, c) in self.app.clouds.iter().enumerate() {
            if !self.app.visible.get(ci).copied().unwrap_or(true) || c.points.is_empty() {
                continue;
            }
            let step = if c.points.len() < 500_000 {
                1
            } else {
                (c.points.len() / 50_000).max(1)
            };
            for p in c.points.iter().step_by(step) {
                let pos = Vec3::from(p.position);
                let clip = vp * Vec4::new(pos.x, pos.y, pos.z, 1.0);
                if clip.w <= 0.0 || clip.z / clip.w < 0.0 {
                    continue;
                }
                let depth = (pos - self.camera.eye).dot(fwd);
                if depth <= 0.0 {
                    continue;
                }
                let px = (clip.x / clip.w * 0.5 + 0.5) * ww;
                let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * wh;
                let dx = px - sx as f32;
                let dy = py - sy as f32;
                let d2 = dx * dx + dy * dy;
                if d2 > r2 {
                    continue;
                }
                let better = match best {
                    Some((bd2, bdepth, _)) => {
                        depth < bdepth - 1e-3 || ((depth - bdepth).abs() <= 1e-3 && d2 < bd2)
                    }
                    None => true,
                };
                if better {
                    best = Some((d2, depth, p.position));
                }
            }
        }
        best.map(|(d2, _, p)| (Vec3::from(p), d2))
    }

    fn snap_georef(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Option<Vec3> {
        let cloud = self.pick_point_d(sx, sy, ww, wh);
        // В режиме исходных точек облако имеет приоритет: клик по облаку не
        // должен «прилипать» к вершине чертежа на другой высоте.
        if !self.app.georef.pick_target {
            if let Some((p, _)) = cloud {
                return Some(p);
            }
        }
        let vp = self.camera.build_view_projection_matrix();
        let r = self.app.georef.snap_radius.max(1.0);
        let r2 = r * r;
        let mut best: Option<(f32, [f32; 3])> = None;
        let consider = |pos: [f32; 3], best: &mut Option<(f32, [f32; 3])>| {
            let clip = vp * Vec4::new(pos[0], pos[1], pos[2], 1.0);
            if clip.w <= 0.0 {
                return;
            }
            let px = (clip.x / clip.w * 0.5 + 0.5) * ww;
            let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * wh;
            let dx = px - sx as f32;
            let dy = py - sy as f32;
            let d2 = dx * dx + dy * dy;
            if d2 <= r2 && best.map(|(b, _)| d2 < b).unwrap_or(true) {
                *best = Some((d2, pos));
            }
        };
        // Вершины линий/полилиний загруженных DWG/DXF (сцены, уже с global_offset).
        for (i, c) in self.app.clouds.iter().enumerate() {
            if !self.app.visible.get(i).copied().unwrap_or(true) {
                continue;
            }
            for l in &c.lines {
                consider(l.start, &mut best);
                consider(l.end, &mut best);
            }
        }
        if let Some((p, d2)) = cloud {
            if best.map(|(b, _)| d2 < b).unwrap_or(true) {
                best = Some((d2, p.to_array()));
            }
        }
        best.map(|(_, p)| Vec3::from(p))
    }

    /// Пересечение луча камеры с плоскостью загруженной подложки: точные
    /// реальные координаты под курсором (для привязки по углам зданий и границам).
    fn pick_map_plane(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Option<Vec3> {
        let (o, d) = self.ray_through(sx, sy, ww, wh);
        if d.z.abs() < 1e-6 {
            return None;
        }
        let off = self.app.real_offset();
        let eye = self.camera.eye;
        let fwd = (self.camera.target - self.camera.eye).normalize_or_zero();
        let mut best: Option<(f32, Vec3)> = None;
        let mut hit = |plane_z: f64, bounds: Option<((f64, f64), (f64, f64))>| {
            let zl = (plane_z - off[2]) as f32;
            let t = (zl - o.z) / d.z;
            if t <= 0.0 {
                return;
            }
            let p = o + d * t;
            if let Some((mn, mx)) = bounds {
                let x = p.x as f64 + off[0];
                let y = p.y as f64 + off[1];
                if x < mn.0 || x > mx.0 || y < mn.1 || y > mx.1 {
                    return;
                }
            }
            let depth = (p - eye).dot(fwd);
            if depth <= 0.0 {
                return;
            }
            if best.map(|(b, _)| depth < b).unwrap_or(true) {
                best = Some((depth, p));
            }
        };
        for inst in &self.app.map.instances {
            if !inst.visible || inst.source == crate::map_tiles::MapSource::Off {
                continue;
            }
            let mn = (inst.center.0 - inst.half.0, inst.center.1 - inst.half.1);
            let mx = (inst.center.0 + inst.half.0, inst.center.1 + inst.half.1);
            hit(inst.z, Some((mn, mx)));
        }
        if self.app.map.is_on() {
            hit(self.app.map.z_height as f64, None);
        }
        best.map(|(_, p)| p)
    }

    fn pick_georef_point(&self, sx: f64, sy: f64, ww: f32, wh: f32) -> Vec3 {
        // В режиме целевых точек клик по подложке читает координаты её плоскости.
        if self.app.georef.pick_target {
            if let Some(p) = self.pick_map_plane(sx, sy, ww, wh) {
                return p;
            }
        }
        if self.app.georef.snap {
            if let Some(p) = self.snap_georef(sx, sy, ww, wh) {
                return p;
            }
        }
        // В радиусе курсора точки нет — берём ближайшую точку облака с запасом,
        // иначе координата «улетает» на плоскость земли.
        if let Some((p, _)) = self.pick_point_r(sx, sy, ww, wh, PICK_RADIUS_PX * 3.0) {
            if !self.app.georef.pick_target {
                return p;
            }
        }
        if let Some((p, _)) = self.pick_point_d(sx, sy, ww, wh) {
            return p;
        }
        self.pick_tool(sx, sy, ww, wh)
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
        if !self.markers_wanted() && !self.app.wall_patch_mode && self.app.wall_patch_points.is_empty()
            && !self.app.georef.open
        {
            return v;
        }
        for p in &self.app.wall_patch_points { v.push(Vec3::from(*p)); }
        for p in &self.app.picks { v.push(*p); }
        for (a, b) in &self.app.measurements { v.push(*a); v.push(*b); }
        if self.app.select_mode != SelectMode::Frame {
            match &self.app.select_state {
                SelectState::Drawing(pts) | SelectState::Closed(pts) => v.extend(pts.iter().copied()),
                _ => {}
            }
        }
        if let SectionState::Drawing(pts) = &self.app.section_state { v.extend(pts.iter().copied()); }
        if self.app.georef.open {
            let o = self.app.real_offset();
            for p in &self.app.georef.points {
                if p.has_cloud {
                    v.push(Vec3::new(
                        (p.cloud[0] - o[0]) as f32,
                        (p.cloud[1] - o[1]) as f32,
                        (p.cloud[2] - o[2]) as f32,
                    ));
                }
            }
        }
        if v.len() > 128 { v.truncate(128); }
        v
    }
}

impl ApplicationHandler for State {
    fn resumed(&mut self, e: &ActiveEventLoop) {
        self.ensure_window(e);
        let ws = self.win().inner_size();
        if self.render_state.is_none() {
            self.render_state = Some(pollster::block_on(RenderState::new(self.win().clone())));
        } else if self.resume_frames > 0 || self.paused {
            // Возврат из фона: пересоздаём surface из текущего окна и конфигурируем заново.
            let win = self.win().clone();
            if let Some(rs) = &mut self.render_state { rs.recreate_surface(win, ws); }
        } else if let Some(rs) = &mut self.render_state { rs.resize(ws); }
        self.paused = false;
        self.resume_frames = 10;
        self.camera.aspect = ws.width as f32 / ws.height.max(1) as f32;
        self.app.screen_size = [ws.width as f32, ws.height as f32];
        #[cfg(target_os = "android")]
        {
            crate::android_native::keep_screen_on();
            crate::android_native::poll_intent_file();
            self.app.resume_frames = 10;
            self.egui_context.request_repaint();
        }
        self.win().request_redraw();
        #[cfg(target_os = "android")]
        {
            // Запрос «Доступ ко всем файлам» отложенно (~2 c после первого кадра),
            // чтобы не ронять NativeActivity на старой прошивке (EFT T2).
            if self.android_first_resume.is_none() {
                self.android_first_resume = Some(std::time::Instant::now());
            } else if let Some(t) = self.android_first_resume {
                if t.elapsed().as_secs_f32() >= 2.0 {
                    crate::android_native::maybe_request_all_files_safely();
                    self.android_first_resume = Some(std::time::Instant::now() + std::time::Duration::from_secs(3600));
                }
            }
        }
        self.win().request_redraw();
    }

    fn suspended(&mut self, _e: &ActiveEventLoop) {
        // На Android поверхность теряется при сворачивании. НЕ уничтожаем RenderState
        // (иначе теряются загруженные тайлы/ресурсы и экран остаётся пустым) —
        // лишь ставим флаг паузы рендера, а surface пересоздаём в resumed().
        self.paused = true;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if self.window.is_none() {
            if event == WindowEvent::CloseRequested { event_loop.exit(); }
            return;
        }
        let win = self.win().clone();
        if let Some(es) = &mut self.egui_state { let _ = es.on_window_event(&win, &event); }
        let egui_wants = self.egui_context.wants_pointer_input();
        let (ww, wh) = { let s = self.win().inner_size(); (s.width as f32, s.height as f32) };

        #[cfg(target_os = "android")]
        if let WindowEvent::Touch(touch) = &event {
            self.handle_touch(touch, egui_wants);
            self.win().request_redraw();
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                if self.app.exit_prompt.choice.is_some() {
                    event_loop.exit();
                    return;
                }
                let has_scene = !self.app.clouds.is_empty()
                    || self.app.has_unsaved_changes
                    || !self.app.walls.is_empty();
                if has_scene {
                    if !self.app.exit_prompt.open {
                        self.app.exit_prompt.open = true;
                        self.app.exit_prompt.choice = None;
                        self.app.say("Подтвердите выход из программы");
                    }
                    // Отменяем немедленное закрытие — покажем модальный диалог.
                    self.egui_context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                } else {
                    event_loop.exit();
                }
            }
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
                            if ctrl && code == KeyCode::KeyZ && !self.app.license.is_locked() { self.app.undo(); }
                            else if code == KeyCode::Delete && !self.app.license.is_locked() {
                                let wants_kb = self.egui_context.wants_keyboard_input();
                                if !wants_kb || self.app.auto_plan.edit_mode {
                                    if self.app.auto_plan.edit_mode {
                                        crate::auto_plan::edit::on_delete(&mut self.app);
                                    } else {
                                        self.app.handle_delete_key();
                                    }
                                }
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
                self.win().request_redraw();
            }

            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor = (position.x, position.y);
                self.app.cursor_screen = Some(egui::pos2(position.x as f32, position.y as f32));
                if self.app.auto_plan.drag_vertex.is_some() {
                    crate::auto_plan::edit::on_move(&mut self.app, position.x as f32, position.y as f32);
                    self.win().request_redraw();
                }
                if self.camera.is_dragging() {
                    self.camera.handle_move(self.last_cursor);
                    self.win().request_redraw();
                }
                let preview = self.app.section_preview.is_some() || self.app.select_preview.is_some();
                let interval = if preview { 40 } else { 100 };
                if self.last_cursor_pick.elapsed().as_millis() > interval {
                    self.last_cursor_pick = Instant::now();
                    let tool_pt = self.pick_tool(position.x, position.y, ww, wh);
                    self.app.cursor_local = Some(tool_pt.to_array());
                    self.app.cursor_world = self.cursor_world_of(tool_pt);
                    self.app.snap_marker = None;
                    if self.app.georef.open && self.app.georef.picking {
                        let snapped = if self.app.georef.snap {
                            self.snap_georef(position.x as f64, position.y as f64, ww, wh)
                        } else {
                            self.pick_point_d(position.x as f64, position.y as f64, ww, wh)
                                .map(|(p, _)| p)
                        };
                        self.app.snap_marker = snapped;
                    }
                    if self.app.tool == Tool::Select && self.app.select_mode == SelectMode::Frame
                        && self.select_lmb_frame_drag {
                        self.app.select_update_preview(tool_pt);
                    }
                    if self.app.section_preview.is_some() { self.app.section_update_frame(tool_pt); }
                    if self.app.select_preview.is_some() { self.app.select_update_preview(tool_pt); }
                }
                if preview && self.last_select_redraw.elapsed().as_millis() > 33 {
                    self.last_select_redraw = Instant::now();
                    self.win().request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let pos = self.last_cursor;
                if state == ElementState::Released {
                    if button == MouseButton::Left {
                        if let Some(start) = self.map_pt_press.take() {
                            let dx = pos.0 - start.0;
                            let dy = pos.1 - start.1;
                            if dx * dx + dy * dy < 25.0 {
                                let p = self.pick_tool(pos.0, pos.1, ww, wh);
                                let o = self.app.real_offset();
                                let ex = p.x as f64 + o[0];
                                let ny = p.y as f64 + o[1];
                                let m = &mut self.app.map;
                                m.coord_x = ex;
                                m.coord_y = ny;
                                let (lat, lon) = m.xy_to_latlon(ex, ny);
                                m.coord_lat = lat;
                                m.coord_lon = lon;
                                m.pt_pick = false;
                                m.status = Some(format!(
                                    "Точка для тайлов: МСК X={:.2} Y={:.2}; WGS84 {:.6}, {:.6}",
                                    ex, ny, lat, lon
                                ));
                                self.app.say(format!(
                                    "Точка поиска тайлов: X={:.2}, Y={:.2} (WGS84 {:.6}, {:.6})",
                                    ex, ny, lat, lon
                                ));
                            }
                            self.win().request_redraw();
                            return;
                        }
                        if let Some(start) = self.georef_press.take() {
                            let dx = pos.0 - start.0;
                            let dy = pos.1 - start.1;
                            if dx * dx + dy * dy < 25.0 {
                                let p = self.pick_georef_point(pos.0, pos.1, ww, wh);
                                let o = self.app.real_offset();
                                let world = [
                                    p.x as f64 + o[0],
                                    p.y as f64 + o[1],
                                    p.z as f64 + o[2],
                                ];
                                let row = self.app.georef.active + 1;
                                self.app.snap_marker = Some(p);
                                if self.app.georef.pick_target {
                                    self.app.georef.set_target_point(world);
                                    self.app.say(format!("Целевая точка {} записана", row));
                                } else {
                                    self.app.georef.set_cloud_point(world);
                                    self.app.say(format!("Исходная точка {} записана", row));
                                }
                            }
                            self.win().request_redraw();
                            return;
                        }
                    }
                    if button == MouseButton::Left { self.app.auto_plan.drag_vertex = None; }
                    self.camera.handle_button(button, ElementState::Released, pos);
                    self.select_lmb_press_time = None;
                    self.select_lmb_dragging = false;
                    self.select_orbit_started = false;
                    self.select_lmb_frame_drag = false;
                    self.win().request_redraw();
                }
                if state == ElementState::Pressed {
                    if button == MouseButton::Left && !egui_wants && self.app.map.pt_pick {
                        self.map_pt_press = Some(pos);
                        self.win().request_redraw();
                        return;
                    }
                    if button == MouseButton::Left
                        && !egui_wants
                        && self.app.georef.open
                        && self.app.georef.picking
                    {
                        self.georef_press = Some(pos);
                        self.win().request_redraw();
                        return;
                    }
                    if button == MouseButton::Middle {
                        let now = Instant::now();
                        let dbl = self.last_middle.map(|p| now.duration_since(p).as_millis() < 450).unwrap_or(false);
                        if dbl {
                            self.reset_view_to_scene();
                            self.last_middle = None;
                        } else { self.last_middle = Some(now); self.camera.handle_button(button, state, pos); }
                        self.win().request_redraw();
                    } else if !egui_wants {
                        let edit_captured = self.app.auto_plan.edit_mode
                            && button == MouseButton::Left
                            && crate::auto_plan::edit::on_click(&mut self.app, pos.0 as f32, pos.1 as f32);
                        if edit_captured { self.win().request_redraw(); }
                        else if self.app.wall_patch_mode && button == MouseButton::Left {
                            let p = self.pick_tool(pos.0, pos.1, ww, wh);
                            self.app.add_wall_patch_point(p);
                            self.app.snap_marker = None;
                            self.win().request_redraw();
                        }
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
                self.win().request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !egui_wants { self.camera.handle_scroll(delta); self.win().request_redraw(); }
            }
            
            WindowEvent::Resized(s) => {
                if let Some(rs) = &mut self.render_state { rs.resize(s); }
                self.camera.aspect = s.width as f32 / s.height.max(1) as f32;
                self.app.screen_size = [s.width as f32, s.height as f32];
                self.win().request_redraw();
            }
            
            WindowEvent::RedrawRequested => {
                if self.paused { return; }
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
                        ViewCmd::FitBox(c, size) => { self.camera.fit(Vec3::from(c), size.max(1.0)); }
                        ViewCmd::Top => self.camera.set_orientation(0.0, 89.0),
                        ViewCmd::Bottom => self.camera.set_orientation(0.0, -89.0),
                        ViewCmd::Front => self.camera.set_orientation(-90.0, 0.0),
                        ViewCmd::Back => self.camera.set_orientation(90.0, 0.0),
                        ViewCmd::Right => self.camera.set_orientation(0.0, 0.0),
                        ViewCmd::Left => self.camera.set_orientation(180.0, 0.0),
                        ViewCmd::Iso => self.camera.set_orientation(45.0, 35.0),
                    }
                }
                
                self.app.poll_georef_apply();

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
                     let loaded = d.points.len();
                     let total = d.source_total_points;
                     if total > loaded && total > 0 {
                         let loaded_m = loaded as f64 / 1_000_000.0;
                         let total_m = total as f64 / 1_000_000.0;
                         format!("Загружено {:.1} млн точек (из {:.1} млн в файле)", loaded_m, total_m)
                     } else {
                         format!("Загружено: {} точек", loaded)
                     }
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
            // Финальные плоскости отсечения по всему облаку (против Z-fighting на мобильном GPU).
            if let Some((mn, mx)) = self.app.scene_bounds() {
                let extent = (mx - mn).length().max(1.0);
                self.camera.znear = (extent * 0.0005).max(0.05);
                self.camera.zfar = (extent * 20.0).max(5000.0);
            }
            self.win().request_redraw();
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
                let sig = marks.iter().fold(0.0f32, |a, v| a + v.x + v.y * 2.0 + v.z * 3.0);
                if marks.len() != self.mk_count
                    || tail != self.mk_tail
                    || (sig - self.mk_sig).abs() > 1e-3
                    || (msize - self.mk_size).abs() > self.mk_size * 0.08
                {
                    if let Some(rs) = &mut self.render_state { rs.update_markers(&marks, msize); }
                    self.mk_count = marks.len();
                    self.mk_tail = tail;
                    self.mk_sig = sig;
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
                    if rs.pending() > 0 { self.win().request_redraw(); }
                }

                if self.app.mesh_dirty {
                    let (tris, colors) = self.app.project_mesh_geometry();
                    if let Some(rs) = &mut self.render_state {
                        if tris.is_empty() { rs.clear_project_mesh(); } else { rs.set_project_mesh(&tris, &colors); }
                    }
                    self.app.mesh_dirty = false;
                }

                if self.app.smooth_preview_dirty {
                    if let Some(rs) = &mut self.render_state {
                        let mut mesh = self.app.smooth_preview_mesh.clone();
                        let mut colors = self.app.smooth_preview_colors.clone();
                        if colors.len() == mesh.len() * 3 {
                            for &ti in &self.app.selected_triangles {
                                if ti * 3 + 2 < colors.len() {
                                    for k in 0..3 { colors[ti * 3 + k] = [1.0, 0.45, 0.05]; }
                                }
                            }
                        }
                        let contour = self.app.wall_patch_points.clone();
                        if self.app.show_smooth_preview && !mesh.is_empty() {
                            rs.set_preview_mesh(&mesh, &colors, &contour);
                        } else {
                            rs.clear_preview_mesh();
                        }
                    }
                    self.app.smooth_preview_dirty = false;
                }
                
                self.camera.ortho = self.app.ortho;
                self.app.view_yaw = self.camera.yaw;
                self.app.view_pitch = self.camera.pitch;
                self.app.view_proj = self.camera.build_view_projection_matrix().to_cols_array_2d();
                self.app.camera_distance = self.camera.distance;
                
                #[cfg(target_os = "android")]
                if let Some(p) = crate::android_native::take_open_file_path() {
                    self.app.request_load(p);
                }
                #[cfg(target_os = "android")]
                if let Some(p) = crate::android_native::take_pending_file() {
                    self.app.request_load(p);
                }
                #[cfg(target_os = "android")]
                if let Some((fd, name)) = crate::android_native::take_open_file_fd() {
                    self.app.request_load_fd(fd, name);
                }
                if !crate::virtual_cursor::is_parked() {
                    self.egui_context.request_repaint();
                }
                if let Some(click) = crate::virtual_cursor::take_click() {
                    if let Some(tip) = crate::virtual_cursor::tip_pos() {
                        let ppp = (self.win().scale_factor() as f32).max(0.1);
                        let (ww, wh) = { let s = self.win().inner_size(); (s.width as f32, s.height as f32) };
                        let tx = (tip.x * ppp) as f64;
                        let ty = (tip.y * ppp) as f64;
                        self.last_cursor = (tx, ty);
                        self.app.cursor_screen = Some(tip);
                        let p = self.pick_tool(tx, ty, ww, wh);
                        match click {
                            crate::virtual_cursor::ClickKind::Single => match self.app.tool {
                                Tool::Measure => { self.app.add_pick(p); }
                                Tool::Navigate => {
                                    self.camera.set_pivot(p);
                                    self.app.say("Ось вращения установлена (курсор)");
                                }
                                _ => {
                                    if self.app.snap_enabled { self.app.snap_marker = Some(p); }
                                }
                            },
                            crate::virtual_cursor::ClickKind::Double => {
                                self.camera.set_pivot(p);
                                self.app.say("Фокус на точке под курсором (двойной клик)");
                            }
                        }
                        self.win().request_redraw();
                    }
                }
                let win = self.win().clone();
                let raw = self.egui_state.as_mut().unwrap().take_egui_input(&win);
                let out = self.egui_context.run(raw, |ctx| {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        let has_scene = !self.app.clouds.is_empty()
                            || self.app.has_unsaved_changes
                            || !self.app.walls.is_empty();
                        if has_scene && self.app.exit_prompt.choice.is_none() {
                            self.app.exit_prompt.open = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        } else if self.app.exit_prompt.choice.is_none() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    let map_vp = self.camera.build_view_projection_matrix().to_cols_array_2d();
                    self.app.map_view = Some(crate::map_tiles::MapView { vp: map_vp });
                    // Центр взгляда камеры в реальных координатах: по нему окно
                    // подгрузки тайлов на высоких зумах скользит за камерой.
                    let off = self.app.real_offset();
                    let t = self.camera.target;
                    if t.x.is_finite() && t.y.is_finite() {
                        self.app.map.view_center =
                            Some((t.x as f64 + off[0], t.y as f64 + off[1]));
                    }
                    self.app.ui(ctx);
                    if !self.app.is_mobile {
                        self.app.properties_panel(ctx);
                        self.app.hcut_panel(ctx);
                    }
                    let avail = ctx.available_rect();
                    self.app.viewcube(ctx, avail);
                    // Гизмо осей X/Y/Z: клик по оси — вид вдоль этой оси.
                    self.app.axis_gizmo(ctx, avail);
                });
                
                let po = out.platform_output;
                let shapes = out.shapes;
                let td = out.textures_delta;
                let ppp = out.pixels_per_point;
                self.app.ui_ppp = ppp;
                // Обрабатываем команды вьюпорта (включая Close / CancelClose).
                let mut close_now = false;
                for (_id, vo) in out.viewport_output.iter() {
                    for cmd in &vo.commands {
                        match cmd {
                            egui::ViewportCommand::Close => close_now = true,
                            egui::ViewportCommand::CancelClose => { close_now = false; }
                            _ => {}
                        }
                    }
                }
                self.egui_state.as_mut().unwrap().handle_platform_output(&win, po);
                let jobs = self.egui_context.tessellate(shapes, ppp);
                let ws = self.win().inner_size();
                if ws.width == 0 || ws.height == 0 { return; }
                let mut vis = self.app.visible.clone();
                if self.app.smooth_preview_ready && !self.app.show_smooth_points {
                    for v in vis.iter_mut() { *v = false; }
                }
                
                let win_for_surface = self.win().clone();
                let mut surface_lost = false;
                if let Some(rs) = &mut self.render_state {
                    // Подложка карты: при «Выкл» проход отрисовки пропускается,
                    // GPU-тайлы освобождаются, запоздавшие загрузки отбрасываются.
                    let map_on = self.app.map.is_on() || self.app.map.pkk;
                    rs.map_epoch(self.app.map.gpu_epoch);
                    rs.set_map_enabled(map_on);
                    if map_on {
                        for (key, w, h, data) in self.app.map.gpu_tiles.drain(..) {
                            rs.set_map_texture(key, w, h, &data);
                        }
                        rs.set_map_quads(&self.app.map.gpu_quads);
                    } else {
                        self.app.map.gpu_tiles.clear();
                        rs.set_map_quads(&[]);
                    }
                    if let Err(e) = rs.render(&self.camera, td, ppp, &jobs,
                        &vis, self.app.walls_visible, ws.width, ws.height,
                        self.app.point_size, self.app.point_shape,
                        self.app.hcut_uniform().0, self.app.hcut_uniform().1) {
                        if matches!(e, wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) {
                            surface_lost = true;
                        }
                    }
                    self.app.shown_points = rs.last_shown;
                }
                if surface_lost {
                    if let Some(rs) = &mut self.render_state {
                        rs.recreate_surface(win_for_surface.clone(), ws);
                    }
                }
                
                if let Some(choice) = self.app.exit_prompt.choice.take() {
                    self.app.exit_prompt.open = false;
                    match choice {
                        crate::task_guard::ExitChoice::Save => {
                            let ok = self.app.save_visible_scene();
                            if ok {
                                event_loop.exit();
                            } else {
                                self.app.say("Сохранение отменено — выход остановлен");
                            }
                        }
                        crate::task_guard::ExitChoice::DontSave => {
                            event_loop.exit();
                        }
                        crate::task_guard::ExitChoice::Cancel => {
                            self.app.say("Выход отменён");
                        }
                    }
                }
                if close_now && self.app.exit_prompt.choice.is_none() {
                    event_loop.exit();
                }
                let want_ui = self.egui_context.wants_pointer_input();
                let hide_cursor = self.app.tool != Tool::Navigate && !want_ui;
                self.win().set_cursor_visible(!hide_cursor);
                self.win().request_redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _e: &ActiveEventLoop) {
        if self.window.is_none() { return; }
        if self.resume_frames > 0 {
            self.resume_frames -= 1;
            self.egui_context.request_repaint();
            self.win().request_redraw();
            return;
        }
        if self.last_frame.elapsed() >= Duration::from_millis(16) { self.win().request_redraw(); }
    }
}


#[cfg(target_os = "windows")]
fn apply_windows_icon(window: &winit::window::Window) {
    use raw_window_handle::HasWindowHandle;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    type Hwnd = *mut c_void;
    type Hicon = *mut c_void;
    type Hinstance = *mut c_void;
    #[link(name = "user32")]
    extern "system" {
        fn LoadImageW(hinst: Hinstance, name: *const u16, typ: u32, cx: i32, cy: i32, flags: u32) -> Hicon;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ExtractIconW(hinst: Hinstance, exe: *const u16, index: u32) -> Hicon;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const LR_DEFAULTSIZE: u32 = 0x0040;
    let Ok(handle) = window.window_handle() else { return; };
    let raw = handle.as_raw();
    if let raw_window_handle::RawWindowHandle::Win32(h) = raw {
        let hwnd = h.hwnd.get() as Hwnd;
        if hwnd.is_null() { return; }
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let mut big = ExtractIconW(hinst, std::ptr::null(), 0);
            if big.is_null() {
                if let Ok(exe) = std::env::current_exe() {
                    let dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                    let ico = dir.join("icon.ico");
                    if ico.exists() {
                        let mut w: Vec<u16> = ico.as_os_str().encode_wide().collect();
                        w.push(0);
                        big = LoadImageW(hinst, w.as_ptr(), IMAGE_ICON, 0, 0, LR_LOADFROMFILE);
                        if big.is_null() {
                            big = LoadImageW(hinst, w.as_ptr(), IMAGE_ICON, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE);
                        }
                    }
                }
            }
            if !big.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG, big as isize);
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL, big as isize);
            }
        }
    }
}

/// Запуск десктопной версии (Windows/Linux/macOS).
pub fn run_desktop() -> anyhow::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        let _ = std::fs::write("viewer_crash.log", &msg);
        crate::platform_io::show_error("Ошибка", &msg);
    }));

    let event_loop = EventLoop::new()?;
    let mut state = State::new_desktop();
    event_loop.run_app(&mut state)?;
    Ok(())
}

/// Точка входа Android: вызывается android-activity на отдельном главном потоке.
#[cfg(target_os = "android")]
pub fn run_mobile(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    crate::mobile_ui::set_android_app(app.clone());
    let event_loop = EventLoop::builder()
        .with_android_app(app)
        .build()
        .expect("event loop");
    let mut state = State::new_mobile();
    let _ = event_loop.run_app(&mut state);
}

