use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;

pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let drawing = dxf::Drawing::load_file(path)?;
    
    let mut points = Vec::new();

    // entities() и vertices() — это методы
    for entity in drawing.entities() {
        match &entity.specific {
            dxf::entities::EntityType::Polyline(pline) => {
                for vertex in pline.vertices() {
                    points.push(Point {
                        position: [vertex.location.x as f32, vertex.location.y as f32, vertex.location.z as f32],
                        color: [1.0, 1.0, 0.0],
                        intensity: 0.0,
                    });
                }
            },
            _ => {}
        }
    }

    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}