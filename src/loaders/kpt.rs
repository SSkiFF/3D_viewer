//! Импорт КПТ Росреестра: `.xml` (`extract_cadastral_plan_territory`) и
//! `.zip`-архивы с `.xml` (+ опциональный `.sig`).
//!
//! В XML Росреестра тег `<x>` — это Север (Northing), `<y>` — Восток (Easting),
//! а в сцене X = Восток, Y = Север, поэтому оси отображаются с перестановкой
//! (порядок проверяется по якорю сцены, чтобы контуры легли на облако).

use std::io::{Cursor, Read};
use std::path::Path;

use anyhow::Result;
use roxmltree::{Document, Node};

use crate::data::point_cloud::{CadLayer, CadLine, CadText, PointCloud};

/// Слой объекта КПТ.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KptLayer {
    Parcel,
    Building,
    Construction,
    Oun,
    Quarter,
    Boundary,
}

impl KptLayer {
    const ALL: [KptLayer; 6] = [
        KptLayer::Parcel,
        KptLayer::Building,
        KptLayer::Construction,
        KptLayer::Oun,
        KptLayer::Quarter,
        KptLayer::Boundary,
    ];

    fn name(self) -> &'static str {
        match self {
            KptLayer::Parcel => "Участки",
            KptLayer::Building => "Здания",
            KptLayer::Construction => "Сооружения",
            KptLayer::Oun => "ОНС",
            KptLayer::Quarter => "Кварталы",
            KptLayer::Boundary => "Границы",
        }
    }

    fn color(self) -> [f32; 3] {
        match self {
            KptLayer::Parcel => [1.0, 0.85, 0.2],
            KptLayer::Building => [1.0, 0.45, 0.35],
            KptLayer::Construction => [0.95, 0.6, 0.9],
            KptLayer::Oun => [0.6, 0.8, 1.0],
            KptLayer::Quarter => [0.45, 0.95, 0.6],
            KptLayer::Boundary => [0.5, 0.7, 1.0],
        }
    }

    fn index(self) -> usize {
        match self {
            KptLayer::Parcel => 0,
            KptLayer::Building => 1,
            KptLayer::Construction => 2,
            KptLayer::Oun => 3,
            KptLayer::Quarter => 4,
            KptLayer::Boundary => 5,
        }
    }
}

/// Контур объекта: внешний (`hole == false`) или вырез.
struct Ring {
    /// x — Север (Northing), y — Восток (Easting), z — отметка (NaN если нет).
    pts: Vec<[f64; 3]>,
    hole: bool,
}

/// Объект КПТ с кадастровым номером и всеми контурами.
struct KptObject {
    layer: KptLayer,
    cad_number: String,
    rings: Vec<Ring>,
}

/// Тег записи -> слой КПТ.
fn layer_of_tag(tag: &str) -> Option<KptLayer> {
    let t = tag.to_ascii_lowercase();
    // Порядок важен: `object_under_construction_records` содержит подстроку
    // `construction_record`, а `cadastral_block` — подстроку `boundar`-подобных
    // контейнеров. Сначала проверяем самые специфичные теги.
    if t.contains("object_under_construction") {
        Some(KptLayer::Oun)
    } else if t.contains("land_record") || t == "parcel" {
        Some(KptLayer::Parcel)
    } else if t.contains("build_record") || t == "building" || t.contains("buildings") {
        Some(KptLayer::Building)
    } else if t.contains("construction_record") || t == "construction" {
        Some(KptLayer::Construction)
    } else if t.contains("cadastral_block") || t.contains("quarter") {
        Some(KptLayer::Quarter)
    } else if t.contains("zones_and_territories")
        || t.contains("municipal_boundar")
        || t.contains("inhabited_locality_boundar")
        || t.contains("boundar")
        || t.contains("zone")
        || t.contains("territory")
    {
        Some(KptLayer::Boundary)
    } else {
        None
    }
}

fn number_of(node: &Node) -> String {
    // cad_number / cadastral_number / number_record — в тексте или атрибуте.
    if let Some(v) = node.attribute("cad_number").or_else(|| node.attribute("cadastral_number")) {
        let v = v.trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    for n in node.descendants().filter(|n| n.is_element()) {
        let t = n.tag_name().name();
        if t == "cad_number" || t == "cadastral_number" || t == "number_record" {
            if let Some(text) = n.text() {
                let text = text.trim();
                if !text.is_empty() {
                    return text.to_string();
                }
            }
        }
    }
    String::new()
}

fn ordinate(node: &Node) -> Option<[f64; 3]> {
    let (mut x, mut y, mut z) = (None, None, None);
    for c in node.children().filter(|c| c.is_element()) {
        let txt = c.text().map(|t| t.trim().to_string()).unwrap_or_default();
        match c.tag_name().name() {
            "x" => x = txt.parse::<f64>().ok(),
            "y" => y = txt.parse::<f64>().ok(),
            "z" => z = txt.parse::<f64>().ok(),
            _ => {}
        }
    }
    let x = x.filter(|v| v.is_finite())?;
    let y = y.filter(|v| v.is_finite())?;
    // Отметки Z в КПТ обычно нет: помечаем NaN, ниже подставим cloud_min_z или 0.0.
    Some([x, y, z.filter(|v| v.is_finite()).unwrap_or(f64::NAN)])
}

/// Все замкнутые контуры одной записи (с учётом внутренних вырезов).
fn rings_of(record: &Node) -> Vec<Ring> {
    // Ветки КПТ: contours_location -> contours -> contour ->
    // entity_spatial -> spatials_elements -> spatial_element -> ordinates, а также
    // entity_spatial -> spatial_element -> spelement_unit -> ordinate.
    let by_name = |name: &'static str| -> Vec<Node> {
        record
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == name)
            .collect()
    };
    let mut units = by_name("contour");
    if units.is_empty() {
        units = by_name("spelement_unit");
    }
    if units.is_empty() {
        units = by_name("spatial_element");
    }
    let mut out = Vec::new();
    for unit in units {
        let mut pts: Vec<[f64; 3]> = unit
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "ordinate")
            .filter_map(|n| ordinate(&n))
            .collect();
        if pts.len() < 3 {
            continue;
        }
        // Замыкаем контур.
        if pts.first() != pts.last() {
            let first = pts[0];
            pts.push(first);
        }
        // topology = 2 — внутренний контур (дырка).
        let hole = unit
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "topology")
            .filter_map(|n| n.text())
            .any(|t| t.trim() == "2");
        out.push(Ring { pts, hole });
    }
    if out.is_empty() {
        // Резерв: нестандартная вложенность — берём все ordinate записи подряд.
        let mut pts: Vec<[f64; 3]> = record
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "ordinate")
            .filter_map(|n| ordinate(&n))
            .collect();
        if pts.len() >= 3 {
            if pts.first() != pts.last() {
                let first = pts[0];
                pts.push(first);
            }
            out.push(Ring { pts, hole: false });
        }
    }
    out
}

/// Достаёт текст XML из файла или из zip-архива.
fn read_xml_text(path: &Path, ctx: &Option<crate::task_guard::TaskCtx>) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "zip" {
        let bytes = std::fs::read(path)?;
        if let Some(c) = ctx {
            c.tick(10);
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        let mut xml: Option<(u64, String)> = None;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let full = entry.name().to_ascii_lowercase();
            let base = full.rsplit('/').next().unwrap_or("").to_string();
            // .sig / .p7s / скрытые ресурсы macOS и прочий мусор пропускаем.
            if !base.ends_with(".xml")
                || full.contains("__macosx")
                || base.starts_with("._")
                || base.starts_with('.')
            {
                continue;
            }
            let size = entry.size();
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            let text = String::from_utf8_lossy(&buf).to_string();
            // В архиве может быть несколько .xml — берём самый крупный (сам КПТ).
            if xml.as_ref().map(|(s, _)| size >= *s).unwrap_or(true) {
                xml = Some((size, text));
            }
        }
        xml.map(|(_, t)| t)
            .ok_or_else(|| anyhow::anyhow!("В архиве нет .xml КПТ"))
    } else {
        let bytes = std::fs::read(path)?;
        Ok(String::from_utf8_lossy(&bytes).to_string())
    }
}

/// Убирает `encoding="..."` из XML-декларации: файлы Росреестра часто в
/// windows-1251, а мы читаем их как UTF-8 (lossy) — иначе roxmltree ругается.
fn strip_encoding_decl(text: &str) -> String {
    let Some(start) = text.find("<?xml") else { return text.to_string(); };
    let Some(end_rel) = text[start..].find("?>") else { return text.to_string(); };
    let end = start + end_rel;
    let decl = &text[start..end];
    let mut clean = decl.to_string();
    if let Some(ep) = decl.find("encoding") {
        let after = &decl[ep..];
        if let Some(q1) = after.find(['"', '\'']) {
            let quote = after.as_bytes()[q1] as char;
            if let Some(q2) = after[q1 + 1..].find(quote) {
                let a = ep + q1;
                let b = ep + q1 + 1 + q2 + 1;
                clean = format!("{}{}", &decl[..a], &decl[b..]);
            }
        }
    }
    format!("{}{}{}", &text[..start], clean, &text[end..])
}

/// Загружает КПТ в сцену как векторный (CAD) объект со слоями.
pub fn load_kpt_ctx_off(
    path: &Path,
    ctx: Option<crate::task_guard::TaskCtx>,
    scene_offset: Option<[f64; 3]>,
    z_hint: f64,
) -> Result<PointCloud> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "КПТ".into());
    let text = strip_encoding_decl(&read_xml_text(path, &ctx)?);
    if let Some(c) = &ctx {
        c.tick(20);
    }
    let doc = Document::parse(&text).map_err(|e| anyhow::anyhow!("XML КПТ: {e}"))?;

    // 1. Записи объектов по слоям.
    let mut objects: Vec<KptObject> = Vec::new();
    for node in doc.descendants().filter(|n| n.is_element()) {
        let Some(layer) = layer_of_tag(node.tag_name().name()) else { continue };
        // Обрабатываем только записи верхнего уровня (без вложенных записей).
        if node
            .ancestors()
            .skip(1)
            .any(|a| a.is_element() && layer_of_tag(a.tag_name().name()).is_some())
        {
            continue;
        }
        let rings = rings_of(&node);
        if rings.is_empty() {
            continue;
        }
        objects.push(KptObject {
            layer,
            cad_number: number_of(&node),
            rings,
        });
    }
    if objects.is_empty() {
        anyhow::bail!("В КПТ не найдено контуров");
    }
    if let Some(c) = &ctx {
        c.tick(50);
    }

    // 2. Порядок осей: <x> = Север, <y> = Восток. Автопроверка по якорю сцены.
    let mut n_all = 0.0f64;
    let mut sx = 0.0f64;
    let mut sy = 0.0f64;
    for o in &objects {
        for r in &o.rings {
            for p in &r.pts {
                sx += p[0];
                sy += p[1];
                n_all += 1.0;
            }
        }
    }
    let (mx, my) = (sx / n_all.max(1.0), sy / n_all.max(1.0));
    // Кандидат A: Восток = y, Север = x (по умолчанию для КПТ).
    // Кандидат B: Восток = x, Север = y (если в файле уже сценический порядок).
    let mut swap = false;
    if let Some(off) = scene_offset {
        let da = ((my - off[0]).powi(2) + (mx - off[1]).powi(2)).sqrt();
        let db = ((mx - off[0]).powi(2) + (my - off[1]).powi(2)).sqrt();
        swap = db < da * 0.5;
    } else if mx.abs() > my.abs() * 1.5 {
        // Без сцены: типичный false-easting (2.2 млн) всегда по Востоку.
        swap = true;
    }
    let to_scene = |p: [f64; 2]| -> [f64; 2] {
        if swap {
            [p[0], p[1]]
        } else {
            [p[1], p[0]]
        }
    };

    // 3. Слои и геометрия в реальных координатах.
    // Отметка по умолчанию: нижняя отметка загруженного облака (если валидна),
    // иначе Z якоря сцены, иначе строго 0.0 — никаких inf/NaN.
    let z_default = if z_hint.is_finite() {
        z_hint
    } else {
        scene_offset
            .map(|o| o[2])
            .filter(|z| z.is_finite())
            .unwrap_or(0.0)
    };
    let mut layers: Vec<CadLayer> = KptLayer::ALL
        .iter()
        .map(|l| CadLayer { name: l.name().to_string(), color: l.color(), count: 0, on: true })
        .collect();
    // Слой подписей кадастровых номеров.
    let label_layer = layers.len() as u16;
    layers.push(CadLayer { name: "Подписи".into(), color: [1.0, 1.0, 1.0], count: 0, on: true });

    let mut abs_lines: Vec<([f64; 3], [f64; 3], [f32; 3], u16)> = Vec::new();
    let mut abs_texts: Vec<([f64; 3], String, u16)> = Vec::new();
    let mut mn = [f64::MAX; 2];
    let mut mxb = [f64::MIN; 2];
    for o in &objects {
        let li = o.layer.index() as u16;
        let color = o.layer.color();
        let mut cxs = 0.0f64;
        let mut cys = 0.0f64;
        let mut cn = 0.0f64;
        for r in &o.rings {
            let pts: Vec<[f64; 3]> = r
                .pts
                .iter()
                .map(|p| {
                    let (sx, sy) = to_scene([p[0], p[1]]);
                    // Нет <z> (или он битый) — подставляем отметку облака / 0.0.
                    let z = if p[2].is_finite() { p[2] } else { z_default };
                    [sx, sy, z]
                })
                .collect();
            for w in pts.windows(2) {
                let a = w[0];
                let b = w[1];
                if !a.iter().all(|v| v.is_finite()) || !b.iter().all(|v| v.is_finite()) {
                    continue;
                }
                abs_lines.push((a, b, color, li));
                mn[0] = mn[0].min(a[0]).min(b[0]);
                mn[1] = mn[1].min(a[1]).min(b[1]);
                mxb[0] = mxb[0].max(a[0]).max(b[0]);
                mxb[1] = mxb[1].max(a[1]).max(b[1]);
                // Подписи только по внешнему контуру.
                if !r.hole {
                    cxs += a[0];
                    cys += a[1];
                    cn += 1.0;
                }
            }
        }
        if !o.cad_number.is_empty() && cn > 0.0 {
            let lx = if (cxs / cn).is_finite() { cxs / cn } else { 0.0 };
            let ly = if (cys / cn).is_finite() { cys / cn } else { 0.0 };
            abs_texts.push(([lx, ly, z_default], o.cad_number.clone(), label_layer));
        }
    }

    // 4. Якорь сцены (f64) -> локальные f32.
    // Якорь сцены: если global_offset не задан или не конечен — считаем по КПТ
    // (z якоря строго 0.0), чтобы не получить inf/NaN в координатах.
    let finite_offset = scene_offset.filter(|o| o.iter().all(|v| v.is_finite()));
    let mut origin = if abs_lines.is_empty() {
        finite_offset.unwrap_or([0.0; 3])
    } else if let Some(o) = finite_offset {
        o
    } else {
        let cx = (mn[0] + mxb[0]) * 0.5;
        let cy = (mn[1] + mxb[1]) * 0.5;
        [
            if cx.is_finite() { cx.round() } else { 0.0 },
            if cy.is_finite() { cy.round() } else { 0.0 },
            0.0,
        ]
    };
    if !origin.iter().all(|v| v.is_finite()) {
        origin = [0.0; 3];
    }
    origin[2] = if origin[2].is_finite() { origin[2] } else { 0.0 };
    let to_local = |p: [f64; 3]| -> [f32; 3] {
        let f = |v: f64, o: f64| -> f32 {
            let d = v - o;
            if d.is_finite() {
                d as f32
            } else {
                0.0
            }
        };
        [f(p[0], origin[0]), f(p[1], origin[1]), f(p[2], origin[2])]
    };

    let mut cloud = PointCloud::new(name);
    cloud.is_cad = true;
    cloud.cad_auto_z = true;
    cloud.origin = origin;
    cloud.line_layers = abs_lines.iter().map(|l| l.3).collect();
    cloud.text_layers = abs_texts.iter().map(|t| t.2).collect();
    cloud.lines = abs_lines
        .into_iter()
        .map(|(a, b, color, _)| CadLine { start: to_local(a), end: to_local(b), color })
        .collect();
    cloud.texts = abs_texts
        .into_iter()
        .map(|(p, value, _)| CadText {
            position: to_local(p),
            color: [1.0, 1.0, 1.0],
            value,
            height: 2.0,
        })
        .collect();
    // Счётчики объектов по слоям.
    for o in &objects {
        layers[o.layer.index()].count += 1;
    }
    layers[label_layer as usize].count = cloud.texts.len();
    cloud.cad_layers = layers;
    cloud.recalc_bounds();
    // КПТ плоский: габариты считаем по линиям/подписям, Z строго конечный (0),
    // иначе в свойствах получаем Min/Max Z = inf/NaN.
    {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for l in &cloud.lines {
            for p in [l.start, l.end] {
                for a in 0..3 {
                    if p[a].is_finite() {
                        bmin[a] = bmin[a].min(p[a]);
                        bmax[a] = bmax[a].max(p[a]);
                    }
                }
            }
        }
        for t in &cloud.texts {
            for a in 0..3 {
                let v = t.position[a];
                if v.is_finite() {
                    bmin[a] = bmin[a].min(v);
                    bmax[a] = bmax[a].max(v);
                }
            }
        }
        for a in 0..3 {
            if !bmin[a].is_finite() || !bmax[a].is_finite() || bmin[a].abs() > 1.0e30 || bmax[a].abs() > 1.0e30 {
                bmin[a] = 0.0;
                bmax[a] = 0.0;
            }
            if bmax[a] < bmin[a] {
                bmax[a] = bmin[a];
            }
        }
        cloud.bounds_min = glam::Vec3::from(bmin);
        cloud.bounds_max = glam::Vec3::from(bmax);
    }
    if let Some(c) = &ctx {
        c.tick(100);
    }
    Ok(cloud)
}
