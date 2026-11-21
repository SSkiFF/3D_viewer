use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{self, Receiver}};
use glam::Vec3;
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg};
use crate::tools::{wall_finder, exporter, classify};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewCmd { Fit, Top, Front, Iso }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool { Navigate, Measure, Select }

pub struct App {
    pub clouds: Vec<PointCloud>,
    pub visible: Vec<bool>,
    pub active: usize,
    pub walls: Vec<WallPolyline>,
    pub walls_visible: bool,
    pub walls_dirty: bool,
    pub status_message: String,
    pub is_loading: bool,
    pub is_processing: bool,
    pub view_cmd: Option<ViewCmd>,
    pub tool: Tool,
    pub picks: Vec<Vec3>,
    pub measurements: Vec<(Vec3, Vec3)>,
    pub selection: Vec<usize>,
    pub selection_dirty: bool,
    pub measure_dirty: bool,
    pub cloud_dirty: bool,
    pub rect: Option<((f32, f32), (f32, f32))>,
    pub show_state: bool,
    pub shown_points: u64,
    pub cpu_usage: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub cursor_world: Option<[f64; 3]>,
    pub is_classifying: bool,
    pub classified: bool,
    pub classes: Vec<u8>,
    pub class_counts: [u64; 8],
    classify_rx: Option<Receiver<Vec<u8>>>,
    load_rx: Option<Receiver<Result<PointCloud, String>>>,
    pub temp_walls_ref: Option<Arc<Mutex<Vec<WallPolyline>>>>,
    pub temp_status_ref: Option<Arc<Mutex<String>>>,
}

fn load_cloud(path: &Path) -> Result<PointCloud, String> {
    let format = format_detect::detect_format(path).map_err(|e| e.to_string())?;
    match format {
        PointCloudFormat::Las | PointCloudFormat::Laz => las_laz::load_las_laz(path),
        PointCloudFormat::Txt => txt::load_txt(path),
        PointCloudFormat::E57 => e57::load_e57(path),
        PointCloudFormat::Dxf => dxf::load_dxf(path),
        PointCloudFormat::Dwg => dwg::load_dwg(path),
        PointCloudFormat::Unknown => Err(anyhow::anyhow!("Неизвестный формат")),
    }.map_err(|e| format!("Ошибка загрузки: {}", e))
}

impl App {
    pub fn new() -> Self {
        Self {
            clouds: Vec::new(), visible: Vec::new(), active: 0,
            walls: Vec::new(), walls_visible: true, walls_dirty: false,
            status_message: "Готов.".to_string(), is_loading: false, is_processing: false,
            view_cmd: None, tool: Tool::Navigate, picks: Vec::new(), measurements: Vec::new(),
            selection: Vec::new(), selection_dirty: false, measure_dirty: false, cloud_dirty: false,
            rect: None, show_state: false, shown_points: 0, cpu_usage: 0.0, mem_used: 0, mem_total: 0,
            cursor_world: None, is_classifying: false, classified: false, classes: Vec::new(),
            class_counts: [0; 8], classify_rx: None,
            load_rx: None, temp_walls_ref: None, temp_status_ref: None,
        }
    }

    pub fn request_load(&mut self, path: PathBuf) {
        if self.is_loading { self.status_message = "Дождитесь загрузки...".to_string(); return; }
        self.is_loading = true;
        self.status_message = format!("Загрузка: {}...", path.file_name().unwrap_or_default().to_string_lossy());
        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(load_cloud(&path)); });
    }

    pub fn poll_load(&mut self) -> Option<Result<PointCloud, String>> {
        if let Some(rx) = &self.load_rx {
            match rx.try_recv() {
                Ok(r) => { self.load_rx = None; self.is_loading = false; Some(r) }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => { self.load_rx = None; self.is_loading = false; Some(Err("Поток завершился".to_string())) }
            }
        } else { None }
    }

    pub fn add_cloud(&mut self, cloud: PointCloud) -> (Vec3, f32) {
        let c = cloud.center(); let s = cloud.size().length().max(1.0);
        self.clouds.push(cloud); self.visible.push(true); self.active = self.clouds.len() - 1;
        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
        (c, s)
    }

    pub fn center_active(&self) -> Option<(Vec3, f32)> {
        let c = self.clouds.get(self.active)?;
        Some((c.center(), c.size().length().max(1.0)))
    }

    pub fn add_pick(&mut self, p: Vec3) {
        self.picks.push(p);
        if self.picks.len() == 2 {
            let d = (self.picks[0] - self.picks[1]).length();
            self.measurements.push((self.picks[0], self.picks[1]));
            self.picks.clear();
            self.measure_dirty = true;
            self.status_message = format!("Расстояние: {:.3} м", d);
        } else {
            self.status_message = "Выберите вторую точку...".to_string();
        }
    }

    pub fn finish_select(&mut self, idx: Vec<usize>) {
        self.selection = idx;
        self.selection_dirty = true;
        self.status_message = format!("Выделено: {} точек", self.selection.len());
    }

    pub fn selected_points(&self) -> Vec<Point> {
        let c = match self.clouds.get(self.active) { Some(c) => c, None => return Vec::new() };
        self.selection.iter().filter_map(|&i| c.points.get(i).map(|p| Point { position: p.position, color: [0.0, 1.0, 1.0], intensity: p.intensity })).collect()
    }

    pub fn crop_keep(&mut self) {
        if self.selection.is_empty() { return; }
        let c = &mut self.clouds[self.active];
        let new: Vec<Point> = self.selection.iter().filter_map(|&i| c.points.get(i).copied()).collect();
        c.points = new; c.recalc_bounds();
        self.selection.clear(); self.selection_dirty = true; self.cloud_dirty = true;
        self.classified = false; self.classes.clear();
        self.status_message = "Обрезано: оставлено выделенное".to_string();
    }

    pub fn crop_remove(&mut self) {
        if self.selection.is_empty() { return; }
        let c = &mut self.clouds[self.active];
        let mut mask = vec![false; c.points.len()];
        for &i in &self.selection { if i < mask.len() { mask[i] = true; } }
        let mut k = 0;
        c.points.retain(|_| { let keep = !mask[k]; k += 1; keep });
        c.recalc_bounds();
        self.selection.clear(); self.selection_dirty = true; self.cloud_dirty = true;
        self.classified = false; self.classes.clear();
        self.status_message = "Обрезано: удалено выделенное".to_string();
    }

    pub fn start_wall_detection(&mut self) {
        if self.clouds.is_empty() { self.status_message = "Сначала загрузите облако!".to_string(); return; }
        if self.is_processing { return; }
        self.is_processing = true;
        self.status_message = "Поиск стен...".to_string();
        let points = self.clouds[self.active].points.clone();
        let wr = Arc::new(Mutex::new(Vec::new()));
        let sr = Arc::new(Mutex::new(String::new()));
        let wc = Arc::clone(&wr); let sc = Arc::clone(&sr);
        std::thread::spawn(move || {
            let f = wall_finder::find_walls(&points, 0.1);
            let n = f.len();
            *wc.lock().unwrap() = f;
            *sc.lock().unwrap() = format!("Найдено стен: {}. Готово.", n);
        });
        self.temp_walls_ref = Some(wr); self.temp_status_ref = Some(sr);
    }

    pub fn start_classification(&mut self) {
        if self.clouds.is_empty() { self.status_message = "Сначала загрузите облако!".to_string(); return; }
        if self.is_classifying { return; }
        self.is_classifying = true;
        self.status_message = "Классификация...".to_string();
        let c = &self.clouds[self.active];
        let points = c.points.clone();
        let mn = [c.bounds_min.x, c.bounds_min.y, c.bounds_min.z];
        let mx = [c.bounds_max.x, c.bounds_max.y, c.bounds_max.z];
        let (tx, rx) = mpsc::channel();
        self.classify_rx = Some(rx);
        std::thread::spawn(move || {
            let cl = classify::classify(&points, mn, mx);
            let _ = tx.send(cl);
        });
    }

    pub fn apply_classes(&mut self, classes: Vec<u8>) {
        let mut counts = [0u64; 8];
        {
            let c = &mut self.clouds[self.active];
            for (i, cl) in classes.iter().enumerate() {
                let cl = *cl as usize;
                if cl < 8 {
                    counts[cl] += 1;
                    if let Some(p) = c.points.get_mut(i) { p.color = classify::CLASS_COLORS[cl]; }
                }
            }
        }
        self.classes = classes;
        self.class_counts = counts;
        self.classified = true;
        self.cloud_dirty = true;
        self.status_message = "Классификация завершена".to_string();
    }

    fn legend_row(ui: &mut egui::Ui, color: egui::Color32, label: &str) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 2.0, color);
            ui.label(label);
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        if self.is_processing {
            if let (Some(w), Some(s)) = (&self.temp_walls_ref, &self.temp_status_ref) {
                if let Ok(st) = s.try_lock() {
                    if st.contains("Готово") {
                        if let Ok(wl) = w.try_lock() { self.walls = wl.clone(); self.walls_dirty = true; }
                        self.status_message = st.clone(); self.is_processing = false;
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

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Cloud/CAD", &["las","laz","e57","txt","dxf","dwg"]).pick_file() { self.request_load(p); }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Стены").clicked() { self.start_wall_detection(); }
                });
                ui.add_enabled_ui(!self.is_classifying && !self.clouds.is_empty(), |ui| {
                    if ui.button("🏷 Классификация").clicked() { self.start_classification(); }
                });
                if ui.button("💾 DXF").clicked() {
                    if self.walls.is_empty() { self.status_message = "Нет стен!".to_string(); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf").add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) { Ok(_) => self.status_message = "DXF сохранён".to_string(), Err(e) => self.status_message = format!("Ошибка: {}", e) }
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация");
                ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерить");
                ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить");
                ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                    if ui.button("✂ Оставить").clicked() { self.crop_keep(); }
                    if ui.button("🗑 Удалить").clicked() { self.crop_remove(); }
                });
                ui.separator();
                if ui.button("Вписать").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изо").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
                ui.separator();
                if ui.button("📊 Состояние").clicked() { self.show_state = !self.show_state; }
                ui.separator();
                ui.label(&self.status_message);
            });
        });

        egui::SidePanel::left("tree").default_width(280.0).show(ctx, |ui| {
            ui.heading("Проект");
            ui.separator();
            ui.label("Облака точек:");
            if self.clouds.is_empty() { ui.label("(пусто)"); }
            for i in 0..self.clouds.len() {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.visible[i], "");
                    let n = format!("{} ({} pts)", self.clouds[i].name, self.clouds[i].points.len());
                    if ui.selectable_label(self.active == i, n).clicked() { self.active = i; }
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
                    for k in 1..8 {
                        ui.label(format!("{}: {}", classify::CLASS_NAMES[k], self.class_counts[k]));
                    }
                }
                ui.separator();
                ui.label("По облакам:");
                for (i, c) in self.clouds.iter().enumerate() {
                    let hid = if self.visible.get(i).copied().unwrap_or(true) { "" } else { " (скрыто)" };
                    ui.label(format!("{}: {} pts{}", c.name, c.points.len(), hid));
                }
            });
        }

        egui::Area::new(egui::Id::new("legend")).anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 12.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                ui.set_width(240.0);
                ui.label(egui::RichText::new("Легенда").strong());
                if self.classified {
                    for k in 1..8 {
                        let c = classify::CLASS_COLORS[k];
                        Self::legend_row(ui, egui::Color32::from_rgb((c[0]*255.0) as u8, (c[1]*255.0) as u8, (c[2]*255.0) as u8), classify::CLASS_NAMES[k]);
                    }
                } else {
                    Self::legend_row(ui, egui::Color32::from_rgb(200, 200, 200), "Облако (RGB)");
                }
                Self::legend_row(ui, egui::Color32::from_rgb(255, 204, 0), "Стены");
                Self::legend_row(ui, egui::Color32::from_rgb(0, 255, 255), "Выделение");
                Self::legend_row(ui, egui::Color32::from_rgb(255, 0, 255), "Измерения");
                if let Some(c) = self.clouds.get(self.active) {
                    ui.label(format!("Активное: {} ({} pts)", c.name, c.points.len()));
                }
            });
        });

        egui::Area::new(egui::Id::new("coords")).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                if let Some([x, y, z]) = self.cursor_world {
                    ui.label(format!("X: {:.3}", x));
                    ui.label(format!("Y: {:.3}", y));
                    ui.label(format!("Z: {:.3}", z));
                } else {
                    ui.label("Курсор вне облака");
                }
            });
        });

        egui::Area::new(egui::Id::new("hints")).anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -12.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                ui.label("ЛКМ — вращение / инструмент");
                ui.label("ПКМ/СКМ — панорама");
                ui.label("Колесо — зум (LOD)");
                ui.label("2×ЛКМ — лететь к точке");
            });
        });

        if let Some(((x0, y0), (x1, y1))) = self.rect {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("rect")));
            painter.rect_stroke(egui::Rect::from_two_pos(egui::pos2(x0, y0), egui::pos2(x1, y1)), 0.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(0, 255, 255)));
        }
    }
}