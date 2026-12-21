use super::*;

impl AutoPlanState {
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open { return; }
        let mut open = self.open;
        egui::Window::new("🗺 Авто-план")
            .open(&mut open)
            .default_pos(egui::pos2(360.0, 120.0))
            .default_size(egui::vec2(420.0, 620.0))
            .collapsible(true)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Режим:");
                    egui::ComboBox::from_id_salt("auto_plan_mode")
                        .selected_text(self.mode.label())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.mode, ScanMode::Outdoor, ScanMode::Outdoor.label());
                            ui.selectable_value(&mut self.mode, ScanMode::Indoor, ScanMode::Indoor.label());
                        });
                });
                ui.separator();
                egui::CollapsingHeader::new("Этап 1: Очистка (шумы, авто, люди)")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Радиус поиска соседей (м):");
                            ui.add(egui::DragValue::new(&mut self.cleanup.neighbor_radius_m)
                                .speed(0.01).range(0.02..=5.0));
                        });
                        ui.horizontal(|ui| {
                            ui.label("Мин. кол-во точек:");
                            ui.add(egui::DragValue::new(&mut self.cleanup.min_points)
                                .speed(1).range(1..=1000));
                        });
                        ui.checkbox(&mut self.cleanup.remove_vehicles_people, "Убирать автомобили и людей");
                        ui.checkbox(&mut self.cleanup.remove_air_noise, "Убирать воздушный шум");
                        ui.horizontal(|ui| {
                            if ui.button("Запустить очистку").clicked() {
                                let _ = cleanup::run_cleanup(self);
                                self.stage_status = StageStatus::Running("Этап 1: очистка");
                            }
                            if ui.button("Сбросить фильтр (вернуть исходные точки)").clicked() {
                                let _ = cleanup::reset_cleanup(self);
                                self.stage_status = StageStatus::Idle;
                            }
                        });
                    });
                ui.separator();
                egui::CollapsingHeader::new("Этап 2: Распознавание объектов")
                    .default_open(true)
                    .show(ui, |ui| {
                        match self.mode {
                            ScanMode::Outdoor => {
                                ui.checkbox(&mut self.outdoor.walls, "Стены зданий");
                                ui.checkbox(&mut self.outdoor.fences, "Заборы");
                                ui.checkbox(&mut self.outdoor.stairs, "Лестницы");
                                ui.horizontal(|ui| {
                                    ui.label("Мин. высота стены (м):");
                                    ui.add(egui::DragValue::new(&mut self.outdoor.min_wall_height_m)
                                        .speed(0.05).range(0.1..=20.0));
                                });
                                if ui.button("Найти объекты топосъёмки").clicked() {
                                    let _ = outdoor::run_outdoor_detection(self);
                                    self.stage_status = StageStatus::Running("Этап 2: топосъёмка");
                                }
                            }
                            ScanMode::Indoor => {
                                ui.horizontal(|ui| {
                                    ui.label("Высота сечения от пола (м):");
                                    ui.add(egui::DragValue::new(&mut self.indoor.slice_height_m)
                                        .speed(0.05).range(0.2..=3.0));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Порог подоконника для окон/дверей (м):");
                                    ui.add(egui::DragValue::new(&mut self.indoor.sill_threshold_m)
                                        .speed(0.01).range(0.0..=2.0));
                                });
                                ui.checkbox(&mut self.indoor.align_90, "Выравнивать углы (90°)");
                                if ui.button("Построить контур помещения, окна и двери").clicked() {
                                    let _ = indoor::run_indoor_detection(self);
                                    self.stage_status = StageStatus::Running("Этап 2: помещение");
                                }
                            }
                        }
                    });
                ui.separator();
                egui::CollapsingHeader::new("Этап 3: Редактирование и слои плана")
                    .default_open(false)
                    .show(ui, |ui| {
                        let layers = [
                            &mut self.layers.walls,
                            &mut self.layers.fences,
                            &mut self.layers.stairs,
                            &mut self.layers.windows,
                            &mut self.layers.doors,
                        ];
                        for layer in layers {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut layer.visible, "");
                                ui.label(egui::RichText::new(layer.name).color(layer.egui_color()).strong());
                                ui.label(format!("элементов: {}", layer.count));
                            });
                        }
                        if ui.button("Очистить векторы плана").clicked() {
                            let _ = export::clear_vectors(self);
                        }
                    });
                ui.separator();
                egui::CollapsingHeader::new("Этап 4: Формирование и экспорт плана")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Масштаб:");
                            egui::ComboBox::from_id_salt("auto_plan_scale")
                                .selected_text(format!("1:{}", self.export.scale))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.export.scale, 500, "1:500");
                                    ui.selectable_value(&mut self.export.scale, 200, "1:200");
                                    ui.selectable_value(&mut self.export.scale, 100, "1:100");
                                });
                        });
                        ui.checkbox(&mut self.export.real_coords, "Экспортировать в реальных координатах (с учётом global_offset)");
                        if ui.button("Сохранить план в DXF").clicked() {
                            let _ = export::run_plan_export(self);
                            self.stage_status = StageStatus::Running("Этап 4: экспорт");
                        }
                    });
                ui.separator();
                let stage_suffix = match &self.stage_status {
                    StageStatus::Idle => String::new(),
                    StageStatus::Running(name) => format!("  [{name}: заглушка]"),
                };
                ui.label(egui::RichText::new(format!("{}{}", self.status, stage_suffix)).weak().small());
            });
        self.open = open;
    }
}
