use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;

pub fn load_e57(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    
    // Используем библиотеку e57 для чтения структуры
    let reader = e57::Reader::from_path(path)?;
    let mut points = Vec::new();

    // Проходим по всем блокам данных (Data3D) в файле
    for data_block in reader.data3d_iter() {
        if let Some(scan) = data_block.point_field()? {
            let x_vals = scan.x_data()?;
            let y_vals = scan.y_data()?;
            let z_vals = scan.z_data()?;
            
            // Опционально: цвет или интенсивность
            let r_vals = scan.red_data().ok();
            let g_vals = scan.green_data().ok();
            let b_vals = scan.blue_data().ok();

            let len = x_vals.len();
            for i in 0..len {
                let r = r_vals.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(0.5);
                let g = g_vals.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(0.5);
                let b = b_vals.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(0.5);

                points.push(Point {
                    position: [x_vals[i] as f32, y_vals[i] as f32, z_vals[i] as f32],
                    color: [r as f32 / 65535.0, g as f32 / 65535.0, b as f32 / 65535.0],
                    intensity: 0.0,
                });
            }
        }
    }

    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}