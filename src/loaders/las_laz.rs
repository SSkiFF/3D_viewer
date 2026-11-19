use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use las::Read;

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = las::Reader::from_path(path)?;
    
    // Получаем количество точек для предварительного выделения памяти
    let count = reader.header().number_of_points();
    let mut points = Vec::with_capacity(count as usize);
    
    for point_result in reader.points() {
        let point = point_result?;
        
        // В las crate point.x, point.y, point.z уже являются f64 (применены scale и offset)
        let x = point.x as f32;
        let y = point.y as f32;
        let z = point.z as f32;

        // Обработка цвета (если он есть в формате LAS)
        let (r, g, b) = if let Some(color) = point.color {
            ((color.red as f32 / 65535.0), (color.green as f32 / 65535.0), (color.blue as f32 / 65535.0))
        } else {
            (0.8, 0.8, 0.8) // Серый по умолчанию
        };

        points.push(Point { 
            position: [x, y, z], 
            color: [r, g, b], 
            intensity: point.intensity as f32 / 65535.0 
        });
    }
    
    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}