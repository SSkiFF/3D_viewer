use glam::{Vec2, Vec3};
use crate::data::point_cloud::PointCloud;
use super::ransac::{SegResult, SegmentParams, WallSegment, CLS_WALL};

fn angle_deg(a: Vec2, b: Vec2) -> f32 {
    let d = a.dot(b).abs().clamp(0.0, 1.0);
    d.acos().to_degrees()
}

fn line_dir_from_normal(n: Vec2) -> Vec2 {
    Vec2::new(-n.y, n.x).normalize()
}

fn project_interval(pts: &[Vec3], origin: Vec2, dir: Vec2) -> (f32, f32) {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for p in pts {
        let t = (Vec2::new(p.x, p.y) - origin).dot(dir);
        lo = lo.min(t); hi = hi.max(t);
    }
    (lo, hi)
}

fn solve2(n1: Vec2, d1: f32, n2: Vec2, d2: f32) -> Option<(f32, f32)> {
    let det = n1.x * n2.y - n1.y * n2.x;
    if det.abs() < 1e-6 { return None; }
    let x = (d1 * n2.y - d2 * n1.y) / det;
    let y = (n1.x * d2 - n2.x * d1) / det;
    Some((x, y))
}

/// Склейка копланарных вертикальных фрагментов и продление стен до углов/пола/потолка.
pub fn merge_walls(cloud: &PointCloud, res: &mut SegResult, params: &SegmentParams) {
    merge_walls_ctx(cloud, res, params, None)
}

pub fn merge_walls_ctx(cloud: &PointCloud, res: &mut SegResult, params: &SegmentParams, ctx: Option<crate::task_guard::TaskCtx>) {
    let pts = &cloud.points;
    let wall_idx: Vec<usize> = res.planes.iter().enumerate()
        .filter(|(_, p)| p.kind == CLS_WALL)
        .map(|(i, _)| i).collect();
    let m = wall_idx.len();
    if m == 0 { res.walls.clear(); res.frame_lines.clear(); return; }

    // Точки каждой вертикальной плоскости.
    let mut plane_pts: Vec<Vec<Vec3>> = vec![Vec::new(); res.planes.len()];
    for (i, p) in pts.iter().enumerate() {
        if res.classes[i] != CLS_WALL { continue; }
        let pi = res.point_wall[i] as usize;
        if pi < plane_pts.len() { plane_pts[pi].push(Vec3::from(p.position)); }
    }

    let mut normals: Vec<Vec2> = Vec::with_capacity(m);
    let mut offsets: Vec<f32> = Vec::with_capacity(m);
    for &pi in &wall_idx {
        let pl = &res.planes[pi];
        let nxy = Vec2::new(pl.normal.x, pl.normal.y);
        let len2 = nxy.length();
        let mut n2 = if len2 > 1e-6 { nxy / len2 } else { Vec2::X };
        let mut d2 = pl.d / len2.max(1e-6);
        if n2.x < 0.0 || (n2.x.abs() < 1e-6 && n2.y < 0.0) {
            n2 = -n2;
            d2 = -d2;
        }
        normals.push(n2);
        offsets.push(d2);
    }

    // Объединение в группы: угол нормалей < 4°, расстояние плоскостей < 0.08 м, разрыв вдоль стены <= merge_gap.
    let mut group: Vec<usize> = (0..m).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for a in 0..m {
            if let Some(c) = &ctx { if c.tick(98) { return; } }
            for b in (a + 1)..m {
                if group[a] == group[b] { continue; }
                if angle_deg(normals[a], normals[b]) > 4.0 { continue; }
                if (offsets[a] - offsets[b]).abs() > 0.08 { continue; }
                let dir = line_dir_from_normal(normals[a]);
                let origin = normals[a] * offsets[a];
                let mut alo = f32::MAX; let mut ahi = f32::MIN;
                let mut blo = f32::MAX; let mut bhi = f32::MIN;
                for k in 0..m {
                    if group[k] == group[a] {
                        let (lo, hi) = project_interval(&plane_pts[wall_idx[k]], origin, dir);
                        alo = alo.min(lo); ahi = ahi.max(hi);
                    } else if group[k] == group[b] {
                        let (lo, hi) = project_interval(&plane_pts[wall_idx[k]], origin, dir);
                        blo = blo.min(lo); bhi = bhi.max(hi);
                    }
                }
                if alo > ahi || blo > bhi { continue; }
                let gap = (alo.max(blo) - ahi.min(bhi)).max(0.0);
                if gap > params.merge_gap { continue; }
                let ga = group[a];
                let gb = group[b];
                for g in group.iter_mut() { if *g == gb { *g = ga; } }
                changed = true;
            }
        }
    }

    // Собираем группы в стены с усреднённой плоскостью и продлением по высоте.
    let mut walls: Vec<WallSegment> = Vec::new();
    let mut groups: Vec<usize> = group.clone();
    groups.sort_unstable();
    groups.dedup();
    for g in groups {
        let members: Vec<usize> = (0..m).filter(|&k| group[k] == g).collect();
        if members.is_empty() { continue; }
        let mut nsum = Vec2::ZERO;
        let mut dsum = 0.0f32;
        let mut wcount = 0.0f32;
        let mut all_pts: Vec<Vec3> = Vec::new();
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        let mut pieces = 0usize;
        for &k in &members {
            let pi = wall_idx[k];
            let pl = &res.planes[pi];
            let cnt = plane_pts[pi].len().max(1) as f32;
            nsum += normals[k] * cnt;
            dsum += offsets[k] * cnt;
            wcount += cnt;
            all_pts.extend_from_slice(&plane_pts[pi]);
            min_z = min_z.min(pl.min_z);
            max_z = max_z.max(pl.max_z);
            pieces += 1;
        }
        if wcount <= 0.0 || all_pts.len() < 3 { continue; }
        let n2 = if nsum.length() > 1e-6 { nsum.normalize() } else { normals[members[0]] };
        let d2 = dsum / wcount;
        let dir = line_dir_from_normal(n2);
        let origin = n2 * d2;
        let (lo, hi) = project_interval(&all_pts, origin, dir);
        let p0 = origin + dir * lo;
        let p1 = origin + dir * hi;
        let wid = walls.len() + 1;
        for &k in &members { res.planes[wall_idx[k]].wall_id = wid; }
        walls.push(WallSegment {
            wall_id: wid,
            normal2: n2, d: d2,
            start: [p0.x, p0.y, (min_z + max_z) * 0.5],
            end: [p1.x, p1.y, (min_z + max_z) * 0.5],
            plane_min_z: min_z, plane_max_z: max_z,
            floor_z: res.floor_z, top_z: res.ceiling_z,
            pieces,
        });
    }

    // Дотяжка концов до пересечений с соседними непараллельными стенами (углов).
    let wall_n = walls.len();
    for i in 0..wall_n {
        let n_i = walls[i].normal2;
        let d_i = walls[i].d;
        let dir_i = line_dir_from_normal(n_i);
        let origin_i = n_i * d_i;
        let t_start = (Vec2::new(walls[i].start[0], walls[i].start[1]) - origin_i).dot(dir_i);
        let t_end = (Vec2::new(walls[i].end[0], walls[i].end[1]) - origin_i).dot(dir_i);
        let t_lo = t_start.min(t_end);
        let t_hi = t_start.max(t_end);
        let mut new_lo = t_lo;
        let mut new_hi = t_hi;
        for j in 0..wall_n {
            if i == j { continue; }
            let Some((cx, cy)) = solve2(n_i, d_i, walls[j].normal2, walls[j].d) else { continue; };
            let t_corner = (Vec2::new(cx, cy) - origin_i).dot(dir_i);
            if (t_corner - t_lo).abs() <= params.corner_gap && t_corner < t_lo {
                new_lo = new_lo.min(t_corner);
            } else if (t_corner - t_hi).abs() <= params.corner_gap && t_corner > t_hi {
                new_hi = new_hi.max(t_corner);
            }
        }
        if new_lo != t_lo || new_hi != t_hi {
            let p_lo = origin_i + dir_i * new_lo;
            let p_hi = origin_i + dir_i * new_hi;
            let z0 = walls[i].start[2];
            let z1 = walls[i].end[2];
            if t_start <= t_end {
                walls[i].start[0] = p_lo.x; walls[i].start[1] = p_lo.y;
                walls[i].end[0] = p_hi.x; walls[i].end[1] = p_hi.y;
            } else {
                walls[i].start[0] = p_hi.x; walls[i].start[1] = p_hi.y;
                walls[i].end[0] = p_lo.x; walls[i].end[1] = p_lo.y;
            }
            walls[i].start[2] = z0;
            walls[i].end[2] = z1;
        }
    }

    // Каркас стен: горизонтальные линии сверху/снизу и вертикальные стойки от пола до потолка.
    let mut frame = Vec::new();
    for w in &walls {
        let z0 = w.floor_z.min(w.plane_min_z);
        let z1 = w.top_z.max(w.plane_max_z).max(z0 + 0.05);
        let a_top = [w.start[0], w.start[1], z1];
        let b_top = [w.end[0], w.end[1], z1];
        let a_bot = [w.start[0], w.start[1], z0];
        let b_bot = [w.end[0], w.end[1], z0];
        frame.push((a_top, b_top));
        frame.push((a_bot, b_bot));
        frame.push((a_bot, a_top));
        frame.push((b_bot, b_top));
    }
    res.walls = walls;
    res.frame_lines = frame;
    if let Some(c) = &ctx { c.set(100); }
}
