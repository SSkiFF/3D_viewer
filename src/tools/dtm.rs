use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use glam::Vec3;
use std::io::Write;
use std::path::Path;

pub struct Grid {
    pub nx: usize,
    pub ny: usize,
    pub cell: f32,
    pub min: [f32; 2],
}

/// Устойчивый рельеф: сетка minZ → морфологическое открытие (erosion+dilation).
/// Возвращает ground[] (NaN в пустых ячейках).
pub fn build_ground(points: &[Point], min: [f32; 3], max: [f32; 3], cell: f32) -> (Vec<f32>, Grid) {
    let nx = (((max[0] - min[0]) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max[1] - min[1]) / cell).ceil() as usize).max(1) + 1;
    let g = Grid { nx, ny, cell, min: [min[0], min[1]] };
    let mut minz = vec![f32::MAX; nx * ny];
    for p in points {
        let ix = (((p.position[0] - min[0]) / cell).floor() as usize).min(nx - 1);
        let iy = (((p.position[1] - min[1]) / cell).floor() as usize).min(ny - 1);
        let i = iy * nx + ix;
        if p.position[2] < minz[i] { minz[i] = p.position[2]; }
    }
    // erosion: минимум по окну r
    let r = 3usize;
    let mut er = vec![f32::MAX; nx * ny];
    for y in 0..ny {
        for x in 0..nx {
            let mut m = f32::MAX;
            for dy in -(r as isize)..=(r as isize) {
                for dx in -(r as isize)..=(r as isize) {
                    let xx = x as isize + dx; let yy = y as isize + dy;
                    if xx < 0 || yy < 0 || xx as usize >= nx || yy as usize >= ny { continue; }
                    let v = minz[yy as usize * nx + xx as usize];
                    if v < m { m = v; }
                }
            }
            er[y * nx + x] = m;
        }
    }
    // dilation: максимум по окну r
    let mut ground = vec![f32::NAN; nx * ny];
    for y in 0..ny {
        for x in 0..nx {
            let mut m = f32::MIN;
            for dy in -(r as isize)..=(r as isize) {
                for dx in -(r as isize)..=(r as isize) {
                    let xx = x as isize + dx; let yy = y as isize + dy;
                    if xx < 0 || yy < 0 || xx as usize >= nx || yy as usize >= ny { continue; }
                    let v = er[yy as usize * nx + xx as usize];
                    if v > m { m = v; }
                }
            }
            if m > f32::MIN { ground[y * nx + x] = m; }
        }
    }
    (ground, g)
}

pub fn cell_of(g: &Grid, x: f32, y: f32) -> usize {
    let ix = (((x - g.min[0]) / g.cell).floor() as usize).min(g.nx - 1);
    let iy = (((y - g.min[1]) / g.cell).floor() as usize).min(g.ny - 1);
    iy * g.nx + ix
}

/// Отсечь всё выше ground+height (план).
pub fn plan_cut(points: &[Point], _origin: [f64; 3], min: Vec3, max: Vec3, height: f32) -> Vec<Point> {
    let mn = [min.x, min.y, min.z];
    let mx = [max.x, max.y, max.z];
    let (ground, g) = build_ground(points, mn, mx, 0.5);
    points.iter().filter(|p| {
        let gi = cell_of(&g, p.position[0], p.position[1]);
        let gr = if ground[gi].is_nan() { mn[2] } else { ground[gi] };
        p.position[2] <= gr + height
    }).copied().collect()
}

/// Адаптивное прореживание: ячейки spacing; где перепад Z > 0.25 м (ребро/угол/стена)
/// — сохраняем ВСЕ точки, в ровных ячейках — одну (центроид).
pub fn adaptive_thin(points: &[Point], min: Vec3, max: Vec3, spacing: f32) -> Vec<Point> {
    let cell = spacing.max(0.01);
    let nx = (((max.x - min.x) / cell).ceil() as usize).max(1) + 1;
    let ny = (((max.y - min.y) / cell).ceil() as usize).max(1) + 1;
    let mut cnt = vec![0u32; nx * ny];
    let mut mnz = vec![f32::MAX; nx * ny];
    let mut mxz = vec![f32::MIN; nx * ny];
    let mut sx = vec![0f64; nx * ny];
    let mut sy = vec![0f64; nx * ny];
    let mut sz = vec![0f64; nx * ny];
    let idx = |p: &Point| -> usize {
        let ix = (((p.position[0] - min.x) / cell).floor() as usize).min(nx - 1);
        let iy = (((p.position[1] - min.y) / cell).floor() as usize).min(ny - 1);
        iy * nx + ix
    };
    for p in points {
        let i = idx(p);
        cnt[i] += 1;
        if p.position[2] < mnz[i] { mnz[i] = p.position[2]; }
        if p.position[2] > mxz[i] { mxz[i] = p.position[2]; }
        sx[i] += p.position[0] as f64; sy[i] += p.position[1] as f64; sz[i] += p.position[2] as f64;
    }
    let mut out = Vec::with_capacity(points.len() / 4);
    for p in points {
        let i = idx(p);
        let relief = mxz[i] - mnz[i];
        if relief > 0.25 {
            out.push(*p);
        } else {
            // одна точка на ячейку — ближайшая к центроиду
            let cx = sx[i] / cnt[i] as f64;
            let cy = sy[i] / cnt[i] as f64;
            let cz = sz[i] / cnt[i] as f64;
            let dx = p.position[0] as f64 - cx;
            let dy = p.position[1] as f64 - cy;
            let dz = p.position[2] as f64 - cz;
            let d2 = dx * dx + dy * dy + dz * dz;
            if d2 < 0.0001 { out.push(*p); }
        }
    }
    out
}

/// Запись LAS в указанный путь.
pub fn write_las(cloud: &PointCloud, path: &Path) -> Result<(), String> {
    use las::Write as LasWrite;
    let mut builder = las::Builder::from(las::Header::default());
    builder.version = las::Version::new(1, 2);
    builder.point_format = las::point::Format::new(3).map_err(|e| e.to_string())?;
    builder.transforms.x.offset = cloud.origin[0];
    builder.transforms.y.offset = cloud.origin[1];
    builder.transforms.z.offset = cloud.origin[2];
    builder.transforms.x.scale = 0.001;
    builder.transforms.y.scale = 0.001;
    builder.transforms.z.scale = 0.001;
    let header = builder.into_header().map_err(|e| e.to_string())?;
    let mut w = las::Writer::from_path(path, header).map_err(|e| e.to_string())?;
    for p in &cloud.points {
        let pt = las::Point {
            x: p.position[0] as f64 + cloud.origin[0],
            y: p.position[1] as f64 + cloud.origin[1],
            z: p.position[2] as f64 + cloud.origin[2],
            color: Some(las::Color {
                red: (p.color[0] * 65535.0).clamp(0.0, 65535.0) as u16,
                green: (p.color[1] * 65535.0).clamp(0.0, 65535.0) as u16,
                blue: (p.color[2] * 65535.0).clamp(0.0, 65535.0) as u16,
            }),
            ..Default::default()
        };
        w.write(pt).map_err(|e| e.to_string())?;
    }
    w.close().map_err(|e| e.to_string())?;
    Ok(())
}

/// Минимальный GeoTIFF (float32, без сжатия) с тегами ModelPixelScale/Tiepoint/GeoKeyDirectory.
pub fn write_geotiff(points: &[Point], min: Vec3, max: Vec3, res: f32, path: &Path) -> Result<(), String> {
    let w = (((max.x - min.x) / res).ceil() as usize).max(1);
    let h = (((max.y - min.y) / res).ceil() as usize).max(1);
    let n = w * h;
    let mut sum = vec![0f32; n];
    let mut cnt = vec![0u32; n];
    for p in points {
        let ix = ((p.position[0] - min.x) / res).floor();
        let iy = ((max.y - p.position[1]) / res).floor();
        if ix < 0.0 || iy < 0.0 { continue; }
        let x = ix as usize; let y = iy as usize;
        if x >= w || y >= h { continue; }
        sum[y * w + x] += p.position[2];
        cnt[y * w + x] += 1;
    }
    let nodata = -9999.0f32;
    let mut pix = vec![nodata; n];
    for i in 0..n {
        if cnt[i] > 0 { pix[i] = sum[i] / cnt[i] as f32; }
    }
    let pix_bytes: Vec<u8> = pix.iter().flat_map(|v| v.to_le_bytes()).collect();
	let scale = [res as f64, res as f64, 0.0f64];
    let tie = [0.0f64, 0.0, 0.0, min.x as f64, max.y as f64, 0.0];
    let keys: Vec<u16> = vec![1, 1, 0, 2, 1024, 0, 1, 1, 1025, 0, 1, 1];

    let pix_off = 8usize;
    let scale_off = pix_off + pix_bytes.len();
    let tie_off = scale_off + scale.len() * 8;
    let keys_off = tie_off + tie.len() * 8;
    let ifd_off = keys_off + keys.len() * 2;

    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut buf: Vec<u8> = Vec::with_capacity(ifd_off + 2 + 14 * 12 + 4);
    buf.extend_from_slice(b"II");
    buf.extend_from_slice(&42u16.to_le_bytes());
    buf.extend_from_slice(&(ifd_off as u32).to_le_bytes());
    buf.extend_from_slice(&pix_bytes);
    for v in scale { buf.extend_from_slice(&v.to_le_bytes()); }
    for v in tie { buf.extend_from_slice(&v.to_le_bytes()); }
    for v in &keys { buf.extend_from_slice(&v.to_le_bytes()); }

    let entries: Vec<(u16, u16, u32, u32)> = vec![
        (256, 3, 1, w as u32),
        (257, 3, 1, h as u32),
        (258, 3, 1, 32),
        (259, 3, 1, 1),
        (262, 3, 1, 1),
        (273, 4, 1, pix_off as u32),
        (277, 3, 1, 1),
        (278, 4, 1, h as u32),
        (279, 4, 1, pix_bytes.len() as u32),
        (284, 3, 1, 1),
        (339, 3, 1, 3),
        (33550, 12, 3, scale_off as u32),
        (33922, 12, 6, tie_off as u32),
        (34735, 3, keys.len() as u32, keys_off as u32),
    ];
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, ty, count, val) in entries {
        buf.extend_from_slice(&tag.to_le_bytes());
        buf.extend_from_slice(&ty.to_le_bytes());
        buf.extend_from_slice(&count.to_le_bytes());
        buf.extend_from_slice(&val.to_le_bytes());
    }
    buf.extend_from_slice(&0u32.to_le_bytes());
    f.write_all(&buf).map_err(|e| e.to_string())?;
    Ok(())
}

/// Экспорт точек плана в DXF (POINT).
pub fn export_plan_dxf(points: &[Point], path: &Path) -> Result<()> {
    use dxf::Drawing;
    use dxf::entities::*;
    let mut drawing = Drawing::new();
    drawing.header.version = dxf::enums::AcadVersion::R2000;
    let step = (points.len() / 200_000).max(1);
    for p in points.iter().step_by(step) {
        let mp = dxf::entities::ModelPoint::new(dxf::Point::new(
            p.position[0] as f64, p.position[1] as f64, p.position[2] as f64));
        drawing.add_entity(Entity::new(EntityType::ModelPoint(mp)));
    }
    drawing.save_file(path)?;
    Ok(())
}