use glam::{Vec2, Vec3};
use crate::data::point_cloud::{Point, PointCloud};

/// Классы сегментации (коды совпадают с кодами классов при экспорте LAS/TXT).
pub const CLS_OTHER: u8 = 0;
pub const CLS_WALL: u8 = 1;
pub const CLS_FLOOR: u8 = 2;
pub const CLS_CEILING: u8 = 3;

#[derive(Clone, Debug)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
    pub kind: u8,
    pub area: f32,
    pub wall_id: usize,
    pub count: usize,
    pub min_z: f32,
    pub max_z: f32,
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
}

#[derive(Clone, Debug)]
pub struct SegmentParams {
    pub tolerance: f32,
    pub voxel: f32,
    pub max_planes: usize,
    pub min_wall_area: f32,
    pub merge_gap: f32,
    pub corner_gap: f32,
}

impl Default for SegmentParams {
    fn default() -> Self {
        Self { tolerance: 0.03, voxel: 0.04, max_planes: 30, min_wall_area: 0.4, merge_gap: 3.0, corner_gap: 1.5 }
    }
}

#[derive(Clone, Debug)]
pub struct WallSegment {
    pub wall_id: usize,
    pub normal2: Vec2,
    pub d: f32,
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub plane_min_z: f32,
    pub plane_max_z: f32,
    pub floor_z: f32,
    pub top_z: f32,
    pub pieces: usize,
}

#[derive(Clone, Debug, Default)]
pub struct SegResult {
    pub classes: Vec<u8>,
    pub point_wall: Vec<u16>,
    pub planes: Vec<Plane>,
    pub walls: Vec<WallSegment>,
    pub frame_lines: Vec<([f32; 3], [f32; 3])>,
    pub floor_z: f32,
    pub ceiling_z: f32,
    pub counts: [u64; 4],
}

fn voxel_downsample(points: &[Point], step: f32) -> Vec<usize> {
    use std::collections::HashMap;
    let inv = 1.0 / step.max(1e-3);
    let mut seen: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut out = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let key = (
            (p.position[0] * inv).floor() as i64,
            (p.position[1] * inv).floor() as i64,
            (p.position[2] * inv).floor() as i64,
        );
        if seen.insert(key, i).is_none() { out.push(i); }
    }
    out
}

fn fit_plane(pts: &[Vec3], seed_normal: Vec3) -> Option<(Vec3, f32)> {
    if pts.len() < 3 { return None; }
    let n = pts.len() as f32;
    let mut c = Vec3::ZERO;
    for p in pts { c += *p; }
    c /= n;
    // Уточняем наклон через PCA (наименьший собственный вектор ковариации).
    let mut cov = [[0.0f32; 3]; 3];
    for p in pts {
        let v = *p - c;
        cov[0][0] += v.x * v.x; cov[0][1] += v.x * v.y; cov[0][2] += v.x * v.z;
        cov[1][1] += v.y * v.y; cov[1][2] += v.y * v.z;
        cov[2][2] += v.z * v.z;
    }
    cov[1][0] = cov[0][1]; cov[2][0] = cov[0][2]; cov[2][1] = cov[1][2];
    let mut v = seed_normal.normalize();
    // Обратная итерация с вычитанием максимального собственного значения (сдвиг).
    let mut shift = 0.0f32;
    for i in 0..3 {
        shift = shift.max(cov[i][0].abs() + cov[i][1].abs() + cov[i][2].abs());
    }
    for _ in 0..32 {
        let mut w = Vec3::new(
            (cov[0][0] - shift) * v.x + cov[0][1] * v.y + cov[0][2] * v.z,
            cov[1][0] * v.x + (cov[1][1] - shift) * v.y + cov[1][2] * v.z,
            cov[2][0] * v.x + cov[2][1] * v.y + (cov[2][2] - shift) * v.z,
        );
        let norm = w.length();
        if norm < 1e-12 {
            // Вектор оказался в ядре — значит нормаль уже точная.
            break;
        }
        w /= norm;
        if w.dot(v) < 0.0 { w = -w; }
        if (w - v).length() < 1e-6 { v = w; break; }
        v = w;
    }
    let normal = if v.length() > 0.5 { v.normalize() } else { seed_normal.normalize() };
    let d = normal.dot(c);
    Some((normal, d))
}

fn plane_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let u = n.cross(up).normalize();
    let v = n.cross(u).normalize();
    (u, v)
}

fn footprint_area(pts: &[Vec3], n: Vec3) -> f32 {
    if pts.len() < 3 { return 0.0; }
    let (u, v) = plane_basis(n);
    let mut mn = Vec2::splat(f32::MAX);
    let mut mx = Vec2::splat(f32::MIN);
    for p in pts {
        let q = Vec2::new(p.dot(u), p.dot(v));
        mn = mn.min(q);
        mx = mx.max(q);
    }
    ((mx.x - mn.x).max(0.0) * (mx.y - mn.y).max(0.0)) * 0.35
}

pub fn segment_cloud(cloud: &PointCloud, params: &SegmentParams) -> SegResult {
    segment_cloud_ctx(cloud, params, None)
}

pub fn segment_cloud_ctx(cloud: &PointCloud, params: &SegmentParams, ctx: Option<crate::task_guard::TaskCtx>) -> SegResult {
    let pts = &cloud.points;
    let n = pts.len();
    if n == 0 { return SegResult::default(); }

    let tol = params.tolerance.max(0.005);
    if let Some(c) = &ctx { c.set(5); }
    let sample_idx = voxel_downsample(pts, params.voxel.max(0.01));
    let sample: Vec<Vec3> = sample_idx.iter().map(|&i| Vec3::from(pts[i].position)).collect();
    if let Some(c) = &ctx { if c.tick(12) { return SegResult::default(); } }
    let mut rng = fastrand::Rng::with_seed(0x5EED_1234);

    let mut remaining: Vec<usize> = (0..sample.len()).collect();
    let mut planes: Vec<Plane> = Vec::new();
    let max_planes = params.max_planes.clamp(1, 128);
    let min_inliers = 40usize;

    for plane_i in 0..max_planes {
        if let Some(c) = &ctx {
            let p = 12 + (plane_i as u32 * 70 / max_planes as u32) as u8;
            if c.tick(p) { return SegResult::default(); }
        }
        if remaining.len() < min_inliers { break; }
        let mut best: Option<(usize, Vec3, f32)> = None;
        let iters = 220usize;
        for it in 0..iters {
            if it % 20 == 0 {
                if let Some(c) = &ctx {
                    if c.is_cancelled() { return SegResult::default(); }
                }
            }
            let a = remaining[rng.usize(..remaining.len())];
            let b = remaining[rng.usize(..remaining.len())];
            let c = remaining[rng.usize(..remaining.len())];
            if a == b || b == c || a == c { continue; }
            let (pa, pb, pc) = (sample[a], sample[b], sample[c]);
            let nrm = (pb - pa).cross(pc - pa);
            if nrm.length() < 1e-6 { continue; }
            let nrm = nrm.normalize();
            let d = nrm.dot(pa);
            let cnt = remaining.iter().filter(|&&i| (nrm.dot(sample[i]) - d).abs() <= tol).count();
            if best.map(|(bc, _, _)| cnt > bc).unwrap_or(true) { best = Some((cnt, nrm, d)); }
        }
        let Some((_, nrm, d)) = best else { break; };
        let inliers: Vec<usize> = remaining.iter().copied().filter(|&i| (nrm.dot(sample[i]) - d).abs() <= tol).collect();
        if inliers.len() < min_inliers { break; }
        let inlier_pts: Vec<Vec3> = inliers.iter().map(|&i| sample[i]).collect();
        let (normal, plane_d) = fit_plane(&inlier_pts, nrm).unwrap_or((nrm, d));
        let inliers2: Vec<usize> = remaining.iter().copied().filter(|&i| (normal.dot(sample[i]) - plane_d).abs() <= tol).collect();
        if inliers2.len() < min_inliers { break; }
        let inlier_pts2: Vec<Vec3> = inliers2.iter().map(|&i| sample[i]).collect();
        let area = footprint_area(&inlier_pts2, normal);
        let mut aabb_min = Vec3::splat(f32::MAX);
        let mut aabb_max = Vec3::splat(f32::MIN);
        for p in &inlier_pts2 { aabb_min = aabb_min.min(*p); aabb_max = aabb_max.max(*p); }

        let nz = normal.z;
        let kind = if nz > 0.85 { CLS_FLOOR } else if nz < -0.85 { CLS_CEILING } else if nz.abs() < 0.25 { CLS_WALL } else { CLS_OTHER };
        let accept = match kind {
            CLS_WALL => area >= params.min_wall_area * 0.5,
            CLS_FLOOR | CLS_CEILING => area >= 0.5,
            _ => false,
        };
        if accept {
            planes.push(Plane {
                normal, d: plane_d, kind, area, wall_id: 0,
                count: inliers2.len(), min_z: aabb_min.z, max_z: aabb_max.z, aabb_min, aabb_max,
            });
        }
        let rm: std::collections::HashSet<usize> = inliers2.into_iter().collect();
        remaining.retain(|i| !rm.contains(i));
    }

    // Уровни пола и потолка по облаку.
    let mut z_sorted: Vec<f32> = sample.iter().map(|p| p.z).collect();
    z_sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let z_lo = if z_sorted.is_empty() { 0.0 } else { z_sorted[z_sorted.len() / 10] };
    let z_hi = if z_sorted.is_empty() { 0.0 } else { z_sorted[(z_sorted.len() * 9) / 10] };
    let floor_pl: Vec<&Plane> = planes.iter().filter(|p| p.kind == CLS_FLOOR).collect();
    let ceil_pl: Vec<&Plane> = planes.iter().filter(|p| p.kind == CLS_CEILING).collect();
    let floor_z = floor_pl.iter().map(|p| p.min_z).fold(z_lo, f32::min);
    let ceiling_z = ceil_pl.iter().map(|p| p.max_z).fold(z_hi, f32::max);

    if let Some(c) = &ctx { if c.tick(85) { return SegResult::default(); } }
    let mut classes = vec![CLS_OTHER; n];
    let mut best_dist = vec![f32::MAX; n];
    let mut point_wall = vec![0u16; n];
    for (pi, pl) in planes.iter().enumerate() {
        if let Some(c) = &ctx {
            let p = 85 + (pi as u32 * 13 / planes.len().max(1) as u32) as u8;
            if c.tick(p) { return SegResult::default(); }
        }
        for (i, p) in pts.iter().enumerate() {
            let v = Vec3::from(p.position);
            let dist = (pl.normal.dot(v) - pl.d).abs();
            if dist > tol { continue; }
            if pl.kind == CLS_FLOOR && v.z > floor_z + tol * 2.0 { continue; }
            if pl.kind == CLS_CEILING && v.z < ceiling_z - tol * 2.0 { continue; }
            if dist < best_dist[i] {
                best_dist[i] = dist;
                classes[i] = pl.kind;
                point_wall[i] = pi as u16;
            }
        }
    }

    let mut counts = [0u64; 4];
    for &c in &classes { if (c as usize) < 4 { counts[c as usize] += 1; } }

    SegResult {
        classes, point_wall, planes, walls: Vec::new(), frame_lines: Vec::new(),
        floor_z, ceiling_z, counts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::point_cloud::Point;

    #[test]
    fn segment_room_and_merge_wall_behind_obstacle() {
        let mut cloud = PointCloud::new("room".into());
        let mut push = |x: f32, y: f32, z: f32| {
            cloud.points.push(Point { position: [x, y, z], color: [0.5; 3], intensity: 0.0 });
        };
        // Пол и потолок.
        for ix in 0..50 {
            for iy in 0..50 {
                push(ix as f32 * 0.1, iy as f32 * 0.1, 0.0);
                push(ix as f32 * 0.1, iy as f32 * 0.1, 2.7);
            }
        }
        // Стена y=0, x∈[0,4], с разрывом 2 м (шкаф x∈[1.5,3.5]).
        for ix in 0..15 {
            for iz in 0..25 {
                push(ix as f32 * 0.1, 0.0, 0.2 + iz as f32 * 0.1);
            }
        }
        for ix in 35..50 {
            for iz in 0..25 {
                push(ix as f32 * 0.1, 0.0, 0.2 + iz as f32 * 0.1);
            }
        }
        // Вторая стена x=4.9, y∈[0,5] (угол y=0), не доходит до угла по x на 1 м.
        for iy in 0..10 {
            for iz in 0..25 {
                push(4.9, iy as f32 * 0.1, 0.2 + iz as f32 * 0.1);
            }
        }
        cloud.recalc_bounds();
        let params = SegmentParams::default();
        let res = crate::segmentation::run(&cloud, &params);
        assert_eq!(res.counts[CLS_FLOOR as usize] > 1000, true, "floor count {:?}", res.counts);
        // Разорванные куски стены y=0 должны склеиться в одну стену.
        let long_wall = res.walls.iter().find(|w| w.normal2.y.abs() > 0.9 && w.normal2.x.abs() < 0.1)
            .expect("wall y=0");
        assert!((long_wall.end[0] - long_wall.start[0]).abs() >= 3.5, "wall not joined: {:?}", long_wall);
        assert!(res.walls.len() >= 1, "walls {:?}", res.walls.len());
    }
}
