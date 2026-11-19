use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{self, Receiver}};
use crate::data::point_cloud::PointCloud;
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg};
use crate::tools::{wall_finder, exporter};

pub struct App {
    pub clouds: Vec<PointCloud>,
    pub walls: Vec<WallPolyline>,
    pub walls_dirty: bool,
    pub status_message: String,
    pub is_loading: bool,
    pub is_processing: bool,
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
            clouds: Vec::new(),
            walls: Vec::new(),
            walls_dirty: false,
            status_message: "Готов. Перетащите файл или нажмите 'Открыть'.".to_string(),
            is_loading: false,
            is_processing: false,
            load_rx: None,
            temp_walls_ref: None,
            temp_status_ref: None,
        }
    }

    /// Запускает загрузку в фоновом потоке (интерфейс не зависает)
    pub fn request_load(&mut self, path: PathBuf) {
        if self.is_loading {
            self.status_message = "Дождитесь окончания текущей загрузки...".to_string();
            return;
        }
        self.is_loading = true;
        self.status_message = format!("Загрузка (в фоне): {}...", path.file_name().unwrap_or_default().to_string_lossy());

        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        std::thread::spawn(move || {
            let result = load_cloud(&path);
            let _ = tx.send(result);
        });
    }

    /// Проверяет, завершилась ли фоновая загрузка (не блокирует)
    pub fn poll_load(&mut self) -> Option<Result<PointCloud, String>> {
        if let Some(rx) = &self.load_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.load_rx = None;
                    self.is_loading = false;
                    Some(result)
                }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load_rx = None;
                    self.is_loading = false;
                    Some(Err("Поток загрузки завершился без результата".to_string()))
                }
            }
        } else {
            None
        }
    }

    pub fn start_wall_detection(&mut self) {
        if self.clouds.is_empty() {
            self.status_message = "Сначала загрузите облако точек!".to_string();
            return;
        }
        if self.is_processing { return; }

        self.is_processing = true;
        self.status_message = "Анализ: поиск стен...".to_string();

        let points = self.clouds[0].points.clone();
        let walls_ref = Arc::new(Mutex::new(Vec::new()));
        let status_ref = Arc::new(Mutex::new(String::new()));
        let walls_clone = Arc::clone(&walls_ref);
        let status_clone = Arc::clone(&status_ref);

        std::thread::spawn(move || {
            let found = wall_finder::find_walls(&points, 0.1);
            *walls_clone.lock().unwrap() = found;
            *status_clone.lock().unwrap() = format!("Найдено стен: {}. Готово.", walls_clone.lock().unwrap().len());
        });

        self.temp_walls_ref = Some(walls_ref);
        self.temp_status_ref = Some(status_ref);
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        // Завершение поиска стен
        if self.is_processing {
            if let (Some(w_ref), Some(s_ref)) = (&self.temp_walls_ref, &self.temp_status_ref) {
                if let Ok(status) = s_ref.try_lock() {
                    if status.contains("Готово") {
                        if let Ok(walls) = w_ref.try_lock() {
                            self.walls = walls.clone();
                            self.walls_dirty = true;
                        }
                        self.status_message = status.clone();
                        self.is_processing = false;
                    }
                }
            }
            ctx.request_repaint();
        }
        if self.is_loading {
            ctx.request_repaint();
        }

        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть файл").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Point Cloud & CAD", &["las", "laz", "e57", "txt", "dxf", "dwg"])
                        .pick_file()
                    {
                        self.request_load(path);
                    }
                }

                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Найти стены").clicked() {
                        self.start_wall_detection();
                    }
                });

                if ui.button("💾 Экспорт стен в DXF").clicked() {
                    if self.walls.is_empty() {
                        self.status_message = "Нет стен для экспорта!".to_string();
                    } else if let Some(save_path) = rfd::FileDialog::new()
                        .set_file_name("walls_export.dxf")
                        .add_filter("DXF", &["dxf"])
                        .save_file()
                    {
                        match exporter::export_walls_to_dxf(&self.walls, &save_path) {
                            Ok(_) => self.status_message = "Стены сохранены в DXF!".to_string(),
                            Err(e) => self.status_message = format!("Ошибка экспорта: {}", e),
                        }
                    }
                }

                ui.separator();
                ui.label(&self.status_message);
            });
        });

        egui::SidePanel::left("left_panel").default_width(280.0).show(ctx, |ui| {
            ui.heading("Облака точек");
            if self.clouds.is_empty() { ui.label("(пусто)"); }
            for cloud in &self.clouds {
                ui.label(format!("{} — {} pts", cloud.name, cloud.points.len()));
            }
            ui.separator();
            ui.heading("Найденные стены");
            if self.walls.is_empty() { ui.label("(не найдены)"); }
            for (i, wall) in self.walls.iter().enumerate() {
                ui.group(|ui| {
                    ui.label(format!("Стена #{}", i + 1));
                    ui.label(format!("Длина: {:.2} м", wall.length()));
                    ui.label(format!("Отметка (Z): {:.3} м", wall.avg_z));
                });
            }
        });

        egui::CentralPanel::default().show(ctx, |_ui| {});
    }
}