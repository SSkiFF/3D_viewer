use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;
use las::Read;

/// Максимум точек в памяти/на GPU. Большие файлы прореживаются.
const MAX_DISPLAY_POINTS: usize = 2_000_000;

struct Sample {
    pos: [f64; 3],
    color: [f32; 3],
    intensity: f32,
}

pub fn load_las_laz(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let mut reader = las::Reader::from_path(path)?;

    let total = reader.header().number_of_points() as usize;
    let compressed = reader.header().point_format().is_compressed;

    let stride = if total > MAX_DISPLAY_POINTS {
        (total + MAX_DISPLAY_POINTS - 1) / MAX_DISPLAY_POINTS
    } else {
        1
    };

    let mut samples: Vec<Sample> = Vec::with_capacity((total / stride).min(MAX_DISPLAY_POINTS) + 1);
    let mut min = [f64::MAX; 3];
    let mut max = [f64::MIN; 3];

    let mut push_sample = |p: las::Point, samples: &mut Vec<Sample>, min: &mut [f64; 3], max: &mut [f64; 3]| {
        let pos = [p.x, p.y, p.z]; // уже мировые координаты (scale/offset применены читателем)
        for k in 0..3 {
            if pos[k] < min[k] { min[k] = pos[k]; }
            if pos[k] > max[k] { max[k] = pos[k]; }
        }
        let color = if let Some(c) = p.color {
            [c.red as f32 / 65535.0, c.green as f32 / 65535.0, c.blue as f32 / 65535.0]
        } else {
            [0.8, 0.8, 0.8]
        };
        samples.push(Sample { pos, color, intensity: p.intensity as f32 / 65535.0 });
    };

    if !compressed && stride > 1 {
        // Несжатый LAS: прыгаем seek'ом, декодируем только нужные точки (очень быстро)
        let mut i: u64 = 0;
        let total_u = total as u64;
        while i < total_u {
            reader.seek(i)?;
            if let Some(pr) = reader.read() {
                push_sample(pr?, &mut samples, &mut min, &mut max);
            }
            i += stride as u64;
        }
    } else {
        // LAZ или маленький файл: последовательное чтение с прореживанием
        for (i, pr) in reader.points().enumerate() {
            if i % stride != 0 { continue; }
            push_sample(pr?, &mut samples, &mut min, &mut max);
        }
    }

    // Центр в f64, чтобы не потерять точность на больших (UTM) координатах
    let origin = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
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