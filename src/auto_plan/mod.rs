pub mod cleanup;
pub mod outdoor;
pub mod indoor;
pub mod export;
pub mod ui;

use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScanMode {
    Outdoor,
    Indoor,
}

impl ScanMode {
    pub fn label(self) -> &'static str {
        match self {
            ScanMode::Outdoor => "Улица (Топосъёмка)",
            ScanMode::Indoor => "Помещение (Кадастровый план)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CleanupParams {
    pub neighbor_radius_m: f32,
    pub min_points: u32,
    pub remove_vehicles_people: bool,
    pub remove_air_noise: bool,
}

impl Default for CleanupParams {
    fn default() -> Self {
        Self {
            neighbor_radius_m: 0.25,
            min_points: 6,
            remove_vehicles_people: true,
            remove_air_noise: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutdoorParams {
    pub walls: bool,
    pub fences: bool,
    pub stairs: bool,
    pub min_wall_height_m: f32,
}

impl Default for OutdoorParams {
    fn default() -> Self {
        Self { walls: true, fences: true, stairs: true, min_wall_height_m: 2.0 }
    }
}

#[derive(Clone, Debug)]
pub struct IndoorParams {
    pub slice_height_m: f32,
    pub sill_threshold_m: f32,
    pub align_90: bool,
}

impl Default for IndoorParams {
    fn default() -> Self {
        Self { slice_height_m: 1.3, sill_threshold_m: 0.4, align_90: true }
    }
}

#[derive(Clone, Debug)]
pub struct LayerState {
    pub name: &'static str,
    pub visible: bool,
    pub color: [f32; 3],
    pub count: usize,
}

impl LayerState {
    pub fn egui_color(&self) -> egui::Color32 {
        egui::Color32::from_rgb(
            (self.color[0] * 255.0).clamp(0.0, 255.0) as u8,
            (self.color[1] * 255.0).clamp(0.0, 255.0) as u8,
            (self.color[2] * 255.0).clamp(0.0, 255.0) as u8,
        )
    }
}

#[derive(Clone, Debug)]
pub struct ExportParams {
    pub scale: u32,
    pub real_coords: bool,
}

impl Default for ExportParams {
    fn default() -> Self {
        Self { scale: 1, real_coords: true }
    }
}

#[derive(Clone, Debug)]
pub struct PlanLayers {
    pub walls: LayerState,
    pub fences: LayerState,
    pub stairs: LayerState,
    pub windows: LayerState,
    pub doors: LayerState,
}

impl Default for PlanLayers {
    fn default() -> Self {
        Self {
            walls: LayerState { name: "Стены", visible: true, color: [1.0, 0.85, 0.3], count: 0 },
            fences: LayerState { name: "Заборы", visible: true, color: [0.65, 0.45, 0.25], count: 0 },
            stairs: LayerState { name: "Лестницы", visible: true, color: [0.55, 0.8, 1.0], count: 0 },
            windows: LayerState { name: "Окна", visible: true, color: [0.3, 0.9, 1.0], count: 0 },
            doors: LayerState { name: "Двери", visible: true, color: [1.0, 0.45, 0.35], count: 0 },
        }
    }
}

#[derive(Clone, Debug)]
pub enum StageStatus {
    Idle,
    Running(&'static str),
}

pub struct AutoPlanState {
    pub open: bool,
    pub mode: ScanMode,
    pub cleanup: CleanupParams,
    pub outdoor: OutdoorParams,
    pub indoor: IndoorParams,
    pub layers: PlanLayers,
    pub export: ExportParams,
    pub status: String,
    pub stage_status: StageStatus,
    pub stage_started: Option<Instant>,
    /// Индексы точек активного облака, скрытых фильтром очистки
    pub cleanup_hidden: std::collections::HashSet<usize>,
    /// Индекс облака, к которому относится cleanup_hidden
    pub cleanup_cloud: Option<usize>,
    pub request_run_cleanup: bool,
    pub request_reset_cleanup: bool,
}

impl Default for AutoPlanState {
    fn default() -> Self {
        Self {
            open: false,
            mode: ScanMode::Outdoor,
            cleanup: CleanupParams::default(),
            outdoor: OutdoorParams::default(),
            indoor: IndoorParams::default(),
            layers: PlanLayers::default(),
            export: ExportParams::default(),
            status: "Готово. Выберите режим и этап.".to_string(),
            stage_status: StageStatus::Idle,
            stage_started: None,
            cleanup_hidden: std::collections::HashSet::new(),
            cleanup_cloud: None,
            request_run_cleanup: false,
            request_reset_cleanup: false,
        }
    }
}

impl AutoPlanState {
    pub fn report(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        self.status = msg;
        self.stage_started = Some(Instant::now());
    }
}
