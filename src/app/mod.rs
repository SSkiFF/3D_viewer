#![allow(deprecated)]
pub mod color;
pub mod tools;
pub mod ui;
pub mod viewcube;
pub mod axis_gizmo;
pub mod properties;
pub mod magnifier;
pub mod poly_markers;
pub mod help;
pub mod ui_overlays;
pub mod hcut;
pub mod georef;
pub mod license_ui;
pub mod undo;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{self, Receiver}};
use std::io::{BufWriter, Write};
use std::time::Instant;
use las::Write as LasWrite;
use glam::{Vec3, DVec3};
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg, kpt};
use crate::tools::{wall_finder, exporter, classify, dtm, dxf_reader};

#[derive(Clone, Copy, PartialEq)]
pub enum ViewCmd {
    Fit,
    FitCloud(usize),
    /// Кадрировать прямоугольную область сцены (центр, размер).
    FitBox([f32; 3], f32),
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
    Iso,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool { Navigate, Measure, Select, Section }


#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorMode { Rgb, Bright, Height, Intensity, Mono }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ramp { Bgyr, Viridis, Gray, Thermal }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PointShape { Points, Squares, Spheres }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectMode { Frame, Polyline, Dxf, MapPolyline }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SecTool { View, Measure }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SectionAxis { X, Y, Horizontal }
#[derive(Clone, PartialEq)]
pub enum SectionState { None, Drawing(Vec<Vec3>), Closed(Vec<Vec3>), Frame { a: Vec3, b: Vec3 } }
#[derive(Clone, PartialEq)]
pub enum SelectState { None, Drawing(Vec<Vec3>), Closed(Vec<Vec3>), Frame { a: Vec3, b: Vec3 } }
/// Источник 3D-меша в дереве проекта.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MeshSourceKind {
    /// Меш из модуля «Гладкий STL».
    SmoothStl,
    /// Меш из модуля «Плиты STL» (стены для 3D-печати).
    WallStl,
    /// Импортированный файл .stl / .obj / .ply.
    Imported,
}

impl MeshSourceKind {
    pub fn label(self) -> &'static str {
        match self {
            MeshSourceKind::SmoothStl => "Гладкий STL",
            MeshSourceKind::WallStl => "Плиты стен",
            MeshSourceKind::Imported => "Импорт",
        }
    }
}

/// 3D-меш проекта: геометрия + флаг видимости + трансформация в координаты сцены.
#[derive(Clone)]
pub struct ProjectMeshItem {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub source_kind: MeshSourceKind,
    pub tris: Vec<crate::stl_walls::mesh::Tri>,
    /// Цвета: либо по треугольнику, либо по вершине (3 на треугольник), либо пусто.
    pub colors: Vec<[f32; 3]>,
    /// Масштаб из координат меша в координаты сцены (мм -> м и т.п.).
    pub scale: f32,
    /// Сдвиг меша в координаты сцены.
    pub offset: [f32; 3],
}

impl ProjectMeshItem {
    pub fn triangle_count(&self) -> usize { self.tris.len() }

    /// Габариты меша в координатах сцены: (min, max).
    pub fn bounds_scene(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for t in &self.tris {
            for p in [t.a, t.b, t.c] {
                for a in 0..3 {
                    let v = p[a] * self.scale + self.offset[a];
                    if v < mn[a] { mn[a] = v; }
                    if v > mx[a] { mx[a] = v; }
                }
            }
        }
        if mn[0].is_finite() { Some((mn, mx)) } else { None }
    }
}

/// Форматирует количество с разделителем тысяч: 85420 -> "85 420".
pub fn fmt_tris(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(' '); }
        out.push(ch);
    }
    out
}

#[derive(Clone)]
pub struct LoadedPoly { pub name: String, pub pts: Vec<(f32, f32)> }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogLevel { Info, Ok, Warn }
#[derive(Clone)]
pub struct LogEntry { pub time: String, pub level: LogLevel, pub msg: String }

/// Снимок состояния сетки для отмены (Ctrl+Z).
#[derive(Clone)]
pub struct SmoothSnapshot {
    pub stl: Vec<crate::stl_walls::mesh::Tri>,
    pub world: Vec<crate::stl_walls::mesh::Tri>,
    pub colors: Vec<[f32; 3]>,
    pub open_edges: usize,
    pub ready: bool,
    /// Ручные заплатки стен на момент снимка.
    pub patches: Vec<crate::stl_smooth::wall_patch::WallPatch>,
}

pub struct App {
    pub clouds: Vec<PointCloud>,
    pub(crate) full: Vec<PointCloud>,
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
    pub(crate) prev_tool: Tool,
    pub snap_enabled: bool,
    pub snap_marker: Option<Vec3>,
    pub ground_z: f32,
    pub base_dir: PathBuf,
    pub cuts_dir: PathBuf,
    pub autosave: bool,
    pub tree_remove: Option<usize>,
    pub show_props: bool,
    pub point_size: f32,
    pub round_points: bool,
    pub show_bounds: bool,
    pub show_octree: bool,
    pub ramp: Ramp,
    pub hist: Vec<f32>,
    pub hist_key: (usize, usize),
    pub hist_max: f32,
    pub shift_vals: [f32; 3],
    pub scale_val: f32,
    pub show_shift_dialog: bool,
    pub section_state: SectionState,
    pub section_thickness: f32,
    pub section_preview: Option<(Vec3, Vec3)>,
    pub section_preview_dirty: bool,
    pub section_line_dirty: bool,
    pub section_dirty: bool,
    pub slice_points: Vec<crate::tools::slice::SlicePoint>,
    pub show_slice_window: bool,
    pub section_counter: u32,
    pub sec_zoom: f32,
    pub sec_pan: [f32; 2],
    pub sec_rot: f32,
    pub sec_tool: SecTool,
    pub sec_picks: Vec<[f32; 2]>,
    pub sec_measures: Vec<([f32; 2], [f32; 2])>,
    pub select_mode: SelectMode,
    pub select_state: SelectState,
    pub select_preview: Option<(Vec3, Vec3)>,
    pub select_preview_dirty: bool,
    pub select_line_dirty: bool,
    pub select_points: Vec<usize>,
    pub loaded_polys: Vec<LoadedPoly>,
    pub picks: Vec<Vec3>,
    pub measurements: Vec<(Vec3, Vec3)>,
    pub selection: Vec<usize>,
    /// Единая история отмены действий (Ctrl+Z).
    pub undo: undo::UndoHistory,
    pub selection_dirty: bool,
    pub measure_dirty: bool,
    pub cloud_dirty: bool,
    pub replan_all: bool,
    pub show_state: bool,
    pub show_legend: bool,
    pub show_color_menu: bool,
    pub color_mode: ColorMode,
	pub point_shape: PointShape,
    pub brightness: f32,
    pub saturation: f32,
    pub(crate) applied_brightness: f32,
    pub(crate) applied_saturation: f32,
    pub mono_colors: Vec<[f32; 3]>,
    pub log: Vec<LogEntry>,
    pub show_log: bool,
    pub(crate) last_status: String,
    pub(crate) start: Instant,
    pub shown_points: u64,
    pub cpu_usage: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub cursor_world: Option<[f64; 3]>,
    /// Единый якорь сцены: мировые координаты, соответствующие локальному нулю рендера
    pub global_offset: Option<DVec3>,
    pub cursor_local: Option<[f32; 3]>,
    pub is_classifying: bool,
    pub classified: bool,
    pub classes: Vec<u8>,
    pub class_counts: [u64; 8],
    pub class_visible: [bool; 8],
    pub classify_params: crate::tools::classify::ClassifyParams,
    pub show_classify_settings: bool,
    pub view_yaw: f32,
    pub view_pitch: f32,
    pub pending_removals: Vec<usize>,
    pub show_splash: bool,
    pub splash_start: Option<Instant>,
    pub show_polyline_menu: bool,
    pub polyline_menu_pos: Option<(f32, f32)>,
    pub(crate) classify_rx: Option<Receiver<Vec<u8>>>,
    pub(crate) load_rx: Option<Receiver<(u64, Result<PointCloud, String>)>>,
    /// Последний egui-контекст (чтобы фоновые потоки могли будить UI).
    pub(crate) egui_ctx: Option<egui::Context>,
    pub seg_processing: bool,
    pub seg_result: Option<crate::segmentation::SegResult>,
    pub seg_rx: Option<Receiver<crate::segmentation::SegResult>>,
    pub seg_tolerance: f32,
    pub seg_merge_gap: f32,
    pub seg_corner_gap: f32,
    pub seg_color_mode: bool,
    pub seg_show_walls: bool,
    pub seg_show_floor: bool,
    pub seg_show_ceiling: bool,
    pub seg_show_other: bool,
    pub seg_show_frame: bool,
    pub seg_walls_dirty: bool,
    pub seg_lines: Vec<crate::data::point_cloud::CadLine>,
    pub stl_scale_denom: f32,
    pub stl_wall_thickness: f32,
    pub stl_base_plate: bool,
    pub stl_base_thickness: f32,
    pub show_smooth_panel: bool,
    pub smooth_resolution: u32,
    pub smooth_level: u32,
    pub smooth_iso_radius: f32,
    pub smooth_fill_inside: bool,
    pub smooth_fill_radius: u32,
    /// Счётчик открытых рёбер текущей STL-сетки.
    pub smooth_open_edges: usize,
    /// Индексы выделенных треугольников preview_mesh.
    pub selected_triangles: Vec<usize>,
    pub smooth_heal_after_delete: bool,
    pub smooth_auto_stitch: bool,
    pub stitch_rx: Option<mpsc::Receiver<Result<(Vec<crate::stl_walls::mesh::Tri>, Vec<crate::stl_walls::mesh::Tri>, Vec<[f32; 3]>, usize), String>>>,
    pub repair_rx: Option<mpsc::Receiver<Result<(Vec<crate::stl_walls::mesh::Tri>, Vec<crate::stl_walls::mesh::Tri>, Vec<[f32; 3]>, usize), String>>>,
    pub smooth_inflate_mm: f32,
    pub smooth_target_mm: f32,
    pub smooth_scale_denom: f32,
    /// Готовая сетка в мм для сохранения в STL.
    pub smooth_stl_mesh: Vec<crate::stl_walls::mesh::Tri>,
    /// Та же сетка в мировых координатах для 3D-предпросмотра.
    pub smooth_preview_mesh: Vec<crate::stl_walls::mesh::Tri>,
    /// Цвет каждой грани предпросмотра (RGB 0..1).
    pub smooth_preview_colors: Vec<[f32; 3]>,
    pub smooth_preview_ready: bool,
    /// world -> мм и смещение локального нуля из последнего расчёта.
    pub smooth_world_to_mm: f32,
    pub smooth_offset_mm: [f32; 3],
    /// Ручные заплатки стен по 4 точкам.
    pub wall_patch_mode: bool,
    pub wall_patch_thickness_mm: f32,
    pub wall_patch_points: Vec<[f32; 3]>,
    pub wall_patches: Vec<crate::stl_smooth::wall_patch::WallPatch>,
    pub show_smooth_preview: bool,
    pub show_smooth_points: bool,
    pub smooth_preview_dirty: bool,
    /// Все 3D-меши проекта (дерево «3D-модели (меши)»).
    pub project_meshes: Vec<ProjectMeshItem>,
    /// Активный (выделенный) меш проекта — для панели «Свойства».
    pub active_mesh: Option<usize>,
    /// Отложенное удаление меша (применяется после обхода дерева).
    pub pending_mesh_delete: Option<usize>,
    /// Геометрия мешей изменилась — нужно пересобрать буфер в рендере.
    pub mesh_dirty: bool,
    /// Идентификатор меша «Гладкий STL» и «Плиты стен» (для повторной генерации).
    pub smooth_mesh_id: Option<u64>,
    pub wall_mesh_id: Option<u64>,
    pub(crate) mesh_seq: u64,
    pub(crate) mesh_rx: Option<Receiver<(String, Result<Vec<crate::stl_walls::mesh::Tri>, String>)>>,
    pub smooth_preview_rx: Option<mpsc::Receiver<Result<(Vec<crate::stl_walls::mesh::Tri>, Vec<crate::stl_walls::mesh::Tri>, Vec<[f32; 3]>, f32, [f32; 3], [f32; 3], usize, String), String>>>,
    pub show_segment_panel: bool,
    pub temp_walls_ref: Option<Arc<Mutex<Vec<WallPolyline>>>>,
    pub temp_status_ref: Option<Arc<Mutex<String>>>,
    pub magnifier: magnifier::MagnifierState,
    pub cursor_screen: Option<egui::Pos2>,
    pub view_proj: [[f32; 4]; 4],
    pub screen_size: [f32; 2],
    /// Масштаб DPI (egui pixels_per_point) — для единой проекции 3D -> экран.
    pub ui_ppp: f32,
    pub camera_distance: f32,
    pub section_axis: Option<SectionAxis>,
    pub show_section_axis_dialog: bool,
    pub show_plan_window: bool,
    pub auto_plan: crate::auto_plan::AutoPlanState,
    /// Скрытые очисткой точки по индексу облака; привязаны к full[cloud]
    pub cleanup_hidden: std::collections::HashSet<usize>,
    /// Видимость слоёв CAD по индексу облака: vec[cloud][layer].
    pub cad_layer_visible: Vec<Vec<bool>>,
    pub cad_lines_dirty: bool,
    pub plan_lines_dirty: bool,
    pub ortho: bool,
    /// Онлайн-подложка карты, СК и кэш тайлов.
    pub map: crate::map_tiles::MapState,
    /// Матрица вида-проекции камеры (заполняется в рендер-цикле).
    pub map_view: Option<crate::map_tiles::MapView>,
    /// Показывать дерево слоёв CAD.
    pub show_tree: bool,
    /// Показывать подписи TEXT/MTEXT из DWG/DXF.
    pub show_cad_labels: bool,
    /// Окно «О программе».
    pub show_about: bool,
    pub plan_height: f32,
    pub plan_thin: bool,
    pub plan_spacing: f32,
    pub show_help: bool,
    pub show_full_help: bool,
	pub show_hcut: bool,
    pub hcut_on: bool,
    pub hcut_z: f32,
    pub hcut_below: bool,
    /// Прогресс-бар и кнопка «Отмена» текущей длительной операции.
    pub task: crate::task_guard::TaskGuard,
    /// Модальное окно «Сохранить видимые объекты перед выходом?».
    pub exit_prompt: crate::task_guard::ExitPrompt,
    /// Были ли изменения сцены (удаления/построения), требующие подтверждения выхода.
    pub has_unsaved_changes: bool,
    /// В файл были внесены изменения (для приставки _измененный при сохранении).
    pub is_modified: bool,
    /// Кадры принудительной перерисовки после возврата из фона (Android).
    pub resume_frames: u32,
    /// Выбранные примитивы CAD активного чертежа (индексы в `lines`).
    pub selected_cad_lines: Vec<usize>,
    /// Выбранные подписи CAD активного чертежа (индексы в `texts`).
    pub selected_cad_texts: Vec<usize>,
    /// Уникальный идентификатор текущей фоновой операции (для отмены устаревших результатов).
    pub task_seq: u64,
    /// Текущая раскладка: мобильный экран или десктоп.
    pub is_mobile: bool,
    /// Открыта ли панель «Проект / Слои» на мобильном (по умолчанию скрыта).
    pub georef: georef::GeorefState,
    /// Фоновое применение трансформации привязки (прогресс + результат).
    pub(crate) georef_job_rx:
        Option<Receiver<crate::app::georef::GeorefJobResult>>,
    pub license: crate::license::LicenseState,
    pub mobile_layers_open: bool,
    /// Открыта ли панель «Свойства» на мобильном (по умолчанию скрыта).
    pub mobile_props_open: bool,
    /// Результат фоновой очистки облака: (индекс облака, скрытые точки, шум, объекты).
    pub cleanup_rx: Option<(usize, mpsc::Receiver<Result<(std::collections::HashSet<usize>, usize, usize), String>>)>,
    /// Результат фонового экспорта STL (сообщение об успехе / ошибка).
    pub stl_rx: Option<mpsc::Receiver<Result<String, String>>>,
    /// Результат фонового поиска стен (полилинии), устаревшая совместимость.
    pub walls_rx: Option<mpsc::Receiver<Vec<WallPolyline>>>,
}

fn load_cloud(
    path: &Path,
    ctx: Option<crate::task_guard::TaskCtx>,
    scene_offset: Option<[f64; 3]>,
    kpt_z_hint: f64,
) -> Result<PointCloud, String> {
    let format = format_detect::detect_format(path).map_err(|e| e.to_string())?;
    if let Some(c) = &ctx { c.set(2); }
    match format {
        PointCloudFormat::Las | PointCloudFormat::Laz => las_laz::load_las_laz_ctx(path, ctx.clone()),
        PointCloudFormat::Txt => txt::load_txt_ctx(path, ctx.clone()),
        PointCloudFormat::E57 => e57::load_e57(path),
        PointCloudFormat::Dxf => dxf::load_dxf_ctx_off(path, ctx.clone(), scene_offset),
        PointCloudFormat::Dwg => dwg::load_dwg_ctx_off(path, ctx.clone(), scene_offset),
        PointCloudFormat::Kpt => kpt::load_kpt_ctx_off(path, ctx.clone(), scene_offset, kpt_z_hint),
        PointCloudFormat::Mesh =>
            Err(anyhow::anyhow!("Полигональный меш (.stl/.obj/.ply) загружается в «3D-модели (меши)»")),
        PointCloudFormat::Unknown => Err(anyhow::anyhow!("Неизвестный формат")),
    }.map_err(|e| {
        if e.to_string().contains("__CANCELLED__") { "__CANCELLED__".to_string() }
        else { format!("Ошибка загрузки: {}", e) }
    })
}

impl App {
    pub fn new() -> Self {
        Self {
            clouds: Vec::new(), full: Vec::new(), visible: Vec::new(), active: 0,
            walls: Vec::new(), walls_visible: true, walls_dirty: false,
            status_message: "Готов.".to_string(), is_loading: false, is_processing: false,
            view_cmd: None, tool: Tool::Navigate, prev_tool: Tool::Navigate,
            snap_enabled: true, snap_marker: None, ground_z: 0.0,
            base_dir: PathBuf::from("."), cuts_dir: PathBuf::from("./viewer_cuts"),
            autosave: true, tree_remove: None,
            show_props: true, point_size: 1.0, round_points: true,
            show_bounds: false, show_octree: false,
            ramp: Ramp::Bgyr, hist: Vec::new(), hist_key: (usize::MAX, 0), hist_max: 1.0,
            shift_vals: [0.0; 3], scale_val: 1.0, show_shift_dialog: false,
            section_state: SectionState::None, section_thickness: 1.0,
            section_preview: None, section_preview_dirty: false, section_line_dirty: false,
            section_dirty: false, slice_points: Vec::new(), show_slice_window: false,
            section_counter: 0,
            sec_zoom: 1.0, sec_pan: [0.0, 0.0], sec_rot: 0.0,
            sec_tool: SecTool::View, sec_picks: Vec::new(), sec_measures: Vec::new(),
            select_mode: SelectMode::Frame, select_state: SelectState::None,
            select_preview: None, select_preview_dirty: false, select_line_dirty: false,
            select_points: Vec::new(), loaded_polys: Vec::new(),
            picks: Vec::new(), measurements: Vec::new(),
            selection: Vec::new(), undo: undo::UndoHistory::default(), selection_dirty: false, measure_dirty: false,
            cloud_dirty: false, replan_all: false,
            show_state: false, show_legend: true, show_color_menu: false,
            color_mode: ColorMode::Rgb,
			point_shape: PointShape::Points,
            brightness: 1.0, saturation: 1.0,
            applied_brightness: 1.0, applied_saturation: 1.0,
            mono_colors: Vec::new(),
            log: Vec::new(), show_log: false,
            last_status: String::new(), start: Instant::now(),
            shown_points: 0, cpu_usage: 0.0, mem_used: 0, mem_total: 0,
            cursor_world: None, cursor_local: None, global_offset: None,
            is_classifying: false, classified: false, classes: Vec::new(),
            class_counts: [0; 8], class_visible: [true; 8],
            classify_params: crate::tools::classify::ClassifyParams::default(),
            show_classify_settings: false,
            view_yaw: 0.7, view_pitch: 0.5, pending_removals: Vec::new(),
            show_splash: true, splash_start: Some(Instant::now()),
            show_polyline_menu: false, polyline_menu_pos: None,
            seg_processing: false, seg_result: None, seg_rx: None,
            seg_tolerance: 0.03, seg_merge_gap: 3.0, seg_corner_gap: 1.5,
            seg_color_mode: true, seg_show_walls: true, seg_show_floor: true,
            seg_show_ceiling: true, seg_show_other: true, seg_show_frame: true,
            seg_walls_dirty: false, seg_lines: Vec::new(), show_segment_panel: false,
            stl_scale_denom: 100.0, stl_wall_thickness: 2.4,
            stl_base_plate: true, stl_base_thickness: 1.6,
            show_smooth_panel: false, smooth_resolution: 192, smooth_level: 5, smooth_iso_radius: 0.95, smooth_fill_inside: true, smooth_fill_radius: 6,
            smooth_open_edges: 0, repair_rx: None,
            selected_triangles: Vec::new(), smooth_heal_after_delete: true, smooth_auto_stitch: false, stitch_rx: None,
            smooth_inflate_mm: 0.0, smooth_target_mm: 0.0, smooth_scale_denom: 100.0,
            smooth_stl_mesh: Vec::new(), smooth_preview_mesh: Vec::new(),
            smooth_preview_colors: Vec::new(), smooth_preview_ready: false,
            smooth_world_to_mm: 1.0, smooth_offset_mm: [0.0; 3],
            wall_patch_mode: false, wall_patch_thickness_mm: 3.0,
            wall_patch_points: Vec::new(), wall_patches: Vec::new(),
            show_smooth_preview: true, show_smooth_points: true, smooth_preview_dirty: false,
            project_meshes: Vec::new(), active_mesh: None, pending_mesh_delete: None,
            mesh_dirty: false, smooth_mesh_id: None, wall_mesh_id: None, mesh_seq: 0, mesh_rx: None,
            smooth_preview_rx: None,
            classify_rx: None, load_rx: None, egui_ctx: None, temp_walls_ref: None, temp_status_ref: None,
            magnifier: magnifier::MagnifierState::default(),
            cursor_screen: None,
            view_proj: [[0.0; 4]; 4],
            screen_size: [1280.0, 720.0], ui_ppp: 1.0,
            camera_distance: 10.0,
            section_axis: Some(SectionAxis::Horizontal),
            show_section_axis_dialog: false,
            show_plan_window: false,
            auto_plan: crate::auto_plan::AutoPlanState::default(),
            cleanup_hidden: std::collections::HashSet::new(),
            cad_layer_visible: Vec::new(),
            cad_lines_dirty: false,
            plan_lines_dirty: false,
            ortho: false,
            map: crate::map_tiles::MapState::new(),
            map_view: None,
            show_tree: true,
            show_cad_labels: true,
            show_about: false,
            plan_height: 0.5,
            plan_thin: false,
            plan_spacing: 0.5,
            show_help: false,
            show_full_help: false,
			show_hcut: false, hcut_on: false, hcut_z: 0.0, hcut_below: true,
            task: crate::task_guard::TaskGuard::default(),
            exit_prompt: crate::task_guard::ExitPrompt::default(),
            has_unsaved_changes: false,
            is_modified: false,
            resume_frames: 0,
            selected_cad_lines: Vec::new(),
            selected_cad_texts: Vec::new(),
            task_seq: 0,
            is_mobile: cfg!(target_os = "android"),
            mobile_layers_open: false,
            mobile_props_open: false,
            cleanup_rx: None,
            stl_rx: None,
            walls_rx: None,
            georef: georef::GeorefState::default(),
            georef_job_rx: None,
            license: crate::license::LicenseState::init(),
        }
    }

    pub fn say(&mut self, m: impl Into<String>) { self.status_message = m.into(); }

    /// Сохраняет текущую сетку в общую историю отмены (Ctrl+Z).
    pub fn push_smooth_undo(&mut self) {
        if self.smooth_preview_mesh.is_empty() && self.smooth_stl_mesh.is_empty()
            && self.wall_patches.is_empty() { return; }
        let snapshot = SmoothSnapshot {
            stl: self.smooth_stl_mesh.clone(),
            world: self.smooth_preview_mesh.clone(),
            colors: self.smooth_preview_colors.clone(),
            open_edges: self.smooth_open_edges,
            ready: self.smooth_preview_ready,
            patches: self.wall_patches.clone(),
        };
        self.undo.push("Правка сетки STL", undo::UndoAction::Smooth(Box::new(snapshot)));
    }
    
    pub(crate) fn sync_log(&mut self) {
        if self.status_message == self.last_status { return; }
        self.last_status = self.status_message.clone();
        let t = self.start.elapsed().as_secs();
        let time = format!("{:02}:{:02}", t / 60, t % 60);
        let m = self.status_message.to_lowercase();
        let level = if m.contains("ошибк") || m.contains("нужно") || m.contains("нет ") || m.contains("пуст") {
            LogLevel::Warn
        } else if m.contains("загруж") || m.contains("выделено") || m.contains("создано")
            || m.contains("сохран") || m.contains("построено") || m.contains("замкнут")
            || m.contains("расстояние") || m.contains("экспорт") || m.contains("применен") {
            LogLevel::Ok
        } else { LogLevel::Info };
        self.log.push(LogEntry { time, level, msg: self.status_message.clone() });
        if self.log.len() > 600 { let n = self.log.len() - 600; self.log.drain(0..n); }
    }

    pub fn clear_log(&mut self) { self.log.clear(); self.last_status.clear(); }
    
    pub fn esc_action(&mut self) {
        if self.show_classify_settings { self.show_classify_settings = false; self.say("Настройки классификации закрыты"); return; }
        if self.show_plan_window { self.show_plan_window = false; self.say("Окно плана закрыто"); return; }
        if self.show_section_axis_dialog { self.show_section_axis_dialog = false; self.say("Выбор оси отменён"); return; }
        if self.magnifier.active { self.magnifier.active = false; self.say("Лупа закрыта, выделение продолжается"); return; }
        if self.show_shift_dialog { self.show_shift_dialog = false; self.say("Окно сдвига закрыто"); return; }
        if self.show_polyline_menu { self.show_polyline_menu = false; self.polyline_menu_pos = None; self.say("Меню полилинии закрыто"); return; }
        if self.show_slice_window { self.show_slice_window = false; self.say("Окно сечения закрыто"); return; }
        if self.tool != Tool::Navigate { self.cancel_tool(); return; }
        if self.show_color_menu { self.show_color_menu = false; self.say("Раскраска закрыта"); return; }
        if self.show_props { self.show_props = false; self.say("Свойства закрыты (кнопка «Свойства» или F2 — вернуть)"); return; }
        if self.show_legend { self.show_legend = false; self.say("Легенда закрыта"); return; }
        if self.show_state { self.show_state = false; self.say("Состояние закрыто"); return; }
        if self.show_log { self.show_log = false; return; }
        self.say("Нет открытых окон");
    }

    pub fn set_base_from(&mut self, file: &Path) {
        if let Some(p) = file.parent() {
            self.base_dir = p.to_path_buf();
            self.cuts_dir = p.join("viewer_cuts");
        }
    }

    pub fn ensure_cuts_dir(&self) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.cuts_dir).map_err(|e| e.to_string())?;
        Ok(self.cuts_dir.clone())
    }

    pub fn write_cloud_file(&self, cloud: &PointCloud, name: &str) -> Result<PathBuf, String> {
        let dir = self.ensure_cuts_dir()?;
        let safe: String = name.chars().map(|c| if "/:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let path = dir.join(format!("{}.las", safe));
        let mut builder = las::Builder::from(las::Header::default());
        builder.version = las::Version::new(1, 2);
        builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
        let off = self.real_offset();
        builder.transforms.x.offset = off[0];
        builder.transforms.y.offset = off[1];
        builder.transforms.z.offset = off[2];
        builder.transforms.x.scale = 0.001;
        builder.transforms.y.scale = 0.001;
        builder.transforms.z.scale = 0.001;
        let header = builder.into_header().map_err(|e| e.to_string())?;
        let mut w = las::Writer::from_path(&path, header).map_err(|e| e.to_string())?;
        for p in &cloud.points {
            let pt = las::Point {
                x: p.position[0] as f64 + off[0],
                y: p.position[1] as f64 + off[1],
                z: p.position[2] as f64 + off[2],
                color: Some(las::Color {
                    red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                    green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                    blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
                }),
                ..Default::default()
            };
            w.write(pt).map_err(|e| e.to_string())?;
        }
        w.close().map_err(|e| e.to_string())?;
        Ok(path)
    }

    pub fn save_profile_file(&self, name: &str) -> Result<PathBuf, String> {
        let dir = self.ensure_cuts_dir()?;
        let safe: String = name.chars().map(|c| if "/:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let path = dir.join(format!("{}_profile.xyz", safe));
        let origin = self.real_offset();
        let mut w = BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
        for p in &self.slice_points {
            writeln!(w, "{:.3} {:.3} {:.3} {} {} {}",
                p.t as f64 + origin[0], origin[1], p.z as f64 + origin[2],
                (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                (p.color[2] * 255.0).clamp(0.0, 255.0) as u8
            ).map_err(|e| e.to_string())?;
        }
        w.flush().map_err(|e| e.to_string())?;
        Ok(path)
    }

    pub fn apply_shift_scale(&mut self) {
        let idx = self.active;
        if idx >= self.clouds.len() || idx >= self.full.len() { return; }
        let s = self.scale_val;
        if !s.is_finite() || s.abs() < 1e-6 { self.say("Масштаб должен быть > 0"); return; }
        let d = self.shift_vals;
        self.record_shift_undo(idx, d, s, "Сдвиг и масштаб облака");
        for p in self.full[idx].points.iter_mut() {
            p.position[0] = p.position[0] * s + d[0];
            p.position[1] = p.position[1] * s + d[1];
            p.position[2] = p.position[2] * s + d[2];
        }
        self.full[idx].recalc_bounds();
        self.rebuild_display();
        self.hist_key = (usize::MAX, 0);
        self.say(format!("Применено: сдвиг [{:.3} {:.3} {:.3}], масштаб {}", d[0], d[1], d[2], s));
    }

    /// Добавляет меш в дерево проекта. Повторная генерация в том же сеансе
    /// инструмента обновляет существующий элемент, а не создаёт новый.
    pub fn add_project_mesh(
        &mut self,
        kind: MeshSourceKind,
        name: String,
        tris: Vec<crate::stl_walls::mesh::Tri>,
        colors: Vec<[f32; 3]>,
        scale: f32,
        offset: [f32; 3],
    ) {
        if tris.is_empty() { return; }
        let existing = match kind {
            MeshSourceKind::SmoothStl => self.smooth_mesh_id,
            MeshSourceKind::WallStl => self.wall_mesh_id,
            MeshSourceKind::Imported => None,
        };
        if let Some(id) = existing {
            if let Some(item) = self.project_meshes.iter_mut().find(|m| m.id == id) {
                item.name = name;
                item.tris = tris;
                item.colors = colors;
                item.scale = scale;
                item.offset = offset;
                self.mesh_dirty = true;
                return;
            }
        }
        self.mesh_seq += 1;
        let id = self.mesh_seq;
        match kind {
            MeshSourceKind::SmoothStl => self.smooth_mesh_id = Some(id),
            MeshSourceKind::WallStl => self.wall_mesh_id = Some(id),
            MeshSourceKind::Imported => {}
        }
        self.project_meshes.push(ProjectMeshItem {
            id, name, visible: true, source_kind: kind, tris, colors, scale, offset,
        });
        self.active_mesh = Some(self.project_meshes.len() - 1);
        self.mesh_dirty = true;
    }

    /// Геометрия видимых мешей проекта в координатах сцены (для wgpu).
    ///
    /// Меш «Гладкий STL» рисуется отдельным путём предпросмотра (с подсветкой
    /// выделенных треугольников и контуром заплаток), поэтому здесь пропускается.
    pub fn project_mesh_geometry(&self) -> (Vec<crate::stl_walls::mesh::Tri>, Vec<[f32; 3]>) {
        let mut tris: Vec<crate::stl_walls::mesh::Tri> = Vec::new();
        let mut colors: Vec<[f32; 3]> = Vec::new();
        let fallback = [0.80f32, 0.78, 0.74];
        for m in self.project_meshes.iter().filter(|m| m.visible) {
            if m.source_kind == MeshSourceKind::SmoothStl { continue; }
            let per_vertex = m.colors.len() == m.tris.len() * 3;
            let per_tri = m.colors.len() == m.tris.len();
            for (ti, t) in m.tris.iter().enumerate() {
                let xf = |p: [f32; 3]| [
                    p[0] * m.scale + m.offset[0],
                    p[1] * m.scale + m.offset[1],
                    p[2] * m.scale + m.offset[2],
                ];
                tris.push(crate::stl_walls::mesh::Tri { a: xf(t.a), b: xf(t.b), c: xf(t.c) });
                for vi in 0..3 {
                    colors.push(if per_vertex {
                        m.colors.get(ti * 3 + vi).copied().unwrap_or(fallback)
                    } else if per_tri {
                        m.colors.get(ti).copied().unwrap_or(fallback)
                    } else {
                        fallback
                    });
                }
            }
        }
        (tris, colors)
    }

    /// Применяет отложенное удаление меша (строго после обхода дерева).
    pub fn apply_pending_mesh_delete(&mut self) {
        let Some(i) = self.pending_mesh_delete.take() else { return; };
        let Some(item) = self.project_meshes.get(i) else { return; };
        let id = item.id;
        let kind = item.source_kind;
        if self.smooth_mesh_id == Some(id) {
            self.smooth_mesh_id = None;
            self.show_smooth_preview = false;
            self.smooth_preview_dirty = true;
        }
        if self.wall_mesh_id == Some(id) { self.wall_mesh_id = None; }
        self.project_meshes.remove(i);
        self.active_mesh = match self.active_mesh {
            Some(a) if a == i => None,
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
        self.mesh_dirty = true;
        self.say(format!("Меш «{}» удалён из проекта", kind.label()));
    }

    /// Наводит камеру на центр меша.
    pub fn focus_project_mesh(&mut self, i: usize) {
        let Some(item) = self.project_meshes.get(i) else { return; };
        let Some((mn, mx)) = item.bounds_scene() else { return; };
        let c = [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5];
        let d = glam::Vec3::new(mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]);
        self.view_cmd = Some(ViewCmd::FitBox(c, d.length().max(1.0)));
    }

    /// Экспортирует меш проекта в бинарный STL (в координатах меша).
    pub fn export_project_mesh_stl(&mut self, i: usize) {
        let Some(item) = self.project_meshes.get(i) else { return; };
        let tris = item.tris.clone();
        let base = item.name.replace(['(', ')'], "").trim().to_string();
        let safe: String = base.chars().map(|c| if "/:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name(format!("{}.stl", if safe.is_empty() { "mesh".to_string() } else { safe }))
            .add_filter("STL (binary)", &["stl"])
            .save_file() else { return; };
        match crate::stl_walls::writer::write_binary_stl(&path, &tris) {
            Ok(_) => self.say(format!("STL сохранён: {} треугольников — {}", tris.len(), path.display())),
            Err(e) => self.say(format!("Ошибка записи STL: {}", e)),
        }
    }

    /// Регистрирует (или обновляет) меш «Гладкий STL» в дереве проекта.
    pub fn register_smooth_mesh(&mut self) {
        if self.smooth_preview_mesh.is_empty() { return; }
        let n = self.smooth_preview_mesh.len();
        let name = format!("Гладкий STL ({} треуг.)", fmt_tris(n));
        let tris = self.smooth_preview_mesh.clone();
        let colors = self.smooth_preview_colors.clone();
        let vis = self.show_smooth_preview;
        self.add_project_mesh(MeshSourceKind::SmoothStl, name, tris, colors, 1.0, [0.0; 3]);
        if let Some(id) = self.smooth_mesh_id {
            if let Some(m) = self.project_meshes.iter_mut().find(|m| m.id == id) {
                m.visible = vis;
            }
        }
        self.mesh_dirty = true;
    }

    /// Синхронизирует флаг видимости меша «Гладкий STL» с деревом проекта.
    pub fn sync_smooth_mesh_visibility(&mut self) {
        if let Some(id) = self.smooth_mesh_id {
            if let Some(m) = self.project_meshes.iter_mut().find(|m| m.id == id) {
                m.visible = self.show_smooth_preview;
            }
        }
        self.mesh_dirty = true;
    }

    /// Строит меш стен («Плиты STL») и добавляет его в дерево проекта.
    pub fn register_walls_mesh(&mut self) {
        let Some(seg) = self.seg_result.clone() else {
            self.say("Сначала выполните сегментацию стен");
            return;
        };
        if seg.walls.is_empty() { self.say("Стены не найдены"); return; }
        let params = self.stl_params();
        let mesh = crate::stl_walls::mesh::build_wall_mesh(&seg, &params);
        if mesh.tris.is_empty() { self.say("Пустой меш стен"); return; }
        let mm = params.mm_per_meter.max(1e-6);
        let anchor = seg.walls.first().map(|w| w.start).unwrap_or([0.0; 3]);
        let name = format!("Плиты стен ({} треуг.)", fmt_tris(mesh.tris.len()));
        self.add_project_mesh(MeshSourceKind::WallStl, name, mesh.tris, Vec::new(), 1.0 / mm, anchor);
        self.say("Модель стен добавлена в «3D-модели (меши)»");
    }

    pub fn request_load(&mut self, path: PathBuf) {
        if self.is_loading { self.say("Дождитесь загрузки..."); return; }
        self.is_loading = true;
        self.set_base_from(&path);
        let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        self.say(format!("Загрузка: {}...", fname));
        let ctx = self.task.begin(format!("Загрузка {}...", fname));
        if let Some(c) = &self.egui_ctx { ctx.attach_repaint(c.clone()); }
        self.task_seq = self.task_seq.wrapping_add(1);
        let seq = self.task_seq;
        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        let ctx2 = ctx.clone();
        // Якорь сцены передаём в загрузчик, чтобы DWG/DXF вычитали его в f64
        // до приведения координат к f32 (иначе шаг f32 даёт сдвиг ~0.16 м).
        let scene_offset = self.global_offset.filter(|o| o.is_finite()).map(|o| o.to_array());
        // Нижняя отметка загруженного облака (реальные метры) — подставляется в КПТ
        // вместо отсутствующего <z>, чтобы квартал лёг на подошву облака.
        let kpt_z_hint = if self.clouds.is_empty() {
            0.0
        } else {
            let off = self.real_offset();
            let z = off[2] + self.ground_z as f64;
            if z.is_finite() { z } else { 0.0 }
        };
        let ext = path.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "stl" | "obj" | "ply") {
            // Полигональный меш попадает не в облака точек, а в «3D-модели (меши)».
            drop(tx);
            self.load_rx = None;
            let (mtx, mrx) = mpsc::channel();
            self.mesh_rx = Some(mrx);
            let mesh_name = fname.clone();
            std::thread::spawn(move || {
                let res = crate::loaders::mesh::load_mesh_off(&path, scene_offset);
                ctx2.tick(100);
                let _ = mtx.send((mesh_name, res));
            });
            return;
        }
        std::thread::spawn(move || {
            let res = load_cloud(&path, Some(ctx2.clone()), scene_offset, kpt_z_hint);
            ctx2.tick(100);
            let _ = tx.send((seq, res));
        });
    }

    /// Фоновая загрузка файла, открытого на Android через дескриптор SAF (без копирования).
    #[cfg(target_os = "android")]
    pub fn request_load_fd(&mut self, fd: i32, name: String) {
        if self.is_loading { self.say("Дождитесь загрузки..."); return; }
        self.is_loading = true;
        self.say(format!("Загрузка: {}...", name));
        let ctx = self.task.begin(format!("Загрузка {}...", name));
        if let Some(c) = &self.egui_ctx { ctx.attach_repaint(c.clone()); }
        self.task_seq = self.task_seq.wrapping_add(1);
        let seq = self.task_seq;
        let (tx, rx) = mpsc::channel();
        self.load_rx = Some(rx);
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = las_laz::load_las_laz_fd(fd, name, Some(ctx2.clone()))
                .map_err(|e| {
                    if e.to_string().contains("__CANCELLED__") { "__CANCELLED__".to_string() }
                    else { format!("Ошибка загрузки: {}", e) }
                });
            ctx2.tick(100);
            let _ = tx.send((seq, res));
        });
    }

    pub fn poll_load(&mut self) -> Option<Result<PointCloud, String>> {
        if let Some(rx) = self.mesh_rx.take() {
            match rx.try_recv() {
                Ok((name, Ok(tris))) => {
                    self.is_loading = false;
                    self.task.finish();
                    let n = tris.len();
                    self.add_project_mesh(MeshSourceKind::Imported, format!("{} ({} треуг.)", name, fmt_tris(n)), tris, Vec::new(), 1.0, [0.0; 3]);
                    self.say(format!("Меш загружен: {} — {} треугольников", name, n));
                    if let Some(c) = &self.egui_ctx { c.request_repaint(); }
                }
                Ok((name, Err(e))) => {
                    self.is_loading = false;
                    self.task.finish();
                    self.say(format!("{}: {}", name, e));
                }
                Err(mpsc::TryRecvError::Empty) => { self.mesh_rx = Some(rx); }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.is_loading = false;
                    self.task.finish();
                }
            }
        }
        let recv = {
            let Some(rx) = &self.load_rx else { return None; };
            match rx.try_recv() {
                Ok(v) => { self.load_rx = None; Some(Ok(v)) }
                Err(mpsc::TryRecvError::Empty) => {
                    // Проверяем отмену: если пользователь нажал «Отмена», прерываем загрузку
                    if self.task.active && self.task.is_cancelled() {
                        self.load_rx = None;
                        self.is_loading = false;
                        self.task.finish();
                        self.say("Операция отменена пользователем");
                        return Some(Err("__CANCELLED__".to_string()));
                    }
                    return None;
                }
                Err(mpsc::TryRecvError::Disconnected) => { self.load_rx = None; Some(Err("Поток загрузки завершился".to_string())) }
            }
        };
        self.is_loading = false;
        match recv {
            Some(Ok((seq, res))) => {
                if seq != self.task_seq || self.task.is_cancelled() {
                    self.task.finish();
                    self.say("Операция отменена пользователем");
                    return Some(Err("__CANCELLED__".to_string()));
                }
                self.task.finish();
                Some(res.map_err(|e| if e == "__CANCELLED__" { "Операция отменена пользователем".to_string() } else { e }))
            }
            Some(Err(e)) => { self.task.finish(); Some(Err(e)) }
            None => None,
        }
    }

    /// Конечные габариты и Z у CAD/КПТ: плоский чертёж без облака точек не должен
    /// давать `inf`/`NaN` в bounds и, как следствие, «Показано: 0» при рендере.
    fn sanitize_cad_z(cloud: &mut PointCloud) {
        let z = |v: f32| -> f32 { if v.is_finite() { v } else { 0.0 } };
        for l in &mut cloud.lines {
            for p in [&mut l.start, &mut l.end] {
                p[2] = z(p[2]);
            }
        }
        for t in &mut cloud.texts {
            t.position[2] = z(t.position[2]);
        }
        let (mut min_z, mut max_z) = (cloud.bounds_min.z, cloud.bounds_max.z);
        if !min_z.is_finite() || !max_z.is_finite() || min_z > max_z {
            min_z = 0.0;
            max_z = 0.0;
        }
        cloud.bounds_min.z = min_z;
        cloud.bounds_max.z = max_z;
        // X/Y тоже обязаны быть конечными: иначе камера/каталог получают inf.
        for a in 0..2 {
            if !cloud.bounds_min[a].is_finite() { cloud.bounds_min[a] = 0.0; }
            if !cloud.bounds_max[a].is_finite() { cloud.bounds_max[a] = 0.0; }
            if cloud.bounds_max[a] < cloud.bounds_min[a] {
                cloud.bounds_max[a] = cloud.bounds_min[a];
            }
        }
    }

    fn cloud_abs_center(cloud: &PointCloud) -> DVec3 {
        let o = DVec3::new(cloud.origin[0], cloud.origin[1], cloud.origin[2]);
        if cloud.is_cad { return o; }
        if cloud.points.is_empty() && cloud.lines.is_empty() { return o; }
        let (mn, mx) = (cloud.bounds_min, cloud.bounds_max);
        o + DVec3::new(
            (mn.x as f64 + mx.x as f64) * 0.5,
            (mn.y as f64 + mx.y as f64) * 0.5,
            (mn.z as f64 + mx.z as f64) * 0.5,
        )
    }

    /// Переводит локальные координаты облака в единый якорь сцены (вычитание global_offset в f64).
    fn rebase_cloud(cloud: &mut PointCloud, offset: DVec3) {
        let old = DVec3::new(cloud.origin[0], cloud.origin[1], cloud.origin[2]);
        let d = old - offset;
        if d.length_squared() > 0.0 {
            for p in &mut cloud.points {
                p.position[0] = (p.position[0] as f64 + d.x) as f32;
                p.position[1] = (p.position[1] as f64 + d.y) as f32;
                p.position[2] = (p.position[2] as f64 + d.z) as f32;
            }
            for l in &mut cloud.lines {
                l.start[0] = (l.start[0] as f64 + d.x) as f32;
                l.start[1] = (l.start[1] as f64 + d.y) as f32;
                l.start[2] = (l.start[2] as f64 + d.z) as f32;
                l.end[0] = (l.end[0] as f64 + d.x) as f32;
                l.end[1] = (l.end[1] as f64 + d.y) as f32;
                l.end[2] = (l.end[2] as f64 + d.z) as f32;
            }
            for t in &mut cloud.texts {
                t.position[0] = (t.position[0] as f64 + d.x) as f32;
                t.position[1] = (t.position[1] as f64 + d.y) as f32;
                t.position[2] = (t.position[2] as f64 + d.z) as f32;
            }
        }
        cloud.origin = offset.to_array();
        cloud.recalc_bounds();
    }

    pub fn visible_cad_lines(&self, i: usize) -> Vec<crate::data::point_cloud::CadLine> {
        let Some(c) = self.clouds.get(i) else { return Vec::new(); };
        let vis = self.cad_layer_visible.get(i);
        let selected: std::collections::HashSet<usize> = if i == self.active {
            self.selected_cad_lines.iter().copied().collect()
        } else {
            std::collections::HashSet::new()
        };
        let highlight = [1.0, 0.55, 0.0];
        let fix = c.cad_fix;
        let cx = (c.bounds_min.x + c.bounds_max.x) * 0.5;
        let cy = (c.bounds_min.y + c.bounds_max.y) * 0.5;
        let (fs, fc) = fix[3].to_radians().sin_cos();
        let fix_pt = |p: [f32; 3]| -> [f32; 3] {
            let x = p[0] - cx;
            let y = p[1] - cy;
            [
                x * fc - y * fs + cx + fix[0],
                x * fs + y * fc + cy + fix[1],
                p[2] + fix[2],
            ]
        };
        let mut out: Vec<crate::data::point_cloud::CadLine> = c.lines.iter().enumerate()
            .filter(|(k, _)| {
                let layer = c.line_layers.get(*k).copied().unwrap_or(0) as usize;
                vis.map(|v| v.get(layer).copied().unwrap_or(true)).unwrap_or(true)
            })
            .map(|(k, l)| {
                let mut line = *l;
                if selected.contains(&k) { line.color = highlight; }
                if fix != [0.0; 4] {
                    line.start = fix_pt(line.start);
                    line.end = fix_pt(line.end);
                }
                line
            })
            .collect();
        if i == self.active && !self.seg_lines.is_empty() {
            out.extend(self.seg_lines.iter().copied());
        }
        out
    }

    pub fn visible_cad_texts(&self, i: usize) -> Vec<&crate::data::point_cloud::CadText> {
        let Some(c) = self.clouds.get(i) else { return Vec::new(); };
        let vis = self.cad_layer_visible.get(i);
        c.texts.iter().enumerate().filter(|(k, _)| {
            let layer = c.text_layers.get(*k).copied().unwrap_or(0) as usize;
            vis.map(|v| v.get(layer).copied().unwrap_or(true)).unwrap_or(true)
        }).map(|(_, t)| t).collect()
    }

    /// Габариты видимой сцены в реальных координатах (f64).
    pub fn scene_bounds_real(&self) -> Option<(DVec3, DVec3)> {
        let off = self.real_offset();
        let shift = DVec3::new(off[0], off[1], off[2]);
        let mut mn = DVec3::splat(f64::INFINITY);
        let mut mx = DVec3::splat(f64::NEG_INFINITY);
        for (i, c) in self.clouds.iter().enumerate() {
            if !self.visible.get(i).copied().unwrap_or(true) {
                continue;
            }
            mn = mn.min(c.bounds_min.as_dvec3() + shift);
            mx = mx.max(c.bounds_max.as_dvec3() + shift);
        }
        if mn.x.is_finite() && mx.x.is_finite() {
            Some((mn, mx))
        } else {
            None
        }
    }

    pub fn real_offset(&self) -> [f64; 3] {
        self.global_offset.map(|v| v.to_array()).unwrap_or([0.0; 3])
    }

    /// Нижняя граница облака точек в реальных координатах.
    ///
    /// Берётся нижний процентиль Z (а не абсолютный минимум), чтобы случайные
    /// шумовые выбросы вниз не утянули подложку под облако. Если облака точек
    /// нет — используется минимальный Z чертежа DWG/DXF. Учитывает global_offset.z.
    pub fn cloud_bottom_real_z(&self) -> Option<f64> {
        let mut best = f64::INFINITY;
        let mut any = false;
        for (i, c) in self.clouds.iter().enumerate() {
            if !self.visible.get(i).copied().unwrap_or(true) || c.is_cad || c.points.is_empty() {
                continue;
            }
            let step = (c.points.len() / 2_000).max(1);
            let mut zs: Vec<f32> = c.points.iter().step_by(step).map(|p| p.position[2]).collect();
            if zs.is_empty() {
                continue;
            }
            zs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let idx = (zs.len() / 100).min(zs.len() - 1);
            best = best.min(zs[idx] as f64);
            any = true;
        }
        if !any {
            for (i, c) in self.clouds.iter().enumerate() {
                if self.visible.get(i).copied().unwrap_or(true) && c.is_cad {
                    best = best.min(c.bounds_min.z as f64);
                    any = true;
                }
            }
        }
        if any {
            Some(best + self.real_offset()[2])
        } else {
            None
        }
    }

    /// Подтягивает высоту подложки карты к низу облака (если включён режим «по низу»).
    pub fn autoset_map_z(&mut self) {
        if !self.map.auto_z {
            return;
        }
        if let Some(z) = self.cloud_bottom_real_z() {
            self.map.z_height = z as f32;
        }
    }

    /// Текущая реальная минимальная высота Z облака/чертежа (в мировых координатах).
    pub fn cloud_real_min_z(&self, i: usize) -> Option<f64> {
        let c = self.clouds.get(i)?;
        if c.points.is_empty() && c.lines.is_empty() { return None; }
        let z = self.real_offset()[2] + c.bounds_min.z as f64;
        // inf/NaN (например, нет облака точек и битые габариты) — не отдаём.
        if z.is_finite() { Some(z) } else { None }
    }

    /// Сдвигает по Z только указанный чертёж/облако так, чтобы его минимум Z стал target.
    pub fn set_cloud_real_min_z(&mut self, i: usize, target: f64) {
        let Some(cur) = self.cloud_real_min_z(i) else { return; };
        if !target.is_finite() { return; }
        let delta = target - cur;
        // Сдвиг обязан быть конечным и вменяемым: иначе z уезжает в inf.
        if !delta.is_finite() || delta.abs() < 1e-9 || delta.abs() > 1.0e9 { return; }
        let df = delta as f32;
        if !df.is_finite() { return; }
        let plan = self.active == i && !self.auto_plan.plan_lines.is_empty();
        self.record_z_undo(i, df, plan, "Сдвиг по высоте Z");
        self.shift_cloud_z(i, df, plan);
    }

    /// Сдвигает облако/чертёж по Z (общая часть правки и отмены).
    pub fn shift_cloud_z(&mut self, i: usize, df: f32, plan: bool) {
        if i >= self.clouds.len() || i >= self.full.len() { return; }
        if !df.is_finite() || df.abs() > 1.0e6 { return; }
        for c in [&mut self.clouds[i], &mut self.full[i]] {
            for p in &mut c.points { p.position[2] += df; }
            for l in &mut c.lines {
                l.start[2] += df;
                l.end[2] += df;
            }
            for t in &mut c.texts { t.position[2] += df; }
            c.bounds_min.z += df;
            c.bounds_max.z += df;
        }
        if plan {
            for l in &mut self.auto_plan.plan_lines {
                l.start[2] += df;
                l.end[2] += df;
            }
            self.plan_lines_dirty = true;
        }
        self.cloud_dirty = true;
        self.replan_all = true;
    }

    /// Автоподтяжка плоского DWG/DXF к нижней отметке облака точек.
    pub fn auto_align_cad_z(&mut self) {
        // Цель — подошва облака точек. Если облака нет (загружен только
        // КПТ/CAD), выравнивать не по чему: fold(f64::MAX) раньше давал
        // delta = f64::MAX -> f32 inf, и весь чертёж уезжал в Z = inf.
        let target = self
            .clouds
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_cad && !c.points.is_empty())
            .filter_map(|(i, _)| self.cloud_real_min_z(i))
            .reduce(f64::min);
        let Some(target) = target else { return; };
        if !target.is_finite() { return; }
        for i in 0..self.clouds.len() {
            if self.clouds[i].is_cad && self.clouds[i].cad_auto_z {
                self.set_cloud_real_min_z(i, target);
                self.clouds[i].cad_auto_z = false;
                if i < self.full.len() { self.full[i].cad_auto_z = false; }
            }
        }
    }

    pub fn add_cloud(&mut self, mut cloud: PointCloud) -> (Vec3, f32) {
        let offset = match self.global_offset {
            // Якорь сцены обязан быть конечным: inf/NaN ломает f32-вершины и wgpu.
            Some(o) if o.is_finite() => o,
            _ => {
                // Центр габаритов в f64 до перевода вершин в f32; z не должен быть inf.
                let c = Self::cloud_abs_center(&cloud);
                let fin = |v: f64| -> f64 { if v.is_finite() { v } else { 0.0 } };
                let o = DVec3::new(fin(c.x), fin(c.y), fin(c.z));
                self.global_offset = Some(o);
                o
            }
        };
        // Локальный чертёж (без геодезических координат) ставим в центр сцены,
        // иначе он окажется за миллионы метров от геопривязанного облака.
        if cloud.is_cad {
            let o = DVec3::new(cloud.origin[0], cloud.origin[1], cloud.origin[2]);
            let local = o.x.abs() < 5_000.0 && o.y.abs() < 5_000.0;
            let scene_geo = offset.x.abs() > 5_000.0 || offset.y.abs() > 5_000.0;
            if local && scene_geo {
                cloud.origin = offset.to_array();
            }
        }
        Self::rebase_cloud(&mut cloud, offset);
        // Габариты всегда конечны: плоские КПТ/чертежи без точек давали inf.
        {
            let mut mn = cloud.bounds_min;
            let mut mx = cloud.bounds_max;
            for a in 0..3 {
                if !mn[a].is_finite() || mn[a].abs() > 1.0e30 { mn[a] = 0.0; }
                if !mx[a].is_finite() || mx[a].abs() > 1.0e30 { mx[a] = 0.0; }
                if mx[a] < mn[a] { mx[a] = mn[a]; }
            }
            cloud.bounds_min = mn;
            cloud.bounds_max = mx;
        }
        // Плоские КПТ/чертежи: Z вершин и габаритов строго конечный (иначе в
        // свойствах «Min/Max Z: inf» и «Z, м: inf»).
        Self::sanitize_cad_z(&mut cloud);
        // Классическая нестыковка МСК: в одном файле Y = 6 644 000, в другом 644 000.
        // Если чертёж ушёл от сцены на ~6 млн (или 7.5 млн) — возвращаем на место.
        if cloud.is_cad && !cloud.lines.is_empty() {
            let ctr = cloud.center();
            let mut corr = [0.0f32; 3];
            let mut need = false;
            for k in 0..2 {
                let d = ctr[k] as f64;
                if d.abs() > 2.0e6 {
                    let snapped = (d / 6.0e6).round() * 6.0e6;
                    if (d - snapped).abs() < 1.5e6 {
                        corr[k] = -snapped as f32;
                        need = true;
                    }
                }
            }
            if need {
                for l in &mut cloud.lines {
                    l.start[0] += corr[0];
                    l.end[0] += corr[0];
                    l.start[1] += corr[1];
                    l.end[1] += corr[1];
                    l.start[2] += corr[2];
                    l.end[2] += corr[2];
                }
                for t in &mut cloud.texts {
                    t.position[0] += corr[0];
                    t.position[1] += corr[1];
                    t.position[2] += corr[2];
                }
                cloud.recalc_bounds();
            }
        }
        let c = cloud.center();
        let s = cloud.size().length().max(1.0);
        {
            let step = (cloud.points.len() / 20_000).max(1);
            let mut zs: Vec<f32> = cloud.points.iter().step_by(step).map(|p| p.position[2]).collect();
            if !zs.is_empty() {
                zs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                self.ground_z = zs[zs.len() / 10];
            }
        }
        self.mono_colors.push(color::MONO_PALETTE[self.clouds.len() % color::MONO_PALETTE.len()]);
        self.seg_result = None;
        self.seg_lines.clear();
        self.seg_walls_dirty = true;
        self.full.push(cloud.clone());
        let layer_vis: Vec<bool> = cloud.cad_layers.iter().map(|l| l.on).collect();
        self.cad_layer_visible.push(layer_vis);
        self.clouds.push(cloud);
        self.visible.push(true);
        self.active = self.clouds.len() - 1;
        // Новый объект (КПТ/чертёж) — сразу перестраиваем GPU-буфер линий,
        // иначе плоские CAD-полилинии не попадают в сцену до правки слоя.
        self.cad_lines_dirty = true;
        self.plan_lines_dirty = true;
        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
        self.class_visible = [true; 8];
        self.auto_align_cad_z();
        self.autoset_map_z();
        // Первый объект в сцене — сразу кадрируем камеру на его габариты
        // (КПТ квартала: центр и полный размер BoundingBox).
        if self.clouds.len() == 1 {
            self.view_cmd = Some(ViewCmd::FitCloud(0));
        }
        (c, s)
    }

    pub fn center_active(&self) -> Option<(Vec3, f32)> {
        let c = self.clouds.get(self.active)?;
        Some((c.center(), c.size().length().max(1.0)))
    }

    /// Общий bounding box сцены по всем видимым облакам и CAD-линиям.
    pub fn scene_bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut mn = Vec3::splat(f32::MAX);
        let mut mx = Vec3::splat(f32::MIN);
        let mut any = false;
        for (i, c) in self.clouds.iter().enumerate() {
            if !self.visible.get(i).copied().unwrap_or(true) { continue; }
            if c.points.is_empty() && c.lines.is_empty() { continue; }
            mn = mn.min(c.bounds_min);
            mx = mx.max(c.bounds_max);
            any = true;
        }
        if !any { return None; }
        // Камера/подложки не должны получать inf: битые габариты -> 0.
        for a in 0..3 {
            if !mn[a].is_finite() || !mx[a].is_finite() {
                mn[a] = 0.0;
                mx[a] = 0.0;
            }
            if mx[a] < mn[a] { mx[a] = mn[a]; }
        }
        Some((mn, mx))
    }

    pub fn fit_all_visible(&self) -> Option<(Vec3, f32)> {
        let (mn, mx) = self.scene_bounds()?;
        let center = (mn + mx) * 0.5;
        let size = (mx - mn).length().max(1.0);
        Some((center, size))
    }

    pub fn apply_tree_removal(&mut self) {
        let Some(i) = self.tree_remove.take() else { return; };
        self.remove_cloud(i);
    }

    pub fn remove_cloud(&mut self, i: usize) {
        if i >= self.clouds.len() { return; }
        self.pending_removals.push(i);
        self.clouds.remove(i);
        if i < self.full.len() { self.full.remove(i); }
        if i < self.visible.len() { self.visible.remove(i); }
        if i < self.mono_colors.len() { self.mono_colors.remove(i); }
        if i < self.cad_layer_visible.len() { self.cad_layer_visible.remove(i); }
        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
        if self.clouds.is_empty() {
            self.active = 0;
            self.global_offset = None;
            self.selection.clear(); self.select_points.clear(); self.slice_points.clear();
            self.section_state = SectionState::None;
            self.select_state = SelectState::None;
            self.section_line_dirty = true;
            self.select_line_dirty = true;
        } else {
            if self.active >= self.clouds.len() { self.active = self.clouds.len() - 1; }
            self.selection.clear(); self.select_points.clear();
            self.rebuild_display();
        }
        self.selected_cad_lines.clear();
        self.selected_cad_texts.clear();
        self.selected_triangles.clear();
        self.selection.clear();
        self.selection_dirty = true;
        self.hist_key = (usize::MAX, 0);
        self.say("Облако удалено из проекта");
    }

    /// Проекция точки сцены в экранные координаты egui (логические пиксели).
    ///
    /// Одна и та же функция используется и для проверки попадания точек внутрь
    /// контура, и для отрисовки самого контура — поэтому сдвига быть не может.
    pub fn project_pt(
        vp: &[[f32; 4]; 4],
        screen_size: [f32; 2],
        ppp: f32,
        p: &Vec3,
    ) -> Option<egui::Pos2> {
        let m = glam::Mat4::from_cols_array_2d(vp);
        let clip = m * glam::Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= 0.0 { return None; }
        let k = 1.0 / ppp.max(1e-3);
        let sw = screen_size[0] * k;
        let sh = screen_size[1] * k;
        Some(egui::pos2(
            (clip.x / clip.w * 0.5 + 0.5) * sw,
            (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * sh,
        ))
    }

    pub fn project_to_egui(&self, p: &Vec3, ppp: f32) -> Option<egui::Pos2> {
        Self::project_pt(&self.view_proj, self.screen_size, ppp, p)
    }

    pub(crate) fn reset_select(&mut self) {
        self.select_state = SelectState::None;
        self.select_preview = None;
        self.select_points.clear();
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
        self.selection.clear();
        self.selection_dirty = true;
    }

    pub(crate) fn reset_section(&mut self) {
        self.section_state = SectionState::None;
        self.section_preview = None;
        self.section_preview_dirty = true;
        self.section_line_dirty = true;
        self.slice_points.clear();
        self.sec_measures.clear();
        self.sec_picks.clear();
        self.show_slice_window = false;
    }

    pub fn cancel_tool(&mut self) {
        self.reset_select();
        self.reset_section();
        self.snap_marker = None;
        self.show_polyline_menu = false;
        self.polyline_menu_pos = None;
        self.tool = Tool::Navigate;
        self.prev_tool = Tool::Navigate;
        self.say("Инструмент отменён. Режим просмотра.");
    }

    pub fn add_pick(&mut self, p: Vec3) {
        self.picks.push(p);
        if self.picks.len() == 2 {
            let d = (self.picks[0] - self.picks[1]).length();
            self.measurements.push((self.picks[0], self.picks[1]));
            self.picks.clear();
            self.measure_dirty = true;
            self.say(format!("Расстояние: {:.3} м", d));
        } else { self.say("Выберите вторую точку..."); }
    }

    pub fn clear_measures(&mut self) {
        self.measurements.clear(); self.picks.clear();
        self.measure_dirty = true;
        self.say("Измерения очищены");
    }

    pub fn selected_points(&self) -> Vec<Point> {
        let Some(c) = self.clouds.get(self.active) else { return Vec::new(); };
        self.selection.iter()
            .filter_map(|&i| c.points.get(i).map(|p| Point {
                position: p.position, color: [0.0, 1.0, 1.0], intensity: p.intensity,
            }))
            .collect()
    }

    pub fn crop_keep(&mut self) {
        if self.selection.is_empty() { return; }
        let idx = self.active;
        let poly = self.cut_region();
        if poly.len() < 3 { self.say("Сначала постройте контур"); return; }
        let removed: Vec<(usize, Point)> = self.full[idx].points.iter().enumerate()
            .filter(|(_, p)| !dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly))
            .map(|(i, p)| (i, *p))
            .collect();
        self.record_points_undo(idx, removed, "Оставить только выделенное");
        let new: Vec<Point> = self.full[idx].points.iter()
            .filter(|p| dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly))
            .copied().collect();
        self.full[idx].points = new;
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.say("Оставлено только выделенное");
    }

    /// Отмена последнего действия (точка входа для клавиатуры и меню).
    pub fn undo(&mut self) { self.undo_last(); }

    pub fn crop_remove(&mut self) {
        if self.selection.is_empty() { return; }
        let idx = self.active;
        let poly = self.cut_region();
        if poly.len() < 3 { self.say("Сначала постройте контур"); return; }
        let removed: Vec<(usize, Point)> = self.full[idx].points.iter().enumerate()
            .filter(|(_, p)| dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly))
            .map(|(i, p)| (i, *p))
            .collect();
        self.record_points_undo(idx, removed, "Удаление выделенных точек");
        self.full[idx].points.retain(|p| !dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly));
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.say("Выделенное удалено");
    }

    pub fn start_wall_detection(&mut self) {
        if self.clouds.is_empty() { self.say("Сначала загрузите облако!"); return; }
        if self.is_processing { return; }
        self.is_processing = true;
        self.say("Поиск стен...");
        let points = self.clouds[self.active].points.clone();
        let ctx = self.task.begin("Поиск стен...");
        self.task_seq = self.task_seq.wrapping_add(1);
        let seq = self.task_seq;
        let wr = Arc::new(Mutex::new(Vec::new()));
        let sr = Arc::new(Mutex::new(String::new()));
        let wc = Arc::clone(&wr); let sc = Arc::clone(&sr);
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let f = wall_finder::find_walls_ctx(&points, 0.1, Some(ctx2.clone()));
            let n = f.len();
            *wc.lock().unwrap() = f;
            if ctx2.is_cancelled() {
                *sc.lock().unwrap() = "__CANCELLED__".to_string();
            } else {
                *sc.lock().unwrap() = format!("Найдено стен: {}. Готово.", n);
            }
        });
        self.temp_walls_ref = Some(wr);
        self.temp_status_ref = Some(sr);
        let _ = seq;
    }

    pub fn start_classification(&mut self) {
        if self.clouds.is_empty() { self.say("Сначала загрузите облако!"); return; }
        if self.is_classifying { return; }
        self.is_classifying = true;
        self.say("Классификация...");
        let c = &self.full[self.active];
        let points = c.points.clone();
        let mn = [c.bounds_min.x, c.bounds_min.y, c.bounds_min.z];
        let mx = [c.bounds_max.x, c.bounds_max.y, c.bounds_max.z];
        let params = self.classify_params.clone();
        let (tx, rx) = mpsc::channel();
        self.classify_rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(classify::classify(&points, mn, mx, &params)); });
    }

    pub fn apply_classes(&mut self, classes: Vec<u8>) {
        let mut counts = [0u64; 8];
        for cl in &classes { let k = *cl as usize; if k < 8 { counts[k] += 1; } }
        self.classes = classes.clone();
        self.class_counts = counts;
        self.classified = true;
        self.class_visible = [true; 8];
        let idx = self.active;
        for (i, p) in self.full[idx].points.iter_mut().enumerate() {
            if let Some(&cl) = classes.get(i) {
                if (cl as usize) < 8 { p.color = classify::CLASS_COLORS[cl as usize]; }
            }
        }
        self.cloud_dirty = true;
        self.say("Классификация завершена");
    }

    /// Сохраняет стены в DXF (меню «Файл» и кнопка «Сохранить»).
    pub fn save_walls_dxf(&mut self) {
        if self.walls.is_empty() {
            self.say("Нет стен для сохранения");
            return;
        }
        let Some(sp) = crate::platform_io::FileDialog::new()
            .set_file_name("walls.dxf")
            .add_filter("DXF", &["dxf"])
            .save_file()
        else {
            return;
        };
        match exporter::export_walls_to_dxf(&self.walls, &sp) {
            Ok(_) => self.say("DXF сохранён"),
            Err(e) => self.say(format!("Ошибка: {}", e)),
        }
    }

    pub fn export_active(&mut self) {
        let Some(c) = self.clouds.get(self.active) else { self.say("Нет облака для экспорта"); return; };
        let is_cad = c.is_cad || {
            let low = c.name.to_lowercase();
            low.ends_with(".dwg") || low.ends_with(".dxf")
        };
        if is_cad {
            let cname = if self.is_modified {
                Self::modified_file_name(&c.name, "dxf").replace(".dwg", ".dxf")
            } else {
                let stem = std::path::Path::new(&c.name).file_stem().and_then(|s| s.to_str()).unwrap_or(&c.name);
                format!("{}_view.dxf", stem)
            };
            let Some(path) = crate::platform_io::FileDialog::new()
                .set_file_name(cname)
                .add_filter("DXF", &["dxf"])
                .save_file() else { return; };
            let off = self.real_offset();
            let lines = self.visible_cad_lines(self.active);
            let layer_restore = self.clouds[self.active].line_layers.clone();
            let texts: Vec<_> = self.visible_cad_texts(self.active).into_iter().cloned().collect();
            let layers = self.clouds[self.active].cad_layers.clone();
            match crate::tools::exporter::export_cad_to_dxf(
                &lines, &layer_restore, &texts, &self.clouds[self.active].text_layers,
                &layers, off, &path,
            ) {
                Ok(_) => self.say(format!("Сохранено в DXF: {} ({} линий, {} подписей)", path.display(), lines.len(), texts.len())),
                Err(e) => self.say(format!("Ошибка DXF: {}", e)),
            }
            return;
        }
        let cname = if self.is_modified { Self::modified_file_name(&c.name, "las") } else { format!("{}_view", c.name) };
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name(cname)
            .add_filter("LAS", &["las"]).add_filter("LAZ", &["laz"]).add_filter("XYZ", &["xyz", "txt"])
            .save_file() else { return; };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("xyz").to_lowercase();
        let n = c.points.len();
        let off = self.real_offset();
        let res: Result<(), String> = if ext == "las" || ext == "laz" {
            (|| -> Result<(), String> {
                let mut builder = las::Builder::from(las::Header::default());
                builder.version = las::Version::new(1, 2);
                builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
                builder.transforms.x.offset = off[0];
                builder.transforms.y.offset = off[1];
                builder.transforms.z.offset = off[2];
                builder.transforms.x.scale = 0.001;
                builder.transforms.y.scale = 0.001;
                builder.transforms.z.scale = 0.001;
                let header = builder.into_header().map_err(|e| e.to_string())?;
                let mut w = las::Writer::from_path(&path, header).map_err(|e| e.to_string())?;
                for p in &c.points {
                    let pt = las::Point {
                        x: p.position[0] as f64 + off[0],
                        y: p.position[1] as f64 + off[1],
                        z: p.position[2] as f64 + off[2],
                        color: Some(las::Color {
                            red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                            green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                            blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
                        }),
                        ..Default::default()
                    };
                    w.write(pt).map_err(|e| e.to_string())?;
                }
                w.close().map_err(|e| e.to_string())?;
                Ok(())
            })()
        } else {
            (|| -> Result<(), String> {
                let mut w = BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
                for p in &c.points {
                    writeln!(w, "{:.3} {:.3} {:.3} {} {} {}",
                        p.position[0] as f64 + off[0],
                        p.position[1] as f64 + off[1],
                        p.position[2] as f64 + off[2],
                        (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                        (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                        (p.color[2] * 255.0).clamp(0.0, 255.0) as u8
                    ).map_err(|e| e.to_string())?;
                }
                w.flush().map_err(|e| e.to_string())
            })()
        };
        match res {
            Ok(_) => self.say(format!("Экспортировано {} точек в {}", n, ext.to_uppercase())),
            Err(e) => self.say(format!("Ошибка экспорта: {}", e)),
        }
    }

    pub fn plan_points(&self) -> Vec<Point> {
        let c = match self.clouds.get(self.active) { Some(c) => c, None => return Vec::new() };
        let mut pts = dtm::plan_cut(&c.points, c.origin, c.bounds_min, c.bounds_max, self.plan_height);
        if self.plan_thin {
            pts = dtm::adaptive_thin(&pts, c.bounds_min, c.bounds_max, self.plan_spacing);
        }
        pts
    }

    pub fn export_plan_geotiff(&mut self) {
        let pts = self.plan_points();
        if pts.is_empty() { self.say("План пуст"); return; }
        let (mn, mx) = { let c = &self.clouds[self.active]; (c.bounds_min, c.bounds_max) };
        let desktop = std::env::var("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")).unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new().add_filter("GeoTIFF", &["tif", "tiff"]).set_file_name("plan.tif");
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match dtm::write_geotiff(&pts, mn, mx, 0.1, &path) {
            Ok(_) => self.say(format!("GeoTIFF сохранён: {}", path.display())),
            Err(e) => self.say(format!("Ошибка GeoTIFF: {}", e)),
        }
    }

    pub fn export_plan_las(&mut self) {
        let pts = self.plan_points();
        if pts.is_empty() { self.say("План пуст"); return; }
        let (origin, name) = { let c = &self.clouds[self.active]; (c.origin, c.name.clone()) };
        let mut nc = PointCloud::new(format!("{}_план", name));
        nc.points = pts; nc.origin = origin; nc.recalc_bounds();
        let desktop = std::env::var("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")).unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new().add_filter("LAS", &["las"]).set_file_name("plan.las");
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match dtm::write_las(&nc, &path) {
            Ok(_) => self.say(format!("LAS плана сохранён: {}", path.display())),
            Err(e) => self.say(format!("Ошибка LAS: {}", e)),
        }
    }

    pub fn export_plan_dxf(&mut self) {
        let pts = self.plan_points();
        if pts.is_empty() { self.say("План пуст"); return; }
        let desktop = std::env::var("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")).unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new().add_filter("DXF", &["dxf"]).set_file_name("plan.dxf");
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match dtm::export_plan_dxf(&pts, &path) {
            Ok(_) => self.say(format!("DXF плана сохранён: {}", path.display())),
            Err(e) => self.say(format!("Ошибка DXF: {}", e)),
        }
    }

    pub fn export_section_dxf(&mut self) {
        if self.slice_points.is_empty() && self.sec_measures.is_empty() {
            self.say("Сечение пустое — нечего экспортировать"); return;
        }
        let desktop = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new()
            .add_filter("DXF", &["dxf"]).set_file_name("section.dxf");
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match exporter::export_section_to_dxf(&self.slice_points, &self.sec_measures, &path) {
            Ok(_) => self.say(format!(
                "Сечение экспортировано: {} точек, {} измерений → {}",
                self.slice_points.len(), self.sec_measures.len(), path.display())),
            Err(e) => self.say(format!("Ошибка экспорта DXF: {}", e)),
        }
    }

    fn write_cloud_to(&self, cloud: &PointCloud, path: &Path) -> Result<(), String> {
        let mut builder = las::Builder::from(las::Header::default());
        builder.version = las::Version::new(1, 2);
        builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
        let off = self.real_offset();
        builder.transforms.x.offset = off[0];
        builder.transforms.y.offset = off[1];
        builder.transforms.z.offset = off[2];
        builder.transforms.x.scale = 0.001;
        builder.transforms.y.scale = 0.001;
        builder.transforms.z.scale = 0.001;
        let header = builder.into_header().map_err(|e| e.to_string())?;
        let mut w = las::Writer::from_path(path, header).map_err(|e| e.to_string())?;
        for p in &cloud.points {
            let pt = las::Point {
                x: p.position[0] as f64 + off[0],
                y: p.position[1] as f64 + off[1],
                z: p.position[2] as f64 + off[2],
                color: Some(las::Color {
                    red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                    green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                    blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
                }),
                ..Default::default()
            };
            w.write(pt).map_err(|e| e.to_string())?;
        }
        w.close().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn export_selection(&mut self) {
        if self.selection.is_empty() { self.say("Нет выделенных точек"); return; }
        let (origin, name, pts) = {
            let c = &self.clouds[self.active];
            let pts: Vec<Point> = self.selection.iter().filter_map(|&i| c.points.get(i).copied()).collect();
            (c.origin, c.name.clone(), pts)
        };
        if pts.is_empty() { self.say("Нет выделенных точек"); return; }
        let mut nc = PointCloud::new(format!("{}_выбор", name));
        nc.points = pts;
        nc.origin = origin;
        nc.recalc_bounds();
        let desktop = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new()
            .set_file_name(format!("{}_выбор.las", name))
            .add_filter("LAS", &["las"]);
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match self.write_cloud_to(&nc, &path) {
            Ok(_) => self.say(format!("Экспортировано {} точек: {}", nc.points.len(), path.display())),
            Err(e) => self.say(format!("Ошибка экспорта: {}", e)),
        }
    }

    pub fn export_visible_classes(&mut self) {
        if !self.classified || self.classes.is_empty() { self.say("Сначала выполните классификацию"); return; }
        let idx = self.active;
        let (origin, name, pts) = {
            let c = &self.clouds[idx];
            let pts: Vec<Point> = c.points.iter().enumerate()
                .filter(|(i, _)| {
                    self.classes.get(*i).map(|cl| {
                        let k = *cl as usize;
                        k < 8 && self.class_visible[k]
                    }).unwrap_or(false)
                })
                .map(|(_, p)| *p).collect();
            (c.origin, c.name.clone(), pts)
        };
        if pts.is_empty() { self.say("Нет видимых классов для экспорта"); return; }
        let mut nc = PointCloud::new(format!("{}_классы", name));
        nc.points = pts;
        nc.origin = origin;
        nc.recalc_bounds();
        let desktop = std::env::var("USERPROFILE")
            .map(|h| PathBuf::from(h).join("Desktop"))
            .unwrap_or_else(|_| PathBuf::from("."));
        let mut dlg = crate::platform_io::FileDialog::new()
            .set_file_name(format!("{}_классы.las", name))
            .add_filter("LAS", &["las"]);
        if desktop.exists() { dlg = dlg.set_directory(&desktop); }
        let Some(path) = dlg.save_file() else { return; };
        match self.write_cloud_to(&nc, &path) {
            Ok(_) => self.say(format!("Экспортировано {} точек (видимые классы): {}", nc.points.len(), path.display())),
            Err(e) => self.say(format!("Ошибка экспорта: {}", e)),
        }
    }

    pub fn camera_distance_for_scale(&self) -> f32 {
        self.camera_distance.max(0.001)
    }

    /// Запускает фоновую STL-задачу с общим прогрессом/отменой.
    pub fn spawn_stl_task<F>(&mut self, label: &str, _path: PathBuf, f: F) -> Receiver<Result<String, String>>
    where
        F: FnOnce(crate::task_guard::TaskCtx) -> Result<String, String> + Send + 'static,
    {
        let ctx = self.task.begin(label);
        self.task_seq = self.task_seq.wrapping_add(1);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = f(ctx);
            let _ = tx.send(res);
        });
        rx
    }

    /// Запускает произвольную фоновую задачу с общим прогрессом/отменой.
    pub fn spawn_bg_task<T, F>(&mut self, label: &str, f: F) -> Receiver<Result<T, String>>
    where
        T: Send + 'static,
        F: FnOnce(crate::task_guard::TaskCtx) -> Result<T, String> + Send + 'static,
    {
        let ctx = self.task.begin(label);
        self.task_seq = self.task_seq.wrapping_add(1);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = f(ctx);
            let _ = tx.send(res);
        });
        rx
    }

    /// Опрашивает фоновые задачи (STL, очистка) и завершает прогресс при готовности.
    pub fn poll_tasks(&mut self, ctx: &egui::Context) {
        // Глобальная отмена действия (Ctrl+Z) для всех модулей редактирования.
        if !ctx.wants_keyboard_input()
            && ctx.input(|i| i.modifiers.command && !i.modifiers.alt && i.key_pressed(egui::Key::Z))
        {
            self.undo_last();
        }
        if let Some(rx) = self.stitch_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    self.task.finish();
                    match res {
                        Ok((stl, world, colors, open)) => {
                            self.push_smooth_undo();
                    self.smooth_stl_mesh = stl;
                            self.smooth_preview_mesh = world;
                            self.smooth_preview_colors = colors;
                            self.smooth_preview_ready = !self.smooth_preview_mesh.is_empty();
                            self.smooth_open_edges = open;
                            self.selected_triangles.clear();
                            self.select_state = SelectState::None;
                            self.select_preview = None;
                            self.select_preview_dirty = true;
                            self.select_line_dirty = true;
                            self.smooth_preview_dirty = true;
                            self.say(format!("Заплатка встроена, открытых рёбер: {}", open));
                        }
                        Err(e) => self.say(e),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.stitch_rx = Some(rx);
                    if let Some(ctx) = &self.egui_ctx { ctx.request_repaint(); }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task.finish();
                    self.say("Операция завершена");
                }
            }
        }
        if let Some(rx) = self.repair_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    self.task.finish();
                    match res {
                        Ok((stl, world, colors, open)) => {
                            self.push_smooth_undo();
                    self.smooth_stl_mesh = stl;
                            self.smooth_preview_mesh = world;
                            self.smooth_preview_colors = colors;
                            self.smooth_preview_ready = !self.smooth_preview_mesh.is_empty();
                            self.smooth_open_edges = open;
                            self.smooth_preview_dirty = true;
                            self.say(format!("Сетка восстановлена, открытых рёбер: {}", open));
                        }
                        Err(e) => {
                            if e.contains("__CANCELLED__") { self.say("Операция отменена пользователем"); }
                            else { self.say(e); }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self.task.active && self.task.is_cancelled() {
                        self.task.finish();
                        self.say("Операция отменена пользователем");
                    } else {
                        self.repair_rx = Some(rx);
                        if let Some(ctx) = &self.egui_ctx { ctx.request_repaint(); }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task.finish();
                    self.say("Операция завершена");
                }
            }
        }
        if let Some(rx) = self.stl_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    self.task.finish();
                    match res {
                        Ok(msg) => { self.has_unsaved_changes = true; self.say(msg); }
                        Err(e) => {
                            if e.contains("__CANCELLED__") { self.say("Операция отменена пользователем"); }
                            else { self.say(e); }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self.task.active && self.task.is_cancelled() {
                        self.task.finish();
                        self.say("Операция отменена пользователем");
                    } else {
                        self.stl_rx = Some(rx);
                        ctx.request_repaint();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task.finish();
                    self.say("Операция завершена");
                }
            }
        }
        if let Some(rx) = self.smooth_preview_rx.take() {
            match rx.try_recv() {
                Ok(Ok((stl, world, colors, w2mm, off, _size, _pts, msg))) => {
                    self.task.finish();
                    self.push_smooth_undo();
                    self.smooth_stl_mesh = stl;
                    self.smooth_preview_mesh = world;
                    self.smooth_preview_colors = colors;
                    self.smooth_world_to_mm = w2mm;
                    self.smooth_offset_mm = off;
                    self.smooth_preview_ready = !self.smooth_preview_mesh.is_empty();
                    self.smooth_preview_dirty = true;
                    self.smooth_open_edges = crate::stl_smooth::repair::count_open_edges(&self.smooth_stl_mesh);
                    self.register_smooth_mesh();
                    self.say(msg);
                }
                Ok(Err(e)) => {
                    self.task.finish();
                    if e.contains("__CANCELLED__") { self.say("Операция отменена пользователем"); }
                    else { self.say(e); }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self.task.active && self.task.is_cancelled() {
                        self.task.finish();
                        self.say("Операция отменена пользователем");
                    } else {
                        self.smooth_preview_rx = Some(rx);
                        ctx.request_repaint();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task.finish();
                    self.say("Операция завершена");
                }
            }
        }
        if let Some((idx, rx)) = self.cleanup_rx.take() {
            match rx.try_recv() {
                Ok(res) => {
                    self.task.finish();
                    match res {
                        Ok((hidden, noise_points, objects)) if idx < self.full.len() && idx < self.clouds.len() => {
                            self.record_cleanup_undo("Очистка от шумов");
                            self.auto_plan.cleanup_hidden = hidden.clone();
                            self.auto_plan.cleanup_cloud = Some(idx);
                            self.cleanup_hidden = hidden.clone();
                            let visible_pts: Vec<_> = self.full[idx].points.iter().enumerate()
                                .filter(|(i, _)| !hidden.contains(i))
                                .map(|(_, p)| *p)
                                .collect();
                            self.clouds[idx].points = visible_pts;
                            self.clouds[idx].recalc_bounds();
                            self.cloud_dirty = true;
                            self.has_unsaved_changes = true;
                            let msg = format!("Очищено: скрыто {} точек (шум {}, объектов {})", hidden.len(), noise_points, objects);
                            self.auto_plan.report(msg.clone());
                            self.auto_plan.stage_status = crate::auto_plan::StageStatus::Idle;
                            self.say(msg);
                        }
                        Ok(_) => {
                            self.auto_plan.stage_status = crate::auto_plan::StageStatus::Idle;
                            self.say("Облако изменилось — очистка отменена");
                        }
                        Err(e) => {
                            if e.contains("__CANCELLED__") {
                                self.auto_plan.stage_status = crate::auto_plan::StageStatus::Idle;
                                self.say("Операция отменена пользователем");
                            } else { self.say(e); }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if self.task.active && self.task.is_cancelled() {
                        self.task.finish();
                        self.auto_plan.stage_status = crate::auto_plan::StageStatus::Idle;
                        self.say("Операция отменена пользователем");
                    } else {
                        self.cleanup_rx = Some((idx, rx));
                        ctx.request_repaint();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => { self.task.finish(); }
            }
        }
    }

    /// Компактный прогресс-бар в левом нижнем углу + красная кнопка «Отмена».
    /// Возвращает `true`, если прогресс показан вместо обычного текста статуса.
    pub fn show_progress_ui(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.task.active { return false; }
        let mut cancel = false;
        ui.horizontal(|ui| {
            let p = self.task.percent();
            let text = crate::task_guard::progress_text(p, &self.task.label);
            let bar = egui::ProgressBar::new(p as f32 / 100.0)
                .desired_width(220.0)
                .text(egui::RichText::new(text).small());
            ui.add(bar);
            let btn = egui::Button::new(egui::RichText::new("Отмена").color(egui::Color32::WHITE))
                .fill(egui::Color32::from_rgb(200, 40, 40));
            if ui.add(btn).on_hover_text("Прервать текущую операцию").clicked() {
                cancel = true;
            }
        });
        if cancel {
            self.task.cancel();
            self.say("Операция отменена пользователем");
        }
        true
    }

    /// Глобальный перехват клавиши Delete (Del).
    pub fn handle_delete_key(&mut self) {
        if self.auto_plan.edit_mode {
            crate::auto_plan::edit::on_delete(self);
            self.has_unsaved_changes = true;
            return;
        }
        if !self.selected_cad_lines.is_empty() || !self.selected_cad_texts.is_empty() {
            self.delete_selected_cad();
            return;
        }
        if !self.selection.is_empty() || !self.select_points.is_empty() {
            self.delete_selected();
            return;
        }
        // Активный объект в дереве — убрать его из проекта? Нет: убираем выделенные
        // точки активного облака, если они есть; иначе сообщаем что нечего удалять.
        self.say("Нечего удалять — выделите объект или точки");
    }

    /// Удаляет выделенные точки облака (по индексам `selection`/`select_points`).
    pub fn delete_selected(&mut self) {
        let idx = self.active;
        if idx >= self.full.len() || idx >= self.clouds.len() { return; }
        let mut rm: std::collections::HashSet<usize> = self.selection.iter().copied().collect();
        rm.extend(self.select_points.iter().copied());
        rm.retain(|&i| i < self.full[idx].points.len());
        if rm.is_empty() { self.say("Нечего удалять — нет выделенных точек"); return; }
        let removed: Vec<(usize, Point)> = self.full[idx].points.iter().enumerate()
            .filter(|(i, _)| rm.contains(i))
            .map(|(i, p)| (i, *p))
            .collect();
        self.record_points_undo(idx, removed, "Удаление точек облака");
        let total = self.full[idx].points.len();
        let mut k = 0usize;
        let old = self.full[idx].points.clone();
        self.full[idx].points = old.into_iter().filter(|_| { let keep = !rm.contains(&k); k += 1; keep }).collect();
        self.full[idx].recalc_bounds();
        self.selection.clear();
        self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        // Дополнительно помечаем удалённые точки скрытыми в слое очистки,
        // чтобы они не вернулись при пересборке отображения.
        for &i in &rm {
            self.auto_plan.cleanup_hidden.insert(i);
            self.cleanup_hidden.insert(i);
        }
        self.auto_plan.cleanup_cloud = Some(idx);
        self.plan_lines_dirty = true;
        self.cloud_dirty = true;
        let removed = total.saturating_sub(self.full[idx].points.len());
        self.rebuild_display();
        self.has_unsaved_changes = true;
        self.is_modified = true;
        self.say(format!("Удалено точек: {}", removed));
    }

    /// Удаляет выделенные примитивы активного CAD-объекта.
    pub fn delete_selected_cad(&mut self) {
        let idx = self.active;
        if idx >= self.clouds.len() || idx >= self.full.len() { return; }
        if self.selected_cad_lines.is_empty() && self.selected_cad_texts.is_empty() { self.say("Нет выделенных объектов чертежа"); return; }
        let mut lines: std::collections::HashSet<usize> = self.selected_cad_lines.iter().copied().collect();
        let mut texts: std::collections::HashSet<usize> = self.selected_cad_texts.iter().copied().collect();
        lines.retain(|&i| i < self.full[idx].lines.len());
        texts.retain(|&i| i < self.full[idx].texts.len());
        let n_lines = lines.len();
        let n_texts = texts.len();
        let removed_lines: Vec<(usize, crate::data::point_cloud::CadLine, u16)> = self.full[idx].lines.iter().enumerate()
            .filter(|(i, _)| lines.contains(i))
            .map(|(i, l)| (i, *l, self.full[idx].line_layers.get(i).copied().unwrap_or(0)))
            .collect();
        let removed_texts: Vec<(usize, crate::data::point_cloud::CadText, u16)> = self.full[idx].texts.iter().enumerate()
            .filter(|(i, _)| texts.contains(i))
            .map(|(i, t)| (i, t.clone(), self.full[idx].text_layers.get(i).copied().unwrap_or(0)))
            .collect();
        self.record_cad_undo(idx, removed_lines, removed_texts, "Удаление объектов чертежа");
        for c in [&mut self.full[idx], &mut self.clouds[idx]] {
            let old_layers = std::mem::take(&mut c.line_layers);
            let old_text_layers = std::mem::take(&mut c.text_layers);
            let mut kept_layers = Vec::with_capacity(c.lines.len());
            let mut kept_text_layers = Vec::with_capacity(c.texts.len());
            let mut k = 0usize;
            c.lines.retain(|_| {
                let keep = !lines.contains(&k);
                if keep {
                    kept_layers.push(old_layers.get(k).copied().unwrap_or(0));
                }
                k += 1; keep
            });
            let mut kt = 0usize;
            c.texts.retain(|_| {
                let keep = !texts.contains(&kt);
                if keep {
                    kept_text_layers.push(old_text_layers.get(kt).copied().unwrap_or(0));
                }
                kt += 1; keep
            });
            c.line_layers = kept_layers;
            c.text_layers = kept_text_layers;
            c.recalc_bounds();
        }
        self.selected_cad_lines.clear();
        self.selected_cad_texts.clear();
        self.cad_lines_dirty = true;
        self.has_unsaved_changes = true;
        self.is_modified = true;
        self.say(format!("Удалено из чертежа: {} линий, {} подписей", n_lines, n_texts));
    }

    /// Имя файла с приставкой `_измененный` перед расширением (без дублирования).
    pub fn modified_file_name(name: &str, default_ext: &str) -> String {
        let p = Path::new(name);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or(default_ext);
        let stem = if stem.ends_with("_измененный") { stem.to_string() } else { format!("{}_измененный", stem) };
        format!("{}.{}", stem, ext)
    }

    /// Сохраняет видимые объекты сцены (перед выходом): видимые облака и/или CAD.
    pub fn save_visible_scene(&mut self) -> bool {
        let has_clouds = !self.clouds.is_empty();
        if !has_clouds { return true; }
        let safe_name = {
            let name = self.clouds.get(self.active).map(|c| c.name.clone()).unwrap_or_else(|| "scene".into());
            name.chars().map(|c| if "/:*?\"<>|".contains(c) { '_' } else { c }).collect::<String>()
        };
        let active_is_cad = self.clouds.get(self.active).map(|c| c.is_cad ||
            c.name.to_lowercase().ends_with(".dwg") || c.name.to_lowercase().ends_with(".dxf")).unwrap_or(false);
        let base = if active_is_cad {
            if self.is_modified {
                Self::modified_file_name(&safe_name, "dxf").replace(".dwg", ".dxf")
            } else {
                let stem = std::path::Path::new(&safe_name).file_stem().and_then(|s| s.to_str()).unwrap_or(&safe_name);
                format!("{}_visible.dxf", stem)
            }
        } else if self.is_modified {
            Self::modified_file_name(&safe_name, "las")
        } else {
            format!("{}_visible.las", safe_name)
        };
        let Some(path) = crate::platform_io::FileDialog::new()
            .set_file_name(base)
            .add_filter("LAS", &["las"])
            .add_filter("TXT (x y z r g b)", &["txt"])
            .add_filter("DXF", &["dxf"])
            .save_file() else { return false; };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("las").to_lowercase();
        let off = self.real_offset();
        let mut ok = true;
        if ext == "dxf" {
            let mut err = None;
            let mut total_lines = 0usize;
            for (i, c) in self.clouds.iter().enumerate() {
                if !self.visible.get(i).copied().unwrap_or(true) || c.lines.is_empty() && c.texts.is_empty() { continue; }
                let lines = self.visible_cad_lines(i);
                let mut line_layers = Vec::new();
                if c.line_layers.is_empty() {
                    line_layers = vec![0u16; lines.len()];
                } else {
                    for (k, _) in c.lines.iter().enumerate() {
                        let vis = self.cad_layer_visible.get(i);
                        let lay = c.line_layers.get(k).copied().unwrap_or(0);
                        if vis.map(|v| v.get(lay as usize).copied().unwrap_or(true)).unwrap_or(true) {
                            line_layers.push(lay);
                        }
                    }
                    if line_layers.len() != lines.len() { line_layers = vec![0u16; lines.len()]; }
                }
                let texts: Vec<_> = self.visible_cad_texts(i).into_iter().cloned().collect();
                total_lines += lines.len();
                let p = if self.clouds.len() == 1 { path.clone() } else {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("scene");
                    let ext2 = format!("_{}.dxf", i + 1);
                    path.with_file_name(format!("{}{}", stem, ext2))
                };
                if let Err(e) = crate::tools::exporter::export_cad_to_dxf(
                    &lines, &line_layers, &texts, &c.text_layers, &c.cad_layers,
                    self.real_offset(), &p,
                ) {
                    err = Some(e.to_string());
                }
            }
            if total_lines == 0 && self.clouds.iter().all(|c| c.lines.is_empty() && c.texts.is_empty()) {
                // fallback: export visible lines across all clouds (legacy)
                let lines: Vec<_> = self.clouds.iter().enumerate()
                    .filter(|(i, _)| self.visible.get(*i).copied().unwrap_or(true))
                    .flat_map(|(i, _)| self.visible_cad_lines(i))
                    .collect();
                match crate::tools::exporter::export_lines_to_dxf(&lines, &path) {
                    Ok(_) => self.say(format!("Сохранено {} линий в DXF: {}", lines.len(), path.display())),
                    Err(e) => { self.say(format!("Ошибка DXF: {}", e)); ok = false; }
                }
            } else if let Some(e) = err {
                self.say(format!("Ошибка DXF: {}", e)); ok = false;
            } else {
                self.say(format!("Сохранено в DXF: {}", path.display()));
            }
        } else if ext == "txt" {
            match (|| -> Result<usize, String> {
                let mut w = BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
                let mut n = 0usize;
                for (i, c) in self.clouds.iter().enumerate() {
                    if !self.visible.get(i).copied().unwrap_or(true) { continue; }
                    for p in &c.points {
                        writeln!(w, "{:.3} {:.3} {:.3} {} {} {}",
                            p.position[0] as f64 + off[0], p.position[1] as f64 + off[1], p.position[2] as f64 + off[2],
                            (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                            (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                            (p.color[2] * 255.0).clamp(0.0, 255.0) as u8).map_err(|e| e.to_string())?;
                        n += 1;
                    }
                }
                w.flush().map_err(|e| e.to_string())?;
                Ok(n)
            })() {
                Ok(n) => self.say(format!("Сохранено {} видимых точек в TXT: {}", n, path.display())),
                Err(e) => { self.say(format!("Ошибка TXT: {}", e)); ok = false; }
            }
        } else {
            // LAS: собираем видимые точки всех видимых облаков
            match (|| -> Result<usize, String> {
                let mut builder = las::Builder::from(las::Header::default());
                builder.version = las::Version::new(1, 2);
                builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
                builder.transforms.x.offset = off[0];
                builder.transforms.y.offset = off[1];
                builder.transforms.z.offset = off[2];
                builder.transforms.x.scale = 0.001;
                builder.transforms.y.scale = 0.001;
                builder.transforms.z.scale = 0.001;
                let header = builder.into_header().map_err(|e| e.to_string())?;
                let mut w = las::Writer::from_path(&path, header).map_err(|e| e.to_string())?;
                let mut n = 0usize;
                for (i, c) in self.clouds.iter().enumerate() {
                    if !self.visible.get(i).copied().unwrap_or(true) { continue; }
                    for p in &c.points {
                        let pt = las::Point {
                            x: p.position[0] as f64 + off[0],
                            y: p.position[1] as f64 + off[1],
                            z: p.position[2] as f64 + off[2],
                            color: Some(las::Color {
                                red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                                green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                                blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
                            }),
                            ..Default::default()
                        };
                        w.write(pt).map_err(|e| e.to_string())?;
                        n += 1;
                    }
                }
                w.close().map_err(|e| e.to_string())?;
                Ok(n)
            })() {
                Ok(n) => self.say(format!("Сохранено {} видимых точек в LAS: {}", n, path.display())),
                Err(e) => { self.say(format!("Ошибка LAS: {}", e)); ok = false; }
            }
        }
        ok
    }

    /// Модальное окно «Сохранить видимые объекты на экране перед выходом?».
    pub fn exit_prompt_modal(&mut self, ctx: &egui::Context) {
        if !self.exit_prompt.open { return; }
        egui::Window::new("Выход из программы")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Сохранить видимые объекты на экране перед выходом?")
                        .strong()
                        .size(16.0),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let save = egui::Button::new("Сохранить и выйти")
                        .fill(egui::Color32::from_rgb(40, 120, 70));
                    if ui.add(save).clicked() {
                        self.exit_prompt.choice = Some(crate::task_guard::ExitChoice::Save);
                    }
                    if ui.button("Не сохранять (Выйти)").clicked() {
                        self.exit_prompt.choice = Some(crate::task_guard::ExitChoice::DontSave);
                    }
                    if ui.button("Отмена").clicked() {
                        self.exit_prompt.choice = Some(crate::task_guard::ExitChoice::Cancel);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button("🧹 Очистить карты и выйти")
                        .on_hover_text("Удалить кэш тайлов (до 2 ГБ) и закрыть программу")
                        .clicked()
                    {
                        let _ = crate::map_tiles::cache::clear_all();
                        self.exit_prompt.choice = Some(crate::task_guard::ExitChoice::DontSave);
                    }
                });
                ui.add_space(6.0);
            });
    }

}

#[cfg(test)]
mod offset_tests {
    use super::*;

    #[test]
    fn shared_global_offset_aligns_all_formats() {
        let mut app = App::new();
        let mut dwg = PointCloud::new("cad".into());
        dwg.lines.push(crate::data::point_cloud::CadLine {
            start: [1000.0, 2000.0, -5.0],
            end: [1010.0, 2010.0, 5.0],
            color: [1.0, 1.0, 0.0],
        });
        dwg.recalc_bounds();
        app.add_cloud(dwg);
        assert!(app.global_offset.is_some());

        let mut cloud = PointCloud::new("las".into());
        cloud.origin = [1001.0, 2001.0, -4.0];
        cloud.points.push(Point { position: [0.0, 0.0, 0.0], color: [1.0; 3], intensity: 0.0 });
        cloud.recalc_bounds();
        app.add_cloud(cloud);

        let g = app.global_offset.unwrap();
        assert_eq!(g, DVec3::new(1005.0, 2005.0, 0.0));
        let to_d = |c: &PointCloud| {
            let o = DVec3::new(c.origin[0], c.origin[1], c.origin[2]);
            o + DVec3::new(c.center().x as f64, c.center().y as f64, c.center().z as f64)
        };
        let cad_center = to_d(&app.clouds[0]);
        let las_abs = to_d(&app.clouds[1]);
        assert!((cad_center.x - 1005.0).abs() < 1e-5 && (cad_center.y - 2005.0).abs() < 1e-5);
        assert!((las_abs.x - 1001.0).abs() < 1e-5 && (las_abs.y - 2001.0).abs() < 1e-5);

        app.remove_cloud(0);
        app.remove_cloud(0);
        assert!(app.global_offset.is_none());
    }
}
