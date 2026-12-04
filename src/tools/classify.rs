use crate::data::point_cloud::Point;
use rayon::prelude::*;

pub const CLASS_NAMES: [&str; 8] = [
    "",
    "Шум выше рельефа",
    "Шум ниже рельефа",
    "Рельеф (земля)",
    "Здания",
    "Деревья / растительность",
    "Машины",
    "Люди / подвижные",
];

pub const CLASS_COLORS: [[f32; 3]; 8] = [
    [0.5, 0.5, 0.5],
    [1.0, 0.0, 0.0],
    [0.5, 0.0, 0.0],
    [0.0, 0.6, 0.1],
    [1.0, 0.55, 0.0],
    [0.0, 0.8, 0.0],
    [0.0, 0.5, 1.0],
    [1.0, 0.0, 1.0],
];

// ---- настраиваемые пороги (метры) ----
const CELL: f32 = 0.3;          // целевая ячейка сетки
const GRID_CAP: f32 = 2000.0;   // ограничение сетки по стороне (память)
const GTHR: f32 = 0.3;          // допуск «точка = земля»
const SLOPE: f32 = 0.25;        // макс. уклон рельефа для PMF
const ELEV: f32 = 0.25;         // базовый порог PMF
const BIN: f32 = 0.5;           // высота вертикального бина
const NB: usize = 64;           // число бинов (32 м)

#[inline]
fn cell_index(pos: &[f32; 3], min: &[f32; 3], cell: f32, nx: usize, ny: usize) -> usize {
    let xi = (((pos[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
    let yi = (((pos[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
    yi * nx + xi
}

/// Скользящий минимум окном 2r+1 (монотонная очередь, O(n)).
#[inline]
fn slide_min(a: &[f32], out: &mut [f32], r: usize, dq: &mut [usize]) {
    let n = a.len();
    let (mut h, mut t, mut j) = (0usize, 0usize, 0usize);
    for c in 0..n {
        let lo = c.saturating_sub(r);
        let hi = (c + r).min(n - 1);
        while j <= hi {
            while t > h && a[dq[t - 1]] >= a[j] { t -= 1; }
            dq[t] = j; t += 1; j += 1;
        }
        while dq[h] < lo { h += 1; }
        out[c] = a[dq[h]];
    }
}

#[inline]
fn slide_max(a: &[f32], out: &mut [f32], r: usize, dq: &mut [usize]) {
    let n = a.len();
    let (mut h, mut t, mut j) = (0usize, 0usize, 0usize);
    for c in 0..n {
        let lo = c.saturating_sub(r);
        let hi = (c + r).min(n - 1);
        while j <= hi {
            while t > h && a[dq[t - 1]] <= a[j] { t -= 1; }
            dq[t] = j; t += 1; j += 1;
        }
        while dq[h] < lo { h += 1; }
        out[c] = a[dq[h]];
    }
}

/// Морфологическое открытие (эрозия min + дилатация max), разделимое по строкам/столбцам.
fn morph_open(g: &[f32], out: &mut [f32], nx: usize, ny: usize, r: usize,
              t1: &mut [f32], t2: &mut [f32], sa: &mut [f32], sb: &mut [f32], dq: &mut [usize]) {
    for y in 0..ny {
        let s = y * nx;
        slide_min(&g[s..s + nx], &mut t1[s..s + nx], r, dq);
    }
    for x in 0..nx {
        for y in 0..ny { sa[y] = t1[y * nx + x]; }
        slide_min(&sa[..ny], &mut sb[..ny], r, dq);
        for y in 0..ny { t2[y * nx + x] = sb[y]; }
    }
    for y in 0..ny {
        let s = y * nx;
        slide_max(&t2[s..s + nx], &mut t1[s..s + nx], r, dq);
    }
    for x in 0..nx {
        for y in 0..ny { sa[y] = t1[y * nx + x]; }
        slide_max(&sa[..ny], &mut sb[..ny], r, dq);
        for y in 0..ny { out[y * nx + x] = sb[y]; }
    }
}

/// Классификация: PMF-земля + вертикальный профиль столбца + связные компоненты.
/// Всё O(N) на сетке, без KD-деревьев и ML — пригодно для слабых ПК.
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let n = points.len();
    if n == 0 { return Vec::new(); }

    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = CELL.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let nc = nx * ny;

    // --- проход 1: count, min1/min2, гистограмма Z ---
    let mut cnt = vec![0u32; nc];
    let mut m1 = vec![f32::INFINITY; nc];
    let mut m2 = vec![f32::INFINITY; nc];
    let mut hist = vec![0u32; 4096];
    let zmin = min[2];
    let zspan = (max[2] - min[2]).max(1e-6);
    for p in points {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        cnt[i] += 1;
        let z = p.position[2];
        if z < m1[i] { m2[i] = m1[i]; m1[i] = z; }
        else if z > m1[i] && z < m2[i] { m2[i] = z; }
        let hb = (((z - zmin) / zspan) * 4095.0).clamp(0.0, 4095.0) as usize;
        hist[hb] += 1;
    }
    let total = n as f64;
    let (t1p, t10p) = ((0.01 * total) as u64, (0.10 * total) as u64);
    let (mut acc, mut p1, mut p10) = (0u64, zmin, zmin);
    let (mut g1, mut g10) = (false, false);
    for b in 0..4096 {
        acc += hist[b] as u64;
        let zv = zmin + (b as f32 / 4095.0) * zspan;
        if !g1 && acc >= t1p { p1 = zv; g1 = true; }
        if !g10 && acc >= t10p { p10 = zv; g10 = true; }
    }
    drop(hist);

    // --- DEM: устойчивый seed + заполнение пустот + прогрессивное открытие ---
    let mut dtm = vec![0f32; nc];
    for i in 0..nc {
        if cnt[i] == 0 { dtm[i] = f32::INFINITY; continue; }
        let mut s = if cnt[i] >= 6 && m2[i].is_finite() { m2[i] } else { m1[i] };
        s = s.max(p1 - 0.5);
        dtm[i] = s;
    }
    drop(m1); drop(m2);
    let mut tmp = vec![0f32; nc];
    for _ in 0..16 {
        let mut changed = false;
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if dtm[i].is_infinite() {
                    let mut best = f32::INFINITY;
                    if x > 0 { best = best.min(dtm[i - 1]); }
                    if x + 1 < nx { best = best.min(dtm[i + 1]); }
                    if y > 0 { best = best.min(dtm[i - nx]); }
                    if y + 1 < ny { best = best.min(dtm[i + nx]); }
                    tmp[i] = best;
                    if best.is_finite() { changed = true; }
                } else { tmp[i] = dtm[i]; }
            }
        }
        std::mem::swap(&mut dtm, &mut tmp);
        if !changed { break; }
    }
    for i in 0..nc { if dtm[i].is_infinite() { dtm[i] = p10; } }

    let mut allow = vec![0f32; nc];
    let mut buf = vec![0f32; nc];
    let m = nx.max(ny);
    let mut t1 = vec![0f32; nc];
    let mut t2 = vec![0f32; nc];
    let mut sa = vec![0f32; m];
    let mut sb = vec![0f32; m];
    let mut dq = vec![0usize; m + 1];
    for &r in &[1usize, 2, 4, 8, 16, 32, 64] {
        morph_open(&dtm, &mut buf, nx, ny, r, &mut t1, &mut t2, &mut sa, &mut sb, &mut dq);
        let thr = ELEV + SLOPE * (r as f32) * cell;
        for i in 0..nc {
            let diff = dtm[i] - buf[i];
            if diff <= thr { allow[i] = (allow[i] + diff).min(5.0); }
            dtm[i] = buf[i];
        }
    }
    drop(buf); drop(t1); drop(t2); drop(sa); drop(sb); drop(dq); drop(tmp);

    // --- проход 2: нормализованная высота, бины, профиль столбца, counting sort ---
    let mut base = vec![f32::INFINITY; nc];
    let mut top = vec![f32::NEG_INFINITY; nc];
    let mut occ = vec![0u64; nc];
    let mut bins = vec![0u8; n];
    let mut offs = vec![0u32; nc + 1];
    for i in 0..nc { offs[i + 1] = offs[i] + cnt[i]; }
    let mut cursor = offs[..nc].to_vec();
    let mut order = vec![0u32; n];
    for (k, p) in points.iter().enumerate() {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        let nz = p.position[2] - dtm[i];
        let b = (((nz + BIN) / BIN).floor().max(0.0) as usize).min(NB - 1);
        bins[k] = b as u8;
        if nz < base[i] { base[i] = nz; }
        if nz > top[i] { top[i] = nz; }
        occ[i] |= 1u64 << (b as u32);
        order[cursor[i] as usize] = k as u32;
        cursor[i] += 1;
    }
    drop(cursor);

    // --- проход 3a: признаки столбца (параллельно) ---
    let mut spread = vec![0f32; nc];
    let mut fill = vec![0f32; nc];
    let mut run = vec![0u16; nc];
    spread.par_iter_mut()
        .zip(fill.par_iter_mut())
        .zip(run.par_iter_mut())
        .enumerate()
        .for_each(|(i, ((sp, fi), ru))| {
            if cnt[i] == 0 { return; }
            *sp = top[i] - base[i];
            let o = occ[i];
            let pc = o.count_ones() as f32;
            let tb = ((top[i].max(0.0) / BIN).floor() as usize).min(NB - 1);
            let sb0 = ((base[i].max(0.0) / BIN).floor() as usize).min(NB - 1);
            let span = (tb.saturating_sub(sb0) + 1).max(1) as f32;
            *fi = pc / span;
            let sb = (((base[i] + BIN) / BIN).floor().max(0.0) as usize).min(NB - 1);
            let mut r = 0u16;
            for b in sb..NB {
                if o & (1u64 << (b as u32)) != 0 { r += 1; } else { break; }
            }
            *ru = r;
        });

    // --- проход 3b: изолированный шум (последовательно) ---
    let mut labels = vec![0u8; n];
    for i in 0..nc {
        if cnt[i] == 0 { continue; }
        let start = offs[i] as usize;
        let end = offs[i + 1] as usize;
        let mut bc = [0u16; NB];
        for k in start..end { bc[bins[order[k] as usize] as usize] += 1; }
        let x = (i % nx) as i32;
        let y = (i / nx) as i32;
        let mut nbm = 0u64;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 { continue; }
                let xx = x + dx; let yy = y + dy;
                if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                    nbm |= occ[yy as usize * nx + xx as usize];
                }
            }
        }
        let o = occ[i];
        for k in start..end {
            let pi = order[k] as usize;
            let b = bins[pi] as usize;
            if bc[b] == 1 {
                let nz = points[pi].position[2] - dtm[i];
                if nz > 0.6 {
                    let mask = 7u64 << (b.saturating_sub(1) as u32);
                    let sup = (nbm | (o & !(1u64 << (b as u32)))) & mask;
                    if sup == 0 { labels[pi] = 1; }
                }
            }
        }
    }

    // --- проход 4: связные компоненты ---
    let mut col = vec![0u8; nc];
    let mut roofh = vec![0f32; nc];
    let mut seen = vec![false; nc];
    let mut stack: Vec<usize> = Vec::new();
    let mut comp: Vec<usize> = Vec::new();

    // крыши -> здания
    for s in 0..nc {
        if seen[s] || cnt[s] < 2 || base[s] < 2.0 || spread[s] > 0.45 { continue; }
        stack.clear(); comp.clear();
        stack.push(s); seen[s] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            let ux = (u % nx) as i32; let uy = (u / nx) as i32;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let xx = ux + dx; let yy = uy + dy;
                    if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                        let v = yy as usize * nx + xx as usize;
                        if !seen[v] && cnt[v] >= 2 && base[v] >= 2.0 && spread[v] <= 0.45
                            && (base[v] - base[u]).abs() <= 0.6 {
                            seen[v] = true; stack.push(v);
                        }
                    }
                }
            }
        }
        let area = comp.len() as f32 * cell * cell;
        let mut bs: Vec<f32> = comp.iter().map(|&u| base[u]).collect();
        bs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let med = bs[bs.len() / 2];
        let mt = comp.iter().map(|&u| top[u]).fold(f32::NEG_INFINITY, f32::max);
        if area >= 3.0 && comp.len() >= 8 && (med >= 2.8 || area >= 25.0) {
            for &u in &comp { col[u] = 4; roofh[u] = med; }
        } else if area <= 30.0 && mt <= 3.4 {
            for &u in &comp { col[u] = 6; }
        }
    }

    // стены рядом со зданиями
    for u in 0..nc {
        if col[u] != 4 || roofh[u] <= 0.0 { continue; }
        let rh = roofh[u];
        let ux = (u % nx) as i32; let uy = (u / nx) as i32;
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let xx = ux + dx; let yy = uy + dy;
                if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                    let v = yy as usize * nx + xx as usize;
                    if col[v] == 0 && cnt[v] > 0 && base[v] <= 0.5
                        && top[v] >= rh - 1.5 && top[v] <= rh + 0.6
                        && run[v] as f32 >= (0.6 * top[v] / BIN).max(2.0) {
                        col[v] = 4;
                    }
                }
            }
        }
    }

    // прочие объекты: машины / люди / заборы / растительность
    seen.fill(false);
    for s in 0..nc {
        if seen[s] || col[s] != 0 || cnt[s] == 0 || top[s] <= 0.6 || base[s] > 0.8 { continue; }
        stack.clear(); comp.clear();
        stack.push(s); seen[s] = true;
        let (mut minx, mut maxx, mut miny, mut maxy) = (nx, 0usize, ny, 0usize);
        let mut mt = f32::NEG_INFINITY;
        while let Some(u) = stack.pop() {
            comp.push(u);
            let ux = u % nx; let uy = u / nx;
            minx = minx.min(ux); maxx = maxx.max(ux);
            miny = miny.min(uy); maxy = maxy.max(uy);
            mt = mt.max(top[u]);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let xx = ux as i32 + dx; let yy = uy as i32 + dy;
                    if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                        let v = yy as usize * nx + xx as usize;
                        if !seen[v] && col[v] == 0 && cnt[v] > 0 && top[v] > 0.6
                            && base[v] <= 0.8 && (top[v] - top[u]).abs() <= 0.8 {
                            seen[v] = true; stack.push(v);
                        }
                    }
                }
            }
        }
        let area = comp.len() as f32 * cell * cell;
        let wd = (maxx - minx + 1) as f32 * cell;
        let hd = (maxy - miny + 1) as f32 * cell;
        let mxd = wd.max(hd); let mnd = wd.min(hd);
        let up_thr = 0.6 * mt;
        let (mut sum, mut sum2, mut nu) = (0f64, 0f64, 0u32);
        for &u in &comp {
            if top[u] > up_thr { let t = top[u] as f64; sum += t; sum2 += t * t; nu += 1; }
        }
        let sd = if nu > 0 {
            (sum2 / nu as f64 - (sum / nu as f64).powi(2)).max(0.0).sqrt() as f32
        } else { 0.0 };
        if area <= 1.6 && mt >= 1.0 && mt <= 2.4 && mxd <= 1.5 {
            for &u in &comp { col[u] = 7; }
        } else if area >= 1.2 && area <= 30.0 && mt >= 0.9 && mt <= 3.4
            && sd < 0.5 && mxd <= 6.5 && mnd <= 3.0 {
            for &u in &comp { col[u] = 6; }
        } else if mxd > 6.0 && mnd < 0.8 && sd < 0.3 {
            for &u in &comp { col[u] = 4; }
        } else {
            for &u in &comp { col[u] = 5; }
        }
    }

    // оставшиеся столбцы
    for i in 0..nc {
        if col[i] != 0 || cnt[i] == 0 { continue; }
        if base[i] > 0.5 && spread[i] > 0.8 { col[i] = 5; }
        else if top[i] > 0.35 && (spread[i] > 0.25 || fill[i] < 0.6) { col[i] = 5; }
        else { col[i] = 3; }
    }

    // возврат фрагментов машин/людей (дорастание метки на соседние объектные ячейки)
    for _ in 0..2 {
        let mut newcol = col.clone();
        for i in 0..nc {
            if cnt[i] == 0 || base[i] > 0.8 || top[i] <= 0.35 || top[i] > 3.4 || col[i] == 4 { continue; }
            let x = (i % nx) as i32; let y = (i / nx) as i32;
            let (mut n6, mut n7) = (false, false);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let xx = x + dx; let yy = y + dy;
                    if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                        let v = yy as usize * nx + xx as usize;
                        if col[v] == 6 { n6 = true; }
                        if col[v] == 7 { n7 = true; }
                    }
                }
            }
            if n6 && col[i] != 7 { newcol[i] = 6; }
            else if n7 && col[i] != 6 && top[i] <= 2.4 { newcol[i] = 7; }
        }
        col = newcol;
    }

    // --- итоговая метка точки (параллельно) ---
    points.par_iter().enumerate().map(|(k, p)| {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        let nz = p.position[2] - dtm[i];
        if nz < -0.6 { return 2; }
        if nz > 40.0 { return 1; }
        if labels[k] == 1 { return 1; }
        if nz <= GTHR + allow[i] { return 3; }
        let cl = col[i];
        if (4..=7).contains(&cl) { return cl; }
        if cl == 3 { return 3; }
        if nz <= 0.6 { return 3; }
        0
    }).collect()
}