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
use crate::renderer::gpu::{RenderState, plan_tiles};
use crate::renderer::camera::Camera;
use crate::app::{ViewCmd, Tool, SectionState, SelectState, SelectMode};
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
    budget: f32,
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

            WindowEvent::HoveredFile(p) => {
                self.app.status_message = format!("Отпустите: {}", p.file_name().unwrap_or_default().to_string_lossy());
            }
            WindowEvent::HoveredFileCancelled => {
                self.app.status_message = "Отмена".to_string();
            }
            WindowEvent::DroppedFile(p) => {
                self.app.request_load(p);
            }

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

                // Рамка выделения (старый режим rect)
                if let Some((a, _)) = self.app.rect {
                    self.app.rect = Some((a, (position.x as f32, position.y as f32)));
                    self.window.request_redraw();
                    return;
                }

                // Навигация
                if self.camera.is_dragging() || !egui_wants {
                    self.camera.handle_move(self.last_cursor);
                    self.window.request_redraw();
                }

                // Координаты курсора (раз в 100мс)
                if self.last_cursor_pick.elapsed().as_millis() > 100 {
                    self.last_cursor_pick = Instant::now();
                    if let Some(c) = self.app.clouds.get(self.app.active) {
                        let vp = self.camera.build_view_projection_matrix();
                        let step = (c.points.len() / 120_000).max(1);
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

                // Обновление превью сечения (рамка)
                if self.app.section_line_preview.is_some() {
                    if let Some([x, y, z]) = self.app.cursor_world {
                        self.app.section_update_frame(Vec3::new(x as f32, y as f32, z as f32));
                    }
                }

                // Обновление превью выделения
                if self.app.select_line_preview.is_some() {
                    if let Some([x, y, z]) = self.app.cursor_world {
                        self.app.select_update_point(Vec3::new(x as f32, y as f32, z as f32));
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
                                    let ctrl = self.keys.contains(&KeyCode::ControlLeft)
                                        || self.keys.contains(&KeyCode::ControlRight);
                                    let now = Instant::now();
                                    let dbl = self.last_left
                                        .map(|p| now.duration_since(p).as_millis() < 400)
                                        .unwrap_or(false);
                                    if ctrl || dbl {
                                        if let Some(c) = self.app.clouds.get(self.app.active) {
                                            let (o, d) = interact::screen_to_ray(
                                                &self.camera, ww, wh, pos.0, pos.1,
                                            );
                                            if let Some(i) = interact::pick(c, o, d) {
                                                self.camera.set_pivot(Vec3::from(c.points[i].position));
                                                self.app.status_message =
                                                    "Ось вращения установлена на точке".to_string();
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
                                        let (o, d) = interact::screen_to_ray(
                                            &self.camera, ww, wh, pos.0, pos.1,
                                        );
                                        if let Some(i) = interact::pick(c, o, d) {
                                            self.app.add_pick(Vec3::from(c.points[i].position));
                                        }
                                    }
                                } else {
                                    self.camera.handle_button(button, state, pos);
                                }
                            }

                            Tool::Section => {
                                // Сечение = рамка: 2 клика ЛКМ → профиль в окне
                                if button == MouseButton::Left {
                                    if let Some(c) = self.app.clouds.get(self.app.active) {
                                        let (o, d) = interact::screen_to_ray(
                                            &self.camera, ww, wh, pos.0, pos.1,
                                        );
                                        if let Some(i) = interact::pick(c, o, d) {
                                            let p = Vec3::from(c.points[i].position);
                                            match &self.app.section_state {
                                                SectionState::None => {
                                                    self.app.section_start_frame(p);
                                                }
                                                SectionState::Drawing(_) => {
                                                    self.app.section_finish_frame(p);
                                                }
                                                _ => {
                                                    // Уже есть рамка — начинаем новую
                                                    self.app.section_cancel_frame();
                                                    self.app.section_start_frame(p);
                                                }
                                            }
                                        }
                                    }
                                } else if button == MouseButton::Right {
                                    self.app.section_cancel_frame();
                                } else {
                                    self.camera.handle_button(button, state, pos);
                                }
                            }

                            Tool::Select => {
                                // 4 режима выделения
                                if button == MouseButton::Left {
                                    if let Some(c) = self.app.clouds.get(self.app.active) {
                                        let (o, d) = interact::screen_to_ray(
                                            &self.camera, ww, wh, pos.0, pos.1,
                                        );
                                        if let Some(i) = interact::pick(c, o, d) {
                                            let p = Vec3::from(c.points[i].position);
                                            match &self.app.select_state {
                                                SelectState::None => {
                                                    self.app.select_start_point(p);
                                                }
                                                SelectState::Drawing(pts) if pts.len() == 1
                                                    && self.app.select_mode == SelectMode::Frame =>
                                                {
                                                    self.app.select_finish_point(p);
                                                }
                                                SelectState::Drawing(_)
                                                    if self.app.select_mode == SelectMode::Polyline =>
                                                {
                                                    self.app.select_finish_point(p);
                                                }
                                                _ => {}
                                            }
                                        }
                                    }
                                } else if button == MouseButton::Right {
                                    if self.app.select_mode == SelectMode::Polyline {
                                        if let SelectState::Drawing(_) = &self.app.select_state {
                                            self.app.show_polyline_menu = true;
                                            self.app.polyline_menu_pos =
                                                Some((pos.0 as f32, pos.1 as f32));
                                        }
                                    } else {
                                        self.app.select_cancel();
                                    }
                                } else {
                                    self.camera.handle_button(button, state, pos);
                                }
                            }
                        }
                    }

                    // СКМ — вписать / двойной клик
                    if button == MouseButton::Middle {
                        let now = Instant::now();
                        let dbl = self.last_middle
                            .map(|p| now.duration_since(p).as_millis() < 400)
                            .unwrap_or(false);
                        if dbl {
                            if let Some((c, s)) = self.app.center_active() {
                                self.camera.fit(c, s);
                            }
                            self.last_middle = None;
                        } else {
                            self.last_middle = Some(now);
                        }
                    }
                } else {
                    // Отпускание мыши
                    if self.app.tool == Tool::Select && button == MouseButton::Left {
                        if let Some(((x0, y0), (x1, y1))) = self.app.rect.take() {
                            if let Some(c) = self.app.clouds.get(self.app.active) {
                                let idx = interact::select_rect(
                                    c, &self.camera, ww, wh, x0, y0, x1, y1,
                                );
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
                if !egui_wants {
                    self.camera.handle_scroll(delta);
                    self.window.request_redraw();
                }
            }

            WindowEvent::Resized(s) => {
                if let Some(rs) = &mut self.render_state { rs.resize(s); }
                self.camera.aspect = s.width as f32 / s.height.max(1) as f32;
                self.window.request_redraw();
            }

            WindowEvent::RedrawRequested => {
                let frame_ms = self.last_frame.elapsed().as_secs_f32() * 1000.0;
                let dt = (frame_ms / 1000.0).clamp(0.001, 0.1);
                self.last_frame = Instant::now();

                // Бюджет точек: 80% RAM на дискретной GPU, 60% на интегрированной
                let hw = self.render_state.as_ref().map(|r| r.hardware).unwrap_or(false);
                if hw {
                    let ram_pts = (self.sys.total_memory() as f64 * 0.80 / 28.0) as f32;
                    self.budget = ram_pts.clamp(4_000_000.0, 500_000_000.0);
                } else {
                    let ram_pts = (self.sys.total_memory() as f64 * 0.60 / 28.0) as f32;
                    self.budget = ram_pts.clamp(4_000_000.0, 100_000_000.0);
                }

                // Клавиатурный полёт
                if !self.keys.is_empty() && !self.egui_context.wants_keyboard_input() {
                    let mut speed = (self.camera.distance * 1.5).clamp(0.5, 60.0);
                    if self.keys.contains(&KeyCode::ShiftLeft)
                        || self.keys.contains(&KeyCode::ShiftRight)
                    {
                        speed *= 4.0;
                    }
                    let mv = speed * dt;
                    if self.keys.contains(&KeyCode::KeyW) { self.camera.dolly(mv); }
                    if self.keys.contains(&KeyCode::KeyS) { self.camera.dolly(-mv); }
                    if self.keys.contains(&KeyCode::KeyA) { self.camera.strafe(-mv); }
                    if self.keys.contains(&KeyCode::KeyD) { self.camera.strafe(mv); }
                    if self.keys.contains(&KeyCode::KeyE) { self.camera.lift(mv); }
                    if self.keys.contains(&KeyCode::KeyQ) { self.camera.lift(-mv); }
                }

                // Статистика системы
                if self.last_stats.elapsed().as_millis() > 500 {
                    self.last_stats = Instant::now();
                    self.sys.refresh_cpu_usage();
                    self.sys.refresh_memory();
                    let cpus = self.sys.cpus();
                    self.app.cpu_usage = if cpus.is_empty() {
                        0.0
                    } else {
                        cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpus.len() as f32
                    };
                    self.app.mem_used = self.sys.used_memory();
                    self.app.mem_total = self.sys.total_memory();
                }

                // Команды вида
                if let Some(cmd) = self.app.view_cmd.take() {
                    match cmd {
                        ViewCmd::Fit => {
                            if let Some((c, s)) = self.app.center_active() {
                                self.camera.fit(c, s);
                            }
                        }
                        ViewCmd::Top => self.camera.set_orientation(0.0, 89.0),
                        ViewCmd::Front => self.camera.set_orientation(-90.0, 0.0),
                        ViewCmd::Iso => self.camera.set_orientation(45.0, 35.0),
                    }
                }

                // Загрузка облака
                if let Some(r) = self.app.poll_load() {
                    match r {
                        Ok(cloud) => {
                            let (c, s) = self.app.add_cloud(cloud);
                            let idx = self.app.active;
                            let d = &self.app.clouds[idx];
                            let plan = plan_tiles(&d.points, d.bounds_min, d.bounds_max);
                            if let Some(rs) = &mut self.render_state {
                                rs.add_cloud(plan);
                            }
                            self.camera.fit(c, s);
                            self.app.status_message =
                                format!("Загружено: {} точек", d.points.len());
                        }
                        Err(e) => self.app.status_message = e,
                    }
                }

                // Удаление облаков из GPU
                if !self.app.pending_removals.is_empty() {
                    let rem = std::mem::take(&mut self.app.pending_removals);
                    if let Some(rs) = &mut self.render_state {
                        for i in rem { rs.remove_cloud(i); }
                    }
                }

                // Пересборка тайлов при изменении облака
                if self.app.cloud_dirty {
                    let idx = self.app.active;
                    if let Some(d) = self.app.clouds.get(idx) {
                        let plan = plan_tiles(&d.points, d.bounds_min, d.bounds_max);
                        if let Some(rs) = &mut self.render_state {
                            rs.replace_cloud(idx, plan);
                        }
                    }
                    self.app.cloud_dirty = false;
                }

                // Пересборка всех облаков (после смены раскраски)
                if self.app.replan_all {
                    for i in 0..self.app.clouds.len() {
                        if let Some(d) = self.app.clouds.get(i) {
                            let plan = plan_tiles(&d.points, d.bounds_min, d.bounds_max);
                            if let Some(rs) = &mut self.render_state {
                                rs.replace_cloud(i, plan);
                            }
                        }
                    }
                    self.app.replan_all = false;
                }

                // Стены
                if self.app.walls_dirty {
                    if let Some(rs) = &mut self.render_state {
                        rs.update_walls(&self.app.walls);
                    }
                    self.app.walls_dirty = false;
                }

                // Выделение (cyan)
                if self.app.selection_dirty {
                    let pts = self.app.selected_points();
                    if let Some(rs) = &mut self.render_state {
                        rs.update_selection(&pts);
                    }
                    self.app.selection_dirty = false;
                }

                // Измерения (magenta)
                if self.app.measure_dirty {
                    if let Some(rs) = &mut self.render_state {
                        rs.update_measures(&self.app.measurements);
                    }
                    self.app.measure_dirty = false;
                }

                // Сечение: профиль (по рамке)
                if self.app.section_dirty {
                    self.app.compute_section();
                    self.app.section_dirty = false;
                }

                // Превью линии сечения (оранжевая)
                if self.app.slice_preview_dirty {
                    if let Some(rs) = &mut self.render_state {
                        rs.update_section_preview(self.app.section_line_preview);
                    }
                    self.app.slice_preview_dirty = false;
                }

                // Линия сечения (зелёная, после завершения)
                if self.app.section_line_dirty {
                    if let Some(rs) = &mut self.render_state {
                        rs.update_section(&self.app.section_state);
                    }
                    self.app.section_line_dirty = false;
                }

                // Превью линии выделения (cyan)
                if self.app.select_preview_dirty {
                    if let Some(rs) = &mut self.render_state {
                        rs.update_select_preview(self.app.select_line_preview);
                    }
                    self.app.select_preview_dirty = false;
                }

                // Загрузка тайлов
                if let Some(rs) = &mut self.render_state {
                    rs.set_budget(self.budget);
                    rs.tick_uploads(&self.app.clouds);
                    if rs.pending() > 0 { self.window.request_redraw(); }
                }

                self.app.view_yaw = self.camera.yaw;
                self.app.view_pitch = self.camera.pitch;

                let raw = self.egui_state.as_mut().unwrap().take_egui_input(&self.window);
                let out = self.egui_context.run(raw, |ctx| { self.app.ui(ctx); });
                let po = out.platform_output;
                let shapes = out.shapes;
                let td = out.textures_delta;
                let ppp = out.pixels_per_point;
                self.egui_state
                    .as_mut()
                    .unwrap()
                    .handle_platform_output(&self.window, po);
                let jobs = self.egui_context.tessellate(shapes, ppp);

                let ws = self.window.inner_size();
                if let Some(rs) = &mut self.render_state {
                    if let Err(e) = rs.render(
                        &self.camera, td, ppp, &jobs,
                        &self.app.visible, self.app.walls_visible,
                        ws.width, ws.height,
                    ) {
                        if matches!(
                            e,
                            wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated
                        ) {
                            rs.resize(ws);
                        }
                    }
                    self.app.shown_points = rs.last_shown;
                }
                self.window.request_redraw();
            }

            _ => {}
        }
    }

    fn about_to_wait(&mut self, _e: &ActiveEventLoop) {
        if self.last_frame.elapsed() >= Duration::from_millis(16) {
            self.window.request_redraw();
        }
    }
}

fn main() -> anyhow::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        let _ = std::fs::write("viewer_crash.log", &msg);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Ошибка")
            .set_description(&msg)
            .show();
    }));

    let event_loop = EventLoop::new()?;
    let attrs = Window::default_attributes()
        .with_title("3D Point Cloud Viewer")
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
        .with_drag_and_drop(true);
    #[allow(deprecated)]
    let window = Arc::new(event_loop.create_window(attrs)?);

    // Иконка окна
    let icon_pixels = {
        let size = 64u32;
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let cx = size as f32 / 2.0;
        let cy = size as f32 / 2.0;
        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let d = (dx * dx + dy * dy).sqrt();
                if d < cx - 2.0 {
                    let t = d / cx;
                    let r = (255.0 * (1.0 - t * 0.3)) as u8;
                    let g = (200.0 * (1.0 - t * 0.5)) as u8;
                    let b = (50.0 * (1.0 - t)) as u8;
                    let idx = ((y * size + x) * 4) as usize;
                    pixels[idx] = r;
                    pixels[idx + 1] = g;
                    pixels[idx + 2] = b;
                    pixels[idx + 3] = 255;
                }
            }
        }
        pixels
    };
    if let Ok(icon) = winit::window::Icon::from_rgba(icon_pixels, 64, 64) {
        window.set_window_icon(Some(icon));
    }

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
        last_middle: None,
        last_left: None,
        last_cursor: (0.0, 0.0),
        sys: sysinfo::System::new(),
        last_stats: Instant::now(),
        last_cursor_pick: Instant::now(),
        keys: HashSet::new(),
        last_frame: Instant::now(),
        budget: 6_000_000.0,
    };

    event_loop.run_app(&mut state)?;
    Ok(())
}