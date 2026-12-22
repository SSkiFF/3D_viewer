use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use las::Read;
use std::fs::File;
use std::io::{BufReader, Read as IoRead, Seek};
use std::path::Path;

/// Лимит точек в памяти на Android (2 млн).
const ANDROID_MAX_POINTS: u64 = 2_000_000;
/// Лимит точек в памяти на Windows / ПК (15 млн).
const DESKTOP_MAX_POINTS: u64 = 15_000_000;
/// Как часто обновлять прогресс-бар (в прочитанных точках).
const PROGRESS_STEP: usize = 50_000;
/// Размер буфера чтения (8 МБ).
const READ_BUF_BYTES: usize = 8 * 1024 * 1024;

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

fn read_stream<R: IoRead + Seek>(
    mut reader: las::Reader<R>,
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

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    load_las_laz_ctx(path, None)
}

pub fn load_las_laz_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    let name = path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "cloud.las".to_string());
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
    let buf = BufReader::with_capacity(READ_BUF_BYTES, file);
    let reader = las::Reader::new(buf)?;
    read_stream(reader, name, ctx)
}

#[cfg(not(unix))]
pub fn load_las_laz_fd(
    _fd: i32,
    _name: String,
    _ctx: Option<crate::task_guard::TaskCtx>,
) -> Result<PointCloud> {
    anyhow::bail!("Прямое чтение FD поддерживается только на Unix/Android")
}
