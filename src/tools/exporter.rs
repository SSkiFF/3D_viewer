use crate::data::wall::WallPolyline;
use anyhow::Result;
use std::path::Path;
use dxf::entities::*;
use dxf::Drawing;

/// Сохраняет найденные стены в DXF файл
pub fn export_walls_to_dxf(walls: &[WallPolyline], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    
    for wall in walls {
        // Создаем полилинию (LWPOLYLINE) для стены
        let mut pline = LwPolyline::default();
        
        // Добавляем начальную точку
        pline.vertices.push(LwPolylineVertex {
            x: wall.start.x as f64,
            y: wall.start.y as f64,
            start_width: 0.0,
            end_width: 0.0,
            bulge: 0.0,
        });

        // Добавляем конечную точку
        pline.vertices.push(LwPolylineVertex {
            x: wall.end.x as f64,
            y: wall.end.y as f64,
            start_width: 0.0,
            end_width: 0.0,
            bulge: 0.0,
        });

        // Устанавливаем высоту (Z) как константу для всей полилинии
        pline.elevation = wall.avg_z as f64;
        
        // Добавляем текстовую метку с длиной и отметкой
        let mut text = Text::default();
        text.value = format!("L={:.2}m Z={:.3}m", wall.length(), wall.avg_z);
        text.middle_point = Point::new(
            (wall.start.x + wall.end.x) / 2.0,
            (wall.start.y + wall.end.y) / 2.0,
            wall.avg_z as f64 + 0.5 // Чуть выше линии
        );
        text.height = 0.2; // Размер текста
        
        drawing.add_entity(EntityType::LwPolyline(Box::new(pline)));
        drawing.add_entity(EntityType::Text(Box::new(text)));
    }

    drawing.save_file(path)?;
    Ok(())
}