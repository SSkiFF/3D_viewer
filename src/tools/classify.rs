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

// Параметры для Livox/Hesai
const VOXEL: f32 = 0.15;        // размер вокселя для прореживания (м)
const CELL: f32 = 0.3;          // размер ячейки PMF (м)
const GRID_CAP: f32 = 2000.0;   // макс. размер сцены
const SLOPE: f32 = 0.15;        // уклон рельефа (rise/run)
const ET: f32 = 0.35;           // базовый допуск «точка=земля»
const ES: f32 = 0.6;            // множитель уклона
const SLOPE_CAP: f32 = 0.6;     // макс. уклон для допуска
const INT_LOW: f32 = 0.10;      // нижний перцентиль интенсивности
const INT_HIGH: f32 = 0.95;     // верхний перцентиль интенсивности
const NORMAL_Z: f32 = 0.70;     // порог Z-компоненты нормали

/// Воксельное прореживание: одна точка на воксель, берём первую попавшуюся.
/// Уменьшает облако в 10-50 раз, сохраняя геометрию.
fn voxel_filter(points: &[Point], voxel: f32) -> Vec<(usize, [f32; 3], f32)> {
    let mut map = std::collections::HashMap::with_capacity(points.len() / 10);
    for (i, p) in points.iter().enumerate() {
        let vx = (p.position[0] / voxel).floor() as i32;
        let vy = (p.position[1] / voxel).floor() as i32;
        let vz = (p.position[2] / voxel).floor() as i32;
        let key = (vx, vy, vz);
        map.entry(key).or_insert((i, p.position, p.intensity));
    }
    map.into_values().collect()
}

/// Процентили интенсивности (быстрая сортировка выборки).
fn intensity_percentiles(intensities: &[f32], low: f32, high: f32) -> (f32, f32) {
    if intensities.is_empty() { return (0.0, 255.0); }
    let mut sorted = intensities.to_vec();
    sorted.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let lo = sorted[((low * n as f32) as usize).min(n - 1)];
    let hi = sorted[((high * n as f32) as usize).min(n - 1)];
    (lo, hi)
}

/// Сеточные нормали: для каждой точки считаем наклон по разностям высот
/// в соседних ячейках сетки. O(N), без KNN.
fn compute_normals_grid(
    points: &[[f32; 3]],
    min: &[f32; 3],
    cell: f32,
    nx: usize,
    ny: usize,
) -> Vec<[f32; 3]> {
    let nc = nx * ny;
    let mut cell_min = vec![f32::INFINITY; nc];
    let mut cell_max = vec![f32::NEG_INFINITY; nc];
    let mut cell_cnt = vec![0u32; nc];

    for p in points {
        let xi = (((p[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
        let yi = (((p[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
        let i = yi * nx + xi;
        if p[2] < cell_min[i] { cell_min[i] = p[2]; }
        if p[2] > cell_max[i] { cell_max[i] = p[2]; }
        cell_cnt[i] += 1;
    }

    // Сглаживание: если ячейка пустая, берём среднее соседей
    for _ in 0..8 {
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if cell_cnt[i] == 0 {
                    let (mut s, mut c) = (0f32, 0u32);
                    if x > 0 && cell_cnt[i - 1] > 0 { s += cell_min[i - 1]; c += 1; }
                    if x + 1 < nx && cell_cnt[i + 1] > 0 { s += cell_min[i + 1]; c += 1; }
                    if y > 0 && cell_cnt[i - nx] > 0 { s += cell_min[i - nx]; c += 1; }
                    if y + 1 < ny && cell_cnt[i + nx] > 0 { s += cell_min[i + nx]; c += 1; }
                    if c > 0 { cell_min[i] = s / c as f32; cell_cnt[i] = 1; }
                }
            }
        }
    }

    // Нормаль = (dz/dx, dz/dy, 1) нормализованная
    let mut normals = vec![[0.0, 0.0, 1.0]; points.len()];
    for (k, p) in points.iter().enumerate() {
        let xi = (((p[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
        let yi = (((p[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
        let i = yi * nx + xi;
        let z = cell_min[i];
        let l = if xi > 0 { cell_min[i - 1] } else { z };
        let r = if xi + 1 < nx { cell_min[i + 1] } else { z };
        let u = if yi > 0 { cell_min[i - nx] } else { z };
        let d = if yi + 1 < ny { cell_min[i + nx] } else { z };
        let dzdx = (r - l) / (2.0 * cell);
        let dzdy = (d - u) / (2.0 * cell);
        let len = (dzdx * dzdx + dzdy * dzdy + 1.0).sqrt();
        normals[k] = [-dzdx / len, -dzdy / len, 1.0 / len];
    }
    normals
}

/// PMF через сетку: прогрессивное морфологическое открытие.
fn pmf_ground(
    points: &[[f32; 3]],
    normals: &[[f32; 3]],
    intensity_mask: &[bool],
    min: &[f32; 3],
    max: &[f32; 3],
) -> Vec<bool> {
    let n = points.len();
    if n == 0 { return Vec::new(); }

    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = CELL.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let nc = nx * ny;

    // Rasterize: min Z на ячейку (только точки с хорошей нормалью и интенсивностью)
    let mut cell_min = vec![f32::INFINITY; nc];
    let mut cell_cnt = vec![0u32; nc];
    for (i, p) in points.iter().enumerate() {
        if !intensity_mask[i] { continue; }
        if normals[i][2] < NORMAL_Z { continue; }
        let xi = (((p[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
        let yi = (((p[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
        let ci = yi * nx + xi;
        if p[2] < cell_min[ci] { cell_min[ci] = p[2]; }
        cell_cnt[ci] += 1;
    }

    // Заполнение пустых клеток интерполяцией
    let mut tmp = vec![0f32; nc];
    for _ in 0..16 {
        let mut changed = false;
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if cell_min[i].is_infinite() {
                    let (mut s, mut c) = (0f32, 0u32);
                    if x > 0 && !cell_min[i - 1].is_infinite() { s += cell_min[i - 1]; c += 1; }
                    if x + 1 < nx && !cell_min[i + 1].is_infinite() { s += cell_min[i + 1]; c += 1; }
                    if y > 0 && !cell_min[i - nx].is_infinite() { s += cell_min[i - nx]; c += 1; }
                    if y + 1 < ny && !cell_min[i + nx].is_infinite() { s += cell_min[i + nx]; c += 1; }
                    if c > 0 { tmp[i] = s / c as f32; changed = true; }
                    else { tmp[i] = cell_min[i]; }
                } else { tmp[i] = cell_min[i]; }
            }
        }
        std::mem::swap(&mut cell_min, &mut tmp);
        if !changed { break; }
    }

    // PMF: растущее окно, порог = base + slope * window
    let mut ground = vec![false; n];
    let max_window = (15.0 / cell).ceil() as usize;
    for w in 1..=max_window {
        let thr = ET + SLOPE * (w as f32) * cell;
        for (i, p) in points.iter().enumerate() {
            if ground[i] { continue; }
            let xi = (((p[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
            let yi = (((p[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
            let ci = yi * nx + xi;
            if cell_min[ci].is_infinite() { continue; }
            if p[2] - cell_min[ci] <= thr { ground[i] = true; }
        }
    }
    ground
}

/// Основная функция: бинарная классификация Земля/Не-земля.
pub fn classify_ground(points: &[Point]) -> Vec<bool> {
    let n = points.len();
    if n == 0 { return Vec::new(); }

    // 1. Воксельное прореживание (уменьшаем в 10-50 раз)
    let reduced = voxel_filter(points, VOXEL);
    let coords: Vec<[f32; 3]> = reduced.iter().map(|&(_, p, _)| p).collect();
    let intensities: Vec<f32> = reduced.iter().map(|&(_, _, i)| i).collect();

    // 2. Фильтрация по интенсивности
    let (int_lo, int_hi) = intensity_percentiles(&intensities, INT_LOW, INT_HIGH);
    let intensity_mask: Vec<bool> = intensities.iter().map(|&i| i >= int_lo && i <= int_hi).collect();

    // 3. Границы
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in &coords {
        for i in 0..3 {
            if p[i] < min[i] { min[i] = p[i]; }
            if p[i] > max[i] { max[i] = p[i]; }
        }
    }
    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = CELL.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;

    // 4. Сеточные нормали (O(N), без KNN)
    let normals = compute_normals_grid(&coords, &min, cell, nx, ny);

    // 5. PMF на прореженном облаке
    let ground_reduced = pmf_ground(&coords, &normals, &intensity_mask, &min, &max);

    // 6. Интерполяция обратно на полное облако: для каждой исходной точки
    //    находим ближайшую прореженную и берём её метку.
    //    Упрощение: используем ту же сетку и берём метку ячейки.
    let mut result = vec![false; n];
    let mut cell_ground = vec![false; nx * ny];
    for (i, &(idx, p, _)) in reduced.iter().enumerate() {
        let xi = (((p[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
        let yi = (((p[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
        let ci = yi * nx + xi;
        if ground_reduced[i] { cell_ground[ci] = true; }
    }
    for (k, p) in points.iter().enumerate() {
        let xi = (((p.position[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
        let yi = (((p.position[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
        let ci = yi * nx + xi;
        result[k] = cell_ground[ci];
    }
    result
}

/// Обёртка для совместимости со старой сигнатурой.
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let ground = classify_ground(points);
    ground.iter().map(|&g| if g { 3u8 } else { 0u8 }).collect()
}