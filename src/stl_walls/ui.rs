use crate::app::App;
use super::mesh::{build_wall_mesh, scale_mm_per_meter, StlParams};

impl App {
    pub fn stl_params(&self) -> StlParams {
        StlParams {
            mm_per_meter: scale_mm_per_meter(self.stl_scale_denom),
            wall_thickness_mm: self.stl_wall_thickness,
            base_plate: self.stl_base_plate,
            base_thickness_mm: self.stl_base_thickness,
        }
    }

    pub fn stl_preview_size(&self) -> Option<[f32; 3]> {
        let seg = self.seg_result.as_ref()?;
        if seg.walls.is_empty() { return None; }
        Some(build_wall_mesh(seg, &self.stl_params()).size_mm)
    }

    pub fn export_walls_stl(&mut self) {
        let Some(seg) = self.seg_result.clone() else { self.say("Сначала выполните сегментацию стен"); return; };
        if seg.walls.is_empty() { self.say("Стены не найдены — нечего экспортировать"); return; }
        if self.stl_rx.is_some() { self.say("Построение STL уже выполняется..."); return; }
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name("walls_model.stl")
            .add_filter("STL (binary)", &["stl"])
            .save_file() else { return; };
        let params = self.stl_params();
        self.stl_rx = Some(self.spawn_stl_task("Генерация STL стен...", path.clone(), move |ctx| {
            let _ = ctx.tick(10);
            let mesh = build_wall_mesh(&seg, &params);
            if ctx.tick(70) { return Err("__CANCELLED__".into()); }
            if mesh.tris.is_empty() { return Err("Нет треугольников для экспорта".to_string()); }
            super::writer::write_binary_stl(&path, &mesh.tris).map_err(|e| format!("Ошибка записи STL: {}", e))?;
            let _ = ctx.tick(100);
            Ok(format!(
                "STL сохранён: {} треугольников, {:.1} × {:.1} × {:.1} мм — {}",
                mesh.tris.len(), mesh.size_mm[0], mesh.size_mm[1], mesh.size_mm[2], path.display()))
        }));
    }

    pub fn stl_export_section(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(egui::RichText::new("Экспорт стен в STL (для 3D-печати)").strong());
        ui.horizontal(|ui| {
            ui.label("Масштаб:");
            let cur = match self.stl_scale_denom {
                d if d <= 0.0 || (d - 1.0).abs() < 1e-6 => "1:1 (исходные единицы для CAD)",
                d if (d - 50.0).abs() < 1e-3 => "1:50",
                d if (d - 100.0).abs() < 1e-3 => "1:100",
                d if (d - 200.0).abs() < 1e-3 => "1:200",
                _ => "1:100",
            };
            egui::ComboBox::from_id_source("stl_scale")
                .selected_text(cur)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.stl_scale_denom, 50.0, "1:50");
                    ui.selectable_value(&mut self.stl_scale_denom, 100.0, "1:100");
                    ui.selectable_value(&mut self.stl_scale_denom, 200.0, "1:200");
                    ui.selectable_value(&mut self.stl_scale_denom, 1.0, "1:1 (исходные единицы для CAD)");
                });
        });
        ui.horizontal(|ui| {
            ui.label("Толщина стен (мм):");
            ui.add(egui::DragValue::new(&mut self.stl_wall_thickness).speed(0.4).clamp_range(0.4..=20.0));
        });
        ui.checkbox(&mut self.stl_base_plate, "Добавить подложку (пол)");
        ui.add_enabled_ui(self.stl_base_plate, |ui| {
            ui.horizontal(|ui| {
                ui.label("Толщина подложки (мм):");
                ui.add(egui::DragValue::new(&mut self.stl_base_thickness).speed(0.4).clamp_range(0.4..=20.0));
            });
        });
        if let Some(sz) = self.stl_preview_size() {
            ui.label(format!("Размер модели: {:.0} × {:.0} × {:.0} мм", sz[0], sz[1], sz[2]));
        } else {
            ui.label(egui::RichText::new("Нет данных о стенах — запустите сегментацию").weak());
        }
        if ui.add_enabled(self.seg_result.is_some(), egui::Button::new("👁 Показать модель стен в 3D (в проект)")).clicked() {
            self.register_walls_mesh();
        }
        if ui.button("💾 Сохранить стены в STL").clicked() {
            self.export_walls_stl();
        }
    }
}
