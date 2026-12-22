use std::time::Instant;
use crate::app::App;
use super::{build_smooth_model_ctx, scale_mm_per_meter, SmoothParams};

impl App {
    pub fn smooth_params(&self) -> SmoothParams {
        SmoothParams {
            resolution: self.smooth_resolution as usize,
            smooth: self.smooth_level.clamp(1, 10) as usize,
            inflate_mm: self.smooth_inflate_mm,
            target_mm: self.smooth_target_mm,
            mm_per_meter: scale_mm_per_meter(self.smooth_scale_denom),
        }
    }

    /// Видимые точки активного облака (с учётом скрытых очисткой auto_plan).
    pub fn smooth_visible_points(&self) -> Vec<[f32; 3]> {
        let idx = self.active;
        let Some(src) = self.full.get(idx) else { return Vec::new(); };
        let hidden_ok = self.cleanup_hidden.is_empty()
            || self.auto_plan.cleanup_cloud.map(|c| c != idx).unwrap_or(true);
        let hidden = &self.cleanup_hidden;
        let mut pts: Vec<[f32; 3]> = Vec::new();
        if hidden_ok {
            for p in &src.points { pts.push(p.position); }
        } else {
            // cleanup_hidden относится к индексам full[cloud]; берём только не скрытые.
            for (i, p) in src.points.iter().enumerate() {
                if !hidden.contains(&i) { pts.push(p.position); }
            }
        }
        pts
    }

    pub fn smooth_panel(&mut self, ctx: &egui::Context) {
        let mut open = self.show_smooth_panel;
        let safe = crate::mobile_ui::window_safe_rect(ctx);
        let mobile = crate::mobile_ui::is_mobile(ctx);
        let pos = if mobile { egui::pos2(safe.left() + 8.0, safe.top() + 8.0) } else { egui::pos2(360.0, 160.0) };
        egui::Window::new("Гладкий STL (памятники / мосты)")
            .open(&mut open)
            .movable(true)
            .collapsible(true)
            .constrain_to(safe)
            .default_pos(pos)
            .default_size(egui::vec2(340.0, 340.0))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Детализация сетки").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.smooth_resolution, 128, "Быстро (128)");
                    ui.selectable_value(&mut self.smooth_resolution, 192, "Стандарт (192)");
                    ui.selectable_value(&mut self.smooth_resolution, 256, "Высокая (256)");
                });
                ui.separator();
                ui.label("Степень сглаживания (усреднение точек):");
                ui.add(egui::Slider::new(&mut self.smooth_level, 1..=10).text("1..10"));
                ui.label("Толщина оболочки / заполнение (мм):");
                ui.add(egui::DragValue::new(&mut self.smooth_inflate_mm).speed(0.2).clamp_range(0.0..=10.0));
                ui.separator();
                ui.label(egui::RichText::new("Масштаб / целевой размер").strong());
                ui.horizontal(|ui| {
                    ui.label("Масштаб:");
                    let cur = match self.smooth_scale_denom {
                        d if d <= 0.0 || (d - 1.0).abs() < 1e-6 => "1:1",
                        d if (d - 50.0).abs() < 1e-3 => "1:50",
                        d if (d - 100.0).abs() < 1e-3 => "1:100",
                        d if (d - 200.0).abs() < 1e-3 => "1:200",
                        _ => "1:100",
                    };
                    egui::ComboBox::from_id_source("smooth_scale")
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.smooth_scale_denom, 50.0, "1:50");
                            ui.selectable_value(&mut self.smooth_scale_denom, 100.0, "1:100");
                            ui.selectable_value(&mut self.smooth_scale_denom, 200.0, "1:200");
                            ui.selectable_value(&mut self.smooth_scale_denom, 1.0, "1:1");
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Целевой макс. размер (мм, 0 = по масштабу):");
                    ui.add(egui::DragValue::new(&mut self.smooth_target_mm).speed(5.0).clamp_range(0.0..=1000.0));
                });
                ui.separator();
                ui.label(format!("Точек к обработке: {}", self.smooth_visible_points().len()));
                if ui.button("Экспортировать гладкий STL").clicked() {
                    self.export_smooth_stl();
                }
            });
        self.show_smooth_panel = open;
    }

    pub fn export_smooth_stl(&mut self) {
        if self.clouds.is_empty() { self.say("Сначала загрузите облако!"); return; }
        if self.stl_rx.is_some() { self.say("Построение STL уже выполняется..."); return; }
        let pts = self.smooth_visible_points();
        if pts.len() < 50 { self.say("Слишком мало видимых точек для построения модели"); return; }
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name("smooth_model.stl")
            .add_filter("STL (binary)", &["stl"])
            .save_file() else { return; };
        let params = self.smooth_params();
        self.stl_rx = Some(self.spawn_stl_task("Построение сетки STL...", path.clone(), move |ctx| {
            let t0 = Instant::now();
            let res = build_smooth_model_ctx(&pts, &params, Some(ctx));
            if res.tris.is_empty() {
                return Err("Не удалось построить изоповерхность (попробуйте изменить сглаживание)".to_string());
            }
            let dt = t0.elapsed().as_secs_f32();
            super::save_smooth_stl(&path, &res.tris).map_err(|e| format!("Ошибка записи STL: {}", e))?;
            Ok(format!(
                "Гладкий STL сохранён: {} треугольников, {:.1} × {:.1} × {:.1} мм, {:.1} с — {}",
                res.tris.len(), res.size_mm[0], res.size_mm[1], res.size_mm[2], dt, path.display()))
        }));
    }
}
