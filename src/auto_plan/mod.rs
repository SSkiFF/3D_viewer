pub mod cleanup;
pub mod edit;
pub mod outdoor;
pub mod indoor;
pub mod export;
pub mod ui;

use std::time::Instant;

/// Цвет слоя плана по его типу.
#[allow(dead_code)]
pub fn layer_color(l: edit::PlanLayer) -> [f32; 3] {
    match l {
        edit::PlanLayer::Walls => COL_WALL,
        edit::PlanLayer::Fences => COL_FENCE,
        edit::PlanLayer::Stairs => COL_STAIR,
        edit::PlanLayer::Windows => COL_WINDOW,
        edit::PlanLayer::Doors => COL_DOOR,
    }
}

pub const COL_WALL: [f32; 3] = [1.0, 0.25, 0.25];
pub const COL_FENCE: [f32; 3] = [1.0, 0.9, 0.15];
pub const COL_STAIR: [f32; 3] = [1.0, 0.55, 0.1];
pub const COL_WINDOW: [f32; 3] = [0.25, 0.85, 1.0];
pub const COL_DOOR: [f32; 3] = [0.2, 0.95, 0.35];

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
        Self { scale: 500, real_coords: true }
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
            walls: LayerState { name: "Стены", visible: true, color: [1.0, 0.25, 0.25], count: 0 },
            fences: LayerState { name: "Заборы", visible: true, color: [1.0, 0.9, 0.15], count: 0 },
            stairs: LayerState { name: "Лестницы", visible: true, color: [1.0, 0.55, 0.1], count: 0 },
            windows: LayerState { name: "Окна", visible: true, color: [0.25, 0.85, 1.0], count: 0 },
            doors: LayerState { name: "Двери", visible: true, color: [0.2, 0.95, 0.35], count: 0 },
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
    pub request_outdoor: bool,
    pub request_indoor: bool,
    pub request_sync_plan: bool,
    pub request_export: bool,
    pub request_clear_plan: bool,
    pub request_delete_selected: bool,
    /// Векторы плана с привязкой к слоям
    pub plan_lines: Vec<edit::PlanLine>,
    /// Режим редактирования вершин и линий
    pub edit_mode: bool,
    /// Выбранный элемент плана
    pub selected_line: Option<usize>,
    pub drag_vertex: Option<(usize, bool)>,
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
            request_outdoor: false,
            request_indoor: false,
            request_sync_plan: false,
            request_export: false,
            request_clear_plan: false,
            request_delete_selected: false,
            plan_lines: Vec::new(),
            edit_mode: false,
            selected_line: None,
            drag_vertex: None,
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

/// Записывает найденные линии плана в активное облако и сразу отправляет в GPU.
pub fn set_plan_lines(app: &mut crate::app::App, idx: usize, lines: Vec<crate::data::point_cloud::CadLine>) {
    if idx >= app.clouds.len() { return; }
    app.record_plan_lines_undo("Автоплан: линии плана");
    app.auto_plan.plan_lines = lines.into_iter().map(edit::PlanLine::from_cad).collect();
    app.auto_plan.selected_line = None;
    edit::sync_plan(app, idx);
}

pub fn apply_requests(app: &mut crate::app::App) {
    edit::apply_requests(app);
    outdoor::apply_request(app);
    indoor::apply_request(app);
    export::apply_request(app);
}
