/// Равномерная 3D-сетка. Значения нормализованы в 0..1, изоповерхность — 0.5:
/// > 0.5 внутри, < 0.5 снаружи. Значение построено из знакового расстояния
/// до границы маски (в вокселях).
pub struct Field3D {
    pub nx: usize,
    pub ny: usize,
    pub nz: usize,
    pub data: Vec<f32>,
    pub origin: [f32; 3],
    pub voxel: f32,
}

impl Field3D {
    #[inline]
    pub fn at(&self, i: usize, j: usize, k: usize) -> f32 {
        self.data[i + j * self.nx + k * self.nx * self.ny]
    }
}

/// Строит поле расстояний по видимым точкам облака.
///
/// `resolution` — число узлов по максимальной оси (128/192/256),
/// `smooth` — степень сглаживания 1..10,
/// `inflate_vox` — добавка к радиусу оболочки в вокселях (0..4).
pub fn build_field(points: &[[f32; 3]], resolution: usize, smooth: usize, inflate_vox: f32, iso_base: f32, fill_inside: bool, fill_radius: usize) -> Field3D {
    let res = resolution.clamp(32, 320);
    let margin = 4usize;
    let usable = (res as f32 - 2.0 * margin as f32).max(8.0);

    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for p in points {
        for k in 0..3 {
            mn[k] = mn[k].min(p[k]);
            mx[k] = mx[k].max(p[k]);
        }
    }
    if points.is_empty() {
        mn = [0.0; 3];
        mx = [0.0; 3];
    }
    for k in 0..3 {
        if !(mx[k] > mn[k]) {
            mx[k] = mn[k] + 0.01;
        }
    }
    let ext = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
    let max_ext = ext[0].max(ext[1]).max(ext[2]).max(1e-4);
    let voxel = max_ext / usable;
    let dims = |e: f32| -> usize { (e / voxel).ceil() as usize + 1 + 2 * margin };
    let nx = dims(ext[0]);
    let ny = dims(ext[1]);
    let nz = dims(ext[2]);
    let origin = [
        mn[0] - margin as f32 * voxel,
        mn[1] - margin as f32 * voxel,
        mn[2] - margin as f32 * voxel,
    ];
    let total = nx * ny * nz;
    let plane = nx * ny;

    // Чистое 3D-поле расстояний до видимых точек — без 2D-проекций,
    // столбиков и агрессивного раздутия: так сохраняются ажурные крылья.
    let iso_radius = iso_base.clamp(0.5, 2.0) + inflate_vox.clamp(0.0, 4.0);
    let far = iso_radius * 3.0 + 2.0;

    let mut dist = vec![f32::INFINITY; total];
    const R: i32 = 3;
    for p in points {
        let gx = (p[0] - origin[0]) / voxel;
        let gy = (p[1] - origin[1]) / voxel;
        let gz = (p[2] - origin[2]) / voxel;
        if gx < 0.0 || gy < 0.0 || gz < 0.0 {
            continue;
        }
        let ci = gx.round() as i32;
        let cj = gy.round() as i32;
        let ck = gz.round() as i32;
        for dk in -R..=R {
            let kk = ck + dk;
            if kk < 0 || kk >= nz as i32 {
                continue;
            }
            let dz = kk as f32 - gz;
            let dz2 = dz * dz;
            for dj in -R..=R {
                let jj = cj + dj;
                if jj < 0 || jj >= ny as i32 {
                    continue;
                }
                let dy = jj as f32 - gy;
                let dyz2 = dy * dy + dz2;
                let row = (jj as usize) * nx + (kk as usize) * plane;
                for di in -R..=R {
                    let ii = ci + di;
                    if ii < 0 || ii >= nx as i32 {
                        continue;
                    }
                    let dx = ii as f32 - gx;
                    let d = (dx * dx + dyz2).sqrt();
                    let idx = row + ii as usize;
                    if d < dist[idx] {
                        dist[idx] = d;
                    }
                }
            }
        }
    }
    for v in dist.iter_mut() {
        if *v > far {
            *v = far;
        }
    }

    // Один лёгкий проход размытия: сохраняет тонкие крылья и отверстия.
    let smooth = smooth.clamp(1, 10);
    let sigma = 0.55 + (smooth as f32 - 1.0) * 0.08;
    let kernel = gaussian_kernel(sigma);
    blur_axis(&mut dist, nx, ny, nz, 0, &kernel);
    blur_axis(&mut dist, nx, ny, nz, 1, &kernel);
    blur_axis(&mut dist, nx, ny, nz, 2, &kernel);
    for v in dist.iter_mut() {
        if *v > far {
            *v = far;
        }
    }

    // Заполняем только замкнутые внутренние полости (flood fill снаружи).
    let mut solid: Vec<u8> = dist.iter().map(|&v| if v <= iso_radius { 1 } else { 0 }).collect();
    clear_boundary(&mut solid, nx, ny, nz);
    // Мелкий мусор/камни: оставляем главную компоненту (26-связность)
    // и части больше 5% от её объёма.
    filter_large_components(&mut solid, nx, ny, nz, 0.05);
    for idx in 0..total {
        if solid[idx] == 0 && dist[idx] <= iso_radius {
            dist[idx] = far;
        }
    }
    if fill_inside {
        let r = fill_radius.min(16);
        if r > 0 {
            solid = spherical_dilate(&solid, nx, ny, nz, r);
        }
        fill_cavities(&mut solid, nx, ny, nz);
        if r > 0 {
            solid = spherical_erode(&solid, nx, ny, nz, r);
            clear_boundary(&mut solid, nx, ny, nz);
        }
        for idx in 0..total {
            if solid[idx] == 1 {
                if dist[idx] > iso_radius { dist[idx] = 0.0; }
            } else if dist[idx] <= iso_radius {
                dist[idx] = far;
            }
        }
    }

    // Внешняя воздушная рамка: граничные слои строго снаружи изоповерхности,
    // чтобы Marching Cubes гарантированно замкнул сетку.
    let air = iso_radius + 10.0;
    for k in 0..nz {
        for j in 0..ny {
            dist[j * nx + k * plane] = air;
            dist[(nx - 1) + j * nx + k * plane] = air;
        }
        for i in 0..nx {
            dist[i + k * plane] = air;
            dist[i + (ny - 1) * nx + k * plane] = air;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            dist[i + j * nx] = air;
            dist[i + j * nx + (nz - 1) * plane] = air;
        }
    }

    // Нормализация: 0.5 — изоповерхность, внутри > 0.5.
    let scale = 0.5 / iso_radius.max(0.5);
    for v in dist.iter_mut() {
        *v = (0.5 + (iso_radius - *v) * scale).clamp(0.0, 1.0);
    }

    Field3D { nx, ny, nz, data: dist, origin, voxel }
}


fn filter_large_components(solid: &mut [u8], nx: usize, ny: usize, nz: usize, min_frac: f32) {
    let total = nx * ny * nz;
    let plane = nx * ny;
    let mut label = vec![0u32; total];
    let mut sizes: Vec<u32> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..total {
        if solid[start] == 0 || label[start] != 0 { continue; }
        let id = sizes.len() as u32 + 1;
        sizes.push(0);
        label[start] = id;
        stack.clear();
        stack.push(start);
        let mut count = 0u32;
        while let Some(idx) = stack.pop() {
            count += 1;
            let i = idx % nx;
            let j = (idx / nx) % ny;
            let k = idx / plane;
            for dk in -1i32..=1 {
                let kk = k as i32 + dk;
                if kk < 0 || kk >= nz as i32 { continue; }
                for dj in -1i32..=1 {
                    let jj = j as i32 + dj;
                    if jj < 0 || jj >= ny as i32 { continue; }
                    for di in -1i32..=1 {
                        if di == 0 && dj == 0 && dk == 0 { continue; }
                        let ii = i as i32 + di;
                        if ii < 0 || ii >= nx as i32 { continue; }
                        let nidx = ii as usize + jj as usize * nx + kk as usize * plane;
                        if solid[nidx] == 1 && label[nidx] == 0 {
                            label[nidx] = id;
                            stack.push(nidx);
                        }
                    }
                }
            }
        }
        sizes[id as usize - 1] = count;
    }
    if sizes.is_empty() { return; }
    let largest = *sizes.iter().max().unwrap_or(&0) as f32;
    let thr = (largest * min_frac).max(1.0);
    for idx in 0..total {
        let l = label[idx];
        if l != 0 && (sizes[l as usize - 1] as f32) < thr {
            solid[idx] = 0;
        }
    }
}

fn clear_boundary(mask: &mut [u8], nx: usize, ny: usize, nz: usize) {
    let plane = nx * ny;
    for k in 0..nz {
        for j in 0..ny {
            mask[j * nx + k * plane] = 0;
            mask[(nx - 1) + j * nx + k * plane] = 0;
        }
        for i in 0..nx {
            mask[i + k * plane] = 0;
            mask[i + (ny - 1) * nx + k * plane] = 0;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            mask[i + j * nx] = 0;
            mask[i + j * nx + (nz - 1) * plane] = 0;
        }
    }
}

/// Заливает пустые воксели, недостижимые снаружи, — внутренние полости.
fn fill_cavities(solid: &mut [u8], nx: usize, ny: usize, nz: usize) {
    let total = nx * ny * nz;
    let plane = nx * ny;
    let mut outside = vec![0u8; total];
    let mut stack: Vec<usize> = Vec::new();
    let seed = |idx: usize, solid: &[u8], outside: &mut [u8], stack: &mut Vec<usize>| {
        if solid[idx] == 0 && outside[idx] == 0 {
            outside[idx] = 1;
            stack.push(idx);
        }
    };
    for k in 0..nz {
        for j in 0..ny {
            seed(j * nx + k * plane, &*solid, &mut outside, &mut stack);
            seed((nx - 1) + j * nx + k * plane, &*solid, &mut outside, &mut stack);
        }
        for i in 0..nx {
            seed(i + k * plane, &*solid, &mut outside, &mut stack);
            seed(i + (ny - 1) * nx + k * plane, &*solid, &mut outside, &mut stack);
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            seed(i + j * nx, &*solid, &mut outside, &mut stack);
            seed(i + j * nx + (nz - 1) * plane, &*solid, &mut outside, &mut stack);
        }
    }
    while let Some(idx) = stack.pop() {
        let i = idx % nx;
        let j = (idx / nx) % ny;
        let k = idx / plane;
        let push = |ii: usize, jj: usize, kk: usize, outside: &mut [u8], stack: &mut Vec<usize>| {
            let nidx = ii + jj * nx + kk * plane;
            if solid[nidx] == 0 && outside[nidx] == 0 {
                outside[nidx] = 1;
                stack.push(nidx);
            }
        };
        if i > 0 { push(i - 1, j, k, &mut outside, &mut stack); }
        if i + 1 < nx { push(i + 1, j, k, &mut outside, &mut stack); }
        if j > 0 { push(i, j - 1, k, &mut outside, &mut stack); }
        if j + 1 < ny { push(i, j + 1, k, &mut outside, &mut stack); }
        if k > 0 { push(i, j, k - 1, &mut outside, &mut stack); }
        if k + 1 < nz { push(i, j, k + 1, &mut outside, &mut stack); }
    }
    for idx in 0..total {
        if solid[idx] == 0 && outside[idx] == 0 {
            solid[idx] = 1;
        }
    }
}

const EDT_FAR: f32 = 1.0e12;

fn thread_count(limit: usize) -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
        .min(limit.max(1)).max(1)
}

/// Точное одномерное преобразование расстояния (Felzenszwalb) в квадратах.
fn edt1d(f: &[f32], d: &mut [f32], v: &mut [usize], zz: &mut [f32]) {
    let n = f.len();
    if n == 0 { return; }
    let mut k = 0usize;
    v[0] = 0;
    zz[0] = -1.0e30;
    zz[1] = 1.0e30;
    for q in 1..n {
        let fq = f[q] + (q * q) as f32;
        let mut s = 0.0f32;
        loop {
            let p = v[k];
            let fp = f[p] + (p * p) as f32;
            s = (fq - fp) / (2.0 * (q as f32 - p as f32));
            if k > 0 && s <= zz[k] { k -= 1; } else { break; }
        }
        k += 1;
        v[k] = q;
        zz[k] = s;
        zz[k + 1] = 1.0e30;
    }
    k = 0;
    for q in 0..n {
        while zz[k + 1] < q as f32 { k += 1; }
        let p = v[k];
        let dq = q as f32 - p as f32;
        d[q] = dq * dq + f[p];
    }
}

/// Евклидово расстояние (в вокселях) до ближайшего вокселя `target`.
/// Три сепарабельных прохода EDT, распараллеленных по слоям/столбцам.
fn edt_distance(mask: &[u8], nx: usize, ny: usize, nz: usize, target: u8) -> Vec<f32> {
    let total = nx * ny * nz;
    let plane = nx * ny;
    let mut f = vec![EDT_FAR; total];
    for i in 0..total {
        if mask[i] == target { f[i] = 0.0; }
    }

    // X: независимые строки, параллельно по слоям Z.
    let nt = thread_count(nz);
    let zchunk = (nz + nt - 1) / nt;
    std::thread::scope(|sc| {
        for block in f.chunks_mut(zchunk * plane) {
            sc.spawn(move || {
                let kk = block.len() / plane;
                let mut line = vec![0.0f32; nx];
                let mut out = vec![0.0f32; nx];
                let mut v = vec![0usize; nx];
                let mut zz = vec![0.0f32; nx + 1];
                for k in 0..kk {
                    for j in 0..ny {
                        let off = (k * ny + j) * nx;
                        line.copy_from_slice(&block[off..off + nx]);
                        edt1d(&line, &mut out, &mut v, &mut zz);
                        block[off..off + nx].copy_from_slice(&out);
                    }
                }
            });
        }
    });

    // Y: параллельно по слоям Z.
    let nt = thread_count(nz);
    let zchunk = (nz + nt - 1) / nt;
    std::thread::scope(|sc| {
        for block in f.chunks_mut(zchunk * plane) {
            sc.spawn(move || {
                let kk = block.len() / plane;
                let mut line = vec![0.0f32; ny];
                let mut out = vec![0.0f32; ny];
                let mut v = vec![0usize; ny];
                let mut zz = vec![0.0f32; ny + 1];
                for k in 0..kk {
                    for i in 0..nx {
                        for j in 0..ny { line[j] = block[i + j * nx + k * plane]; }
                        edt1d(&line, &mut out, &mut v, &mut zz);
                        for j in 0..ny { block[i + j * nx + k * plane] = out[j]; }
                    }
                }
            });
        }
    });

    // Z: параллельно по непересекающимся диапазонам столбцов X.
    let total_len = f.len();
    let ptr = f.as_mut_ptr() as usize;
    let nt = thread_count(nx);
    let per = (nx + nt - 1) / nt;
    std::thread::scope(|sc| {
        for t in 0..nt {
            let i0 = t * per;
            let i1 = (i0 + per).min(nx);
            if i0 >= i1 { continue; }
            sc.spawn(move || {
                // Каждый поток пишет только в свои столбцы i ∈ [i0, i1) — индексы не пересекаются.
                let f = unsafe { std::slice::from_raw_parts_mut(ptr as *mut f32, total_len) };
                let mut line = vec![0.0f32; nz];
                let mut out = vec![0.0f32; nz];
                let mut v = vec![0usize; nz];
                let mut zz = vec![0.0f32; nz + 1];
                for j in 0..ny {
                    for i in i0..i1 {
                        for k in 0..nz { line[k] = f[i + j * nx + k * plane]; }
                        edt1d(&line, &mut out, &mut v, &mut zz);
                        for k in 0..nz { f[i + j * nx + k * plane] = out[k]; }
                    }
                }
            });
        }
    });

    for v in f.iter_mut() { *v = v.sqrt(); }
    f
}

fn spherical_dilate(solid: &[u8], nx: usize, ny: usize, nz: usize, r: usize) -> Vec<u8> {
    let d = edt_distance(solid, nx, ny, nz, 1);
    let rr = r as f32 + 0.5;
    solid.iter().zip(d).map(|(&s, &v)| if s == 1 || v <= rr { 1 } else { 0 }).collect()
}

fn spherical_erode(solid: &[u8], nx: usize, ny: usize, nz: usize, r: usize) -> Vec<u8> {
    let d = edt_distance(solid, nx, ny, nz, 0);
    let rr = r as f32 + 0.5;
    solid.iter().zip(d).map(|(&s, &v)| if s == 1 && v > rr { 1 } else { 0 }).collect()
}

/// В нижних 55% высоты модели заполняет колонку от основания до верхней
/// твёрдой «крышки», убирая теневую пустоту под козырьком постамента.
fn fill_pedestal_columns(solid: &mut [u8], nx: usize, ny: usize, nz: usize, base_k: usize) {
    let plane = nx * ny;
    let top_limit = (base_k + ((nz - base_k) as f32 * 0.55) as usize).min(nz - 1);
    for j in 0..ny {
        for i in 0..nx {
            let mut cap = None;
            let mut k = top_limit;
            loop {
                if solid[i + j * nx + k * plane] == 1 {
                    cap = Some(k);
                    break;
                }
                if k == base_k {
                    break;
                }
                k -= 1;
            }
            if let Some(kt) = cap {
                for kk in base_k..kt {
                    solid[i + j * nx + kk * plane] = 1;
                }
            }
        }
    }
}

/// Убирает мелкие изолированные островки 2D-маски (площадь < min_area),
/// чтобы отдельные камни на земле не превращались в столбики.
fn remove_small_islands_2d(mask: &[u8], nx: usize, ny: usize, min_area: usize) -> Vec<u8> {
    let total = nx * ny;
    let mut seen = vec![0u8; total];
    let mut out = vec![0u8; total];
    let mut stack: Vec<usize> = Vec::new();
    let mut comp: Vec<usize> = Vec::new();
    for start in 0..total {
        if mask[start] == 0 || seen[start] == 1 { continue; }
        comp.clear();
        stack.clear();
        stack.push(start);
        seen[start] = 1;
        while let Some(idx) = stack.pop() {
            comp.push(idx);
            let i = idx % nx;
            let j = idx / nx;
            let mut push = |ii: usize, jj: usize, seen: &mut [u8], stack: &mut Vec<usize>| {
                let nidx = ii + jj * nx;
                if mask[nidx] == 1 && seen[nidx] == 0 {
                    seen[nidx] = 1;
                    stack.push(nidx);
                }
            };
            if i > 0 { push(i - 1, j, &mut seen, &mut stack); }
            if i + 1 < nx { push(i + 1, j, &mut seen, &mut stack); }
            if j > 0 { push(i, j - 1, &mut seen, &mut stack); }
            if j + 1 < ny { push(i, j + 1, &mut seen, &mut stack); }
        }
        if comp.len() >= min_area {
            for &idx in &comp { out[idx] = 1; }
        }
    }
    out
}

/// 2D flood fill: заливает внутренние дыры замкнутого контура.
fn fill_holes_2d(mask: &[u8], nx: usize, ny: usize) -> Vec<u8> {
    let total = nx * ny;
    let mut outside = vec![0u8; total];
    let mut stack: Vec<usize> = Vec::new();
    let seed = |idx: usize, outside: &mut [u8], stack: &mut Vec<usize>| {
        if mask[idx] == 0 && outside[idx] == 0 {
            outside[idx] = 1;
            stack.push(idx);
        }
    };
    for i in 0..nx {
        seed(i, &mut outside, &mut stack);
        seed(i + (ny - 1) * nx, &mut outside, &mut stack);
    }
    for j in 0..ny {
        seed(j * nx, &mut outside, &mut stack);
        seed((nx - 1) + j * nx, &mut outside, &mut stack);
    }
    while let Some(idx) = stack.pop() {
        let i = idx % nx;
        let j = idx / nx;
        let push = |ii: usize, jj: usize, outside: &mut [u8], stack: &mut Vec<usize>| {
            let nidx = ii + jj * nx;
            if mask[nidx] == 0 && outside[nidx] == 0 {
                outside[nidx] = 1;
                stack.push(nidx);
            }
        };
        if i > 0 { push(i - 1, j, &mut outside, &mut stack); }
        if i + 1 < nx { push(i + 1, j, &mut outside, &mut stack); }
        if j > 0 { push(i, j - 1, &mut outside, &mut stack); }
        if j + 1 < ny { push(i, j + 1, &mut outside, &mut stack); }
    }
    let mut out = mask.to_vec();
    for idx in 0..total {
        if out[idx] == 0 && outside[idx] == 0 { out[idx] = 1; }
    }
    out
}

/// Заполняет монолит постамента: находит верхнюю крышку очищенного контура
/// в нижних 55% высоты и заливает solid от земли ровно до этого уровня.
fn fill_pedestal_plateau(solid: &mut [u8], ped: &[u8], nx: usize, ny: usize, nz: usize, base_k: usize) {
    let plane = nx * ny;
    let cap_limit = (base_k + ((nz - base_k) as f32 * 0.55) as usize).min(nz - 1);
    let mut level = base_k;
    for j in 0..ny {
        for i in 0..nx {
            if ped[i + j * nx] == 0 { continue; }
            let mut k = cap_limit;
            loop {
                if solid[i + j * nx + k * plane] == 1 {
                    if k > level { level = k; }
                    break;
                }
                if k == base_k { break; }
                k -= 1;
            }
        }
    }
    if level <= base_k { return; }
    for j in 0..ny {
        for i in 0..nx {
            if ped[i + j * nx] == 0 { continue; }
            for kk in base_k..level {
                solid[i + j * nx + kk * plane] = 1;
            }
        }
    }
}

fn dilate_3d(mask: &[u8], nx: usize, ny: usize, nz: usize, r: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![0u8; mask.len()];
    for axis in 0..3 {
        box_max_u8(&a, &mut b, nx, ny, nz, axis, r);
        a.copy_from_slice(&b);
    }
    a
}

fn erode_3d(mask: &[u8], nx: usize, ny: usize, nz: usize, r: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![1u8; mask.len()];
    for axis in 0..3 {
        box_min_u8(&a, &mut b, nx, ny, nz, axis, r);
        a.copy_from_slice(&b);
    }
    a
}

fn box_max_u8(src: &[u8], dst: &mut [u8], nx: usize, ny: usize, nz: usize, axis: usize, r: usize) {
    let plane = nx * ny;
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * plane;
                    for i in 0..nx {
                        let i0 = i.saturating_sub(r);
                        let i1 = (i + r).min(nx - 1);
                        let mut m = 0u8;
                        for ii in i0..=i1 {
                            m = m.max(src[base + ii]);
                        }
                        dst[base + i] = m;
                    }
                }
            }
        }
        1 => {
            for k in 0..nz {
                for j in 0..ny {
                    let j0 = j.saturating_sub(r);
                    let j1 = (j + r).min(ny - 1);
                    for i in 0..nx {
                        let mut m = 0u8;
                        for jj in j0..=j1 {
                            m = m.max(src[i + jj * nx + k * plane]);
                        }
                        dst[i + j * nx + k * plane] = m;
                    }
                }
            }
        }
        _ => {
            for k in 0..nz {
                let k0 = k.saturating_sub(r);
                let k1 = (k + r).min(nz - 1);
                for j in 0..ny {
                    for i in 0..nx {
                        let mut m = 0u8;
                        for kk in k0..=k1 {
                            m = m.max(src[i + j * nx + kk * plane]);
                        }
                        dst[i + j * nx + k * plane] = m;
                    }
                }
            }
        }
    }
}

fn box_min_u8(src: &[u8], dst: &mut [u8], nx: usize, ny: usize, nz: usize, axis: usize, r: usize) {
    let plane = nx * ny;
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * plane;
                    for i in 0..nx {
                        let i0 = i.saturating_sub(r);
                        let i1 = (i + r).min(nx - 1);
                        let mut m = 1u8;
                        for ii in i0..=i1 {
                            m = m.min(src[base + ii]);
                        }
                        dst[base + i] = m;
                    }
                }
            }
        }
        1 => {
            for k in 0..nz {
                for j in 0..ny {
                    let j0 = j.saturating_sub(r);
                    let j1 = (j + r).min(ny - 1);
                    for i in 0..nx {
                        let mut m = 1u8;
                        for jj in j0..=j1 {
                            m = m.min(src[i + jj * nx + k * plane]);
                        }
                        dst[i + j * nx + k * plane] = m;
                    }
                }
            }
        }
        _ => {
            for k in 0..nz {
                let k0 = k.saturating_sub(r);
                let k1 = (k + r).min(nz - 1);
                for j in 0..ny {
                    for i in 0..nx {
                        let mut m = 1u8;
                        for kk in k0..=k1 {
                            m = m.min(src[i + j * nx + kk * plane]);
                        }
                        dst[i + j * nx + k * plane] = m;
                    }
                }
            }
        }
    }
}

/// Двухпроходный chamfer: расстояние от каждой ячейки до ближайшего вокселя,
/// где mask == target. Веса 1, sqrt(2), sqrt(3).
fn chamfer_distance(mask: &[u8], target: u8, nx: usize, ny: usize, nz: usize) -> Vec<f32> {
    const INF: f32 = 1.0e20;
    const NB: [(i32, i32, i32, f32); 13] = [
        (-1, 0, 0, 1.0),
        (-1, -1, 0, 1.41421356), (-1, 1, 0, 1.41421356),
        (-1, 0, -1, 1.41421356), (-1, 0, 1, 1.41421356),
        (-1, -1, -1, 1.73205081), (-1, -1, 1, 1.73205081),
        (-1, 1, -1, 1.73205081), (-1, 1, 1, 1.73205081),
        (0, -1, 0, 1.0),
        (0, -1, -1, 1.41421356), (0, -1, 1, 1.41421356),
        (0, 0, -1, 1.0),
    ];
    let plane = nx * ny;
    let total = plane * nz;
    let mut d = vec![INF; total];
    for idx in 0..total {
        if mask[idx] == target {
            d[idx] = 0.0;
        }
    }
    let relax = |d: &mut [f32], i: usize, j: usize, k: usize, dx: i32, dy: i32, dz: i32, w: f32| {
        let ii = i as i32 + dx;
        let jj = j as i32 + dy;
        let kk = k as i32 + dz;
        if ii < 0 || jj < 0 || kk < 0 || ii >= nx as i32 || jj >= ny as i32 || kk >= nz as i32 {
            return;
        }
        let nidx = ii as usize + jj as usize * nx + kk as usize * plane;
        let cand = d[nidx] + w;
        let idx = i + j * nx + k * plane;
        if cand < d[idx] {
            d[idx] = cand;
        }
    };
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                for &(dx, dy, dz, w) in NB.iter() {
                    relax(&mut d, i, j, k, dx, dy, dz, w);
                }
            }
        }
    }
    for k in (0..nz).rev() {
        for j in (0..ny).rev() {
            for i in (0..nx).rev() {
                for &(dx, dy, dz, w) in NB.iter() {
                    relax(&mut d, i, j, k, -dx, -dy, -dz, w);
                }
            }
        }
    }
    d
}

fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 2.5).ceil().max(1.0) as i32;
    let mut k = Vec::with_capacity((2 * radius + 1) as usize);
    let two_s2 = 2.0 * sigma * sigma;
    let mut sum = 0.0f32;
    for d in -radius..=radius {
        let w = (-(d * d) as f32 / two_s2).exp();
        k.push(w);
        sum += w;
    }
    for w in k.iter_mut() {
        *w /= sum;
    }
    k
}

fn blur_axis(field: &mut [f32], nx: usize, ny: usize, nz: usize, axis: usize, kernel: &[f32]) {
    let radius = (kernel.len() / 2) as i32;
    let plane = nx * ny;
    let mut out = field.to_vec();
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * plane;
                    for i in 0..nx {
                        let mut acc = 0.0f32;
                        for (ki, &w) in kernel.iter().enumerate() {
                            let ii = i as i32 + ki as i32 - radius;
                            if ii < 0 || ii >= nx as i32 {
                                continue;
                            }
                            acc += field[base + ii as usize] * w;
                        }
                        out[base + i] = acc;
                    }
                }
            }
        }
        1 => {
            for k in 0..nz {
                for j in 0..ny {
                    for i in 0..nx {
                        let mut acc = 0.0f32;
                        for (ki, &w) in kernel.iter().enumerate() {
                            let jj = j as i32 + ki as i32 - radius;
                            if jj < 0 || jj >= ny as i32 {
                                continue;
                            }
                            acc += field[i + jj as usize * nx + k * plane] * w;
                        }
                        out[i + j * nx + k * plane] = acc;
                    }
                }
            }
        }
        _ => {
            for k in 0..nz {
                for j in 0..ny {
                    for i in 0..nx {
                        let mut acc = 0.0f32;
                        for (ki, &w) in kernel.iter().enumerate() {
                            let kk = k as i32 + ki as i32 - radius;
                            if kk < 0 || kk >= nz as i32 {
                                continue;
                            }
                            acc += field[i + j * nx + kk as usize * plane] * w;
                        }
                        out[i + j * nx + k * plane] = acc;
                    }
                }
            }
        }
    }
    field.copy_from_slice(&out);
}

fn dilate_2d(mask: &[u8], nx: usize, ny: usize, r: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![0u8; mask.len()];
    for j in 0..ny {
        for i in 0..nx {
            let i0 = i.saturating_sub(r);
            let i1 = (i + r).min(nx - 1);
            let mut m = 0u8;
            for ii in i0..=i1 {
                m = m.max(a[ii + j * nx]);
            }
            b[i + j * nx] = m;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            let j0 = j.saturating_sub(r);
            let j1 = (j + r).min(ny - 1);
            let mut m = 0u8;
            for jj in j0..=j1 {
                m = m.max(b[i + jj * nx]);
            }
            a[i + j * nx] = m;
        }
    }
    a
}

fn erode_2d(mask: &[u8], nx: usize, ny: usize, r: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![1u8; mask.len()];
    for j in 0..ny {
        for i in 0..nx {
            let i0 = i.saturating_sub(r);
            let i1 = (i + r).min(nx - 1);
            let mut m = 1u8;
            for ii in i0..=i1 {
                m = m.min(a[ii + j * nx]);
            }
            b[i + j * nx] = m;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            let j0 = j.saturating_sub(r);
            let j1 = (j + r).min(ny - 1);
            let mut m = 1u8;
            for jj in j0..=j1 {
                m = m.min(b[i + jj * nx]);
            }
            a[i + j * nx] = m;
        }
    }
    a
}

/// Максимальное значение поля (для диагностики).
pub fn max_value(field: &Field3D) -> f32 {
    field.data.iter().fold(0.0f32, |a, &b| a.max(b))
}
