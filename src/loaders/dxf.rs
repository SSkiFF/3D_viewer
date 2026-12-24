use crate::data::point_cloud::{CadLayer, CadLine, CadText, PointCloud};
use anyhow::Result;
use std::path::Path;

struct RawLine {
    start: [f64; 3],
    end: [f64; 3],
    color: [f32; 3],
    layer: u16,
}

struct RawText {
    pos: [f64; 3],
    value: String,
    height: f64,
    color: [f32; 3],
    layer: u16,
}

fn push_line(lines: &mut Vec<RawLine>, a: [f64; 3], b: [f64; 3], color: [f32; 3], layer: u16) {
    if a.iter().chain(b.iter()).all(|v| v.is_finite())
        && (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-9
    {
        lines.push(RawLine { start: a, end: b, color, layer });
    }
}

pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    load_dxf_ctx(path, None)
}

pub fn load_dxf_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    load_dxf_ctx_off(path, ctx, None)
}

/// Загрузка DXF с якорем сцены: все координаты остаются в f64 до вычитания
/// `scene_offset`, поэтому округление f32 на X ~ 1.4 млн не даёт сдвига.
pub fn load_dxf_ctx_off(
    path: &Path,
    ctx: Option<crate::task_guard::TaskCtx>,
    scene_offset: Option<[f64; 3]>,
) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "DXF".into()));
    if let Some(c) = &ctx { c.set(10); }
    let drawing = dxf::Drawing::load_file(path).map_err(|e| anyhow::anyhow!("DXF open: {e}"))?;
    if let Some(c) = &ctx { if c.tick(25) { anyhow::bail!("__CANCELLED__"); } }

    let mut layers: Vec<CadLayer> = Vec::new();
    let mut layer_index: std::collections::HashMap<String, u16> = Default::default();
    fn layer_for(layers: &mut Vec<CadLayer>, layer_index: &mut std::collections::HashMap<String, u16>, name: &str) -> u16 {
        let key = if name.is_empty() { "0" } else { name }.to_uppercase();
        if let Some(&i) = layer_index.get(&key) { return i; }
        let idx = layers.len() as u16;
        layers.push(CadLayer { name: if name.is_empty() { "0".into() } else { name.to_string() }, color: [1.0; 3], count: 0, on: true });
        layer_index.insert(key, idx);
        idx
    }
    for l in drawing.layers() {
        let idx = layer_for(&mut layers, &mut layer_index, &l.name);
        layers[idx as usize].on = l.is_layer_on;
        if let Some(i) = l.color.index() {
            layers[idx as usize].color = aci_rgb(i);
        }
    }
    fn aci_rgb(i: u8) -> [f32; 3] {
        match i {
            1 => [1.0, 0.0, 0.0], 2 => [1.0, 1.0, 0.0], 3 => [0.0, 1.0, 0.0],
            4 => [0.0, 1.0, 1.0], 5 => [0.0, 0.0, 1.0], 6 => [1.0, 0.0, 1.0],
            7 => [1.0, 1.0, 1.0], 8 => [0.5, 0.5, 0.5], 9 => [0.75, 0.75, 0.75],
            _ => {
                let idx = i as usize;
                let hue = (((idx - 1) % 24) as f32) * 15.0;
                let band = ((idx - 1) / 24) as f32;
                let value = match band { 0.0 => 1.0, 1.0 => 0.8, 2.0 => 0.6, 3.0 => 0.5, 4.0 => 0.4, 5.0 => 0.3, 6.0 => 0.25, 7.0 => 0.2, 8.0 => 0.15, _ => 0.1 };
                let sat = if band < 4.0 { 1.0 } else if band == 4.0 { 0.8 } else if band == 5.0 { 0.6 } else { 0.4 };
                let h = (hue % 360.0) / 60.0;
                let c = value * sat;
                let x = c * (1.0 - (h % 2.0 - 1.0).abs());
                let (r1, g1, b1) = match h.floor() as i32 {
                    0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x),
                    3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x),
                };
                let m = value - c;
                [r1 + m, g1 + m, b1 + m]
            }
        }
    }
    let color_of = |c: &dxf::Color, layer_color: [f32; 3], parent: Option<[f32; 3]>| -> [f32; 3] {
        if c.is_by_layer() { return layer_color; }
        if c.is_by_block() { return parent.unwrap_or(layer_color); }
        if let Some(i) = c.index() { aci_rgb(i) } else { layer_color }
    };

    /// Точки дуги по выпуклости (bulge) между вершинами LWPOLYLINE.
    fn bulge_arc(p1: (f64, f64), p2: (f64, f64), bulge: f64, segments: usize) -> Vec<(f64, f64)> {
        let dx = p2.0 - p1.0;
        let dy = p2.1 - p1.1;
        let chord = (dx * dx + dy * dy).sqrt();
        if chord < 1e-12 || bulge.abs() < 1e-9 {
            return vec![p1, p2];
        }
        let sag = 0.5 * chord * bulge;
        let (nx, ny) = (-dy / chord, dx / chord);
        let mid = (0.5 * (p1.0 + p2.0) + nx * sag, 0.5 * (p1.1 + p2.1) + ny * sag);
        let d = 2.0 * (p1.0 * (mid.1 - p2.1) + mid.0 * (p2.1 - p1.1) + p2.0 * (p1.1 - mid.1));
        if d.abs() < 1e-12 {
            return vec![p1, p2];
        }
        let a2 = p1.0 * p1.0 + p1.1 * p1.1;
        let b2 = mid.0 * mid.0 + mid.1 * mid.1;
        let c2 = p2.0 * p2.0 + p2.1 * p2.1;
        let ux = (a2 * (mid.1 - p2.1) + b2 * (p2.1 - p1.1) + c2 * (p1.1 - mid.1)) / d;
        let uy = (a2 * (p2.0 - mid.0) + b2 * (p1.0 - p2.0) + c2 * (mid.0 - p1.0)) / d;
        let a1 = (p1.1 - uy).atan2(p1.0 - ux);
        let ae = (p2.1 - uy).atan2(p2.0 - ux);
        let r = ((p1.0 - ux).powi(2) + (p1.1 - uy).powi(2)).sqrt();
        let mut sweep = ae - a1;
        if bulge > 0.0 {
            while sweep <= 0.0 { sweep += std::f64::consts::TAU; }
        } else {
            while sweep >= 0.0 { sweep -= std::f64::consts::TAU; }
        }
        (0..=segments)
            .map(|k| {
                let a = a1 + sweep * (k as f64 / segments as f64);
                (ux + r * a.cos(), uy + r * a.sin())
            })
            .collect()
    }

    let mut raw: Vec<RawLine> = Vec::new();
    let mut texts: Vec<RawText> = Vec::new();
    fn emit_entity(
        entity: &dxf::entities::Entity, drawing: &dxf::Drawing,
        layers: &mut Vec<CadLayer>, layer_index: &mut std::collections::HashMap<String, u16>,
        raw: &mut Vec<RawLine>, texts: &mut Vec<RawText>,
        depth: usize, parent_color: Option<[f32; 3]>, tx: [f64; 2], rot: f64, scale: [f64; 2],
        color_of: &dyn Fn(&dxf::Color, [f32; 3], Option<[f32; 3]>) -> [f32; 3],
        layer_for: &dyn Fn(&mut Vec<CadLayer>, &mut std::collections::HashMap<String, u16>, &str) -> u16,
    ) {
        let layer = layer_for(layers, layer_index, &entity.common.layer);
        let layer_color = layers[layer as usize].color;
        let mut color = color_of(&entity.common.color, layer_color, parent_color);
        let tc = entity.common.color_24_bit;
        if tc != 0 {
            color = [
                ((tc >> 16) & 0xFF) as f32 / 255.0,
                ((tc >> 8) & 0xFF) as f32 / 255.0,
                (tc & 0xFF) as f32 / 255.0,
            ];
        }
        let tr = |p: &dxf::Point| -> [f64; 3] {
            let x = p.x * scale[0]; let y = p.y * scale[1];
            let (s, co) = rot.sin_cos();
            [x * co - y * s + tx[0], x * s + y * co + tx[1], p.z]
        };
        let trv = |x: f64, y: f64, z: f64| -> [f64; 3] {
            let x = x * scale[0]; let y = y * scale[1];
            let (s, co) = rot.sin_cos();
            [x * co - y * s + tx[0], x * s + y * co + tx[1], z]
        };
        match &entity.specific {
            dxf::entities::EntityType::Line(l) => push_line(raw, tr(&l.p1), tr(&l.p2), color, layer),
            dxf::entities::EntityType::LwPolyline(p) => {
                let elev = entity.common.elevation;
                // Выпуклость (bulge) вершины задаёт дугу до следующей вершины.
                let mut prev: Option<(f64, f64)> = None;
                for v in p.vertices.iter() {
                    let cur = (v.x, v.y);
                    if let Some(pr) = prev {
                        if v.bulge.abs() > 1e-9 {
                            for w in bulge_arc(pr, cur, v.bulge, 16).windows(2) {
                                push_line(raw, trv(w[0].0, w[0].1, elev), trv(w[1].0, w[1].1, elev), color, layer);
                            }
                        } else {
                            push_line(raw, trv(pr.0, pr.1, elev), trv(cur.0, cur.1, elev), color, layer);
                        }
                    }
                    prev = Some(cur);
                }
                if p.is_closed() && p.vertices.len() >= 2 {
                    let first = (p.vertices[0].x, p.vertices[0].y);
                    let last = (p.vertices[p.vertices.len() - 1].x, p.vertices[p.vertices.len() - 1].y);
                    let lb = p.vertices[p.vertices.len() - 1].bulge;
                    if lb.abs() > 1e-9 {
                        for w in bulge_arc(last, first, lb, 16).windows(2) {
                            push_line(raw, trv(w[0].0, w[0].1, elev), trv(w[1].0, w[1].1, elev), color, layer);
                        }
                    } else {
                        push_line(raw, trv(last.0, last.1, elev), trv(first.0, first.1, elev), color, layer);
                    }
                }
            }
            dxf::entities::EntityType::Polyline(p) => {
                let verts: Vec<[f64; 3]> = p.vertices().map(|v| tr(&v.location)).collect();
                for w in verts.windows(2) { push_line(raw, w[0], w[1], color, layer); }
                if p.is_closed() && verts.len() >= 2 { push_line(raw, verts[verts.len() - 1], verts[0], color, layer); }
            }
            dxf::entities::EntityType::Circle(c) => {
                for k in 0..64 {
                    let a1 = k as f64 / 64.0 * std::f64::consts::TAU;
                    let a2 = (k + 1) as f64 / 64.0 * std::f64::consts::TAU;
                    push_line(raw,
                        trv(c.center.x + a1.cos() * c.radius, c.center.y + a1.sin() * c.radius, c.center.z),
                        trv(c.center.x + a2.cos() * c.radius, c.center.y + a2.sin() * c.radius, c.center.z),
                        color, layer);
                }
            }
            dxf::entities::EntityType::Arc(a) => {
                let start_rad = a.start_angle.to_radians() + rot;
                let end_rad = a.end_angle.to_radians() + rot;
                let mut sweep = end_rad - start_rad;
                if sweep <= 0.0 { sweep += std::f64::consts::TAU; }
                for k in 0..48 {
                    let ang1 = start_rad + sweep * (k as f64 / 48.0);
                    let ang2 = start_rad + sweep * ((k + 1) as f64 / 48.0);
                    push_line(raw,
                        trv(a.center.x + ang1.cos() * a.radius, a.center.y + ang1.sin() * a.radius, a.center.z),
                        trv(a.center.x + ang2.cos() * a.radius, a.center.y + ang2.sin() * a.radius, a.center.z),
                        color, layer);
                }
            }
            dxf::entities::EntityType::ModelPoint(p) => {
                let q = tr(&p.location);
                let s = 0.15;
                push_line(raw, [q[0]-s, q[1], q[2]], [q[0]+s, q[1], q[2]], color, layer);
                push_line(raw, [q[0], q[1]-s, q[2]], [q[0], q[1]+s, q[2]], color, layer);
            }
            dxf::entities::EntityType::Text(t) => {
                texts.push(RawText { pos: tr(&t.location), value: t.value.clone(), height: t.text_height, color, layer });
            }
            dxf::entities::EntityType::MText(t) => {
                texts.push(RawText { pos: tr(&t.insertion_point), value: t.text.clone(), height: t.initial_text_height, color, layer });
            }
            dxf::entities::EntityType::Attribute(a) => {
                texts.push(RawText { pos: tr(&a.location), value: a.value.clone(), height: a.text_height, color, layer });
            }
            dxf::entities::EntityType::Solid(s) => {
                let p = [tr(&s.first_corner), tr(&s.second_corner), tr(&s.third_corner), tr(&s.fourth_corner)];
                for i in 0..4 { push_line(raw, p[i], p[(i + 1) % 4], color, layer); }
            }
            dxf::entities::EntityType::Face3D(f) => {
                let p = [tr(&f.first_corner), tr(&f.second_corner), tr(&f.third_corner), tr(&f.fourth_corner)];
                for i in 0..4 { push_line(raw, p[i], p[(i + 1) % 4], color, layer); }
            }
            dxf::entities::EntityType::Insert(ins) if depth < 4 => {
                for a in ins.attributes() {
                    if a.is_invisible() { continue; }
                    texts.push(RawText { pos: tr(&a.location), value: a.value.clone(), height: a.text_height, color, layer });
                }
                if let Some(block) = drawing.blocks().find(|b| b.name.eq_ignore_ascii_case(&ins.name)) {
                    // DXF хранит угол INSERT в ГРАДУСАХ (в DWG — в радианах).
                    let ir = ins.rotation.to_radians();
                    // Ось X инвертируется в OCS при отрицательной Z экструзии
                    // (типично (0,0,-1) по Arbitrary Axis Algorithm).
                    let flip = ins.extrusion_direction.z < 0.0;
                    let sx = scale[0] * ins.x_scale_factor * if flip { -1.0 } else { 1.0 };
                    let sy = scale[1] * ins.y_scale_factor;
                    // 1) вычитаем базовую точку блока, 2) масштаб, 3) поворот CCW, 4) вставка
                    let bx = block.base_point.x * sx;
                    let by = block.base_point.y * sy;
                    let (is, ic) = ir.sin_cos();
                    let rx = bx * ic - by * is;
                    let ry = bx * is + by * ic;
                    let (bs, bc) = (rot + ir).sin_cos();
                    let corr = [rx * bc - ry * bs, rx * bs + ry * bc];
                    let (ps, pc) = rot.sin_cos();
                    let ins_x = ins.location.x * scale[0];
                    let ins_y = ins.location.y * scale[1];
                    let child_tx = [
                        ins_x * pc - ins_y * ps + tx[0] - corr[0],
                        ins_x * ps + ins_y * pc + tx[1] - corr[1],
                    ];
                    let use_scale = [sx, sy];
                    for be in &block.entities {
                        emit_entity(be, drawing, layers, layer_index, raw, texts, depth + 1,
                            Some(color), child_tx, rot + ir, use_scale, color_of, layer_for);
                    }
                }
            }
            _ => {}
        }
    }
    let ent_total = drawing.entities().count().max(1);
    for (ent_i, entity) in drawing.entities().enumerate() {
        if ent_i % 256 == 0 {
            if let Some(c) = &ctx {
                let p = 25 + (ent_i as f64 / ent_total as f64 * 65.0) as u8;
                if c.tick(p.min(90)) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        if !entity.common.is_visible || entity.common.is_in_paper_space { continue; }
        emit_entity(entity, &drawing, &mut layers, &mut layer_index, &mut raw, &mut texts,
            0, None, [0.0, 0.0], 0.0, [1.0, 1.0], &color_of, &layer_for);
    }
    if let Some(c) = &ctx { if c.tick(95) { anyhow::bail!("__CANCELLED__"); } }

    let median = |v: &mut Vec<f64>| -> f64 {
        if v.is_empty() { return 0.0; }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[v.len() / 2]
    };
    let georef = raw.iter().any(|l| {
        l.start[0].abs() > 1000.0 || l.start[1].abs() > 1000.0 || l.end[0].abs() > 1000.0 || l.end[1].abs() > 1000.0
    });
    let mut xs: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    let mut ys: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    let mut zs: Vec<f64> = Vec::with_capacity(raw.len() * 2);
    for l in &raw {
        for p in [l.start, l.end] {
            if georef && p[0].abs() < 10.0 && p[1].abs() < 10.0 { continue; }
            xs.push(p[0]); ys.push(p[1]); zs.push(p[2]);
        }
    }
    let (mx, my, mz) = (median(&mut xs), median(&mut ys), median(&mut zs));
    raw.retain(|l| {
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
    for l in &raw { if let Some(v) = layers.get_mut(l.layer as usize) { v.count += 1; } }
    for t in &texts { if let Some(v) = layers.get_mut(t.layer as usize) { v.count += 1; } }
    if !raw.is_empty() {
        for l in &mut raw {
            l.start[2] = mz;
            l.end[2] = mz;
        }
    }
    if !texts.is_empty() {
        for t in &mut texts {
            t.pos[2] = mz;
        }
    }
    let mut origin = if raw.is_empty() {
        [0.0; 3]
    } else {
        let mut mn = [f64::MAX; 3];
        let mut mxb = [f64::MIN; 3];
        for l in &raw {
            for k in 0..3 {
                mn[k] = mn[k].min(l.start[k]).min(l.end[k]);
                mxb[k] = mxb[k].max(l.start[k]).max(l.end[k]);
            }
        }
        let (ox, oy) = if georef { (mx, my) } else { ((mn[0] + mxb[0]) * 0.5, (mn[1] + mxb[1]) * 0.5) };
        [ox, oy, (mn[2] + mxb[2]) * 0.5]
    };
    // Приоритет: якорь сцены (f64) -> $INSBASE -> центр габаритов чертежа.
    let insbase = [
        drawing.header.insertion_base.x,
        drawing.header.insertion_base.y,
        drawing.header.insertion_base.z,
    ];
    if let Some(o) = scene_offset {
        origin = o;
    } else if insbase.iter().any(|v| v.abs() > 1e-9) {
        origin = insbase;
    }
    cloud.is_cad = true;
    cloud.origin = origin;
    cloud.line_layers = raw.iter().map(|l| l.layer).collect();
    cloud.text_layers = texts.iter().map(|t| t.layer).collect();
    cloud.lines = raw.into_iter().map(|l| CadLine {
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
    cloud.recalc_bounds();
    Ok(cloud)
}
