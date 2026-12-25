use std::time::Instant;
use std::io::Write;
use std::collections::HashSet;
use crate::app::{App, SelectMode, Tool};
use crate::stl_walls::mesh::Tri;
use super::{build_smooth_model_ctx_colored, scale_mm_per_meter, SmoothParams, repair, mesh_select};

/// Удаляет треугольники по индексам; цвета хранятся по 3 на треугольник.
fn remove_tri_indices(tris: &mut Vec<Tri>, colors: &mut Vec<[f32; 3]>, sel: &HashSet<usize>) {
    let per_vertex = colors.len() == tris.len() * 3;
    let mut nt: Vec<Tri> = Vec::with_capacity(tris.len());
    let mut nc: Vec<[f32; 3]> = Vec::with_capacity(colors.len());
    for (i, t) in tris.iter().enumerate() {
        if sel.contains(&i) { continue; }
        nt.push(*t);
        if per_vertex {
            nc.push(colors[i * 3]);
            nc.push(colors[i * 3 + 1]);
            nc.push(colors[i * 3 + 2]);
        }
    }
    *tris = nt;
    if per_vertex { *colors = nc; }
}

impl App {
    pub fn smooth_params(&self) -> SmoothParams {
        SmoothParams {
            resolution: self.smooth_resolution as usize,
            smooth: self.smooth_level.clamp(1, 10) as usize,
            inflate_mm: self.smooth_inflate_mm,
            target_mm: self.smooth_target_mm,
            mm_per_meter: scale_mm_per_meter(self.smooth_scale_denom),
            iso_radius: self.smooth_iso_radius.clamp(0.75, 1.60),
            fill_inside: self.smooth_fill_inside,
            fill_radius: self.smooth_fill_radius.clamp(2, 10),
        }
    }

    pub fn smooth_visible_count(&self) -> usize {
        let idx = self.active;
        let Some(src) = self.full.get(idx) else { return 0; };
        let hidden_ok = self.cleanup_hidden.is_empty()
            || self.auto_plan.cleanup_cloud.map(|c| c != idx).unwrap_or(true);
        if hidden_ok { return src.points.len(); }
        let hidden = &self.cleanup_hidden;
        src.points.iter().enumerate().filter(|(i, _)| !hidden.contains(i)).count()
    }

    /// Видимые точки и их цвета (для цветного предпросмотра).
    pub fn smooth_visible_points_colored(&self) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
        let idx = self.active;
        let Some(src) = self.full.get(idx) else { return (Vec::new(), Vec::new()); };
        let hidden_ok = self.cleanup_hidden.is_empty()
            || self.auto_plan.cleanup_cloud.map(|c| c != idx).unwrap_or(true);
        let hidden = &self.cleanup_hidden;
        let mut pts: Vec<[f32; 3]> = Vec::new();
        let mut cols: Vec<[f32; 3]> = Vec::new();
        if hidden_ok {
            for p in &src.points {
                pts.push(p.position);
                cols.push(p.color);
            }
        } else {
            for (i, p) in src.points.iter().enumerate() {
                if !hidden.contains(&i) {
                    pts.push(p.position);
                    cols.push(p.color);
                }
            }
        }
        (pts, cols)
    }

    pub fn smooth_panel(&mut self, ctx: &egui::Context) {
        let mut open = self.show_smooth_panel;
        let prev_mesh_visible = self.show_smooth_preview;
        let safe = crate::mobile_ui::window_safe_rect(ctx);
        let mobile = crate::mobile_ui::is_mobile(ctx);
        let pos = if mobile { egui::pos2(safe.left() + 8.0, safe.top() + 8.0) } else { egui::pos2(430.0, 120.0) };
        egui::Window::new("Гладкий STL (памятники / мосты)")
            .open(&mut open)
            .movable(true)
            .collapsible(true)
            .constrain_to(safe)
            .default_pos(pos)
            .default_size(egui::vec2(340.0, 380.0))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Детализация сетки").strong());
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.smooth_resolution, 128, "Быстро (128)");
                    ui.selectable_value(&mut self.smooth_resolution, 192, "Стандарт (192)");
                    ui.selectable_value(&mut self.smooth_resolution, 256, "Высокая (256)");
                });
                ui.separator();
                ui.label("Степень сглаживания (Taubin, 1..10):");
                ui.add(egui::Slider::new(&mut self.smooth_level, 1..=10).text("1..10"));
                ui.label("Порог оболочки / отверстий (воксели):");
                ui.add(egui::Slider::new(&mut self.smooth_iso_radius, 0.75..=1.60).text("0.75..1.60"));
                if ui.add_enabled(self.smooth_preview_rx.is_none(), egui::Button::new("🧱 Залить внутри (сфера с ограничением)")).clicked() {
                    self.smooth_fill_inside = true;
                    self.build_smooth_preview();
                }
                ui.label("Макс. радиус перекрытия проломов (воксели):");
                ui.add(egui::Slider::new(&mut self.smooth_fill_radius, 2..=10).text("2..10"));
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
                ui.checkbox(&mut self.show_smooth_preview, "Показывать 3D-предпросмотр STL");
                ui.checkbox(&mut self.show_smooth_points, "Показывать облако точек");
                ui.separator();
                if ui.button("👁 Построить / Обновить предпросмотр").clicked() {
                    self.build_smooth_preview();
                }
                let can_save = self.smooth_preview_ready && !self.smooth_stl_mesh.is_empty()
                    && self.stl_rx.is_none() && self.smooth_preview_rx.is_none();
                if ui.add_enabled(can_save, egui::Button::new("💾 Сохранить в STL")).clicked() {
                    self.save_smooth_preview();
                }
                if ui.add_enabled(can_save, egui::Button::new("💾 Сохранить Меш (OBJ)")).clicked() {
                    self.save_smooth_obj();
                }
                if ui.ctx().input(|i| i.key_pressed(egui::Key::Delete)) && !self.selected_triangles.is_empty() {
                    self.delete_selected_triangles();
                }
                let oe = self.smooth_open_edges;
                let oc = if oe == 0 { egui::Color32::from_rgb(80, 220, 120) } else { egui::Color32::from_rgb(240, 90, 80) };
                ui.colored_label(oc, format!("Открытых рёбер: {}", oe));
                ui.colored_label(egui::Color32::from_rgb(255, 160, 40),
                    format!("Выделено треугольников: {}", self.selected_triangles.len()));
                ui.checkbox(&mut self.smooth_heal_after_delete, "🩹 Заживлять срез после удаления");
                let auto_changed = ui.checkbox(&mut self.smooth_auto_stitch,
                    "🪡 Встраивать заплатку (выделите дыру рамкой или полилинией)").changed();
                if auto_changed && self.smooth_auto_stitch {
                    self.tool = Tool::Select;
                    self.select_cancel();
                    self.set_select_mode(SelectMode::Polyline);
                }
                if auto_changed && self.smooth_auto_stitch && self.selection_region().is_some()
                    && !self.smooth_preview_mesh.is_empty() {
                    self.stitch_selected_patch();
                }
                if self.smooth_auto_stitch {
                    ui.horizontal(|ui| {
                        ui.label("Выделение:");
                        let mut m = self.select_mode;
                        ui.radio_value(&mut m, SelectMode::Polyline, "Полилиния");
                        ui.radio_value(&mut m, SelectMode::Frame, "Рамка");
                        if m != self.select_mode {
                            self.tool = Tool::Select;
                            self.set_select_mode(m);
                        }
                    });
                    ui.label("Обведите дыру — заплатка встроится сразу.");
                }
                if ui.add_enabled(!self.selected_triangles.is_empty(),
                    egui::Button::new("🗑 Удалить выделенные треугольники (Del)")).clicked() {
                    self.delete_selected_triangles();
                }
                if ui.add_enabled(!self.selected_triangles.is_empty() && self.stitch_rx.is_none(),
                    egui::Button::new("🪡 Встроить заплатку в выделенную область")).clicked() {
                    self.stitch_selected_patch();
                }
                if ui.add_enabled(self.repair_rx.is_none() && !self.smooth_stl_mesh.is_empty(),
                    egui::Button::new("🔧 Восстановить сетку (исправить открытые рёбра)")).clicked() {
                    self.repair_smooth_mesh();
                }
                ui.separator();
                if self.smooth_preview_ready {
                    ui.label(format!("Предпросмотр: {} треугольников", self.smooth_preview_mesh.len()));
                }
                ui.label(format!("Точек к обработке: {}", self.smooth_visible_count()));
            });
        if self.show_smooth_preview != prev_mesh_visible {
            self.smooth_preview_dirty = true;
            // Галочка в дереве проекта и в окне инструмента должны совпадать.
            self.sync_smooth_mesh_visibility();
        }
        self.show_smooth_panel = open;
    }

    /// Строит сетку в фоне; результат сохраняется и сразу показывается в 3D-сцене.
    pub fn build_smooth_preview(&mut self) {
        if self.stl_rx.is_some() || self.smooth_preview_rx.is_some() {
            self.say("Построение уже выполняется...");
            return;
        }
        let (pts, cols) = self.smooth_visible_points_colored();
        if pts.len() < 50 { self.say("Слишком мало видимых точек для построения модели"); return; }
        // Прячем облако точек, чтобы цветная сетка читалась чисто.
        if let Some(v) = self.visible.get_mut(self.active) { *v = false; }
        self.smooth_preview_dirty = true;
        let params = self.smooth_params();
        self.smooth_preview_rx = Some(self.spawn_bg_task("Построение предпросмотра STL...", move |ctx| {
            let t0 = Instant::now();
            let res = build_smooth_model_ctx_colored(&pts, Some(cols.as_slice()), &params, Some(ctx));
            if res.tris.is_empty() {
                return Err("Не удалось построить изоповерхность (попробуйте изменить сглаживание)".to_string());
            }
            let dt = t0.elapsed().as_secs_f32();
            let msg = format!(
                "Предпросмотр готов: {} треугольников, {:.1} × {:.1} × {:.1} мм, {:.1} с",
                res.tris.len(), res.size_mm[0], res.size_mm[1], res.size_mm[2], dt);
            Ok((res.tris, res.world_tris, res.world_colors, res.world_to_mm, res.offset_mm, res.size_mm, res.points_used, msg))
        }));
    }

    /// Удаляет выделенные треугольники из preview/STL и при необходимости заживляет срез.
    pub fn delete_selected_triangles(&mut self) {
        if self.selected_triangles.is_empty() {
            self.say("Нет выделенных треугольников");
            return;
        }
        let sel: HashSet<usize> = self.selected_triangles.iter().copied().collect();
        self.push_smooth_undo();
        remove_tri_indices(&mut self.smooth_preview_mesh, &mut self.smooth_preview_colors, &sel);
        let mut no_colors: Vec<[f32; 3]> = Vec::new();
        remove_tri_indices(&mut self.smooth_stl_mesh, &mut no_colors, &sel);
        if self.smooth_heal_after_delete {
            let (w, c, _) = repair::repair_mesh(&self.smooth_preview_mesh, &self.smooth_preview_colors);
            self.smooth_preview_mesh = w;
            self.smooth_preview_colors = c;
            let (s, _, _) = repair::repair_mesh(&self.smooth_stl_mesh, &[]);
            self.smooth_stl_mesh = s;
        }
        self.selected_triangles.clear();
        self.smooth_open_edges = repair::count_open_edges(&self.smooth_stl_mesh);
        self.smooth_preview_ready = !self.smooth_preview_mesh.is_empty();
        self.smooth_preview_dirty = true;
        self.say(format!("Удалено треугольников: {}, открытых рёбер: {}", sel.len(), self.smooth_open_edges));
    }

    /// Фоновая тонкая заплатка по открытым граничным рёбрам внутри выделения.
    pub fn stitch_selected_patch(&mut self) {
        let Some(region) = self.selection_region_padded(10.0) else {
            self.say("Сначала выделите область рамкой или полилинией");
            return;
        };
        if self.smooth_preview_mesh.is_empty() {
            self.say("Сначала постройте предпросмотр");
            return;
        }
        if self.stitch_rx.is_some() { self.say("Заплатка уже строится..."); return; }
        let world = self.smooth_preview_mesh.clone();
        let colors = self.smooth_preview_colors.clone();
        let stl = self.smooth_stl_mesh.clone();
        let vp = self.view_proj;
        let (sw, sh) = (self.screen_size[0], self.screen_size[1]);
        self.stitch_rx = Some(self.spawn_bg_task("Встраивание заплатки...", move |ctx| {
            ctx.set(5);
            let (w, c, open_w) = repair::stitch_boundary_inside(&world, &colors,
                |p| mesh_select::inside_region_world(&region, &vp, sw, sh, p));
            ctx.set(60);
            let (s, open_s) = if stl.is_empty() {
                (Vec::new(), open_w)
            } else {
                let (s2, _, o2) = repair::repair_mesh(&stl, &[]);
                (s2, o2)
            };
            ctx.set(98);
            Ok((s, w, c, open_s))
        }));
    }

    /// Фоновое восстановление сетки: сварка, чистка, закрытие открытых рёбер.
    pub fn repair_smooth_mesh(&mut self) {
        if self.smooth_stl_mesh.is_empty() {
            self.say("Сначала постройте предпросмотр");
            return;
        }
        if self.repair_rx.is_some() {
            self.say("Восстановление уже выполняется...");
            return;
        }
        let stl = self.smooth_stl_mesh.clone();
        let world = self.smooth_preview_mesh.clone();
        let colors = self.smooth_preview_colors.clone();
        let before = self.smooth_open_edges;
        self.repair_rx = Some(self.spawn_bg_task("Восстановление сетки...", move |ctx| {
            ctx.set(5);
            let (stl2, _, open1) = repair::repair_mesh(&stl, &[]);
            ctx.set(60);
            let (world2, colors2, open2) = if world.is_empty() {
                (Vec::new(), Vec::new(), open1)
            } else {
                repair::repair_mesh(&world, &colors)
            };
            ctx.set(98);
            let msg = format!(
                "Восстановлено: открытых рёбер {} → {} (превью {}), треугольников {}",
                before, open1, open2, stl2.len());
            Ok((stl2, world2, colors2, open1))
        }));
    }

    /// Мгновенно пишет уже построенную сетку на диск.
    pub fn save_smooth_preview(&mut self) {
        if self.smooth_stl_mesh.is_empty() {
            self.say("Сначала постройте предпросмотр");
            return;
        }
        let mut tris = self.smooth_stl_mesh.clone();
        tris.extend(self.wall_patch_mm_tris());
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name("smooth_model.stl")
            .add_filter("STL (binary)", &["stl"])
            .save_file() else { return; };
        match super::save_smooth_stl(&path, &tris) {
            Ok(()) => self.say(format!(
                "Гладкий STL сохранён: {} треугольников — {}",
                tris.len(), path.display())),
            Err(e) => self.say(format!("Ошибка записи STL: {}", e)),
        }
    }

    /// Сохранение объединённой сетки (модель + заплатки) в OBJ.
    pub fn save_smooth_obj(&mut self) {
        let mut tris = self.smooth_stl_mesh.clone();
        tris.extend(self.wall_patch_mm_tris());
        if tris.is_empty() {
            self.say("Сначала постройте предпросмотр");
            return;
        }
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name("smooth_model.obj")
            .add_filter("OBJ", &["obj"])
            .save_file() else { return; };
        let res = (|| -> std::io::Result<()> {
            let f = std::fs::File::create(&path)?;
            let mut w = std::io::BufWriter::new(f);
            for t in &tris {
                writeln!(w, "v {} {} {}", t.a[0], t.a[1], t.a[2])?;
                writeln!(w, "v {} {} {}", t.b[0], t.b[1], t.b[2])?;
                writeln!(w, "v {} {} {}", t.c[0], t.c[1], t.c[2])?;
            }
            for i in 0..tris.len() {
                writeln!(w, "f {} {} {}", i * 3 + 1, i * 3 + 2, i * 3 + 3)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => self.say(format!("Меш OBJ сохранён: {} треугольников — {}", tris.len(), path.display())),
            Err(e) => self.say(format!("Ошибка записи OBJ: {}", e)),
        }
    }
}
