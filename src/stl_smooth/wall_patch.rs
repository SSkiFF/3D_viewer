use glam::Vec3;
use crate::app::App;
use crate::stl_walls::mesh::Tri;

/// Ручная четырёхугольная заплатка (мировые координаты углов).
#[derive(Clone, Debug)]
pub struct WallPatch {
    pub quad: [[f32; 3]; 4],
    pub thickness_mm: f32,
}

/// Объёмная плита по 4 вершинам: передняя/задняя грани и 4 торца (12 треугольников).
pub fn build_plate(quad: [[f32; 3]; 4], thickness: f32) -> Vec<Tri> {
    let a = Vec3::from(quad[0]);
    let b = Vec3::from(quad[1]);
    let c = Vec3::from(quad[2]);
    let d = Vec3::from(quad[3]);
    let mut n = (b - a).cross(c - a);
    if n.length_squared() < 1e-16 { n = (c - a).cross(d - a); }
    let len = n.length();
    if len < 1e-9 { return Vec::new(); }
    n /= len;
    let off = n * thickness.abs().max(1e-6);
    let f = [a, b, c, d];
    let bk = [a + off, b + off, c + off, d + off];
    let mk = |p: Vec3, q: Vec3, r: Vec3| Tri { a: p.to_array(), b: q.to_array(), c: r.to_array() };
    let mut out = Vec::with_capacity(12);
    out.push(mk(f[0], f[1], f[2]));
    out.push(mk(f[0], f[2], f[3]));
    out.push(mk(bk[0], bk[2], bk[1]));
    out.push(mk(bk[0], bk[3], bk[2]));
    for i in 0..4 {
        let j = (i + 1) % 4;
        out.push(mk(f[i], f[j], bk[j]));
        out.push(mk(f[i], bk[j], bk[i]));
    }
    out
}

impl App {
    pub fn add_wall_patch_point(&mut self, p: Vec3) {
        if !self.wall_patch_mode { return; }
        if self.wall_patch_points.len() >= 4 { self.wall_patch_points.clear(); }
        self.wall_patch_points.push(p.to_array());
        if self.wall_patch_points.len() == 4 {
            let mut quad = [[0.0f32; 3]; 4];
            for i in 0..4 { quad[i] = self.wall_patch_points[i]; }
            let patch = WallPatch { quad, thickness_mm: self.wall_patch_thickness_mm.max(0.2) };
            self.push_smooth_undo();
            self.wall_patches.push(patch);
            self.wall_patch_points.clear();
            self.say(format!("Заплатка добавлена (всего: {})", self.wall_patches.len()));
        } else {
            self.say(format!("Угол {}/4 — кликните следующую точку", self.wall_patch_points.len()));
        }
        self.smooth_preview_dirty = true;
    }

    pub fn remove_last_wall_patch(&mut self) {
        self.push_smooth_undo();
        self.wall_patches.pop();
        self.smooth_preview_dirty = true;
    }

    pub fn clear_wall_patches(&mut self) {
        self.push_smooth_undo();
        self.wall_patches.clear();
        self.wall_patch_points.clear();
        self.smooth_preview_dirty = true;
    }

    /// Заплатки для 3D-предпросмотра (мировые координаты, толщина в мировых единицах).
    pub fn wall_patch_world_tris(&self) -> Vec<Tri> {
        let scale = self.smooth_world_to_mm.max(1e-6);
        let mut out = Vec::new();
        for p in &self.wall_patches {
            out.extend(build_plate(p.quad, p.thickness_mm / scale));
        }
        out
    }

    /// Заплатки для экспорта в мм (та же аффинная привязка, что у основной сетки).
    pub fn wall_patch_mm_tris(&self) -> Vec<Tri> {
        let s = self.smooth_world_to_mm.max(1e-6);
        let o = self.smooth_offset_mm;
        let mut out = Vec::new();
        for p in &self.wall_patches {
            let mut q = [[0.0f32; 3]; 4];
            for i in 0..4 {
                for k in 0..3 { q[i][k] = p.quad[i][k] * s - o[k]; }
            }
            out.extend(build_plate(q, p.thickness_mm));
        }
        out
    }
}
