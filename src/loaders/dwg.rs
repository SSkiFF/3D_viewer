use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use acadrust::DwgReader;

fn push(pts: &mut Vec<Point>, x: f64, y: f64, z: f64) {
    pts.push(Point { position: [x as f32, y as f32, z as f32], color: [1.0, 1.0, 0.0], intensity: 0.0 });
}
fn seg(pts: &mut Vec<Point>, a: (f64, f64, f64), b: (f64, f64, f64)) {
    let n = 50;
    for k in 0..=n {
        let t = k as f64 / n as f64;
        push(pts, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
    }
}

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut pts: Vec<Point> = Vec::new();
    for e in doc.entities() {
        match e {
            acadrust::EntityType::Line(l) => {
                seg(&mut pts, (l.start.x, l.start.y, l.start.z), (l.end.x, l.end.y, l.end.z));
            }
            acadrust::EntityType::LwPolyline(p) => {
                let z = p.elevation;
                let vs: Vec<(f64, f64)> = p.vertices.iter().map(|v| (v.location.x, v.location.y)).collect();
                let m = vs.len();
                for i in 0..m.saturating_sub(1) { seg(&mut pts, (vs[i].0, vs[i].1, z), (vs[i + 1].0, vs[i + 1].1, z)); }
                if p.is_closed && m >= 2 { seg(&mut pts, (vs[m - 1].0, vs[m - 1].1, z), (vs[0].0, vs[0].1, z)); }
            }
            acadrust::EntityType::Polyline2D(p) => {
                let vs: Vec<(f64, f64, f64)> = p.vertices.iter().map(|v| (v.location.x, v.location.y, v.location.z)).collect();
                let m = vs.len();
                for i in 0..m.saturating_sub(1) { seg(&mut pts, vs[i], vs[i + 1]); }
                if p.is_closed() && m >= 2 { seg(&mut pts, vs[m - 1], vs[0]); }
            }
            acadrust::EntityType::Polyline(p) => {
                let vs: Vec<(f64, f64, f64)> = p.vertices.iter().map(|v| (v.location.x, v.location.y, v.location.z)).collect();
                let m = vs.len();
                for i in 0..m.saturating_sub(1) { seg(&mut pts, vs[i], vs[i + 1]); }
                if p.is_closed() && m >= 2 { seg(&mut pts, vs[m - 1], vs[0]); }
            }
            acadrust::EntityType::Circle(c) => {
                let n = 64;
                for k in 0..n {
                    let a = k as f64 / n as f64 * std::f64::consts::TAU;
                    push(&mut pts, c.center.x + a.cos() * c.radius, c.center.y + a.sin() * c.radius, c.center.z);
                }
            }
            acadrust::EntityType::Arc(a) => {
                let mut sweep = a.end_angle - a.start_angle;
                if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
                let n = 48;
                for k in 0..=n {
                    let ang = a.start_angle + sweep * (k as f64 / n as f64);
                    push(&mut pts, a.center.x + ang.cos() * a.radius, a.center.y + ang.sin() * a.radius, a.center.z);
                }
            }
            _ => {}
        }
    }
    cloud.points = pts;
    cloud.recalc_bounds();
    Ok(cloud)
}
