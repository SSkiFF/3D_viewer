use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;

fn entity_color(entity: &dxf::entities::Entity, drawing: &dxf::Drawing) -> [f32; 3] {
    use dxf::entities::EntityColor;
    match &entity.common.color {
        EntityColor::TrueColor(rgb) => {
            let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
            let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
            let b = (rgb & 0xFF) as f32 / 255.0;
            [r, g, b]
        }
        EntityColor::ByLayer => {
            if let Some(layer) = drawing.layers.get(&entity.common.layer) {
                if let EntityColor::TrueColor(rgb) = &layer.color {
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

pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let drawing = dxf::Drawing::load_file(path)?;
    let mut lines = Vec::new();
    for entity in drawing.entities() {
        let color = entity_color(entity, &drawing);
        match &entity.specific {
            dxf::entities::EntityType::Line(l) => {
                lines.push(CadLine {
                    start: [l.start.x as f32, l.start.y as f32, l.start.z as f32],
                    end: [l.end.x as f32, l.end.y as f32, l.end.z as f32],
                    color,
                });
            }
            dxf::entities::EntityType::LwPolyline(p) => {
                let elev = p.elevation as f32;
                let verts: Vec<(f32, f32)> = p.vertices.iter().map(|v| (v.x as f32, v.y as f32)).collect();
                for w in verts.windows(2) {
                    lines.push(CadLine { start: [w[0].0, w[0].1, elev], end: [w[1].0, w[1].1, elev], color });
                }
                if p.is_closed() && verts.len() >= 2 {
                    let last = verts[verts.len() - 1];
                    let first = verts[0];
                    lines.push(CadLine { start: [last.0, last.1, elev], end: [first.0, first.1, elev], color });
                }
            }
            dxf::entities::EntityType::Polyline(p) => {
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
            dxf::entities::EntityType::Circle(c) => {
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
            dxf::entities::EntityType::Arc(a) => {
                let start_rad = a.start_angle.to_radians();
                let end_rad = a.end_angle.to_radians();
                let mut sweep = end_rad - start_rad;
                if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
                let n = 48;
                for k in 0..n {
                    let ang1 = start_rad + sweep * (k as f64 / n as f64);
                    let ang2 = start_rad + sweep * ((k + 1) as f64 / n as f64);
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
