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

/// Экспорт набора CAD-линий (с учётом локальных координат) в DXF.
pub fn export_lines_to_dxf(lines: &[crate::data::point_cloud::CadLine], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    for l in lines {
        let mut line = Line::default();
        line.p1 = dxf::Point::new(l.start[0] as f64, l.start[1] as f64, l.start[2] as f64);
        line.p2 = dxf::Point::new(l.end[0] as f64, l.end[1] as f64, l.end[2] as f64);
        drawing.add_entity(Entity::new(EntityType::Line(line)));
    }
    drawing.save_file(path)?;
    Ok(())
}

/// Экспорт профиля сечения в DXF (R2000).
/// Точки среза — настоящие POINT (dxf::entities::ModelPoint), PDMODE=32 (кружок).
/// Измерения — LINE между отмеченными точками.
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
    drawing.header.version = dxf::enums::AcadVersion::R2000;
    // Чтобы POINT отображались кружками в AutoCAD
    drawing.header.point_display_mode = 32;

    // Точки среза как объекты POINT
    let stride = (points.len() / 50_000).max(1);
    let mut n_pts = 0usize;
    for p in points.iter().step_by(stride) {
        let mp = dxf::entities::ModelPoint::new(dxf::Point::new(p.t as f64, p.z as f64, 0.0));
        drawing.add_entity(Entity::new(EntityType::ModelPoint(mp)));
        n_pts += 1;
        if n_pts >= 50_000 { break; }
    }

    // Линии измерений
    for (a, b) in measures {
        let mut l = Line::default();
        l.p1 = dxf::Point::new(a[0] as f64, a[1] as f64, 0.0);
        l.p2 = dxf::Point::new(b[0] as f64, b[1] as f64, 0.0);
        drawing.add_entity(Entity::new(EntityType::Line(l)));
    }

    drawing.save_file(path)?;
    Ok(())
}