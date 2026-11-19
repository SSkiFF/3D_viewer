use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use las::Read;

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = las::Reader::from_path(path)?;
    
    // Используем методы, как подсказал компилятор
    let header = reader.header();
    let scale = header.scale();       // Метод, а не поле
    let offset = header.offset();     // Метод, а не поле
    let count = header.number_of_points(); // Метод

    let mut points = Vec::with_capacity(count as usize);
    
    for point_result in reader.points() {
        let point = point_result?;
        let x = (point.x * scale.x + offset.x) as f32;
        let y = (point.y * scale.y + offset.y) as f32;
        let z = (point.z * scale.z + offset.z) as f32;

        let (r, g, b) = if let Some(color) = point.color {
            ((color.red as f32 / 65535.0), (color.green as f32 / 65535.0), (color.blue as f32 / 65535.0))
        } else {
            (0.8, 0.8, 0.8)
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