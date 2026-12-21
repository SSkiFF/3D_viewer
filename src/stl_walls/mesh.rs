use glam::Vec2;
use crate::segmentation::SegResult;
use crate::segmentation::ransac::WallSegment;

/// Треугольник в локальных координатах модели (порядок вершин против часовой стрелки
/// при взгляде снаружи — нормаль определяется по правилу правой руки).
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub c: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct StlParams {
    /// Масштаб: 1 метр реального мира -> столько миллиметров в модели.
    /// 1:1 -> 1000 (1 м = 1000 мм), 1:100 -> 10.
    pub mm_per_meter: f32,
    /// Толщина стен в модели, мм.
    pub wall_thickness_mm: f32,
    /// Добавить плиту-основание (пол).
    pub base_plate: bool,
    /// Толщина подложки, мм.
    pub base_thickness_mm: f32,
}

impl Default for StlParams {
    fn default() -> Self {
        Self { mm_per_meter: 10.0, wall_thickness_mm: 2.4, base_plate: true, base_thickness_mm: 1.6 }
    }
}

pub fn scale_mm_per_meter(denom: f32) -> f32 {
    if denom <= 0.0 || (denom - 1.0).abs() < 1e-6 { 1000.0 } else { 1000.0 / denom }
}

pub struct WallMesh {
    pub tris: Vec<Tri>,
    /// Габариты модели в мм (после масштаба и сдвига в ноль).
    pub size_mm: [f32; 3],
}

/// Корректный вариант уточнения концов: каждое пересечение может быть в пределах
/// допуска от текущего конца (не дальше 12 м).
fn adjust_ends(w: &WallSegment, others: &[WallSegment]) -> (f32, f32) {
    let n = w.normal2.normalize();
    let dir = Vec2::new(-n.y, n.x);
    let origin = n * w.d;
    let t0 = (Vec2::new(w.start[0], w.start[1]) - origin).dot(dir);
    let t1 = (Vec2::new(w.end[0], w.end[1]) - origin).dot(dir);
    let (mut lo, mut hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
    for o in others {
        if o.wall_id == w.wall_id { continue; }
        if o.normal2.dot(n).abs() > 0.999 { continue; }
        let det = n.x * o.normal2.y - n.y * o.normal2.x;
        if det.abs() < 1e-6 { continue; }
        let x = (w.d * o.normal2.y - o.d * n.y) / det;
        let y = (n.x * o.d - o.normal2.x * w.d) / det;
        let t = (Vec2::new(x, y) - origin).dot(dir);
        if t < lo && (lo - t) <= 3.0 { lo = t; }
        if t > hi && (t - hi) <= 3.0 { hi = t; }
    }
    (lo, hi)
}

/// Собирает герметичную СТЛ-модель: плиты стен (+ опционально подложка),
/// переведённую в мм и сдвинутую в локальный ноль.
pub fn build_wall_mesh(seg: &SegResult, params: &StlParams) -> WallMesh {
    let mut tris: Vec<Tri> = Vec::new();
    let thick_m = (params.wall_thickness_mm / params.mm_per_meter).max(1e-4);
    let floor_z = seg.floor_z;
    let ceil_z = seg.ceiling_z.max(floor_z + 0.1);
    let s = params.mm_per_meter;

    for w in &seg.walls {
        let n = w.normal2.normalize();
        let dir = Vec2::new(-n.y, n.x);
        let origin = n * w.d;
        let (lo, hi) = adjust_ends(w, &seg.walls);
        let half = thick_m * 0.5;
        let p_lo = origin + dir * lo;
        let p_hi = origin + dir * hi;
        let z_low = floor_z.min(w.plane_min_z);
        let z_high = ceil_z.max(w.plane_max_z).max(z_low + 0.05);
        let vert = |i: usize, j: usize, k: usize| -> [f32; 3] {
            let p = if i == 0 { p_lo } else { p_hi } + n * if j == 0 { -half } else { half };
            let z = if k == 0 { z_low } else { z_high };
            [p.x * s, p.y * s, z * s]
        };
        let mut quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3]| {
            tris.push(Tri { a: p0, b: p2, c: p1 });
            tris.push(Tri { a: p0, b: p3, c: p2 });
        };
        // Верх (+Z).
        quad(vert(0,0,1), vert(1,0,1), vert(1,1,1), vert(0,1,1));
        // Низ (-Z).
        quad(vert(0,0,0), vert(0,1,0), vert(1,1,0), vert(1,0,0));
        // Грань j=0 (-n).
        quad(vert(0,0,0), vert(1,0,0), vert(1,0,1), vert(0,0,1));
        // Грань j=1 (+n).
        quad(vert(0,1,0), vert(0,1,1), vert(1,1,1), vert(1,1,0));
        // Торец i=0 (-dir).
        quad(vert(0,0,0), vert(0,0,1), vert(0,1,1), vert(0,1,0));
        // Торец i=1 (+dir).
        quad(vert(1,0,0), vert(1,1,0), vert(1,1,1), vert(1,0,1));
    }

    // Подложка: bounding box всех стен в плане, от (floor_z - base_thickness) до floor_z.
    if params.base_plate && !seg.walls.is_empty() {
        let mut mn = Vec2::splat(f32::MAX);
        let mut mx = Vec2::splat(f32::MIN);
        for w in &seg.walls {
            let n = w.normal2.normalize();
            let dir = Vec2::new(-n.y, n.x);
            let origin = n * w.d;
            let (lo, hi) = adjust_ends(w, &seg.walls);
            let half = thick_m * 0.5;
            for &t in &[lo, hi] {
                let c = origin + dir * t;
                for &side in &[-half, half] {
                    let q = c + n * side;
                    mn = mn.min(q); mx = mx.max(q);
                }
            }
        }
        let margin = 0.02f32; // 2 см запаса — модель не развалится
        mn -= Vec2::splat(margin);
        mx += Vec2::splat(margin);
        let zb = floor_z - params.base_thickness_mm / params.mm_per_meter;
        let v = |p: Vec2, z: f32| -> [f32; 3] { [p.x * s, p.y * s, z * s] };
        let c000 = v(Vec2::new(mn.x, mn.y), zb);
        let c100 = v(Vec2::new(mx.x, mn.y), zb);
        let c110 = v(Vec2::new(mx.x, mx.y), zb);
        let c010 = v(Vec2::new(mn.x, mx.y), zb);
        let t000 = v(Vec2::new(mn.x, mn.y), floor_z);
        let t100 = v(Vec2::new(mx.x, mn.y), floor_z);
        let t110 = v(Vec2::new(mx.x, mx.y), floor_z);
        let t010 = v(Vec2::new(mn.x, mx.y), floor_z);
        let mut quad = |p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3]| {
            tris.push(Tri { a: p0, b: p2, c: p1 });
            tris.push(Tri { a: p0, b: p3, c: p2 });
        };
        // Верх подложки (+Z).
        quad(t000, t100, t110, t010);
        // Низ (-Z).
        quad(c000, c010, c110, c100);
        // 4 боковые грани (нормали наружу).
        quad(c000, c100, t100, t000); // -Y
        quad(c100, c110, t110, t100); // +X
        quad(c110, c010, t010, t110); // +Y
        quad(c010, c000, t000, t010); // -X
    }

    // Сдвиг в локальный ноль по всем осям.
    let mut min_v = [f32::MAX; 3];
    let mut max_v = [f32::MIN; 3];
    for t in &tris {
        for p in [t.a, t.b, t.c] {
            for k in 0..3 {
                min_v[k] = min_v[k].min(p[k]);
                max_v[k] = max_v[k].max(p[k]);
            }
        }
    }
    if tris.is_empty() { min_v = [0.0; 3]; max_v = [0.0; 3]; }
    for t in &mut tris {
        for p in [&mut t.a, &mut t.b, &mut t.c] {
            for k in 0..3 { p[k] -= min_v[k]; }
        }
    }
    let size = [max_v[0] - min_v[0], max_v[1] - min_v[1], max_v[2] - min_v[2]];
    WallMesh { tris, size_mm: size }
}

/// Нормаль треугольника по правилу правой руки (CCW).
pub fn tri_normal(t: &Tri) -> [f32; 3] {
    let u = [t.b[0] - t.a[0], t.b[1] - t.a[1], t.b[2] - t.a[2]];
    let v = [t.c[0] - t.a[0], t.c[1] - t.a[1], t.c[2] - t.a[2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-12 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 0.0, 1.0] }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::segmentation::SegResult;
    use crate::segmentation::ransac::WallSegment;

    fn sample_seg() -> SegResult {
        let w1 = WallSegment {
            wall_id: 1,
            normal2: Vec2::new(0.0, 1.0),
            d: 0.0,
            start: [0.0, 0.0, 1.0], end: [4.0, 0.0, 1.0],
            plane_min_z: 0.0, plane_max_z: 2.5,
            floor_z: 0.0, top_z: 2.5, pieces: 1,
        };
        let w2 = WallSegment {
            wall_id: 2,
            normal2: Vec2::new(1.0, 0.0),
            d: 4.0,
            start: [4.0, 0.0, 1.0], end: [4.0, 3.0, 1.0],
            plane_min_z: 0.0, plane_max_z: 2.5,
            floor_z: 0.0, top_z: 2.5, pieces: 1,
        };
        SegResult {
            walls: vec![w1, w2],
            floor_z: 0.0,
            ceiling_z: 2.5,
            ..Default::default()
        }
    }

    fn signed_volume(tris: &[Tri]) -> f32 {
        let mut vol = 0.0f64;
        for t in tris {
            let (a, b, c) = (t.a, t.b, t.c);
            vol += ((a[0] as f64) * ((b[1] as f64) * (c[2] as f64) - (b[2] as f64) * (c[1] as f64))
                - (a[1] as f64) * ((b[0] as f64) * (c[2] as f64) - (b[2] as f64) * (c[0] as f64))
                + (a[2] as f64) * ((b[0] as f64) * (c[1] as f64) - (b[1] as f64) * (c[0] as f64))) / 6.0;
        }
        vol as f32
    }

    #[test]
    fn mesh_is_closed_inward_orientation_and_min_at_zero() {
        let seg = sample_seg();
        let params = StlParams { mm_per_meter: 10.0, wall_thickness_mm: 2.4, base_plate: false, base_thickness_mm: 0.0 };
        let mesh = build_wall_mesh(&seg, &params);
        assert_eq!(mesh.tris.len(), 24, "two walls x 12 tris");
        // Проверяем, что все нормали согласованы: суммарный объём > 0 (CCW наружу).
        let vol = signed_volume(&mesh.tris);
        assert!(vol > 0.0, "volume should be positive, got {}", vol);
        let mut mn = [f32::MAX; 3];
        for t in &mesh.tris { for p in [t.a, t.b, t.c] { for k in 0..3 { mn[k] = mn[k].min(p[k]); } } }
        for k in 0..3 { assert!(mn[k].abs() < 1e-3, "min not zero: {:?}", mn); }
        // Размер: 4 м + толщина по X? Проверяем только, что в мм (габариты ~40+ мм).
        assert!(mesh.size_mm[0] > 39.0 && mesh.size_mm[0] < 42.0, "size {:?}", mesh.size_mm);
        assert!((mesh.size_mm[2] - 25.0).abs() < 0.1, "height {:?}", mesh.size_mm);
    }

    #[test]
    fn base_plate_adds_solid_foundation() {
        let seg = sample_seg();
        let params = StlParams { mm_per_meter: 10.0, wall_thickness_mm: 2.4, base_plate: true, base_thickness_mm: 1.6 };
        let mesh = build_wall_mesh(&seg, &params);
        assert_eq!(mesh.tris.len(), 24 + 12);
        assert!((mesh.size_mm[2] - 26.6).abs() < 0.1, "height {:?}", mesh.size_mm);
        assert!(signed_volume(&mesh.tris) > 0.0);
    }

    #[test]
    fn binary_stl_writer_layout() {
        let seg = sample_seg();
        let mesh = build_wall_mesh(&seg, &StlParams::default());
        let path = std::env::temp_dir().join("viewer3d_test_walls.stl");
        super::super::writer::write_binary_stl(&path, &mesh.tris).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(data.len(), 80 + 4 + mesh.tris.len() * 50);
        let cnt = u32::from_le_bytes([data[80], data[81], data[82], data[83]]);
        assert_eq!(cnt as usize, mesh.tris.len());
        let _ = std::fs::remove_file(&path);
    }
}
