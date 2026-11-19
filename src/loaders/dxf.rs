use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;

pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let drawing = dxf::Drawing::load_file(path)?;
    
    let mut points = Vec::new();

    // 1. Ищем готовые облака точек (POINTCLOUD entity)
    for pc in drawing.point_clouds() {
        if let Some(data) = &pc.data {
            for p in &data.points {
                points.push(Point {
                    position: [p.x as f32, p.y as f32, p.z as f32],
                    color: [p.color.r as f32 / 255.0, p.color.g as f32 / 255.0, p.color.b as f32 / 255.0],
                    intensity: 0.0,
                });
            }
        }
    }

    // 2. Если облаков нет, пробуем взять вершины полилиний (для визуализации контуров стен)
    if points.is_empty() {
        for pline in drawing.polylines() {
            for vertex in &pline.vertices {
                points.push(Point {
                    position: [vertex.location.x as f32, vertex.location.y as f32, vertex.location.z as f32],
                    color: [1.0, 1.0, 0.0], // Желтый для контуров
                    intensity: 0.0,
                });
            }
        }
    }

    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}