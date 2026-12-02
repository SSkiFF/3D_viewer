use crate::data::wall::WallPolyline;
use crate::tools::slice::SlicePoint;
use anyhow::Result;
use std::path::Path;
use dxf::Drawing;
use dxf::entities::*;

pub fn export_walls_to_dxf(walls: &[WallPolyline], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    for wall in walls {
        let mut pline = LwPolyline::default();
        pline.vertices.push(dxf::LwPolylineVertex { x: wall.start.x as f64, y: wall.start.y as f64, ..Default::default() });
        pline.vertices.push(dxf::LwPolylineVertex { x: wall.end.x as f64, y: wall.end.y as f64, ..Default::default() });
        let mut text = Text::default();
        text.value = format!("L={:.2} Z={:.2}", wall.length(), wall.avg_z);
        text.location = dxf::Point::new((wall.start.x + wall.end.x) as f64 / 2.0, (wall.start.y + wall.end.y) as f64 / 2.0, wall.avg_z as f64);
        text.text_height = 0.2;
        drawing.add_entity(Entity::new(EntityType::LwPolyline(pline)));
        drawing.add_entity(Entity::new(EntityType::Text(text)));
    }
    drawing.save_file(path)?;
    Ok(())
}

/// Экспорт профиля сечения в DXF: горизонталь = t, вертикаль = z
pub fn export_section_to_dxf(points: &[SlicePoint], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    let mut pline = LwPolyline::default();
    for p in points {
        pline.vertices.push(dxf::LwPolylineVertex { x: p.t as f64, y: p.z as f64, ..Default::default() });
        if pline.vertices.len() >= 50_000 { break; }
    }
    drawing.add_entity(Entity::new(EntityType::LwPolyline(pline)));
    drawing.save_file(path)?;
    Ok(())
}