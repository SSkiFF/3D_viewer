use super::*;

/// Масштабная линейка: автоматически выбирает единицы (мм/см/м/км)
fn draw_scale_bar(ctx: &egui::Context, view: egui::Rect, camera_distance: f32) {
    let sr = view;
    let bar_screen_px = 120.0f32;
    // Видимая высота сцены при перспективе 45° (та же формула, что для подписей CAD).
    let world_height = 2.0 * camera_distance * (45.0f32.to_radians() * 0.5).tan();
    let meters_per_px = world_height / sr.height().max(1.0);
    let bar_meters = bar_screen_px * meters_per_px;
    if !bar_meters.is_finite() || bar_meters <= 0.0 { return; }
    let exp10 = (bar_meters.log10().floor()) as i32;
    let base = 10.0f32.powi(exp10);
    let nice = if bar_meters / base < 2.0 { base }
               else if bar_meters / base < 5.0 { base * 2.0 }
               else { base * 5.0 };
    let (label, unit) = if nice < 0.001 { (format!("{:.0}", nice * 1000.0), "мм") }
                        else if nice < 0.01 { (format!("{:.1}", nice * 100.0), "см") }
                        else if nice < 1000.0 { (format!("{:.1}", nice), "м") }
                        else { (format!("{:.2}", nice / 1000.0), "км") };
    let bar_px = nice / meters_per_px;
    let margin = 16.0f32;
    let x0 = sr.left() + margin;
    // Поднято выше: было -28.0, стало -70.0 (над координатами курсора)
    let y = sr.bottom() - margin - 70.0;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("scale_bar")));
	// Фон убран — только текст и линия
    let col = egui::Color32::WHITE;
    let st = egui::Stroke::new(2.0_f32, col);
    painter.line_segment([egui::pos2(x0, y), egui::pos2(x0 + bar_px, y)], st);
    let tick_h = 6.0f32;
    painter.line_segment([egui::pos2(x0, y - tick_h), egui::pos2(x0, y + tick_h)], st);
    painter.line_segment([egui::pos2(x0 + bar_px, y - tick_h), egui::pos2(x0 + bar_px, y + tick_h)], st);
    let font = egui::FontId::proportional(12.0);
    let text = format!("{} {}", label, unit);
    painter.text(egui::pos2(x0 + bar_px * 0.5, y - 14.0), egui::Align2::CENTER_BOTTOM, text, font, col);
}

/// Проекция мировой точки в экранные координаты
fn project_pt(vp: &glam::Mat4, p: &Vec3, sw: f32, sh: f32) -> Option<(f32, f32)> {
    let c = *vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w <= 0.0 { return None; }
    Some(((c.x / c.w * 0.5 + 0.5) * sw, (1.0 - (c.y / c.w * 0.5 + 0.5)) * sh))
}

/// Полупрозрачная заливка произвольного простого полигона (веер от центроида)
fn paint_poly_fill(painter: &egui::Painter, poly: &[egui::Pos2], fill: egui::Color32, outline: egui::Color32) {
    let mut pts: Vec<egui::Pos2> = poly.to_vec();
    if pts.len() >= 2 && pts.first() == pts.last() { pts.pop(); }
    if pts.len() < 3 { return; }
    let n = pts.len() as f32;
    let center = egui::pos2(
        pts.iter().map(|p| p.x).sum::<f32>() / n,
        pts.iter().map(|p| p.y).sum::<f32>() / n,
    );
    for i in 0..pts.len() {
        let tri = vec![center, pts[i], pts[(i + 1) % pts.len()]];
        painter.add(egui::Shape::convex_polygon(tri, fill, egui::Stroke::NONE));
    }
    let mut ring = pts;
    let first = ring[0];
    ring.push(first);
    painter.add(egui::Shape::closed_line(ring, egui::Stroke::new(1.5_f32, outline)));
}

/// Контур выделения (рамка / полилиния) — ровно той же проекцией, что и
/// проверка попадания точек в `compute_select`.
fn draw_select_contour(app: &App, ctx: &egui::Context, clip: egui::Rect) {
    let ppp = ctx.pixels_per_point();
    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("select_contour"),
        ))
        .with_clip_rect(clip);
    let col = egui::Color32::from_rgb(90, 235, 130);
    let st = egui::Stroke::new(2.0_f32, col);
    match &app.select_state {
        SelectState::Frame { a, b } => {
            let (Some(p0), Some(p1)) = (app.project_to_egui(a, ppp), app.project_to_egui(b, ppp)) else { return };
            painter.rect_stroke(egui::Rect::from_two_pos(p0, p1), 0.0, st);
        }
        SelectState::Drawing(pts) => {
            let ps: Vec<egui::Pos2> = pts
                .iter()
                .filter_map(|p| app.project_to_egui(p, ppp))
                .collect();
            if ps.len() >= 2 {
                painter.add(egui::Shape::line(ps.clone(), st));
            }
            for q in &ps {
                painter.circle_filled(*q, 3.0, col);
            }
            if let (Some(&last), Some(cur)) = (
                ps.last(),
                ctx.input(|i| i.pointer.latest_pos()),
            ) {
                painter.line_segment([last, cur], egui::Stroke::new(1.0_f32, col.gamma_multiply(0.5)));
            }
        }
        SelectState::Closed(pts) => {
            let mut ps: Vec<egui::Pos2> = pts
                .iter()
                .filter_map(|p| app.project_to_egui(p, ppp))
                .collect();
            if ps.len() >= 2 && ps.first() == ps.last() {
                ps.pop();
            }
            if ps.len() >= 2 {
                painter.add(egui::Shape::closed_line(ps, st));
            }
        }
        SelectState::None => {}
    }
}

/// Оверлеи поверх 3D-вида. clip_rect = available_rect, чтобы ничего не наползало на панели.
pub fn draw_overlays(app: &mut App, ctx: &egui::Context) {
    // Clip: рисуем только в области 3D-вида (между панелями egui)
    let clip = ctx.input(|i| i.screen_rect()).intersect(ctx.available_rect());
    let modal_open = crate::file_browser::is_open() || app.exit_prompt.open;

    // Контур выделения (та же проекция, что и для попадания точек).
    if !modal_open {
        draw_select_contour(app, ctx, clip);
    }

    // 1. Координаты курсора (левый нижний угол 3D-вида)
    if !modal_open {
        let text = match app.cursor_world {
            Some([x, y, z]) => format!("X: {:.3}   Y: {:.3}   Z: {:.3}", x, y, z),
            None => "Курсор вне облака".to_string(),
        };
        let font = egui::FontId::monospace(14.0);
        let sr = clip;
        let galley = ctx.fonts(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
        let margin = 16.0f32;
        let x = sr.left() + margin;
        let y = sr.bottom() - margin - galley.size().y;
        let rect = egui::Rect::from_min_size(egui::pos2(x, y), galley.size());
        let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("coords")));
        painter.set_clip_rect(clip);
        painter.rect_filled(rect.expand(6.0), 4.0, egui::Color32::from_black_alpha(190));
        painter.galley(rect.min, galley, egui::Color32::WHITE);
    }

    // 2. Прицел привязки (snap_marker)
    let over_ui = ctx.is_pointer_over_area() || ctx.wants_pointer_input();
    let in_select_tool = app.tool == Tool::Select || app.tool == Tool::Measure || app.tool == Tool::Section;
    if !over_ui {
        if in_select_tool {
            if let Some(c) = app.cursor_screen {
                let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("cursor_crosshair")));
                painter.set_clip_rect(clip);
                let gap = 8.0_f32;
                let len = 9.0_f32;
                let col = egui::Color32::from_rgb(255, 230, 60);
                let st = egui::Stroke::new(1.6_f32, col);
                painter.line_segment([egui::pos2(c.x, c.y - gap - len), egui::pos2(c.x, c.y - gap)], st);
                painter.line_segment([egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + gap + len)], st);
                painter.line_segment([egui::pos2(c.x - gap - len, c.y), egui::pos2(c.x - gap, c.y)], st);
                painter.line_segment([egui::pos2(c.x + gap, c.y), egui::pos2(c.x + gap + len, c.y)], st);
                painter.circle_stroke(c, gap - 2.0, egui::Stroke::new(1.2_f32, col));
            }
        }
        if let Some(p) = app.snap_marker {
            let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
            let c_clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if c_clip.w > 0.0 {
                let px = (c_clip.x / c_clip.w * 0.5 + 0.5) * app.screen_size[0];
                let py = (1.0 - (c_clip.y / c_clip.w * 0.5 + 0.5)) * app.screen_size[1];
                let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("hover_point")));
                painter.set_clip_rect(clip);
                let c = egui::pos2(px, py);
                let gap = 6.0_f32;
                let len = 5.0_f32;
                let st = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 230, 60));
                painter.line_segment([egui::pos2(c.x, c.y - gap - len), egui::pos2(c.x, c.y - gap)], st);
                painter.line_segment([egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + gap + len)], st);
                painter.line_segment([egui::pos2(c.x - gap - len, c.y), egui::pos2(c.x - gap, c.y)], st);
                painter.line_segment([egui::pos2(c.x + gap, c.y), egui::pos2(c.x + gap + len, c.y)], st);
            }
        }
    }

    // 2b. Подписи CAD (TEXT/MTEXT/ATTRIB) ниже плавающих окон; скрываем под модалкой.
    // Проецируем в логические пиксели egui по всему scene_rect (как рендерится 3D-сцена),
    // без повторного умножения на pixels_per_point.
    if !modal_open && app.show_cad_labels {
        let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
        let scene_rect = ctx.screen_rect();
        // Масштаб мира в логических пикселях: видимая высота при перспективе 45°.
        let fovy = 45.0f32.to_radians();
        let world_height = (2.0 * app.camera_distance.max(0.01) * (fovy * 0.5).tan()).max(0.01);
        let pixels_per_meter = scene_rect.height() / world_height;
        let mut tp = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("cad_labels")));
        tp.set_clip_rect(clip);
        for i in 0..app.clouds.len() {
            if !app.visible.get(i).copied().unwrap_or(true) { continue; }
            for t in app.visible_cad_texts(i) {
                if pixels_per_meter < 1.5 { continue; }
                let c_clip = vp * glam::Vec4::new(t.position[0], t.position[1], t.position[2], 1.0);
                if c_clip.w <= 0.0 { continue; }
                let ndc_x = c_clip.x / c_clip.w;
                let ndc_y = c_clip.y / c_clip.w;
                let px = scene_rect.left() + (ndc_x * 0.5 + 0.5) * scene_rect.width();
                let py = scene_rect.top() + (1.0 - (ndc_y * 0.5 + 0.5)) * scene_rect.height();
                if px < clip.left() || px > clip.right() || py < clip.top() || py > clip.bottom() { continue; }
                let dist = c_clip.w.abs();
                if dist > app.camera_distance.max(1.0) * 200.0 { continue; }
                let col = egui::Color32::from_rgb(
                    (t.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                    (t.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                    (t.color[2] * 255.0).clamp(0.0, 255.0) as u8);
                let label: String = t.value.replace("\n", " ").chars().take(80).collect();
                if !label.trim().is_empty() {
                    let h_m = if t.height.is_finite() && t.height > 0.0 { t.height } else { 0.2 };
                    let font_px = (h_m * pixels_per_meter).clamp(9.0, 18.0);
                    let font = egui::FontId::proportional(font_px);
                    tp.text(egui::pos2(px, py), egui::Align2::LEFT_BOTTOM, label, font, col);
                }
            }
        }
    }

    // 3. Заливка области выделения (слой Middle — строго ниже окон; скрыто под модалкой)
    let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new("poly_vertices")));
    painter.set_clip_rect(clip);
    if !modal_open && app.tool == Tool::Select {
        let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
        let (sw, sh) = (app.screen_size[0], app.screen_size[1]);
        let fill = egui::Color32::from_rgba_unmultiplied(0, 150, 255, 45);
        let line = egui::Color32::from_rgb(0, 150, 255);
        if app.select_mode == SelectMode::Frame {
            if let Some((pa, pb)) = app.select_preview {
                if let (Some(sa), Some(sb)) = (project_pt(&vp, &pa, sw, sh), project_pt(&vp, &pb, sw, sh)) {
                    let rect = egui::Rect::from_min_max(egui::pos2(sa.0, sa.1), egui::pos2(sb.0, sb.1));
                    painter.rect_filled(rect, 0.0, fill);
                    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.5_f32, line));
                }
            }
        }
        match &app.select_state {
            SelectState::Closed(pts) if pts.len() >= 3 => {
                let sp: Vec<egui::Pos2> = pts.iter()
                    .filter_map(|p| project_pt(&vp, p, sw, sh))
                    .map(|(x, y)| egui::pos2(x, y))
                    .collect();
                if sp.len() >= 3 { paint_poly_fill(&painter, &sp, fill, line); }
            }
            SelectState::Frame { a, b } => {
                if let (Some(sa), Some(sb)) = (project_pt(&vp, a, sw, sh), project_pt(&vp, b, sw, sh)) {
                    let rect = egui::Rect::from_min_max(egui::pos2(sa.0, sa.1), egui::pos2(sb.0, sb.1));
                    painter.rect_filled(rect, 0.0, fill);
                    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.5_f32, line));
                }
            }
            _ => {}
        }
    }
    if !modal_open {
        if let SelectState::Drawing(pts) | SelectState::Closed(pts) = &app.select_state {
            poly_markers::draw_poly_markers(&painter, pts, &app.view_proj, app.screen_size, egui::Color32::from_rgb(0, 255, 255));
        }
    }
    if let SectionState::Drawing(pts) | SectionState::Closed(pts) = &app.section_state {
        poly_markers::draw_poly_markers(&painter, pts, &app.view_proj, app.screen_size, egui::Color32::from_rgb(255, 165, 0));
    }
    for w in &app.walls {
        poly_markers::draw_poly_markers(&painter, &[w.start, w.end], &app.view_proj, app.screen_size, egui::Color32::from_rgb(255, 204, 0));
    }
    for (a, b) in &app.measurements {
        poly_markers::draw_poly_markers(&painter, &[*a, *b], &app.view_proj, app.screen_size, egui::Color32::from_rgb(255, 0, 255));
    }

    // 4. Лупа
    if app.magnifier.active {
        if let Some(cursor) = app.cursor_screen {
            let (center, mag_size) = app.magnifier.get_position(cursor, app.screen_size);
            let rad = mag_size * 0.5;
            let src_rad = rad / app.magnifier.zoom;
            let mag_rect = egui::Rect::from_center_size(center, egui::vec2(mag_size, mag_size));
            let mut mag_painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("magnifier")));
            mag_painter.set_clip_rect(clip);
            mag_painter.rect_filled(mag_rect, 6.0, egui::Color32::from_black_alpha(235));
            mag_painter.rect_stroke(mag_rect, 6.0, egui::Stroke::new(2.0_f32, egui::Color32::YELLOW));
            if let Some(c) = app.clouds.get(app.active) {
                let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
                let step = (c.points.len() / 20_000).max(1);
                let z = app.magnifier.zoom;
                let r3d = app.magnifier.radius_3d;
                let cursor_3d = app.cursor_local.map(|p| glam::Vec3::from(p)).unwrap_or(glam::Vec3::ZERO);
                for p in c.points.iter().step_by(step) {
                    let pos = glam::Vec3::from(p.position);
                    if (pos - cursor_3d).length() > r3d { continue; }
                    let c_clip = vp * glam::Vec4::new(pos.x, pos.y, pos.z, 1.0);
                    if c_clip.w <= 0.0 { continue; }
                    let sx = (c_clip.x / c_clip.w * 0.5 + 0.5) * app.screen_size[0];
                    let sy = (1.0 - (c_clip.y / c_clip.w * 0.5 + 0.5)) * app.screen_size[1];
                    let vx = sx - cursor.x; let vy = sy - cursor.y;
                    if vx * vx + vy * vy > src_rad * src_rad { continue; }
                    let mx = center.x + vx * z; let my = center.y + vy * z;
                    let dx = mx - center.x; let dy = my - center.y;
                    if dx * dx + dy * dy > rad * rad { continue; }
                    let col = egui::Color32::from_rgb(
                        (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                        (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                        (p.color[2] * 255.0).clamp(0.0, 255.0) as u8);
                    mag_painter.circle_filled(egui::pos2(mx, my), (1.5 * z).min(6.0), col);
                }
            }
            mag_painter.line_segment([egui::pos2(center.x - 6.0, center.y), egui::pos2(center.x + 6.0, center.y)], egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 80, 80)));
            mag_painter.line_segment([egui::pos2(center.x, center.y - 6.0), egui::pos2(center.x, center.y + 6.0)], egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 80, 80)));
        }
    }

    // 5. Масштабная линейка (правый нижний угол 3D-вида)
    if !modal_open {
        draw_scale_bar(ctx, clip, app.camera_distance_for_scale());
    }
}