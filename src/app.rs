use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use crate::data::point_cloud::PointCloud;
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg};
use crate::tools::wall_finder;
use anyhow::Result;
use crate::tools::exporter;

pub struct App {
    pub clouds: Vec<PointCloud>,
    pub walls: Vec<WallPolyline>,
    pub status_message: String,
    pub file_to_load: Option<PathBuf>,
    pub is_processing: bool,
    
    // Временные ссылки для связи с фономвым потоком поиска стен
    pub temp_walls_ref: Option<Arc<Mutex<Vec<WallPolyline>>>>,
    pub temp_status_ref: Option<Arc<Mutex<String>>>,
}

impl App {
    pub fn new() -> Self {
        Self { 
            clouds: Vec::new(), 
            walls: Vec::new(),
            status_message: "Готов к работе. Перетащите файл или нажмите 'Открыть'.".to_string(), 
            file_to_load: None,
            is_processing: false,
            temp_walls_ref: None,
            temp_status_ref: None,
        }
    }

    /// Обрабатывает загрузку файла в главном потоке
    pub fn process_loading(&mut self) -> Result<Option<PointCloud>> {
        if let Some(path) = self.file_to_load.take() {
            self.status_message = format!("Загрузка: {}...", path.file_name().unwrap_or_default().to_string_lossy());
            
            let format = format_detect::detect_format(&path)?;
            let cloud = match format {
                PointCloudFormat::Las | PointCloudFormat::Laz => las_laz::load_las_laz(&path)?,
                PointCloudFormat::Txt => txt::load_txt(&path)?,
                PointCloudFormat::E57 => e57::load_e57(&path)?,
                PointCloudFormat::Dxf => dxf::load_dxf(&path)?,
                PointCloudFormat::Dwg => dwg::load_dwg(&path)?,
                PointCloudFormat::Unknown => {
                    return Err(anyhow::anyhow!("Неизвестный формат файла"));
                }
            };

            self.status_message = format!("Загружено: {} точек", cloud.points.len());
            self.walls.clear(); // Сброс старых стен при загрузке нового файла
            return Ok(Some(cloud));
        }
        Ok(None)
    }

    /// Запускает поиск стен в отдельном потоке (чтобы не зависал интерфейс)
    pub fn start_wall_detection(&mut self) {
        if self.clouds.is_empty() {
            self.status_message = "Сначала загрузите облако точек!".to_string();
            return;
        }
        if self.is_processing {
            return;
        }

        self.is_processing = true;
        self.status_message = "Анализ: поиск стен (это может занять несколько секунд)...".to_string();
        
        let points = self.clouds[0].points.clone();
        let walls_ref = Arc::new(Mutex::new(Vec::new()));
        let status_ref = Arc::new(Mutex::new(String::new()));
        
        let walls_clone = Arc::clone(&walls_ref);
        let status_clone = Arc::clone(&status_ref);

        std::thread::spawn(move || {
            // Воксельный размер 0.1м (10 см) - баланс между точностью и скоростью
            let found_walls = wall_finder::find_walls(&points, 0.1);
            
            let mut w = walls_clone.lock().unwrap();
            *w = found_walls;
            
            let mut s = status_clone.lock().unwrap();
            *s = format!("Найдено стен: {}. Готово.", w.len());
        });

        self.temp_walls_ref = Some(walls_ref);
        self.temp_status_ref = Some(status_ref);
    }

    /// Основной цикл отрисовки интерфейса (egui)
    pub fn ui(&mut self, ctx: &egui::Context) {
        // Проверка завершения фонового потока поиска стен
        if self.is_processing {
            if let (Some(w_ref), Some(s_ref)) = (&self.temp_walls_ref, &self.temp_status_ref) {
                if let Ok(status) = s_ref.try_lock() {
                    if !status.is_empty() && status.contains("Готово") {
                        if let Ok(walls) = w_ref.try_lock() {
                            self.walls = walls.clone();
                        }
                        self.status_message = status.clone();
                        self.is_processing = false;
                    } else if !status.is_empty() {
                        self.status_message = status.clone();
                    }
                }
            }
            ctx.request_repaint(); // Продолжаем перерисовывать кадры во время обработки
        }

        // Верхняя панель с кнопками
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть файл").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Point Cloud & CAD", &["las", "laz", "e57", "txt", "dxf", "dwg"])
                        .pick_file() 
                    {
                        self.file_to_load = Some(path);
                    }
                }
                
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Найти стены").clicked() {
                        self.start_wall_detection();
                    }
					if ui.button("💾 Экспорт стен в DXF").clicked() {
    if self.walls.is_empty() {
        self.status_message = "Нет стен для экспорта!".to_string();
    } else if let Some(save_path) = rfd::FileDialog::new()
        .set_file_name("walls_export.dxf")
        .add_filter("DXF Files", &["dxf"])
        .save_file() 
    {
        match exporter::export_walls_to_dxf(&self.walls, &save_path) {
            Ok(_) => self.status_message = "Стены успешно сохранены в DXF!".to_string(),
            Err(e) => self.status_message = format!("Ошибка экспорта: {}", e),
        }
    }
}
                });
                
                ui.separator();
                ui.label(&self.status_message);
            });
        });

        // Левая панель со списком объектов
        egui::SidePanel::left("left_panel").default_width(280.0).show(ctx, |ui| {
            ui.heading("Облака точек");
            if self.clouds.is_empty() {
                ui.label("(пусто)");
            }
            for cloud in &self.clouds { 
                ui.label(format!("{} — {} pts", cloud.name, cloud.points.len())); 
            }
            
            ui.separator();
            ui.heading("Найденные стены");
            if self.walls.is_empty() {
                ui.label("(не найдены или не запущен поиск)");
            }
            for (i, wall) in self.walls.iter().enumerate() {
                ui.group(|ui| {
                    ui.label(format!("Стена #{}", i + 1));
                    ui.label(format!("Длина: {:.2} м", wall.length()));
                    ui.label(format!("Отметка (Z): {:.3} м", wall.avg_z));
                    ui.label(format!("Точек в стене: {}", wall.point_count));
                });
            }
        });

        // Центральная область (Viewport)
        egui::CentralPanel::default().show(ctx, |_ui| {
            // Здесь будет рендеринг wgpu, который мы обрабатываем в main.rs
        });
    }
}