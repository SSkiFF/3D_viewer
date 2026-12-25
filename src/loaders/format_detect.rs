use std::fs::File;
use std::io::{Read, BufRead, BufReader};
use std::path::Path;
use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointCloudFormat {
    Las, Laz, E57, Txt, Dxf, Dwg, Kpt, /// Полигональный меш: STL / OBJ / PLY.
    Mesh, Unknown,
}

pub fn detect_format(path: &Path) -> Result<PointCloudFormat> {
    let ext = path.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "las" => return Ok(PointCloudFormat::Las),
        "laz" => return Ok(PointCloudFormat::Laz),
        "e57" => return Ok(PointCloudFormat::E57),
        "dxf" => return Ok(PointCloudFormat::Dxf),
        "dwg" => return Ok(PointCloudFormat::Dwg),
        // КПТ Росреестра: XML или ZIP с .xml/.sig
        "xml" | "zip" => return Ok(PointCloudFormat::Kpt),
        // Полигональные меши грузятся не в облако, а в «3D-модели (меши)».
        "stl" | "obj" | "ply" => return Ok(PointCloudFormat::Mesh),
        _ => {}
    }

    let mut file = File::open(path)?;
    let mut header = [0u8; 64];
    let n = file.read(&mut header)?;
    let header = &header[..n];

    if header.len() >= 4 && &header[0..4] == b"LASF" { return Ok(PointCloudFormat::Las); }
    if header.len() >= 6 && &header[0..4] == b"AC10" { return Ok(PointCloudFormat::Dwg); }
    if header.starts_with(b"  0\n") || header.starts_with(b"0\n") || header.starts_with(b"  0\r\n") { return Ok(PointCloudFormat::Dxf); }

    drop(file);
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    if let Some(first_line) = reader.lines().next() {
        let line = first_line?;
        if is_likely_point_line(&line) { return Ok(PointCloudFormat::Txt); }
    }

    Ok(PointCloudFormat::Unknown)
}

fn is_likely_point_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') { return false; }
    let parts: Vec<&str> = trimmed.split(|c| c == ' ' || c == '\t' || c == ',' || c == ';').filter(|s| !s.is_empty()).collect();
    if parts.len() < 3 { return false; }
    parts.iter().take(3).all(|p| p.parse::<f64>().is_ok())
}

pub fn detect_txt_layout(path: &Path) -> Result<TxtLayout> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut separator = ' ';
    let mut fields: Vec<String> = vec!["X".into(), "Y".into(), "Z".into()];
    let mut header_found = false;

    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }

        separator = if trimmed.contains('\t') { '\t' } else if trimmed.contains(';') { ';' } else if trimmed.contains(',') { ',' } else { ' ' };
        let parts: Vec<&str> = trimmed.split(separator).filter(|s| !s.is_empty()).collect();

        if parts.iter().any(|p| p.parse::<f64>().is_err()) {
            header_found = true;
            // ИСПРАВЛЕНО: явно собираем в Vec<String>
            fields = parts.iter().map(|s| s.trim().to_uppercase()).collect::<Vec<String>>();
        }
        break;
    }

    Ok(TxtLayout { separator, fields, has_header: header_found })
}

#[derive(Debug, Clone)]
pub struct TxtLayout {
    pub separator: char,
    pub fields: Vec<String>,
    pub has_header: bool,
}

impl TxtLayout {
    pub fn x_index(&self) -> usize { self.find_field(&["X", "EAST", "E"]).unwrap_or(0) }
    pub fn y_index(&self) -> usize { self.find_field(&["Y", "NORTH", "N"]).unwrap_or(1) }
    pub fn z_index(&self) -> usize { self.find_field(&["Z", "H", "HEIGHT", "ALT"]).unwrap_or(2) }
    pub fn r_index(&self) -> Option<usize> { self.find_field(&["R", "RED"]) }
    pub fn g_index(&self) -> Option<usize> { self.find_field(&["G", "GREEN"]) }
    pub fn b_index(&self) -> Option<usize> { self.find_field(&["B", "BLUE"]) }

    fn find_field(&self, names: &[&str]) -> Option<usize> {
        self.fields.iter().position(|f| names.iter().any(|n| f == n))
    }
}