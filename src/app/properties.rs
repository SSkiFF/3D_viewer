use super::*;

impl App {
    fn ensure_hist(&mut self) {
        let key = (self.active, self.clouds.get(self.active).map(|c| c.points.len()).unwrap_or(0));
        if self.hist_key == key && !self.hist.is_empty() { return; }
        self.hist_key = key;
        self.hist = vec![0.0; 64];
        self.hist_max = 1.0;
        let Some(c) = self.clouds.get(self.active) else { return; };
        if c.points.is_empty() { return; }
        let step = (c.points.len() / 200_000).max(1);
        let mut imax = 0.0f32;
        for p in c.points.iter().step_by(step) { if p.intensity > imax { imax = p.intensity; } }
        if imax <= 1e-6 { imax = 1.0; }
        self.hist_max = imax;
        let mut counts = [0u32; 64];
        for p in c.points.iter().step_by(step) {
            let t = (p.intensity / imax).clamp(0.0, 1.0);
            let b = ((t * 63.0) as usize).min(63);
            counts[b] += 1;
        }
        let mx = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
        for i in 0..64 { self.hist[i] = counts[i] as f32 / mx; }
    }

    pub fn properties_panel(&mut self, ctx: &egui::Context) {
        if self.show_shift_dialog {
            let mut open = true;
            egui::Window::new("Глобальный сдвиг и масштаб")
                .open(&mut open).movable(true).collapsible(false)
                .default_pos(egui::pos2(420.0, 260.0))
                .show(ctx, |ui| {
                    ui.label("Сдвиг, м:");
                    ui.horizontal(|ui| {
                        ui.label("X"); ui.add(egui::DragValue::new(&mut self.shift_vals[0]).speed(0.1));
                        ui.label("Y"); ui.add(egui::DragValue::new(&mut self.shift_vals[1]).speed(0.1));
                        ui.label("Z"); ui.add(egui::DragValue::new(&mut self.shift_vals[2]).speed(0.1));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Масштаб:");
                        ui.add(egui::DragValue::new(&mut self.scale_val).speed(0.01).range(0.001..=1000.0));
                    });
                    ui.label(egui::RichText::new("Применяется к активному облаку (исходник в проекте меняется)").weak().small());
                    if ui.button("Применить").clicked() {
                        self.apply_shift_scale();
                        self.show_shift_dialog = false;
                    }
                });
            self.show_shift_dialog = open;
        }

        if !self.show_props { return; }

        egui::SidePanel::right("props")
            .default_width(300.0)
            .width_range(260.0..=420.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Свойства");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").clicked() { self.show_props = false; }
                    });
                });
                ui.separator();

                // Свойства активного 3D-меша проекта (дерево «3D-модели (меши)»).
                if let Some(mi) = self.active_mesh {
                    let info = self.project_meshes.get(mi).map(|m| {
                        (m.name.clone(), m.source_kind.label().to_string(), m.triangle_count(),
                         m.bounds_scene(), m.visible)
                    });
                    if let Some((name, kind, tri_n, bounds, visible)) = info {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Меш").weak());
                            ui.label(egui::RichText::new(name).strong());
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Источник").weak());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(kind);
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Треугольников").weak());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(crate::app::fmt_tris(tri_n));
                            });
                        });
                        if let Some((mn, mx)) = bounds {
                            let d = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Габариты").weak());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(format!("{:.2} × {:.2} × {:.2} м", d[0], d[1], d[2]));
                                });
                            });
                        }
                        let mut vis = visible;
                        if ui.checkbox(&mut vis, "Видимый в 3D-сцене").changed() {
                            let smooth = self.project_meshes.get(mi).map(|m| m.source_kind) == Some(crate::app::MeshSourceKind::SmoothStl);
                            if let Some(m) = self.project_meshes.get_mut(mi) { m.visible = vis; }
                            if smooth {
                                self.show_smooth_preview = vis;
                                self.smooth_preview_dirty = true;
                            }
                            self.mesh_dirty = true;
                        }
                        ui.horizontal(|ui| {
                            if ui.button("🎯 Приблизиться").clicked() { self.focus_project_mesh(mi); }
                            if ui.button("💾 STL").clicked() { self.export_project_mesh_stl(mi); }
                        });
                        ui.separator();
                    }
                }

                let idx = self.active;
                if idx >= self.clouds.len() {
                    ui.label("Нет активного облака.");
                    return;
                }

                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Имя");
                        ui.text_edit_singleline(&mut self.clouds[idx].name);
                    });
                    let (n, bmin, bmax, fname) = {
                        let c = &self.clouds[idx];
                        (c.points.len(), c.bounds_min, c.bounds_max, c.name.clone())
                    };
                    let offset = self.real_offset();
                    let row = |ui: &mut egui::Ui, k: &str, v: String| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(k).weak());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(v);
                            });
                        });
                    };
                    let c = &self.clouds[idx];
let type_str = if !c.lines.is_empty() {
    format!("CAD ({} линий)", c.lines.len())
} else {
    "Облако точек".into()
};
row(ui, "Тип", type_str);
                    row(ui, "Точки", format!("{}", n));
                    row(ui, "Цвета (RGB)", "да".into());
                    row(ui, "Сетка тайлов", "576 ячеек · 24×24".into());
                    let mb = 1024.0 * 1024.0;
                    row(ui, "Память (ОЗУ)", format!("{:.2} ГБ", (n as f64 * 28.0 * 2.0) / (mb * 1024.0)));
                    row(ui, "Память GPU", format!("{:.1} МБ", (n as f64 * 28.0) / mb));
                    ui.label(egui::RichText::new(format!("Файл: {}", fname)).weak().small());
                    // Блок «Высота DWG/DXF» для активного чертежа.
                    if self.clouds[idx].is_cad {
                        ui.separator();
                        ui.label(egui::RichText::new("Высота DWG/DXF").strong());
                        let (nlines, bmin, bmax) = {
                            let c = &self.clouds[idx];
                            (c.lines.len(), c.bounds_min, c.bounds_max)
                        };
                        // inf/NaN (плоский CAD/КПТ без облака точек) показываем как 0.0.
                        let fin = |v: f64| -> f64 { if v.is_finite() { v } else { 0.0 } };
                        let mut real_min = [
                            fin(bmin.x as f64 + offset[0]),
                            fin(bmin.y as f64 + offset[1]),
                            fin(bmin.z as f64 + offset[2]),
                        ];
                        let mut real_max = [
                            fin(bmax.x as f64 + offset[0]),
                            fin(bmax.y as f64 + offset[1]),
                            fin(bmax.z as f64 + offset[2]),
                        ];
                        for a in 0..3 {
                            if real_max[a] < real_min[a] { real_max[a] = real_min[a]; }
                        }
                        if !real_min[2].is_finite() || !real_max[2].is_finite() || real_min[2] > real_max[2] {
                            real_min[2] = 0.0;
                            real_max[2] = 0.0;
                        }
                        row(ui, "Линий/примитивов", format!("{}", nlines));
                        row(ui, "Min X/Y/Z", format!("{:.3}  {:.3}  {:.3}", real_min[0], real_min[1], real_min[2]));
                        row(ui, "Max X/Y/Z", format!("{:.3}  {:.3}  {:.3}", real_max[0], real_max[1], real_max[2]));
                        let cur_z = self.cloud_real_min_z(idx).filter(|z| z.is_finite()).unwrap_or(0.0);
                        let mut z_val = cur_z;
                        ui.horizontal(|ui| {
                            ui.label("Z, м");
                            if ui.add(egui::DragValue::new(&mut z_val).speed(0.01).max_decimals(3)).changed() {
                                self.set_cloud_real_min_z(idx, z_val);
                            }
                        });
                        let target_cloud_z = self.clouds.iter().enumerate()
                            .filter(|(j, c)| *j != idx && !c.is_cad && !c.points.is_empty())
                            .filter_map(|(j, _)| self.cloud_real_min_z(j))
                            .reduce(f64::min);
                        if let Some(tz) = target_cloud_z.filter(|z| z.is_finite()) {
                            if ui.button("К низу облака").clicked() {
                                self.set_cloud_real_min_z(idx, tz);
                            }
                        }
                    }
                    ui.separator();

                    ui.label(egui::RichText::new("Вид").strong());
                    if idx < self.visible.len() {
                        ui.checkbox(&mut self.visible[idx], "Видимость");
                    }
                    ui.checkbox(&mut self.show_bounds, "Габариты (рамка в 3D)");
                    ui.checkbox(&mut self.show_octree, "Показать ячейки сетки");
                    let mut shape_changed = false;
ui.horizontal(|ui| {
    ui.label("Размер точек");
    ui.add(egui::Slider::new(&mut self.point_size, 1.0..=10.0).show_value(false));
    ui.label(format!("{:.0} пкс", self.point_size));
});
ui.horizontal(|ui| {
    shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Points, "1. Точки").changed();
    shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Squares, "2. Квадраты").changed();
    shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Spheres, "3. Сферы").changed();
});
if shape_changed { self.rebuild_display(); }
                    ui.horizontal(|ui| {
                        ui.label("Цвета");
                        let prev = self.color_mode;
                        egui::ComboBox::from_id_salt("props_colors")
                            .selected_text(match self.color_mode {
                                ColorMode::Rgb => "RGB",
                                ColorMode::Bright => "Яркий",
                                ColorMode::Height => "Высота",
                                ColorMode::Intensity => "Интенсивность",
                                ColorMode::Mono => "Монохром",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.color_mode, ColorMode::Rgb, "RGB");
                                ui.selectable_value(&mut self.color_mode, ColorMode::Bright, "Яркий");
                                ui.selectable_value(&mut self.color_mode, ColorMode::Height, "Высота");
                                ui.selectable_value(&mut self.color_mode, ColorMode::Intensity, "Интенсивность");
                                ui.selectable_value(&mut self.color_mode, ColorMode::Mono, "Монохром");
                            });
                        if self.color_mode != prev { self.recolor_all(); }
                    });
                    ui.separator();

                    ui.label(egui::RichText::new("Глобальный сдвиг и масштаб").strong());
                    row(ui, "Сдвиг", format!("{:.3}  {:.3}  {:.3}",
                        self.shift_vals[0], self.shift_vals[1], self.shift_vals[2]));
                    row(ui, "Масштаб", format!("{}", self.scale_val));
                    if ui.button("Изменить...").clicked() { self.show_shift_dialog = true; }
                    ui.separator();

                    if self.clouds.get(self.active).map(|c| c.is_cad).unwrap_or(false) {
                        ui.label(egui::RichText::new("Юстировка чертежа DWG/DXF").strong());
                        let mut fix = self.clouds[self.active].cad_fix;
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            changed |= ui.add(egui::DragValue::new(&mut fix[0]).speed(0.05).prefix("X ")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut fix[1]).speed(0.05).prefix("Y ")).changed();
                            changed |= ui.add(egui::DragValue::new(&mut fix[2]).speed(0.05).prefix("Z ")).changed();
                        });
                        changed |= ui
                            .add(egui::Slider::new(&mut fix[3], -180.0..=180.0).text("поворот, °"))
                            .changed();
                        if changed {
                            self.record_cad_fix_undo(self.active, "Юстировка чертежа");
                            self.clouds[self.active].cad_fix = fix;
                            if let Some(f) = self.full.get_mut(self.active) { f.cad_fix = fix; }
                            self.cad_lines_dirty = true;
                        }
                        if ui.button("↺ Сбросить юстировку").clicked() {
                            self.record_cad_fix_undo(self.active, "Сброс юстировки чертежа");
                            self.clouds[self.active].cad_fix = [0.0; 4];
                            if let Some(f) = self.full.get_mut(self.active) { f.cad_fix = [0.0; 4]; }
                            self.cad_lines_dirty = true;
                        }
                        ui.label(egui::RichText::new("Сдвиг/поворот применяются к чертежу поверх облака").weak());
                        ui.separator();
                    }

                    ui.label(egui::RichText::new("Габариты (глобальные координаты)").strong());
                    let g = |v: Vec3| [v.x as f64 + offset[0], v.y as f64 + offset[1], v.z as f64 + offset[2]];
                    let mn = g(bmin);
                    let mx = g(bmax);
                    row(ui, "Мин.", format!("{:.3}  {:.3}  {:.3}", mn[0], mn[1], mn[2]));
                    row(ui, "Макс.", format!("{:.3}  {:.3}  {:.3}", mx[0], mx[1], mx[2]));
                    row(ui, "Размер", format!("{:.3}  {:.3}  {:.3}", mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]));
                    row(ui, "Центр", format!("{:.3}  {:.3}  {:.3}",
                        (mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5));
                    ui.separator();

                    ui.label(egui::RichText::new("Скалярные поля").strong());
                    ui.horizontal(|ui| {
                        ui.label("Активное");
                        let prev = self.color_mode;
                        egui::ComboBox::from_id_salt("props_scalar")
                            .selected_text(match self.color_mode {
                                ColorMode::Height => "Height",
                                _ => "Intensity",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.color_mode, ColorMode::Intensity, "Intensity");
                                ui.selectable_value(&mut self.color_mode, ColorMode::Height, "Height");
                            });
                        if self.color_mode != prev { self.recolor_all(); }
                    });
                    let mut show_scalar = matches!(self.color_mode, ColorMode::Intensity | ColorMode::Height);
                    if ui.checkbox(&mut show_scalar, "Показать скалярное поле").changed() {
                        self.color_mode = if show_scalar { ColorMode::Intensity } else { ColorMode::Rgb };
                        self.recolor_all();
                    }
                    self.ensure_hist();
                    row(ui, "Диапазон", format!("0 – {:.4}", self.hist_max));
                    ui.horizontal(|ui| {
                        ui.label("Цветовая шкала");
                        let prev = self.ramp;
                        egui::ComboBox::from_id_salt("props_ramp")
                            .selected_text(match self.ramp {
                                Ramp::Bgyr => "Blue > Green > Yellow > Red",
                                Ramp::Viridis => "Viridis",
                                Ramp::Gray => "Gray",
                                Ramp::Thermal => "Thermal",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.ramp, Ramp::Bgyr, "Blue > Green > Yellow > Red");
                                ui.selectable_value(&mut self.ramp, Ramp::Viridis, "Viridis");
                                ui.selectable_value(&mut self.ramp, Ramp::Gray, "Gray");
                                ui.selectable_value(&mut self.ramp, Ramp::Thermal, "Thermal");
                            });
                        if self.ramp != prev { self.recolor_all(); }
                    });

                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(120.0), 72.0), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 3.0, egui::Color32::from_rgb(16, 16, 20));
                    let bins = self.hist.len().max(1);
                    let bw = rect.width() / bins as f32;
                    for i in 0..self.hist.len() {
                        let h = self.hist[i].clamp(0.0, 1.0) * (rect.height() - 6.0);
                        if h <= 0.0 { continue; }
                        let t = i as f32 / (bins as f32 - 1.0).max(1.0);
                        let c = color::ramp_for(self.ramp, t);
                        let col = egui::Color32::from_rgb(
                            (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
                        let x0 = rect.left() + i as f32 * bw;
                        painter.rect_filled(
                            egui::Rect::from_min_max(
                                egui::pos2(x0, rect.bottom() - 3.0 - h),
                                egui::pos2(x0 + (bw - 0.5).max(0.5), rect.bottom() - 3.0)),
                            0.0, col);
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("0").weak().small());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(format!("{:.3}", self.hist_max)).weak().small());
                        });
                    });
                    ui.separator();

                    ui.label(egui::RichText::new(format!("{}", self.cuts_dir.display())).weak().small());
                    if ui.button("📂 Открыть папку вырезок").clicked() {
                        let _ = self.ensure_cuts_dir();
                        let _ = std::process::Command::new("explorer").arg(&self.cuts_dir).spawn();
                    }
                });
            });
    }
}