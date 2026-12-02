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

pub fn export_section_to_dxf(points: &[SlicePoint], path: &Path) -> Result<()> {
    if points.is_empty() {
        return Err(anyhow::anyhow!("Нет точек для экспорта"));
    }
    let mut drawing = Drawing::new();

    // Создаём полилинию профиля (горизонталь = t, вертикаль = z)
    let mut pline = LwPolyline::default();
    for p in points.iter().take(50_000) {
        pline.vertices.push(dxf::LwPolylineVertex {
            x: p.t as f64,
            y: p.z as f64,
            ..Default::default()
        });
    }
    drawing.add_entity(Entity::new(EntityType::LwPolyline(pline)));

    // Добавляем текстовые метки начала и конца профиля
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        let mut t1 = Text::default();
        t1.value = format!("Начало: t={:.3} z={:.3}", first.t, first.z);
        t1.location = dxf::Point::new(first.t as f64, first.z as f64 + 0.5, 0.0);
        t1.text_height = 0.3;
        drawing.add_entity(Entity::new(EntityType::Text(t1)));

        let mut t2 = Text::default();
        t2.value = format!("Конец: t={:.3} z={:.3}", last.t, last.z);
        t2.location = dxf::Point::new(last.t as f64, last.z as f64 + 0.5, 0.0);
        t2.text_height = 0.3;
        drawing.add_entity(Entity::new(EntityType::Text(t2)));
    }

    drawing.save_file(path)?;
    Ok(())
}