use crate::data::point_cloud::Point;
use rayon::prelude::*;

pub const CLASS_NAMES: [&str; 8] = [
    "",
    "Шум выше рельефа",
    "Шум ниже рельефа",
    "Рельеф / деревья",
    "Здания",
    "Люки",
    "Машины",
    "Люди / подвижные",
];

pub const CLASS_COLORS: [[f32; 3]; 8] = [
    [0.5, 0.5, 0.5],
    [1.0, 0.0, 0.0],
    [0.5, 0.0, 0.0],
    [0.0, 0.6, 0.1],
    [1.0, 0.55, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 0.5, 1.0],
    [1.0, 0.0, 1.0],
];

/// Геометрическая классификация: DEM (мин-Z по сетке) + высота над рельефом + профиль столбца.
/// Ключевое отличие от старой версии: здания определяются по ВЫСОКОМУ столбцу и ВЫСОКОЙ
/// плотности точек в ячейке на ЛЮБОЙ высоте, а не только у крыши.
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let cell = 1.0f32;
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let ncells = nx * ny;

    let mut dem = vec![f32::MAX; ncells];
    let mut maxz = vec![f32::MIN; ncells];
    let mut count = vec![0u32; ncells];

    let idx_of = |p: &Point| -> usize {
        let ix = (((p.position[0] - min[0]) / cell).floor() as usize).min(nx - 1);
        let iy = (((p.position[1] - min[1]) / cell).floor() as usize).min(ny - 1);
        iy * nx + ix
    };

    for p in points {
        let i = idx_of(p);
        let z = p.position[2];
        if z < dem[i] { dem[i] = z; }
        if z > maxz[i] { maxz[i] = z; }
        count[i] += 1;
    }

    points.par_iter().map(|p| {
        let i = idx_of(p);
        let g = dem[i];
        let h = p.position[2] - g;      // высота над рельефом в этой ячейке
        let colh = maxz[i] - g;         // высота всего столбца точек
        let c = count[i];               // плотность в ячейке
        let cls: u8 = if h < -0.5 {
            2                            // шум ниже земли
        } else if h > 30.0 {
            1                            // шум выше 30 м
        } else if h <= 0.3 {
            // на уровне земли: люки — низкая интенсивность и редкие точки
            if p.intensity < 0.15 && c < 50 { 5 } else { 3 }
        } else if colh > 2.5 && c > 250 {
            4                            // ЗДАНИЕ: высокий плотный столбец (стена на любой высоте)
        } else if h > 1.5 {
            3                            // высокое, но разреженное — крона деревьев
        } else if c > 200 {
            6                            // низкое и плотное — машина
        } else {
            7                            // низкое и разреженное — человек
        };
        cls
    }).collect()
}