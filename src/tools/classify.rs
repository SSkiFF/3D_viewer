use crate::data::point_cloud::Point;
use crate::tools::dtm;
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

/// Классификация. Ключевые признаки ячейки (сетка 0.5 м):
///  minz−ground — есть ли опора на землю (стена здания = 0, крона дерева > 1.2 м);
///  colh        — высота столбца;
///  density     — число точек.
/// Шум относительно УСТОЙЧИВОГО (открытого) DEM, а не сырого minZ.
pub fn classify(points: &[Point], min: [f32; 3], max: [f32; 3]) -> Vec<u8> {
    let cell = 0.5f32;
    let (ground, g) = dtm::build_ground(points, min, max, cell);
    let nx = g.nx; let ny = g.ny;

    // Признаки ячеек: count, minz, maxz
    let mut cnt = vec![0u32; nx * ny];
    let mut mnz = vec![f32::MAX; nx * ny];
    let mut mxz = vec![f32::MIN; nx * ny];
    for p in points {
        let i = dtm::cell_of(&g, p.position[0], p.position[1]);
        cnt[i] += 1;
        if p.position[2] < mnz[i] { mnz[i] = p.position[2]; }
        if p.position[2] > mxz[i] { mxz[i] = p.position[2]; }
    }

    points.par_iter().map(|p| {
        let i = dtm::cell_of(&g, p.position[0], p.position[1]);
        let gr = if ground[i].is_nan() { mnz[i] } else { ground[i] };
        let h = p.position[2] - gr;
        let colh = if mxz[i] > mnz[i] { mxz[i] - mnz[i] } else { 0.0 };
        let base = mnz[i] - gr; // насколько низ ячейки приподнят над землёй
        let c = cnt[i];
        let cls: u8 = if h < -0.5 {
            2
        } else if h > 25.0 {
            1
        } else if c < 5 && h > 3.0 {
            1 // одинокая «подвешенная» точка
        } else if colh < 0.4 && h < 0.4 {
            3
        } else if base > 1.2 && colh > 1.0 {
            5 // парящая крона → дерево
        } else if colh > 2.5 && base < 0.6 {
            4 // стена от земли → здание
        } else if colh >= 0.6 && colh <= 2.5 && c > 80 {
            6 // плотный низкий объект → машина
        } else if colh >= 0.6 && colh <= 2.5 {
            7 // разреженный низкий → человек
        } else if h > 5.0 {
            1
        } else {
            3
        };
        cls
    }).collect()
}