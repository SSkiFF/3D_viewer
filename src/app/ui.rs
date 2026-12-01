use super::*;
use crate::tools::classify;

impl App {
    fn swatch(ui: &mut egui::Ui, color: egui::Color32) {
        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, color);
    }

    fn class_color(k: usize) -> egui::Color32 {
        let c = classify::CLASS_COLORS[k];
        egui::Color32::from_rgb(
            (c[0] * 255.0).clamp(0.0, 255.0) as u8,
            (c[1] * 255.0).clamp(0.0, 255.0) as u8,
            (c[2] * 255.0).clamp(0.0, 255.0) as u8,
        )
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        // ---------- Заставка ----------
        if self.show_splash {
            let elapsed = self.splash_start.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
            if elapsed < 2.0 {
                let sr = ctx.screen_rect();
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("splash")));
                painter.rect_filled(sr, 0.0, egui::Color32::from_rgb(10, 10, 15));
                let font = egui::FontId::proportional(72.0);
                let galley = ctx.fonts(|f| f.layout_no_wrap("АртЁм!".to_string(), font, egui::Color32::from_rgb(255, 200, 50)));
                let pos = egui::pos2(sr.center().x - galley.size().x * 0.5, sr.center().y - galley.size().y * 0.5);
                painter.galley(pos, galley, egui::Color32::WHITE);
                ctx.request_repaint();
                return;
            } else {
                self.show_splash = false;
            }
        }

        // ---------- Фоновые задачи ----------
        if self.is_processing {
            if let (Some(w), Some(s)) = (&self.temp_walls_ref, &self.temp_status_ref) {
                if let Ok(st) = s.try_lock() {
                    if st.contains("Готово") {
                        if let Ok(wl) = w.try_lock() { self.walls = wl.clone(); self.walls_dirty = true; }
                        self.status_message = st.clone();
                        self.is_processing = false;
                    }
                }
            }
            ctx.request_repaint();
        }
        if self.is_classifying {
            let rx = self.classify_rx.take();
            if let Some(rx) = rx {
                match rx.try_recv() {
                    Ok(cl) => { self.apply_classes(cl); self.is_classifying = false; }
                    Err(mpsc::TryRecvError::Empty) => { self.classify_rx = Some(rx); }
                    Err(mpsc::TryRecvError::Disconnected) => { self.is_classifying = false; }
                }
            } else { self.is_classifying = false; }
            ctx.request_repaint();
        }
        if self.is_loading { ctx.request_repaint(); }

        // Смена инструмента — сброс состояний
        if self.tool != self.prev_tool {
            self.reset_select();
            self.reset_section();
            self.show_polyline_menu = false;
            self.prev_tool = self.tool;
        }

        // ---------- Верхняя панель ----------
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("📂 Открыть").on_hover_text("Загрузить облако точек или CAD").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Cloud/CAD", &["las", "laz", "e57", "txt", "dxf", "dwg"]).pick_file() {
                        self.request_load(p);
                    }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Стены").on_hover_text("Найти стены в активном облаке").clicked() { self.start_wall_detection(); }
                });
                ui.add_enabled_ui(!self.is_classifying && !self.clouds.is_empty(), |ui| {
                    if ui.button("🏷 Классификация").on_hover_text("7 классов").clicked() { self.start_classification(); }
                });
                if ui.button("💾 DXF").on_hover_text("Экспорт стен в DXF").clicked() {
                    if self.walls.is_empty() { self.status_message = "Нет стен!".to_string(); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf").add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) {
                            Ok(_) => self.status_message = "DXF сохранён".to_string(),
                            Err(e) => self.status_message = format!("Ошибка: {}", e),
                        }
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация").on_hover_text("ЛКМ вращение, ПКМ панорама, колесо зум/полёт");
                ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерить").on_hover_text("2 клика по точкам — расстояние");
                ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить").on_hover_text("Рамка / полилиния / DXF / выбор контура");
                ui.selectable_value(&mut self.tool, Tool::Section, "📐 Сечение").on_hover_text("Рамка на облаке → профиль во втором окне");
                ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                    if ui.button("✂ Оставить").on_hover_text("Оставить только выделенные точки").clicked() { self.crop_keep(); }
                    if ui.button("🗑 Удалить").on_hover_text("Удалить выделенные точки").clicked() { self.crop_remove(); }
                });
                ui.add_enabled_ui(self.has_cut_region(), |ui| {
                    if ui.button("🟢 Вырезать внутри").on_hover_text("Новое облако выр+N из точек внутри").clicked() { self.cut_inside(); }
                    if ui.button("🔴 Вырезать снаружи").on_hover_text("Новое облако выр+N из точек снаружи").clicked() { self.cut_outside(); }
                });
                ui.separator();
                if ui.button("Вписать").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изо").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
                ui.separator();
                if ui.button("🎨 Раскраска").on_hover_text("Режимы цвета + яркость/насыщенность").clicked() { self.show_color_menu = !self.show_color_menu; }
                if ui.button("📊 Состояние").clicked() { self.show_state = !self.show_state; }
                if ui.button("🗂 Легенда").clicked() { self.show_legend = !self.show_legend; }
                ui.separator();
                ui.label(&self.status_message);
            });
        });

        // ---------- Дерево проекта ----------
        egui::SidePanel::left("tree").default_width(280.0).show(ctx, |ui| {
            ui.heading("Проект");
            ui.separator();
            ui.label("Облака точек:");
            if self.clouds.is_empty() { ui.label("(пусто)"); }
            for i in 0..self.clouds.len() {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.visible[i], "");
                    let n = format!("{} ({} pts)", self.clouds[i].name, self.clouds[i].points.len());
                    let resp = ui.selectable_label(self.active == i, n);
                    if resp.clicked() && self.active != i {
                        self.active = i;
                        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
                        self.reset_select();
                        self.reset_section();
                        self.rebuild_display();
                    }
                    resp.context_menu(|ui| {
                        if ui.button("🗑 Удалить").clicked() { self.remove_cloud(i); ui.close_menu(); }
                        if ui.button("💾 Экспорт текущего отображения").clicked() { self.active = i; self.export_active(); ui.close_menu(); }
                    });
                });
            }
            ui.separator();
            ui.checkbox(&mut self.walls_visible, "Стены (линии)");
            for (i, w) in self.walls.iter().enumerate() {
                ui.label(format!("Стена #{}: L={:.2} Z={:.3}", i + 1, w.length(), w.avg_z));
            }
            ui.separator();
            ui.label(format!("Выделено: {}", self.selection.len()));
            ui.label("Измерения:");
            for (i, (a, b)) in self.measurements.iter().enumerate() {
                ui.label(format!("#{}: {:.3} м", i + 1, (*a - *b).length()));
            }
        });

        // ---------- Состояние ----------
        if self.show_state {
            egui::SidePanel::right("state").default_width(260.0).show(ctx, |ui| {
                ui.heading("Состояние");
                ui.separator();
                let total: u64 = self.clouds.iter().map(|c| c.points.len() as u64).sum();
                ui.label(format!("Загружено всего: {}", total));
                ui.label(format!("Показано сейчас: {}", self.shown_points));
                ui.label(format!("Недорисовано: {}", total.saturating_sub(self.shown_points)));
                ui.separator();
                ui.label(format!("CPU: {:.1}%", self.cpu_usage));
                let gb = 1024.0 * 1024.0 * 1024.0;
                ui.label(format!("RAM: {:.2} / {:.2} ГБ", self.mem_used as f64 / gb, self.mem_total as f64 / gb));
                if self.classified {
                    ui.separator();
                    ui.label("Классы:");
                    for k in 1..8 { ui.label(format!("{}: {}", classify::CLASS_NAMES[k], self.class_counts[k])); }
                }
            });
        }

        // ---------- Раскраска + ползунки ----------
        if self.show_color_menu {
            let mut open = true;
            let mut dragging = false;
            egui::Window::new("Раскраска")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 430.0)).default_size(egui::vec2(270.0, 260.0))
                .show(ctx, |ui| {
                    let mut changed = false;
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Rgb, "В цвете (RGB)").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Bright, "Яркий цвет").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Height, "По высоте (Z)").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Intensity, "По интенсивности").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Mono, "Монохром").changed();
                    ui.separator();
                    let r1 = ui.add(egui::Slider::new(&mut self.brightness, 0.2..=3.0).text("Яркость"));
                    let r2 = ui.add(egui::Slider::new(&mut self.saturation, 0.0..=3.0).text("Насыщенность"));
                    dragging = r1.dragged() || r2.dragged();
                    if ui.button("Сбросить ползунки").clicked() { self.brightness = 1.0; self.saturation = 1.0; changed = true; }
                    if self.color_mode == ColorMode::Mono {
                        ui.separator();
                        for i in 0..self.clouds.len() {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(self.clouds[i].name.clone()).weak());
                                if let Some(c) = self.mono_colors.get_mut(i) {
                                    if ui.color_edit_button_rgb(c).changed() { changed = true; }
                                }
                            });
                        }
                    }
                    if changed { self.recolor_all(); }
                });
            self.show_color_menu = open;
            if !dragging && ((self.brightness - self.applied_brightness).abs() > 1e-3
                || (self.saturation - self.applied_saturation).abs() > 1e-3) {
                self.recolor_all();
            }
        }

        // ---------- Выделение (4 режима) ----------
        if self.tool == Tool::Select {
            let mut open = true;
            egui::Window::new("Выделение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 150.0)).default_size(egui::vec2(280.0, 260.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Режим:").strong());
                    if ui.radio_value(&mut self.select_mode, SelectMode::Frame, "1. Рамка")
                        .on_hover_text("2 клика по облаку — прямоугольник").changed() { self.set_select_mode(SelectMode::Frame); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Polyline, "2. Полилиния")
                        .on_hover_text("ЛКМ по облаку — вершины, ПКМ — меню").changed() { self.set_select_mode(SelectMode::Polyline); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Dxf, "3. Загрузить DXF")
                        .on_hover_text("Импорт замкнутых LWPOLYLINE").changed() {
                        self.set_select_mode(SelectMode::Dxf);
                        if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() { self.select_load_dxf(&p); }
                    }
                    if ui.radio_value(&mut self.select_mode, SelectMode::MapPolyline, "4. Полилиния на карте")
                        .on_hover_text("Выбор ранее загруженного контура").changed() { self.set_select_mode(SelectMode::MapPolyline); }
                    ui.separator();
                    match self.select_mode {
                        SelectMode::Frame => { ui.label("ЛКМ: 1-й угол, затем 2-й угол"); }
                        SelectMode::Polyline => {
                            let n = match &self.select_state { SelectState::Drawing(v) => v.len(), SelectState::Closed(v) => v.len(), _ => 0 };
                            ui.label(format!("Вершин: {}", n));
                            ui.horizontal(|ui| {
                                if ui.button("✓ Замкнуть").clicked() { self.select_close(); }
                                if ui.button("↶ Отменить точку").clicked() { self.select_undo_last(); }
                            });
                            if ui.button("✖ Сбросить контур").clicked() { self.select_cancel(); }
                        }
                        SelectMode::Dxf => {
                            if ui.button("📂 Выбрать DXF...").clicked() {
                                if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() { self.select_load_dxf(&p); }
                            }
                        }
                        SelectMode::MapPolyline => {
                            if self.loaded_polys.is_empty() {
                                ui.label("Нет загруженных контуров.");
                                ui.label("Сначала загрузите DXF (режим 3).");
                            } else {
                                ui.label("Ранее загруженные контуры:");
                                let names: Vec<String> = self.loaded_polys.iter().map(|p| p.name.clone()).collect();
                                for (i, name) in names.iter().enumerate() {
                                    if ui.button(name).clicked() { self.select_choose_loaded(i); }
                                }
                            }
                        }
                    }
                    ui.separator();
                    ui.label(format!("Выделено точек: {}", self.select_points.len()));
                });
            if !open { self.cancel_tool(); }
        }

        // ---------- Сечение (рамка) ----------
        if self.tool == Tool::Section {
            let mut open = true;
            egui::Window::new("Сечение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(620.0, 150.0)).default_size(egui::vec2(300.0, 190.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Рамка сечения").strong());
                    ui.label("ЛКМ — 1-й угол рамки");
                    ui.label("ЛКМ — 2-й угол → профиль");
                    ui.label("ПКМ — отменить");
                    ui.separator();
                    let n = self.slice_points.len();
                    ui.label(format!("Точек в сечении: {}", n));
                    if ui.button("🔄 Новое сечение").clicked() { self.reset_section(); }
                    if n > 0 && ui.button("📈 Показать профиль").clicked() { self.show_slice_window = true; }
                });
            if !open { self.cancel_tool(); }
        }

        // ---------- Контекстное меню полилинии (ПКМ) ----------
        if self.show_polyline_menu {
            if let Some((mx, my)) = self.polyline_menu_pos {
                let mut open = true;
                egui::Window::new("Полилиния")
                    .open(&mut open).movable(false).collapsible(false).title_bar(true)
                    .fixed_pos(egui::pos2(mx, my)).default_size(egui::vec2(210.0, 160.0))
                    .show(ctx, |ui| {
                        if ui.button("✓ Закончить (замкнуть)").clicked() { self.select_close(); self.show_polyline_menu = false; }
                        if ui.button("⟳ Продолжить рисовать").clicked() { self.select_resume(); self.show_polyline_menu = false; }
                        if ui.button("↶ Отменить последнюю").clicked() { self.select_undo_last(); self.show_polyline_menu = false; }
                        if ui.button("✖ Отменить выделенное").clicked() { self.select_cancel(); self.show_polyline_menu = false; }
                    });
                if !open {
                    self.show_polyline_menu = false;
                    self.polyline_menu_pos = None;
                    self.cancel_tool();
                }
            } else {
                self.show_polyline_menu = false;
            }
        }

        // ---------- Профиль сечения (второе окно) ----------
        if self.show_slice_window {
            let mut open = true;
            egui::Window::new("Профиль сечения")
                .open(&mut open).movable(true).collapsible(true).resizable(true)
                .default_pos(egui::pos2(120.0, 120.0)).default_size(egui::vec2(660.0, 430.0))
                .show(ctx, |ui| {
                    ui.label(format!("Точек: {}", self.slice_points.len()));
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(620.0, 340.0), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 20, 25));
                    if self.slice_points.len() >= 2 {
                        let mut t_min = f32::MAX; let mut t_max = f32::MIN;
                        let mut z_min = f32::MAX; let mut z_max = f32::MIN;
                        for p in &self.slice_points {
                            t_min = t_min.min(p.t); t_max = t_max.max(p.t);
                            z_min = z_min.min(p.z); z_max = z_max.max(p.z);
                        }
                        let t_span = (t_max - t_min).max(0.01);
                        let z_span = (z_max - z_min).max(0.01);
                        let stride = (self.slice_points.len() / 20_000).max(1);
                        for p in self.slice_points.iter().step_by(stride) {
                            let x = rect.left() + 4.0 + ((p.t - t_min) / t_span) * (rect.width() - 8.0);
                            let y = rect.bottom() - 4.0 - ((p.z - z_min) / z_span) * (rect.height() - 8.0);
                            painter.rect_filled(
                                egui::Rect::from_center_size(egui::pos2(x, y), egui::vec2(1.6, 1.6)), 0.0,
                                egui::Color32::from_rgb(
                                    (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[2] * 255.0).clamp(0.0, 255.0) as u8));
                        }
                        ui.label(format!("Дистанция: {:.2}–{:.2} м | Высота: {:.2}–{:.2} м", t_min, t_max, z_min, z_max));
                    } else {
                        ui.label("Постройте рамку сечения (2 клика ЛКМ по облаку)");
                    }
                });
            self.show_slice_window = open;
        }

        // ---------- Легенда ----------
        if self.show_legend {
            let mut open = true;
            egui::Window::new("Легенда")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(300.0, 96.0)).default_size(egui::vec2(260.0, 300.0))
                .show(ctx, |ui| {
                    if self.classified {
                        ui.label(egui::RichText::new("Классы (чекбокс = видимость)").strong());
                        let mut changed = false;
                        for k in 1..8 {
                            ui.horizontal(|ui| {
                                Self::swatch(ui, Self::class_color(k));
                                if ui.checkbox(&mut self.class_visible[k],
                                    format!("{} ({})", classify::CLASS_NAMES[k], self.class_counts[k])).changed() { changed = true; }
                            });
                        }
                        if changed { self.rebuild_display(); }
                        ui.separator();
                    } else {
                        let mname = match self.color_mode {
                            ColorMode::Rgb => "Облако (RGB)", ColorMode::Bright => "Облако (яркий)",
                            ColorMode::Height => "Высота (Z)", ColorMode::Intensity => "Интенсивность",
                            ColorMode::Mono => "Монохром",
                        };
                        ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(200, 200, 200)); ui.label(mname); });
                    }
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 204, 0)); ui.checkbox(&mut self.walls_visible, "Стены"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(0, 255, 255)); ui.label("Выделение"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 0, 255)); ui.label("Измерения"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(51, 255, 102)); ui.label("Рамка сечения"); });
                    ui.separator();
                    if let Some(c) = self.clouds.get(self.active) {
                        ui.label(format!("Активное: {}", c.name));
                        ui.label(format!("Точек: {}", c.points.len()));
                    }
                });
            self.show_legend = open;
        }

        // ---------- Координаты курсора ----------
        {
            let text = match self.cursor_world {
                Some([x, y, z]) => format!("X: {:.3}   Y: {:.3}   Z: {:.3}", x, y, z),
                None => "Курсор вне облака".to_string(),
            };
            let font = egui::FontId::monospace(14.0);
            let sr = ctx.screen_rect();
            let galley = ctx.fonts(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
            let pos = egui::pos2(sr.right() - 14.0, sr.bottom() - 14.0);
            let rect = egui::Align2::RIGHT_BOTTOM.anchor_size(pos, galley.size());
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("coords")));
            painter.rect_filled(rect.expand(6.0), 4.0, egui::Color32::from_black_alpha(190));
            painter.galley(rect.min, galley, egui::Color32::WHITE);
        }

        // ---------- Подсказки ----------
        let hr = ctx.available_rect();
        egui::Area::new(egui::Id::new("hints"))
            .fixed_pos(egui::pos2(hr.left() + 12.0, hr.bottom() - 132.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                    ui.label("ЛКМ — вращение / инструмент");
                    ui.label("ПКМ/СКМ — панорама, колесо — зум/полёт");
                    ui.label("2×ЛКМ — центр вращения на точке");
                    ui.label("W/S/A/D — полёт, Q/E — вниз/вверх");
                    ui.label("⬚ Выделить: рамка / полилиния / DXF / контур");
                    ui.label("📐 Сечение: рамка → профиль");
                    ui.label("Крестик в окне инструмента — отмена и просмотр");
                });
            });
    }
}