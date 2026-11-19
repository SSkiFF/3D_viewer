use std::path::PathBuf;
use crate::data::point_cloud::PointCloud;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::las_laz;
use anyhow::Result;

pub struct App {
    pub clouds: Vec<PointCloud>,
    pub status_message: String,
    pub file_to_load: Option<PathBuf>,
}

impl App {
    pub fn new() -> Self {
        Self { clouds: Vec::new(), status_message: "Готов. Нажмите 'Открыть'.".to_string(), file_to_load: None }
    }

    pub fn process_loading(&mut self) -> Result<Option<PointCloud>> {
        if let Some(path) = self.file_to_load.take() {
            self.status_message = format!("Загрузка: {}...", path.file_name().unwrap().to_string_lossy());
            let format = format_detect::detect_format(&path)?;
            let cloud = match format {
                PointCloudFormat::Las | PointCloudFormat::Laz => las_laz::load_las_laz(&path)?,
                _ => {
                    self.status_message = format!("Формат {:?} пока не реализован", format);
                    return Ok(None);
                }
            };
            self.status_message = format!("Загружено: {} точек", cloud.points.len());
            return Ok(Some(cloud));
        }
        Ok(None)
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть файл").clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Point Cloud", &["las", "laz", "e57", "txt", "dxf", "dwg"]).pick_file() {
                        self.file_to_load = Some(path);
                    }
                }
                if ui.button("🧱 Найти стены").clicked() {
                    self.status_message = "Поиск стен: в разработке (Шаг 5)".to_string();
                }
                ui.separator();
                ui.label(&self.status_message);
            });
        });
        egui::SidePanel::left("left_panel").default_width(250.0).show(ctx, |ui| {
            ui.heading("Облака точек");
            for cloud in &self.clouds { ui.label(format!("{} — {} pts", cloud.name, cloud.points.len())); }
        });
    }
}