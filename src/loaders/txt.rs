use crate::data::point_cloud::{Point, PointCloud};
use crate::loaders::format_detect;
use anyhow::Result;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

pub fn load_txt(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let layout = format_detect::detect_txt_layout(path)?;
    
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut points = Vec::new();
    let mut skip_header = layout.has_header;

    for line in reader.lines() {
        let line = line?;
        if skip_header {
            skip_header = false;
            continue;
        }
        
        let parts: Vec<&str> = line.split(layout.separator).filter(|s| !s.is_empty()).collect();
        if parts.len() < 3 { continue; }

        if let (Ok(x), Ok(y), Ok(z)) = (
            parts[layout.x_index()].parse::<f32>(),
            parts[layout.y_index()].parse::<f32>(),
            parts[layout.z_index()].parse::<f32>()
        ) {
            let r = layout.r_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
            let g = layout.g_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
            let b = layout.b_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);

            points.push(Point { position: [x, y, z], color: [r, g, b], intensity: 0.0 });
        }
    }
    
    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}