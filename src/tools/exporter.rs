use crate::data::wall::WallPolyline;
use anyhow::Result;
use std::path::Path;
use dxf::Drawing;
use dxf::entities::*;

/// Сохраняет найденные стены в DXF файл
pub fn export_walls_to_dxf(walls: &[WallPolyline], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    
    for wall in walls {
        // Создаем полилинию (LWPOLYLINE) для стены
        let mut pline = LwPolyline::default();
        
        // В dxf 0.6 вершины добавляются через конструктор new(x, y)
        pline.vertices.push(dxf::LwPolylineVertex::new(wall.start.x as f64, wall.start.y as f64));
        pline.vertices.push(dxf::LwPolylineVertex::new(wall.end.x as f64, wall.end.y as f64));
        
        // Устанавливаем высоту (Z) как константу для всей полилинии
        pline.elevation = wall.avg_z as f64;
        
        // Добавляем текстовую метку с длиной и отметкой
        let mut text = Text::default();
        text.value = format!("L={:.2}m Z={:.3}m", wall.length(), wall.avg_z);
        
        // Вычисляем середину стены для размещения текста
        let mid_x = (wall.start.x + wall.end.x) / 2.0;
        let mid_y = (wall.start.y + wall.end.y) / 2.0;
        
        text.middle_point = dxf::Point::new(mid_x as f64, mid_y as f64, wall.avg_z as f64 + 0.5);
        text.height = 0.2; // Размер текста
        
        drawing.add_entity(EntityType::LwPolyline(Box::new(pline)));
        drawing.add_entity(EntityType::Text(Box::new(text)));
    }

    drawing.save_file(path)?;
    Ok(())
}