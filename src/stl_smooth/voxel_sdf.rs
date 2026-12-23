/// Равномерная 3D-сетка. Значения нормализованы в 0..1, изоповерхность — 0.5:
/// > 0.5 внутри оболочки, < 0.5 снаружи. Значение построено из физического
/// расстояния до ближайшей точки облака (в вокселях).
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

/// Строит 3D-поле расстояний по видимым точкам облака.
///
/// `resolution` — число узлов по максимальной оси (128/192/256),
/// `smooth` — степень сглаживания 1..10 (управляет числом проходов размытия),
/// `inflate_vox` — добавка к радиусу оболочки в вокселях (0..4).
///
/// Ключевое отличие от старой версии: порог изоповерхности — это физический
/// радиус оболочки, а не плотность точек. Поэтому разреженные верхние детали
/// скульптуры обрастают замкнутой оболочкой так же, как плотный постамент.
pub fn build_field(points: &[[f32; 3]], resolution: usize, smooth: usize, inflate_vox: f32) -> Field3D {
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

    // Радиус оболочки в вокселях: одиночная точка обрастает замкнутым шаром
    // диаметром ~2.3 вокселя (2 * 1.15) на любой детализации.
    let iso_radius = 1.15 + inflate_vox.clamp(0.0, 4.0);
    let far = iso_radius * 3.0 + 2.0;

    // Инициализируем бесконечностью и обновляем расстояния в локальном кубе
    // вокруг каждой точки. O(N) независимо от локальной плотности точек.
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
                let row = (jj as usize) * nx + (kk as usize) * nx * ny;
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

    // Насыщаем "бесконечность", чтобы размытие не тянуло шум из пустоты.
    for v in dist.iter_mut() {
        if *v > far {
            *v = far;
        }
    }

    // Лёгкое размытие поля расстояний: 1 проход при малом сглаживании,
    // 2 — при высоком. Сглаживает "шершавость" отдельных точек.
    let smooth = smooth.clamp(1, 10);
    let sigma = 0.55 + (smooth as f32 - 1.0) * 0.10;
    let kernel = gaussian_kernel(sigma);
    let passes = if smooth >= 5 { 2 } else { 1 };
    for _ in 0..passes {
        blur_axis(&mut dist, nx, ny, nz, 0, &kernel);
        blur_axis(&mut dist, nx, ny, nz, 1, &kernel);
        blur_axis(&mut dist, nx, ny, nz, 2, &kernel);
    }
    for v in dist.iter_mut() {
        if *v > far {
            *v = far;
        }
    }

    // 2D-контур подошвы: проекция всех точек на XY + морфологическое закрытие.
    // Используется для аккуратного плоского низа только под объектом.
    let mut foot = vec![0u8; nx * ny];
    for p in points {
        let fi = ((p[0] - origin[0]) / voxel).round();
        let fj = ((p[1] - origin[1]) / voxel).round();
        if fi < 0.0 || fj < 0.0 {
            continue;
        }
        let i = fi as usize;
        let j = fj as usize;
        if i < nx && j < ny {
            foot[i + j * nx] = 1;
        }
    }
    let foot_r = if smooth >= 4 { 3 } else { 2 };
    let foot = erode_2d(&dilate_2d(&foot, nx, ny, foot_r), nx, ny, foot_r);

    // Плоская подошва: заливаем только воксели внутри контура подошвы,
    // на нижней границе объекта, высотой 2 вокселя.
    let base_k = margin;
    let top_k = (base_k + 1).min(nz - 1);
    for k in base_k..=top_k {
        for j in 0..ny {
            for i in 0..nx {
                if foot[i + j * nx] == 1 {
                    dist[i + j * nx + k * nx * ny] = 0.0;
                }
            }
        }
    }

    // Внешние границы сетки — всегда снаружи, чтобы Marching Cubes дал
    // замкнутую (watertight) поверхность.
    for k in 0..nz {
        for j in 0..ny {
            dist[j * nx + k * nx * ny] = far;
            dist[(nx - 1) + j * nx + k * nx * ny] = far;
        }
        for i in 0..nx {
            dist[i + k * nx * ny] = far;
            dist[i + (ny - 1) * nx + k * nx * ny] = far;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            dist[i + j * nx] = far;
            dist[i + j * nx + (nz - 1) * nx * ny] = far;
        }
    }

    // Нормализация: 0.5 соответствует изоповерхности на расстоянии iso_radius.
    let scale = 0.5 / iso_radius.max(0.5);
    for v in dist.iter_mut() {
        *v = (0.5 + (iso_radius - *v) * scale).clamp(0.0, 1.0);
    }

    Field3D { nx, ny, nz, data: dist, origin, voxel }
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
    let mut out = field.to_vec();
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * nx * ny;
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
                            acc += field[i + jj as usize * nx + k * nx * ny] * w;
                        }
                        out[i + j * nx + k * nx * ny] = acc;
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
                            acc += field[i + j * nx + kk as usize * nx * ny] * w;
                        }
                        out[i + j * nx + k * nx * ny] = acc;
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
