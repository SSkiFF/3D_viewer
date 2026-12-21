use crate::data::point_cloud::Point;
use crate::data::wall::WallPolyline;
use glam::Vec3;
use rayon::prelude::*;

/// Ищет стены в облаке точек и возвращает набор осевых полилиний
pub fn find_walls(points: &[Point], voxel_size: f32) -> Vec<WallPolyline> {
    find_walls_ctx(points, voxel_size, None)
}

/// Вариант с прогрессом и отменой (для фоновой задачи из UI).
pub fn find_walls_ctx(points: &[Point], voxel_size: f32, ctx: Option<crate::task_guard::TaskCtx>) -> Vec<WallPolyline> {
    if points.is_empty() {
        return Vec::new();
    }

    // 1. Воксельное даунсэмплирование для резкого ускорения работы на слабых CPU
    if let Some(c) = &ctx { c.set(5); }
    let downsampled = downsample_voxel(points, voxel_size);
    if let Some(c) = &ctx { c.set(20); }
    
    let mut walls = Vec::new();
    let remaining_points = downsampled;
    let max_walls_to_find = 5; // Ограничиваем поиск для производительности

    for _ in 0..max_walls_to_find {
        if remaining_points.len() < 50 {
            break; // Слишком мало точек для поиска следующей стены
        }

        let mut best_inliers = Vec::new();
        let mut best_normal = Vec3::ZERO;
        let max_dist = voxel_size * 0.8; // Допуск на толщину стены

        // 2. RANSAC: 300 итераций для поиска лучшей вертикальной плоскости
        for iter in 0..300 {
            if iter % 5 == 0 {
                if let Some(c) = &ctx {
                    let p = 20 + (iter as u32 * 70 / 300) as u8;
                    if c.tick(p) { return walls; }
                }
            }
            if remaining_points.len() < 3 { break; }
            
            let i1 = fastrand::usize(..remaining_points.len());
            let i2 = fastrand::usize(..remaining_points.len());
            let i3 = fastrand::usize(..remaining_points.len());
            
            if i1 == i2 || i2 == i3 || i1 == i3 { continue; }

            let p1 = Vec3::from(remaining_points[i1].position);
            let p2 = Vec3::from(remaining_points[i2].position);
            let p3 = Vec3::from(remaining_points[i3].position);

            let v1 = p2 - p1;
            let v2 = p3 - p1;
            let normal = v1.cross(v2).normalize_or_zero();

            if normal.length() < 0.01 { continue; }

            // Фильтр: стена должна быть примерно вертикальной (нормаль близка к горизонтали)
            // Предполагаем, что Z - это ось высоты (стандарт для LAS/LAZ)
            if normal.z.abs() > 0.25 { 
                continue; 
            }

            // 3. Подсчет инлайеров (параллельно через rayon для слабых машин)
            let inliers: Vec<_> = remaining_points.par_iter()
                .filter(|p| {
                    let pt = Vec3::from(p.position);
                    (pt - p1).dot(normal).abs() < max_dist
                })
                .copied()
                .collect();

            if inliers.len() > best_inliers.len() {
                best_inliers = inliers;
                best_normal = normal;
            }
        }

        // Если нашли значимую стену (минимум 30 точек после даунсэмплинга)
        if best_inliers.len() > 30 {
            let wall = extract_polyline(&best_inliers, best_normal);
            walls.push(wall);

            // Удаляем найденные точки из дальнейшего поиска (упрощенно: оставляем только аутлайеры)
            // Для скорости просто прерываем цикл после 1-2 стен в этой базовой версии, 
            // либо можно реализовать удаление. Оставим поиск 1 главной стены для стабильности.
            break; 
        } else {
            break;
        }
    }

    if let Some(c) = &ctx { c.set(100); }
    walls
}

/// Быстрое воксельное даунсэмплирование
fn downsample_voxel(points: &[Point], voxel_size: f32) -> Vec<Point> {
    let mut grid = std::collections::HashMap::new();
    
    for p in points {
        let x = (p.position[0] / voxel_size).round() as i32;
        let y = (p.position[1] / voxel_size).round() as i32;
        let z = (p.position[2] / voxel_size).round() as i32;
        
        grid.entry((x, y, z))
            .and_modify(|e: &mut Point| {
                e.position[0] = (e.position[0] + p.position[0]) * 0.5;
                e.position[1] = (e.position[1] + p.position[1]) * 0.5;
                e.position[2] = (e.position[2] + p.position[2]) * 0.5;
            })
            .or_insert(*p);
    }
    
    grid.into_values().collect()
}

/// Строит осевую полилинию по точкам стены
fn extract_polyline(inliers: &[Point], normal: Vec3) -> WallPolyline {
    let up = Vec3::Z; // Ось высоты
    let direction = normal.cross(up).normalize(); // Направление стены (перпендикулярно нормали и вертикали)

    let mut sum_pos = Vec3::ZERO;
    let mut sum_z = 0.0;
    let mut min_proj = f32::MAX;
    let mut max_proj = f32::MIN;

    for p in inliers {
        let pos = Vec3::from(p.position);
        sum_pos += pos;
        sum_z += pos.z;
        
        let proj = pos.dot(direction);
        if proj < min_proj { min_proj = proj; }
        if proj > max_proj { max_proj = proj; }
    }

    let count = inliers.len() as f32;
    let center = sum_pos / count;
    let avg_z = sum_z / count;

    // Ортогональный центр (смещение линии к центру масс стены)
    let ortho_center = center - direction * center.dot(direction);
    
    let start = ortho_center + direction * min_proj;
    let end = ortho_center + direction * max_proj;

    WallPolyline {
        start,
        end,
        avg_z,
        point_count: inliers.len(),
    }
}