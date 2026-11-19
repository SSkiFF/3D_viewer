use std::fs::File;
use std::io::{Read, BufRead, BufReader};
use std::path::Path;
use anyhow::Result;

/// Поддерживаемые форматы
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointCloudFormat {
    Las,
    Laz,
    E57,
    Txt,
    Dxf,
    Dwg,
    Unknown,
}

/// Определяет формат файла по расширению И магическим байтам заголовка
pub fn detect_format(path: &Path) -> Result<PointCloudFormat> {
    let ext = path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // Сначала быстрая проверка по расширению
    match ext.as_str() {
        "las" => return Ok(PointCloudFormat::Las),
        "laz" => return Ok(PointCloudFormat::Laz),
        "e57" => return Ok(PointCloudFormat::E57),
        "dxf" => return Ok(PointCloudFormat::Dxf),
        "dwg" => return Ok(PointCloudFormat::Dwg),
        _ => {}
    }

    // Для .txt и неизвестных расширений — анализ заголовка
    let mut file = File::open(path)?;
    let mut header = [0u8; 64];
    let n = file.read(&mut header)?;
    let header = &header[..n];

    // LAS: магическая строка "LASF" в начале
    if header.len() >= 4 && &header[0..4] == b"LASF" {
        return Ok(PointCloudFormat::Las);
    }

    // LAZ: начинается с "LASF" но имеет специфичный signature в точке 60
    // (упрощённо — если LASF и расширение laz, но мы уже обработали laz выше)

    // E57: ASTM E57 3D Imaging — начинается с сигнатуры в первых байтах
    // Реальный E57 — это XML + бинарные сегменты, начинается с определённых байт
    // Проверим по первым 15 байтам сигнатуры ASTME57
    if header.len() >= 15 {
        let _e57_sig: [u8; 15] = [
            0x70, 0x43, 0x7A, 0x00, 0x6F, 0x47, 0x5A, 0x00,
            0x6E, 0x49, 0x4A, 0x00, 0x63, 0x45, 0x53,
        ];
        // Упрощённо: ищем подстроку "ASTM" или характерные байты
        if header.windows(4).any(|w| w == b"ASTM") {
            return Ok(PointCloudFormat::E57);
        }
    }

    // DWG: магические байты "AC10" в начале
    if header.len() >= 6 && &header[0..4] == b"AC10" {
        return Ok(PointCloudFormat::Dwg);
    }

    // DXF: начинается с "  0\n" или "0\n" (код группы 0)
    if header.starts_with(b"  0\n") || header.starts_with(b"0\n") || header.starts_with(b"  0\r\n") {
        return Ok(PointCloudFormat::Dxf);
    }

    // TXT: пробуем прочитать первую строку и определить разделитель
    drop(file);
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    if let Some(first_line) = reader.lines().next() {
        let line = first_line?;
        if is_likely_point_line(&line) {
            return Ok(PointCloudFormat::Txt);
        }
    }

    Ok(PointCloudFormat::Unknown)
}

/// Проверяет, похожа ли строка на строку с точкой (несколько чисел через пробел/запятую/таб)
fn is_likely_point_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
        return false;
    }
    // Разделители: пробел, табуляция, запятая, точка с запятой
    let parts: Vec<&str> = trimmed.split(|c| c == ' ' || c == '\t' || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
        .collect();
    // Должно быть хотя бы 3 числа (X Y Z)
    if parts.len() < 3 {
        return false;
    }
    parts.iter().take(3).all(|p| p.parse::<f64>().is_ok())
}

/// Определяет разделитель и порядок полей в TXT-файле
pub fn detect_txt_layout(path: &Path) -> Result<TxtLayout> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);

    let mut separator = ' ';
    let mut fields = vec!["X", "Y", "Z"]; // по умолчанию
    let mut header_found = false;

    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Определяем разделитель по первой непустой строке
        separator = if trimmed.contains('\t') {
            '\t'
        } else if trimmed.contains(';') {
            ';'
        } else if trimmed.contains(',') {
            ','
        } else {
            ' '
        };

        let parts: Vec<&str> = trimmed.split(separator).filter(|s| !s.is_empty()).collect();

        // Проверяем, является ли первая строка заголовком
        if parts.iter().any(|p| p.parse::<f64>().is_err()) {
            header_found = true;
            fields = parts.iter().map(|s| s.trim().to_uppercase()).collect::<Vec<String>>();
        }
        break;
    }

    Ok(TxtLayout {
        separator,
        fields,
        has_header: header_found,
    })
}

#[derive(Debug, Clone)]
pub struct TxtLayout {
    pub separator: char,
    pub fields: Vec<String>,
    pub has_header: bool,
}

impl TxtLayout {
    /// Находит индекс поля X (по умолчанию 0)
    pub fn x_index(&self) -> usize { self.find_field(&["X", "EAST", "E", "LONGITUDE"]).unwrap_or(0) }
    pub fn y_index(&self) -> usize { self.find_field(&["Y", "NORTH", "N", "LATITUDE"]).unwrap_or(1) }
    pub fn z_index(&self) -> usize { self.find_field(&["Z", "H", "HEIGHT", "ALT", "ELEVATION"]).unwrap_or(2) }
    pub fn intensity_index(&self) -> Option<usize> { self.find_field(&["INTENSITY", "I", "INT"]) }
    pub fn r_index(&self) -> Option<usize> { self.find_field(&["R", "RED"]) }
    pub fn g_index(&self) -> Option<usize> { self.find_field(&["G", "GREEN"]) }
    pub fn b_index(&self) -> Option<usize> { self.find_field(&["B", "BLUE"]) }

    fn find_field(&self, names: &[&str]) -> Option<usize> {
        self.fields.iter().position(|f| names.iter().any(|n| f == n))
    }
}