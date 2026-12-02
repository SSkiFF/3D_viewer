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

/// Экспорт профиля сечения в DXF (R2000).
/// Точки среза — крестики из Line (видны в любом CAD).
/// Измерения — линии между отмеченными точками.
/// Горизонталь = t (расстояние вдоль линии), вертикаль = z (высота).
pub fn export_section_to_dxf(
    points: &[SlicePoint],
    measures: &[([f32; 2], [f32; 2])],
    path: &Path,
) -> Result<()> {
    if points.is_empty() && measures.is_empty() {
        return Err(anyhow::anyhow!("Сечение пустое — нечего экспортировать"));
    }
    let mut drawing = Drawing::new();
    // R2000: чтобы все сущности писались корректно
    drawing.header.version = dxf::enums::AcadVersion::AC1015;

    // Размер крестика относительно размаха профиля
    let mut t_min = f32::MAX; let mut t_max = f32::MIN;
    let mut z_min = f32::MAX; let mut z_max = f32::MIN;
    for p in points {
        t_min = t_min.min(p.t); t_max = t_max.max(p.t);
        z_min = z_min.min(p.z); z_max = z_max.max(p.z);
    }
    let span = ((t_max - t_min).max(z_max - z_min)).max(0.01);
    let cs = (span * 0.003).max(0.0005) as f64;

    // Точки среза: крестики (2 Line на точку), с ограничением количества
    let stride = (points.len() / 24_000).max(1);
    for p in points.iter().step_by(stride) {
        let x = p.t as f64; let y = p.z as f64;
        let mut l1 = Line::default();
        l1.start = dxf::Point::new(x - cs, y, 0.0);
        l1.end = dxf::Point::new(x + cs, y, 0.0);
        drawing.add_entity(Entity::new(EntityType::Line(l1)));

        let mut l2 = Line::default();
        l2.start = dxf::Point::new(x, y - cs, 0.0);
        l2.end = dxf::Point::new(x, y + cs, 0.0);
        drawing.add_entity(Entity::new(EntityType::Line(l2)));
    }

    // Линии измерений
    for (a, b) in measures {
        let mut l = Line::default();
        l.start = dxf::Point::new(a[0] as f64, a[1] as f64, 0.0);
        l.end = dxf::Point::new(b[0] as f64, b[1] as f64, 0.0);
        drawing.add_entity(Entity::new(EntityType::Line(l)));
    }

    drawing.save_file(path)?;
    Ok(())
}