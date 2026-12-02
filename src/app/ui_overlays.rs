use super::*;

/// Отрисовка всех оверлеев поверх основного UI:
/// - координаты курсора (правый нижний угол)
/// - подсказки (левый нижний угол)
/// - увеличенная точка при наведении (snap_marker) — только в 3D-виде, не поверх окон
/// - микросферы 3px на вершинах полилиний
/// - лупа (квадратная с жёлтым кантом)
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

    // 2. Подсказки
    let hr = ctx.available_rect();
    egui::Area::new(egui::Id::new("hints"))
        .fixed_pos(egui::pos2(hr.left() + 12.0, hr.bottom() - 128.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                ui.label("ЛКМ — вращение / инструмент");
                ui.label("ПКМ/СКМ — панорама, колесо — зум/полёт");
                ui.label("2×ЛКМ — центр вращения, W/S/A/D/Q/E — полёт");
                ui.label("🧲 Привязка — клик по точке или свободно (плоскость земли)");
                ui.label("⬚ Выделить: рамка / полилиния / DXF / контур");
                ui.label("📐 Сечение: ось X/Y/H + ЛИНИЯ + ширина → профиль");
                ui.label("Esc — закрыть окно / отменить инструмент / закрыть лупу");
                ui.label("0 — лупа (стрелки: размер/зум, Shift+↑↓: глубина)");
            });
        });

    // 3. Увеличенная точка при попадании курсора на точку (snap_marker).
    //    ВАЖНО: рисуем ТОЛЬКО когда курсор в 3D-виде, а не над окнами/панелями egui.
    //    Иначе жёлтый кружок наезжает на кнопки (например «Измерить» в профиле сечения).
    let over_ui = ctx.input(|i| i.pointer.is_over_ui());
    if !over_ui {
        if let Some(p) = app.snap_marker {
            let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w > 0.0 {
                let px = (clip.x / clip.w * 0.5 + 0.5) * app.screen_size[0];
                let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * app.screen_size[1];
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("hover_point")));
                painter.circle_filled(egui::pos2(px, py), 6.0, egui::Color32::from_rgb(255, 255, 0));
                painter.circle_stroke(egui::pos2(px, py), 8.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            }
        }
    }

    // 4. Микросферы 3px на поворотных точках полилиний (во всех режимах)
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("poly_vertices")));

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

    // 5. Лупа: квадратная с жёлтым кантом, увеличение вокруг курсора
    if app.magnifier.active {
        if let Some(cursor) = app.cursor_screen {
            let (center, mag_size) = app.magnifier.get_position(cursor, app.screen_size);
            let rad = mag_size * 0.5;
            let src_rad = rad / app.magnifier.zoom;
            let mag_rect = egui::Rect::from_center_size(center, egui::vec2(mag_size, mag_size));
            let mag_painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("magnifier")));

            // Фон + квадратный жёлтый кант
            mag_painter.rect_filled(mag_rect, 6.0, egui::Color32::from_black_alpha(235));
            mag_painter.rect_stroke(mag_rect, 6.0, egui::Stroke::new(2.0_f32, egui::Color32::YELLOW));

            if let Some(c) = app.clouds.get(app.active) {
                let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
                let step = (c.points.len() / 20_000).max(1);
                let z = app.magnifier.zoom;
                let r3d = app.magnifier.radius_3d;

                // 3D позиция курсора для фильтрации по глубине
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
            // Прицел в центре лупы
            mag_painter.line_segment(
                [egui::pos2(center.x - 6.0, center.y), egui::pos2(center.x + 6.0, center.y)],
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 80, 80)));
            mag_painter.line_segment(
                [egui::pos2(center.x, center.y - 6.0), egui::pos2(center.x, center.y + 6.0)],
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 80, 80)));
        }
    }
}