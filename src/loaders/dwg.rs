use crate::data::point_cloud::{CadLine, PointCloud};
use anyhow::Result;
use std::path::Path;
use acadrust::{DwgReader, EntityType, Color};

/// Цвет сущности: Rgb напрямую, Index через ACI-таблицу (Color::rgb()),
/// ByLayer/ByBlock/None -> жёлтый по умолчанию.
fn ent_color(e: &EntityType) -> [f32; 3] {
    match e.common().color.rgb() {
        Some((r, g, b)) => [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
        None => [1.0, 1.0, 0.0],
    }
}

fn push_line(lines: &mut Vec<CadLine>, a: [f32; 3], b: [f32; 3], color: [f32; 3]) {
    lines.push(CadLine { start: a, end: b, color });
}

/// Переразбивка одной сущности в линии. depth — для вложенных блоков.
fn emit(lines: &mut Vec<CadLine>, e: &EntityType, doc: &acadrust::CadDocument, depth: usize) {
    let color = ent_color(e);
    match e {
        EntityType::Line(l) => {
            push_line(lines,
                [l.start.x as f32, l.start.y as f32, l.start.z as f32],
                [l.end.x as f32, l.end.y as f32, l.end.z as f32], color);
        }
        EntityType::LwPolyline(p) => {
            let verts: Vec<(f32, f32)> = p.vertices.iter()
                .map(|v| (v.location.x as f32, v.location.y as f32)).collect();
            for w in verts.windows(2) {
                push_line(lines, [w[0].0, w[0].1, 0.0], [w[1].0, w[1].1, 0.0], color);
            }
            if p.is_closed && verts.len() >= 2 {
                let (l0, l1) = (verts[verts.len() - 1], verts[0]);
                push_line(lines, [l0.0, l0.1, 0.0], [l1.0, l1.1, 0.0], color);
            }
        }
        EntityType::Polyline2D(p) | EntityType::Polyline(p) => {
            let verts: Vec<(f32, f32, f32)> = p.vertices.iter()
                .map(|v| (v.location.x as f32, v.location.y as f32, v.location.z as f32)).collect();
            for w in verts.windows(2) {
                push_line(lines, w[0], w[1], color);
            }
            if verts.len() >= 2 {
                let (l0, l1) = (verts[verts.len() - 1], verts[0]);
                push_line(lines, l0, l1, color);
            }
        }
        EntityType::Circle(c) => {
            let n = 64;
            for k in 0..n {
                let a1 = k as f64 / n as f64 * std::f64::consts::TAU;
                let a2 = (k + 1) as f64 / n as f64 * std::f64::consts::TAU;
                push_line(lines,
                    [(c.center.x + a1.cos() * c.radius) as f32, (c.center.y + a1.sin() * c.radius) as f32, c.center.z as f32],
                    [(c.center.x + a2.cos() * c.radius) as f32, (c.center.y + a2.sin() * c.radius) as f32, c.center.z as f32],
                    color);
            }
        }
        EntityType::Arc(a) => {
            let mut sweep = a.end_angle - a.start_angle;
            if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
            let n = 48;
            for k in 0..n {
                let ang1 = a.start_angle + sweep * (k as f64 / n as f64);
                let ang2 = a.start_angle + sweep * ((k + 1) as f64 / n as f64);
                push_line(lines,
                    [(a.center.x + ang1.cos() * a.radius) as f32, (a.center.y + ang1.sin() * a.radius) as f32, a.center.z as f32],
                    [(a.center.x + ang2.cos() * a.radius) as f32, (a.center.y + ang2.sin() * a.radius) as f32, a.center.z as f32],
                    color);
            }
        }
        EntityType::Ellipse(el) => {
            let n = 64;
            let ml = el.major_axis.length();
            let u = el.major_axis * (1.0 / ml.max(1e-12));
            let v = el.normal.cross(&u);
            let minor = ml * el.minor_axis_ratio;
            let mut t1 = el.end_parameter;
            if t1 <= el.start_parameter { t1 += std::f64::consts::TAU; }
            let pt = |t: f64| [
                (el.center.x + u.x * ml * t.cos() + v.x * minor * t.sin()) as f32,
                (el.center.y + u.y * ml * t.cos() + v.y * minor * t.sin()) as f32,
                (el.center.z + u.z * ml * t.cos() + v.z * minor * t.sin()) as f32,
            ];
            for k in 0..n {
                let ta = el.start_parameter + (t1 - el.start_parameter) * (k as f64 / n as f64);
                let tb = el.start_parameter + (t1 - el.start_parameter) * ((k + 1) as f64 / n as f64);
                push_line(lines, pt(ta), pt(tb), color);
            }
        }
        EntityType::Point(p) => {
            let r = 0.15f32;
            let x = p.location.x as f32; let y = p.location.y as f32; let z = p.location.z as f32;
            push_line(lines, [x - r, y, z], [x + r, y, z], color);
            push_line(lines, [x, y - r, z], [x, y + r, z], color);
            push_line(lines, [x - r * 0.7, y - r * 0.7, z], [x + r * 0.7, y + r * 0.7, z], color);
        }
        EntityType::Face3D(f) => {
            let c = [
                [f.first_corner.x as f32, f.first_corner.y as f32, f.first_corner.z as f32],
                [f.second_corner.x as f32, f.second_corner.y as f32, f.second_corner.z as f32],
                [f.third_corner.x as f32, f.third_corner.y as f32, f.third_corner.z as f32],
                [f.fourth_corner.x as f32, f.fourth_corner.y as f32, f.fourth_corner.z as f32],
            ];
            for i in 0..4 { push_line(lines, c[i], c[(i + 1) % 4], color); }
        }
        EntityType::Solid(s) => {
            // Solid: 4 угла first..fourth аналогично Face3D (поля не верифицированы) — пропускаем.
            let _ = s;
        }
        EntityType::Text(t) => {
            // Подпись: маркер в точке вставки + черта длины ~ высоты текста
            let p = t.insertion_point;
            let h = t.height.max(0.1) as f32;
            let (cs, sn) = (t.rotation.cos() as f32, t.rotation.sin() as f32);
            let w = h * 2.0;
            push_line(lines,
                [p.x as f32, p.y as f32, p.z as f32],
                [p.x as f32 + cs * w, p.y as f32 + sn * w, p.z as f32],
                color);
            push_line(lines,
                [p.x as f32, p.y as f32, p.z as f32],
                [p.x as f32, p.y as f32, p.z as f32 + h],
                color);
        }
        EntityType::Insert(ins) if depth < 3 => {
            // Разворачиваем блок: acadrust сам применит трансформацию вставки
            if let Some(block_ents) = ins.block_entities_from_document(doc) {
                for part in ins.explode(&block_ents) {
                    emit(lines, &part, doc, depth + 1);
                }
            }
        }
        _ => {}
    }
}

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("DWG open: {e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("DWG read: {e:?}"))?;
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0usize;
    // КЛЮЧЕВОЕ: только model space — геометрия определений блоков не попадает в bounds
    for e in doc.model_space_entities() {
        total += 1;
        let before = lines.len();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            emit(&mut lines, e, &doc, 0);
        }));
        if res.is_err() || lines.len() == before { skipped += 1; }
    }
    // Убираем NaN/inf
    lines.retain(|l| {
        l.start.iter().all(|&c| c.is_finite()) && l.end.iter().all(|&c| c.is_finite())
    });
    // Устойчивая к выбросам нормализация: медиана координат (f64) как origin
    if !lines.is_empty() {
        let mut xs: Vec<f64> = Vec::with_capacity(lines.len() * 2);
        let mut ys: Vec<f64> = Vec::with_capacity(lines.len() * 2);
        let mut zs: Vec<f64> = Vec::with_capacity(lines.len() * 2);
        for l in &lines {
            xs.push(l.start[0] as f64); xs.push(l.end[0] as f64);
            ys.push(l.start[1] as f64); ys.push(l.end[1] as f64);
            zs.push(l.start[2] as f64); zs.push(l.end[2] as f64);
        }
        let med = |v: &mut Vec<f64>| -> f64 {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v[v.len() / 2]
        };
        let mx = med(&mut xs); let my = med(&mut ys); let mz = med(&mut zs);
        // Выбросы дальше 50 км от медианы — мусор (бывшие блок-определения и т.п.)
        lines.retain(|l| {
            let d = |p: &[f32; 3]| ((p[0] as f64 - mx).abs()).max((p[1] as f64 - my).abs());
            d(&l.start) < 50_000.0 && d(&l.end) < 50_000.0
        });
        for l in lines.iter_mut() {
            l.start = [(l.start[0] as f64 - mx) as f32, (l.start[1] as f64 - my) as f32, (l.start[2] as f64 - mz) as f32];
            l.end   = [(l.end[0] as f64 - mx) as f32, (l.end[1] as f64 - my) as f32, (l.end[2] as f64 - mz) as f32];
        }
        cloud.origin = [mx, my, mz];
    }
    log::info!("DWG loaded: {} lines from {} entities ({} skipped), origin {:?}",
        lines.len(), total, skipped, cloud.origin);
    cloud.lines = lines;
    cloud.recalc_bounds();
    Ok(cloud)
}