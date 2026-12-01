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
pub enum SectionMode { Frame, Polyline, Dxf }

#[derive(Clone, PartialEq)]
pub enum SectionState {
    None,
    Drawing(Vec<Vec3>),
    Closed(Vec<Vec3>),
    Frame { a: Vec3, b: Vec3 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectMode { Frame, Polyline, Dxf, MapPolyline }

#[derive(Clone, PartialEq)]
pub enum SelectState {
    None,
    Drawing(Vec<Vec3>),
    Closed(Vec<Vec3>),
    Frame { a: Vec3, b: Vec3 },
}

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
    
    // Сечение
    pub section_mode: SectionMode,
    pub section_state: SectionState,
    pub section_thickness: f32,
    pub section_pts: Vec<(f32, f32, [f32; 3])>,
    pub section_poly_2d: Vec<(f32, f32)>,
    pub section_dirty: bool,
    pub section_line_dirty: bool,
    pub section_line_preview: Option<(Vec3, Vec3)>,
    pub slice_points: Vec<crate::tools::slice::SlicePoint>,
    pub show_slice_window: bool,
    pub slice_preview_dirty: bool,
    pub section_counter: u32,
    
    // Выделение
    pub select_mode: SelectMode,
    pub select_state: SelectState,
    pub select_line_preview: Option<(Vec3, Vec3)>,
    pub select_preview_dirty: bool,
    pub select_points: Vec<usize>,
    
    pub picks: Vec<Vec3>,
    pub measurements: Vec<(Vec3, Vec3)>,
    pub selection: Vec<usize>,
    pub selection_dirty: bool,
    pub measure_dirty: bool,
    pub cloud_dirty: bool,
    pub replan_all: bool,
    pub rect: Option<((f32, f32), (f32, f32))>,
    pub show_state: bool,
    pub show_legend: bool,
    pub show_color_menu: bool,
    pub show_section_menu: bool,
    pub show_select_menu: bool,
    pub color_mode: ColorMode,
    pub mono_colors: Vec<[f32; 3]>,
    pub shown_points: u64,
    pub cpu_usage: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub cursor_world: Option<[f64; 3]>,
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
            show_polyline_menu: false, polyline_menu_pos: None,
            walls: Vec::new(), walls_visible: true, walls_dirty: false,
            status_message: "Готов.".to_string(), is_loading: false, is_processing: false,
            view_cmd: None, tool: Tool::Navigate,
            
            // Сечение
            section_mode: SectionMode::Frame,
            section_state: SectionState::None,
            section_thickness: 0.5,
            section_pts: Vec::new(), section_poly_2d: Vec::new(),
            section_dirty: false, section_line_dirty: false,
            section_line_preview: None,
            slice_points: Vec::new(),
            show_slice_window: false,
            slice_preview_dirty: false,
            section_counter: 0,
            
            // Выделение
            select_mode: SelectMode::Frame,
            select_state: SelectState::None,
            select_line_preview: None,
            select_preview_dirty: false,
            select_points: Vec::new(),
            
            picks: Vec::new(), measurements: Vec::new(),
            selection: Vec::new(), selection_dirty: false, measure_dirty: false,
            cloud_dirty: false, replan_all: false, rect: None,
            show_state: false, show_legend: true, show_color_menu: false,
            show_section_menu: false, show_select_menu: true,
            color_mode: ColorMode::Rgb, mono_colors: Vec::new(), shown_points: 0,
            cpu_usage: 0.0, mem_used: 0, mem_total: 0, cursor_world: None,
            is_classifying: false, classified: false, classes: Vec::new(),
            class_counts: [0; 8], class_visible: [true; 8],
            view_yaw: 0.7, view_pitch: 0.5, pending_removals: Vec::new(),
            show_splash: true, splash_start: Some(Instant::now()),
            classify_rx: None, load_rx: None, temp_walls_ref: None, temp_status_ref: None,
        }
    }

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
                Err(mpsc::TryRecvError::Disconnected) => { self.load_rx = None; self.is_loading = false; Some(Err("Поток завершился".to_string())) }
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

    fn rebuild_one(&mut self, idx: usize) {
        if idx >= self.full.len() { return; }
        let classified = self.classified;
        let vis = self.class_visible;
        let mode = self.color_mode;
        let mc = self.mono_colors.get(idx).copied().unwrap_or([0.8, 0.8, 0.8]);
        let src = &self.full[idx];
        let zmin = src.bounds_min.z;
        let zspan = (src.bounds_max.z - zmin).max(0.001);
        let mut imax = 0.0f32;
        for p in src.points.iter() { if p.intensity > imax { imax = p.intensity; } }
        if imax <= 1e-6 { imax = 1.0; }
        let mut pts: Vec<Point> = Vec::with_capacity(src.points.len());
        for (i, p) in src.points.iter().enumerate() {
            let cl = if classified { self.classes.get(i).copied().unwrap_or(3) as usize } else { 0usize };
            if classified && cl < 8 && !vis[cl] { continue; }
            let color = if classified && cl < 8 { classify::CLASS_COLORS[cl] } else {
                match mode {
                    ColorMode::Rgb => p.color,
                    ColorMode::Bright => brighten(p.color),
                    ColorMode::Height => ramp((p.position[2] - zmin) / zspan),
                    ColorMode::Intensity => ramp((p.intensity / imax).clamp(0.0, 1.0)),
                    ColorMode::Mono => mc,
                }
            };
            pts.push(Point { position: p.position, color, intensity: p.intensity });
        }
        let d = &mut self.clouds[idx];
        d.points = pts;
        d.origin = src.origin;
        d.recalc_bounds();
        self.cloud_dirty = true;
    }

    fn rebuild_display(&mut self) { let i = self.active; self.rebuild_one(i); }

    pub fn recolor_all(&mut self) {
        let n = self.full.len();
        for i in 0..n { self.rebuild_one(i); }
        self.cloud_dirty = false;
        self.replan_all = true;
        self.status_message = "Раскраска применена ко всем облакам".to_string();
    }

    // ===== СЕЧЕНИЕ (рамка) =====
    pub fn section_start_frame(&mut self, p: Vec3) {
        self.section_state = SectionState::Drawing(vec![p]);
        self.section_line_preview = Some((p, p));
        self.slice_preview_dirty = true;
        self.status_message = "Первая точка рамки сечения. Кликните вторую.".to_string();
    }

    pub fn section_update_frame(&mut self, p: Vec3) {
        if let Some((start, _)) = self.section_line_preview {
            self.section_line_preview = Some((start, p));
            self.slice_preview_dirty = true;
        }
    }

    pub fn section_finish_frame(&mut self, p: Vec3) {
        if let Some((a, _)) = self.section_line_preview {
            if (a - p).length() > 0.1 {
                self.section_state = SectionState::Frame { a, b: p };
                self.section_line_preview = None;
                self.section_dirty = true;
                self.slice_preview_dirty = true;
                self.compute_section_frame();
                self.show_slice_window = true;
                self.status_message = format!("Сечение: {} точек", self.slice_points.len());
            }
        }
    }

    pub fn section_cancel_frame(&mut self) {
        self.section_state = SectionState::None;
        self.section_line_preview = None;
        self.slice_preview_dirty = true;
        self.status_message = "Сечение отменено".to_string();
    }

    pub fn compute_section_frame(&mut self) {
        self.slice_points.clear();
        if let SectionState::Frame { a, b } = &self.section_state {
            if let Some(c) = self.clouds.get(self.active) {
                let min_x = a.x.min(b.x);
                let max_x = a.x.max(b.x);
                let min_y = a.y.min(b.y);
                let max_y = a.y.max(b.y);
                let step = (c.points.len() / 200_000).max(1);
                for p in c.points.iter().step_by(step) {
                    if p.position[0] >= min_x && p.position[0] <= max_x &&
                       p.position[1] >= min_y && p.position[1] <= max_y {
                        let t = ((p.position[0] - min_x) + (p.position[1] - min_y)) * 0.5;
                        self.slice_points.push(crate::tools::slice::SlicePoint {
                            t,
                            z: p.position[2],
                            color: p.color,
                        });
                        if self.slice_points.len() >= 100_000 { break; }
                    }
                }
            }
        }
    }

    // ===== ВЫДЕЛЕНИЕ =====
    pub fn select_start_point(&mut self, p: Vec3) {
        match self.select_mode {
            SelectMode::Frame => {
                self.select_state = SelectState::Drawing(vec![p]);
                self.select_line_preview = Some((p, p));
                self.select_preview_dirty = true;
                self.status_message = "Первая точка рамки выделения. Кликните вторую.".to_string();
            }
            SelectMode::Polyline => {
                self.select_state = SelectState::Drawing(vec![p]);
                self.select_line_preview = Some((p, p));
                self.select_preview_dirty = true;
                self.status_message = "Точка полилинии. ПКМ — меню.".to_string();
            }
            _ => {}
        }
    }

    pub fn select_update_point(&mut self, p: Vec3) {
        if let Some((start, _)) = self.select_line_preview {
            self.select_line_preview = Some((start, p));
            self.select_preview_dirty = true;
        }
    }

    pub fn select_finish_point(&mut self, p: Vec3) {
        match &self.select_state {
            SelectState::Drawing(pts) if pts.len() == 1 => {
                self.select_state = SelectState::Frame { a: pts[0], b: p };
                self.select_line_preview = None;
                self.select_preview_dirty = true;
                self.compute_select();
                self.status_message = format!("Выделено: {} точек", self.select_points.len());
            }
            SelectState::Drawing(pts) => {
                let mut new_pts = pts.clone();
                new_pts.push(p);
                self.select_state = SelectState::Drawing(new_pts);
            }
            _ => {}
        }
    }

    pub fn select_close(&mut self) {
        if let SelectState::Drawing(pts) = &self.select_state {
            if pts.len() >= 3 {
                let mut closed = pts.clone();
                closed.push(pts[0]);
                self.select_state = SelectState::Closed(closed);
                self.select_line_preview = None;
                self.select_preview_dirty = true;
                self.compute_select();
                self.status_message = format!("Полилиния замкнута. Выделено: {} точек", self.select_points.len());
            }
        }
    }

    pub fn select_cancel(&mut self) {
        self.select_state = SelectState::None;
        self.select_line_preview = None;
        self.select_points.clear();
        self.select_preview_dirty = true;
        self.status_message = "Выделение отменено".to_string();
    }

    pub fn compute_select(&mut self) {
        self.select_points.clear();
        let Some(c) = self.clouds.get(self.active) else { return; };
        let step = (c.points.len() / 500_000).max(1);
        match &self.select_state {
            SelectState::Frame { a, b } => {
                let min_x = a.x.min(b.x);
                let max_x = a.x.max(b.x);
                let min_y = a.y.min(b.y);
                let max_y = a.y.max(b.y);
                for (i, p) in c.points.iter().enumerate().step_by(step) {
                    if p.position[0] >= min_x && p.position[0] <= max_x &&
                       p.position[1] >= min_y && p.position[1] <= max_y {
                        self.select_points.push(i);
                    }
                }
            }
            SelectState::Closed(pts) if pts.len() >= 3 => {
                let poly2d: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
                for (i, p) in c.points.iter().enumerate().step_by(step) {
                    if dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly2d) {
                        self.select_points.push(i);
                    }
                }
            }
            _ => {}
        }
        self.selection = self.select_points.clone();
        self.selection_dirty = true;
    }

    pub fn section_poly_2d_points(&self) -> Vec<(f32, f32)> {
        match &self.section_state {
            SectionState::Closed(pts) => pts.iter().map(|p| (p.x, p.y)).collect(),
            SectionState::Drawing(pts) => pts.iter().map(|p| (p.x, p.y)).collect(),
            _ => Vec::new(),
        }
    }

    pub fn section_state_is_closed(&self) -> bool {
        matches!(self.section_state, SectionState::Closed(_))
    }

    pub fn compute_section(&mut self) {
        self.section_pts.clear();
        match &self.section_state {
            SectionState::Frame { a, b } => {
                let Some(c) = self.clouds.get(self.active) else { return; };
                let abx = b.x - a.x; let aby = b.y - a.y;
                let len = (abx * abx + aby * aby).sqrt();
                if len < 1e-4 { return; }
                let dx = abx / len; let dy = aby / len;
                let half = self.section_thickness * 0.5;
                let step = (c.points.len() / 200_000).max(1);
                for p in c.points.iter().step_by(step) {
                    let vx = p.position[0] - a.x; let vy = p.position[1] - a.y;
                    let t = vx * dx + vy * dy;
                    if t < 0.0 || t > len { continue; }
                    let px = vx - dx * t; let py = vy - dy * t;
                    if (px * px + py * py).sqrt() > half { continue; }
                    self.section_pts.push((t, p.position[2], p.color));
                    if self.section_pts.len() >= 60_000 { break; }
                }
            }
            SectionState::Closed(pts) if pts.len() >= 3 => {
                let Some(c) = self.clouds.get(self.active) else { return; };
                let poly2d: Vec<(f32, f32)> = pts.iter().map(|p| (p.x, p.y)).collect();
                let step = (c.points.len() / 200_000).max(1);
                for p in c.points.iter().step_by(step) {
                    if dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly2d) {
                        self.section_pts.push((p.position[0], p.position[2], p.color));
                        if self.section_pts.len() >= 60_000 { break; }
                    }
                }
            }
            _ => {}
        }
    }

    // ===== ВЫРЕЗКА =====
    pub fn cut_inside(&mut self) {
        let Some(c) = self.clouds.get(self.active) else { return; };
        let poly = self.section_poly_2d_points();
        if poly.len() < 3 { self.status_message = "Сначала замкните полилинию".to_string(); return; }
        self.section_counter += 1;
        let name = format!("{}_выр{}", c.name, self.section_counter);
        let step = (c.points.len() / 500_000).max(1);
        let new_pts = crate::tools::polygon_ops::cut_inside(&c.points, &poly, step);
        let count = new_pts.len();
        let mut nc = crate::data::point_cloud::PointCloud::new(name);
        nc.points = new_pts;
        nc.origin = c.origin;
        nc.recalc_bounds();
        self.add_cloud(nc);
        self.visible[self.clouds.len() - 2] = false;
        self.active = self.clouds.len() - 1;
        self.rebuild_display();
        self.status_message = format!("Создано выр{}: {} точек (внутри)", self.section_counter, count);
    }

    pub fn cut_outside(&mut self) {
        let Some(c) = self.clouds.get(self.active) else { return; };
        let poly = self.section_poly_2d_points();
        if poly.len() < 3 { self.status_message = "Сначала замкните полилинию".to_string(); return; }
        self.section_counter += 1;
        let name = format!("{}_выр{}", c.name, self.section_counter);
        let step = (c.points.len() / 500_000).max(1);
        let new_pts = crate::tools::polygon_ops::cut_outside(&c.points, &poly, step);
        let count = new_pts.len();
        let mut nc = crate::data::point_cloud::PointCloud::new(name);
        nc.points = new_pts;
        nc.origin = c.origin;
        nc.recalc_bounds();
        self.add_cloud(nc);
        self.visible[self.clouds.len() - 2] = false;
        self.active = self.clouds.len() - 1;
        self.rebuild_display();
        self.status_message = format!("Создано выр{}: {} точек (снаружи)", self.section_counter, count);
    }

    pub fn remove_cloud(&mut self, i: usize) {
        if i >= self.clouds.len() { return; }
        self.pending_removals.push(i);
        self.clouds.remove(i);
        self.full.remove(i);
        self.visible.remove(i);
        self.mono_colors.remove(i);
        self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
        if self.clouds.is_empty() { self.active = 0; }
        else {
            if self.active >= self.clouds.len() { self.active = self.clouds.len() - 1; }
            self.rebuild_display();
        }
        self.selection.clear(); self.selection_dirty = true;
        self.status_message = "Облако удалено из проекта".to_string();
    }

    pub fn export_active(&mut self) {
        let Some(c) = self.clouds.get(self.active) else { self.status_message = "Нет облака для экспорта".to_string(); return; };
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

    pub fn add_pick(&mut self, p: Vec3) {
        self.picks.push(p);
        if self.picks.len() == 2 {
            let d = (self.picks[0] - self.picks[1]).length();
            self.measurements.push((self.picks[0], self.picks[1]));
            self.picks.clear();
            self.measure_dirty = true;
            self.status_message = format!("Расстояние: {:.3} м", d);
        } else { self.status_message = "Выберите вторую точку...".to_string(); }
    }

    pub fn finish_select(&mut self, idx: Vec<usize>) {
        self.selection = idx;
        self.selection_dirty = true;
        self.status_message = format!("Выделено: {} точек", self.selection.len());
    }

    pub fn selected_points(&self) -> Vec<Point> {
        let c = match self.clouds.get(self.active) { Some(c) => c, None => return Vec::new() };
        self.selection.iter().filter_map(|&i| c.points.get(i).map(|p| Point { position: p.position, color: [0.0, 1.0, 1.0], intensity: p.intensity })).collect()
    }

    pub fn crop_keep(&mut self) {
        if self.selection.is_empty() { return; }
        let idx = self.active;
        let new: Vec<Point> = self.selection.iter().filter_map(|&i| self.clouds[idx].points.get(i).copied()).collect();
        self.full[idx].points = new;
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.status_message = "Обрезано: оставлено выделенное".to_string();
    }

    pub fn crop_remove(&mut self) {
        if self.selection.is_empty() { return; }
        let idx = self.active;
        let n = self.clouds[idx].points.len();
        let mut mask = vec![false; n];
        for &i in &self.selection { if i < mask.len() { mask[i] = true; } }
        let mut k = 0;
        self.full[idx].points.retain(|_| { let keep = !mask[k]; k += 1; keep });
        self.full[idx].recalc_bounds();
        self.selection.clear(); self.selection_dirty = true;
        self.classified = false; self.classes.clear();
        self.rebuild_display();
        self.status_message = "Обрезано: удалено выделенное".to_string();
    }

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

    pub fn ui(&mut self, ctx: &egui::Context) {
        // Заставка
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

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📂 Открыть").on_hover_text("Загрузить облако точек или CAD").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Cloud/CAD", &["las","laz","e57","txt","dxf","dwg"]).pick_file() { self.request_load(p); }
                }
                ui.add_enabled_ui(!self.is_processing && !self.clouds.is_empty(), |ui| {
                    if ui.button("🧱 Стены").on_hover_text("Найти стены в активном облаке").clicked() { self.start_wall_detection(); }
                });
                ui.add_enabled_ui(!self.is_classifying && !self.clouds.is_empty(), |ui| {
                    if ui.button("🏷 Классификация").on_hover_text("7 классов: шум/рельеф/здания/люки/машины/люди").clicked() { self.start_classification(); }
                });
                if ui.button("💾 DXF").on_hover_text("Экспорт стен в DXF").clicked() {
                    if self.walls.is_empty() { self.status_message = "Нет стен!".to_string(); }
                    else if let Some(sp) = rfd::FileDialog::new().set_file_name("walls.dxf").add_filter("DXF", &["dxf"]).save_file() {
                        match exporter::export_walls_to_dxf(&self.walls, &sp) { Ok(_) => self.status_message = "DXF сохранён".to_string(), Err(e) => self.status_message = format!("Ошибка: {}", e) }
                    }
                }
                ui.separator();
                ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация").on_hover_text("ЛКМ вращение, ПКМ панорама, колесо зум/полёт");
                ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерить").on_hover_text("2 клика по точкам — расстояние");
                ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить").on_hover_text("4 режима: рамка/полилиния/DXF/на карте");
                ui.selectable_value(&mut self.tool, Tool::Section, "📐 Сечение").on_hover_text("Рамка на облаке → профиль в окне");
                ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
                    if ui.button("✂ Оставить").on_hover_text("Оставить только выделенные точки").clicked() { self.crop_keep(); }
                    if ui.button("🗑 Удалить").on_hover_text("Удалить выделенные точки").clicked() { self.crop_remove(); }
                });
                ui.add_enabled_ui(self.section_state_is_closed(), |ui| {
                    if ui.button("🟢 Вырезать внутри").on_hover_text("Создать выр+N из точек внутри контура").clicked() { self.cut_inside(); }
                    if ui.button("🔴 Вырезать снаружи").on_hover_text("Создать выр+N из точек снаружи контура").clicked() { self.cut_outside(); }
                });
                ui.separator();
                if ui.button("Вписать").on_hover_text("Показать всё облако").clicked() { self.view_cmd = Some(ViewCmd::Fit); }
                if ui.button("Сверху").on_hover_text("Вид сверху (Z+)").clicked() { self.view_cmd = Some(ViewCmd::Top); }
                if ui.button("Спереди").on_hover_text("Вид спереди (Y+)").clicked() { self.view_cmd = Some(ViewCmd::Front); }
                if ui.button("Изо").on_hover_text("Изометрия").clicked() { self.view_cmd = Some(ViewCmd::Iso); }
                ui.separator();
                if ui.button("🎨 Раскраска").on_hover_text("RGB / яркий / высота / интенсивность / монохром").clicked() { self.show_color_menu = !self.show_color_menu; }
                if ui.button("📊 Состояние").on_hover_text("RAM, CPU, количество точек").clicked() { self.show_state = !self.show_state; }
                if ui.button("🗂 Легенда").on_hover_text("Слои и классы").clicked() { self.show_legend = !self.show_legend; }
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
                    if resp.clicked() {
                        if self.active != i {
                            self.active = i;
                            self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
                            self.selection.clear(); self.selection_dirty = true;
                            self.rebuild_display();
                        }
                    }
                    resp.context_menu(|ui| {
                        if ui.button("🗑 Удалить").clicked() { self.remove_cloud(i); ui.close_menu(); }
                        if ui.button("💾 Экспорт текущего отображения").clicked() { self.active = i; self.export_active(); ui.close_menu(); }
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

        // МЕНЮ РАСКРАСКА
        if self.show_color_menu {
            let mut open = true;
            egui::Window::new("Раскраска")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 460.0)).default_size(egui::vec2(250.0, 220.0))
                .show(ctx, |ui| {
                    let mut changed = false;
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Rgb, "В цвете (RGB)").on_hover_text("Исходные RGB из файла").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Bright, "Яркий цвет").on_hover_text("Усиление контраста").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Height, "По высоте (Z)").on_hover_text("Цветовая рампа по Z").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Intensity, "По интенсивности").on_hover_text("Нормализация по максимуму облака").changed();
                    changed |= ui.radio_value(&mut self.color_mode, ColorMode::Mono, "Монохром (своё облако)").on_hover_text("Каждое облако своим цветом").changed();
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
        }

        // МЕНЮ ВЫДЕЛЕНИЯ (4 режима)
        if self.tool == Tool::Select && self.select_state == SelectState::None {
            let mut open = true;
            egui::Window::new("Режим выделения")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(320.0, 200.0)).default_size(egui::vec2(250.0, 180.0))
                .show(ctx, |ui| {
                    ui.label("Выберите режим:");
                    if ui.radio_value(&mut self.select_mode, SelectMode::Frame, "1. Рамка").on_hover_text("2 клика — прямоугольник").clicked() {}
                    if ui.radio_value(&mut self.select_mode, SelectMode::Polyline, "2. Полилиния").on_hover_text("ЛКМ — точки, ПКМ — меню").clicked() {}
                    if ui.radio_value(&mut self.select_mode, SelectMode::Dxf, "3. Загрузить DXF").on_hover_text("Импортировать замкнутую LWPOLYLINE").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() {
                            match dxf_reader::read_lwpolylines(&p) {
                                Ok(polys) => {
                                    if let Some(poly) = polys.into_iter().max_by_key(|p| p.len()) {
                                        let pts3: Vec<Vec3> = poly.iter().map(|(x, y)| Vec3::new(*x, *y, 0.0)).collect();
                                        self.select_state = SelectState::Closed(pts3);
                                        self.compute_select();
                                        self.status_message = format!("Загружено: {} вершин, выделено: {} точек", poly.len(), self.select_points.len());
                                    }
                                }
                                Err(e) => self.status_message = format!("Ошибка DXF: {}", e),
                            }
                        }
                    }
                    if ui.radio_value(&mut self.select_mode, SelectMode::MapPolyline, "4. Полилиния на карте").on_hover_text("Рисование на 2D карте").clicked() {}
                });
            self.show_select_menu = open;
        }

        // МЕНЮ СЕЧЕНИЯ (рамка)
        if self.tool == Tool::Section && self.section_state == SectionState::None {
            let mut open = true;
            egui::Window::new("Сечение")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(560.0, 120.0)).default_size(egui::vec2(320.0, 150.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Режим сечения: рамка").strong());
                    ui.label("ЛКМ — первая точка рамки");
                    ui.label("ЛКМ — вторая точка (диагональ)");
                    ui.label("ПКМ — отменить");
                    ui.separator();
                    ui.add(egui::Slider::new(&mut self.section_thickness, 0.05..=5.0)
                        .text("Толщина, м").logarithmic(true));
                });
            self.show_section_menu = open;
        }

        // ОКНО ПРОФИЛЯ СЕЧЕНИЯ
        if self.show_slice_window && !self.slice_points.is_empty() {
            let mut open = true;
            egui::Window::new("Профиль сечения")
                .open(&mut open).movable(true).collapsible(true)
                .default_pos(egui::pos2(100.0, 100.0)).default_size(egui::vec2(600.0, 400.0))
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Срез облака").strong());
                    ui.label(format!("Точек: {}", self.slice_points.len()));
                    ui.label(format!("Толщина: {:.2} м", self.section_thickness));
                    
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(560.0, 320.0), egui::Sense::drag());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 20, 25));
                    
                    if self.slice_points.len() >= 2 {
                        let mut t_min = f32::MAX;
                        let mut t_max = f32::MIN;
                        let mut z_min = f32::MAX;
                        let mut z_max = f32::MIN;
                        for p in &self.slice_points {
                            t_min = t_min.min(p.t);
                            t_max = t_max.max(p.t);
                            z_min = z_min.min(p.z);
                            z_max = z_max.max(p.z);
                        }
                        let t_span = (t_max - t_min).max(0.01);
                        let z_span = (z_max - z_min).max(0.01);
                        let stride = (self.slice_points.len() / 5000).max(1);
                        for p in self.slice_points.iter().step_by(stride) {
                            let x = rect.left() + ((p.t - t_min) / t_span) * rect.width();
                            let y = rect.bottom() - ((p.z - z_min) / z_span) * rect.height();
                            painter.circle_filled(egui::pos2(x, y), 1.5,
                                egui::Color32::from_rgb((p.color[0] * 255.0) as u8, (p.color[1] * 255.0) as u8, (p.color[2] * 255.0) as u8));
                        }
                        ui.label(format!("Дистанция: {:.2}–{:.2} м | Высота: {:.2}–{:.2} м", t_min, t_max, z_min, z_max));
                    }
                });
            self.show_slice_window = open;
        }

        // Контекстное меню полилинии (ПКМ)
        if self.show_polyline_menu {
            if let Some((mx, my)) = self.polyline_menu_pos.take() {
                let mut should_close = false;
                egui::Window::new("Полилиния")
                    .movable(false).collapsible(false)
                    .fixed_pos(egui::pos2(mx, my)).default_size(egui::vec2(200.0, 140.0))
                    .show(ctx, |ui| {
                        if ui.button("✓ Закончить (замкнуть)").on_hover_text("Соединить с первой точкой").clicked() {
                            self.select_close();
                            should_close = true;
                        }
                        if ui.button("↶ Отменить последнюю").on_hover_text("Убрать последнюю точку").clicked() {
                            if let SelectState::Drawing(pts) = &mut self.select_state {
                                pts.pop();
                                self.select_preview_dirty = true;
                            }
                            should_close = true;
                        }
                        if ui.button("✖ Отменить всё").on_hover_text("Удалить всю полилинию").clicked() {
                            self.select_cancel();
                            should_close = true;
                        }
                    });
                if should_close { self.show_polyline_menu = false; }
            }
        }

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
                                if ui.checkbox(&mut self.class_visible[k], format!("{} ({})", classify::CLASS_NAMES[k], self.class_counts[k])).changed() { changed = true; }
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
                    ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(51, 255, 102)); ui.label("Линия сечения"); });
                    ui.separator();
                    if let Some(c) = self.clouds.get(self.active) {
                        ui.label(format!("Активное: {}", c.name));
                        ui.label(format!("Точек: {}", c.points.len()));
                    }
                });
            self.show_legend = open;
        }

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

        let hr = ctx.available_rect();
        egui::Area::new(egui::Id::new("hints")).fixed_pos(egui::pos2(hr.left() + 12.0, hr.bottom() - 148.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).show(ui, |ui| {
                ui.label("ЛКМ — вращение / инструмент");
                ui.label("ПКМ/СКМ — панорама");
                ui.label("Колесо — зум / полёт сквозь облако");
                ui.label("2×ЛКМ — центр вращения на точке");
                ui.label("W/S/A/D — полёт, Q/E — вниз/вверх, Shift — быстрее");
                ui.label("⬚ Выделить: 4 режима (рамка/полилиния/DXF/карта)");
                ui.label("📐 Сечение: рамка → профиль");
                ui.label("ПКМ по облаку в дереве — удалить / экспорт");
            });
        });

        if let Some(((x0, y0), (x1, y1))) = self.rect {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("rect")));
            painter.rect_stroke(egui::Rect::from_two_pos(egui::pos2(x0, y0), egui::pos2(x1, y1)), 0.0, egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(0, 255, 255)));
        }
    }
}