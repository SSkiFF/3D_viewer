use std::collections::HashMap;

/// Равномерная 3D-сетка поля плотности (значения нормализованы в 0..1, > iso — внутри).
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

/// Строит усреднённое 3D-поле по видимым точкам облака.
/// `resolution` — число узлов по максимальной оси (128/192/256),
/// `smooth` — степень сглаживания 1..10,
/// `inflate_vox` — раздутие изоповерхности в вокселях (0..4).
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
        mn = [0.0; 3]; mx = [0.0; 3];
    }
    for k in 0..3 {
        if !(mx[k] > mn[k]) { mx[k] = mn[k] + 0.01; }
    }
    let ext = [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2]];
    let max_ext = ext[0].max(ext[1]).max(ext[2]).max(1e-4);
    let voxel = max_ext / usable;
    let dims = |e: f32| -> usize {
        (e / voxel).ceil() as usize + 1 + 2 * margin
    };
    let nx = dims(ext[0]);
    let ny = dims(ext[1]);
    let nz = dims(ext[2]);
    let origin = [mn[0] - margin as f32 * voxel, mn[1] - margin as f32 * voxel, mn[2] - margin as f32 * voxel];
    let total = nx * ny * nz;
    let mut field = vec![0.0f32; total];

    // Трилинейное распределение весов точек по 8 соседним узлам сетки.
    for p in points {
        let gx = (p[0] - origin[0]) / voxel;
        let gy = (p[1] - origin[1]) / voxel;
        let gz = (p[2] - origin[2]) / voxel;
        if gx < 0.0 || gy < 0.0 || gz < 0.0 { continue; }
        let i0 = gx.floor() as usize;
        let j0 = gy.floor() as usize;
        let k0 = gz.floor() as usize;
        if i0 + 1 >= nx || j0 + 1 >= ny || k0 + 1 >= nz { continue; }
        let fx = gx - i0 as f32;
        let fy = gy - j0 as f32;
        let fz = gz - k0 as f32;
        for dk in 0..2usize {
            let wk = if dk == 0 { 1.0 - fz } else { fz };
            for dj in 0..2usize {
                let wj = if dj == 0 { 1.0 - fy } else { fy };
                for di in 0..2usize {
                    let wi = if di == 0 { 1.0 - fx } else { fx };
                    let w = wi * wj * wk;
                    if w <= 0.0 { continue; }
                    let idx = (i0 + di) + (j0 + dj) * nx + (k0 + dk) * nx * ny;
                    field[idx] += w;
                }
            }
        }
    }

    normalize_max(&mut field);

    // 3D-гауссово размытие (сепарабельное по осям).
    let sigma = 0.6 + (smooth.clamp(1, 10) as f32 - 1.0) * 0.32;
    let kernel = gaussian_kernel(sigma);
    blur_axis(&mut field, nx, ny, nz, 0, &kernel);
    blur_axis(&mut field, nx, ny, nz, 1, &kernel);
    blur_axis(&mut field, nx, ny, nz, 2, &kernel);
    normalize_max(&mut field);

    // Морфологическое закрытие (closing): заливает мелкие дыры в скане.
    let th = 0.12f32;
    let close_radius = if smooth >= 4 { 2usize } else { 1usize };
    let mut mask: Vec<u8> = field.iter().map(|&v| if v > th { 1 } else { 0 }).collect();
    let dilated = dilate_mask(&mask, nx, ny, nz, close_radius);
    let closed = erode_mask(&dilated, nx, ny, nz, close_radius);
    for idx in 0..total {
        if closed[idx] == 1 && field[idx] <= th {
            field[idx] = th * 1.25;
        }
    }

    // Раздутие изоповерхности (толщина оболочки) — сепарабельный максимум по окрестности.
    let rad = inflate_vox.round().clamp(0.0, 5.0) as usize;
    if rad > 0 {
        let mut tmp = field.clone();
        let mut out = field.clone();
        box_max_axis(&field, &mut tmp, nx, ny, nz, 0, rad);
        box_max_axis(&tmp, &mut out, nx, ny, nz, 1, rad);
        box_max_axis(&out, &mut tmp, nx, ny, nz, 2, rad);
        field = tmp;
        normalize_max(&mut field);
    }

    // Ровное дно: ниже уровня min_z — монолит (solid), нижняя грань сетки — 0 (плоский срез).
    let floor_layer = margin;
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let idx = i + j * nx + k * nx * ny;
                if k < floor_layer {
                    field[idx] = 1.0;
                } else if k == floor_layer {
                    // Ровная плоскость на уровне пола объекта.
                    field[idx] = 1.0;
                }
            }
        }
    }
    // Внешние границы сетки всегда снаружи — гарантирует замкнутость (watertight).
    for k in 0..nz {
        for j in 0..ny {
            field[0 + j * nx + k * nx * ny] = 0.0;
            field[(nx - 1) + j * nx + k * nx * ny] = 0.0;
        }
    }
    for k in 0..nz {
        for i in 0..nx {
            field[i + 0 * nx + k * nx * ny] = 0.0;
            field[i + (ny - 1) * nx + k * nx * ny] = 0.0;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            field[i + j * nx] = 0.0;
            field[i + j * nx + (nz - 1) * nx * ny] = 0.0;
        }
    }
    // Разделитель: нижний слой поля нулевой, слой выше — монолит → плоское дно.
    let _ = &mut field;
    for j in 0..ny {
        for i in 0..nx {
            field[i + j * nx] = 0.0;
        }
    }

    Field3D { nx, ny, nz, data: field, origin, voxel }
}

fn normalize_max(field: &mut [f32]) {
    let mut m = 0.0f32;
    for &v in field.iter() { if v > m { m = v; } }
    if m > 1e-9 {
        for v in field.iter_mut() { *v /= m; }
    }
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
    for w in k.iter_mut() { *w /= sum; }
    k
}

fn blur_axis(field: &mut [f32], nx: usize, ny: usize, nz: usize, axis: usize, kernel: &[f32]) {
    let radius = (kernel.len() / 2) as i32;
    let mut out = field.to_vec();
    let dims = [nx, ny, nz];
    let len = dims[axis];
    let strides = [1usize, nx, nx * ny];
    let stride = strides[axis];
    let plane = nx * ny;
    let outer = match axis {
        0 => ny * nz,
        1 => nx * nz,
        _ => nx * ny,
    };
    let outer_len = match axis {
        0 => 1usize, // обрабатываем строки вдоль x
        1 => 1usize,
        _ => 1usize,
    };
    let _ = (plane, outer, outer_len);
    // Простая реализация по осям.
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * nx * ny;
                    for i in 0..nx {
                        let mut acc = 0.0f32;
                        for (ki, &w) in kernel.iter().enumerate() {
                            let ii = i as i32 + ki as i32 - radius;
                            if ii < 0 || ii >= len as i32 { continue; }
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
                            if jj < 0 || jj >= ny as i32 { continue; }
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
                            if kk < 0 || kk >= nz as i32 { continue; }
                            acc += field[i + j * nx + kk as usize * nx * ny] * w;
                        }
                        out[i + j * nx + k * nx * ny] = acc;
                    }
                }
            }
        }
    }
    let _ = stride;
    field.copy_from_slice(&out);
}

fn box_max_axis(src: &[f32], dst: &mut [f32], nx: usize, ny: usize, nz: usize, axis: usize, r: usize) {
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * nx * ny;
                    for i in 0..nx {
                        let i0 = i.saturating_sub(r);
                        let i1 = (i + r).min(nx - 1);
                        let mut m = 0.0f32;
                        for ii in i0..=i1 { m = m.max(src[base + ii]); }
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
                        let mut m = 0.0f32;
                        for jj in j0..=j1 { m = m.max(src[i + jj * nx + k * nx * ny]); }
                        dst[i + j * nx + k * nx * ny] = m;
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
                        let mut m = 0.0f32;
                        for kk in k0..=k1 { m = m.max(src[i + j * nx + kk * nx * ny]); }
                        dst[i + j * nx + k * nx * ny] = m;
                    }
                }
            }
        }
    }
}

fn box_min_axis_u8(src: &[u8], dst: &mut [u8], nx: usize, ny: usize, nz: usize, axis: usize, r: usize) {
    match axis {
        0 => {
            for k in 0..nz {
                for j in 0..ny {
                    let base = j * nx + k * nx * ny;
                    for i in 0..nx {
                        let i0 = i.saturating_sub(r);
                        let i1 = (i + r).min(nx - 1);
                        let mut m = 1u8;
                        for ii in i0..=i1 { m = m.min(src[base + ii]); }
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
                        for jj in j0..=j1 { m = m.min(src[i + jj * nx + k * nx * ny]); }
                        dst[i + j * nx + k * nx * ny] = m;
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
                        for kk in k0..=k1 { m = m.min(src[i + j * nx + kk * nx * ny]); }
                        dst[i + j * nx + k * nx * ny] = m;
                    }
                }
            }
        }
    }
}

fn dilate_mask(mask: &[u8], nx: usize, ny: usize, nz: usize, radius: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![0u8; mask.len()];
    for axis in 0..3 {
        // Дилатация = максимум (для 0/1: OR) по окну вдоль оси.
        let mut a32: Vec<f32> = a.iter().map(|&v| v as f32).collect();
        let mut b32 = vec![0.0f32; mask.len()];
        box_max_axis(&a32, &mut b32, nx, ny, nz, axis, radius);
        a = b32.iter().map(|&v| if v > 0.5 { 1 } else { 0 }).collect();
        let _ = (&mut b, &mut a32);
    }
    a
}

fn erode_mask(mask: &[u8], nx: usize, ny: usize, nz: usize, radius: usize) -> Vec<u8> {
    let mut a = mask.to_vec();
    let mut b = vec![0u8; mask.len()];
    for axis in 0..3 {
        box_min_axis_u8(&a, &mut b, nx, ny, nz, axis, radius);
        a.copy_from_slice(&b);
    }
    a
}

/// Быстрая проверка, что в поле есть внутренние узлы выше iso.
pub fn max_value(field: &Field3D) -> f32 {
    field.data.iter().fold(0.0f32, |a, &b| a.max(b))
}

#[allow(dead_code)]
fn _unused_hashmap(_: HashMap<u32, u32>) {}
