use std::path::PathBuf;
use crate::data::point_cloud::PointCloud;
use crate::loaders::format_detect;

/// Состояние приложения
pub struct App {
    pub clouds: Vec<PointCloud>,
    pub status_message: String,
    pub file_to_load: Option<PathBuf>,
}

impl App {
    pub fn new() -> Self {
        Self {
            clouds: Vec::new(),
            status_message: "Готов к работе. Перетащите файл или нажмите 'Открыть'.".to_string(),
            file_to_load: None,
        }
    }

    /// Обработка UI (вызывается каждый кадр)
    pub fn ui(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть файл").clicked() {
                    if let Some(path) = rfd_open_file() {
                        self.file_to_load = Some(path);
                    }
                }
                if ui.button("🧱 Найти стены").clicked() {
                    self.status_message = "Поиск стен: ещё не реализовано".to_string();
                }
                ui.separator();
                ui.label(&self.status_message);
            });
        });

        egui::SidePanel::left("left_panel").default_width(250.0).show(ctx, |ui| {
            ui.heading("Облака точек");
            if self.clouds.is_empty() {
                ui.label("(пусто)");
            }
            for (i, cloud) in self.clouds.iter().enumerate() {
                ui.label(format!("{} — {} pts", cloud.name, cloud.points.len()));
                let _ = i;
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("3D Viewport");
            ui.label("Здесь будет рендер облаков точек (wgpu).");
        });
    }
}

/// Простое открытие файла через системный диалог (через rfd — добавим в Cargo.toml)
fn rfd_open_file() -> Option<PathBuf> {
    // Используем rfd (rust file dialog) — добавим зависимость
    rfd::FileDialog::new()
        .add_filter("Point Cloud", &["las", "laz", "e57", "txt", "dxf", "dwg"])
        .add_filter("All files", &["*"])
        .pick_file()
}