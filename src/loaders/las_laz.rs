use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use las::Read;

/// Максимум точек в памяти/на GPU. Большие файлы прореживаются.
const MAX_DISPLAY_POINTS: usize = 20_000_000;

struct Sample {
    pos: [f64; 3],
    color: [f32; 3],
    intensity: f32,
}

/// Читает диапазон [a, b) в отдельном потоке, оставляя каждую stride-ю точку.
fn read_range(path: &Path, a: usize, b: usize, stride: usize) -> Result<(Vec<Sample>, [f64; 3], [f64; 3])> {
    let mut reader = las::Reader::from_path(path)?;
    reader.seek(a as u64)?;

    let mut out = Vec::new();
    let mut mn = [f64::MAX; 3];
    let mut mx = [f64::MIN; 3];

    let mut i = a;
    for pr in reader.points() {
        if i >= b { break; }
        if i % stride == 0 {
            let p = pr?;
            let pos = [p.x, p.y, p.z]; // уже мировые координаты
            for k in 0..3 {
                if pos[k] < mn[k] { mn[k] = pos[k]; }
                if pos[k] > mx[k] { mx[k] = pos[k]; }
            }
            let color = if let Some(c) = p.color {
                [c.red as f32 / 65535.0, c.green as f32 / 65535.0, c.blue as f32 / 65535.0]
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
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());

    let total = {
        let r = las::Reader::from_path(path)?;
        r.header().number_of_points() as usize
    };
    if total == 0 {
        cloud.recalc_bounds();
        return Ok(cloud);
    }

    let stride = if total > MAX_DISPLAY_POINTS {
        (total + MAX_DISPLAY_POINTS - 1) / MAX_DISPLAY_POINTS
    } else {
        1
    };

    // Используем ВСЕ ядра системы
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
    let per = (total + threads - 1) / threads;

    let mut parts: Vec<(Vec<Sample>, [f64; 3], [f64; 3])> = Vec::new();
    std::thread::scope(|s| {
        let mut handles = Vec::new();
        let mut t = 0;
        while t * per < total {
            let a = t * per;
            let b = (a + per).min(total);
            handles.push(s.spawn(move || read_range(path, a, b, stride)));
            t += 1;
        }
        for h in handles {
            match h.join() {
                Ok(Ok(part)) => parts.push(part),
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(anyhow::anyhow!("Поток чтения завершился с ошибкой")),
            }
        }
        Ok::<_, anyhow::Error>(())
    })?;

    // Слияние + глобальные границы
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

    // Центр в f64 → нет потери точности на UTM-координатах
    let origin = [
        (mn[0] + mx[0]) * 0.5,
        (mn[1] + mx[1]) * 0.5,
        (mn[2] + mx[2]) * 0.5,
    ];

    let mut points = Vec::with_capacity(samples.len());
    for s in samples {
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