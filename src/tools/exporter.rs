use crate::data::wall::WallPolyline;
use crate::tools::slice::SlicePoint;
use anyhow::Result;
use std::path::Path;
use dxf::Drawing;
use dxf::entities::*;

pub fn export_walls_to_dxf(walls: &[WallPolyline], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    for wall in walls {
        let mut pline = LwPolyline::default();
        pline.vertices.push(dxf::LwPolylineVertex { x: wall.start.x as f64, y: wall.start.y as f64, ..Default::default() });
        pline.vertices.push(dxf::LwPolylineVertex { x: wall.end.x as f64, y: wall.end.y as f64, ..Default::default() });
        let mut text = Text::default();
        text.value = format!("L={:.2} Z={:.2}", wall.length(), wall.avg_z);
        text.location = dxf::Point::new((wall.start.x + wall.end.x) as f64 / 2.0, (wall.start.y + wall.end.y) as f64 / 2.0, wall.avg_z as f64);
        text.text_height = 0.2;
        drawing.add_entity(Entity::new(EntityType::LwPolyline(pline)));
        drawing.add_entity(Entity::new(EntityType::Text(text)));
    }
    drawing.save_file(path)?;
    Ok(())
}

/// Экспорт набора CAD-линий (с учётом локальных координат) в DXF.
pub fn export_lines_to_dxf(lines: &[crate::data::point_cloud::CadLine], path: &Path) -> Result<()> {
    let mut drawing = Drawing::new();
    for l in lines {
        let mut line = Line::default();
        line.p1 = dxf::Point::new(l.start[0] as f64, l.start[1] as f64, l.start[2] as f64);
        line.p2 = dxf::Point::new(l.end[0] as f64, l.end[1] as f64, l.end[2] as f64);
        drawing.add_entity(Entity::new(EntityType::Line(line)));
    }
    drawing.save_file(path)?;
    Ok(())
}

/// Экспорт профиля сечения в DXF (R2000).
/// Точки среза — настоящие POINT (dxf::entities::ModelPoint), PDMODE=32 (кружок).
/// Измерения — LINE между отмеченными точками.
/// Горизонталь = t (расстояние вдоль линии), вертикаль = z (высота).
pub fn export_section_to_dxf(
    points: &[SlicePoint],
    measures: &[([f32; 2], [f32; 2])],
    path: &Path,
) -> Result<()> {
    if points.is_empty() && measures.is_empty() {
        return Err(anyhow::anyhow!("Сечение пустое — нечего экспортировать"));
    }
    let mut drawing = Drawing::new();
    drawing.header.version = dxf::enums::AcadVersion::R2000;
    // Чтобы POINT отображались кружками в AutoCAD
    drawing.header.point_display_mode = 32;

    // Точки среза как объекты POINT
    let stride = (points.len() / 50_000).max(1);
    let mut n_pts = 0usize;
    for p in points.iter().step_by(stride) {
        let mp = dxf::entities::ModelPoint::new(dxf::Point::new(p.t as f64, p.z as f64, 0.0));
        drawing.add_entity(Entity::new(EntityType::ModelPoint(mp)));
        n_pts += 1;
        if n_pts >= 50_000 { break; }
    }

    // Линии измерений
    for (a, b) in measures {
        let mut l = Line::default();
        l.p1 = dxf::Point::new(a[0] as f64, a[1] as f64, 0.0);
        l.p2 = dxf::Point::new(b[0] as f64, b[1] as f64, 0.0);
        drawing.add_entity(Entity::new(EntityType::Line(l)));
    }

    drawing.save_file(path)?;
    Ok(())
}

/// Ближайший стандартный цвет AutoCAD ACI (код 62) для RGB.
/// Никогда не возвращает 3 (зелёный) по умолчанию — белый/чёрный это 7.
pub fn rgb_to_aci(c: [f32; 3]) -> i32 {
    const PALETTE: [(i32, [f32; 3]); 9] = [
        (7, [1.0, 1.0, 1.0]),      // белый/чёрный
        (1, [1.0, 0.0, 0.0]),      // красный
        (2, [1.0, 1.0, 0.0]),      // жёлтый
        (3, [0.0, 1.0, 0.0]),      // зелёный
        (4, [0.0, 1.0, 1.0]),      // голубой
        (5, [0.0, 0.0, 1.0]),      // синий
        (6, [1.0, 0.0, 1.0]),      // пурпурный
        (8, [0.5, 0.5, 0.5]),      // тёмно-серый
        (9, [0.75, 0.75, 0.75]),   // светло-серый
    ];
    let mut best = 7i32;
    let mut best_d = f32::MAX;
    for (aci, p) in PALETTE.iter() {
        let d = (c[0] - p[0]).powi(2) + (c[1] - p[1]).powi(2) + (c[2] - p[2]).powi(2);
        if d < best_d { best_d = d; best = *aci; }
    }
    // Тёмный/почти чёрный -> 7 (белый/чёрный), не зелёный.
    let max_c = c[0].max(c[1]).max(c[2]);
    if max_c < 0.08 { return 7; }
    best
}

fn true_color_24(c: [f32; 3]) -> i32 {
    let r = (c[0].clamp(0.0, 1.0) * 255.0).round() as i32;
    let g = (c[1].clamp(0.0, 1.0) * 255.0).round() as i32;
    let b = (c[2].clamp(0.0, 1.0) * 255.0).round() as i32;
    (r << 16) | (g << 8) | b
}

/// Экспорт чертежа (линии + подписи + слои) в валидный ASCII DXF AC1021 (R2007) в UTF-8.
/// Координаты возвращают `global_offset` в f64 с точностью 6 знаков через точку.
/// Цвета: ACI (62) + TrueColor (420).
pub fn export_cad_to_dxf(
    lines: &[crate::data::point_cloud::CadLine],
    line_layers: &[u16],
    texts: &[crate::data::point_cloud::CadText],
    text_layers: &[u16],
    layers: &[crate::data::point_cloud::CadLayer],
    offset: [f64; 3],
    path: &Path,
) -> Result<()> {
    use std::io::Write;
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut layer_names: Vec<String> = layers.iter().map(|l| l.name.clone()).collect();
    if layer_names.is_empty() { layer_names.push("0".to_string()); }
    let layer_name = |idx: u16, names: &[String]| -> String {
        names.get(idx as usize).cloned().unwrap_or_else(|| "0".to_string())
    };
    // HEADER: AC1021 — AutoCAD 2007, строки в чистом UTF-8.
    writeln!(w, "0\nSECTION\n2\nHEADER")?;
    writeln!(w, "9\n$ACADVER\n1\nAC1021")?;
    writeln!(w, "9\n$DWGCODEPAGE\n3\nUTF-8")?;
    writeln!(w, "0\nENDSEC")?;
    // TABLES: LAYER с ACI (62) и TrueColor (420).
    writeln!(w, "0\nSECTION\n2\nTABLES")?;
    writeln!(w, "0\nTABLE\n2\nLAYER\n70\n{}", layer_names.len() + 1)?;
    writeln!(w, "0\nLAYER\n2\n0\n70\n0\n62\n7\n6\nCONTINUOUS")?;
    for (i, l) in layers.iter().enumerate() {
        let c = l.color;
        let aci = rgb_to_aci(c);
        let tc = true_color_24(c);
        writeln!(w, "0\nLAYER\n2\n{}\n70\n0\n62\n{}\n420\n{}\n6\nCONTINUOUS",
            layer_name(i as u16, &layer_names), aci, tc)?;
    }
    writeln!(w, "0\nENDTAB\n0\nENDSEC")?;
    // ENTITIES
    writeln!(w, "0\nSECTION\n2\nENTITIES")?;
    for (k, l) in lines.iter().enumerate() {
        let lay = layer_name(line_layers.get(k).copied().unwrap_or(0), &layer_names);
        let p1 = [l.start[0] as f64 + offset[0], l.start[1] as f64 + offset[1], l.start[2] as f64 + offset[2]];
        let p2 = [l.end[0] as f64 + offset[0], l.end[1] as f64 + offset[1], l.end[2] as f64 + offset[2]];
        let aci = rgb_to_aci(l.color);
        let tc = true_color_24(l.color);
        writeln!(w, "0\nLINE\n8\n{}\n62\n{}\n420\n{}\n10\n{:.6}\n20\n{:.6}\n30\n{:.6}\n11\n{:.6}\n21\n{:.6}\n31\n{:.6}",
            lay, aci, tc, p1[0], p1[1], p1[2], p2[0], p2[1], p2[2])?;
    }
    for (k, t) in texts.iter().enumerate() {
        let lay = layer_name(text_layers.get(k).copied().unwrap_or(0), &layer_names);
        let p = [t.position[0] as f64 + offset[0], t.position[1] as f64 + offset[1], t.position[2] as f64 + offset[2]];
        let val = t.value.replace('\r', " ").replace('\n', " ");
        let h = if t.height.is_finite() && t.height > 0.0 { t.height as f64 } else { 0.2 };
        let aci = rgb_to_aci(t.color);
        let tc = true_color_24(t.color);
        writeln!(w, "0\nTEXT\n8\n{}\n62\n{}\n420\n{}\n10\n{:.6}\n20\n{:.6}\n30\n{:.6}\n40\n{:.6}\n1\n{}",
            lay, aci, tc, p[0], p[1], p[2], h, val)?;
    }
    writeln!(w, "0\nENDSEC\n0\nEOF")?;
    w.flush()?;
    Ok(())
}
