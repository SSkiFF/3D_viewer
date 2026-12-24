use crate::data::point_cloud::{CadLayer, CadLine, CadText, PointCloud};
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;
use acadrust::{CadDocument, Color, DwgReader, EntityType};

fn default_color() -> [f32; 3] {
    [1.0, 1.0, 0.0]
}

fn to_rgb(c: Color) -> Option<[f32; 3]> {
    c.rgb().map(|(r, g, b)| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0])
}

fn resolve_color(color: Color, layer: &str, doc: &CadDocument, inherited: Option<[f32; 3]>) -> [f32; 3] {
    match color {
        Color::ByLayer => doc.layers.get(layer).and_then(|l| to_rgb(l.color))
            .or(inherited).unwrap_or_else(default_color),
        Color::ByBlock => inherited.unwrap_or_else(default_color),
        Color::None => inherited.unwrap_or_else(default_color),
        other => to_rgb(other).or(inherited).unwrap_or_else(default_color),
    }
}

/// Строит индекс слоёв документа (имя -> цвет/видимость). Слои с одинаковыми
/// именами не дублируются, порядок стабилен по первому появлению в таблице.
fn build_layers(doc: &CadDocument) -> (Vec<CadLayer>, HashMap<String, u16>) {
    let mut layers: Vec<CadLayer> = Vec::new();
    let mut index: HashMap<String, u16> = HashMap::new();
    for l in doc.layers.iter() {
        let key = l.name.to_uppercase();
        if index.contains_key(&key) { continue; }
        let idx = layers.len() as u16;
        let color = to_rgb(l.color).unwrap_or_else(default_color);
        let on = !l.flags.off && !l.flags.frozen;
        layers.push(CadLayer { name: l.name.clone(), color, count: 0, on });
        index.insert(key, idx);
    }
    (layers, index)
}

fn layer_for(index: &mut HashMap<String, u16>, layers: &mut Vec<CadLayer>, name: &str) -> u16 {
    let key = if name.is_empty() { "0" } else { name }.to_uppercase();
    if let Some(&i) = index.get(&key) { return i; }
    let idx = layers.len() as u16;
    layers.push(CadLayer {
        name: if name.is_empty() { "0".into() } else { name.to_string() },
        color: default_color(), count: 0, on: true,
    });
    index.insert(key, idx);
    idx
}

struct RawText { pos: [f64; 3], value: String, height: f64, color: [f32; 3], layer: u16 }
struct RawLine { start: [f64; 3], end: [f64; 3], color: [f32; 3], layer: u16 }

fn push_line(lines: &mut Vec<RawLine>, a: [f64; 3], b: [f64; 3], color: [f32; 3], layer: u16) {
    if a.iter().chain(b.iter()).all(|v| v.is_finite())
        && (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-9
    {
        lines.push(RawLine { start: a, end: b, color, layer });
    }
}

fn p3(v: acadrust::Vector3) -> [f64; 3] { [v.x, v.y, v.z] }

fn polyline(lines: &mut Vec<RawLine>, pts: &[[f64; 3]], closed: bool, color: [f32; 3], layer: u16) {
    if pts.len() < 2 { return; }
    for w in pts.windows(2) { push_line(lines, w[0], w[1], color, layer); }
    if closed { push_line(lines, pts[pts.len() - 1], pts[0], color, layer); }
}

fn arc_lines(center: [f64; 3], r: f64, start: f64, sweep: f64, n: usize, lines: &mut Vec<RawLine>, color: [f32; 3], layer: u16) {
    if r.abs() < 1e-12 { return; }
    for k in 0..n {
        let a1 = start + sweep * (k as f64 / n as f64);
        let a2 = start + sweep * ((k + 1) as f64 / n as f64);
        push_line(lines,
            [center[0] + a1.cos() * r, center[1] + a1.sin() * r, center[2]],
            [center[0] + a2.cos() * r, center[1] + a2.sin() * r, center[2]], color, layer);
    }
}

/// Компактный плоский крестик в реальной 3D-точке. Никаких вертикальных
/// «палок» от Z=0 (геодезические POINT должны быть крестиком на своей высоте).
fn point_marker(lines: &mut Vec<RawLine>, p: [f64; 3], color: [f32; 3], layer: u16) {
    let s = 0.15;
    push_line(lines, [p[0] - s, p[1], p[2]], [p[0] + s, p[1], p[2]], color, layer);
    push_line(lines, [p[0], p[1] - s, p[2]], [p[0], p[1] + s, p[2]], color, layer);
}

fn push_text(texts: &mut Vec<RawText>, p: [f64; 3], value: String, height: f64, color: [f32; 3], layer: u16) {
    if p.iter().all(|v| v.is_finite()) && !value.trim().is_empty() {
        texts.push(RawText { pos: p, value, height, color, layer });
    }
}

fn emit(
    lines: &mut Vec<RawLine>, texts: &mut Vec<RawText>,
    layers: &mut Vec<CadLayer>, layer_index: &mut HashMap<String, u16>,
    e: &EntityType, doc: &CadDocument, depth: usize, inherited: Option<[f32; 3]>,
) {
    let c = e.common();
    let layer = layer_for(layer_index, layers, &c.layer);
    let color = resolve_color(c.color, &c.layer, doc, inherited);
    let insert_color = if c.color == Color::ByBlock { inherited.unwrap_or(color) } else { color };
    match e {
        EntityType::Line(l) => push_line(lines, p3(l.start), p3(l.end), color, layer),
        EntityType::Point(p) => point_marker(lines, p3(p.location), color, layer),
        EntityType::LwPolyline(p) => {
            let m = acadrust::types::Matrix3::arbitrary_axis(p.normal);
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| {
                let q = m * acadrust::types::Vector3::new(v.location.x, v.location.y, p.elevation);
                [q.x, q.y, q.z]
            }).collect();
            polyline(lines, &pts, p.is_closed, color, layer);
        }
        EntityType::Polyline2D(p) => {
            let m = acadrust::types::Matrix3::arbitrary_axis(p.normal);
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| {
                let z = if p.elevation != 0.0 { p.elevation } else { v.location.z };
                let q = m * acadrust::types::Vector3::new(v.location.x, v.location.y, z);
                [q.x, q.y, q.z]
            }).collect();
            polyline(lines, &pts, p.is_closed(), color, layer);
        }
        EntityType::Polyline(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| p3(v.location)).collect();
            polyline(lines, &pts, p.is_closed(), color, layer);
        }
        EntityType::Polyline3D(p) => {
            let pts: Vec<[f64; 3]> = p.vertices.iter().map(|v| p3(v.position)).collect();
            polyline(lines, &pts, p.flags.closed, color, layer);
        }
        EntityType::Circle(c) => arc_lines(p3(c.center_wcs()), c.radius, 0.0, std::f64::consts::TAU, 64, lines, color, layer),
        EntityType::Arc(a) => {
            let mut sweep = a.end_angle - a.start_angle;
            if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
            arc_lines(p3(a.center_wcs()), a.radius, a.start_angle, sweep, 48, lines, color, layer);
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
                push_line(lines, pt(ta), pt(tb), color, layer);
            }
        }
        EntityType::Spline(s) => {
            for part in EntityType::Spline(s.clone()).flatten() {
                if let EntityType::Line(l) = part { push_line(lines, p3(l.start), p3(l.end), color, layer); }
            }
        }
        EntityType::Face3D(f) => {
            let c = [p3(f.first_corner), p3(f.second_corner), p3(f.third_corner), p3(f.fourth_corner)];
            polyline(lines, &c, true, color, layer);
        }
        EntityType::Solid(s) => {
            let c: Vec<[f64; 3]> = s.boundary_corners().into_iter().map(p3).collect();
            polyline(lines, &c, true, color, layer);
        }
        EntityType::Text(t) => {
            let m = acadrust::types::Matrix3::arbitrary_axis(t.normal);
            let q = m * t.insertion_point;
            push_text(texts, p3(q), t.value.clone(), t.height, color, layer);
        }
        EntityType::MText(t) => {
            let m = acadrust::types::Matrix3::arbitrary_axis(t.normal);
            let q = m * t.insertion_point;
            push_text(texts, p3(q), t.value.clone(), t.height, color, layer);
        }
        EntityType::AttributeEntity(a) => {
            let m = acadrust::types::Matrix3::arbitrary_axis(a.normal);
            let q = m * a.insertion_point;
            push_text(texts, p3(q), a.value.clone(), a.height, color, layer);
        }
        EntityType::Hatch(h) => {
            for part in EntityType::Hatch(h.clone()).flatten() {
                emit(lines, texts, layers, layer_index, &part, doc, depth, Some(color));
            }
        }
        EntityType::Insert(ins) if depth < 4 => {
            // Вложенные ATTRIB значения приходят в ins.attributes (не в
            // block_entities_from_document), поэтому обрабатываем их отдельно.
            for a in &ins.attributes {
                if a.common.invisible || a.flags.invisible || a.value.trim().is_empty() { continue; }
                let ac = resolve_color(a.common.color, &a.common.layer, doc, Some(insert_color));
                let al = layer_for(layer_index, layers, &a.common.layer);
                let m = acadrust::types::Matrix3::arbitrary_axis(a.normal);
                let q = m * a.insertion_point;
                push_text(texts, p3(q), a.value.clone(), a.height, ac, al);
            }
            let exploded = ins.explode_from_document(doc);
            for part in exploded {
                emit(lines, texts, layers, layer_index, &part, doc, depth + 1, Some(insert_color));
            }
        }
        _ => {}
    }
}

pub fn load_dwg(path: &Path) -> Result<PointCloud> {
    load_dwg_ctx(path, None)
}

pub fn load_dwg_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    load_dwg_ctx_off(path, ctx, None)
}

/// Загрузка DWG с якорем сцены (f64) — см. `load_dxf_ctx_off`.
pub fn load_dwg_ctx_off(
    path: &Path,
    ctx: Option<crate::task_guard::TaskCtx>,
    scene_offset: Option<[f64; 3]>,
) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "DWG".into()));
    if let Some(c) = &ctx { c.set(10); }
    let mut reader = DwgReader::from_file(path).map_err(|e| anyhow::anyhow!("DWG open: {e:?}"))?;
    let doc = reader.read().map_err(|e| anyhow::anyhow!("DWG read: {e:?}"))?;
    if let Some(c) = &ctx { if c.tick(25) { anyhow::bail!("__CANCELLED__"); } }
    let (mut layers, mut layer_index) = build_layers(&doc);
    let mut lines = Vec::new();
    let mut texts: Vec<RawText> = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0usize;
    let ent_total = doc.model_space_entities().count().max(1);
    for (ent_i, e) in doc.model_space_entities().enumerate() {
        total += 1;
        if ent_i % 128 == 0 {
            if let Some(c) = &ctx {
                let p = 25 + (ent_i as f64 / ent_total as f64 * 65.0) as u8;
                if c.tick(p.min(90)) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        let before = lines.len();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            emit(&mut lines, &mut texts, &mut layers, &mut layer_index, e, &doc, 0, None);
        }));
        if res.is_err() || lines.len() == before { skipped += 1; }
    }
    if let Some(c) = &ctx { if c.tick(95) { anyhow::bail!("__CANCELLED__"); } }
    lines.retain(|l| l.start.iter().chain(l.end.iter()).all(|c| c.is_finite()));
    let median = |v: &mut Vec<f64>| -> f64 {
        if v.is_empty() { return 0.0; }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[v.len() / 2]
    };
    let georef = lines.iter().any(|l| {
        l.start[0].abs() > 1000.0 || l.start[1].abs() > 1000.0 || l.end[0].abs() > 1000.0 || l.end[1].abs() > 1000.0
    });
    // Медианный фильтр пространственных выбросов по всем вершинам чертежа.
    let mut xs: Vec<f64> = Vec::with_capacity(lines.len() * 2);
    let mut ys: Vec<f64> = Vec::with_capacity(lines.len() * 2);
    let mut zs: Vec<f64> = Vec::with_capacity(lines.len() * 2);
    for l in &lines {
        for p in [l.start, l.end] {
            if georef && p[0].abs() < 10.0 && p[1].abs() < 10.0 { continue; }
            xs.push(p[0]);
            ys.push(p[1]);
            zs.push(p[2]);
        }
    }
    let (mx, my, mz) = (median(&mut xs), median(&mut ys), median(&mut zs));
    lines.retain(|l| {
        let good = |p: [f64; 3]| {
            if georef && p[0].abs() < 10.0 && p[1].abs() < 10.0 { return false; }
            (p[0] - mx).abs() <= 50_000.0 && (p[1] - my).abs() <= 50_000.0 && (p[2] - mz).abs() <= 2_000.0
        };
        good(l.start) && good(l.end)
    });
    texts.retain(|t| {
        if georef && t.pos[0].abs() < 10.0 && t.pos[1].abs() < 10.0 { return false; }
        (t.pos[0] - mx).abs() <= 50_000.0 && (t.pos[1] - my).abs() <= 50_000.0 && (t.pos[2] - mz).abs() <= 2_000.0
    });
    for l in &lines {
        if let Some(sl) = layers.get_mut(l.layer as usize) { sl.count += 1; }
    }
    for t in &texts {
        if let Some(sl) = layers.get_mut(t.layer as usize) { sl.count += 1; }
    }
    if !lines.is_empty() {
        for l in &mut lines {
            l.start[2] = mz;
            l.end[2] = mz;
        }
    }
    if !texts.is_empty() {
        for t in &mut texts {
            t.pos[2] = mz;
        }
    }
    let mut origin = if lines.is_empty() {
        [0.0; 3]
    } else {
        let mut mn = [f64::MAX; 3];
        let mut mxb = [f64::MIN; 3];
        for l in &lines {
            for k in 0..3 {
                mn[k] = mn[k].min(l.start[k]).min(l.end[k]);
                mxb[k] = mxb[k].max(l.start[k]).max(l.end[k]);
            }
        }
        // Для локальных чертежей (без геопривязки) берём геометрический центр
        // габаритов — так же, как LAS-загрузчик. Медиана нужна только для
        // отсечения мусора вблизи (0,0), но не должна сдвигать якорь.
        let (ox, oy) = if georef { (mx, my) } else { ((mn[0] + mxb[0]) * 0.5, (mn[1] + mxb[1]) * 0.5) };
        [ox, oy, (mn[2] + mxb[2]) * 0.5]
    };
    cloud.origin = origin;
    cloud.line_layers = lines.iter().map(|l| l.layer).collect();
    cloud.text_layers = texts.iter().map(|t| t.layer).collect();
    cloud.lines = lines.into_iter().map(|l| CadLine {
        start: [(l.start[0] - origin[0]) as f32, (l.start[1] - origin[1]) as f32, (l.start[2] - origin[2]) as f32],
        end: [(l.end[0] - origin[0]) as f32, (l.end[1] - origin[1]) as f32, (l.end[2] - origin[2]) as f32],
        color: l.color,
    }).collect();
    cloud.texts = texts.into_iter().map(|t| CadText {
        position: [(t.pos[0] - origin[0]) as f32, (t.pos[1] - origin[1]) as f32, (t.pos[2] - origin[2]) as f32],
        color: t.color,
        value: t.value,
        height: t.height as f32,
    }).collect();
    cloud.cad_layers = layers;
    cloud.is_cad = true;
    log::info!("DWG loaded: {} lines, {} texts from {} entities ({} skipped), {} layers",
        cloud.lines.len(), cloud.texts.len(), total, skipped, cloud.cad_layers.len());
    cloud.recalc_bounds();
    Ok(cloud)
}
