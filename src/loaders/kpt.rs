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
    /// x — Север (Northing), y — Восток (Easting), z — отметка (0.0 если нет).
    pts: Vec<[f64; 3]>,
    hole: bool,
}

/// Объект КПТ с кадастровым номером и всеми контурами.
struct KptObject {
    layer: KptLayer,
    cad_number: String,
    rings: Vec<Ring>,
}

/// Тег записи -> слой КПТ. Сравниваем локальное имя (без префикса) целиком:
/// подстрочные эвристики ошибочно уводили все записи в «Границы».
fn layer_of_tag(tag: &str) -> Option<KptLayer> {
    let t = tag.rsplit(':').next().unwrap_or(tag).to_ascii_lowercase();
    match t.as_str() {
        "land_record" | "parcel" => Some(KptLayer::Parcel),
        "build_record" | "building" => Some(KptLayer::Building),
        "construction_record" | "construction" => Some(KptLayer::Construction),
        "object_under_construction_record" | "object_under_construction" => Some(KptLayer::Oun),
        "cadastral_block" => Some(KptLayer::Quarter),
        "zones_and_territories_record" | "municipal_boundary" | "inhabited_locality_boundary" => {
            Some(KptLayer::Boundary)
        }
        // В выписках встречаются «_record»-варианты и публичные сервитуты.
        other if other.contains("boundary")
            || other.contains("zone")
            || other.contains("easement") =>
        {
            Some(KptLayer::Boundary)
        }
        _ => None,
    }
}

/// Ближайший предок-запись: слой + узел записи (для кадастрового номера).
///
/// Между записью (`land_record`) и координатой (`ordinate`) стоит десяток
/// промежуточных тегов (`contours_location -> contours -> contour ->
/// entity_spatial -> spatials_elements -> spatial_element -> ordinates`),
/// поэтому слой определяем подъёмом по всем предкам.
fn record_of<'a, 'i>(node: Node<'a, 'i>) -> Option<(KptLayer, Node<'a, 'i>)> {
    for a in node.ancestors().filter(|a| a.is_element()) {
        let name = a.tag_name().name();
        let tag = name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase();
        if let Some(layer) = layer_of_tag(&tag) {
            return Some((layer, a));
        }
        // Первый же узел-запись решает слой. Иначе контуры вложенных в квартал
        // границ и ЗОУИТ «поднимались» до cadastral_block и рисовались как
        // квартал — отсюда лишние линии поверх участков.
        if tag.ends_with("_record") {
            return None;
        }
    }
    None
}

/// Узел-контейнер координат (лист дерева, внутри уже нет таких же узлов).
fn is_unit_node(n: &Node) -> bool {
    const UNIT_TAGS: [&str; 3] = ["contour", "spelement_unit", "spatial_element"];
    n.is_element() && UNIT_TAGS.contains(&n.tag_name().name())
}

/// Точка внутри «скелета» подписи (`<skel>`/`<skel_element>`).
///
/// Скелет — это линия размещения подписи, а не граница объекта. Его ординаты
/// не должны попадать в контур: именно они давали «левые» длинные линии,
/// пересекающие квартал.
fn under_skel(n: &Node) -> bool {
    n.ancestors().any(|a| {
        a.is_element() && matches!(a.tag_name().name(), "skel" | "skel_element")
    })
}

/// Слот объекта (записи) в списке `objects`, заводит новый при первом контуре.
fn object_slot(
    layer: KptLayer,
    record: Node,
    objects: &mut Vec<KptObject>,
    index: &mut Vec<(roxmltree::NodeId, usize)>,
) -> usize {
    let rid = record.id();
    match index.iter().position(|(id, _)| *id == rid) {
        Some(i) => i,
        None => {
            objects.push(KptObject { layer, cad_number: number_of(&record), rings: Vec::new() });
            index.push((rid, objects.len() - 1));
            objects.len() - 1
        }
    }
}

fn number_of(node: &Node) -> String {
    // cad_number / cadastral_number / number_record — в тексте или атрибуте.
    if let Some(v) = node
        .attribute("cad_number")
        .or_else(|| node.attribute("cadastral_number"))
        .or_else(|| node.attribute("reg_numb_border"))
    {
        let v = v.trim();
        if !v.is_empty() {
            return v.to_string();
        }
    }
    for n in node.descendants().filter(|n| n.is_element()) {
        let t = n.tag_name().name();
        if matches!(t, "cad_number" | "cadastral_number" | "number_record" | "reg_numb_border") {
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
    // Отметки Z в КПТ обычно нет: строго 0.0, иначе в свойствах будет inf/NaN.
    Some([x, y, z.filter(|v| v.is_finite()).unwrap_or(0.0)])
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
            let text = decode_kpt_bytes(&buf);
            // В архиве может быть несколько .xml — берём самый крупный (сам КПТ).
            if xml.as_ref().map(|(s, _)| size >= *s).unwrap_or(true) {
                xml = Some((size, text));
            }
        }
        xml.map(|(_, t)| t)
            .ok_or_else(|| anyhow::anyhow!("В архиве нет .xml КПТ"))
    } else {
        let bytes = std::fs::read(path)?;
        Ok(decode_kpt_bytes(&bytes))
    }
}

/// Декодирует байты КПТ в UTF-8: снимает UTF-8 BOM, а при невалидном
/// UTF-8 декодирует как windows-1251 (выписки Росреестра часто в CP1251).
fn decode_kpt_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| windows1251_to_char(b)).collect(),
    }
}

/// Один байт windows-1251 -> Unicode.
fn windows1251_to_char(b: u8) -> char {
    const TABLE: [u16; 64] = [
        0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409,
        0x2039, 0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022,
        0x2013, 0x2014, 0xFFFD, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0,
        0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB,
        0x00AC, 0x00AD, 0x00AE, 0x0407, 0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6,
        0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457,
    ];
    let code = match b {
        0x00..=0x7F => return b as char,
        0x80..=0xBF => TABLE[(b - 0x80) as usize] as u32,
        _ => 0x0410 + (b as u32 - 0xC0),
    };
    char::from_u32(code).unwrap_or('\u{FFFD}')
}

/// Заменяет XML-декларацию на валидную и удаляет `encoding`: в выписках
/// Росреестра она часто без кавычек (`<?xml version=1.0 encoding=UTF-8?>`),
/// из-за чего строгий roxmltree падает с `expected a quote`.
fn sanitize_xml_decl(text: &str) -> String {
    let valid = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
    let Some(start) = text.find("<?xml") else { return text.to_string() };
    // Декларация допустима только в самое начало документа.
    if !text[..start].trim().is_empty() {
        return text.to_string();
    }
    match text[start..].find("?>") {
        Some(end_rel) => {
            let end = start + end_rel + 2;
            format!("{}{}", valid, &text[end..])
        }
        None => {
            // Незакрытая декларация — отбрасываем её до конца первой строки.
            let line_end = text[start..]
                .find(['\r', '\n'])
                .map(|i| start + i)
                .unwrap_or(text.len());
            format!("{}{}", valid, &text[line_end..])
        }
    }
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
    let text = sanitize_xml_decl(&read_xml_text(path, &ctx)?);
    if let Some(c) = &ctx {
        c.tick(20);
    }
    let doc = Document::parse(&text).map_err(|e| anyhow::anyhow!("XML КПТ: {e}"))?;

    // 1. Контуры по слоям: слой берём у ближайшего предка-записи, а не у самого
    //    узла с координатами. Каждый <contour>/<spatial_element> — своя полилиния,
    //    замкнутая только если первая и последняя точки совпадают.
    let units: Vec<Node> = doc
        .descendants()
        .filter(|n| is_unit_node(n))
        .filter(|n| !n.descendants().any(|d| is_unit_node(&d)))
        .collect();
    let mut objects: Vec<KptObject> = Vec::new();
    let mut index: Vec<(roxmltree::NodeId, usize)> = Vec::new();
    for unit in &units {
        let pts: Vec<[f64; 3]> = unit
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "ordinate")
            .filter(|n| !under_skel(n))
            .filter_map(|n| ordinate(&n))
            .collect();
        if pts.len() < 2 {
            continue;
        }
        // topology = 2 — внутренний контур (дырка); тег лежит в ближайшем <contour>.
        let scope = unit
            .ancestors()
            .filter(|a| a.is_element() && a.tag_name().name() == "contour")
            .next()
            .unwrap_or(*unit);
        let hole = scope
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "topology")
            .filter_map(|n| n.text())
            .any(|t| t.trim() == "2");
        let (layer, record) = record_of(*unit).unwrap_or((KptLayer::Boundary, *unit));
        let slot = object_slot(layer, record, &mut objects, &mut index);
        objects[slot].rings.push(Ring { pts, hole });
    }
    if units.is_empty() {
        // Резерв: нестандартная вложенность — группируем все <ordinate> по записи.
        for node in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "ordinate")
            .filter(|n| !under_skel(n))
        {
            let Some(p) = ordinate(&node) else { continue };
            let (layer, record) = record_of(node).unwrap_or((KptLayer::Boundary, node));
            let slot = object_slot(layer, record, &mut objects, &mut index);
            match objects[slot].rings.last_mut() {
                Some(r) => r.pts.push(p),
                None => objects[slot].rings.push(Ring { pts: vec![p], hole: false }),
            }
        }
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
    // Отметка Z по умолчанию — строго 0.0: в КПТ координаты плоские (поля <z>
    // нет), а подтяжку к подошве облака точек делает auto_align_cad_z().
    // Никаких inf/NaN: иначе Z уезжает в бесконечность и чертёж исчезает.
    let _ = z_hint;
    let z_default = 0.0f64;
    let mut layers: Vec<CadLayer> = KptLayer::ALL
        .iter()
        // «Границы» (муниципальные, населённых пунктов, ЗОУИТ) по умолчанию
        // выключены: в выписке их много, и они идут далеко за квартал.
        .map(|l| CadLayer {
            name: l.name().to_string(),
            color: l.color(),
            count: 0,
            on: *l != KptLayer::Boundary,
        })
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
                    let e = to_scene([p[0], p[1]]);
                    // Нет <z> (или он битый) — подставляем отметку облака / 0.0.
                    let z = if p[2].is_finite() { p[2] } else { z_default };
                    [e[0], e[1], z]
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
    // Импортированные координаты без поля <z> получают строго Z = 0.0, а любая
    // не-конечная компонента принудительно обнуляется (никаких inf/NaN в сцене).
    let san = |p: [f32; 3]| -> [f32; 3] {
        [
            if p[0].is_finite() { p[0] } else { 0.0 },
            if p[1].is_finite() { p[1] } else { 0.0 },
            if p[2].is_finite() { p[2] } else { 0.0 },
        ]
    };
    for l in &mut cloud.lines {
        l.start = san(l.start);
        l.end = san(l.end);
    }
    for t in &mut cloud.texts {
        t.position = san(t.position);
    }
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
