use crate::data::point_cloud::Point;

/// Точка среза: (расстояние вдоль линии, высота Z, цвет)
#[derive(Debug, Clone, Copy)]
pub struct SlicePoint {
    pub t: f32,
    pub z: f32,
    pub color: [f32; 3],
}

/// Вычислить срез облака по линии a-b с заданной толщиной
pub fn compute_slice(
    points: &[Point],
    a: (f32, f32),
    b: (f32, f32),
    thickness: f32,
    max_points: usize,
) -> Vec<SlicePoint> {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let len = (abx * abx + aby * aby).sqrt();
    if len < 1e-4 {
        return Vec::new();
    }
    let dx = abx / len;
    let dy = aby / len;
    let half = thickness * 0.5;
    
    let step = (points.len() / max_points).max(1);
    let mut result = Vec::with_capacity(max_points);
    
    for p in points.iter().step_by(step) {
        if result.len() >= max_points {
            break;
        }
        let vx = p.position[0] - a.0;
        let vy = p.position[1] - a.1;
        let t = vx * dx + vy * dy;
        if t < 0.0 || t > len {
            continue;
        }
        let px = vx - dx * t;
        let py = vy - dy * t;
        let dist = (px * px + py * py).sqrt();
        if dist <= half {
            result.push(SlicePoint {
                t,
                z: p.position[2],
                color: p.color,
            });
        }
    }
    
    result
}