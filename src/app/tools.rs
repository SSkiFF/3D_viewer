use super::*;
use crate::tools::dxf_reader;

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

impl App {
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

    /// Профиль: все точки внутри рамки/контура, t — вдоль длинной оси
    pub fn compute_section(&mut self) {
        self.slice_points.clear();
        let idx = self.active;
        let (xmin, xmax, ymin, ymax, along_x) = match &self.section_state {
            SectionState::Frame { a, b } => (
                a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y),
                (b.x - a.x).abs() >= (b.y - a.y).abs(),
            ),
            SectionState::Closed(pts) if pts.len() >= 3 => {
                let mut mn = Vec3::splat(f32::MAX);
                let mut mx = Vec3::splat(f32::MIN);
                for p in pts { mn = mn.min(*p); mx = mx.max(*p); }
                (mn.x, mx.x, mn.y, mx.y, (mx.x - mn.x) >= (mx.y - mn.y))
            }
            _ => return,
        };
        let poly: Vec<(f32, f32)> = match &self.section_state {
            SectionState::Closed(pts) => pts.iter().map(|p| (p.x, p.y)).collect(),
            _ => Vec::new(),
        };
        let Some(c) = self.clouds.get(idx) else { return; };
        let step = (c.points.len() / 300_000).max(1);
        for p in c.points.iter().step_by(step) {
            let x = p.position[0];
            let y = p.position[1];
            let inside = if poly.is_empty() {
                x >= xmin && x <= xmax && y >= ymin && y <= ymax
            } else {
                dxf_reader::point_in_polygon_2d(x, y, &poly)
            };
            if !inside { continue; }
            let t = if along_x { x - xmin } else { y - ymin };
            self.slice_points.push(crate::tools::slice::SlicePoint { t, z: p.position[2], color: p.color });
            if self.slice_points.len() >= 120_000 { break; }
        }
    }

    // ================= ВЫДЕЛЕНИЕ =================
    pub fn set_select_mode(&mut self, m: SelectMode) {
        if self.select_mode != m {
            self.select_mode = m;
            self.reset_select();
        }
    }

    /// ЛКМ по облаку: рамка (2 угла) или полилиния (набор вершин)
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
                self.status_message = format!("Полилиния: {} вершин. ПКМ — меню", n);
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
                self.status_message = "Нужно минимум 3 вершины".to_string();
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

    /// Загрузка DXF: все замкнутые LWPOLYLINE → реестр (мировые → локальные)
    pub fn select_load_dxf(&mut self, path: &Path) {
        let origin = self.clouds.get(self.active).map(|c| c.origin).unwrap_or([0.0; 3]);
        let fname = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        match dxf_reader::read_lwpolylines(path) {
            Ok(polys) => {
                let total = polys.len();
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
                if total == 0 {
                    self.status_message = "В DXF нет замкнутых LWPOLYLINE".to_string();
                    return;
                }
                self.select_choose_loaded(biggest);
                self.status_message = format!(
                    "DXF: загружено {} контуров, применён самый большой ({} точек)",
                    total, self.select_points.len()
                );
            }
            Err(e) => self.status_message = format!("Ошибка DXF: {}", e),
        }
    }

    /// Режим 4: применить ранее загруженный контур
    pub fn select_choose_loaded(&mut self, i: usize) {
        let Some(lp) = self.loaded_polys.get(i).cloned() else { return; };
        if lp.pts.len() < 3 { self.status_message = "Контур вырожден".to_string(); return; }
        let z = self.clouds.get(self.active).map(|c| c.bounds_min.z).unwrap_or(0.0);
        let mut pts: Vec<Vec3> = lp.pts.iter().map(|(x, y)| Vec3::new(*x, *y, z)).collect();
        pts.push(pts[0]);
        self.select_state = SelectState::Closed(pts);
        self.select_preview = None;
        self.select_preview_dirty = true;
        self.select_line_dirty = true;
        self.compute_select();
        self.status_message = format!("Контур «{}»: выделено {} точек", lp.name, self.select_points.len());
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

    // ================= ВЫРЕЗКА =================
    pub(crate) fn cut_region(&self) -> Vec<(f32, f32)> {
        match &self.select_state {
            SelectState::Frame { a, b } => rect_corners(*a, *b).iter().map(|p| (p.x, p.y)).collect(),
            SelectState::Closed(v) if v.len() >= 3 => v.iter().map(|p| (p.x, p.y)).collect(),
            _ => match &self.section_state {
                SectionState::Frame { a, b } => rect_corners(*a, *b).iter().map(|p| (p.x, p.y)).collect(),
                SectionState::Closed(v) if v.len() >= 3 => v.iter().map(|p| (p.x, p.y)).collect(),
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
        let (origin, src_name, total) = {
            let Some(c) = self.clouds.get(idx) else { return; };
            (c.origin, c.name.clone(), c.points.len())
        };
        let step = (total / 1_000_000).max(1);
        let mut new_pts: Vec<Point> = Vec::new();
        {
            let c = &self.clouds[idx];
            for p in c.points.iter().step_by(step) {
                let ins = dxf_reader::point_in_polygon_2d(p.position[0], p.position[1], &poly);
                if ins == inside { new_pts.push(*p); }
            }
        }
        let count = new_pts.len();
        self.section_counter += 1;
        let mut nc = PointCloud::new(format!("{}_выр{}", src_name, self.section_counter));
        nc.points = new_pts;
        nc.origin = origin;
        nc.recalc_bounds();
        self.add_cloud(nc);
        if idx < self.visible.len() { self.visible[idx] = false; }
        self.active = self.clouds.len() - 1;
        self.selection.clear(); self.select_points.clear();
        self.selection_dirty = true;
        self.status_message = format!(
            "Создано выр{}: {} точек ({})",
            self.section_counter, count, if inside { "внутри" } else { "снаружи" }
        );
    }

    pub fn cut_inside(&mut self) { self.make_cut(true); }
    pub fn cut_outside(&mut self) { self.make_cut(false); }
}