use super::*;
use crate::tools::dxf_reader;

pub fn rect_corners(a: Vec3, b: Vec3) -> [Vec3; 4] {
    let z = a.z.min(b.z);
    [
        Vec3::new(a.x, a.y, z), Vec3::new(b.x, a.y, z),
        Vec3::new(b.x, b.y, z), Vec3::new(a.x, b.y, z),
    ]
}

impl App {
    // ================= СЕЧЕНИЕ ЛИНИЕЙ =================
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

    // ================= ВЫДЕЛЕНИЕ =================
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
        self.selected_triangles.clear();
        self.smooth_preview_dirty = true;
        self.say("Выделение отменено");
    }

    pub fn select_load_dxf(&mut self, path: &Path) {
        let origin = self.real_offset();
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
                        .map(|(x, y)| ((*x as f64 - origin[0]) as f32, (*y as f64 - origin[1]) as f32))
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

       pub fn compute_select(&mut self) {
        self.compute_selected_triangles();
        if self.smooth_auto_stitch {
            if self.selection_region().is_some() && !self.smooth_preview_mesh.is_empty() && self.stitch_rx.is_none() {
                self.stitch_selected_patch();
            }
            // В режиме заплатки выделение служит только зоной ремонта сетки.
            self.select_points.clear();
            return;
        }
        self.select_points.clear();
        let idx = self.active;
        let Some(c) = self.clouds.get(idx) else { return; };
        // Выделение «как на экране»: и контур, и точки проверяются в экранных координатах
        let vp = glam::Mat4::from_cols_array_2d(&self.view_proj);
        let (sw, sh) = (self.screen_size[0], self.screen_size[1]);
        let to_screen = |p: &Vec3| -> Option<(f32, f32)> {
            let clip = vp * glam::Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w <= 0.0 { return None; }
            Some(((clip.x / clip.w * 0.5 + 0.5) * sw, (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * sh))
        };
        let step = (c.points.len() / 1_200_000).max(1);
        match &self.select_state {
            SelectState::Frame { a, b } => {
                let (Some(sa), Some(sb)) = (to_screen(a), to_screen(b)) else { return };
                let (x0, x1) = (sa.0.min(sb.0), sa.0.max(sb.0));
                let (y0, y1) = (sa.1.min(sb.1), sa.1.max(sb.1));
                for (i, p) in c.points.iter().enumerate().step_by(step) {
                    if let Some((sx, sy)) = to_screen(&Vec3::from(p.position)) {
                        if sx >= x0 && sx <= x1 && sy >= y0 && sy <= y1 {
                            self.select_points.push(i);
                        }
                    }
                }
            }
            SelectState::Closed(pts) if pts.len() >= 3 => {
                let poly: Vec<(f32, f32)> = pts.iter().filter_map(|p| to_screen(p)).collect();
                if poly.len() < 3 { return; }
                for (i, p) in c.points.iter().enumerate().step_by(step) {
                    if let Some((sx, sy)) = to_screen(&Vec3::from(p.position)) {
                        if dxf_reader::point_in_polygon_2d(sx, sy, &poly) {
                            self.select_points.push(i);
                        }
                    }
                }
            }
            _ => {}
        }
        // Выделение объектов DWG/DXF (линии, точки, подписи) по тем же правилам.
        let mut sel_lines: Vec<usize> = Vec::new();
        let mut sel_texts: Vec<usize> = Vec::new();
        let vis_layers: Vec<bool> = self.cad_layer_visible.get(idx).cloned().unwrap_or_default();
        let inside = |sx: f32, sy: f32, frame: Option<(f32, f32, f32, f32)>, poly: &[(f32, f32)]| -> bool {
            if let Some((x0, x1, y0, y1)) = frame {
                sx >= x0 && sx <= x1 && sy >= y0 && sy <= y1
            } else if poly.len() >= 3 {
                dxf_reader::point_in_polygon_2d(sx, sy, poly)
            } else { false }
        };
        let cad_to_screen = |p: [f32; 3]| -> Option<(f32, f32)> {
            let clip = vp * glam::Vec4::new(p[0], p[1], p[2], 1.0);
            if clip.w <= 0.0 { return None; }
            Some(((clip.x / clip.w * 0.5 + 0.5) * sw, (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * sh))
        };
        let layer_on = |k: usize, arr: &[u16]| -> bool {
            let l = arr.get(k).copied().unwrap_or(0) as usize;
            vis_layers.get(l).copied().unwrap_or(true)
        };
        match &self.select_state {
            SelectState::Frame { a, b } => {
                if let (Some(sa), Some(sb)) = (to_screen(a), to_screen(b)) {
                    let frame = (sa.0.min(sb.0), sa.0.max(sb.0), sa.1.min(sb.1), sa.1.max(sb.1));
                    for (k, l) in c.lines.iter().enumerate() {
                        if !layer_on(k, &c.line_layers) { continue; }
                        let hit = [l.start, l.end].iter().filter_map(|p| cad_to_screen(*p))
                            .any(|(sx, sy)| inside(sx, sy, Some(frame), &[]));
                        if hit { sel_lines.push(k); }
                    }
                    for (k, t) in c.texts.iter().enumerate() {
                        if !layer_on(k, &c.text_layers) { continue; }
                        if let Some((sx, sy)) = cad_to_screen(t.position) {
                            if inside(sx, sy, Some(frame), &[]) { sel_texts.push(k); }
                        }
                    }
                }
            }
            SelectState::Closed(pts) if pts.len() >= 3 => {
                let poly: Vec<(f32, f32)> = pts.iter().filter_map(|p| to_screen(p)).collect();
                if poly.len() >= 3 {
                    for (k, l) in c.lines.iter().enumerate() {
                        if !layer_on(k, &c.line_layers) { continue; }
                        let hit = [l.start, l.end].iter().filter_map(|p| cad_to_screen(*p))
                            .any(|(sx, sy)| inside(sx, sy, None, &poly));
                        if hit { sel_lines.push(k); }
                    }
                    for (k, t) in c.texts.iter().enumerate() {
                        if !layer_on(k, &c.text_layers) { continue; }
                        if let Some((sx, sy)) = cad_to_screen(t.position) {
                            if inside(sx, sy, None, &poly) { sel_texts.push(k); }
                        }
                    }
                }
            }
            _ => {}
        }
        self.selected_cad_lines = sel_lines;
        self.selected_cad_texts = sel_texts;
        self.selection = self.select_points.clone();
        self.selection_dirty = true;
    }

    pub(crate) fn cut_region(&self) -> Vec<(f32, f32)> {
        match &self.select_state {
            SelectState::Frame { a, b } => rect_corners(*a, *b).iter().map(|p| (p.x, p.y)).collect(),
            SelectState::Closed(v) if v.len() >= 3 => v.iter().map(|p| (p.x, p.y)).collect(),
            _ => match self.section_corners() {
                Some(c) => c.iter().map(|p| (p.x, p.y)).collect(),
                None => Vec::new(),
            },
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
}