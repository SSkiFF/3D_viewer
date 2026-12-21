use super::{IndoorParams, COL_DOOR, COL_WALL, COL_WINDOW};
use crate::data::point_cloud::CadLine;

const RASTER: f32 = 0.05;

#[allow(dead_code)]
fn polyline_simplify(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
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

/// Найти доминирующие направления отрезков (упрощённый Хаф/ориентация стен).
fn dominant_angle(segments: &[([f32; 2], [f32; 2])]) -> f32 {
    // Угол главной стены по длине; при выравнивании 90° все стены приводятся к сетке.
    let mut best_len = -1.0f32;
    let mut best_ang = 0.0f32;
    for &(a, b) in segments {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l = (dx * dx + dy * dy).sqrt();
        if l > best_len {
            best_len = l;
            best_ang = dy.atan2(dx);
        }
    }
    best_ang
}

fn snap_90(a: [f32; 2], b: [f32; 2], ang: f32) -> ([f32; 2], [f32; 2]) {
    let (sa, ca) = ang.sin_cos();
    let tx = |p: [f32; 2]| -> [f32; 2] { [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca] };
    let inv = |p: [f32; 2]| -> [f32; 2] { [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca] };
    let mut ua = tx(a);
    let mut ub = tx(b);
    if (ua[0] - ub[0]).abs() >= (ua[1] - ub[1]).abs() {
        let y = (ua[1] + ub[1]) * 0.5;
        ua[1] = y; ub[1] = y;
    } else {
        let x = (ua[0] + ub[0]) * 0.5;
        ua[0] = x; ub[0] = x;
    }
    (inv(ua), inv(ub))
}

/// Сегментация растра среза на прямые стены через Хаф-подобное голосование по осям
/// и трассировку строк/столбцов.
fn extract_wall_lines(slice: &[[f32; 2]]) -> Vec<([f32; 2], [f32; 2])> {
    if slice.is_empty() { return Vec::new(); }
    let mut minx = f32::MAX; let mut miny = f32::MAX;
    let mut maxx = f32::MIN; let mut maxy = f32::MIN;
    for p in slice {
        minx = minx.min(p[0]); miny = miny.min(p[1]);
        maxx = maxx.max(p[0]); maxy = maxy.max(p[1]);
    }
    let nx = ((maxx - minx) / RASTER).ceil().max(1.0) as usize;
    let ny = ((maxy - miny) / RASTER).ceil().max(1.0) as usize;
    let mut occ = vec![0u32; nx * ny];
    for p in slice {
        let ix = (((p[0] - minx) / RASTER).floor() as isize).clamp(0, nx as isize - 1) as usize;
        let iy = (((p[1] - miny) / RASTER).floor() as isize).clamp(0, ny as isize - 1) as usize;
        occ[iy * nx + ix] += 1;
    }
    // Строки и столбцы с плотными последовательностями (стены) -> отрезки.
    let mut segs: Vec<([f32; 2], [f32; 2])> = Vec::new();
    let thresh = 2u32;
    // вертикальные стены: по столбцам
    for ix in 0..nx {
        let mut run_start: Option<usize> = None;
        for iy in 0..=ny {
            let solid = iy < ny && occ[iy * nx + ix] >= thresh;
            if solid && run_start.is_none() { run_start = Some(iy); }
            if !solid {
                if let Some(s) = run_start.take() {
                    if iy - s >= 6 {
                        let x = minx + (ix as f32 + 0.5) * RASTER;
                        segs.push(([x, miny + s as f32 * RASTER], [x, miny + iy as f32 * RASTER]));
                    }
                }
            }
        }
    }
    // горизонтальные стены: по строкам
    for iy in 0..ny {
        let mut run_start: Option<usize> = None;
        for ix in 0..=nx {
            let solid = ix < nx && occ[iy * nx + ix] >= thresh;
            if solid && run_start.is_none() { run_start = Some(ix); }
            if !solid {
                if let Some(s) = run_start.take() {
                    if ix - s >= 6 {
                        let y = miny + (iy as f32 + 0.5) * RASTER;
                        segs.push(([minx + s as f32 * RASTER, y], [minx + ix as f32 * RASTER, y]));
                    }
                }
            }
        }
    }
    segs
}

fn merge_collinear(segs: Vec<([f32; 2], [f32; 2])>) -> Vec<([f32; 2], [f32; 2])> {
    let mut out: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for (a, b) in segs {
        let vertical = (a[0] - b[0]).abs() < 1e-4;
        let mut merged = false;
        for (oa, ob) in out.iter_mut() {
            let ov = (oa[0] - ob[0]).abs() < 1e-4;
            if vertical != ov { continue; }
            if vertical {
                if (oa[0] - a[0]).abs() < 0.12 && a[1] <= ob[1] + 0.15 && b[1] >= oa[1] - 0.15 {
                    oa[1] = oa[1].min(a[1]);
                    ob[1] = ob[1].max(b[1]);
                    merged = true; break;
                }
            } else {
                if (oa[1] - a[1]).abs() < 0.12 && a[0] <= ob[0] + 0.15 && b[0] >= oa[0] - 0.15 {
                    oa[0] = oa[0].min(a[0]);
                    ob[0] = ob[0].max(b[0]);
                    merged = true; break;
                }
            }
        }
        if !merged { out.push((a, b)); }
    }
    out
}

fn push_seg(lines: &mut Vec<CadLine>, a: [f32; 2], b: [f32; 2], z: f32, color: [f32; 3]) {
    lines.push(CadLine { start: [a[0], a[1], z], end: [b[0], b[1], z], color });
}

pub struct IndoorResult {
    pub lines: Vec<CadLine>,
    pub walls: usize,
    pub windows: usize,
    pub doors: usize,
}

fn detect_indoor(pts: &[[f32; 3]], p: &IndoorParams) -> IndoorResult {
    if pts.is_empty() { return IndoorResult { lines: Vec::new(), walls: 0, windows: 0, doors: 0 }; }
    let mut zmin = f32::MAX;
    let mut zmax = f32::MIN;
    for q in pts {
        zmin = zmin.min(q[2]);
        zmax = zmax.max(q[2]);
    }
    // отметка пола: гистограмма по Z с шагом 0.05 м, наиболее частый низкий бин
    let bin = 0.05f32;
    let nb = (((zmax - zmin) / bin).floor() as i32 + 1).max(1) as usize;
    let mut hist = vec![0u32; nb];
    for q in pts {
        let bi = (((q[2] - zmin) / bin).floor() as i32).clamp(0, nb as i32 - 1) as usize;
        hist[bi] += 1;
    }
    let mut floor_bin = 0usize;
    let mut best = 0u32;
    for (i, &c) in hist.iter().enumerate() {
        if i * 1 < nb / 3 + 1 && c > best { best = c; floor_bin = i; }
    }
    let floor_z = zmin + floor_bin as f32 * bin;
    let _ceiling_z = zmax;

    let slice_lo = floor_z + p.slice_height_m - 0.15;
    let slice_hi = floor_z + p.slice_height_m + 0.15;
    let slice: Vec<[f32; 2]> = pts.iter()
        .filter(|q| q[2] >= slice_lo && q[2] <= slice_hi)
        .map(|q| [q[0], q[1]])
        .collect();
    if slice.is_empty() {
        return IndoorResult { lines: Vec::new(), walls: 0, windows: 0, doors: 0 };
    }

    let raw = extract_wall_lines(&slice);
    let mut segs = merge_collinear(raw);
    if segs.len() >= 2 {
        let ang = dominant_angle(&segs);
        segs = segs.into_iter().map(|(a, b)| if p.align_90 { snap_90(a, b, ang) } else { (a, b) }).collect();
        let mut merged = merge_collinear(segs);
        merged.sort_by(|a, b| {
            let la = (a.1[0] - a.0[0]).abs() + (a.1[1] - a.0[1]).abs();
            let lb = (b.1[0] - b.0[0]).abs() + (b.1[1] - b.0[1]).abs();
            lb.partial_cmp(&la).unwrap_or(std::cmp::Ordering::Equal)
        });
        segs = merged;
    }

    let wall_z = floor_z;
    let mut lines: Vec<CadLine> = Vec::new();
    let mut walls = 0usize;
    for &(a, b) in &segs {
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if len >= 0.35 {
            push_line_ext(&mut lines, a, b, wall_z, COL_WALL);
            walls += 1;
        }
    }

    // Разрывы между концами стен/сегментами: ширина 0.5–3.5 м.
    let mut doors = 0usize;
    let mut windows = 0usize;
    let mut endpoint_pairs: Vec<(f32, [f32; 2], [f32; 2])> = Vec::new();
    for i in 0..segs.len() {
        for j in (i + 1)..segs.len() {
            let (a0, a1) = segs[i];
            let (b0, b1) = segs[j];
            for &pa in &[a0, a1] {
                for &pb in &[b0, b1] {
                    let d = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
                    if d >= 0.5 && d <= 3.5 {
                        endpoint_pairs.push((d, pa, pb));
                    }
                }
            }
        }
    }
    endpoint_pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Открытия: пара концов, между которыми нет точек среза на линии.
    let mut used_openings: Vec<([f32; 2], [f32; 2])> = Vec::new();
    for (_, pa, pb) in endpoint_pairs {
        let mid = [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5];
        if used_openings.iter().any(|(oa, ob)| {
            let ma = [(oa[0] + ob[0]) * 0.5, (oa[1] + ob[1]) * 0.5];
            ((ma[0] - mid[0]).powi(2) + (ma[1] - mid[1]).powi(2)).sqrt() < 0.45
        }) { continue; }
        // Проверка отсутствия массы точек вдоль линии в срезе (это действительно разрыв).
        let dx = pb[0] - pa[0];
        let dy = pb[1] - pa[1];
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let mut in_gap = 0u32;
        for q in &slice {
            let t = ((q[0] - pa[0]) * dx + (q[1] - pa[1]) * dy) / (len * len);
            if t > 0.15 && t < 0.85 {
                let px = pa[0] + dx * t;
                let py = pa[1] + dy * t;
                if ((q[0] - px).powi(2) + (q[1] - py).powi(2)).sqrt() < 0.18 {
                    in_gap += 1;
                }
            }
        }
        if in_gap > 8 { continue; } // это не проём, а шум/аналогичная стена

        // Вертикальный столбец в проёме от пола до потолка.
        let mut low_hits = 0u32;
        let mut high_hits = 0u32;
        for q in pts {
            let t = ((q[0] - pa[0]) * dx + (q[1] - pa[1]) * dy) / (len * len);
            if t > 0.12 && t < 0.88 {
                let px = pa[0] + dx * t;
                let py = pa[1] + dy * t;
                if ((q[0] - px).powi(2) + (q[1] - py).powi(2)).sqrt() < 0.20 {
                    let rel = q[2] - floor_z;
                    if rel >= 0.05 && rel <= 0.45 { low_hits += 1; }
                    if rel >= 1.8 && rel <= 2.3 { high_hits += 1; }
                }
            }
        }
        if low_hits <= 4 && high_hits >= 2 {
            doors += 1;
            push_line_ext(&mut lines, pa, pb, wall_z, COL_DOOR);
            // линия полотна двери (перпендикулярно проёму от края)
            let leaf = [pa[0] - dy / len * (len * 0.5), pa[1] + dx / len * (len * 0.5)];
            push_line_ext(&mut lines, pa, leaf, wall_z, COL_DOOR);
            used_openings.push((pa, pb));
        } else if low_hits >= 6 && high_hits >= 2 {
            windows += 1;
            push_line_ext(&mut lines, pa, pb, wall_z, COL_WINDOW);
            let off = 0.06f32;
            let (nx, ny) = (-dy / len * off, dx / len * off);
            push_line_ext(&mut lines, [pa[0] + nx, pa[1] + ny], [pb[0] + nx, pb[1] + ny], wall_z, COL_WINDOW);
            push_line_ext(&mut lines, [pa[0] - nx, pa[1] - ny], [pb[0] - nx, pb[1] - ny], wall_z, COL_WINDOW);
            used_openings.push((pa, pb));
        }
    }

    IndoorResult { lines, walls, windows, doors }
}

fn push_line_ext(lines: &mut Vec<CadLine>, a: [f32; 2], b: [f32; 2], z: f32, color: [f32; 3]) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    if dx * dx + dy * dy < 1e-8 { return; }
    push_seg(lines, a, b, z, color);
}

pub fn run_indoor_detection(app: &mut crate::app::App) -> String {
    let idx = app.active;
    if idx >= app.clouds.len() || app.clouds[idx].points.is_empty() {
        let msg = "Нет активного облака для построения плана помещения".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg.clone());
        return msg;
    }
    let pts: Vec<[f32; 3]> = app.clouds[idx].points.iter().map(|p| p.position).collect();
    let params = app.auto_plan.indoor.clone();
    let res = detect_indoor(&pts, &params);
    app.auto_plan.layers.walls.count = res.walls;
    app.auto_plan.layers.fences.count = 0;
    app.auto_plan.layers.stairs.count = 0;
    app.auto_plan.layers.windows.count = res.windows;
    app.auto_plan.layers.doors.count = res.doors;
    super::set_plan_lines(app, idx, res.lines);
    let msg = format!(
        "Помещение: найдено стен {}, окон {}, дверей {}",
        res.walls, res.windows, res.doors
    );
    app.auto_plan.report(msg.clone());
    app.say(msg.clone());
    msg
}

pub fn apply_request(app: &mut crate::app::App) {
    if app.auto_plan.request_indoor {
        app.auto_plan.request_indoor = false;
        run_indoor_detection(app);
    }
}
