use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;
use acadrust::DwgReader;

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("DWG open: {e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("DWG read: {e:?}"))?;
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0usize;
    for e in doc.entities() {
        total += 1;
        let color = [1.0, 1.0, 0.0];
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match e {
                acadrust::EntityType::Line(l) => {
                    lines.push(CadLine {
                        start: [l.start.x as f32, l.start.y as f32, l.start.z as f32],
                        end: [l.end.x as f32, l.end.y as f32, l.end.z as f32],
                        color,
                    });
                }
                acadrust::EntityType::LwPolyline(p) => {
                    let verts: Vec<(f32, f32)> = p.vertices.iter().map(|v| (v.location.x as f32, v.location.y as f32)).collect();
                    for w in verts.windows(2) {
                        lines.push(CadLine { start: [w[0].0, w[0].1, 0.0], end: [w[1].0, w[1].1, 0.0], color });
                    }
                    if p.is_closed && verts.len() >= 2 {
                        let last = verts[verts.len() - 1];
                        let first = verts[0];
                        lines.push(CadLine { start: [last.0, last.1, 0.0], end: [first.0, first.1, 0.0], color });
                    }
                }
                acadrust::EntityType::Polyline2D(p) => {
                    let verts: Vec<(f32, f32, f32)> = p.vertices.iter().map(|v| (v.location.x as f32, v.location.y as f32, v.location.z as f32)).collect();
                    for w in verts.windows(2) {
                        lines.push(CadLine { start: [w[0].0, w[0].1, w[0].2], end: [w[1].0, w[1].1, w[1].2], color });
                    }
                    if p.is_closed() && verts.len() >= 2 {
                        let last = verts[verts.len() - 1];
                        let first = verts[0];
                        lines.push(CadLine { start: [last.0, last.1, last.2], end: [first.0, first.1, first.2], color });
                    }
                }
                acadrust::EntityType::Polyline(p) => {
                    let verts: Vec<(f32, f32, f32)> = p.vertices.iter().map(|v| (v.location.x as f32, v.location.y as f32, v.location.z as f32)).collect();
                    for w in verts.windows(2) {
                        lines.push(CadLine { start: [w[0].0, w[0].1, w[0].2], end: [w[1].0, w[1].1, w[1].2], color });
                    }
                    if p.is_closed() && verts.len() >= 2 {
                        let last = verts[verts.len() - 1];
                        let first = verts[0];
                        lines.push(CadLine { start: [last.0, last.1, last.2], end: [first.0, first.1, first.2], color });
                    }
                }
                acadrust::EntityType::Circle(c) => {
                    let n = 64;
                    for k in 0..n {
                        let a1 = k as f64 / n as f64 * std::f64::consts::TAU;
                        let a2 = (k + 1) as f64 / n as f64 * std::f64::consts::TAU;
                        let x1 = c.center.x + a1.cos() * c.radius;
                        let y1 = c.center.y + a1.sin() * c.radius;
                        let z1 = c.center.z;
                        let x2 = c.center.x + a2.cos() * c.radius;
                        let y2 = c.center.y + a2.sin() * c.radius;
                        lines.push(CadLine { start: [x1 as f32, y1 as f32, z1 as f32], end: [x2 as f32, y2 as f32, z1 as f32], color });
                    }
                }
                acadrust::EntityType::Arc(a) => {
                    let mut sweep = a.end_angle - a.start_angle;
                    if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
                    let n = 48;
                    for k in 0..n {
                        let ang1 = a.start_angle + sweep * (k as f64 / n as f64);
                        let ang2 = a.start_angle + sweep * ((k + 1) as f64 / n as f64);
                        let x1 = a.center.x + ang1.cos() * a.radius;
                        let y1 = a.center.y + ang1.sin() * a.radius;
                        let z1 = a.center.z;
                        let x2 = a.center.x + ang2.cos() * a.radius;
                        let y2 = a.center.y + ang2.sin() * a.radius;
                        lines.push(CadLine { start: [x1 as f32, y1 as f32, z1 as f32], end: [x2 as f32, y2 as f32, z1 as f32], color });
                    }
                }
                acadrust::EntityType::Point(pt) => {
                    let r = 0.05f32;
                    let x = pt.location.x as f32;
                    let y = pt.location.y as f32;
                    let z = pt.location.z as f32;
                    lines.push(CadLine { start: [x - r, y, z], end: [x + r, y, z], color });
                    lines.push(CadLine { start: [x, y - r, z], end: [x, y + r, z], color });
                }
                acadrust::EntityType::Spline(s) => {
                    let pts: Vec<[f32; 3]> = s.control_points.iter()
                        .map(|v| [v.x as f32, v.y as f32, v.z as f32])
                        .collect();
                    let n = pts.len().max(2) * 8;
                    for k in 0..n.saturating_sub(1) {
                        let t1 = k as f32 / n as f32;
                        let t2 = (k + 1) as f32 / n as f32;
                        let p1 = spline_eval_arr(&pts, t1);
                        let p2 = spline_eval_arr(&pts, t2);
                        lines.push(CadLine { start: p1, end: p2, color });
                    }
                }
                acadrust::EntityType::Ellipse(el) => {
                    let n = 64;
                    let maj = (el.major_axis.x * el.major_axis.x + el.major_axis.y * el.major_axis.y).sqrt() as f32;
                    let ratio = el.minor_axis_ratio as f32;
                    let ang = el.major_axis.y.atan2(el.major_axis.x) as f32;
                    let (cs, sn) = (ang.cos(), ang.sin());
                    let cx = el.center.x as f32;
                    let cy = el.center.y as f32;
                    let cz = el.center.z as f32;
                    for k in 0..n {
                        let a1 = k as f32 / n as f32 * std::f32::consts::TAU;
                        let a2 = (k + 1) as f32 / n as f32 * std::f32::consts::TAU;
                        let x1 = cx + cs * maj * a1.cos() - sn * maj * ratio * a1.sin();
                        let y1 = cy + sn * maj * a1.cos() + cs * maj * ratio * a1.sin();
                        let x2 = cx + cs * maj * a2.cos() - sn * maj * ratio * a2.sin();
                        let y2 = cy + sn * maj * a2.cos() + cs * maj * ratio * a2.sin();
                        lines.push(CadLine { start: [x1, y1, cz], end: [x2, y2, cz], color });
                    }
                }
                acadrust::EntityType::Face3D(f) => {
                    let corners = [
                        [f.first_corner.x as f32, f.first_corner.y as f32, f.first_corner.z as f32],
                        [f.second_corner.x as f32, f.second_corner.y as f32, f.second_corner.z as f32],
                        [f.third_corner.x as f32, f.third_corner.y as f32, f.third_corner.z as f32],
                        [f.fourth_corner.x as f32, f.fourth_corner.y as f32, f.fourth_corner.z as f32],
                    ];
                    for i in 0..4 {
                        let j = (i + 1) % 4;
                        lines.push(CadLine { start: corners[i], end: corners[j], color });
                    }
                }
                _ => { skipped += 1; }
            }
        }));
        if res.is_err() { skipped += 1; }
    }
    // 1) убираем только NaN/inf (никаких порогов по модулю!)
    lines.retain(|l| {
        l.start.iter().all(|&c| c.is_finite()) && l.end.iter().all(|&c| c.is_finite())
    });
    // 2) нормализация: сдвигаем координаты к центру, глобальный центр в origin
    if !lines.is_empty() {
        let mut mn = [f32::MAX; 3];
        let mut mx = [f32::MIN; 3];
        for l in &lines {
            for k in 0..3 {
                mn[k] = mn[k].min(l.start[k]).min(l.end[k]);
                mx[k] = mx[k].max(l.start[k]).max(l.end[k]);
            }
        }
        let cx = (mn[0] + mx[0]) * 0.5;
        let cy = (mn[1] + mx[1]) * 0.5;
        let cz = (mn[2] + mx[2]) * 0.5;
        for l in lines.iter_mut() {
            l.start = [l.start[0] - cx, l.start[1] - cy, l.start[2] - cz];
            l.end = [l.end[0] - cx, l.end[1] - cy, l.end[2] - cz];
        }
        cloud.origin = [cx as f64, cy as f64, cz as f64];
    }
    log::info!("DWG loaded: {} lines from {} entities ({} skipped)", lines.len(), total, skipped);
    cloud.lines = lines;
    cloud.recalc_bounds();
	log::info!("DWG loaded: {} lines from {} entities ({} skipped), origin: {:?}", 
    lines.len(), total, skipped, cloud.origin);
    Ok(cloud)
}

fn spline_eval_arr(ctrl: &[[f32; 3]], t: f32) -> [f32; 3] {
    if ctrl.is_empty() { return [0.0, 0.0, 0.0]; }
    if ctrl.len() == 1 { return ctrl[0]; }
    let n = ctrl.len() - 1;
    let tf = t * n as f32;
    let i = (tf.floor() as usize).min(n);
    let j = (i + 1).min(n);
    let frac = tf - i as f32;
    let a = ctrl[i];
    let b = ctrl[j];
    [
        a[0] + (b[0] - a[0]) * frac,
        a[1] + (b[1] - a[1]) * frac,
        a[2] + (b[2] - a[2]) * frac,
    ]
}