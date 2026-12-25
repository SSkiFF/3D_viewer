use crate::app::*;
use crate::segmentation::{self, SegResult};
use crate::data::point_cloud::{CadLine, Point};
use las::Write as LasWrite;

impl App {
    pub fn segmentation_params(&self) -> segmentation::SegmentParams {
        segmentation::SegmentParams {
            tolerance: self.seg_tolerance,
            voxel: 0.04,
            max_planes: 30,
            min_wall_area: 0.4,
            merge_gap: self.seg_merge_gap,
            corner_gap: self.seg_corner_gap,
        }
    }

    pub fn start_segmentation(&mut self) {
        if self.clouds.is_empty() { self.say("Сначала загрузите облако!"); return; }
        if self.seg_processing { return; }
        self.seg_processing = true;
        self.say("Сегментация плоскостей и поиск стен...");
        let cloud = self.full.get(self.active).cloned().unwrap_or_default();
        let params = self.segmentation_params();
        let (tx, rx) = std::sync::mpsc::channel();
        self.seg_rx = Some(rx);
        let ctx = self.task.begin("Поиск стен (сегментация)...");
        let task_ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = segmentation::run_ctx(&cloud, &params, Some(task_ctx));
            let _ = tx.send(res);
        });
    }

    pub fn apply_segmentation(&mut self, res: SegResult) {
        self.seg_processing = false;
        self.record_seg_undo("Классификация и сшивка стен");
        self.seg_show_walls = true;
        self.seg_show_floor = true;
        self.seg_show_ceiling = true;
        self.seg_show_other = true;
        self.seg_show_frame = true;
        self.seg_color_mode = true;
        let n_walls = res.walls.len();
        let counts = res.counts;
        self.seg_result = Some(res);
        self.say(format!(
            "Сегментация: пол {} т., потолок {} т., стены {} т. ({} стен), прочее {} т.",
            counts[segmentation::CLS_FLOOR as usize],
            counts[segmentation::CLS_CEILING as usize],
            counts[segmentation::CLS_WALL as usize],
            n_walls,
            counts[segmentation::CLS_OTHER as usize],
        ));
        self.refresh_segmentation();
    }

    /// Пересчитывает цвета точек по классам, видимость и видимые линии каркаса стен.
    pub fn refresh_segmentation(&mut self) {
        let seg_opt = self.seg_result.take();
        let Some(seg) = seg_opt.as_ref() else {
            self.seg_lines.clear();
            self.seg_walls_dirty = true;
            return;
        };

        let mut lines: Vec<CadLine> = Vec::new();
        if self.seg_show_frame {
            for (a, b) in &seg.frame_lines {
                lines.push(CadLine { start: *a, end: *b, color: [0.30, 1.00, 0.90] });
            }
        }
        if self.seg_show_walls {
            for w in &seg.walls {
                let z0 = w.floor_z.min(w.plane_min_z);
                let z1 = w.top_z.max(w.plane_max_z).max(z0 + 0.05);
                let mut c = segmentation::wall_rgb(w.wall_id);
                c = [c[0], c[1], c[2]];
                lines.push(CadLine {
                    start: [w.start[0], w.start[1], z1], end: [w.end[0], w.end[1], z1], color: c,
                });
                lines.push(CadLine {
                    start: [w.start[0], w.start[1], z0], end: [w.end[0], w.end[1], z0], color: c,
                });
            }
        }
        self.seg_lines = lines;
        self.seg_result = seg_opt;

        self.rebuild_display();
        self.seg_walls_dirty = true;
    }

    pub fn export_segmentation_visible(&mut self) {
        let Some(seg) = self.seg_result.take() else { self.say("Сначала выполните сегментацию"); return; };
        let idx = self.active;
        let Some(src) = self.full.get(idx).cloned() else { self.seg_result = Some(seg); return; };
        let mut pts: Vec<Point> = Vec::new();
        let mut codes: Vec<u8> = Vec::new();
        for (i, p) in src.points.iter().enumerate() {
            let cls = seg.classes.get(i).copied().unwrap_or(segmentation::CLS_OTHER);
            let vis = match cls {
                segmentation::CLS_WALL => self.seg_show_walls,
                segmentation::CLS_FLOOR => self.seg_show_floor,
                segmentation::CLS_CEILING => self.seg_show_ceiling,
                _ => self.seg_show_other,
            };
            if !vis { continue; }
            let color = if cls == segmentation::CLS_WALL {
                let wid = seg.point_wall.get(i).map(|&p| {
                    seg.planes.get(p as usize).map(|pl| pl.wall_id).unwrap_or(0)
                }).unwrap_or(0);
                if wid > 0 { segmentation::wall_rgb(wid) } else { segmentation::class_rgb(cls) }
            } else {
                segmentation::class_rgb(cls)
            };
            pts.push(Point { position: p.position, color, intensity: p.intensity });
            codes.push(cls);
        }
        if pts.is_empty() { self.seg_result = Some(seg); self.say("Нет видимых классов для экспорта"); return; }
        let ext_req = crate::platform_io::FileDialog::new()
            .set_file_name(format!("{}_стены.las", src.name))
            .add_filter("LAS", &["las"])
            .add_filter("TXT (x y z class)", &["txt"])
            .save_file();
        let Some(path) = ext_req else { self.seg_result = Some(seg); return; };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("las").to_lowercase();
        if ext == "txt" {
            let off = self.real_offset();
            let mut out = String::with_capacity(pts.len() * 32);
            for (p, code) in pts.iter().zip(codes.iter()) {
                out.push_str(&format!("{:.3} {:.3} {:.3} {}\n",
                    p.position[0] as f64 + off[0],
                    p.position[1] as f64 + off[1],
                    p.position[2] as f64 + off[2],
                    code));
            }
            match std::fs::write(&path, out) {
                Ok(_) => self.say(format!("Экспортировано {} точек (TXT, классы): {}", pts.len(), path.display())),
                Err(e) => self.say(format!("Ошибка экспорта: {}", e)),
            }
            self.seg_result = Some(seg);
            return;
        }
        // LAS с кодами классов (ASPRS: стены=6 Building? нет — используем UserDefinable(40+cls)).
        let mut builder = las::Builder::from(las::Header::default());
        builder.version = las::Version::new(1, 2);
        builder.point_format = match las::point::Format::new(3) { Ok(f) => f, Err(e) => { self.seg_result = Some(seg); self.say(e.to_string()); return; } };
        let off = self.real_offset();
        builder.transforms.x.offset = off[0];
        builder.transforms.y.offset = off[1];
        builder.transforms.z.offset = off[2];
        builder.transforms.x.scale = 0.001;
        builder.transforms.y.scale = 0.001;
        builder.transforms.z.scale = 0.001;
        let header = match builder.into_header() { Ok(h) => h, Err(e) => { self.seg_result = Some(seg); self.say(e.to_string()); return; } };
        let mut w = match las::Writer::from_path(&path, header) { Ok(w) => w, Err(e) => { self.seg_result = Some(seg); self.say(e.to_string()); return; } };
        for (p, code) in pts.iter().zip(codes.iter()) {
            let class_code = match *code {
                segmentation::CLS_WALL => 6u8,
                segmentation::CLS_FLOOR => 2u8,
                segmentation::CLS_CEILING => 17u8,
                _ => 1u8,
            };
            let pt = las::Point {
                x: p.position[0] as f64 + off[0],
                y: p.position[1] as f64 + off[1],
                z: p.position[2] as f64 + off[2],
                classification: las::point::Classification::new(class_code).unwrap_or(las::point::Classification::Unclassified),
                color: Some(las::Color {
                    red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                    green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                    blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
                }),
                ..Default::default()
            };
            if let Err(e) = w.write(pt) { self.seg_result = Some(seg); self.say(format!("Ошибка записи: {}", e)); return; }
        }
        if let Err(e) = w.close() { self.seg_result = Some(seg); self.say(format!("Ошибка закрытия: {}", e)); return; }
        self.seg_result = Some(seg);
        self.say(format!("Экспортировано {} точек (LAS, стены=6, пол=2, потолок=17, прочее=1): {}", pts.len(), path.display()));
    }

    pub fn seg_poll(&mut self, ctx: &egui::Context) {
        if self.seg_processing {
            if self.task.active && self.task.is_cancelled() {
                self.seg_processing = false;
                self.seg_rx = None;
                self.task.finish();
                self.say("Операция отменена пользователем");
                return;
            }
            if let Some(rx) = self.seg_rx.take() {
                match rx.try_recv() {
                    Ok(res) => {
                        let empty = res.planes.is_empty() && res.walls.is_empty();
                        if self.task.is_cancelled() {
                            self.seg_processing = false;
                            self.task.finish();
                            self.say("Операция отменена пользователем");
                        } else if empty {
                            self.seg_processing = false;
                            self.task.finish();
                            self.say("Сегментация прервана");
                        } else {
                            self.task.finish();
                            self.apply_segmentation(res);
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => { self.seg_rx = Some(rx); }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.seg_processing = false;
                        self.task.finish();
                    }
                }
            } else {
                self.seg_processing = false;
                self.task.finish();
            }
            ctx.request_repaint();
        }
    }

    pub fn seg_panel(&mut self, ctx: &egui::Context) {
        let mut open = self.show_segment_panel;
        let safe = crate::mobile_ui::window_safe_rect(ctx);
        let mobile = crate::mobile_ui::is_mobile(ctx);
        let pos = if mobile { egui::pos2(safe.left() + 8.0, safe.top() + 8.0) } else { egui::pos2(340.0, 130.0) };
        egui::Window::new("🧱 Стена: классы и каркас")
            .open(&mut open)
            .movable(true)
            .collapsible(true)
            .constrain_to(safe)
            .default_pos(pos)
            .default_size(egui::vec2(340.0, 420.0))
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("Параметры").strong());
                ui.horizontal(|ui| {
                    ui.label("Допуск плоскости (м):");
                    ui.add(egui::DragValue::new(&mut self.seg_tolerance).speed(0.005).clamp_range(0.005..=0.5));
                });
                ui.horizontal(|ui| {
                    ui.label("Перекрытие за мебелью/машиной (м):");
                    ui.add(egui::DragValue::new(&mut self.seg_merge_gap).speed(0.1).clamp_range(0.2..=15.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Порог стыковки углов (м):");
                    ui.add(egui::DragValue::new(&mut self.seg_corner_gap).speed(0.1).clamp_range(0.2..=8.0));
                });
                if ui.button("▶ Запустить сегментацию").clicked() {
                    self.start_segmentation();
                }
                if self.seg_processing { ui.spinner(); }
                ui.separator();
                ui.label(egui::RichText::new("Раскраска").strong());
                let mut changed = false;
                changed |= ui.radio_value(&mut self.seg_color_mode, true, "По классам").changed();
                changed |= ui.radio_value(&mut self.seg_color_mode, false, "Исходные RGB").changed();
                ui.separator();
                ui.label(egui::RichText::new("Видимость классов").strong());
                changed |= ui.checkbox(&mut self.seg_show_walls, "Стены").changed();
                changed |= ui.checkbox(&mut self.seg_show_floor, "Пол").changed();
                changed |= ui.checkbox(&mut self.seg_show_ceiling, "Потолок").changed();
                changed |= ui.checkbox(&mut self.seg_show_other, "Прочее").changed();
                changed |= ui.checkbox(&mut self.seg_show_frame, "Каркас продлённых стен").changed();
                if let Some(seg) = &self.seg_result {
                    ui.separator();
                    ui.label(format!("Стен: {} (фрагментов: {})", seg.walls.len(), seg.planes.iter().filter(|p| p.kind == segmentation::CLS_WALL).count()));
                    ui.label(format!("Пол Z ≈ {:.2} м, потолок Z ≈ {:.2} м", seg.floor_z, seg.ceiling_z));
                    let c = seg.counts;
                    ui.label(format!("Точки: стены {}, пол {}, потолок {}, прочее {}",
                        c[1], c[2], c[3], c[0]));
                }
                if changed { self.refresh_segmentation(); }
                ui.separator();
                if ui.button("💾 Экспортировать только видимые классы (LAS/TXT)").clicked() {
                    self.export_segmentation_visible();
                }
                self.stl_export_section(ui);
            });
        self.show_segment_panel = open;
    }
}
