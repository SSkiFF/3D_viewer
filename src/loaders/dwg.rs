use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;
use acadrust::{CadDocument, Color, DwgReader, EntityType};

fn default_color() -> [f32; 3] {
    [1.0, 1.0, 0.0]
}

fn resolve_color(color: Color, layer: &str, doc: &CadDocument) -> Option<[f32; 3]> {
    let to_rgb = |c: Color| c.rgb().map(|(r, g, b)| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]);
    match color {
        Color::ByLayer => doc.layers.get(layer).and_then(|l| to_rgb(l.color)),
        Color::ByBlock | Color::None => None,
        other => to_rgb(other),
    }
}

fn ent_color(e: &EntityType, doc: &CadDocument) -> [f32; 3] {
    let c = e.common();
    resolve_color(c.color, &c.layer, doc).unwrap_or_else(default_color)
}

struct RawLine { start: [f64; 3], end: [f64; 3], color: [f32; 3] }

fn push_line(lines: &mut Vec<RawLine>, a: [f64; 3], b: [f64; 3], color: [f32; 3]) {
    if a.iter().chain(b.iter()).all(|v| v.is_finite())
        && (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-9
    {
        lines.push(RawLine { start: a, end: b, color });
    }
}

fn p3(v: acadrust::Vector3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn polyline(lines: &mut Vec<RawLine>, pts: &[[f64; 3]], closed: bool, color: [f32; 3]) {
    if pts.len() < 2 { return; }
    for w in pts.windows(2) { push_line(lines, w[0], w[1], color); }
    if closed { push_line(lines, pts[pts.len() - 1], pts[0], color); }
}

fn arc_lines(center: [f64; 3], r: f64, start: f64, sweep: f64, n: usize, lines: &mut Vec<RawLine>, color: [f32; 3]) {
    if r.abs() < 1e-12 { return; }
    for k in 0..n {
        let a1 = start + sweep * (k as f64 / n as f64);
        let a2 = start + sweep * ((k + 1) as f64 / n as f64);
        push_line(lines,
            [center[0] + a1.cos() * r, center[1] + a1.sin() * r, center[2]],
            [center[0] + a2.cos() * r, center[1] + a2.sin() * r, center[2]],
            color);
    }
}

fn marker(lines: &mut Vec<RawLine>, p: [f64; 3], h: f64, color: [f32; 3]) {
    let s = h.abs().max(0.05) * 0.5;
    push_line(lines, [p[0] - s, p[1], p[2]], [p[0] + s, p[1], p[2]], color);
    push_line(lines, [p[0], p[1] - s, p[2]], [p[0], p[1] + s, p[2]], color);
    push_line(lines, [p[0], p[1], p[2]], [p[0], p[1], p[2] + s * 2.0], color);
}

fn emit(lines: &mut Vec<RawLine>, e: &EntityType, doc: &CadDocument, depth: usize, inherited: Option<[f32; 3]>) {
    let raw_color = e.common().color;
    let color = match raw_color {
        Color::ByBlock => inherited.unwrap_or_else(|| ent_color(e, doc)),
        _ => ent_color(e, doc),
    };
    let insert_color = if raw_color == Color::ByBlock { inherited.unwrap_or(color) } else { color };
    match e {
        EntityType::Line(l) => push_line(lines, p3(l.start), p3(l.end), color),
        EntityType::Point(p) => marker(lines, p3(p.location), 0.15, color),
        EntityType::LwPolyline(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter()
                .map(|v| [v.location.x, v.location.y, p.elevation]).collect();
            polyline(lines, &pts, p.is_closed, color);
        }
        EntityType::Polyline2D(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| {
                let z = if p.elevation != 0.0 { p.elevation } else { v.location.z };
                [v.location.x, v.location.y, z]
            }).collect();
            polyline(lines, &pts, p.is_closed(), color);
        }
        EntityType::Polyline(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| p3(v.location)).collect();
            polyline(lines, &pts, p.is_closed(), color);
        }
        EntityType::Polyline3D(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| p3(v.position)).collect();
            polyline(lines, &pts, p.flags.closed, color);
        }
        EntityType::Circle(c) => {
            arc_lines(p3(c.center), c.radius, 0.0, std::f64::consts::TAU, 64, lines, color);
        }
        EntityType::Arc(a) => {
            let mut sweep = a.end_angle - a.start_angle;
            if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
            arc_lines(p3(a.center), a.radius, a.start_angle, sweep, 48, lines, color);
        }
        EntityType::Ellipse(el) => {
            let ml = el.major_axis.length();
            if ml < 1e-12 { return; }
            let u = el.major_axis * (1.0 / ml);
            let v = el.normal.cross(&u);
            let minor = ml * el.minor_axis_ratio;
            let mut t1 = el.end_parameter;
            if t1 <= el.start_parameter { t1 += std::f64::consts::TAU; }
            let pt = |t: f64| [
                el.center.x + u.x * ml * t.cos() + v.x * minor * t.sin(),
                el.center.y + u.y * ml * t.cos() + v.y * minor * t.sin(),
                el.center.z + u.z * ml * t.cos() + v.z * minor * t.sin(),
            ];
            let n = 64;
            for k in 0..n {
                let ta = el.start_parameter + (t1 - el.start_parameter) * (k as f64 / n as f64);
                let tb = el.start_parameter + (t1 - el.start_parameter) * ((k + 1) as f64 / n as f64);
                push_line(lines, pt(ta), pt(tb), color);
            }
        }
        EntityType::Spline(s) => {
            for part in EntityType::Spline(s.clone()).flatten() {
                if let EntityType::Line(l) = part { push_line(lines, p3(l.start), p3(l.end), color); }
            }
        }
        EntityType::Face3D(f) => {
            let c = [p3(f.first_corner), p3(f.second_corner), p3(f.third_corner), p3(f.fourth_corner)];
            polyline(lines, &c, true, color);
        }
        EntityType::Solid(s) => {
            let c: Vec<[f64; 3]> = s.boundary_corners().into_iter().map(p3).collect();
            polyline(lines, &c, true, color);
        }
        EntityType::Text(t) => marker(lines, p3(t.insertion_point), t.height, color),
        EntityType::MText(t) => {
            let p = p3(t.insertion_point);
            marker(lines, p, t.height, color);
            for part in EntityType::MText(t.clone()).flatten() {
                if let EntityType::Text(txt) = part { marker(lines, p3(txt.insertion_point), txt.height, color); }
            }
        }
        EntityType::Hatch(h) => {
            for part in EntityType::Hatch(h.clone()).flatten() {
                emit(lines, &part, doc, depth, inherited);
            }
        }
        EntityType::Insert(ins) if depth < 4 => {
            if let Some(block_ents) = ins.block_entities_from_document(doc) {
                for part in ins.explode(&block_ents) {
                    emit(lines, &part, doc, depth + 1, Some(insert_color));
                }
            }
        }
        _ => {}
    }
}

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "DWG".into()));
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("DWG open: {e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("DWG read: {e:?}"))?;
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0usize;
    for e in doc.model_space_entities() {
        total += 1;
        let before = lines.len();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| emit(&mut lines, e, &doc, 0, None)));
        if res.is_err() || lines.len() == before { skipped += 1; }
    }
    lines.retain(|l| l.start.iter().chain(l.end.iter()).all(|c| c.is_finite()));
    let georef = lines.iter().any(|l| {
        l.start[0].abs() > 1000.0 || l.start[1].abs() > 1000.0 || l.end[0].abs() > 1000.0 || l.end[1].abs() > 1000.0
    });
    let mut robust_center: Option<(f64, f64)> = None;
    if georef {
        // Робастный центр по медиане координат вершин, не привязанных к (0,0).
        let mut xs: Vec<f64> = Vec::new();
        let mut ys: Vec<f64> = Vec::new();
        for l in &lines {
            for p in [l.start, l.end] {
                if !(p[0].abs() < 10.0 && p[1].abs() < 10.0) {
                    xs.push(p[0]);
                    ys.push(p[1]);
                }
            }
        }
        let median = |v: &mut Vec<f64>| -> f64 {
            if v.is_empty() { return 0.0; }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v[v.len() / 2]
        };
        let cx = median(&mut xs);
        let cy = median(&mut ys);
        robust_center = Some((cx, cy));
        // Отбрасываем отрезки с вершиной около (0,0) или оторванные > 50 км от центра.
        lines.retain(|l| {
            let good = |p: [f64; 3]| {
                !(p[0].abs() < 10.0 && p[1].abs() < 10.0)
                    && (p[0] - cx).abs() <= 50_000.0
                    && (p[1] - cy).abs() <= 50_000.0
            };
            good(l.start) && good(l.end)
        });
    }
    // Плоские элементы (Z=0) при наличии реальных 3D-отметок подтягиваем к минимальному Z чертежа.
    let has_real_z = lines.iter().any(|l| l.start[2].abs() > 1e-4 || l.end[2].abs() > 1e-4);
    let mut flat_z_to_cloud = false;
    if has_real_z {
        let min_real_z = lines.iter().flat_map(|l| [l.start[2], l.end[2]]).filter(|z| z.abs() > 1e-4)
            .fold(f64::MAX, f64::min);
        if min_real_z.is_finite() {
            for l in &mut lines {
                if l.start[2].abs() < 1e-4 { l.start[2] = min_real_z; }
                if l.end[2].abs() < 1e-4 { l.end[2] = min_real_z; }
            }
        }
    } else if !lines.is_empty() {
        flat_z_to_cloud = true;
    }
    let origin = if lines.is_empty() {
        [0.0; 3]
    } else {
        let mut mn = [f64::MAX; 3];
        let mut mx = [f64::MIN; 3];
        for l in &lines {
            for k in 0..3 {
                mn[k] = mn[k].min(l.start[k]).min(l.end[k]);
                mx[k] = mx[k].max(l.start[k]).max(l.end[k]);
            }
        }
        let (ox, oy) = robust_center.unwrap_or(((mn[0] + mx[0]) * 0.5, (mn[1] + mx[1]) * 0.5));
        [ox, oy, (mn[2] + mx[2]) * 0.5]
    };
    cloud.origin = origin;
    cloud.lines = lines.into_iter().map(|l| CadLine {
        start: [(l.start[0] - origin[0]) as f32, (l.start[1] - origin[1]) as f32, (l.start[2] - origin[2]) as f32],
        end: [(l.end[0] - origin[0]) as f32, (l.end[1] - origin[1]) as f32, (l.end[2] - origin[2]) as f32],
        color: l.color,
    }).collect();
    cloud.cad_auto_z = flat_z_to_cloud;
    cloud.is_cad = true;
    log::info!("DWG loaded: {} lines from {} entities ({} skipped), origin {:?}", cloud.lines.len(), total, skipped, cloud.origin);
    cloud.recalc_bounds();
    Ok(cloud)
}

#[cfg(test)]
mod tests {
    use super::*;
    use acadrust::entities::{Circle, Insert, Line};
    use acadrust::{BlockRecord, TableEntry};
    use acadrust::types::Vector3;
    use acadrust::{DwgWriter, Layer};

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("viewer3d_{}_{}_{}.dwg", name, std::process::id(), std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        p
    }

    #[test]
    fn dwg_import_resolves_colors_and_objects() {
        let mut doc = CadDocument::new();
        let mut layer = Layer::new("Walls");
        layer.color = Color::Index(1);
        doc.layers.add(layer).unwrap();

        let mut bylayer = Line::from_coords(0.0, 0.0, 0.0, 10.0, 0.0, 0.0);
        bylayer.common.layer = "Walls".to_string();
        bylayer.common.color = Color::ByLayer;
        doc.add_entity(EntityType::Line(bylayer)).unwrap();

        let mut direct = Line::from_coords(0.0, 5.0, 0.0, 10.0, 5.0, 0.0);
        direct.common.color = Color::Rgb { r: 0, g: 255, b: 0 };
        doc.add_entity(EntityType::Line(direct)).unwrap();

        let mut circle = Circle::new();
        circle.center = Vector3::new(20.0, 0.0, 0.0);
        circle.radius = 5.0;
        circle.common.color = Color::Index(5);
        doc.add_entity(EntityType::Circle(circle)).unwrap();

        let mut block = BlockRecord::new("TAG");
        let bh = doc.allocate_handle();
        block.set_handle(bh);
        doc.block_records.add(block).unwrap();
        let mut inside = Line::from_coords(0.0, 0.0, 0.0, 2.0, 0.0, 0.0);
        inside.common.color = Color::ByBlock;
        inside.common.layer = "0".to_string();
        inside.common.owner_handle = bh;
        doc.add_entity(EntityType::Line(inside)).unwrap();

        let mut ins = Insert::new("TAG", Vector3::new(100.0, 0.0, 0.0));
        ins.common.color = Color::Index(6);
        doc.add_entity(EntityType::Insert(ins)).unwrap();

        let path = temp_path("colors");
        DwgWriter::write_to_file(&path, &doc).unwrap();
        let cloud = load_dwg(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        assert!(!cloud.lines.is_empty(), "DWG import returned no lines");
        let has_color = |want: [f32; 3]| cloud.lines.iter().any(|l| l.color == want);
        assert!(has_color([1.0, 0.0, 0.0]), "ByLayer layer color lost");
        assert!(has_color([0.0, 1.0, 0.0]), "true color lost");
        assert!(has_color([0.0, 0.0, 1.0]), "ACI index color lost");
        assert!(has_color([1.0, 0.0, 1.0]), "ByBlock color / block geometry lost");
        let width = cloud.bounds_max.x - cloud.bounds_min.x;
        assert!(width > 90.0, "block insert transform missing: width = {width}");
    }
}
