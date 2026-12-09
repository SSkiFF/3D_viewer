use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;
use acadrust::DwgReader;

fn acad_color(entity: &acadrust::entities::EntityCommon, doc: &acadrust::CadDocument) -> [f32; 3] {
    match &entity.color {
        acadrust::types::Color::TrueColor(rgb) => {
            let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
            let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
            let b = (rgb & 0xFF) as f32 / 255.0;
            [r, g, b]
        }
        acadrust::types::Color::ByLayer => {
            if let Some(layer) = doc.layers.get(&entity.layer) {
                if let acadrust::types::Color::TrueColor(rgb) = &layer.color {
                    let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
                    let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
                    let b = (rgb & 0xFF) as f32 / 255.0;
                    return [r, g, b];
                }
            }
            [1.0, 1.0, 0.0]
        }
        _ => [1.0, 1.0, 0.0],
    }
}

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut lines = Vec::new();
    for e in doc.entities() {
        let color = acad_color(e.common(), &doc);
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
            _ => {}
        }
    }
    cloud.lines = lines;
    cloud.recalc_bounds();
    Ok(cloud)
}
