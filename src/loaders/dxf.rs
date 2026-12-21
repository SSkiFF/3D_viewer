use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;

struct RawLine {
    start: [f64; 3],
    end: [f64; 3],
    color: [f32; 3],
}

fn push_line(lines: &mut Vec<RawLine>, a: [f64; 3], b: [f64; 3], color: [f32; 3]) {
    if a.iter().chain(b.iter()).all(|v| v.is_finite()) {
        lines.push(RawLine { start: a, end: b, color });
    }
}

pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let drawing = dxf::Drawing::load_file(path)?;
    let mut raw = Vec::new();
    let color = [1.0, 1.0, 0.0];
    for entity in drawing.entities() {
        match &entity.specific {
            dxf::entities::EntityType::Line(l) => {
                push_line(&mut raw,
                    [l.p1.x, l.p1.y, l.p1.z],
                    [l.p2.x, l.p2.y, l.p2.z], color);
            }
            dxf::entities::EntityType::LwPolyline(p) => {
                let elev = 0.0;
                let verts: Vec<[f64; 3]> = p.vertices.iter().map(|v| [v.x, v.y, elev]).collect();
                for w in verts.windows(2) { push_line(&mut raw, w[0], w[1], color); }
                if p.is_closed() && verts.len() >= 2 {
                    push_line(&mut raw, verts[verts.len() - 1], verts[0], color);
                }
            }
            dxf::entities::EntityType::Polyline(p) => {
                let verts: Vec<[f64; 3]> = p.vertices().map(|v| [v.location.x, v.location.y, v.location.z]).collect();
                for w in verts.windows(2) { push_line(&mut raw, w[0], w[1], color); }
                if p.is_closed() && verts.len() >= 2 {
                    push_line(&mut raw, verts[verts.len() - 1], verts[0], color);
                }
            }
            dxf::entities::EntityType::Circle(c) => {
                let n = 64;
                for k in 0..n {
                    let a1 = k as f64 / n as f64 * std::f64::consts::TAU;
                    let a2 = (k + 1) as f64 / n as f64 * std::f64::consts::TAU;
                    push_line(&mut raw,
                        [c.center.x + a1.cos() * c.radius, c.center.y + a1.sin() * c.radius, c.center.z],
                        [c.center.x + a2.cos() * c.radius, c.center.y + a2.sin() * c.radius, c.center.z],
                        color);
                }
            }
            dxf::entities::EntityType::Arc(a) => {
                let start_rad = a.start_angle.to_radians();
                let end_rad = a.end_angle.to_radians();
                let mut sweep = end_rad - start_rad;
                if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
                let n = 48;
                for k in 0..n {
                    let ang1 = start_rad + sweep * (k as f64 / n as f64);
                    let ang2 = start_rad + sweep * ((k + 1) as f64 / n as f64);
                    push_line(&mut raw,
                        [a.center.x + ang1.cos() * a.radius, a.center.y + ang1.sin() * a.radius, a.center.z],
                        [a.center.x + ang2.cos() * a.radius, a.center.y + ang2.sin() * a.radius, a.center.z],
                        color);
                }
            }
            _ => {}
        }
    }

    let median = |v: &mut Vec<f64>| -> f64 {
        if v.is_empty() { return 0.0; }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[v.len() / 2]
    };
    let georef = raw.iter().any(|l| {
        l.start[0].abs() > 1000.0 || l.start[1].abs() > 1000.0 || l.end[0].abs() > 1000.0 || l.end[1].abs() > 1000.0
    });
    // Медианный фильтр пространственных выбросов по всем вершинам чертежа.
    let mut xs: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    let mut ys: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    let mut zs: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    for l in &raw {
        for p in [l.start, l.end] {
            if georef && p[0].abs() < 10.0 && p[1].abs() < 10.0 { continue; }
            xs.push(p[0]);
            ys.push(p[1]);
            zs.push(p[2]);
        }
    }
    let (mx, my, mz) = (median(&mut xs), median(&mut ys), median(&mut zs));
    raw.retain(|l| {
        let good = |p: [f64; 3]| {
            if georef && p[0].abs() < 10.0 && p[1].abs() < 10.0 { return false; }
            (p[0] - mx).abs() <= 20_000.0 && (p[1] - my).abs() <= 20_000.0 && (p[2] - mz).abs() <= 2_000.0
        };
        good(l.start) && good(l.end)
    });
    let robust_center = Some((mx, my));
    let has_real_z = raw.iter().any(|l| l.start[2].abs() > 1e-4 || l.end[2].abs() > 1e-4);
    let mut flat_z_to_cloud = false;
    if has_real_z {
        let min_real_z = raw.iter().flat_map(|l| [l.start[2], l.end[2]]).filter(|z| z.abs() > 1e-4)
            .fold(f64::MAX, f64::min);
        if min_real_z.is_finite() {
            for l in &mut raw {
                if l.start[2].abs() < 1e-4 { l.start[2] = min_real_z; }
                if l.end[2].abs() < 1e-4 { l.end[2] = min_real_z; }
            }
        }
    } else if !raw.is_empty() {
        flat_z_to_cloud = true;
    }
    let mut origin = [0.0; 3];
    if !raw.is_empty() {
        let mut mn = [f64::MAX; 3];
        let mut mx = [f64::MIN; 3];
        for l in &raw {
            for k in 0..3 {
                mn[k] = mn[k].min(l.start[k]).min(l.end[k]);
                mx[k] = mx[k].max(l.start[k]).max(l.end[k]);
            }
        }
        let (ox, oy) = robust_center.unwrap_or(((mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5));
        origin = [ox, oy, (mn[2] + mx[2]) * 0.5];
    }
    cloud.cad_auto_z = flat_z_to_cloud;
    cloud.is_cad = true;
    cloud.origin = origin;
    cloud.lines = raw.into_iter().map(|l| CadLine {
        start: [(l.start[0] - origin[0]) as f32, (l.start[1] - origin[1]) as f32, (l.start[2] - origin[2]) as f32],
        end: [(l.end[0] - origin[0]) as f32, (l.end[1] - origin[1]) as f32, (l.end[2] - origin[2]) as f32],
        color: l.color,
    }).collect();
    cloud.recalc_bounds();
    Ok(cloud)
}
