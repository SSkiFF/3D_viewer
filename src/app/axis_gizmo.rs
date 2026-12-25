use super::*;

/// Расстояние от точки до отрезка (в логических пикселях).
fn dist_seg(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-6 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn arrow_head(painter: &egui::Painter, tip: egui::Pos2, dir: egui::Vec2, color: egui::Color32) {
    let d = dir.normalized();
    let n = egui::vec2(-d.y, d.x);
    let base = tip - d * 9.0;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base + n * 3.8, base - n * 3.8],
        color,
        egui::Stroke::NONE,
    ));
}

impl App {
    /// Гизмо осей X/Y/Z в углу сцены. Клик по оси переводит камеру на вид
    /// вдоль этой оси: по «+» — со стороны плюса, по «−» — с противоположной.
    pub fn axis_gizmo(&mut self, ctx: &egui::Context, avail: egui::Rect) {
        if self.show_splash || crate::file_browser::is_open() || self.exit_prompt.open {
            return;
        }
        let mobile = self.is_mobile || crate::mobile_ui::is_mobile(ctx);
        let ins = crate::mobile_ui::screen_insets(ctx);
        let k = if mobile { 0.62 } else { 1.0 };
        let size = egui::vec2(104.0 * k, 104.0 * k);
        // Под видовым кубом: он занимает 112x136 (на мобильном ~54x54).
        let below_cube = if mobile {
            avail.top() + ins.top + 36.0 + 58.0
        } else {
            avail.top() + 8.0 + 140.0
        };
        let pos = egui::pos2(
            avail.right() - size.x - if mobile { 6.0 + ins.right } else { 10.0 },
            below_cube,
        );

        egui::Area::new(egui::Id::new("axis_gizmo"))
            .fixed_pos(pos)
            .order(egui::Order::Background)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 6.0, egui::Color32::from_black_alpha(90));

                let center = rect.center();
                let s = (32.0 * k).max(13.0);
                let (sy, cy) = self.view_yaw.sin_cos();
                let (sp, cp) = self.view_pitch.sin_cos();
                let eye = Vec3::new(cp * cy, cp * sy, sp);
                let right = Vec3::new(-sy, cy, 0.0);
                let up = eye.cross(right).normalize_or_zero();
                let proj =
                    |v: Vec3| egui::pos2(center.x + v.dot(right) * s, center.y - v.dot(up) * s);

                let axes = [
                    (Vec3::X, egui::Color32::from_rgb(235, 100, 100), "X", ViewCmd::Right, ViewCmd::Left),
                    (Vec3::Y, egui::Color32::from_rgb(120, 215, 130), "Y", ViewCmd::Back, ViewCmd::Front),
                    (Vec3::Z, egui::Color32::from_rgb(120, 165, 255), "Z", ViewCmd::Top, ViewCmd::Bottom),
                ];
                let hover = resp.hover_pos();
                let mut hit: Option<ViewCmd> = None;
                let mut hot = false;

                // Дальние оси рисуем первыми, ближние — поверх.
                let mut order: Vec<usize> = (0..3).collect();
                order.sort_by(|&a, &b| {
                    axes[a]
                        .0
                        .dot(eye)
                        .partial_cmp(&axes[b].0.dot(eye))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });

                for i in order {
                    let (dir, color, name, cmd_pos, cmd_neg) = axes[i];
                    let p_pos = proj(dir);
                    let p_neg = proj(-dir);
                    let mut col = color;
                    let mut w = 2.0 * k;
                    let mut half: Option<ViewCmd> = None;
                    if let Some(h) = hover {
                        if dist_seg(h, center, p_pos) < 9.0 * k {
                            col = color.gamma_multiply(1.45);
                            w = 3.2 * k;
                            half = Some(cmd_pos);
                        } else if dist_seg(h, center, p_neg) < 8.0 * k {
                            col = color.gamma_multiply(1.25);
                            w = 2.6 * k;
                            half = Some(cmd_neg);
                        }
                    }
                    if half.is_some() {
                        hot = true;
                        if resp.clicked() {
                            hit = half;
                        }
                    }

                    // Отрицательная половина: тонкая и приглушённая.
                    let dim = color.gamma_multiply(0.55);
                    painter.line_segment(
                        [center, p_neg],
                        egui::Stroke::new((w * 0.6).max(1.0), dim),
                    );
                    painter.circle_stroke(p_neg, 2.2 * k, egui::Stroke::new(1.0, dim));

                    painter.line_segment([center, p_pos], egui::Stroke::new(w, col));
                    arrow_head(&painter, p_pos, p_pos - center, col);
                    let lp = center + (p_pos - center) * 1.30;
                    painter.text(
                        lp,
                        egui::Align2::CENTER_CENTER,
                        name,
                        egui::FontId::proportional((13.0 * k).max(8.0)),
                        col,
                    );
                }

                // Начало координат.
                painter.circle_filled(center, 4.0 * k, egui::Color32::from_rgb(240, 220, 120));
                painter.circle_stroke(
                    center,
                    4.0 * k,
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(150, 130, 60)),
                );

                if hot {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if let Some(cmd) = hit {
                    self.view_cmd = Some(cmd);
                    self.say(match cmd {
                        ViewCmd::Right => "Вид вдоль +X (справа)",
                        ViewCmd::Left => "Вид вдоль −X (слева)",
                        ViewCmd::Back => "Вид вдоль +Y (сзади)",
                        ViewCmd::Front => "Вид вдоль −Y (спереди)",
                        ViewCmd::Top => "Вид вдоль +Z (сверху)",
                        ViewCmd::Bottom => "Вид вдоль −Z (снизу)",
                        _ => "Вид по оси",
                    });
                }
            });
    }
}
