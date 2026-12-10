#![allow(deprecated)]
pub mod color;
pub mod tools;
pub mod ui;
pub mod viewcube;
pub mod properties;
pub mod magnifier;
pub mod poly_markers;
pub mod help;
pub mod ui_overlays;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::{self, Receiver}};
use std::io::{BufWriter, Write};
use std::time::Instant;
use las::Write as LasWrite;
use glam::Vec3;
use crate::data::point_cloud::{Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::loaders::format_detect::{self, PointCloudFormat};
use crate::loaders::{las_laz, txt, e57, dxf, dwg};
use crate::tools::{wall_finder, exporter, classify, dtm, dxf_reader};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewCmd { Fit, FitCloud(usize), Top, Bottom, Front, Back, Left, Right, Iso }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool { Navigate, Measure, Select, Section }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorMode { Rgb, Bright, Height, Intensity, Mono }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ramp { Bgyr, Viridis, Gray, Thermal }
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
#[derive(Clone)]
pub struct LoadedPoly { pub name: String, pub pts: Vec<(f32, f32)> }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogLevel { Info, Ok, Warn }
#[derive(Clone)]
pub struct LogEntry { pub time: String, pub level: LogLevel, pub msg: String }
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
pub undo_stack: Vec<Vec<Point>>,
pub selection_dirty: bool,
pub measure_dirty: bool,
pub cloud_dirty: bool,
pub replan_all: bool,
pub show_state: bool,
pub show_legend: bool,
pub show_color_menu: bool,
pub color_mode: ColorMode,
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
pub(crate) load_rx: Option<Receiver<Result<PointCloud, String>>>,
pub temp_walls_ref: Option<Arc<Mutex<Vec<WallPolyline>>>>,
pub temp_status_ref: Option<Arc<Mutex<String>>>,
pub magnifier: magnifier::MagnifierState,
pub cursor_screen: Option<egui::Pos2>,
pub view_proj: [[f32; 4]; 4],
pub screen_size: [f32; 2],
pub section_axis: Option<SectionAxis>,
pub show_section_axis_dialog: bool,
pub show_plan_window: bool,
pub plan_height: f32,
pub plan_thin: bool,
pub plan_spacing: f32,
pub show_help: bool,
pub show_full_help: bool,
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
clouds: Vec::new(), full: Vec::new(), visible: Vec::new(), active: 0,
walls: Vec::new(), walls_visible: true, walls_dirty: false,
status_message: "Готов.".to_string(), is_loading: false, is_processing: false,
view_cmd: None, tool: Tool::Navigate, prev_tool: Tool::Navigate,
snap_enabled: true, snap_marker: None, ground_z: 0.0,
base_dir: PathBuf::from("."), cuts_dir: PathBuf::from("./viewer_cuts"),
autosave: true, tree_remove: None,
show_props: true, point_size: 1.0, round_points: false,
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
selection: Vec::new(), undo_stack: Vec::new(), selection_dirty: false, measure_dirty: false,
cloud_dirty: false, replan_all: false,
show_state: false, show_legend: true, show_color_menu: false,
color_mode: ColorMode::Rgb,
brightness: 1.0, saturation: 1.0,
applied_brightness: 1.0, applied_saturation: 1.0,
mono_colors: Vec::new(),
log: Vec::new(), show_log: false,
last_status: String::new(), start: Instant::now(),
shown_points: 0, cpu_usage: 0.0, mem_used: 0, mem_total: 0,
cursor_world: None, cursor_local: None,
is_classifying: false, classified: false, classes: Vec::new(),
class_counts: [0; 8], class_visible: [true; 8],
classify_params: crate::tools::classify::ClassifyParams::default(),
show_classify_settings: false,
view_yaw: 0.7, view_pitch: 0.5, pending_removals: Vec::new(),
show_splash: true, splash_start: Some(Instant::now()),
show_polyline_menu: false, polyline_menu_pos: None,
classify_rx: None, load_rx: None, temp_walls_ref: None, temp_status_ref: None,
magnifier: magnifier::MagnifierState::default(),
cursor_screen: None,
view_proj: [[0.0; 4]; 4],
screen_size: [1280.0, 720.0],
section_axis: Some(SectionAxis::Horizontal),
show_section_axis_dialog: false,
show_plan_window: false,
plan_height: 0.5,
plan_thin: false,
plan_spacing: 0.5,
show_help: false,
show_full_help: false,
}
}
pub fn say(&mut self, m: impl Into<String>) { self.status_message = m.into(); }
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
    builder.transforms.x.offset = cloud.origin[0];
    builder.transforms.y.offset = cloud.origin[1];
    builder.transforms.z.offset = cloud.origin[2];
    builder.transforms.x.scale = 0.001;
    builder.transforms.y.scale = 0.001;
    builder.transforms.z.scale = 0.001;
    let header = builder.into_header().map_err(|e| e.to_string())?;
    let mut w = las::Writer::from_path(&path, header).map_err(|e| e.to_string())?;
    for p in &cloud.points {
        let pt = las::Point {
            x: p.position[0] as f64 + cloud.origin[0],
            y: p.position[1] as f64 + cloud.origin[1],
            z: p.position[2] as f64 + cloud.origin[2],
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
    let origin = self.clouds.get(self.active).map(|c| c.origin).unwrap_or([0.0; 3]);
    let mut w = BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
    for p in &self.slice_points {
        writeln!(w, "{:.3} {:.3} {:.3} {} {} {}",
            p.t + origin[0] as f32, origin[1] as f32, p.z + origin[2] as f32,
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
pub fn request_load(&mut self, path: PathBuf) {
    if self.is_loading { self.say("Дождитесь загрузки..."); return; }
    self.is_loading = true;
    self.set_base_from(&path);
    self.say(format!("Загрузка: {}...", path.file_name().unwrap_or_default().to_string_lossy()));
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
                Some(Err("Поток загрузки завершился".to_string()))
            }
        }
    } else { None }
}
pub fn add_cloud(&mut self, cloud: PointCloud) -> (Vec3, f32) {
    let mut cloud = cloud;
    if !self.clouds.is_empty() && (cloud.bounds_max.z - cloud.bounds_min.z).abs() < 1e-3 {
        let dz = self.ground_z - cloud.bounds_min.z;
        for p in cloud.points.iter_mut() { p.position[2] += dz; }
        cloud.recalc_bounds();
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
    self.full.push(cloud.clone());
    self.clouds.push(cloud);
    self.visible.push(true);
    self.active = self.clouds.len() - 1;
    self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
    self.class_visible = [true; 8];
    (c, s)
}
pub fn center_active(&self) -> Option<(Vec3, f32)> {
    let c = self.clouds.get(self.active)?;
    Some((c.center(), c.size().length().max(1.0)))
}
pub fn fit_all_visible(&self) -> Option<(Vec3, f32)> {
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
    self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
    if self.clouds.is_empty() {
        self.active = 0;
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
    self.selection_dirty = true;
    self.hist_key = (usize::MAX, 0);
    self.say("Облако удалено из проекта");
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
    self.undo_push();
    let poly = self.cut_region();
    if poly.len() < 3 { self.say("Сначала постройте контур"); return; }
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
pub fn undo(&mut self) {
    if let Some(v) = self.undo_stack.pop() {
        let idx = self.active;
        self.full[idx].points = v;
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.say("Отменено");
    } else { self.say("Нечего отменять"); }
}
fn undo_push(&mut self) {
    self.undo_stack.push(self.full[self.active].points.clone());
    if self.undo_stack.len() > 3 { self.undo_stack.remove(0); }
}
pub fn crop_remove(&mut self) {
    if self.selection.is_empty() { return; }
    let idx = self.active;
    self.undo_push();
    let poly = self.cut_region();
    if poly.len() < 3 { self.say("Сначала постройте контур"); return; }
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
    let wr = Arc::new(Mutex::new(Vec::new()));
    let sr = Arc::new(Mutex::new(String::new()));
    let wc = Arc::clone(&wr); let sc = Arc::clone(&sr);
    std::thread::spawn(move || {
        let f = wall_finder::find_walls(&points, 0.1);
        let n = f.len();
        *wc.lock().unwrap() = f;
        *sc.lock().unwrap() = format!("Найдено стен: {}. Готово.", n);
    });
    self.temp_walls_ref = Some(wr);
    self.temp_status_ref = Some(sr);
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
pub fn export_active(&mut self) {
    let Some(c) = self.clouds.get(self.active) else { self.say("Нет облака для экспорта"); return; };
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(format!("{}_view", c.name))
        .add_filter("LAS", &["las"]).add_filter("LAZ", &["laz"]).add_filter("XYZ", &["xyz", "txt"])
        .save_file() else { return; };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("xyz").to_lowercase();
    let n = c.points.len();
    let res: Result<(), String> = if ext == "las" || ext == "laz" {
        (|| -> Result<(), String> {
            let mut builder = las::Builder::from(las::Header::default());
            builder.version = las::Version::new(1, 2);
            builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
            builder.transforms.x.offset = c.origin[0];
            builder.transforms.y.offset = c.origin[1];
            builder.transforms.z.offset = c.origin[2];
            builder.transforms.x.scale = 0.001;
            builder.transforms.y.scale = 0.001;
            builder.transforms.z.scale = 0.001;
            let header = builder.into_header().map_err(|e| e.to_string())?;
            let mut w = las::Writer::from_path(&path, header).map_err(|e| e.to_string())?;
            for p in &c.points {
                let pt = las::Point {
                    x: p.position[0] as f64 + c.origin[0],
                    y: p.position[1] as f64 + c.origin[1],
                    z: p.position[2] as f64 + c.origin[2],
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
                    p.position[0] as f64 + c.origin[0],
                    p.position[1] as f64 + c.origin[1],
                    p.position[2] as f64 + c.origin[2],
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
    let mut dlg = rfd::FileDialog::new().add_filter("GeoTIFF", &["tif", "tiff"]).set_file_name("plan.tif");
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
    let mut dlg = rfd::FileDialog::new().add_filter("LAS", &["las"]).set_file_name("plan.las");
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
    let mut dlg = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).set_file_name("plan.dxf");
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
    let mut dlg = rfd::FileDialog::new()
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
    builder.transforms.x.offset = cloud.origin[0];
    builder.transforms.y.offset = cloud.origin[1];
    builder.transforms.z.offset = cloud.origin[2];
    builder.transforms.x.scale = 0.001;
    builder.transforms.y.scale = 0.001;
    builder.transforms.z.scale = 0.001;
    let header = builder.into_header().map_err(|e| e.to_string())?;
    let mut w = las::Writer::from_path(path, header).map_err(|e| e.to_string())?;
    for p in &cloud.points {
        let pt = las::Point {
            x: p.position[0] as f64 + cloud.origin[0],
            y: p.position[1] as f64 + cloud.origin[1],
            z: p.position[2] as f64 + cloud.origin[2],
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
    let mut dlg = rfd::FileDialog::new()
        .set_file_name(format!("{}_выбор.las", name))
        .add_filter("LAS", &["las"]);
    if desktop.exists() { dlg = dlg.set_directory(&desktop); }
    let Some(path) = dlg.save_file() else { return; };
    match self.write_cloud_to(&nc, &path) {
        Ok(_) => self.say(format!("Экспортировано {} точек: {}", nc.points.len(), path.display())),
        Err(e) => self.say(format!("Ошибка экспорта: {}", e)),
    }
}
pub fn rebuild_display(&mut self) { self.cloud_dirty = true; }
pub(crate) fn cut_region(&self) -> Vec<(f32, f32)> {
    match &self.select_state {
        SelectState::Frame { a, b } => {
            let z = a.z.min(b.z);
            vec![(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)]
        }
        SelectState::Closed(v) if v.len() >= 3 => v.iter().map(|p| (p.x, p.y)).collect(),
        _ => Vec::new(),
    }
}
pub fn has_cut_region(&self) -> bool { self.cut_region().len() >= 3 }
fn make_cut(&mut self, inside: bool) {
    let poly = self.cut_region();
    if poly.len() < 3 { self.say("Сначала постройте рамку, контур или сечение"); return; }
    let idx = self.active;
    let (origin, src_name, total) = {
        let Some(c) = self.clouds.get(idx) else { return; };
        (c.origin, c.name.clone(), c.points.len())
    };
    let step = (total / 1_500_000).max(1);
    let mut new_pts: Vec<Point> = Vec::new();
    {
        let c = &self.clouds[idx];
        for p in c.points.iter().step_by(step) {
            let ins = dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly);
            if ins == inside { new_pts.push(*p); }
        }
    }
    let count = new_pts.len();
    if count == 0 { self.say("Вырезка пустая — внутри нет точек"); return; }
    self.section_counter += 1;
    let name = format!("{}_выр{}", src_name, self.section_counter);
    let mut nc = PointCloud::new(name.clone());
    nc.points = new_pts;
    nc.origin = origin;
    nc.recalc_bounds();
    let save_msg = if self.autosave {
        match self.write_cloud_file(&nc, &name) {
            Ok(path) => format!(" → сохранено {}", path.display()),
            Err(e) => format!(" (ошибка сохранения: {})", e),
        }
    } else { String::new() };
    self.add_cloud(nc);
    if idx < self.visible.len() { self.visible[idx] = false; }
    self.active = self.clouds.len() - 1;
    self.selection.clear(); self.select_points.clear();
    self.selection_dirty = true;
    self.say(format!("Создано выр{}: {} точек ({}){}",
        self.section_counter, count, if inside { "внутри" } else { "снаружи" }, save_msg));
}
pub fn cut_inside(&mut self) { self.make_cut(true); }
pub fn cut_outside(&mut self) { self.make_cut(false); }
pub fn recolor_all(&mut self) {
    self.applied_brightness = self.brightness;
    self.applied_saturation = self.saturation;
    self.cloud_dirty = true;
}
pub fn compute_select(&mut self) {
    self.select_points.clear();
    let idx = self.active;
    let Some(c) = self.clouds.get(idx) else { return; };
    let step = (c.points.len() / 1_200_000).max(1);
    match &self.select_state {
        SelectState::Frame { a, b } => {
            let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
            let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
            for (i, p) in c.points.iter().enumerate().step_by(step) {
                if p.position[0] >= x0 && p.position[0] <= x1
                    && p.position[1] >= y0 && p.position[1] <= y1 {
                    self.select_points.push(i);
                }
            }
        }
        SelectState::Closed(pts) if pts.len() >= 3 => {
            let poly: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
            for (i, p) in c.points.iter().enumerate().step_by(step) {
                if dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly) {
                    self.select_points.push(i);
                }
            }
        }
        _ => {}
    }
    self.selection = self.select_points.clone();
    self.selection_dirty = true;
}
pub fn set_select_mode(&mut self, m: SelectMode) {
    if self.select_mode != m {
        self.select_mode = m;
        self.reset_select();
    }
}
pub fn select_add_point(&mut self, p: Vec3) {
    match self.select_mode {
        SelectMode::Frame => {
            let first = match &self.select_state {
                SelectState::Drawing(v) if v.len() == 1 => Some(v[0]),
                _ => None,
            };
            if let Some(a) = first {
                self.select_state = SelectState::Frame { a, b: p };
                self.select_preview = None;
                self.select_preview_dirty = true;
                self.select_line_dirty = true;
                self.compute_select();
                self.say(format!("Выделено: {} точек", self.select_points.len()));
            } else {
                self.select_state = SelectState::Drawing(vec![p]);
                self.select_preview = Some((p, p));
                self.select_preview_dirty = true;
                self.select_line_dirty = true;
                self.say("Рамка: кликните второй угол");
            }
        }
        SelectMode::Polyline => {
            if matches!(self.select_state, SelectState::Closed(_)) { self.select_resume(); }
            match &mut self.select_state {
                SelectState::Drawing(v) => { v.push(p); }
                _ => { self.select_state = SelectState::Drawing(vec![p]); }
            }
            self.select_preview = Some((p, p));
            self.select_preview_dirty = true;
            self.select_line_dirty = true;
            let n = match &self.select_state { SelectState::Drawing(v) => v.len(), _ => 0 };
            self.say(format!("Полилиния: {} вершин. ПКМ — меню", n));
        }
        SelectMode::Dxf | SelectMode::MapPolyline => {}
    }
}
pub fn select_update_preview(&mut self, p: Vec3) {
    if let Some((a, _)) = self.select_preview {
        self.select_preview = Some((a, p));
        self.select_preview_dirty = true;
    }
}
pub fn select_undo_last(&mut self) {
    if let SelectState::Drawing(v) = &mut self.select_state {
        v.pop();
        self.select_preview = v.last().map(|&p| (p, p));
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
    }
}
pub fn select_close(&mut self) {
    let pts = match &self.select_state {
        SelectState::Drawing(v) => v.clone(),
        _ => return,
    };
    if pts.len() >= 3 {
        let mut closed = pts;
        closed.push(closed[0]);
        self.select_state = SelectState::Closed(closed);
    } else if pts.len() == 2 {
        self.select_state = SelectState::Frame { a: pts[0], b: pts[1] };
    } else {
        self.say("Нужно хотя бы 2 вершины");
        return;
    }
    self.select_preview = None;
    self.select_preview_dirty = true;
    self.select_line_dirty = true;
    self.compute_select();
    self.say(format!("Контур замкнут. Выделено: {} точек", self.select_points.len()));
}
pub fn select_resume(&mut self) {
    if let SelectState::Closed(v) = &self.select_state {
        let mut open = v.clone();
        if open.len() > 1 { open.pop(); }
        let last = open.last().copied();
        self.select_state = SelectState::Drawing(open);
        self.select_preview = last.map(|p| (p, p));
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
    }
}
pub fn select_cancel(&mut self) {
    self.reset_select();
    self.say("Выделение отменено");
}
pub fn select_load_dxf(&mut self, path: &Path) {
    let origin = self.clouds.get(self.active).map(|c| c.origin).unwrap_or([0.0; 3]);
    let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    match dxf_reader::read_lwpolylines(path) {
        Ok(polys) => {
            let total = polys.len();
            if total == 0 { self.say("В DXF нет замкнутых LWPOLYLINE"); return; }
            let mut biggest = 0usize;
            let mut biggest_n = 0usize;
            for (i, poly) in polys.into_iter().enumerate() {
                let n = poly.len();
                let local: Vec<(f32, f32)> = poly.iter()
                    .map(|(x, y)| (*x - origin[0] as f32, *y - origin[1] as f32))
                    .collect();
                self.loaded_polys.push(LoadedPoly {
                    name: format!("{} #{} ({} верш.)", fname, i + 1, n),
                    pts: local,
                });
                if n > biggest_n { biggest_n = n; biggest = self.loaded_polys.len() - 1; }
            }
            self.select_choose_loaded(biggest);
            self.say(format!("DXF: контуров {}, выделено {} точек", total, self.select_points.len()));
        }
        Err(e) => self.say(format!("Ошибка DXF: {}", e)),
    }
}
pub fn select_choose_loaded(&mut self, i: usize) {
    let Some(lp) = self.loaded_polys.get(i).cloned() else { return; };
    if lp.pts.len() < 2 { self.say("Контур вырожден"); return; }
    let z = self.clouds.get(self.active).map(|c| c.bounds_min.z).unwrap_or(0.0);
    let mut pts: Vec<Vec3> = lp.pts.iter().map(|(x, y)| Vec3::new(*x, *y, z)).collect();
    if pts.len() == 2 {
        self.select_state = SelectState::Frame { a: pts[0], b: pts[1] };
    } else {
        pts.push(pts[0]);
        self.select_state = SelectState::Closed(pts);
    }
    self.select_preview = None;
    self.select_preview_dirty = true;
    self.select_line_dirty = true;
    self.compute_select();
    self.say(format!("Контур «{}»: выделено {} точек", lp.name, self.select_points.len()));
}
pub fn section_start_frame(&mut self, p: Vec3) {
    self.section_state = SectionState::Drawing(vec![p]);
    self.section_preview = Some((p, p));
    self.section_preview_dirty = true;
    self.section_line_dirty = true;
    self.say("Сечение: кликните конец линии");
}
pub fn section_update_frame(&mut self, p: Vec3) {
    if let Some((a, _)) = self.section_preview {
        self.section_preview = Some((a, p));
        self.section_preview_dirty = true;
    }
}
pub fn section_finish_frame(&mut self, p: Vec3) {
    let start = match &self.section_state {
        SectionState::Drawing(v) if !v.is_empty() => v[0],
        _ => match self.section_preview { Some((a, _)) => a, None => return },
    };
    self.section_state = SectionState::Frame { a: start, b: p };
    if self.section_thickness <= 0.001 { self.section_thickness = 1.0; }
    self.section_preview = None;
    self.section_preview_dirty = true;
    self.section_line_dirty = true;
    self.sec_zoom = 1.0; self.sec_pan = [0.0, 0.0]; self.sec_rot = 0.0;
    self.compute_section();
    self.show_slice_window = true;
    self.say(format!("Сечение построено: {} точек", self.slice_points.len()));
}
pub fn section_cancel_frame(&mut self) {
    self.reset_section();
    self.say("Сечение отменено");
}
pub fn section_corners(&self) -> Option<[Vec3; 4]> {
    if let SectionState::Frame { a, b } = &self.section_state {
        let dx = b.x - a.x; let dy = b.y - a.y;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 { return None; }
        let (ux, uy) = (dx / len, dy / len);
        let (px, py) = (-uy, ux);
        let h = (self.section_thickness * 0.5).max(0.0005);
        let z = a.z.min(b.z);
        Some([
            Vec3::new(a.x + px * h, a.y + py * h, z),
            Vec3::new(b.x + px * h, b.y + py * h, z),
            Vec3::new(b.x - px * h, b.y - py * h, z),
            Vec3::new(a.x - px * h, a.y - py * h, z),
        ])
    } else { None }
}
pub fn compute_section(&mut self) {
    self.slice_points.clear();
    let (a, b) = match &self.section_state {
        SectionState::Frame { a, b } => (*a, *b),
        _ => return,
    };
    let dx = b.x - a.x; let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 { return; }
    let (ux, uy) = (dx / len, dy / len);
    let half = (self.section_thickness * 0.5).max(0.0005);
    let idx = self.active;
    let Some(c) = self.clouds.get(idx) else { return; };
    let step = (c.points.len() / 400_000).max(1);
    let axis = self.section_axis.unwrap_or(SectionAxis::Horizontal);
    for p in c.points.iter().step_by(step) {
        let vx = p.position[0] - a.x;
        let vy = p.position[1] - a.y;
        let t_along = vx * ux + vy * uy;
        if t_along < 0.0 || t_along > len { continue; }
        let px = vx - ux * t_along;
        let py = vy - uy * t_along;
        if (px * px + py * py).sqrt() > half { continue; }
        let t = match axis {
            SectionAxis::Horizontal => t_along,
            SectionAxis::X => p.position[0],
            SectionAxis::Y => p.position[1],
        };
        self.slice_points.push(crate::tools::slice::SlicePoint {
            t, z: p.position[2], color: p.color,
        });
        if self.slice_points.len() >= 200_000 { break; }
    }
}
pub fn set_section_thickness(&mut self, v: f32) {
    self.section_thickness = v.max(0.001);
    self.section_dirty = true;
    self.section_line_dirty = true;
}
pub fn save_section_profile(&mut self) {
    if self.slice_points.is_empty() { self.say("Сечение пустое — нечего сохранять"); return; }
    self.section_counter += 1;
    let name = format!("section{}", self.section_counter);
    match self.save_profile_file(&name) {
        Ok(path) => self.say(format!("Профиль сохранён: {}", path.display())),
        Err(e) => self.say(format!("Ошибка сохранения профиля: {}", e)),
    }
}
pub fn sec_add_pick(&mut self, t: f32, z: f32) {
    self.sec_picks.push([t, z]);
    if self.sec_picks.len() == 2 {
        let a = self.sec_picks[0];
        let b = self.sec_picks[1];
        let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        self.sec_measures.push((a, b));
        self.sec_picks.clear();
        self.say(format!("Сечение: расстояние {:.3} м", d));
    } else {
        self.say("Сечение: выберите вторую точку");
    }
}
pub fn sec_clear_measures(&mut self) {
    self.sec_measures.clear();
    self.sec_picks.clear();
    self.say("Измерения сечения очищены");
}
pub fn sec_reset_view(&mut self) {
    self.sec_zoom = 1.0; self.sec_pan = [0.0, 0.0]; self.sec_rot = 0.0;
}
}
