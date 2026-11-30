use glam::Vec3;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Читает все LWPOLYLINE из DXF, возвращает список замкнутых полилиний (каждая — список 2D-точек).
pub fn read_lwpolylines(path: &Path) -> Result<Vec<Vec<(f32, f32)>>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut lines: Vec<String> = Vec::new();
    for line in reader.lines() {
        lines.push(line.map_err(|e| e.to_string())?);
    }

    let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let code = lines[i].trim();
        if code == "LWPOLYLINE" {
            i += 1;
            let mut verts: Vec<(f32, f32)> = Vec::new();
            let mut closed = false;
            let mut cur_x: Option<f32> = None;
            while i + 1 < lines.len() {
                let c = lines[i].trim();
                let v = lines[i + 1].trim();
                if c == "0" { break; }
                match c {
                    "10" => { cur_x = Some(v.parse::<f32>().unwrap_or(0.0)); }
                    "20" => {
                        let y = v.parse::<f32>().unwrap_or(0.0);
                        if let Some(x) = cur_x.take() { verts.push((x, y)); }
                    }
                    "70" => {
                        let flags: u32 = v.parse().unwrap_or(0);
                        if flags & 1 != 0 { closed = true; }
                    }
                    _ => {}
                }
                i += 2;
            }
            if closed && verts.len() >= 3 {
                polys.push(verts);
            }
        } else {
            i += 1;
        }
    }
    if polys.is_empty() {
        return Err("В DXF не найдено замкнутых LWPOLYLINE".to_string());
    }
    Ok(polys)
}

/// Точка внутри полилинии (ray casting, 2D)
pub fn point_in_polygon_2d(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 { return false; }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-9) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Расстояние от точки до отрезка (2D)
pub fn dist_to_segment_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax; let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-8 { return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt(); }
    let t = ((px - ax) * dx + (py - ay) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    let cx = ax + t * dx; let cy = ay + t * dy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}