use crate::data::point_cloud::Point;
use rayon::prelude::*;

pub const CLASS_NAMES: [&str; 8] = [
    "", "Над землёй", "", "Рельеф (земля)",
    "", "", "", "",
];
pub const CLASS_COLORS: [[f32; 3]; 8] = [
    [0.5,0.5,0.5],[1.0,0.4,0.0],[0.5,0.0,0.0],[0.0,0.6,0.1],
    [0.5,0.5,0.5],[0.5,0.5,0.5],[0.5,0.5,0.5],[0.5,0.5,0.5],
];

const CELL: f32 = 0.3;
const GRID_CAP: f32 = 2000.0;
const SLOPE: f32 = 0.2;
const ET: f32 = 0.35;
const ES: f32 = 0.6;
const SLOPE_CAP: f32 = 0.6;

#[derive(Clone)]
pub struct ClassifyParams {
    pub cell: f32,
    pub et: f32,
    pub es: f32,
    pub slope: f32,
    pub slope_cap: f32,
}

impl Default for ClassifyParams {
    fn default() -> Self {
        Self {
            cell: 0.3,
            et: 0.25,    // было 0.35 — уменьшили, чтобы заборы не проваливались
            es: 0.5,     // было 0.6
            slope: 0.15, // было 0.2
            slope_cap: 0.5, // было 0.6
        }
    }
}

#[inline]
fn cell_index(pos: &[f32; 3], min: &[f32; 3], cell: f32, nx: usize, ny: usize) -> usize {
    let xi = (((pos[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
    let yi = (((pos[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
    yi * nx + xi
}

#[inline]
fn slide_min(a: &[f32], out: &mut [f32], r: usize, dq: &mut [usize]) {
    let n = a.len(); let (mut h, mut t, mut j) = (0, 0, 0);
    for c in 0..n {
        let lo = c.saturating_sub(r); let hi = (c + r).min(n - 1);
        while j <= hi { while t > h && a[dq[t - 1]] >= a[j] { t -= 1; } dq[t] = j; t += 1; j += 1; }
        while dq[h] < lo { h += 1; }
        out[c] = a[dq[h]];
    }
}

#[inline]
fn slide_max(a: &[f32], out: &mut [f32], r: usize, dq: &mut [usize]) {
    let n = a.len(); let (mut h, mut t, mut j) = (0, 0, 0);
    for c in 0..n {
        let lo = c.saturating_sub(r); let hi = (c + r).min(n - 1);
        while j <= hi { while t > h && a[dq[t - 1]] <= a[j] { t -= 1; } dq[t] = j; t += 1; j += 1; }
        while dq[h] < lo { h += 1; }
        out[c] = a[dq[h]];
    }
}

fn morph_open(g: &[f32], out: &mut [f32], nx: usize, ny: usize, r: usize,
    t1: &mut [f32], t2: &mut [f32], sa: &mut [f32], sb: &mut [f32], dq: &mut [usize]) {
    for y in 0..ny { let s = y * nx; slide_min(&g[s..s + nx], &mut t1[s..s + nx], r, dq); }
    for x in 0..nx {
        for y in 0..ny { sa[y] = t1[y * nx + x]; }
        slide_min(&sa[..ny], &mut sb[..ny], r, dq);
        for y in 0..ny { t2[y * nx + x] = sb[y]; }
    }
    for y in 0..ny { let s = y * nx; slide_max(&t2[s..s + nx], &mut t1[s..s + nx], r, dq); }
    for x in 0..nx {
        for y in 0..ny { sa[y] = t1[y * nx + x]; }
        slide_max(&sa[..ny], &mut sb[..ny], r, dq);
        for y in 0..ny { out[y * nx + x] = sb[y]; }
    }
}

/// SMRF: устойчивый seed + прогрессивное открытие + inpaint DEM.
/// Возвращает true = земля.
pub fn classify_ground(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<bool> {
    let n = points.len();
    if n == 0 { return Vec::new(); }
    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = params.cell.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let nc = nx * ny;

    // проход 1: count, min1/min2, гистограмма Z
    let mut cnt = vec![0u32; nc];
    let mut m1 = vec![f32::INFINITY; nc];
    let mut m2 = vec![f32::INFINITY; nc];
    let mut hist = vec![0u32; 4096];
    let zmin = min[2]; let zspan = (max[2] - min[2]).max(1e-6);
    for p in points {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        cnt[i] += 1; let z = p.position[2];
        if z < m1[i] { m2[i] = m1[i]; m1[i] = z; }
        else if z > m1[i] && z < m2[i] { m2[i] = z; }
        let hb = (((z - zmin) / zspan) * 4095.0).clamp(0.0, 4095.0) as usize;
        hist[hb] += 1;
    }
    let total = n as f64; let (t1p, t10p) = ((0.01 * total) as u64, (0.10 * total) as u64);
    let (mut acc, mut p1, mut p10) = (0u64, zmin, zmin);
    let (mut g1, mut g10) = (false, false);
    for b in 0..4096 {
        acc += hist[b] as u64; let zv = zmin + (b as f32 / 4095.0) * zspan;
        if !g1 && acc >= t1p { p1 = zv; g1 = true; }
        if !g10 && acc >= t10p { p10 = zv; g10 = true; }
    }
    drop(hist);

    // устойчивый seed + заполнение пустот
    let mut zmin_surf = vec![0f32; nc];
    for i in 0..nc {
        if cnt[i] == 0 { zmin_surf[i] = f32::INFINITY; continue; }
        let mut s = if cnt[i] >= 6 && m2[i].is_finite() { m2[i] } else { m1[i] };
        s = s.max(p1 - 0.5);
        zmin_surf[i] = s;
    }
    drop(m1); drop(m2);
    let mut tmp = vec![0f32; nc];
    for _ in 0..16 {
        let mut changed = false;
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if zmin_surf[i].is_infinite() {
                    let mut b = f32::INFINITY;
                    if x > 0 { b = b.min(zmin_surf[i - 1]); }
                    if x + 1 < nx { b = b.min(zmin_surf[i + 1]); }
                    if y > 0 { b = b.min(zmin_surf[i - nx]); }
                    if y + 1 < ny { b = b.min(zmin_surf[i + nx]); }
                    tmp[i] = b; if b.is_finite() { changed = true; }
                } else { tmp[i] = zmin_surf[i]; }
            }
        }
        std::mem::swap(&mut zmin_surf, &mut tmp);
        if !changed { break; }
    }
    for i in 0..nc { if zmin_surf[i].is_infinite() { zmin_surf[i] = p10; } }

    // прогрессивное открытие -> маска объектов
    let m = nx.max(ny);
    let mut t1 = vec![0f32; nc]; let mut t2 = vec![0f32; nc];
    let mut sa = vec![0f32; m]; let mut sb = vec![0f32; m];
    let mut dq = vec![0usize; m + 1];
    let mut mask = vec![false; nc];
    let mut surf = zmin_surf.clone();
    let mut opened = vec![0f32; nc];
    for &r in &[1usize, 2, 4, 8, 16, 32, 64, 128] {
        morph_open(&surf, &mut opened, nx, ny, r, &mut t1, &mut t2, &mut sa, &mut sb, &mut dq);
        let thr = params.slope * (r as f32) * cell;
        for i in 0..nc { if surf[i] - opened[i] > thr { mask[i] = true; } surf[i] = opened[i]; }
    }
    drop(t1); drop(t2); drop(sa); drop(sb); drop(dq); drop(surf);

    // DEM: земля хранит свой min, объекты inpaint'ятся открытой поверхностью
    let mut dtm = vec![0f32; nc];
    for i in 0..nc { dtm[i] = if mask[i] { opened[i] } else { zmin_surf[i] }; }
    drop(zmin_surf); drop(opened);
    for _ in 0..24 {
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if !mask[i] { continue; }
                let (mut s, mut c) = (0f32, 0f32);
                if x > 0 { s += dtm[i - 1]; c += 1.0; }
                if x + 1 < nx { s += dtm[i + 1]; c += 1.0; }
                if y > 0 { s += dtm[i - nx]; c += 1.0; }
                if y + 1 < ny { s += dtm[i + nx]; c += 1.0; }
                if c > 0.0 { tmp[i] = s / c; } else { tmp[i] = dtm[i]; }
            }
        }
        for i in 0..nc { if mask[i] { dtm[i] = tmp[i]; } }
    }
    drop(mask); drop(tmp);

    // уклон DEM
    let mut slope = vec![0f32; nc];
    for y in 0..ny {
        for x in 0..nx {
            let i = y * nx + x;
            let l = if x > 0 { dtm[i - 1] } else { dtm[i] };
            let rr = if x + 1 < nx { dtm[i + 1] } else { dtm[i] };
            let u = if y > 0 { dtm[i - nx] } else { dtm[i] };
            let d = if y + 1 < ny { dtm[i + nx] } else { dtm[i] };
            slope[i] = (((rr - l).abs() + (d - u).abs()) / (2.0 * cell)).min(params.slope_cap);
        }
    }

    // финал: земля если точка на уровне DEM (с учётом уклона)
    points.par_iter().map(|p| {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        let nz = p.position[2] - dtm[i];
        if nz < -0.6 { return false; }
        if nz <= params.et + params.es * slope[i] { return 3; }
    }).collect()
}

/// Обёртка: 3 = земля, 1 = над землёй.
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3], params: &ClassifyParams) -> Vec<u8> {
    let ground = classify_ground(points, min, max);
    ground.iter().map(|&g| if g { 3u8 } else { 1u8 }).collect()
}