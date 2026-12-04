use crate::data::point_cloud::Point;
use rayon::prelude::*;

pub const CLASS_NAMES: [&str; 8] = [
    "", "Шум выше рельефа", "Шум ниже рельефа", "Рельеф (земля)",
    "Здания", "Деревья / растительность", "Машины", "Люди / подвижные",
];
pub const CLASS_COLORS: [[f32; 3]; 8] = [
    [0.5,0.5,0.5],[1.0,0.0,0.0],[0.5,0.0,0.0],[0.0,0.6,0.1],
    [1.0,0.55,0.0],[0.0,0.8,0.0],[0.0,0.5,1.0],[1.0,0.0,1.0],
];

// Параметры сетки и SMRF
const CELL: f32 = 0.3;
const GRID_CAP: f32 = 2000.0;
const SLOPE: f32 = 0.2;
const ET: f32 = 0.35;
const ES: f32 = 0.6;
const SLOPE_CAP: f32 = 0.6;
const BIN: f32 = 0.5;
const NB: usize = 64;

// Эталонный силуэт машины (нормированная высота вдоль длины, перед->зад)
const CAR_PROFILE: [f32; 8] = [0.62, 0.80, 0.97, 1.00, 1.00, 0.93, 0.75, 0.60];

#[inline]
fn cell_index(pos: &[f32; 3], min: &[f32; 3], cell: f32, nx: usize, ny: usize) -> usize {
    let xi = (((pos[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
    let yi = (((pos[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
    yi * nx + xi
}

#[inline]
fn slide_min(a: &[f32], out: &mut [f32], r: usize, dq: &mut [usize]) {
    let n = a.len();
    let (mut h, mut t, mut j) = (0, 0, 0);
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
    let (mut h, mut t, mut j) = (0, 0, 0);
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

/// Проверка ствола: slice 10 см на высоте 0.3..2.0 м, цилиндр r=0.3, >=1/3 окружности точками.
fn trunk_present(buf: &[(f32, f32, f32)]) -> bool {
    let mut z0 = 0.3f32;
    while z0 < 2.0 {
        let mut cx = 0f32; let mut cy = 0f32; let mut cnt = 0u32;
        let mut zmin = f32::INFINITY; let mut zmax = f32::NEG_INFINITY;
        for &(x, y, nz) in buf {
            if nz >= z0 && nz < z0 + 0.1 {
                cx += x; cy += y; cnt += 1;
                if nz < zmin { zmin = nz; }
                if nz > zmax { zmax = nz; }
            }
        }
        if cnt >= 12 {
            cx /= cnt as f32; cy /= cnt as f32;
            let mut sec = [false; 12];
            let mut occ = 0u32;
            for &(x, y, nz) in buf {
                if nz >= z0 && nz < z0 + 0.1 {
                    let dx = x - cx; let dy = y - cy;
                    if dx * dx + dy * dy <= 0.09 {
                        let a = (dy.atan2(dx) + std::f32::consts::PI) / (2.0 * std::f32::consts::PI);
                        let s = ((a * 12.0) as usize).min(11);
                        if !sec[s] { sec[s] = true; occ += 1; }
                    }
                }
            }
            if occ >= 4 && (zmax - zmin) >= 0.05 { return true; }
        }
        z0 += 0.1;
    }
    false
}

pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let n = points.len();
    if n == 0 { return Vec::new(); }
    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = CELL.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let nc = nx * ny;

    // Проход 1: count, min1/min2, гистограмма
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

    // Min-поверхность + заполнение пустот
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
                    tmp[i] = b;
                    if b.is_finite() { changed = true; }
                } else { tmp[i] = zmin_surf[i]; }
            }
        }
        std::mem::swap(&mut zmin_surf, &mut tmp);
        if !changed { break; }
    }
    for i in 0..nc { if zmin_surf[i].is_infinite() { zmin_surf[i] = p10; } }

    // SMRF: прогрессивное открытие + маска объектов
    let m = nx.max(ny);
    let mut t1 = vec![0f32; nc]; let mut t2 = vec![0f32; nc];
    let mut sa = vec![0f32; m]; let mut sb = vec![0f32; m];
    let mut dq = vec![0usize; m + 1];
    let mut mask = vec![false; nc];
    let mut surf = zmin_surf.clone();
    let mut opened = vec![0f32; nc];
    for &r in &[1usize, 2, 4, 8, 16, 32, 64, 128] {
        morph_open(&surf, &mut opened, nx, ny, r, &mut t1, &mut t2, &mut sa, &mut sb, &mut dq);
        let thr = SLOPE * (r as f32) * cell;
        for i in 0..nc { if surf[i] - opened[i] > thr { mask[i] = true; } surf[i] = opened[i]; }
    }
    // DEM = inpaint
    let mut dtm = vec![0f32; nc];
    for i in 0..nc { dtm[i] = if mask[i] { opened[i] } else { zmin_surf[i] }; }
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
    // Уклон DEM
    let mut slope = vec![0f32; nc];
    for y in 0..ny {
        for x in 0..nx {
            let i = y * nx + x;
            let l = if x > 0 { dtm[i - 1] } else { dtm[i] };
            let rr = if x + 1 < nx { dtm[i + 1] } else { dtm[i] };
            let u = if y > 0 { dtm[i - nx] } else { dtm[i] };
            let d = if y + 1 < ny { dtm[i + nx] } else { dtm[i] };
            slope[i] = (((rr - l).abs() + (d - u).abs()) / (2.0 * cell)).min(SLOPE_CAP);
        }
    }
    drop(t1); drop(t2); drop(sa); drop(sb); drop(dq);
    drop(surf); drop(opened); drop(tmp); drop(zmin_surf);

    // Проход 2: nz, бины, профиль столбца, counting sort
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

    // Признаки столбца
    let mut spread = vec![0f32; nc];
    let mut fill = vec![0f32; nc];
    let mut run = vec![0u16; nc];
    spread.par_iter_mut().zip(fill.par_iter_mut()).zip(run.par_iter_mut()).enumerate()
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
            for b in sb..NB { if o & (1u64 << (b as u32)) != 0 { r += 1; } else { break; } }
            *ru = r;
        });

    // Изолированный шум
    let mut labels = vec![0u8; n];
    for i in 0..nc {
        if cnt[i] == 0 { continue; }
        let start = offs[i] as usize; let end = offs[i + 1] as usize;
        let mut bc = [0u16; NB];
        for k in start..end { bc[bins[order[k] as usize] as usize] += 1; }
        let x = (i % nx) as i32; let y = (i / nx) as i32;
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
            let pi = order[k] as usize; let b = bins[pi] as usize;
            if bc[b] == 1 {
                let nz = points[pi].position[2] - dtm[i];
                if nz > 0.6 {
                    let maskb = 7u64 << (b.saturating_sub(1) as u32);
                    if ((nbm | (o & !(1u64 << (b as u32)))) & maskb) == 0 { labels[pi] = 1; }
                }
            }
        }
    }

    // Компоненты и шаблоны
    let mut col = vec![0u8; nc];
    let mut roofh = vec![0f32; nc];
    let mut seen = vec![false; nc];
    let mut stack: Vec<usize> = Vec::new();
    let mut comp: Vec<usize> = Vec::new();
    let mut buf: Vec<(f32, f32, f32)> = Vec::new();

    // Крыши -> здания
    for s in 0..nc {
        if seen[s] || cnt[s] < 2 || base[s] < 2.0 || spread[s] > 0.45 { continue; }
        stack.clear(); comp.clear(); stack.push(s); seen[s] = true;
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
        if area >= 3.0 && comp.len() >= 8 && (med >= 2.8 || area >= 25.0) {
            for &u in &comp { col[u] = 4; roofh[u] = med; }
        }
    }
    // Стены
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

    // Объекты: машины, деревья, заборы, люди
    seen.fill(false);
    for s in 0..nc {
        if seen[s] || col[s] != 0 || cnt[s] == 0 || top[s] <= 0.6 || base[s] > 0.9 { continue; }
        stack.clear(); comp.clear(); stack.push(s); seen[s] = true;
        let (mut minx, mut maxx, mut miny, mut maxy) = (nx, 0usize, ny, 0usize);
        let mut mt = f32::NEG_INFINITY; let mut bmin = f32::INFINITY;
        while let Some(u) = stack.pop() {
            comp.push(u);
            let ux = u % nx; let uy = u / nx;
            minx = minx.min(ux); maxx = maxx.max(ux);
            miny = miny.min(uy); maxy = maxy.max(uy);
            mt = mt.max(top[u]); bmin = bmin.min(base[u]);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let xx = ux as i32 + dx; let yy = uy as i32 + dy;
                    if xx >= 0 && xx < nx as i32 && yy >= 0 && yy < ny as i32 {
                        let v = yy as usize * nx + xx as usize;
                        if !seen[v] && col[v] == 0 && cnt[v] > 0 && top[v] > 0.6
                            && base[v] <= 0.9 && (top[v] - top[u]).abs() <= 0.8 {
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
        let height = mt - bmin;
        let has_canopy = mt > 2.5 && height > 1.5;

        // Собираем точки компонента для PCA и профиля
        buf.clear();
        for &u in &comp {
            let st = offs[u] as usize; let en = offs[u + 1] as usize;
            for k in st..en {
                let pi = order[k] as usize;
                buf.push((points[pi].position[0], points[pi].position[1], points[pi].position[2] - dtm[u]));
            }
        }

        // PCA по XY -> ориентированный бокс
        let (mut mx, mut my) = (0f32, 0f32);
        for &(x, y, _) in &buf { mx += x; my += y; }
        let nn = buf.len().max(1) as f32; mx /= nn; my /= nn;
        let (mut sxx, mut syy, mut sxy) = (0f32, 0f32, 0f32);
        for &(x, y, _) in &buf {
            let dx = x - mx; let dy = y - my;
            sxx += dx * dx; syy += dy * dy; sxy += dx * dy;
        }
        sxx /= nn; syy /= nn; sxy /= nn;
        let tr = sxx + syy;
        let det = sxx * syy - sxy * sxy;
        let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
        let l1 = tr / 2.0 + disc;
        let (ax, ay) = if sxy.abs() > 1e-6 {
            (l1 - syy, sxy)
        } else if sxx >= syy {
            (1.0, 0.0)
        } else {
            (0.0, 1.0)
        };
        let al = (ax * ax + ay * ay).sqrt().max(1e-6);
        let (ax, ay) = (ax / al, ay / al);

        let (mut umin, mut umax, mut vmin, mut vmax) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for &(x, y, _) in &buf {
            let dx = x - mx; let dy = y - my;
            let u = dx * ax + dy * ay;
            let v = -dx * ay + dy * ax;
            if u < umin { umin = u; } if u > umax { umax = u; }
            if v < vmin { vmin = v; } if v > vmax { vmax = v; }
        }
        let L = umax - umin;
        let W = vmax - vmin;

        // Профиль высот вдоль длины (8 срезов)
        let mut prof = [0f32; 8];
        if L > 1e-3 {
            for &(x, y, nz) in &buf {
                let dx = x - mx; let dy = y - my;
                let u = dx * ax + dy * ay;
                let b = (((u - umin) / L) * 8.0).clamp(0.0, 7.999) as usize;
                if nz > prof[b] { prof[b] = nz; }
            }
        }
        let pmax = prof.iter().cloned().fold(0f32, f32::max).max(1e-3);
        let mut err = 0f32;
        for b in 0..8 { err += (prof[b] / pmax - CAR_PROFILE[b]).abs(); }
        err /= 8.0;

        // ШАБЛОН МАШИНЫ
        let is_car = L >= 2.5 && L <= 6.5 && W >= 1.2 && W <= 2.6
            && height >= 0.9 && height <= 2.3
            && bmin > 0.05 && bmin < 0.6 && err < 0.20 && !has_canopy;

        // СТВОЛ ДЕРЕВА
        let is_trunk = has_canopy && trunk_present(&buf);

        // ЗАБОР / ПАНЕЛЬ
        let is_fence = (mnd < 0.6 && mxd > 2.0 && mt >= 0.6 && mt <= 2.6)
            || (mnd < 0.5 && mxd <= 2.0 && mt >= 0.6 && mt <= 2.6 && (mxd / mnd.max(0.1)) > 2.5);

        // ЧЕЛОВЕК
        let is_person = area <= 1.6 && mt >= 1.0 && mt <= 2.4
            && mxd >= 0.45 && mxd <= 1.1 && mnd >= 0.25
            && (mxd / mnd.max(0.1)) <= 2.6 && bmin <= 0.3 && !has_canopy;

        // СТОЛБ
        let is_post = !has_canopy && mxd < 0.45 && mt >= 0.8 && mt <= 2.6;

        if is_car { for &u in &comp { col[u] = 6; } }
        else if is_trunk { for &u in &comp { col[u] = 5; } }
        else if is_fence { for &u in &comp { col[u] = 4; } }
        else if is_person { for &u in &comp { col[u] = 7; } }
        else if is_post { for &u in &comp { col[u] = 4; } }
        else { for &u in &comp { col[u] = 5; } }
    }

    // Оставшиеся столбцы
    for i in 0..nc {
        if col[i] != 0 || cnt[i] == 0 { continue; }
        if base[i] > 0.5 && spread[i] > 0.8 { col[i] = 5; }
        else if top[i] > 0.35 && (spread[i] > 0.25 || fill[i] < 0.6) { col[i] = 5; }
        else { col[i] = 3; }
    }

    // Возврат фрагментов машин/людей
    for _ in 0..2 {
        let mut newcol = col.clone();
        for i in 0..nc {
            if cnt[i] == 0 || base[i] > 0.9 || top[i] <= 0.35 || top[i] > 3.4 || col[i] == 4 || col[i] == 5 { continue; }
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

    // Итог
    points.par_iter().enumerate().map(|(k, p)| {
        let i = cell_index(&p.position, &min, cell, nx, ny);
        let nz = p.position[2] - dtm[i];
        if nz < -0.6 { return 2; }
        if nz > 40.0 { return 1; }
        if labels[k] == 1 { return 1; }
        if nz <= ET + ES * slope[i] { return 3; }
        let cl = col[i];
        if (4..=7).contains(&cl) { return cl; }
        if cl == 3 { return 3; }
        if nz <= 0.6 { return 3; }
        0
    }).collect()
}