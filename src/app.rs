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
use crate::tools::{wall_finder, exporter, classify, dxf_reader};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewCmd { Fit, Top, Front, Iso }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool { Navigate, Measure, Select, Section }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColorMode { Rgb, Bright, Height, Intensity, Mono }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectMode { Frame, Polyline, Dxf, MapPolyline }

#[derive(Clone, PartialEq)]
pub enum SectionState { None, Drawing(Vec<Vec3>), Closed(Vec<Vec3>), Frame { a: Vec3, b: Vec3 } }

#[derive(Clone, PartialEq)]
pub enum SelectState { None, Drawing(Vec<Vec3>), Closed(Vec<Vec3>), Frame { a: Vec3, b: Vec3 } }

const MONO_PALETTE: [[f32; 3]; 6] = [
    [0.90, 0.90, 0.95], [0.30, 0.75, 1.00], [1.00, 0.65, 0.20],
    [0.55, 0.95, 0.45], [0.95, 0.45, 0.75], [1.00, 0.90, 0.30],
];

fn ramp(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t < 0.25 { let k = t / 0.25; [0.0, k, 1.0] }
    else if t < 0.5 { let k = (t - 0.25) / 0.25; [0.0, 1.0, 1.0 - k] }
    else if t < 0.75 { let k = (t - 0.5) / 0.25; [k, 1.0, 0.0] }
    else { let k = (t - 0.75) / 0.25; [1.0, 1.0 - k, 0.0] }
}

fn brighten(c: [f32; 3]) -> [f32; 3] {
    let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
    let mut o = [0.0f32; 3];
    for i in 0..3 { o[i] = ((l + (c[i] - l) * 1.7) * 1.45).clamp(0.0, 1.0); }
    o
}

/// 4 угла прямоугольника по диагонали (локальные координаты)
pub fn rect_corners(a: Vec3, b: Vec3) -> [Vec3; 4] {
    let z = a.z.min(b.z);
    [
        Vec3::new(a.x, a.y, z),
        Vec3::new(b.x, a.y, z),
        Vec3::new(b.x, b.y, z),
        Vec3::new(a.x, b.y, z),
    ]
}

pub struct App {
    pub clouds: Vec<PointCloud>,
    full: Vec<PointCloud>,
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
    prev_tool: Tool,

    // Сечение
    pub section_state: SectionState,
    pub section_thickness: f32,
    pub section_preview: Option<(Vec3, Vec3)>,
    pub section_preview_dirty: bool,
    pub section_line_dirty: bool,
    pub section_dirty: bool,
    pub slice_points: Vec<crate::tools::slice::SlicePoint>,
    pub show_slice_window: bool,
    pub section_counter: u32,

    // Выделение
    pub select_mode: SelectMode,
    pub select_state: SelectState,
    pub select_preview: Option<(Vec3, Vec3)>,
    pub select_preview_dirty: bool,
    pub select_line_dirty: bool,
    pub select_points: Vec<usize>,
    pub map_poly: Vec<(f32, f32)>,

    pub picks: Vec<Vec3>,
    pub measurements: Vec<(Vec3, Vec3)>,
    pub selection: Vec<usize>,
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
    applied_brightness: f32,
    applied_saturation: f32,
    pub mono_colors: Vec<[f32; 3]>,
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
    pub view_yaw: f32,
    pub view_pitch: f32,
    pub pending_removals: Vec<usize>,
    pub show_splash: bool,
    pub splash_start: Option<Instant>,
    pub show_polyline_menu: bool,
    pub polyline_menu_pos: Option<(f32, f32)>,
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
            clouds: Vec::new(), full: Vec::new(), visible: Vec::new(), active: 0,
            walls: Vec::new(), walls_visible: true, walls_dirty: false,
            status_message: "Готов.".to_string(), is_loading: false, is_processing: false,
            view_cmd: None, tool: Tool::Navigate, prev_tool: Tool::Navigate,
            section_state: SectionState::None, section_thickness: 0.5,
            section_preview: None, section_preview_dirty: false, section_line_dirty: false,
            section_dirty: false, slice_points: Vec::new(), show_slice_window: false,
            section_counter: 0,
            select_mode: SelectMode::Frame, select_state: SelectState::None,
            select_preview: None, select_preview_dirty: false, select_line_dirty: false,
            select_points: Vec::new(), map_poly: Vec::new(),
            picks: Vec::new(), measurements: Vec::new(),
            selection: Vec::new(), selection_dirty: false, measure_dirty: false,
            cloud_dirty: false, replan_all: false,
            show_state: false, show_legend: true, show_color_menu: false,
            color_mode: ColorMode::Rgb,
            brightness: 1.0, saturation: 1.0,
            applied_brightness: 1.0, applied_saturation: 1.0,
            mono_colors: Vec::new(), shown_points: 0,
            cpu_usage: 0.0, mem_used: 0, mem_total: 0,
            cursor_world: None, cursor_local: None,
            is_classifying: false, classified: false, classes: Vec::new(),
            class_counts: [0; 8], class_visible: [true; 8],
            view_yaw: 0.7, view_pitch: 0.5, pending_removals: Vec::new(),
            show_splash: true, splash_start: Some(Instant::now()),
            show_polyline_menu: false, polyline_menu_pos: None,
            classify_rx: None, load_rx: None, temp_walls_ref: None, temp_status_ref: None,
        }
    }

    // ================= ЗАГРУЗКА =================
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
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.load_rx = None; self.is_loading = false;
                    Some(Err("Поток загрузки завершился".to_string()))
                }
            }
        } else { None }
    }

    pub fn add_cloud(&mut self, cloud: PointCloud) -> (Vec3, f32) {
        let c = cloud.center(); let s = cloud.size().length().max(1.0);
        self.mono_colors.push(MONO_PALETTE[self.clouds.len() % MONO_PALETTE.len()]);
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

    pub fn remove_cloud(&mut self, i: usize) {
        if i >= self.clouds.len() { return; }
        self.pending_removals.push(i);
        self.clouds.remove(i);
        self.full.remove(i);
        self.visible.remove(i);
        if i < self.mono_colors.len() { self.mono_colors.remove(i); }
        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
        if self.clouds.is_empty() { self.active = 0; }
        else {
            if self.active >= self.clouds.len() { self.active = self.clouds.len() - 1; }
            self.rebuild_display();
        }
        self.selection.clear(); self.selection_dirty = true;
        self.status_message = "Облако удалено из проекта".to_string();
    }

    // ================= ЦВЕТ =================
    fn adjust(&self, c: [f32; 3]) -> [f32; 3] {
        let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
        let mut o = [0.0f32; 3];
        for i in 0..3 {
            let s = l + (c[i] - l) * self.saturation;
            o[i] = (s * self.brightness).clamp(0.0, 1.0);
        }
        o
    }

    fn rebuild_one(&mut self, idx: usize) {
        if idx >= self.full.len() || idx >= self.clouds.len() { return; }
        let classified = self.classified;
        let vis = self.class_visible;
        let mode = self.color_mode;
        let mc = self.mono_colors.get(idx).copied().unwrap_or([0.8, 0.8, 0.8]);
        let bright = self.brightness;
        let sat = self.saturation;
        let src = &self.full[idx];
        let zmin = src.bounds_min.z;
        let zspan = (src.bounds_max.z - zmin).max(0.001);
        let mut imax = 0.0f32;
        for p in src.points.iter() { if p.intensity > imax { imax = p.intensity; } }
        if imax <= 1e-6 { imax = 1.0; }

        let adjust = |c: [f32; 3]| -> [f32; 3] {
            let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
            let mut o = [0.0f32; 3];
            for i in 0..3 {
                let s = l + (c[i] - l) * sat;
                o[i] = (s * bright).clamp(0.0, 1.0);
            }
            o
        };

        let mut pts: Vec<Point> = Vec::with_capacity(src.points.len());
        for (i, p) in src.points.iter().enumerate() {
            let cl = if classified { self.classes.get(i).copied().unwrap_or(3) as usize } else { 0usize };
            if classified && cl < 8 && !vis[cl] { continue; }
            let base = if classified && cl < 8 { classify::CLASS_COLORS[cl] } else {
                match mode {
                    ColorMode::Rgb => p.color,
                    ColorMode::Bright => brighten(p.color),
                    ColorMode::Height => ramp((p.position[2] - zmin) / zspan),
                    ColorMode::Intensity => ramp((p.intensity / imax).clamp(0.0, 1.0)),
                    ColorMode::Mono => mc,
                }
            };
            pts.push(Point { position: p.position, color: adjust(base), intensity: p.intensity });
        }
        let origin = src.origin;
        let d = &mut self.clouds[idx];
        d.points = pts;
        d.origin = origin;
        d.recalc_bounds();
        self.cloud_dirty = true;
    }

    fn rebuild_display(&mut self) { let i = self.active; self.rebuild_one(i); }

    pub fn recolor_all(&mut self) {
        let n = self.full.len().min(self.clouds.len());
        for i in 0..n { self.rebuild_one(i); }
        self.cloud_dirty = false;
        self.replan_all = true;
        self.applied_brightness = self.brightness;
        self.applied_saturation = self.saturation;
        self.status_message = "Раскраска применена ко всем облакам".to_string();
    }

    // ================= ОБЩИЙ СБРОС ИНСТРУМЕНТА =================
    pub fn cancel_tool(&mut self) {
        self.select_state = SelectState::None;
        self.select_preview = None;
        self.select_points.clear();
        self.map_poly.clear();
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
        self.section_state = SectionState::None;
        self.section_preview = None;
        self.section_preview_dirty = true;
        self.section_line_dirty = true;
        self.show_polyline_menu = false;
        self.polyline_menu_pos = None;
        self.selection.clear();
        self.selection_dirty = true;
        self.tool = Tool::Navigate;
        self.prev_tool = Tool::Navigate;
        self.status_message = "Инструмент отменён. Режим просмотра.".to_string();
    }

    fn reset_select(&mut self) {
        self.select_state = SelectState::None;
        self.select_preview = None;
        self.select_points.clear();
        self.map_poly.clear();
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
        self.selection.clear();
        self.selection_dirty = true;
    }

    fn reset_section(&mut self) {
        self.section_state = SectionState::None;
        self.section_preview = None;
        self.section_preview_dirty = true;
        self.section_line_dirty = true;
        self.slice_points.clear();
        self.show_slice_window = false;
    }

    // ================= СЕЧЕНИЕ (рамка) =================
    pub fn section_start_frame(&mut self, p: Vec3) {
        self.section_state = SectionState::Drawing(vec![p]);
        self.section_preview = Some((p, p));
        self.section_preview_dirty = true;
        self.section_line_dirty = true;
        self.status_message = "Сечение: кликните второй угол рамки".to_string();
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
        if (start - p).length() < 0.05 {
            self.status_message = "Рамка слишком мала — кликните дальше".to_string();
            return;
        }
        self.section_state = SectionState::Frame { a: start, b: p };
        self.section_preview = None;
        self.section_preview_dirty = true;
        self.section_line_dirty = true;
        self.compute_section();
        self.show_slice_window = true;
        self.status_message = format!("Сечение построено: {} точек", self.slice_points.len());
    }

    pub fn section_cancel_frame(&mut self) {
        self.reset_section();
        self.status_message = "Сечение отменено".to_string();
    }

    /// Профиль по рамке или замкнутому контуру — в ЛОКАЛЬНЫХ координатах
    pub fn compute_section(&mut self) {
        self.slice_points.clear();
        let idx = self.active;
        let (xmin, xmax, ymin, ymax, ax_x, ax_y) = match &self.section_state {
            SectionState::Frame { a, b } => (
                a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y),
                (b.x - a.x).abs() >= (b.y - a.y).abs(), true,
            ),
            SectionState::Closed(pts) if pts.len() >= 3 => {
                let mut mn = Vec3::splat(f32::MAX);
                let mut mx = Vec3::splat(f32::MIN);
                for p in pts { mn = mn.min(*p); mx = mx.max(*p); }
                (mn.x, mx.x, mn.y, mx.y, (mx.x - mn.x) >= (mx.y - mn.y), false)
            }
            _ => return,
        };
        let poly: Vec<(f32, f32)> = if let SectionState::Closed(pts) = &self.section_state {
            pts.iter().map(|p| (p.x, p.y)).collect()
        } else { Vec::new() };

        let Some(c) = self.clouds.get(idx) else { return; };
        let step = (c.points.len() / 300_000).max(1);
        for p in c.points.iter().step_by(step) {
            let x = p.position[0]; let y = p.position[1];
            let inside = if poly.is_empty() {
                x >= xmin && x <= xmax && y >= ymin && y <= ymax
            } else {
                dxf_reader::point_in_polygon_2d(x, y, &poly)
            };
            if !inside { continue; }
            let t = if ax_x { x - xmin } else { y - ymin };
            self.slice_points.push(crate::tools::slice::SlicePoint {
                t, z: p.position[2], color: p.color,
            });
            if self.slice_points.len() >= 120_000 { break; }
        }
        let _ = ax_y;
    }

    // ================= ВЫДЕЛЕНИЕ =================
    pub fn set_select_mode(&mut self, m: SelectMode) {
        if self.select_mode != m {
            self.select_mode = m;
            self.reset_select();
        }
    }

    /// Единая точка входа для ЛКМ в режиме выделения (локальные координаты)
    pub fn select_add_point(&mut self, p: Vec3) {
        match self.select_mode {
            SelectMode::Frame => {
                let first = match &self.select_state {
                    SelectState::Drawing(v) if v.len() == 1 => Some(v[0]),
                    _ => None,
                };
                if let Some(a) = first {
                    if (a - p).length() < 0.05 {
                        self.status_message = "Рамка слишком мала".to_string();
                        return;
                    }
                    self.select_state = SelectState::Frame { a, b: p };
                    self.select_preview = None;
                    self.select_preview_dirty = true;
                    self.select_line_dirty = true;
                    self.compute_select();
                    self.status_message = format!("Выделено: {} точек", self.select_points.len());
                } else {
                    self.select_state = SelectState::Drawing(vec![p]);
                    self.select_preview = Some((p, p));
                    self.select_preview_dirty = true;
                    self.select_line_dirty = true;
                    self.status_message = "Рамка: кликните второй угол".to_string();
                }
            }
            SelectMode::Polyline => {
                match &mut self.select_state {
                    SelectState::Drawing(v) => { v.push(p); }
                    _ => { self.select_state = SelectState::Drawing(vec![p]); }
                }
                self.select_preview = Some((p, p));
                self.select_preview_dirty = true;
                self.select_line_dirty = true;
                let n = match &self.select_state { SelectState::Drawing(v) => v.len(), _ => 0 };
                self.status_message = format!("Полилиния: {} точек. ПКМ — меню", n);
            }
            SelectMode::MapPolyline | SelectMode::Dxf => {}
        }
    }

    pub fn select_update_preview(&mut self, p: Vec3) {
        if self.select_preview.is_some() {
            let a = self.select_preview.unwrap().0;
            self.select_preview = Some((a, p));
            self.select_preview_dirty = true;
        }
    }

    pub fn select_undo_last(&mut self) {
        if let SelectState::Drawing(v) = &mut self.select_state {
            v.pop();
            if let Some(&last) = v.last() { self.select_preview = Some((last, last)); }
            else { self.select_preview = None; }
            self.select_preview_dirty = true;
            self.select_line_dirty = true;
        }
    }

    pub fn select_close(&mut self) {
        if let SelectState::Drawing(v) = &self.select_state {
            if v.len() >= 3 {
                let mut closed = v.clone();
                closed.push(v[0]);
                self.select_state = SelectState::Closed(closed);
                self.select_preview = None;
                self.select_preview_dirty = true;
                self.select_line_dirty = true;
                self.compute_select();
                self.status_message = format!("Контур замкнут. Выделено: {} точек", self.select_points.len());
            } else {
                self.status_message = "Нужно минимум 3 точки".to_string();
            }
        }
    }

    pub fn select_resume(&mut self) {
        if let SelectState::Closed(v) = &self.select_state {
            let mut open = v.clone();
            open.pop();
            let last = open.last().copied();
            self.select_state = SelectState::Drawing(open);
            self.select_preview = last.map(|p| (p, p));
            self.select_preview_dirty = true;
            self.select_line_dirty = true;
        }
    }

    pub fn select_cancel(&mut self) {
        self.reset_select();
        self.status_message = "Выделение отменено".to_string();
    }

    pub fn select_load_dxf(&mut self, path: &Path) {
        let origin = self.clouds.get(self.active).map(|c| c.origin).unwrap_or([0.0; 3]);
        match dxf_reader::read_lwpolylines(path) {
            Ok(polys) => {
                if let Some(poly) = polys.into_iter().max_by_key(|p| p.len()) {
                    let n = poly.len();
                    let mut pts: Vec<Vec3> = poly.iter()
                        .map(|(x, y)| Vec3::new(*x - origin[0] as f32, *y - origin[1] as f32, 0.0))
                        .collect();
                    if let Some(&f) = pts.first() { pts.push(f); }
                    self.select_state = SelectState::Closed(pts);
                    self.select_preview = None;
                    self.select_preview_dirty = true;
                    self.select_line_dirty = true;
                    self.compute_select();
                    self.status_message = format!("DXF: {} вершин, выделено {} точек", n, self.select_points.len());
                }
            }
            Err(e) => self.status_message = format!("Ошибка DXF: {}", e),
        }
    }

    pub fn compute_select(&mut self) {
        self.select_points.clear();
        let idx = self.active;
        let Some(c) = self.clouds.get(idx) else { return; };
        let step = (c.points.len() / 800_000).max(1);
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

    // ---- Карта (2D вид сверху) ----
    pub fn map_add_vertex(&mut self, x: f32, y: f32) {
        self.map_poly.push((x, y));
        self.status_message = format!("Карта: {} вершин", self.map_poly.len());
    }

    pub fn map_undo(&mut self) { self.map_poly.pop(); }

    pub fn map_clear(&mut self) {
        self.map_poly.clear();
        self.reset_select();
        self.status_message = "Карта очищена".to_string();
    }

    pub fn map_close(&mut self) {
        if self.map_poly.len() < 3 {
            self.status_message = "Нужно минимум 3 вершины".to_string();
            return;
        }
        let z = self.clouds.get(self.active).map(|c| c.bounds_min.z).unwrap_or(0.0);
        let mut pts: Vec<Vec3> = self.map_poly.iter().map(|(x, y)| Vec3::new(*x, *y, z)).collect();
        pts.push(pts[0]);
        self.select_state = SelectState::Closed(pts);
        self.select_line_dirty = true;
        self.compute_select();
        self.status_message = format!("Контур с карты замкнут. Выделено: {} точек", self.select_points.len());
    }

    // ================= ВЫРЕЗКА =================
    fn cut_region(&self) -> Vec<(f32, f32)> {
        match &self.select_state {
            SelectState::Frame { a, b } => rect_corners(*a, *b).iter().map(|p| (p.x, p.y)).collect(),
            SelectState::Closed(v) => v.iter().map(|p| (p.x, p.y)).collect(),
            _ => match &self.section_state {
                SectionState::Frame { a, b } => rect_corners(*a, *b).iter().map(|p| (p.x, p.y)).collect(),
                SectionState::Closed(v) => v.iter().map(|p| (p.x, p.y)).collect(),
                _ => Vec::new(),
            },
        }
    }

    pub fn has_cut_region(&self) -> bool { self.cut_region().len() >= 3 }

    fn make_cut(&mut self, inside: bool) {
        let poly = self.cut_region();
        if poly.len() < 3 {
            self.status_message = "Сначала постройте рамку или контур".to_string();
            return;
        }
        let idx = self.active;
        let (src_pts, origin, src_name) = {
            let Some(c) = self.clouds.get(idx) else { return; };
            (c.points.clone(), c.origin, c.name.clone())
        };
        self.section_counter += 1;
        let name = format!("{}_выр{}", src_name, self.section_counter);
        let step = (src_pts.len() / 1_000_000).max(1);
        let new_pts = if inside {
            crate::tools::polygon_ops::cut_inside(&src_pts, &poly, step)
        } else {
            crate::tools::polygon_ops::cut_outside(&src_pts, &poly, step)
        };
        let count = new_pts.len();
        let mut nc = PointCloud::new(name);
        nc.points = new_pts;
        nc.origin = origin;
        nc.recalc_bounds();
        self.add_cloud(nc);
        if self.clouds.len() >= 2 { self.visible[idx] = false; }
        self.active = self.clouds.len() - 1;
        self.selection.clear();
        self.selection_dirty = true;
        self.status_message = format!(
            "Создано выр{}: {} точек ({})",
            self.section_counter, count, if inside { "внутри" } else { "снаружи" }
        );
    }

    pub fn cut_inside(&mut self) { self.make_cut(true); }
    pub fn cut_outside(&mut self) { self.make_cut(false); }

    // ================= ОБРЕЗКА ПО ВЫДЕЛЕНИЮ =================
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
        let new: Vec<Point> = self.selection.iter()
            .filter_map(|&i| self.clouds[idx].points.get(i).copied()).collect();
        self.full[idx].points = new;
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.status_message = "Оставлено только выделенное".to_string();
    }

    pub fn crop_remove(&mut self) {
        if self.selection.is_empty() { return; }
        let idx = self.active;
        let n = self.full[idx].points.len();
        let mut mask = vec![false; n];
        for &i in &self.selection { if i < mask.len() { mask[i] = true; } }
        let mut k = 0;
        self.full[idx].points.retain(|_| { let keep = !mask.get(k).copied().unwrap_or(false); k += 1; keep });
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.status_message = "Выделенное удалено".to_string();
    }

    // ================= ЭКСПОРТ =================
    pub fn export_active(&mut self) {
        let Some(c) = self.clouds.get(self.active) else {
            self.status_message = "Нет облака для экспорта".to_string(); return;
        };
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
        self.status_message = match res {
            Ok(_) => format!("Экспортировано {} точек в {}", n, ext.to_uppercase()),
            Err(e) => format!("Ошибка экспорта: {}", e),
        };
    }

    // ================= ИЗМЕРЕНИЯ =================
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

    // ================= АНАЛИЗ =================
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
        let c = &self.full[self.active];
        let points = c.points.clone();
        let mn = [c.bounds_min.x, c.bounds_min.y, c.bounds_min.z];
        let mx = [c.bounds_max.x, c.bounds_max.y, c.bounds_max.z];
        let (tx, rx) = mpsc::channel();
        self.classify_rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(classify::classify(&points, mn, mx)); });
    }

    pub fn apply_classes(&mut self, classes: Vec<u8>) {
        let mut counts = [0u64; 8];
        for cl in &classes { let k = *cl as usize; if k < 8 { counts[k] += 1; } }
        self.classes = classes;
        self.class_counts = counts;
        self.classified = true;
        self.class_visible = [true; 8];
        self.rebuild_display();
        self.status_message = "Классификация завершена".to_string();
    }

    fn swatch(ui: &mut egui::Ui, color: egui::Color32) {
        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, color);
    }

    fn class_color(k: usize) -> egui::Color32 {
        let c = classify::CLASS_COLORS[k];
        egui::Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
    }

    // ================= UI =================
    pub fn ui(&mut self, ctx: &egui::Context) {
        if self.show_splash {
            let elapsed = self.splash_start.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
            if elapsed < 2.0 {
                let sr = ctx.screen_rect();
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("splash")));
                painter.rect_filled(sr, 0.0, egui::Color32::from_rgb(10, 10, 15));
                let font = egui::FontId::proportional(72.0);
                let galley = ctx.fonts(|f| f.layout_no_wrap("АртЁм!".to_string(), font, egui::Color32::from_rgb(255, 200, 50)));
                let pos = egui::pos2(sr.center().x - galley.size().x * 0.5, sr.center().y - galley.size().y * 0.5);
                painter.galley(pos, galley, egui::Color32::WHITE);
                ctx.request_repaint();
                return;
            } else { self.show_splash = false; }
        }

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

        // Смена инструмента — сброс состояний
        if self.tool != self.prev_tool {
            self.reset_select();
            self.reset_section();
            self.show_polyline_menu = false;
            self.prev_tool = self.tool;
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("📂 Открыть").on_hover_text("Загрузить облако точек или CAD").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Cloud/CAD", &["las","laz","e57","txt","dxf","dwg"]).pick_file() {
                        self.request_load(p);
                    }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Стены").on_hover_text("Найти стены в активном облаке").clicked() { self.start_wall_detection(); }
                });
                ui.add_enabled_ui(!self.is_classifying && !self.clouds.is_empty(), |ui| {
                    if ui.button("🏷 Классификация").on_hover_text("7 классов").clicked() { self.start_classification(); }
                });
                if ui.button("💾 DXF").on_hover_text("Экспорт стен в DXF").clicked() {
                    if self.walls.is_empty() { self.status_message = "Нет стен!".to_string(); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf")
                        .add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) {
                            Ok(_) => self.status_message = "DXF сохранён".to_string(),
                            Err(e) => self.status_message = format!("Ошибка: {}", e),
                        }
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация")
                    .on_hover_text("ЛКМ вращение, ПКМ панорама, колесо зум/полёт");
                ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерить")
                    .on_hover_text("2 клика по точкам — расстояние");
                ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить")
                    .on_hover_text("Рамка / полилиния / DXF / карта");
                ui.selectable_value(&mut self.tool, Tool::Section, "📐 Сечение")
                    .on_hover_text("Рамка на облаке → профиль во втором окне");
                ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                    if ui.button("✂ Оставить").on_hover_text("Оставить только выделенные точки").clicked() { self.crop_keep(); }
                    if ui.button("🗑 Удалить").on_hover_text("Удалить выделенные точки").clicked() { self.crop_remove(); }
                });
                ui.add_enabled_ui(self.has_cut_region(), |ui| {
                    if ui.button("🟢 Вырезать внутри").on_hover_text("Новое облако выр+N из точек внутри").clicked() { self.cut_inside(); }
                    if ui.button("🔴 Вырезать снаружи").on_hover_text("Новое облако выр+N из точек снаружи").clicked() { self.cut_outside(); }
                });
                ui.separator();
                if ui.button("Вписать").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изо").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
                ui.separator();
                if ui.button("🎨 Раскраска").on_hover_text("Режимы цвета + ползунки яркости/насыщенности").clicked() {
                    self.show_color_menu = !self.show_color_menu;
                }
                if ui.button("📊 Состояние").clicked() { self.show_state = !self.show_state; }
                if ui.button("🗂 Легенда").clicked() { self.show_legend = !self.show_legend; }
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
                    let resp = ui.selectable_label(self.active == i, n);
                    if resp.clicked() && self.active != i {
                        self.active = i;
                        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
                        self.reset_select();
                        self.reset_section();
                        self.rebuild_display();
                    }
                    resp.context_menu(|ui| {
                        if ui.button("🗑 Удалить").clicked() { self.remove_cloud(i); ui.close_menu(); }
                        if ui.button("💾 Экспорт текущего отображения").clicked() {
                            self.active = i; self.export_active(); ui.close_menu();
                        }
                    });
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
                    for k in 1..8 { ui.label(format!("{}: {}", classify::CLASS_NAMES[k], self.class_counts[k])); }
                }
            });
        }

        // ---------- РАСКРАСКА + ПОЛЗУНКИ ----------
        if self.show_color_menu {
            let mut open = true;
            let mut dragging = false;
            egui::Window::new("Раскраска")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 430.0)).default_size(egui::vec2(270.0, 260.0))
                .show(ctx, |ui| {
                    let mut changed = false;
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Rgb, "В цвете (RGB)").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Bright, "Яркий цвет").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Height, "По высоте (Z)").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Intensity, "По интенсивности").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Mono, "Монохром").changed();
                    ui.separator();
                    let r1 = ui.add(egui::Slider::new(&mut self.brightness, 0.2..=3.0).text("Яркость"));
                    let r2 = ui.add(egui::Slider::new(&mut self.saturation, 0.0..=3.0).text("Насыщенность"));
                    dragging = r1.dragged() || r2.dragged();
                    if ui.button("Сбросить ползунки").clicked() {
                        self.brightness = 1.0; self.saturation = 1.0; changed = true;
                    }
                    if self.color_mode == ColorMode::Mono {
                        ui.separator();
                        for i in 0..self.clouds.len() {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(self.clouds[i].name.clone()).weak());
                                if let Some(c) = self.mono_colors.get_mut(i) {
                                    if ui.color_edit_button_rgb(c).changed() { changed = true; }
                                }
                            });
                        }
                    }
                    if changed { self.recolor_all(); }
                });
            self.show_color_menu = open;
            if !dragging && ((self.brightness - self.applied_brightness).abs() > 1e-3
                || (self.saturation - self.applied_saturation).abs() > 1e-3) {
                self.recolor_all();
            }
        }

        // ---------- РЕЖИМ ВЫДЕЛЕНИЯ ----------
        if self.tool == Tool::Select {
            let mut open = true;
            egui::Window::new("Выделение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 150.0)).default_size(egui::vec2(270.0, 230.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Режим:").strong());
                    if ui.radio_value(&mut self.select_mode, SelectMode::Frame, "1. Рамка")
                        .on_hover_text("2 клика — прямоугольник").changed() { self.reset_select(); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Polyline, "2. Полилиния")
                        .on_hover_text("ЛКМ — вершины, ПКМ — меню").changed() { self.reset_select(); }
                    if ui.radio_value(&mut self.select_mode, SelectMode::Dxf, "3. Загрузить DXF")
                        .on_hover_text("Замкнутая LWPOLYLINE").changed() {
                        self.reset_select();
                        if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() {
                            self.select_load_dxf(&p);
                        }
                    }
                    if ui.radio_value(&mut self.select_mode, SelectMode::MapPolyline, "4. Полилиния на карте")
                        .on_hover_text("Рисование контура на виде сверху").changed() { self.reset_select(); }
                    ui.separator();
                    match self.select_mode {
                        SelectMode::Frame => { ui.label("ЛКМ: 1-й угол, затем 2-й угол"); }
                        SelectMode::Polyline => {
                            let n = match &self.select_state { SelectState::Drawing(v) => v.len(), SelectState::Closed(v) => v.len(), _ => 0 };
                            ui.label(format!("Вершин: {}", n));
                            ui.horizontal(|ui| {
                                if ui.button("✓ Замкнуть").clicked() { self.select_close(); }
                                if ui.button("↶ Отменить точку").clicked() { self.select_undo_last(); }
                            });
                            if ui.button("✖ Сбросить контур").clicked() { self.select_cancel(); }
                        }
                        SelectMode::Dxf => {
                            if ui.button("📂 Выбрать DXF...").clicked() {
                                if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() {
                                    self.select_load_dxf(&p);
                                }
                            }
                        }
                        SelectMode::MapPolyline => { ui.label("Рисуйте контур в окне «Карта»"); }
                    }
                    ui.separator();
                    ui.label(format!("Выделено точек: {}", self.select_points.len()));
                });
            if !open { self.cancel_tool(); }
        }

        // ---------- КАРТА (вид сверху) ----------
        if self.tool == Tool::Select && self.select_mode == SelectMode::MapPolyline {
            let mut open = true;
            let bmin = self.clouds.get(self.active).map(|c| c.bounds_min).unwrap_or(Vec3::ZERO);
            let bmax = self.clouds.get(self.active).map(|c| c.bounds_max).unwrap_or(Vec3::ONE);
            egui::Window::new("Карта")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(620.0, 150.0)).default_size(egui::vec2(520.0, 560.0))
                .show(ctx, |ui| {
                    ui.label("ЛКМ по карте — вершина контура");
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(480.0, 440.0), egui::Sense::click());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(18, 18, 22));
                    let sx = (bmax.x - bmin.x).max(0.01);
                    let sy = (bmax.y - bmin.y).max(0.01);
                    let scale = (rect.width() / sx).min(rect.height() / sy);
                    let ox = rect.left() + (rect.width() - sx * scale) * 0.5;
                    let oy = rect.bottom() - (rect.height() - sy * scale) * 0.5;
                    let to_screen = |x: f32, y: f32| egui::pos2(ox + (x - bmin.x) * scale, oy - (y - bmin.y) * scale);

                    if let Some(c) = self.clouds.get(self.active) {
                        let step = (c.points.len() / 25_000).max(1);
                        for p in c.points.iter().step_by(step) {
                            let s = to_screen(p.position[0], p.position[1]);
                            painter.rect_filled(egui::Rect::from_center_size(s, egui::vec2(1.0, 1.0)), 0.0,
                                egui::Color32::from_rgb(90, 90, 100));
                        }
                    }
                    if self.map_poly.len() >= 2 {
                        for i in 0..self.map_poly.len() - 1 {
                            let a = to_screen(self.map_poly[i].0, self.map_poly[i].1);
                            let b = to_screen(self.map_poly[i + 1].0, self.map_poly[i + 1].1);
                            painter.line_segment([a, b], egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0, 255, 255)));
                        }
                    }
                    for &(x, y) in &self.map_poly {
                        painter.circle_filled(to_screen(x, y), 3.5, egui::Color32::from_rgb(255, 200, 0));
                    }
                    if resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let x = bmin.x + (pos.x - ox) / scale;
                            let y = bmin.y + (oy - pos.y) / scale;
                            self.map_add_vertex(x, y);
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("✓ Замкнуть и выделить").clicked() { self.map_close(); }
                        if ui.button("↶ Отменить вершину").clicked() { self.map_undo(); }
                        if ui.button("✖ Очистить").clicked() { self.map_clear(); }
                    });
                    ui.label(format!("Вершин: {}   Выделено: {}", self.map_poly.len(), self.select_points.len()));
                });
            if !open { self.cancel_tool(); }
        }

        // ---------- СЕЧЕНИЕ ----------
        if self.tool == Tool::Section {
            let mut open = true;
            egui::Window::new("Сечение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(620.0, 150.0)).default_size(egui::vec2(300.0, 190.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Рамка сечения").strong());
                    ui.label("ЛКМ — 1-й угол рамки");
                    ui.label("ЛКМ — 2-й угол → профиль");
                    ui.label("ПКМ — отменить");
                    ui.separator();
                    let n = self.slice_points.len();
                    ui.label(format!("Точек в сечении: {}", n));
                    if ui.button("🔄 Новое сечение").clicked() { self.reset_section(); }
                    if n > 0 && ui.button("📈 Показать профиль").clicked() { self.show_slice_window = true; }
                });
            if !open { self.cancel_tool(); }
        }

        // ---------- КОНТЕКСТНОЕ МЕНЮ ПОЛИЛИНИИ (ПКМ) ----------
        if self.show_polyline_menu {
            if let Some((mx, my)) = self.polyline_menu_pos {
                let mut open = true;
                egui::Window::new("Полилиния")
                    .open(&mut open).movable(false).collapsible(false).title_bar(true)
                    .fixed_pos(egui::pos2(mx, my)).default_size(egui::vec2(210.0, 160.0))
                    .show(ctx, |ui| {
                        if ui.button("✓ Закончить (замкнуть)").clicked() { self.select_close(); self.show_polyline_menu = false; }
                        if ui.button("⟳ Продолжить рисовать").clicked() { self.select_resume(); self.show_polyline_menu = false; }
                        if ui.button("↶ Отменить последнюю").clicked() { self.select_undo_last(); self.show_polyline_menu = false; }
                        if ui.button("✖ Отменить выделенное").clicked() { self.select_cancel(); self.show_polyline_menu = false; }
                    });
                if !open {
                    self.show_polyline_menu = false;
                    self.polyline_menu_pos = None;
                    self.cancel_tool();
                }
            } else {
                self.show_polyline_menu = false;
            }
        }

        // ---------- ПРОФИЛЬ СЕЧЕНИЯ (второе окно) ----------
        if self.show_slice_window {
            let mut open = true;
            egui::Window::new("Профиль сечения")
                .open(&mut open).movable(true).collapsible(true).resizable(true)
                .default_pos(egui::pos2(120.0, 120.0)).default_size(egui::vec2(660.0, 430.0))
                .show(ctx, |ui| {
                    ui.label(format!("Точек: {}", self.slice_points.len()));
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(620.0, 340.0), egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 20, 25));
                    if self.slice_points.len() >= 2 {
                        let mut t_min = f32::MAX; let mut t_max = f32::MIN;
                        let mut z_min = f32::MAX; let mut z_max = f32::MIN;
                        for p in &self.slice_points {
                            t_min = t_min.min(p.t); t_max = t_max.max(p.t);
                            z_min = z_min.min(p.z); z_max = z_max.max(p.z);
                        }
                        let t_span = (t_max - t_min).max(0.01);
                        let z_span = (z_max - z_min).max(0.01);
                        let stride = (self.slice_points.len() / 20_000).max(1);
                        for p in self.slice_points.iter().step_by(stride) {
                            let x = rect.left() + 4.0 + ((p.t - t_min) / t_span) * (rect.width() - 8.0);
                            let y = rect.bottom() - 4.0 - ((p.z - z_min) / z_span) * (rect.height() - 8.0);
                            painter.rect_filled(
                                egui::Rect::from_center_size(egui::pos2(x, y), egui::vec2(1.6, 1.6)), 0.0,
                                egui::Color32::from_rgb(
                                    (p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
                                    (p.color[2] * 255.0).clamp(0.0, 255.0) as u8));
                        }
                        ui.label(format!("Дистанция: {:.2}–{:.2} м | Высота: {:.2}–{:.2} м", t_min, t_max, z_min, z_max));
                    } else {
                        ui.label("Постройте рамку сечения (2 клика ЛКМ по облаку)");
                    }
                });
            self.show_slice_window = open;
        }

        // ---------- ЛЕГЕНДА ----------
        if self.show_legend {
            let mut open = true;
            egui::Window::new("Легенда")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(300.0, 96.0)).default_size(egui::vec2(260.0, 300.0))
                .show(ctx, |ui| {
                    if self.classified {
                        ui.label(egui::RichText::new("Классы (чекбокс = видимость)").strong());
                        let mut changed = false;
                        for k in 1..8 {
                            ui.horizontal(|ui| {
                                Self::swatch(ui, Self::class_color(k));
                                if ui.checkbox(&mut self.class_visible[k],
                                    format!("{} ({})", classify::CLASS_NAMES[k], self.class_counts[k])).changed() { changed = true; }
                            });
                        }
                        if changed { self.rebuild_display(); }
                        ui.separator();
                    } else {
                        let mname = match self.color_mode {
                            ColorMode::Rgb => "Облако (RGB)", ColorMode::Bright => "Облако (яркий)",
                            ColorMode::Height => "Высота (Z)", ColorMode::Intensity => "Интенсивность",
                            ColorMode::Mono => "Монохром",
                        };
                        ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(200, 200, 200)); ui.label(mname); });
                    }
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 204, 0)); ui.checkbox(&mut self.walls_visible, "Стены"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(0, 255, 255)); ui.label("Выделение"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 0, 255)); ui.label("Измерения"); });
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(51, 255, 102)); ui.label("Рамка сечения"); });
                    ui.separator();
                    if let Some(c) = self.clouds.get(self.active) {
                        ui.label(format!("Активное: {}", c.name));
                        ui.label(format!("Точек: {}", c.points.len()));
                    }
                });
            self.show_legend = open;
        }

        // ---------- КООРДИНАТЫ ----------
        {
            let text = match self.cursor_world {
                Some([x, y, z]) => format!("X: {:.3}   Y: {:.3}   Z: {:.3}", x, y, z),
                None => "Курсор вне облака".to_string(),
            };
            let font = egui::FontId::monospace(14.0);
            let sr = ctx.screen_rect();
            let galley = ctx.fonts(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
            let pos = egui::pos2(sr.right() - 14.0, sr.bottom() - 14.0);
            let rect = egui::Align2::RIGHT_BOTTOM.anchor_size(pos, galley.size());
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("coords")));
            painter.rect_filled(rect.expand(6.0), 4.0, egui::Color32::from_black_alpha(190));
            painter.galley(rect.min, galley, egui::Color32::WHITE);
        }

        // ---------- ПОДСКАЗКИ ----------
        let hr = ctx.available_rect();
        egui::Area::new(egui::Id::new("hints"))
            .fixed_pos(egui::pos2(hr.left() + 12.0, hr.bottom() - 132.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                    ui.label("ЛКМ — вращение / инструмент");
                    ui.label("ПКМ/СКМ — панорама, колесо — зум/полёт");
                    ui.label("2×ЛКМ — центр вращения на точке");
                    ui.label("W/S/A/D — полёт, Q/E — вниз/вверх");
                    ui.label("⬚ Выделить: рамка / полилиния / DXF / карта");
                    ui.label("📐 Сечение: рамка → профиль");
                    ui.label("Крестик в окне инструмента — отмена и просмотр");
                });
            });
    }
}