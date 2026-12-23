pub mod voxel_sdf;
pub mod marching_cubes;
pub mod smoothing;
pub mod ui;
pub mod wall_patch;
pub mod repair;
pub mod mesh_select;
mod mc_tables;

use std::collections::HashMap;
use crate::stl_walls::mesh::{tri_normal, Tri};
use crate::stl_walls::writer::write_binary_stl;

/// Параметры генерации гладкого STL из облака точек.
#[derive(Clone, Copy, Debug)]
pub struct SmoothParams {
    /// Разрешение сетки по максимальной оси: 128 / 192 / 256.
    pub resolution: usize,
    /// Степень сглаживания/усреднения: 1..10.
    pub smooth: usize,
    /// Раздутие изоповерхности (толщина оболочки), мм в модели.
    pub inflate_mm: f32,
    /// Целевой максимальный размер модели на столе, мм (0 — не задан, используется масштаб).
    pub target_mm: f32,
    /// Масштаб: 1 метр реального мира -> столько мм (1:100 -> 10.0; 1:1 -> 1000.0).
    pub mm_per_meter: f32,
    /// Базовый радиус изоповерхности в вокселях (порог оболочки/отверстий).
    pub iso_radius: f32,
    /// Заливать внутренние полости (flood fill снаружи) — монолит.
    pub fill_inside: bool,
    /// Радиус сферической заливки (воксели) для перекрытия проломов.
    pub fill_radius: u32,
}

impl Default for SmoothParams {
    fn default() -> Self {
        Self { resolution: 192, smooth: 5, inflate_mm: 0.0, target_mm: 0.0, mm_per_meter: 10.0, iso_radius: 0.95, fill_inside: true, fill_radius: 6 }
    }
}

pub fn scale_mm_per_meter(denom: f32) -> f32 {
    if denom <= 0.0 || (denom - 1.0).abs() < 1e-6 { 1000.0 } else { 1000.0 / denom }
}

pub struct SmoothResult {
    /// Треугольники в миллиметрах, сдвинутые в локальный ноль.
    pub tris: Vec<Tri>,
    /// Та же сетка в мировых координатах облака (для 3D-предпросмотра).
    pub world_tris: Vec<Tri>,
    /// Цвет каждой грани в мировых координатах (RGB 0..1).
    pub world_colors: Vec<[f32; 3]>,
    /// Коэффициент world -> мм и смещение локального нуля (мм).
    pub world_to_mm: f32,
    pub offset_mm: [f32; 3],
    pub size_mm: [f32; 3],
    pub points_used: usize,
}

/// Строит гладкую замкнутую модель по видимым точкам облака.
pub fn build_smooth_model(points: &[[f32; 3]], params: &SmoothParams) -> SmoothResult {
    build_smooth_model_ctx(points, params, None)
}

/// Вариант с прогрессом (0..=100) и отменой.
pub fn build_smooth_model_ctx(points: &[[f32; 3]], params: &SmoothParams, ctx: Option<crate::task_guard::TaskCtx>) -> SmoothResult {
    build_smooth_model_ctx_colored(points, None, params, ctx)
}

/// То же, но с цветами точек — для цветного предпросмотра.
pub fn build_smooth_model_ctx_colored(
    points: &[[f32; 3]],
    colors: Option<&[[f32; 3]]>,
    params: &SmoothParams,
    ctx: Option<crate::task_guard::TaskCtx>,
) -> SmoothResult {
    // Раздутие переводим в воксели: грубая оценка — воксель ~ размер/256.
    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for p in points {
        for k in 0..3 { mn[k] = mn[k].min(p[k]); mx[k] = mx[k].max(p[k]); }
    }
    if points.is_empty() { mn = [0.0; 3]; mx = [0.0; 3]; }
    let max_ext = (0..3).map(|k| mx[k] - mn[k]).fold(0.0f32, f32::max).max(1e-4);
    let est_voxel_m = max_ext / (params.resolution.max(32) as f32);
    // inflate_mm задан в мм модели; переводим в метры реального мира и в воксели.
    let inflate_m = params.inflate_mm / params.mm_per_meter.max(1e-3);
    let inflate_vox = if params.inflate_mm > 0.0 { (inflate_m / est_voxel_m.max(1e-6)).clamp(0.0, 4.0) } else { 0.0 };

    let tick = |p: u8| -> bool {
        ctx.as_ref().map(|c| c.tick(p)).unwrap_or(false)
    };
    if tick(5) { return SmoothResult { tris: Vec::new(), world_tris: Vec::new(), world_colors: Vec::new(), world_to_mm: 1.0, offset_mm: [0.0; 3], size_mm: [0.0; 3], points_used: 0 }; }
    let field = voxel_sdf::build_field(points, params.resolution, params.smooth, inflate_vox, params.iso_radius, params.fill_inside, params.fill_radius as usize);
    if tick(55) { return SmoothResult { tris: Vec::new(), world_tris: Vec::new(), world_colors: Vec::new(), world_to_mm: 1.0, offset_mm: [0.0; 3], size_mm: [0.0; 3], points_used: 0 }; }
    let mut tris = marching_cubes::extract(&field, 0.5);
    if tick(80) { return SmoothResult { tris: Vec::new(), world_tris: Vec::new(), world_colors: Vec::new(), world_to_mm: 1.0, offset_mm: [0.0; 3], size_mm: [0.0; 3], points_used: 0 }; }
    tris = smoothing::taubin_smooth(&tris, params.smooth);
    if tick(95) { return SmoothResult { tris: Vec::new(), world_tris: Vec::new(), world_colors: Vec::new(), world_to_mm: 1.0, offset_mm: [0.0; 3], size_mm: [0.0; 3], points_used: 0 }; }
    // Кластеризация вершин ~0.7 вокселя + ремонт сетки: меньше треугольников,
    // без вырожденных граней и оторванных осколков.
    tris = smoothing::weld_and_optimize(&tris, field.voxel * 0.7);
    smoothing::ensure_outward_normals(&mut tris);
    if let Some(c) = &ctx { c.set(100); }

    // Копия в мировых координатах — для отрисовки предпросмотра поверх облака.
    let world_tris = tris.clone();
    let world_colors = sample_triangle_colors(&world_tris, points, colors);

    // Перевод в мм выбранным масштабом.
    let mut s = params.mm_per_meter.max(1e-6);
    let mut s_total = s;
    if s != 1.0 {
        for t in tris.iter_mut() {
            for p in [&mut t.a, &mut t.b, &mut t.c] {
                p[0] *= s; p[1] *= s; p[2] *= s;
            }
        }
    }
    // Если задан целевой максимальный размер — точно подгоняем уже готовую сетку.
    if params.target_mm > 0.5 {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for t in &tris {
            for p in [t.a, t.b, t.c] {
                for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
            }
        }
        let cur_max = if tris.is_empty() { 0.0 } else {
            (0..3).map(|k| hi[k] - lo[k]).fold(0.0f32, f32::max)
        };
        if cur_max > 1e-6 {
            let k = params.target_mm / cur_max;
            s_total *= k;
            for t in tris.iter_mut() {
                for p in [&mut t.a, &mut t.b, &mut t.c] {
                    p[0] *= k; p[1] *= k; p[2] *= k;
                }
            }
        }
    }
    // Сдвиг в локальный ноль (min = 0 по всем осям).
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for t in &tris {
        for p in [t.a, t.b, t.c] {
            for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
        }
    }
    if tris.is_empty() { lo = [0.0; 3]; hi = [0.0; 3]; }
    for t in tris.iter_mut() {
        for p in [&mut t.a, &mut t.b, &mut t.c] {
            for k in 0..3 { p[k] -= lo[k]; }
        }
    }
    let size_mm = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let _ = max_ext;
    SmoothResult { tris, world_tris, world_colors, world_to_mm: s_total, offset_mm: lo, size_mm, points_used: points.len() }
}

/// Многомасштабный перенос цвета из облака точек на все вершины сетки.
/// Хранит реальные точки в 3D-хэше и смешивает несколько ближайших цветов,
/// поэтому мелкие цветовые пятна не размываются в однотонную «кашу».
fn sample_triangle_colors(tris: &[Tri], points: &[[f32; 3]], colors: Option<&[[f32; 3]]>) -> Vec<[f32; 3]> {
    let default = [0.843f32, 0.824, 0.784];
    let mut out = vec![default; tris.len() * 3];
    let Some(cols) = colors else { return out; };
    if cols.len() != points.len() || points.is_empty() { return out; }

    let norm = |mut c: [f32; 3]| -> [f32; 3] {
        if c[0].max(c[1]).max(c[2]) > 1.5 { for k in 0..3 { c[k] /= 255.0; } }
        c
    };
    let vivid = |c: [f32; 3]| -> [f32; 3] {
        let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mut o = [0.0f32; 3];
        for k in 0..3 {
            o[k] = ((l + (c[k] - l) * 1.45) * 1.16).clamp(0.0, 1.0);
        }
        o
    };

    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for p in points {
        for k in 0..3 { mn[k] = mn[k].min(p[k]); mx[k] = mx[k].max(p[k]); }
    }
    let max_ext = (mx[0] - mn[0]).max(mx[1] - mn[1]).max(mx[2] - mn[2]).max(1e-6);
    let cell = (max_ext / 96.0).max(1e-6);
    let key = |p: [f32; 3]| -> (i32, i32, i32) {
        (((p[0] - mn[0]) / cell).floor() as i32,
         ((p[1] - mn[1]) / cell).floor() as i32,
         ((p[2] - mn[2]) / cell).floor() as i32)
    };
    const CAP: usize = 8;
    let mut grid: HashMap<(i32, i32, i32), Vec<([f32; 3], [f32; 3])>> = HashMap::new();
    for (p, c) in points.iter().zip(cols.iter()) {
        let e = grid.entry(key(*p)).or_default();
        if e.len() < CAP { e.push((*p, norm(*c))); }
    }
    let step = (points.len() / 20_000).max(1);
    let fallback: Vec<([f32; 3], [f32; 3])> = points.iter().zip(cols.iter())
        .step_by(step).map(|(p, c)| (*p, norm(*c))).collect();

    let sample = |p: [f32; 3]| -> [f32; 3] {
        let (ki, kj, kk) = key(p);
        for &r in &[1i32, 2, 4, 8] {
            let mut bd = [f32::MAX; 6];
            let mut bc = [[0.0f32; 3]; 6];
            let mut found = false;
            for dk in -r..=r {
                for dj in -r..=r {
                    for di in -r..=r {
                        if let Some(list) = grid.get(&(ki + di, kj + dj, kk + dk)) {
                            for (q, c) in list {
                                let d2 = (q[0] - p[0]).powi(2)
                                    + (q[1] - p[1]).powi(2)
                                    + (q[2] - p[2]).powi(2);
                                let mut pos = 6;
                                for i in 0..6 { if d2 < bd[i] { pos = i; break; } }
                                if pos < 6 {
                                    for j in (pos + 1..6).rev() { bd[j] = bd[j - 1]; bc[j] = bc[j - 1]; }
                                    bd[pos] = d2; bc[pos] = *c;
                                    found = true;
                                }
                            }
                        }
                    }
                }
            }
            if found {
                let mut acc = [0.0f32; 3];
                let mut ws = 0.0f32;
                for i in 0..6 {
                    if bd[i] == f32::MAX { break; }
                    let w = 1.0 / (bd[i].sqrt() + 1e-4);
                    acc[0] += bc[i][0] * w; acc[1] += bc[i][1] * w; acc[2] += bc[i][2] * w;
                    ws += w;
                }
                return vivid([acc[0] / ws, acc[1] / ws, acc[2] / ws]);
            }
        }
        let mut best = default;
        let mut best_d = f32::MAX;
        for (q, c) in &fallback {
            let d = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2);
            if d < best_d { best_d = d; best = *c; }
        }
        vivid(best)
    };
    for (ti, t) in tris.iter().enumerate() {
        for (vi, p) in [t.a, t.b, t.c].iter().enumerate() {
            out[ti * 3 + vi] = sample(*p);
        }
    }
    out
}

/// Запись результата через общий бинарный STL-экспортёр (без дублирования кода).
pub fn save_smooth_stl(path: &std::path::Path, tris: &[Tri]) -> std::io::Result<()> {
    write_binary_stl(path, tris)
}

pub fn preview(tris: &[Tri]) -> [f32; 3] {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for t in tris {
        for p in [t.a, t.b, t.c] {
            for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); }
        }
    }
    if tris.is_empty() { return [0.0; 3]; }
    let _ = tri_normal(&tris[0]);
    [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_produces_watertight_smooth_mesh() {
        let mut pts = Vec::new();
        let r = 1.0f32;
        for i in 0..24 {
            let th = std::f32::consts::PI * (i as f32 + 0.5) / 24.0;
            for j in 0..48 {
                let ph = 2.0 * std::f32::consts::PI * j as f32 / 48.0;
                pts.push([r * th.sin() * ph.cos(), r * th.sin() * ph.sin(), r * th.cos()]);
            }
        }
        let params = SmoothParams { resolution: 64, smooth: 3, inflate_mm: 0.0, target_mm: 100.0, mm_per_meter: 10.0, iso_radius: 0.95, fill_inside: true, fill_radius: 6 };
        let res = build_smooth_model(&pts, &params);
        assert!(res.tris.len() > 100, "tris {}", res.tris.len());
        assert!((res.size_mm[0] - 100.0).abs() < 5.0, "size {:?}", res.size_mm);
        // Сдвиг в ноль: минимум по осям == 0.
        let mut lo = [f32::MAX; 3];
        for t in &res.tris { for p in [t.a, t.b, t.c] { for k in 0..3 { lo[k] = lo[k].min(p[k]); } } }
        for k in 0..3 { assert!(lo[k].abs() < 1e-4, "min {:?}", lo); }
        // Замкнутость: каждое ребро встречается ровно дважды (по числу треугольников).
        use std::collections::HashMap;
        let mut edges: HashMap<((i64,i64,i64),(i64,i64,i64)), u32> = HashMap::new();
        let q = |p: [f32;3]| ((p[0]*1e3) as i64, (p[1]*1e3) as i64, (p[2]*1e3) as i64);
        for t in &res.tris {
            let (a,b,c) = (q(t.a), q(t.b), q(t.c));
            for (u,v) in [(a,b),(b,c),(c,a)] {
                let key = if u <= v { (u,v) } else { (v,u) };
                *edges.entry(key).or_insert(0) += 1;
            }
        }
        let bad = edges.values().filter(|&&c| c != 2).count();
        assert_eq!(bad, 0, "non-manifold edges: {} of {}", bad, edges.len());
    }
}
