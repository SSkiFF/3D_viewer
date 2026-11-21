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
        let h = p.position[2] - g;
        let colh = maxz[i] - g;
        let c = count[i];
        let cls: u8 = if h < -0.5 {
            2
        } else if h > 40.0 {
            1
        } else if h <= 0.3 {
            if p.intensity < 0.15 && c < 50 { 5 } else { 3 }
        } else if h <= 2.0 {
            if c > 200 { 6 } else { 7 }
        } else if colh > 2.5 && (p.position[2] > maxz[i] - 0.5 || c > 500) {
            4
        } else {
            3
        };
        cls
    }).collect()
}