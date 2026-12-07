use super::*;

/// Проекция мировой точки в экранные координаты
fn project_pt(vp: &glam::Mat4, p: &Vec3, sw: f32, sh: f32) -> Option<(f32, f32)> {
    let c = *vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w <= 0.0 { return None; }
    Some(((c.x / c.w * 0.5 + 0.5) * sw, (1.0 - (c.y / c.w * 0.5 + 0.5)) * sh))
}

/// Выпуклая оболочка (Монотонная цепь Эндрю) — для плотной «маски» области выделения
fn convex_hull(pts: &mut [(f32, f32)]) -> Vec<(f32, f32)> {
    if pts.len() < 3 { return pts.to_vec(); }
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.partial_cmp(&b.1).unwrap()));
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let n = pts.len();
    let mut lower: Vec<(f32, f32)> = Vec::with_capacity(n);
    for &p in pts.iter() {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 { lower.pop(); }
        lower.push(p);
    }
    let mut upper: Vec<(f32, f32)> = Vec::with_capacity(n);
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 { upper.pop(); }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Плотная полупрозрачная маска: область ВНЕШЕ контура затемняется,
/// внутри остаётся чистой — сразу видно, какая часть облака выделена.
/// Дырка получается за счёт противоположной намотки внешнего прямоугольника и внутреннего контура.
fn paint_outside_mask(painter: &egui::Painter, region: &[(f32, f32)], screen: egui::Rect, fill: egui::Color32) {
    if region.len() < 3 { return; }
    let mn = region.iter().fold(egui::pos2(f32::MAX, f32::MAX), |a, &(x, y)| a.min(egui::pos2(x, y)));
    let mx = region.iter().fold(egui::pos2(f32::MIN, f32::MIN), |a, &(x, y)| a.max(egui::pos2(x, y)));
    let outer = [mn, egui::pos2(mx.x, mn.y), mx, egui::pos2(mn.x, mx.y)];
    let inner: Vec<egui::Pos2> = region.iter().rev().map(|&(x, y)| egui::pos2(x, y)).collect();
    // Сегментная «рамка-лента»: заливаем полосу между внешним прямоугольником
    // и внутренним контуром — работает в любом egui 0.29 без PathFill/EVEN_ODD.
    let n = inner.len();
    for i in 0..n {
        let a = inner[i];
        let b = inner[(i + 1) % n];
        let na = outer[i];
        let nb = outer[(i + 1) % n];
        painter.add(egui::Shape::convex_polygon(vec![a, b, nb, na], fill, egui::Stroke::NONE));
    }
    // Обводка самого контура выделения
    let mut ring = inner.clone();
    if ring.len() >= 3 { ring.push(ring[0]); }
    painter.add(egui::Shape::closed_line(ring, egui::Stroke::new(1.5_f32, fill)));
    let _ = screen;
}

/// Оверлеи поверх 3D-вида
pub fn draw_overlays(app: &mut App, ctx: &egui::Context) {
    // 1. Координаты курсора
    {
        let text = match app.cursor_world {
            Some([x, y, z]) => format!("X: {:.3}   Y: {:.3}   Z: {:.3}", x, y, z),
            None => "Курсор вне облака".to_string(),
        };
        let font = egui::FontId::monospace(14.0);
        let sr = ctx.screen_rect();
        let galley = ctx.fonts(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
        let pos = egui::pos2(sr.right() - 14.0, sr.bottom() - 40.0);
        let rect = egui::Align2::RIGHT_BOTTOM.anchor_size(pos, galley.size());
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("coords")));
        painter.rect_filled(rect.expand(6.0), 4.0, egui::Color32::from_black_alpha(190));
        painter.galley(rect.min, galley, egui::Color32::WHITE);
    }

    // 2. Прицел привязки (snap_marker) — 4 засечки, ПУСТой центр (без перекрестия),
    //    рисуем только когда курсор в 3D-виде (не над окнами egui)
    let over_ui = ctx.is_pointer_over_area();
    let in_select_tool = app.tool == Tool::Select || app.tool == Tool::Section;
    if !over_ui {
        // Активный инструмент: прицел рисуем ВСЕГДА по позиции курсора (даже если мировая
        // точка ещё не посчитана) — иначе «пропадает» прицел при выборе точек полилинии
        if in_select_tool {
            if let Some(c) = app.cursor_screen {
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("cursor_crosshair")));
                let gap = 8.0_f32;   // пустая зона вокруг выбранной точки
                let len = 9.0_f32;   // длина засечек
                let col = egui::Color32::from_rgb(255, 230, 60);
                let st = egui::Stroke::new(1.6_f32, col);
                painter.line_segment([egui::pos2(c.x, c.y - gap - len), egui::pos2(c.x, c.y - gap)], st);
                painter.line_segment([egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + gap + len)], st);
                painter.line_segment([egui::pos2(c.x - gap - len, c.y), egui::pos2(c.x - gap, c.y)], st);
                painter.line_segment([egui::pos2(c.x + gap, c.y), egui::pos2(c.x + gap + len, c.y)], st);
                painter.circle_stroke(c, gap, egui::Stroke::new(1.0_f32, col));
                painter.circle_filled(c, 1.2_f32, col);
            }
        }
        if let Some(p) = app.snap_marker {
            let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w > 0.0 {
                let px = (clip.x / clip.w * 0.5 + 0.5) * app.screen_size[0];
                let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * app.screen_size[1];
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("hover_point")));
                let c = egui::pos2(px, py);
                let gap = 6.0_f32;   // отступ засечек от центра (пустая зона)
                let len = 5.0_f32;   // длина засечки
                let st = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 230, 60));
                // верхняя засечка
                painter.line_segment([egui::pos2(c.x, c.y - gap - len), egui::pos2(c.x, c.y - gap)], st);
                // нижняя засечка
                painter.line_segment([egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + gap + len)], st);
                // левая засечка
                painter.line_segment([egui::pos2(c.x - gap - len, c.y), egui::pos2(c.x - gap, c.y)], st);
                // правая засечка
                painter.line_segment([egui::pos2(c.x + gap, c.y), egui::pos2(c.x + gap + len, c.y)], st);
                // тонкое кольцо-ограничитель (центр остаётся пустым)
                painter.circle_stroke(c, gap + len + 2.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 230, 60).linear_multiply(0.5)));
            }
        }
    }

    // 3. Микросферы на вершинах полилиний + плотная маска области выделения
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("poly_vertices")));
    {
        let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
        let (sw, sh) = (app.screen_size[0], app.screen_size[1]);
        let screen = ctx.screen_rect();
        let mut region_pts: Option<Vec<Vec3>> = None;
        match &app.select_state {
            SelectState::Closed(pts) if pts.len() >= 3 => region_pts = Some(pts.clone()),
            SelectState::Frame { a, b } => region_pts = Some(vec![*a, Vec3::new(b.x, a.y, a.z.min(b.z)), *b, Vec3::new(a.x, b.y, a.z.min(b.z))]),
            _ => {}
        }
        if app.tool == Tool::Select {
            if let Some(pts) = region_pts {
                let mut sp: Vec<(f32, f32)> = pts.iter().filter_map(|p| project_pt(&vp, p, sw, sh)).collect();
                if sp.len() >= 3 {
                    let hull = convex_hull(&mut sp);
                    if hull.len() >= 3 {
                        paint_outside_mask(&painter, &hull, screen, egui::Color32::from_rgba_unmultiplied(0, 150, 255, 60));
                    }
                }
            }
        }
    }
    if let SelectState::Drawing(pts) | SelectState::Closed(pts) = &app.select_state {
        poly_markers::draw_poly_markers(&painter, pts, &app.view_proj, app.screen_size, egui::Color32::from_rgb(0, 255, 255));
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
            let mag_painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("magnifier")));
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
                    let clip = vp * glam::Vec4::new(pos.x, pos.y, pos.z, 1.0);
                    if clip.w <= 0.0 { continue; }
                    let sx = (clip.x / clip.w * 0.5 + 0.5) * app.screen_size[0];
                    let sy = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * app.screen_size[1];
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
}