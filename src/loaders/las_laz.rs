use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use las::Read;

/// Сколько точек можем держать в памяти: половина RAM ПК.
fn ram_budget_points() -> usize {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    let total = sys.total_memory(); // байт
    let half = total / 2;
    // ~28 Б Point + ~40 Б промежуточный Sample + запас
    let per_point: u64 = 72;
    ((half / per_point) as usize).max(1_000_000)
}

struct Sample {
    pos: [f64; 3],
    color: [f32; 3],
    intensity: f32,
}

fn read_range(
    path: &Path,
    a: usize,
    b: usize,
    stride: usize,
    ctx: Option<(crate::task_guard::TaskCtx, usize)>,
) -> Result<(Vec<Sample>, [f64; 3], [f64; 3])> {
    let file = std::fs::File::open(path)?;
    let buf = std::io::BufReader::with_capacity(8 * 1024 * 1024, file);
    let mut reader = las::Reader::new(buf)?;
    reader.seek(a as u64)?;
    let expected = (((b - a) / stride.max(1)) + 1).min(2_000_000);
    let mut out = Vec::with_capacity(expected);
    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];
    let mut i = a;
    let mut last_pct = 0u8;
    for pr in reader.points() {
        if i >= b { break; }
        if let Some((ctx, total)) = &ctx {
            // Обновляем прогресс каждые 50 000 точек и при смене процента.
            let p = (crate::task_guard::pct(i, *total) as u32 * 60 / 100) as u8;
            if p >= last_pct + 1 || i % 50_000 == 0 {
                last_pct = p;
                if ctx.tick(p) { anyhow::bail!("__CANCELLED__"); }
            } else if ctx.is_cancelled() {
                anyhow::bail!("__CANCELLED__");
            }
        }
        if i % stride == 0 {
            let p = pr?;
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
        }
        i += 1;
    }
    Ok((out, mn, mx))
}

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    load_las_laz_ctx(path, None)
}

pub fn load_las_laz_ctx(path: &Path, ctx: Option<crate::task_guard::TaskCtx>) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let total = {
        let file = std::fs::File::open(path)?;
        let buf = std::io::BufReader::with_capacity(8 * 1024 * 1024, file);
        let r = las::Reader::new(buf)?;
        r.header().number_of_points() as usize
    };
    if total == 0 { cloud.recalc_bounds(); return Ok(cloud); }

    let mut max_points = ram_budget_points();
    #[cfg(target_os = "android")]
    {
        max_points = max_points.min(1_500_000);
    }
    let stride = if total > max_points { (total + max_points - 1) / max_points } else { 1 };

    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
    #[cfg(target_os = "android")]
    let threads = threads.min(2);
    let per = (total + threads - 1) / threads;

    let mut parts: Vec<(Vec<Sample>, [f64; 3], [f64; 3])> = Vec::new();
    std::thread::scope(|s| {
        let mut handles = Vec::new();
        let mut t = 0;
        while t * per < total {
            let a = t * per;
            let b = (a + per).min(total);
            let ctx = ctx.clone();
            handles.push(s.spawn(move || read_range(path, a, b, stride, ctx.map(|c| (c, total)))));
            t += 1;
        }
        for h in handles {
            match h.join() {
                Ok(Ok(part)) => parts.push(part),
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(anyhow::anyhow!("Поток чтения упал")),
            }
        }
        Ok::<_, anyhow::Error>(())
    })?;

    if let Some(c) = &ctx {
        if c.tick(65) { anyhow::bail!("__CANCELLED__"); }
    }

    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];
    let mut samples: Vec<Sample> = Vec::new();
    for (mut v, a, b) in parts {
        for k in 0..3 {
            if a[k] < mn[k] { mn[k] = a[k]; }
            if b[k] > mx[k] { mx[k] = b[k]; }
        }
        samples.append(&mut v);
    }

    let origin = [
        (mn[0] + mx[0]) * 0.5,
        (mn[1] + mx[1]) * 0.5,
        (mn[2] + mx[2]) * 0.5,
    ];
    cloud.origin = origin;

    let n = samples.len().max(1);
    let mut points = Vec::with_capacity(samples.len());
    for (idx, s) in samples.into_iter().enumerate() {
        if idx % 20_000 == 0 {
            if let Some(c) = &ctx {
                let p = 65 + (crate::task_guard::pct(idx, n) as u32 * 35 / 100) as u8;
                if c.tick(p) { anyhow::bail!("__CANCELLED__"); }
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
    Ok(cloud)
}