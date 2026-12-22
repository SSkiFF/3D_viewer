use super::*;

fn point_in_poly(p: egui::Pos2, poly: &[egui::Pos2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 { return false; }
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if (a.y > p.y) != (b.y > p.y) {
            let x = (b.x - a.x) * (p.y - a.y) / (b.y - a.y + 1e-9) + a.x;
            if p.x < x { inside = !inside; }
        }
        j = i;
    }
    inside
}

impl App {
    pub fn viewcube(&mut self, ctx: &egui::Context, avail: egui::Rect) {
        if self.show_splash || crate::file_browser::is_open() || self.exit_prompt.open { return; }
        // На мобильном экране видовой куб уменьшается в ~2.5–3 раза
        // (компактный размер ~56×56 логических пикселей в правом верхнем углу).
        let mobile = self.is_mobile || crate::mobile_ui::is_mobile(ctx);
        let ins = crate::mobile_ui::screen_insets(ctx);
        let (size, k) = if mobile {
            // Жёстко не больше 54×54 логических пикселей.
            let s = crate::mobile_ui::MOBILE_VIEWCUBE_SIZE;
            (egui::vec2(s.x.min(54.0), s.y.min(54.0)), 0.44)
        } else {
            (egui::vec2(112.0, 136.0), 1.0)
        };
        let pos = egui::pos2(
            avail.right() - size.x - if mobile { 6.0 + ins.right } else { 10.0 },
            if mobile { avail.top() + ins.top + 36.0 } else { avail.top() + 8.0 },
        );

        egui::Area::new(egui::Id::new("viewcube"))
            .fixed_pos(pos)
            .order(egui::Order::Background)
            .show(ctx, |ui| {
                let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
                let painter = ui.painter_at(rect);

                let home = egui::Rect::from_min_size(rect.left_top(), egui::vec2(24.0 * k, 22.0 * k));
                painter.rect_filled(home, 4.0, egui::Color32::from_black_alpha(150));
                painter.text(home.center(), egui::Align2::CENTER_CENTER, "⌂",
                    egui::FontId::proportional((15.0 * k).max(8.0)), egui::Color32::from_rgb(220, 220, 230));
                if resp.clicked() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if home.contains(p) {
                            self.view_cmd = Some(ViewCmd::Fit);
                            self.say("Вид: вписать облако");
                            return;
                        }
                    }
                }

                let center = egui::pos2(rect.center().x, rect.top() + 80.0 * k);
                let s = 33.0_f32 * k;

                let (sy, cy) = self.view_yaw.sin_cos();
                let (sp, cp) = self.view_pitch.sin_cos();
                let eye = Vec3::new(cp * cy, cp * sy, sp);
                let right = Vec3::new(-sy, cy, 0.0);
                let up = eye.cross(right).normalize_or_zero();
                let proj = |v: Vec3| egui::pos2(center.x + v.dot(right) * s, center.y - v.dot(up) * s);

                painter.circle_stroke(center, s * 1.75,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(30)));

                struct Face { n: Vec3, c: [Vec3; 4], label: &'static str, cmd: ViewCmd }
                let faces = [
                    Face { n: Vec3::new(0.0, -1.0, 0.0), label: "СПЕРЕДИ", cmd: ViewCmd::Front,
                        c: [Vec3::new(-1.0,-1.0,-1.0), Vec3::new(1.0,-1.0,-1.0), Vec3::new(1.0,-1.0,1.0), Vec3::new(-1.0,-1.0,1.0)] },
                    Face { n: Vec3::new(0.0, 1.0, 0.0), label: "СЗАДИ", cmd: ViewCmd::Back,
                        c: [Vec3::new(1.0,1.0,-1.0), Vec3::new(-1.0,1.0,-1.0), Vec3::new(-1.0,1.0,1.0), Vec3::new(1.0,1.0,1.0)] },
                    Face { n: Vec3::new(1.0, 0.0, 0.0), label: "СПРАВА", cmd: ViewCmd::Right,
                        c: [Vec3::new(1.0,-1.0,-1.0), Vec3::new(1.0,1.0,-1.0), Vec3::new(1.0,1.0,1.0), Vec3::new(1.0,-1.0,1.0)] },
                    Face { n: Vec3::new(-1.0, 0.0, 0.0), label: "СЛЕВА", cmd: ViewCmd::Left,
                        c: [Vec3::new(-1.0,1.0,-1.0), Vec3::new(-1.0,-1.0,-1.0), Vec3::new(-1.0,-1.0,1.0), Vec3::new(-1.0,1.0,1.0)] },
                    Face { n: Vec3::new(0.0, 0.0, 1.0), label: "СВЕРХУ", cmd: ViewCmd::Top,
                        c: [Vec3::new(-1.0,-1.0,1.0), Vec3::new(1.0,-1.0,1.0), Vec3::new(1.0,1.0,1.0), Vec3::new(-1.0,1.0,1.0)] },
                    Face { n: Vec3::new(0.0, 0.0, -1.0), label: "СНИЗУ", cmd: ViewCmd::Bottom,
                        c: [Vec3::new(-1.0,1.0,-1.0), Vec3::new(1.0,1.0,-1.0), Vec3::new(1.0,-1.0,-1.0), Vec3::new(-1.0,-1.0,-1.0)] },
                ];

                let mut vis: Vec<(usize, f32)> = Vec::new();
                for (i, f) in faces.iter().enumerate() {
                    let d = f.n.dot(eye);
                    if d > 0.02 { vis.push((i, d)); }
                }
                vis.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

                let hover = resp.hover_pos();
                let mut hit: Option<ViewCmd> = None;

                for &(i, d) in &vis {
                    let f = &faces[i];
                    let poly: Vec<egui::Pos2> = f.c.iter().map(|&v| proj(v)).collect();
                    let shade = (150.0 + 85.0 * d).clamp(0.0, 255.0) as u8;
                    let mut fill = egui::Color32::from_rgb(shade, shade, (shade as f32 * 1.03).min(255.0) as u8);
                    if let Some(h) = hover {
                        if point_in_poly(h, &poly) {
                            fill = egui::Color32::from_rgb(120, 170, 230);
                            if resp.clicked() { hit = Some(f.cmd); }
                        }
                    }
                    painter.add(egui::Shape::convex_polygon(poly.clone(), fill,
                        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(60, 60, 70))));
                    let mut cx = 0.0; let mut cy2 = 0.0;
                    for p in &poly { cx += p.x; cy2 += p.y; }
                    let c = egui::pos2(cx / 4.0, cy2 / 4.0);
                    if !mobile || s > 14.0 {
                        painter.text(c, egui::Align2::CENTER_CENTER, f.label,
                            egui::FontId::proportional((9.0 * k).max(5.0)), egui::Color32::from_rgb(25, 25, 35));
                    }
                }

                if let Some(cmd) = hit {
                    self.view_cmd = Some(cmd);
                    self.say("Вид изменён кубом");
                }
            });
    }
}