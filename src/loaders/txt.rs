use crate::data::point_cloud::{Point, PointCloud};
use crate::loaders::format_detect;
use anyhow::Result;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

fn parse_line(parts: &[&str], layout: &format_detect::TxtLayout) -> Option<([f64; 3], [f32; 3])> {
    if parts.len() < 3 { return None; }
    let x = parts.get(layout.x_index())?.parse::<f64>().ok()?;
    let y = parts.get(layout.y_index())?.parse::<f64>().ok()?;
    let z = parts.get(layout.z_index())?.parse::<f64>().ok()?;
    let r = layout.r_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
    let g = layout.g_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
    let b = layout.b_index().and_then(|i| parts.get(i)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.8);
    Some(([x, y, z], [r, g, b]))
}

pub fn load_txt(path: &Path) -> Result<PointCloud> {
    load_txt_ctx(path, None)
}

pub fn load_txt_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let layout = format_detect::detect_txt_layout(path)?;

    // Первый проход: точный f64 bbox для общего якоря сцены
    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];
    let mut any = false;
    let est_lines = std::fs::metadata(path).map(|m| m.len() / 32).unwrap_or(1).max(1) as usize;
    {
        let reader = BufReader::new(File::open(path)?);
        let mut skip_header = layout.has_header;
        let mut n = 0usize;
        for line in reader.lines() {
            let line = line?;
            n += 1;
            if n % 4096 == 0 {
                if let Some(c) = &ctx {
                    let p = (n.min(est_lines) as f64 / est_lines as f64 * 50.0) as u8;
                    if c.tick(p) { anyhow::bail!("__CANCELLED__"); }
                }
            }
            if skip_header { skip_header = false; continue; }
            let parts: Vec<&str> = line.split(layout.separator).filter(|s| !s.is_empty()).collect();
            if let Some((p, _)) = parse_line(&parts, &layout) {
                for k in 0..3 {
                    if p[k] < mn[k] { mn[k] = p[k]; }
                    if p[k] > mx[k] { mx[k] = p[k]; }
                }
                any = true;
            }
        }
    }
    let origin = if any {
        [(mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5, (mn[2] + mx[2]) * 0.5]
    } else { [0.0; 3] };
    cloud.origin = origin;

    // Второй проход: локальные координаты f32 относительно точного f64 якоря
    let reader = BufReader::new(File::open(path)?);
    let mut points = Vec::new();
    let mut skip_header = layout.has_header;
    let mut n = 0usize;
    for line in reader.lines() {
        let line = line?;
        n += 1;
        if n % 4096 == 0 {
            if let Some(c) = &ctx {
                let p = 50 + (n.min(est_lines) as f64 / est_lines as f64 * 50.0) as u8;
                if c.tick(p.min(99)) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        if skip_header { skip_header = false; continue; }
        let parts: Vec<&str> = line.split(layout.separator).filter(|s| !s.is_empty()).collect();
        if let Some((p, color)) = parse_line(&parts, &layout) {
            points.push(Point {
                position: [
                    (p[0] - origin[0]) as f32,
                    (p[1] - origin[1]) as f32,
                    (p[2] - origin[2]) as f32,
                ],
                color,
                intensity: 0.0,
            });
        }
    }
    cloud.points = points;
    cloud.recalc_bounds();
    Ok(cloud)
}
