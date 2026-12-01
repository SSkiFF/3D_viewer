use crate::data::point_cloud::Point;

/// Точка внутри полилинии (ray casting, 2D)
pub fn point_in_polygon_2d(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 { return false; }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-9) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Расстояние от точки до отрезка (2D)
pub fn dist_to_segment_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax; let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-8 { return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt(); }
    let t = ((px - ax) * dx + (py - ay) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    let cx = ax + t * dx; let cy = ay + t * dy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// Вырезка внутри полилинии. Возвращает новые точки.
pub fn cut_inside(points: &[Point], poly: &[(f32, f32)], step: usize) -> Vec<Point> {
    points.iter().step_by(step)
        .filter(|p| point_in_polygon_2d(p.position[0], p.position[1], poly))
        .copied()
        .collect()
}

/// Вырезка снаружи полилинии. Возвращает новые точки.
pub fn cut_outside(points: &[Point], poly: &[(f32, f32)], step: usize) -> Vec<Point> {
    points.iter().step_by(step)
        .filter(|p| !point_in_polygon_2d(p.position[0], p.position[1], poly))
        .copied()
        .collect()
}

/// Вырезка по линии (полоса заданной толщины). Возвращает точки внутри полосы.
pub fn cut_by_line(points: &[Point], a: (f32, f32), b: (f32, f32), thickness: f32, step: usize) -> Vec<Point> {
    let abx = b.0 - a.0; let aby = b.1 - a.1;
    let len = (abx * abx + aby * aby).sqrt();
    if len < 1e-4 { return Vec::new(); }
    let dx = abx / len; let dy = aby / len;
    let half = thickness * 0.5;
    points.iter().step_by(step)
        .filter(|p| {
            let vx = p.position[0] - a.0; let vy = p.position[1] - a.1;
            let t = vx * dx + vy * dy;
            if t < 0.0 || t > len { return false; }
            let px = vx - dx * t; let py = vy - dy * t;
            (px * px + py * py).sqrt() <= half
        })
        .copied()
        .collect()
}