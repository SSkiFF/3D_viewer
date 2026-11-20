use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{self, Receiver}};
use glam::Vec3;
use crate::data::point_cloud::PointCloud;
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg};
use crate::tools::{wall_finder, exporter};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewCmd { Fit, Top, Front, Iso }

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
    load_rx: Option<Receiver<Result<PointCloud, String>>>,
    pub temp_walls_ref: Option<Arc<Mutex<Vec<WallPolyline>>>>,
    pub temp_status_ref: Option<Arc<Mutex<String>>>,
}

fn load_cloud(path: &Path) -> Result<PointCloud, String> {
    let format = format_detect::detect_format(path).map_err(|e| e.to_string())?;
    let cloud = match format {
        PointCloudFormat::Las | PointCloudFormat::Laz => las_laz::load_las_laz(path),
        PointCloudFormat::Txt => txt::load_txt(path),
        PointCloudFormat::E57 => e57::load_e57(path),
        PointCloudFormat::Dxf => dxf::load_dxf(path),
        PointCloudFormat::Dwg => dwg::load_dwg(path),
        PointCloudFormat::Unknown => return Err("Неизвестный формат файла".to_string()),
    }.map_err(|e| format!("Ошибка загрузки: {}", e))?;
    Ok(cloud)
}

impl App {
    pub fn new() -> Self {
        Self {
            clouds: Vec::new(), visible: Vec::new(), active: 0,
            walls: Vec::new(), walls_visible: true, walls_dirty: false,
            status_message: "Готов. Перетащите файл или нажмите 'Открыть'.".to_string(),
            is_loading: false, is_processing: false, view_cmd: None,
            load_rx: None, temp_walls_ref: None, temp_status_ref: None,
        }
    }

    pub fn request_load(&mut self, path: PathBuf) {
        if self.is_loading { self.status_message = "Дождитесь окончания загрузки...".to_string(); return; }
        self.is_loading = true;
        self.status_message = format!("Загрузка (в фоне): {}...", path.file_name().unwrap_or_default().to_string_lossy());
        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(load_cloud(&path)); });
    }

    pub fn poll_load(&mut self) -> Option<Result<PointCloud, String>> {
        if let Some(rx) = &self.load_rx {
            match rx.try_recv() {
                Ok(r) => { self.load_rx = None; self.is_loading = false; Some(r) }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load_rx = None; self.is_loading = false;
                    Some(Err("Поток загрузки завершился без результата".to_string()))
                }
            }
        } else { None }
    }

    pub fn add_cloud(&mut self, cloud: PointCloud) -> (Vec3, f32) {
        let center = cloud.center();
        let size = cloud.size().length().max(1.0);
        self.clouds.push(cloud);
        self.visible.push(true);
        self.active = self.clouds.len() - 1;
        (center, size)
    }

    pub fn center_active(&self) -> Option<(Vec3, f32)> {
        let c = self.clouds.get(self.active)?;
        Some((c.center(), c.size().length().max(1.0)))
    }

    pub fn start_wall_detection(&mut self) {
        if self.clouds.is_empty() { self.status_message = "Сначала загрузите облако!".to_string(); return; }
        if self.is_processing { return; }
        self.is_processing = true;
        self.status_message = "Анализ: поиск стен...".to_string();
        let points = self.clouds[self.active].points.clone();
        let walls_ref = Arc::new(Mutex::new(Vec::new()));
        let status_ref = Arc::new(Mutex::new(String::new()));
        let wc = Arc::clone(&walls_ref);
        let sc = Arc::clone(&status_ref);
        std::thread::spawn(move || {
            let found = wall_finder::find_walls(&points, 0.1);
            let n = found.len();
            *wc.lock().unwrap() = found;
            *sc.lock().unwrap() = format!("Найдено стен: {}. Готово.", n);
        });
        self.temp_walls_ref = Some(walls_ref);
        self.temp_status_ref = Some(status_ref);
    }

    fn legend_row(ui: &mut egui::Ui, color: egui::Color32, label: &str) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, color);
            ui.label(label);
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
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
        if self.is_loading { ctx.request_repaint(); }

        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Cloud/CAD", &["las","laz","e57","txt","dxf","dwg"]).pick_file() {
                        self.request_load(p);
                    }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Найти стены").clicked() { self.start_wall_detection(); }
                });
                if ui.button("💾 DXF").clicked() {
                    if self.walls.is_empty() { self.status_message = "Нет стен!".to_string(); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf").add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) {
                            Ok(_) => self.status_message = "Сохранено в DXF!".to_string(),
                            Err(e) => self.status_message = format!("Ошибка: {}", e),
                        }
                    }
                }
                ui.separator();
                if ui.button("Вписать").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изометрия").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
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
                    let name = format!("{} ({} pts)", self.clouds[i].name, self.clouds[i].points.len());
                    if ui.selectable_label(self.active == i, name).clicked() { self.active = i; }
                });
            }
            ui.separator();
            ui.checkbox(&mut self.walls_visible, "Стены (линии)");
            if self.walls.is_empty() { ui.label("(не найдены)"); }
            for (i, w) in self.walls.iter().enumerate() {
                ui.group(|ui| {
                    ui.label(format!("Стена #{}", i + 1));
                    ui.label(format!("L={:.2} м  Z={:.3}", w.length(), w.avg_z));
                });
            }
        });

        // ЛЕГЕНДА (правый нижний угол)
        egui::Area::new(egui::Id::new("legend"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                    ui.set_width(230.0);
                    ui.label(egui::RichText::new("Легенда").strong());
                    Self::legend_row(ui, egui::Color32::from_rgb(200, 200, 200), "Облако точек (RGB)");
                    Self::legend_row(ui, egui::Color32::from_rgb(255, 204, 0), "Стены (полилинии)");
                    ui.separator();
                    if let Some(c) = self.clouds.get(self.active) {
                        ui.label(format!("Активное: {}", c.name));
                        ui.label(format!("Точек: {}", c.points.len()));
                        ui.label(format!("Z: {:.2} … {:.2} м", c.bounds_min.z, c.bounds_max.z));
                    }
                    ui.label(format!("Стен: {}", self.walls.len()));
                });
            });

        // ПОДСКАЗКИ УПРАВЛЕНИЯ (левый нижний угол)
        egui::Area::new(egui::Id::new("hints"))
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -12.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                    ui.label("ЛКМ — вращение");
                    ui.label("ПКМ / СКМ — панорама");
                    ui.label("Колесо — зум");
                    ui.label("2×СКМ — вписать активное");
                });
            });

        // Центральную панель НЕ создаём — viewport свободен для мыши
    }
}