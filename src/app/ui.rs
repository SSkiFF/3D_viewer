use super::*;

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
            }
            self.show_splash = false;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.esc_action(); }

        self.sync_log();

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

        if self.tool != self.prev_tool {
            self.reset_select();
            self.reset_section();
            self.snap_marker = None;
            self.show_polyline_menu = false;
            self.prev_tool = self.tool;
        }

        // Диалог выбора оси сечения
        if self.tool == Tool::Section && self.section_axis.is_none() && !self.show_section_axis_dialog {
            self.show_section_axis_dialog = true;
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("📂 Открыть").on_hover_text("Загрузить облако точек или CAD").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Cloud/CAD", &["las", "laz", "e57", "txt", "dxf", "dwg"]).pick_file() {
                        self.request_load(p);
                    }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Стены").on_hover_text("Найти стены").clicked() { self.start_wall_detection(); }
                });
                ui.add_enabled_ui(!self.is_classifying && !self.clouds.is_empty(), |ui| {
                    if ui.button("🏷 Классификация").clicked() { self.start_classification(); }
                });
                if ui.button("💾 DXF").on_hover_text("Экспорт стен в DXF").clicked() {
                    if self.walls.is_empty() { self.say("Нет стен!"); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf").add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) {
                            Ok(_) => self.say("DXF сохранён"),
                            Err(e) => self.say(format!("Ошибка: {}", e)),
                        }
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация");
                ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерить");
                ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить");
                ui.selectable_value(&mut self.tool, Tool::Section, "📐 Сечение");
                ui.checkbox(&mut self.snap_enabled, "🧲 Привязка")
                    .on_hover_text("Вкл — клик к точке облака; выкл — свободная точка на плоскости земли");
                ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                    if ui.button("✂ Оставить").clicked() { self.crop_keep(); }
                    if ui.button("🗑 Удалить").clicked() { self.crop_remove(); }
                });
                ui.add_enabled_ui(self.has_cut_region(), |ui| {
                    if ui.button("🟢 Вырезать внутри").clicked() { self.cut_inside(); }
                    if ui.button("🔴 Вырезать снаружи").clicked() { self.cut_outside(); }
                });
                ui.separator();
                if ui.button("Вписать").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изо").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
                ui.separator();
                if ui.button("🎨 Раскраска").clicked() { self.show_color_menu = !self.show_color_menu; }
                if ui.button("📊 Состояние").clicked() { self.show_state = !self.show_state; }
                if ui.button("🗂 Легенда").clicked() { self.show_legend = !self.show_legend; }
                if ui.button("📋 Свойства").clicked() { self.show_props = !self.show_props; }
            });
        });

        egui::TopBottomPanel::bottom("statusbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button(if self.show_log { "📜 Лог ▲" } else { "📜 Лог ▼" }).clicked() {
                    self.show_log = !self.show_log;
                }
                ui.separator();
                ui.label(egui::RichText::new(&self.status_message).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("Показано: {}", self.shown_points));
                    ui.separator();
                    ui.label(format!("CPU {:.0}%   RAM {:.1} ГБ",
                        self.cpu_usage, self.mem_used as f64 / 1_073_741_824.0));
                });
            });
        });

        if self.show_log {
            egui::TopBottomPanel::bottom("logpanel").resizable(true).default_height(150.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Журнал");
                    if ui.small_button("Очистить").clicked() { self.clear_log(); }
                    if ui.small_button("Копировать").clicked() {
                        let txt: String = self.log.iter()
                            .map(|e| format!("[{}] {}", e.time, e.msg))
                            .collect::<Vec<_>>().join("\n");
                        ctx.output_mut(|o| o.copied_text = txt);
                        self.say("Журнал скопирован");
                    }
                    ui.label(format!("{} записей", self.log.len()));
                });
                ui.separator();
                egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                    for e in &self.log {
                        let col = match e.level {
                            LogLevel::Ok => egui::Color32::from_rgb(120, 220, 140),
                            LogLevel::Warn => egui::Color32::from_rgb(240, 190, 90),
                            LogLevel::Info => egui::Color32::from_rgb(190, 190, 200),
                        };
                        ui.label(egui::RichText::new(format!("[{}] {}", e.time, e.msg)).color(col).monospace());
                    }
                });
            });
        }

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
            ui.horizontal(|ui| {
                ui.label("Измерения:");
                if !self.measurements.is_empty() && ui.small_button("очистить").clicked() { self.clear_measures(); }
            });
            for (i, (a, b)) in self.measurements.iter().enumerate() {
                ui.label(format!("#{}: {:.3} м", i + 1, (*a - *b).length()));
            }
        });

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

        if self.show_color_menu {
            let mut open = true;
            let mut dragging = false;
            egui::Window::new("Раскраска")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 430.0)).default_size(egui::vec2(270.0, 270.0))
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

        // Диалог выбора оси сечения
        if self.show_section_axis_dialog {
            egui::Window::new("Ось сечения")
                .collapsible(false).resizable(false).title_bar(true)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("В какой оси работать?");
                    ui.horizontal(|ui| {
                        if ui.button("X (YZ-профиль)").clicked() { self.section_axis = Some(SectionAxis::X); self.show_section_axis_dialog = false; self.say("Сечение: ось X"); }
                        if ui.button("Y (XZ-профиль)").clicked() { self.section_axis = Some(SectionAxis::Y); self.show_section_axis_dialog = false; self.say("Сечение: ось Y"); }
                        if ui.button("H (вдоль линии)").clicked() { self.section_axis = Some(SectionAxis::Horizontal); self.show_section_axis_dialog = false; self.say("Сечение: горизонтальная линия"); }
                    });
                });
        }

        if self.tool == Tool::Select {
            let mut open = true;
            egui::Window::new("Выделение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 150.0)).default_size(egui::vec2(285.0, 290.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Режим (ограничений нет):").strong());
                    if ui.radio_value(&mut self.select_mode, SelectMode::Frame, "1. Рамка")
                        .on_hover_text("2 клика — прямоугольник любого размера").changed() { self.set_select_mode(SelectMode::Frame); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Polyline, "2. Полилиния")
                        .on_hover_text("ЛКМ по облаку — вершины, ПКМ — меню").changed() { self.set_select_mode(SelectMode::Polyline); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Dxf, "3. Загрузить DXF")
                        .changed() {
                        self.set_select_mode(SelectMode::Dxf);
                        if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() { self.select_load_dxf(&p); }
                    }
                    if ui.radio_value(&mut self.select_mode, SelectMode::MapPolyline, "4. Полилиния на карте")
                        .on_hover_text("Выбор ранее загруженного контура").changed() { self.set_select_mode(SelectMode::MapPolyline); }
                    ui.separator();
                    match self.select_mode {
                        SelectMode::Frame => { ui.label("ЛКМ: 1-й угол, затем 2-й угол"); }
                        SelectMode::Polyline => {
                            let n = match &self.select_state {
                                SelectState::Drawing(v) => v.len(),
                                SelectState::Closed(v) => v.len(),
                                _ => 0,
                            };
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
                                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                                    for (i, name) in names.iter().enumerate() {
                                        if ui.button(name).clicked() { self.select_choose_loaded(i); }
                                    }
                                });
                            }
                        }
                    }
                    ui.separator();
                    ui.checkbox(&mut self.snap_enabled, "🧲 Привязка к точкам");
                    ui.label(format!("Выделено точек: {}", self.select_points.len()));
                });
            if !open { self.cancel_tool(); }
        }

        if self.tool == Tool::Section {
            let mut open = true;
            egui::Window::new("Сечение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(620.0, 150.0)).default_size(egui::vec2(300.0, 215.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Линия сечения").strong());
                    ui.label("ЛКМ — начало линии");
                    ui.label("ЛКМ — конец линии → профиль");
                    ui.label("ПКМ — отменить");
                    ui.checkbox(&mut self.snap_enabled, "🧲 Привязка к точкам");
                    ui.separator();
                    let mut w = self.section_thickness;
                    ui.horizontal(|ui| {
                        ui.label("Ширина:");
                        if ui.add_sized([110.0, 18.0], egui::Slider::new(&mut w, 0.05..=200.0).logarithmic(true).show_value(false)).changed() {
                            self.set_section_thickness(w);
                        }
                        if ui.add(egui::DragValue::new(&mut w).speed(0.05).suffix(" м").clamp_range(0.001..=1000.0)).changed() {
                            self.set_section_thickness(w);
                        }
                    });
                    ui.label(format!("Ось: {}", match self.section_axis { Some(SectionAxis::X)=>"X", Some(SectionAxis::Y)=>"Y", Some(SectionAxis::Horizontal)|None=>"H" }));
                    ui.label(format!("Точек в сечении: {}", self.slice_points.len()));
                    ui.horizontal(|ui| {
                        if ui.button("🔄 Новое").clicked() { self.reset_section(); }
                        if !self.slice_points.is_empty() && ui.button("📈 Профиль").clicked() { self.show_slice_window = true; }
                    });
                });
            if !open { self.cancel_tool(); }
        }

        if self.show_polyline_menu {
            if let Some((mx, my)) = self.polyline_menu_pos {
                let mut open = true;
                egui::Window::new("Полилиния")
                    .open(&mut open).movable(false).collapsible(false).title_bar(true)
                    .fixed_pos(egui::pos2(mx, my)).default_size(egui::vec2(215.0, 165.0))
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
            } else { self.show_polyline_menu = false; }
        }

        if self.show_slice_window {
            let mut open = true;
            egui::Window::new("Профиль сечения")
                .open(&mut open).movable(true).collapsible(true).resizable(true)
                .default_pos(egui::pos2(120.0, 110.0)).default_size(egui::vec2(780.0, 540.0))
                .min_width(380.0).min_height(260.0)
                .show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Ширина:").strong());
                        let mut w = self.section_thickness;
                        if ui.add_sized([120.0, 18.0], egui::Slider::new(&mut w, 0.05..=200.0).logarithmic(true).show_value(false)).changed() {
                            self.set_section_thickness(w);
                        }
                        if ui.add(egui::DragValue::new(&mut w).speed(0.05).suffix(" м").clamp_range(0.001..=1000.0)).changed() {
                            self.set_section_thickness(w);
                        }
                        ui.separator();
                        ui.checkbox(&mut self.snap_enabled, "🧲 Привязка");
                        ui.separator();
                        if ui.selectable_label(self.sec_tool == SecTool::View, "🖐 Обзор").clicked() { self.sec_tool = SecTool::View; }
                        if ui.selectable_label(self.sec_tool == SecTool::Measure, "📏 Измерить").clicked() { self.sec_tool = SecTool::Measure; }
                        if ui.button("🗑 Сброс измер.").clicked() { self.sec_clear_measures(); }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Точек: {}", self.slice_points.len()));
                        ui.separator();
                        ui.label("Масштаб:");
                        ui.add(egui::DragValue::new(&mut self.sec_zoom).speed(0.02).clamp_range(0.05..=400.0));
                        ui.label("Поворот°:");
                        let mut deg = self.sec_rot.to_degrees();
                        if ui.add(egui::DragValue::new(&mut deg).speed(0.5)).changed() { self.sec_rot = deg.to_radians(); }
                        if ui.button("🔄 Сброс вида").clicked() { self.sec_reset_view(); }
                        if ui.button("💾 Экспорт в DXF").clicked() { self.export_section_dxf(); }
                        ui.separator();
                        if ui.button("📐 Новое сечение").clicked() { self.reset_section(); }
                        ui.add_enabled_ui(self.has_cut_region(), |ui| {
                            if ui.button("🟢 Внутри").clicked() { self.cut_inside(); }
                            if ui.button("🔴 Снаружи").clicked() { self.cut_outside(); }
                        });
                    });
                    ui.label(egui::RichText::new("ЛКМ-drag — пан · ПКМ-drag — поворот · колесо — зум · «Измерить»: ЛКМ ставит точки").weak().small());
                    ui.separator();

                    let avail = ui.available_size();
                    let size = egui::vec2((avail.x - 4.0).max(160.0), (avail.y - 6.0).max(140.0));
                    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(18, 18, 22));

                    if self.slice_points.len() >= 2 {
                        let mut t_min = f32::MAX; let mut t_max = f32::MIN;
                        let mut z_min = f32::MAX; let mut z_max = f32::MIN;
                        for p in &self.slice_points {
                            t_min = t_min.min(p.t); t_max = t_max.max(p.t);
                            z_min = z_min.min(p.z); z_max = z_max.max(p.z);
                        }
                        let t_mid = (t_min + t_max) * 0.5;
                        let z_mid = (z_min + z_max) * 0.5;
                        let t_span = (t_max - t_min).max(0.01);
                        let z_span = (z_max - z_min).max(0.01);
                        let base = ((rect.width() - 20.0) / t_span).min((rect.height() - 20.0) / z_span);
                        let scale = (base * self.sec_zoom).max(1e-4);
                        let (sn, cs) = self.sec_rot.sin_cos();
                        let center = rect.center() + egui::vec2(self.sec_pan[0], self.sec_pan[1]);

                        let stride = (self.slice_points.len() / 24_000).max(1);
                        for p in self.slice_points.iter().step_by(stride) {
                            let lx = (p.t - t_mid) * scale;
                            let ly = -(p.z - z_mid) * scale;
                            let sx = center.x + lx * cs - ly * sn;
                            let sy = center.y + lx * sn + ly * cs;
                            if !rect.contains(egui::pos2(sx, sy)) { continue; }
                            painter.rect_filled(
                                egui::Rect::from_center_size(egui::pos2(sx, sy), egui::vec2(1.7, 1.7)), 0.0,
                                egui::Color32::from_rgb(
                                    (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[2] * 255.0).clamp(0.0, 255.0) as u8));
                        }

                        let to_screen = |t: f32, z: f32| -> egui::Pos2 {
                            let lx = (t - t_mid) * scale;
                            let ly = -(z - z_mid) * scale;
                            egui::pos2(center.x + lx * cs - ly * sn, center.y + lx * sn + ly * cs)
                        };

                        for (a, b) in &self.sec_measures {
                            let pa = to_screen(a[0], a[1]);
                            let pb = to_screen(b[0], b[1]);
                            painter.line_segment([pa, pb], egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 0, 255)));
                            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
                            painter.text((pa + pb.to_vec2()) * 0.5 + egui::vec2(6.0, -6.0),
                                egui::Align2::LEFT_BOTTOM, format!("{:.3} м", d),
                                egui::FontId::proportional(13.0), egui::Color32::from_rgb(255, 120, 255));
                        }
                        for p in &self.sec_picks {
                            painter.circle_stroke(to_screen(p[0], p[1]), 5.0,
                                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 220, 60)));
                        }

                        if resp.dragged() {
                            let d = resp.drag_delta();
                            if ui.input(|i| i.pointer.secondary_down()) {
                                self.sec_rot += d.x * 0.01;
                            } else if self.sec_tool == SecTool::View {
                                self.sec_pan[0] += d.x;
                                self.sec_pan[1] += d.y;
                            }
                        }
                        if resp.hovered() {
                            let sc = ui.input(|i| i.raw_scroll_delta.y);
                            if sc != 0.0 {
                                self.sec_zoom = (self.sec_zoom * (sc * 0.0015).exp()).clamp(0.05, 400.0);
                            }
                        }
                        if resp.clicked() && self.sec_tool == SecTool::Measure {
                            if let Some(pp) = resp.interact_pointer_pos() {
                                let dx = pp.x - center.x;
                                let dy = pp.y - center.y;
                                let lx = dx * cs + dy * sn;
                                let ly = -dx * sn + dy * cs;
                                let t = lx / scale + t_mid;
                                let z = -ly / scale + z_mid;
                                let mut pick = (t, z);
                                if self.snap_enabled {
                                    let mut best = f32::MAX;
                                    for p in &self.slice_points {
                                        let d2 = (p.t - t).powi(2) + (p.z - z).powi(2);
                                        if d2 < best { best = d2; pick = (p.t, p.z); }
                                    }
                                }
                                self.sec_add_pick(pick.0, pick.1);
                            }
                        }

                        let axis_name = match self.section_axis { Some(SectionAxis::X)=>"X", Some(SectionAxis::Y)=>"Y", _=>"Дист" };
                        painter.text(rect.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP,
                            format!("{} {:.2}–{:.2} м   Z {:.2}–{:.2} м", axis_name, t_min, t_max, z_min, z_max),
                            egui::FontId::proportional(12.0), egui::Color32::from_rgb(150, 150, 160));
                    } else {
                        painter.text(rect.center(), egui::Align2::CENTER_CENTER,
                            "Постройте линию сечения (2 клика ЛКМ по облаку)",
                            egui::FontId::proportional(15.0), egui::Color32::from_rgb(150, 150, 160));
                    }
                });
            self.show_slice_window = open;
        }

        if self.show_legend {
            let mut open = true;
            egui::Window::new("Легенда")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(300.0, 96.0)).default_size(egui::vec2(260.0, 320.0))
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
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(51, 255, 102)); ui.label("Коридор сечения"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 230, 60)); ui.label("Цель привязки"); });
                    ui.separator();
                    if let Some(c) = self.clouds.get(self.active) {
                        ui.label(format!("Активное: {}", c.name));
                        ui.label(format!("Точек: {}", c.points.len()));
                    }
                });
            self.show_legend = open;
        }

        {
            let text = match self.cursor_world {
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
                    ui.label("0 — лупа (стрелки: размер/зум)");
                });
            });

        // =========================================================
        // ОВЕРЛЕИ: Увеличенная точка, Микросферы, Лупа
        // =========================================================

        // 1. Увеличенная точка при попадании курсора на точку (snap_marker)
        if let Some(p) = self.snap_marker {
            let vp = glam::Mat4::from_cols_array_2d(&self.view_proj);
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w > 0.0 {
                let px = (clip.x / clip.w * 0.5 + 0.5) * self.screen_size[0];
                let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * self.screen_size[1];
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("hover_point")));
                painter.circle_filled(egui::pos2(px, py), 6.0, egui::Color32::from_rgb(255, 255, 0));
                painter.circle_stroke(egui::pos2(px, py), 8.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            }
        }

        // 2. Микросферы на поворотных точках полилиний (во всех режимах)
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("poly_vertices")));
        
        if let SelectState::Drawing(pts) | SelectState::Closed(pts) = &self.select_state {
            poly_markers::draw_poly_markers(&painter, pts, &self.view_proj, self.screen_size, egui::Color32::from_rgb(0, 255, 255));
        }
        if let SectionState::Drawing(pts) | SectionState::Closed(pts) = &self.section_state {
            poly_markers::draw_poly_markers(&painter, pts, &self.view_proj, self.screen_size, egui::Color32::from_rgb(255, 165, 0));
        }
        for w in &self.walls {
            poly_markers::draw_poly_markers(&painter, &[w.start, w.end], &self.view_proj, self.screen_size, egui::Color32::from_rgb(255, 204, 0));
        }
        for (a, b) in &self.measurements {
            poly_markers::draw_poly_markers(&painter, &[*a, *b], &self.view_proj, self.screen_size, egui::Color32::from_rgb(255, 0, 255));
        }

        // 3. Лупа: увеличение области вокруг курсора
        if self.magnifier.active {
            if let Some(cursor) = self.cursor_screen {
                let (center, mag_size) = self.magnifier.get_position(cursor, self.screen_size);
                let rad = mag_size * 0.5;
                let src_rad = rad / self.magnifier.zoom;
                let mag_rect = egui::Rect::from_center_size(center, egui::vec2(mag_size, mag_size));
                let mag_painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("magnifier")));
                mag_painter.rect_filled(mag_rect, 6.0, egui::Color32::from_black_alpha(235));
                mag_painter.circle_stroke(center, rad, egui::Stroke::new(2.0_f32, egui::Color32::YELLOW));
                if let Some(c) = self.clouds.get(self.active) {
                    let vp = glam::Mat4::from_cols_array_2d(&self.view_proj);
                    let step = (c.points.len() / 20_000).max(1);
                    let z = self.magnifier.zoom;
                    for p in c.points.iter().step_by(step) {
                        let clip = vp * glam::Vec4::new(p.position[0], p.position[1], p.position[2], 1.0);
                        if clip.w <= 0.0 { continue; }
                        let sx = (clip.x / clip.w * 0.5 + 0.5) * self.screen_size[0];
                        let sy = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * self.screen_size[1];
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
}