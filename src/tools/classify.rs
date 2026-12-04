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
const K_NEIGHBORS: usize = 30;
const NORMAL_Z_THRESHOLD: f32 = 0.75;
const INTENSITY_LOW_PERCENTILE: f32 = 0.10;
const INTENSITY_HIGH_PERCENTILE: f32 = 0.95;
const PMF_MAX_WINDOW: f32 = 15.0;
const PMF_SLOPE: f32 = 0.15;
const PMF_BASE_THRESHOLD: f32 = 0.3;
const CELL: f32 = 0.3;
const GRID_CAP: f32 = 2000.0;

#[inline]
fn cell_index(pos: &[f32; 3], min: &[f32; 3], cell: f32, nx: usize, ny: usize) -> usize {
    let xi = (((pos[0] - min[0]) / cell).floor().max(0.0) as usize).min(nx - 1);
    let yi = (((pos[1] - min[1]) / cell).floor().max(0.0) as usize).min(ny - 1);
    yi * nx + xi
}

/// PCA для вычисления нормали через K ближайших соседей
fn compute_normal(points: &[[f32; 3]], indices: &[usize]) -> [f32; 3] {
    let n = indices.len();
    if n < 3 { return [0.0, 0.0, 1.0]; }
    
    // Центроид
    let mut cx = 0.0f32; let mut cy = 0.0f32; let mut cz = 0.0f32;
    for &i in indices {
        cx += points[i][0]; cy += points[i][1]; cz += points[i][2];
    }
    cx /= n as f32; cy /= n as f32; cz /= n as f32;
    
    // Ковариационная матрица 3x3
    let mut sxx = 0.0f32; let mut sxy = 0.0f32; let mut sxz = 0.0f32;
    let mut syy = 0.0f32; let mut syz = 0.0f32; let mut szz = 0.0f32;
    for &i in indices {
        let dx = points[i][0] - cx;
        let dy = points[i][1] - cy;
        let dz = points[i][2] - cz;
        sxx += dx * dx; sxy += dx * dy; sxz += dx * dz;
        syy += dy * dy; syz += dy * dz; szz += dz * dz;
    }
    sxx /= n as f32; sxy /= n as f32; sxz /= n as f32;
    syy /= n as f32; syz /= n as f32; szz /= n as f32;
    
    // Собственное значение через итерацию (наименьшее)
    // Упрощенный метод: нормаль = eigenvector с min eigenvalue
    // Для 3x3 симметричной матрицы используем аналитическое решение
    let m = [[sxx, sxy, sxz], [sxy, syy, syz], [sxz, syz, szz]];
    
    // Характеристический полином: lambda^3 - p*lambda^2 + q*lambda - r = 0
    let p = m[0][0] + m[1][1] + m[2][2];
    let q = m[0][0]*m[1][1] + m[0][0]*m[2][2] + m[1][1]*m[2][2] - m[0][1]*m[0][1] - m[0][2]*m[0][2] - m[1][2]*m[1][2];
    let r = m[0][0]*(m[1][1]*m[2][2] - m[1][2]*m[1][2]) - m[0][1]*(m[0][1]*m[2][2] - m[1][2]*m[0][2]) + m[0][2]*(m[0][1]*m[1][2] - m[1][1]*m[0][2]);
    
    // Решение кубического уравнения (метод Кардано упрощенный)
    let p3 = p / 3.0;
    let q3 = (3.0*q - p*p) / 9.0;
    let r3 = (9.0*p*q - 27.0*r - 2.0*p*p*p) / 54.0;
    let disc = q3*q3*q3 + r3*r3;
    
    let lambda_min = if disc > 0.0 {
        let sqrt_disc = disc.sqrt();
        let u = (-r3 + sqrt_disc).cbrt();
        let v = (-r3 - sqrt_disc).cbrt();
        p3 + u + v
    } else {
        let phi = (-r3 / (-q3*q3*q3).sqrt()).acos() / 3.0;
        let sqrt_q3 = (-q3).sqrt();
        (p3 + 2.0 * sqrt_q3 * phi.cos()).min(p3 + 2.0 * sqrt_q3 * (phi - 2.0*std::f32::consts::FRAC_PI_3).cos())
            .min(p3 + 2.0 * sqrt_q3 * (phi + 2.0*std::f32::consts::FRAC_PI_3).cos())
    };
    
    // Собственный вектор для lambda_min: (M - lambda*I)*v = 0
    let a = m[0][0] - lambda_min;
    let b = m[0][1];
    let c = m[0][2];
    let d = m[1][1] - lambda_min;
    let e = m[1][2];
    let f = m[2][2] - lambda_min;
    
    // Кросс-произведение двух строк для получения вектора
    let nx = b*e - c*d;
    let ny = c*b - a*e;
    let nz = a*d - b*b;
    
    let len = (nx*nx + ny*ny + nz*nz).sqrt().max(1e-6);
    let mut normal = [nx/len, ny/len, nz/len];
    
    // Нормаль должна смотреть вверх (Z > 0)
    if normal[2] < 0.0 {
        normal[0] = -normal[0];
        normal[1] = -normal[1];
        normal[2] = -normal[2];
    }
    
    normal
}

/// Поиск K ближайших соседей (brute-force, параллельно)
fn find_knn(points: &[[f32; 3]], k: usize) -> Vec<Vec<usize>> {
    let n = points.len();
    let mut neighbors = vec![Vec::with_capacity(k); n];
    
    // Для слабых ПК: параллельно по точкам
    neighbors.par_iter_mut().enumerate().for_each(|(i, nbrs)| {
        let mut dists: Vec<(f32, usize)> = Vec::with_capacity(n);
        for j in 0..n {
            if i == j { continue; }
            let dx = points[i][0] - points[j][0];
            let dy = points[i][1] - points[j][1];
            let dz = points[i][2] - points[j][2];
            dists.push((dx*dx + dy*dy + dz*dz, j));
        }
        dists.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for &(d, j) in dists.iter().take(k) {
            nbrs.push(j);
        }
    });
    
    neighbors
}

/// Вычисление процентилей интенсивности
fn intensity_percentiles(intensities: &[f32], low: f32, high: f32) -> (f32, f32) {
    let mut sorted = intensities.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let low_idx = (low * n as f32) as usize;
    let high_idx = (high * n as f32) as usize;
    (sorted[low_idx.min(n-1)], sorted[high_idx.min(n-1)])
}

/// Прогрессивный морфологический фильтр (PMF)
fn pmf_ground(points: &[[f32; 3]], normals: &[[f32; 3]], intensity_mask: &[bool]) -> Vec<bool> {
    let n = points.len();
    if n == 0 { return Vec::new(); }
    
    // Определяем границы
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in points {
        for i in 0..3 {
            min[i] = min[i].min(p[i]);
            max[i] = max[i].max(p[i]);
        }
    }
    
    let ext = (max[0] - min[0]).max(max[1] - min[1]);
    let cell = CELL.max(ext / GRID_CAP);
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let nc = nx * ny;
    
    //Rasterize: min Z per cell (только точки, прошедшие фильтр нормалей и интенсивности)
    let mut cell_min = vec![f32::INFINITY; nc];
    let mut cell_count = vec![0u32; nc];
    for (i, p) in points.iter().enumerate() {
        if !intensity_mask[i] { continue; }
        if normals[i][2] < NORMAL_Z_THRESHOLD { continue; }
        let ci = cell_index(p, &min, cell, nx, ny);
        if p[2] < cell_min[ci] { cell_min[ci] = p[2]; }
        cell_count[ci] += 1;
    }
    
    // Заполнение пустых клеток (inpainting через интерполяцию)
    for _ in 0..16 {
        let mut changed = false;
        for y in 0..ny {
            for x in 0..nx {
                let i = y * nx + x;
                if cell_min[i].is_infinite() {
                    let mut sum = 0.0f32;
                    let mut cnt = 0u32;
                    if x > 0 && !cell_min[i-1].is_infinite() { sum += cell_min[i-1]; cnt += 1; }
                    if x + 1 < nx && !cell_min[i+1].is_infinite() { sum += cell_min[i+1]; cnt += 1; }
                    if y > 0 && !cell_min[i-nx].is_infinite() { sum += cell_min[i-nx]; cnt += 1; }
                    if y + 1 < ny && !cell_min[i+nx].is_infinite() { sum += cell_min[i+nx]; cnt += 1; }
                    if cnt > 0 {
                        cell_min[i] = sum / cnt as f32;
                        changed = true;
                    }
                }
            }
        }
        if !changed { break; }
    }
    
    // PMF: прогрессивное открытие с растущим окном
    let mut ground_mask = vec![false; n];
    let max_window_cells = (PMF_MAX_WINDOW / cell).ceil() as usize;
    
    for window_radius in 1..=max_window_cells {
        let threshold = PMF_BASE_THRESHOLD + PMF_SLOPE * (window_radius as f32) * cell;
        
        // Для каждой точки: если она выше DEM на threshold -> не земля
        for (i, p) in points.iter().enumerate() {
            if ground_mask[i] { continue; } // Уже отмечена как земля
            let ci = cell_index(p, &min, cell, nx, ny);
            if cell_min[ci].is_infinite() { continue; }
            if p[2] - cell_min[ci] <= threshold {
                ground_mask[i] = true;
            }
        }
    }
    
    ground_mask
}

/// Основная функция классификации: Земля (true) / Не-земля (false)
pub fn classify_ground(points: &[Point]) -> Vec<bool> {
    let n = points.len();
    if n == 0 { return Vec::new(); }
    
    // Извлекаем координаты и интенсивности
    let coords: Vec<[f32; 3]> = points.iter().map(|p| p.position).collect();
    let intensities: Vec<f32> = points.iter().map(|p| p.intensity).collect();
    
    // 1. Фильтрация по интенсивности (отсечение листьев и бликов)
    let (int_low, int_high) = intensity_percentiles(&intensities, INTENSITY_LOW_PERCENTILE, INTENSITY_HIGH_PERCENTILE);
    let intensity_mask: Vec<bool> = intensities.iter().map(|&i| i >= int_low && i <= int_high).collect();
    
    // 2. Вычисление нормалей через KNN + PCA
    let neighbors = find_knn(&coords, K_NEIGHBORS);
    let normals: Vec<[f32; 3]> = neighbors.par_iter().map(|nbrs| {
        compute_normal(&coords, nbrs)
    }).collect();
    
    // 3. PMF для финальной классификации
    let ground_mask = pmf_ground(&coords, &normals, &intensity_mask);
    
    ground_mask
}

/// Обёртка для совместимости со старой сигнатурой (возвращает Vec<u8> с классами 0/3)
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let ground = classify_ground(points);
    ground.iter().map(|&g| if g { 3u8 } else { 0u8 }).collect()
}