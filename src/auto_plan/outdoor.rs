use super::{OutdoorParams, COL_FENCE, COL_STAIR, COL_WALL};
use crate::data::point_cloud::CadLine;
use std::collections::{HashMap, HashSet, VecDeque};

struct Cell {
    count: u32,
    min_z: f32,
    max_z: f32,
}

fn build_grid(pts: &[[f32; 3]], step: f32) -> HashMap<(i32, i32), Cell> {
    let mut grid: HashMap<(i32, i32), Cell> = HashMap::new();
    for p in pts {
        let k = ((p[0] / step).floor() as i32, (p[1] / step).floor() as i32);
        let e = grid.entry(k).or_insert(Cell { count: 0, min_z: f32::MAX, max_z: f32::MIN });
        e.count += 1;
        if p[2] < e.min_z { e.min_z = p[2]; }
        if p[2] > e.max_z { e.max_z = p[2]; }
    }
    grid
}

fn components(cells: &HashSet<(i32, i32)>) -> Vec<Vec<(i32, i32)>> {
    let mut visited: HashSet<(i32, i32)> = HashSet::new();
    let mut out = Vec::new();
    for &start in cells {
        if visited.contains(&start) { continue; }
        visited.insert(start);
        let mut q = VecDeque::new();
        q.push_back(start);
        let mut comp = Vec::new();
        while let Some((x, y)) = q.pop_front() {
            comp.push((x, y));
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if dx == 0 && dy == 0 { continue; }
                    let n = (x + dx, y + dy);
                    if cells.contains(&n) && visited.insert(n) { q.push_back(n); }
                }
            }
        }
        out.push(comp);
    }
    out
}

fn dp_simplify(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if pts.len() < 3 { return pts.to_vec(); }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((i0, i1)) = stack.pop() {
        if i1 <= i0 + 1 { continue; }
        let a = pts[i0];
        let b = pts[i1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = (dx * dx + dy * dy).sqrt();
        let mut max_d = 0.0f32;
        let mut idx = i0;
        for i in i0 + 1..i1 {
            let p = pts[i];
            let d = if len < 1e-9 {
                ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt()
            } else {
                ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len
            };
            if d > max_d { max_d = d; idx = i; }
        }
        if max_d > eps {
            keep[idx] = true;
            stack.push((i0, idx));
            stack.push((idx, i1));
        }
    }
    pts.iter().enumerate().filter(|(i, _)| keep[*i]).map(|(_, p)| *p).collect()
}

fn add_edge(adj: &mut HashMap<(i32, i32), Vec<(i32, i32)>>, a: (i32, i32), b: (i32, i32)) {
    adj.entry(a).or_default().push(b);
}

fn boundary_polylines(cells: &HashSet<(i32, i32)>, step: f32) -> Vec<Vec<[f32; 2]>> {
    let mut adj: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for &(ix, iy) in cells {
        if !cells.contains(&(ix, iy - 1)) { add_edge(&mut adj, (ix, iy), (ix + 1, iy)); }
        if !cells.contains(&(ix + 1, iy)) { add_edge(&mut adj, (ix + 1, iy), (ix + 1, iy + 1)); }
        if !cells.contains(&(ix, iy + 1)) { add_edge(&mut adj, (ix + 1, iy + 1), (ix, iy + 1)); }
        if !cells.contains(&(ix - 1, iy)) { add_edge(&mut adj, (ix, iy + 1), (ix, iy)); }
    }
    let mut out = Vec::new();
    let guard_max = cells.len().saturating_mul(8).max(16);
    loop {
        let start = adj.iter().find_map(|(k, v)| if !v.is_empty() { Some(*k) } else { None });
        let Some(start) = start else { break; };
        let mut chain = vec![start];
        let mut cur = start;
        let mut guard = 0usize;
        loop {
            guard += 1;
            if guard > guard_max { break; }
            let next = adj.get_mut(&cur).and_then(|v| v.pop());
            match next {
                Some(n) => {
                    chain.push(n);
                    cur = n;
                    if cur == start { break; }
                }
                None => break,
            }
        }
        if chain.len() >= 2 {
            let mut poly: Vec<[f32; 2]> = chain.into_iter()
                .map(|(x, y)| [x as f32 * step, y as f32 * step])
                .collect();
            poly.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
            if poly.len() >= 2 { out.push(poly); }
        }
    }
    out
}

fn centerline(cells: &[(i32, i32)], step: f32) -> Vec<[f32; 2]> {
    if cells.is_empty() { return Vec::new(); }
    let n = cells.len() as f32;
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    for &(ix, iy) in cells {
        cx += (ix as f32 + 0.5) * step;
        cy += (iy as f32 + 0.5) * step;
    }
    cx /= n;
    cy /= n;
    let mut sxx = 0.0f32;
    let mut sxy = 0.0f32;
    let mut syy = 0.0f32;
    for &(ix, iy) in cells {
        let dx = (ix as f32 + 0.5) * step - cx;
        let dy = (iy as f32 + 0.5) * step - cy;
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (ax, ay) = (theta.cos(), theta.sin());
    let (px, py) = (-ay, ax);
    let mut uv: Vec<(f32, f32)> = cells.iter().map(|&(ix, iy)| {
        let dx = (ix as f32 + 0.5) * step - cx;
        let dy = (iy as f32 + 0.5) * step - cy;
        (dx * ax + dy * ay, dx * px + dy * py)
    }).collect();
    uv.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let u_min = uv.first().map(|v| v.0).unwrap_or(0.0);
    let u_max = uv.last().map(|v| v.0).unwrap_or(0.0);
    let bin = (step * 3.0).max(0.30);
    let nb = (((u_max - u_min) / bin).floor() as i32 + 1).max(1) as usize;
    let mut su = vec![0.0f32; nb];
    let mut sv = vec![0.0f32; nb];
    let mut cnt = vec![0usize; nb];
    for (u, v) in uv {
        let mut bi = ((u - u_min) / bin).floor() as i32;
        if bi < 0 { bi = 0; }
        if bi as usize >= nb { bi = nb as i32 - 1; }
        let bi = bi as usize;
        su[bi] += u;
        sv[bi] += v;
        cnt[bi] += 1;
    }
    let mut line = Vec::new();
    for i in 0..nb {
        if cnt[i] > 0 {
            let u = su[i] / cnt[i] as f32;
            let v = sv[i] / cnt[i] as f32;
            line.push([cx + u * ax + v * px, cy + u * ay + v * py]);
        }
    }
    line
}

fn push_line(lines: &mut Vec<CadLine>, a: [f32; 2], b: [f32; 2], z: f32, color: [f32; 3]) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    if dx * dx + dy * dy < 1e-8 { return; }
    lines.push(CadLine { start: [a[0], a[1], z], end: [b[0], b[1], z], color });
}

pub struct OutdoorResult {
    pub lines: Vec<CadLine>,
    pub walls: usize,
    pub fences: usize,
    pub stairs: usize,
}

fn detect_objects(pts: &[[f32; 3]], p: &OutdoorParams) -> OutdoorResult {
    let step = 0.15f32;
    let grid = build_grid(pts, step);
    let mut lines: Vec<CadLine> = Vec::new();
    let mut walls_count = 0usize;
    let mut fences_count = 0usize;
    let mut stairs_count = 0usize;

    // --- Стены зданий ---
    if p.walls {
        let mut wall_cells: HashSet<(i32, i32)> = HashSet::new();
        for (&k, c) in &grid {
            if c.count >= 2 && (c.max_z - c.min_z) >= p.min_wall_height_m {
                wall_cells.insert(k);
            }
        }
        for comp in components(&wall_cells) {
            if comp.len() < 4 { continue; }
            let set: HashSet<(i32, i32)> = comp.iter().copied().collect();
            let avg_z = comp.iter().map(|k| grid[k].min_z).fold(f32::MAX, f32::min);
            for poly in boundary_polylines(&set, step) {
                let simp = dp_simplify(&poly, 0.20);
                for w in simp.windows(2) {
                    let before = lines.len();
                    push_line(&mut lines, w[0], w[1], avg_z, COL_WALL);
                    if lines.len() > before { walls_count += 1; }
                }
            }
        }
    }

    // --- Заборы ---
    if p.fences && p.min_wall_height_m > 0.70 {
        let mut fence_cells: HashSet<(i32, i32)> = HashSet::new();
        for (&k, c) in &grid {
            let rel = c.max_z - c.min_z;
            if c.count >= 2 && rel >= 0.70 && rel < p.min_wall_height_m {
                fence_cells.insert(k);
            }
        }
        for comp in components(&fence_cells) {
            if comp.len() < 4 { continue; }
            let minx = comp.iter().map(|c| c.0).min().unwrap();
            let maxx = comp.iter().map(|c| c.0).max().unwrap();
            let miny = comp.iter().map(|c| c.1).min().unwrap();
            let maxy = comp.iter().map(|c| c.1).max().unwrap();
            let w = (maxx - minx + 1) as f32 * step;
            let l = (maxy - miny + 1) as f32 * step;
            let max_dim = w.max(l);
            let area = comp.len() as f32 * step * step;
            if max_dim < 0.80 || area / max_dim > 1.4 { continue; }
            let avg_z = comp.iter().map(|k| grid[k].min_z).fold(f32::MAX, f32::min);
            let line = centerline(&comp, step);
            let simp = dp_simplify(&line, 0.20);
            let before = lines.len();
            for w in simp.windows(2) { push_line(&mut lines, w[0], w[1], avg_z, COL_FENCE); }
            if lines.len() > before { fences_count += 1; }
        }
    }

    // --- Лестницы ---
    if p.stairs {
        let dirs: [(i32, i32); 8] = [
            (1, 0), (-1, 0), (0, 1), (0, -1),
            (1, 1), (1, -1), (-1, 1), (-1, -1),
        ];
        let off = 2i32; // ~0.30 м
        let mut stair_cells: HashSet<(i32, i32)> = HashSet::new();
        for (&(ix, iy), c) in &grid {
            if c.count < 2 { continue; }
            for &(dx, dy) in &dirs {
                let mut cur = (ix, iy);
                let mut h = c.min_z;
                let mut path = vec![cur];
                let mut steps = 0usize;
                for _ in 0..10 {
                    let nx = cur.0 + dx * off;
                    let ny = cur.1 + dy * off;
                    let Some(nc) = grid.get(&(nx, ny)) else { break; };
                    if nc.count < 2 { break; }
                    let dh = nc.min_z - h;
                    if dh >= 0.12 && dh <= 0.22 {
                        steps += 1;
                        h = nc.min_z;
                        cur = (nx, ny);
                        path.push(cur);
                        if steps >= 3 { break; }
                    } else {
                        break;
                    }
                }
                if steps >= 3 {
                    for ck in path { stair_cells.insert(ck); }
                }
            }
        }
        for comp in components(&stair_cells) {
            if comp.len() < 4 { continue; }
            let minx = comp.iter().map(|c| c.0).min().unwrap();
            let maxx = comp.iter().map(|c| c.0).max().unwrap();
            let miny = comp.iter().map(|c| c.1).min().unwrap();
            let maxy = comp.iter().map(|c| c.1).max().unwrap();
            let z = comp.iter().map(|k| grid[k].min_z).fold(f32::MAX, f32::min);
            let x0 = minx as f32 * step;
            let x1 = (maxx + 1) as f32 * step;
            let y0 = miny as f32 * step;
            let y1 = (maxy + 1) as f32 * step;
            push_line(&mut lines, [x0, y0], [x1, y0], z, COL_STAIR);
            push_line(&mut lines, [x1, y0], [x1, y1], z, COL_STAIR);
            push_line(&mut lines, [x1, y1], [x0, y1], z, COL_STAIR);
            push_line(&mut lines, [x0, y1], [x0, y0], z, COL_STAIR);
            // стрелка направления подъёма: от самой низкой ячейки к самой высокой
            let low = comp.iter().min_by(|a, b| grid[a].min_z.partial_cmp(&grid[b].min_z).unwrap()).unwrap();
            let high = comp.iter().max_by(|a, b| grid[a].min_z.partial_cmp(&grid[b].min_z).unwrap()).unwrap();
            let lc = [((low.0 as f32 + 0.5) * step), ((low.1 as f32 + 0.5) * step)];
            let hc = [((high.0 as f32 + 0.5) * step), ((high.1 as f32 + 0.5) * step)];
            let dx = hc[0] - lc[0];
            let dy = hc[1] - lc[1];
            let len = (dx * dx + dy * dy).sqrt();
            if len > 0.15 {
                push_line(&mut lines, lc, hc, z + 0.01, COL_STAIR);
                let ux = dx / len;
                let uy = dy / len;
                let ah = 0.22f32;
                let a1 = [hc[0] - ux * ah - uy * ah * 0.6, hc[1] - uy * ah + ux * ah * 0.6];
                let a2 = [hc[0] - ux * ah + uy * ah * 0.6, hc[1] - uy * ah - ux * ah * 0.6];
                push_line(&mut lines, hc, a1, z + 0.01, COL_STAIR);
                push_line(&mut lines, hc, a2, z + 0.01, COL_STAIR);
            }
            stairs_count += 1;
        }
    }

    OutdoorResult { lines, walls: walls_count, fences: fences_count, stairs: stairs_count }
}

pub fn run_outdoor_detection(app: &mut crate::app::App) -> String {
    let idx = app.active;
    if idx >= app.clouds.len() || app.clouds[idx].points.is_empty() {
        let msg = "Нет активного облака для поиска объектов топосъёмки".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg.clone());
        return msg;
    }
    let pts: Vec<[f32; 3]> = app.clouds[idx].points.iter().map(|p| p.position).collect();
    let params = app.auto_plan.outdoor.clone();
    let res = detect_objects(&pts, &params);
    app.auto_plan.layers.walls.count = res.walls;
    app.auto_plan.layers.fences.count = res.fences;
    app.auto_plan.layers.stairs.count = res.stairs;
    app.auto_plan.layers.windows.count = 0;
    app.auto_plan.layers.doors.count = 0;
    super::set_plan_lines(app, idx, res.lines);
    let msg = format!(
        "Топосъёмка: найдено стен {}, заборов {}, лестниц {}",
        res.walls, res.fences, res.stairs
    );
    app.auto_plan.report(msg.clone());
    app.say(msg.clone());
    msg
}

pub fn apply_request(app: &mut crate::app::App) {
    if app.auto_plan.request_outdoor {
        app.auto_plan.request_outdoor = false;
        run_outdoor_detection(app);
    }
}
