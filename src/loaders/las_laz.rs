use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use las::Read;
use std::fs::File;
use std::io::{BufReader, Read as IoRead, Seek, SeekFrom};
use std::path::Path;

/// Лимит точек в памяти на Android (2 млн).
const ANDROID_MAX_POINTS: u64 = 2_000_000;
/// Лимит точек в памяти на Windows / ПК (15 млн).
const DESKTOP_MAX_POINTS: u64 = 15_000_000;
/// Как часто обновлять прогресс-бар (в прочитанных точках).
const PROGRESS_STEP: usize = 50_000;
/// Размер буфера чтения (8 МБ).
const READ_BUF_BYTES: usize = 16 * 1024 * 1024;

fn max_points_in_memory() -> u64 {
    #[cfg(target_os = "android")]
    {
        ANDROID_MAX_POINTS
    }
    #[cfg(not(target_os = "android"))]
    {
        DESKTOP_MAX_POINTS
    }
}

struct Sample {
    pos: [f64; 3],
    color: [f32; 3],
    intensity: f32,
}

fn read_stream(
    mut reader: las::Reader<'_>,
    name: String,
    ctx: Option<crate::task_guard::TaskCtx>,
) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(name);
    let total = reader.header().number_of_points() as usize;
    cloud.source_total_points = total;
    if total == 0 { cloud.recalc_bounds(); return Ok(cloud); }

    let limit = max_points_in_memory();
    let stride = (total as u64 / limit).max(1) as usize;

    // Заранее выделяем память строго под итоговое число сохраняемых точек.
    let mut out: Vec<Sample> = Vec::with_capacity((total / stride) + 1);
    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];

    let mut i = 0usize;
    for pr in reader.points() {
        if i >= total { break; }
        if i % PROGRESS_STEP == 0 {
            if let Some(c) = &ctx {
                let p = (crate::task_guard::pct(i, total) as u32).min(99) as u8;
                if c.tick(p) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        let p = pr?;
        if i % stride != 0 {
            i += 1;
            continue;
        }
        let pos = [p.x, p.y, p.z];
        for k in 0..3 {
            if pos[k] < mn[k] { mn[k] = pos[k]; }
            if pos[k] > mx[k] { mx[k] = pos[k]; }
        }
        let color = if let Some(c) = p.color {
            let max_val = c.red.max(c.green).max(c.blue);
            let scale = if max_val < 1024 { 255.0 } else { 65535.0 };
            [c.red as f32 / scale, c.green as f32 / scale, c.blue as f32 / scale]
        } else {
            [0.8, 0.8, 0.8]
        };
        out.push(Sample { pos, color, intensity: p.intensity as f32 / 65535.0 });
        i += 1;
    }

    if out.is_empty() {
        cloud.recalc_bounds();
        if let Some(c) = &ctx { c.tick(100); }
        return Ok(cloud);
    }

    let origin = [
        (mn[0] + mx[0]) * 0.5,
        (mn[1] + mx[1]) * 0.5,
        (mn[2] + mx[2]) * 0.5,
    ];
    cloud.origin = origin;

    let saved_len = out.len();
    let mut points = Vec::with_capacity(saved_len);
    for (idx, s) in out.into_iter().enumerate() {
        if idx % PROGRESS_STEP == 0 {
            if let Some(c) = &ctx {
                let p = (90 + (crate::task_guard::pct(idx, saved_len) as u32 * 10 / 100)) as u8;
                if c.tick(p.min(99)) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        points.push(Point {
            position: [
                (s.pos[0] - origin[0]) as f32,
                (s.pos[1] - origin[1]) as f32,
                (s.pos[2] - origin[2]) as f32,
            ],
            color: s.color,
            intensity: s.intensity,
        });
    }
    cloud.points = points;
    cloud.recalc_bounds();
    if let Some(c) = &ctx { c.tick(100); }
    Ok(cloud)
}


/// Быстрое чтение несжатого LAS: блоками по 50 000 точек сырыми байтами,
/// декодирование X/Y/Z и R/G/B напрямую из среза без накладных расходов las-итератора.
fn try_read_raw_las(
    mut file: File,
    name: String,
    ctx: Option<crate::task_guard::TaskCtx>,
) -> Result<Option<PointCloud>> {
    let file_len = file.metadata()?.len();
    let mut head = [0u8; 375];
    let hn = IoRead::read(&mut file, &mut head)?;
    if hn < 227 || &head[0..4] != b"LASF" { return Ok(None); }
    let fmt_byte = head[104];
    // Сжатые LAZ помечают старшие биты формата — уходим на общий путь.
    if fmt_byte & 0xC0 != 0 { return Ok(None); }
    let point_format = fmt_byte & 0x3F;
    if point_format > 10 { return Ok(None); }
    let rec_len = u16::from_le_bytes([head[105], head[106]]) as usize;
    if rec_len < 20 { return Ok(None); }
    let offset_to_points = u32::from_le_bytes([head[96], head[97], head[98], head[99]]) as u64;
    let legacy_count = u32::from_le_bytes([head[107], head[108], head[109], head[110]]) as u64;
    let version_minor = head[25];
    let count_14 = if version_minor >= 4 && hn >= 255 {
        u64::from_le_bytes([head[247], head[248], head[249], head[250],
                            head[251], head[252], head[253], head[254]])
    } else { 0 };
    let total_u64 = if count_14 > 0 { count_14 } else { legacy_count };
    let total = total_u64 as usize;
    let f64_at = |off: usize| -> f64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&head[off..off + 8]);
        f64::from_le_bytes(b)
    };
    let (sx, sy, sz) = (f64_at(131), f64_at(139), f64_at(147));
    let (ox, oy, oz) = (f64_at(155), f64_at(163), f64_at(171));
    let (sx, sy, sz) = (sx.abs().max(1e-12), sy.abs().max(1e-12), sz.abs().max(1e-12));

    // Смещения RGB и интенсивности по формату записи.
    let rgb_at: Option<usize> = match point_format {
        2 => Some(20),
        3 | 5 => Some(28),
        7 => Some(30),
        8 => Some(30),
        _ => None,
    };
    let intensity_at = 12usize;

    let mut cloud = PointCloud::new(name);
    cloud.source_total_points = total;
    if total == 0 { cloud.recalc_bounds(); return Ok(Some(cloud)); }
    if offset_to_points >= file_len { return Ok(None); }

    let limit = max_points_in_memory();
    let stride = (total as u64 / limit).max(1) as usize;
    file.seek(SeekFrom::Start(offset_to_points))?;

    let mut out: Vec<Sample> = Vec::with_capacity((total / stride) + 1);
    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];

    const BLOCK_POINTS: usize = 50_000;
    let mut buf: Vec<u8> = Vec::new();
    let mut read_points: usize = 0;
    let mut idx: usize = 0;
    while idx < total {
        let block = BLOCK_POINTS.min(total - idx);
        let need = block * rec_len;
        buf.resize(need, 0);
        if let Err(e) = IoRead::read_exact(&mut file, &mut buf) {
            if idx == 0 { return Err(e.into()); }
            break;
        }
        for k in 0..block {
            let gi = idx + k;
            if gi % stride != 0 { continue; }
            let b = &buf[k * rec_len..(k + 1) * rec_len];
            let xi = i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64;
            let yi = i32::from_le_bytes([b[4], b[5], b[6], b[7]]) as f64;
            let zi = i32::from_le_bytes([b[8], b[9], b[10], b[11]]) as f64;
            let pos = [xi * sx + ox, yi * sy + oy, zi * sz + oz];
            for j in 0..3 {
                if pos[j] < mn[j] { mn[j] = pos[j]; }
                if pos[j] > mx[j] { mx[j] = pos[j]; }
            }
            let color = if let Some(off) = rgb_at {
                if off + 6 <= b.len() {
                    let r = u16::from_le_bytes([b[off], b[off + 1]]);
                    let g = u16::from_le_bytes([b[off + 2], b[off + 3]]);
                    let bl = u16::from_le_bytes([b[off + 4], b[off + 5]]);
                    let max_val = r.max(g).max(bl);
                    let scale = if max_val < 1024 { 255.0 } else { 65535.0 };
                    [r as f32 / scale, g as f32 / scale, bl as f32 / scale]
                } else { [0.8, 0.8, 0.8] }
            } else { [0.8, 0.8, 0.8] };
            let intensity = u16::from_le_bytes([b[intensity_at], b[intensity_at + 1]]) as f32 / 65535.0;
            out.push(Sample { pos, color, intensity });
            read_points += 1;
        }
        idx += block;
        if let Some(c) = &ctx {
            let p = (crate::task_guard::pct(idx, total) as u32).min(99) as u8;
            if c.tick(p) { anyhow::bail!("__CANCELLED__"); }
        }
    }
    let _ = read_points;

    if out.is_empty() {
        cloud.recalc_bounds();
        if let Some(c) = &ctx { c.tick(100); }
        return Ok(Some(cloud));
    }

    let origin = [
        (mn[0] + mx[0]) * 0.5,
        (mn[1] + mx[1]) * 0.5,
        (mn[2] + mx[2]) * 0.5,
    ];
    cloud.origin = origin;
    let saved_len = out.len();
    let mut points = Vec::with_capacity(saved_len);
    for (i, s) in out.into_iter().enumerate() {
        if i % PROGRESS_STEP == 0 {
            if let Some(c) = &ctx {
                let p = (90 + (crate::task_guard::pct(i, saved_len) as u32 * 10 / 100)) as u8;
                if c.tick(p.min(99)) { anyhow::bail!("__CANCELLED__"); }
            }
        }
        points.push(Point {
            position: [
                (s.pos[0] - origin[0]) as f32,
                (s.pos[1] - origin[1]) as f32,
                (s.pos[2] - origin[2]) as f32,
            ],
            color: s.color,
            intensity: s.intensity,
        });
    }
    cloud.points = points;
    cloud.recalc_bounds();
    if let Some(c) = &ctx { c.tick(100); }
    Ok(Some(cloud))
}

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    load_las_laz_ctx(path, None)
}

pub fn load_las_laz_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    let name = path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "cloud.las".to_string());
    let file = File::open(path)?;
    // Несжатый LAS — быстрый путь сырыми блоками по 50 000 точек.
    match try_read_raw_las(file, name.clone(), ctx.clone()) {
        Ok(Some(cloud)) => return Ok(cloud),
        Ok(None) => {}
        Err(e) => {
            if e.to_string().contains("__CANCELLED__") { return Err(e); }
        }
    }
    let file = File::open(path)?;
    let buf = BufReader::with_capacity(READ_BUF_BYTES, file);
    let reader = las::Reader::new(buf)?;
    read_stream(reader, name, ctx)
}

/// Прямое чтение LAS/LAZ из системного файлового дескриптора Android (SAF)
/// без копирования во внутренний кэш.
#[cfg(unix)]
pub fn load_las_laz_fd(
    fd: i32,
    name: String,
    ctx: Option<crate::task_guard::TaskCtx>,
) -> Result<PointCloud> {
    use std::os::unix::io::FromRawFd;
    let file = unsafe { File::from_raw_fd(fd) };
    let f2 = file.try_clone()?;
    drop(file);
    match try_read_raw_las(f2, name.clone(), ctx.clone()) {
        Ok(Some(cloud)) => return Ok(cloud),
        Ok(None) => {}
        Err(e) => {
            if e.to_string().contains("__CANCELLED__") { return Err(e); }
        }
    }
    anyhow::bail!("Не удалось повторно открыть файл для LAZ-чтения")
}

#[cfg(not(unix))]
pub fn load_las_laz_fd(
    _fd: i32,
    _name: String,
    _ctx: Option<crate::task_guard::TaskCtx>,
) -> Result<PointCloud> {
    anyhow::bail!("Прямое чтение FD поддерживается только на Unix/Android")
}
