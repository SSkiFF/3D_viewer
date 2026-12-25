//! Загрузка полигональных мешей: STL (binary/ASCII), OBJ, PLY (ASCII и binary LE).
//!
//! Треугольники возвращаются в координатах сцены: из f64 вычитается якорь сцены
//! (`global_offset`) до приведения к f32, как это делают остальные загрузчики.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use crate::stl_walls::mesh::Tri;

/// Загружает меш и возвращает треугольники в координатах сцены.
pub fn load_mesh_off(path: &Path, scene_offset: Option<[f64; 3]>) -> Result<Vec<Tri>, String> {
    let off = scene_offset.unwrap_or([0.0; 3]);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let mut tris = match ext.as_str() {
        "stl" => load_stl(path)?,
        "obj" => load_obj(path)?,
        "ply" => load_ply(path)?,
        _ => return Err(format!("Формат .{} не поддерживается", ext)),
    };
    if tris.is_empty() {
        return Err("В файле нет треугольников".to_string());
    }
    for t in tris.iter_mut() {
        for p in [&mut t.a, &mut t.b, &mut t.c] {
            p[0] = (p[0] as f64 - off[0]) as f32;
            p[1] = (p[1] as f64 - off[1]) as f32;
            p[2] = (p[2] as f64 - off[2]) as f32;
        }
    }
    Ok(tris)
}

fn load_stl(path: &Path) -> Result<Vec<Tri>, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|mut f| f.read_to_end(&mut data))
        .map_err(|e| format!("Ошибка чтения STL: {}", e))?;
    if data.len() < 15 {
        return Err("Файл STL слишком мал".to_string());
    }
    // Бинарный STL: 80 байт заголовка + u32 кол-во + 50 байт на треугольник.
    let bin_tris = if data.len() >= 84 {
        u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize
    } else {
        0
    };
    if data.len() == 84 + bin_tris * 50 {
        return Ok(parse_stl_binary(&data, bin_tris));
    }
    let text = String::from_utf8_lossy(&data).to_string();
    if text.trim_start().starts_with("solid") {
        let tris = parse_stl_ascii(&text);
        if !tris.is_empty() {
            return Ok(tris);
        }
    }
    if bin_tris > 0 && data.len() >= 84 + bin_tris * 50 {
        return Ok(parse_stl_binary(&data, bin_tris));
    }
    Err("Не удалось распознать STL (ни binary, ни ASCII)".to_string())
}

fn parse_stl_binary(data: &[u8], count: usize) -> Vec<Tri> {
    let mut tris = Vec::with_capacity(count);
    for i in 0..count {
        let base = 84 + i * 50 + 12; // пропускаем нормаль
        let mut v = [[0.0f32; 3]; 3];
        for k in 0..3 {
            let o = base + k * 12;
            for a in 0..3 {
                v[k][a] = f32::from_le_bytes([data[o + a * 4], data[o + a * 4 + 1], data[o + a * 4 + 2], data[o + a * 4 + 3]]);
            }
        }
        tris.push(Tri { a: v[0], b: v[1], c: v[2] });
    }
    tris
}

fn parse_stl_ascii(text: &str) -> Vec<Tri> {
    let mut tris = Vec::new();
    let mut v: Vec<[f32; 3]> = Vec::with_capacity(3);
    for line in text.lines() {
        let l = line.trim();
        if !l.starts_with("vertex") {
            if l.starts_with("endloop") && v.len() == 3 {
                tris.push(Tri { a: v[0], b: v[1], c: v[2] });
                v.clear();
            }
            continue;
        }
        let mut it = l.split_whitespace().skip(1);
        let x = it.next().and_then(|s| s.parse::<f32>().ok());
        let y = it.next().and_then(|s| s.parse::<f32>().ok());
        let z = it.next().and_then(|s| s.parse::<f32>().ok());
        if let (Some(x), Some(y), Some(z)) = (x, y, z) {
            v.push([x, y, z]);
        }
        if v.len() == 3 {
            tris.push(Tri { a: v[0], b: v[1], c: v[2] });
            v.clear();
        }
    }
    tris
}

fn load_obj(path: &Path) -> Result<Vec<Tri>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Ошибка чтения OBJ: {}", e))?;
    let reader = BufReader::new(file);
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    for line in reader.lines() {
        let line = line.map_err(|e| format!("Ошибка чтения OBJ: {}", e))?;
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') { continue; }
        let mut it = l.split_whitespace();
        match it.next() {
            Some("v") => {
                let x = it.next().and_then(|s| s.parse::<f32>().ok());
                let y = it.next().and_then(|s| s.parse::<f32>().ok());
                let z = it.next().and_then(|s| s.parse::<f32>().ok());
                if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                    verts.push([x, y, z]);
                }
            }
            Some("f") => {
                let idx: Vec<usize> = l
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|p| p.split('/').next())
                    .filter_map(|s| s.parse::<i64>().ok())
                    .map(|i| if i < 0 { verts.len() as i64 + i } else { i - 1 })
                    .filter(|i| *i >= 0)
                    .map(|i| i as usize)
                    .collect();
                // Полигоны триангулируем веером.
                for k in 1..idx.len().saturating_sub(1) {
                    if let (Some(&a), Some(&b), Some(&c)) = (verts.get(idx[0]), verts.get(idx[k]), verts.get(idx[k + 1])) {
                        tris.push(Tri { a, b, c });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(tris)
}

fn load_ply(path: &Path) -> Result<Vec<Tri>, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|mut f| f.read_to_end(&mut data))
        .map_err(|e| format!("Ошибка чтения PLY: {}", e))?;

    let text = String::from_utf8_lossy(&data);
    if !text.starts_with("ply") {
        return Err("Файл не является PLY".to_string());
    }
    let header_end = text.find("end_header").ok_or("В PLY нет end_header")?;
    let header = &text[..header_end];
    let body_start = text[header_end..]
        .find('\n')
        .map(|i| header_end + i + 1)
        .unwrap_or(data.len());

    let mut format = String::new();
    let mut n_vert = 0usize;
    let mut n_face = 0usize;
    let mut in_vertex = false;
    let mut in_face = false;
    let mut vertex_props: Vec<String> = Vec::new();
    for line in header.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("format ") {
            format = rest.split_whitespace().next().unwrap_or("").to_string();
        } else if let Some(rest) = l.strip_prefix("element ") {
            let mut it = rest.split_whitespace();
            let name = it.next().unwrap_or("");
            let count = it.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            in_vertex = name == "vertex";
            in_face = name == "face";
            if in_vertex { n_vert = count; }
            if in_face { n_face = count; }
        } else if l.starts_with("property") && in_vertex {
            let mut it = l.split_whitespace();
            let _ = it.next();
            let _ty = it.next().unwrap_or("");
            if let Some(name) = it.next() { vertex_props.push(name.to_string()); }
        }
    }
    if n_vert == 0 || n_face == 0 {
        return Err("PLY без вершин или граней".to_string());
    }
    let ix = vertex_props.iter().position(|p| p == "x");
    let iy = vertex_props.iter().position(|p| p == "y");
    let iz = vertex_props.iter().position(|p| p == "z");
    let (Some(ix), Some(iy), Some(iz)) = (ix, iy, iz) else {
        return Err("В PLY нет координат x/y/z".to_string());
    };

    if format == "ascii" {
        let body = &text[body_start..];
        let mut lines = body.lines();
        let mut verts: Vec<[f32; 3]> = Vec::with_capacity(n_vert);
        for _ in 0..n_vert {
            let Some(line) = lines.next() else { break; };
            let nums: Vec<&str> = line.split_whitespace().collect();
            let get = |i: usize| nums.get(i).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            verts.push([get(ix), get(iy), get(iz)]);
        }
        let mut tris = Vec::with_capacity(n_face);
        for _ in 0..n_face {
            let Some(line) = lines.next() else { break; };
            let nums: Vec<usize> = line.split_whitespace().filter_map(|s| s.parse::<usize>().ok()).collect();
            if nums.is_empty() { continue; }
            let cnt = nums[0];
            for k in 1..cnt.saturating_sub(1) {
                let (Some(&a), Some(&b), Some(&c)) = (verts.get(nums[0]), verts.get(nums[k]), verts.get(nums[k + 1])) else { continue; };
                tris.push(Tri { a, b, c });
            }
        }
        return Ok(tris);
    }

    if format != "binary_little_endian" {
        return Err(format!("PLY формат {} не поддерживается", format));
    }
    // Бинарный LE: все свойства считаем float32 (типичный случай для облаков/мешей).
    let stride = vertex_props.len() * 4;
    if stride == 0 { return Err("PLY без свойств вершин".to_string()); }
    let body = &data[body_start.min(data.len())..];
    let need = n_vert * stride;
    if body.len() < need {
        return Err("PLY обрезан (недостаточно данных вершин)".to_string());
    }
    let rd = |o: usize| f32::from_le_bytes([body[o], body[o + 1], body[o + 2], body[o + 3]]);
    let mut verts: Vec<[f32; 3]> = Vec::with_capacity(n_vert);
    for i in 0..n_vert {
        let o = i * stride;
        verts.push([rd(o + ix * 4), rd(o + iy * 4), rd(o + iz * 4)]);
    }
    let mut tris = Vec::with_capacity(n_face);
    let mut o = need;
    for _ in 0..n_face {
        if o >= body.len() { break; }
        let cnt = body[o] as usize;
        o += 1;
        if o + cnt * 4 > body.len() { break; }
        let mut idx = Vec::with_capacity(cnt);
        for k in 0..cnt {
            let p = o + k * 4;
            idx.push(u32::from_le_bytes([body[p], body[p + 1], body[p + 2], body[p + 3]]) as usize);
        }
        o += cnt * 4;
        for k in 1..cnt.saturating_sub(1) {
            let (Some(&a), Some(&b), Some(&c)) = (verts.get(idx[0]), verts.get(idx[k]), verts.get(idx[k + 1])) else { continue; };
            tris.push(Tri { a, b, c });
        }
    }
    Ok(tris)
}
