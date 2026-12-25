use super::AutoPlanState;
use std::collections::{HashMap, HashSet, VecDeque};

type VKey = (i32, i32, i32);

fn vkey(p: [f32; 3], step: f32) -> VKey {
    ((p[0] / step).floor() as i32, (p[1] / step).floor() as i32, (p[2] / step).floor() as i32)
}

/// Этап 1, шаг А: воксельный фильтр точечного/воздушного шума.
/// Считает точки в вокселе и 26 соседних вокселях; меньше min_points — шум.
fn filter_noise(points: &[[f32; 3]], radius: f32, min_points: u32) -> HashSet<usize> {
    filter_noise_ctx(points, radius, min_points, None)
}

fn filter_noise_ctx(
    points: &[[f32; 3]],
    radius: f32,
    min_points: u32,
    ctx: Option<&crate::task_guard::TaskCtx>,
) -> HashSet<usize> {
    let step = radius.max(0.01);
    let r2 = step * step;
    let mut grid: HashMap<VKey, Vec<usize>> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        grid.entry(vkey(*p, step)).or_default().push(i);
    }
    let mut hidden = HashSet::new();
    for (i, p) in points.iter().enumerate() {
        if let Some(c) = ctx {
            if i % 8192 == 0 && c.is_cancelled() { return hidden; }
        }
        let (ix, iy, iz) = vkey(*p, step);
        let mut cnt = 0u32;
        'outer: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = grid.get(&(ix + dx, iy + dy, iz + dz)) {
                        for &j in bucket {
                            let q = points[j];
                            let ddx = q[0] - p[0];
                            let ddy = q[1] - p[1];
                            let ddz = q[2] - p[2];
                            if ddx * ddx + ddy * ddy + ddz * ddz <= r2 {
                                cnt += 1;
                                if cnt >= min_points { break 'outer; }
                            }
                        }
                    }
                }
            }
        }
        if cnt < min_points { hidden.insert(i); }
    }
    hidden
}

/// Этап 1, шаг Б: кластеры над землёй (автомобили, люди, временные объекты).
/// Возвращает (индексы удалённых объектных точек, число объектов).
fn filter_objects(
    points: &[[f32; 3]],
    blocked: &HashSet<usize>,
) -> (HashSet<usize>, usize) {
    if points.is_empty() { return (HashSet::new(), 0); }
    let cell = 0.5f32;

    // 2D-сетка X/Y: минимальная высота земли/пола в каждой ячейке.
    let mut ground: HashMap<(i32, i32), f32> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        if blocked.contains(&i) { continue; }
        let k = ((p[0] / cell).floor() as i32, (p[1] / cell).floor() as i32);
        let e = ground.entry(k).or_insert(f32::MAX);
        if p[2] < *e { *e = p[2]; }
    }

    // Кандидаты выше земли на 0.15 м.
    let mut cand: Vec<usize> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        if blocked.contains(&i) { continue; }
        let (cx, cy) = ((p[0] / cell).floor() as i32, (p[1] / cell).floor() as i32);
        let mut min_z = f32::MAX;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(&gz) = ground.get(&(cx + dx, cy + dy)) {
                    if gz < min_z { min_z = gz; }
                }
            }
        }
        if p[2] > min_z + 0.15 { cand.push(i); }
    }
    if cand.is_empty() { return (HashSet::new(), 0); }

    // Воксельная сетка 0.25 м и BFS по 26 соседям.
    let vox = 0.25f32;
    let mut grid: HashMap<VKey, Vec<usize>> = HashMap::new();
    for &i in &cand {
        grid.entry(vkey(points[i], vox)).or_default().push(i);
    }
    let mut visited: HashSet<usize> = HashSet::new();
    let mut removed: HashSet<usize> = HashSet::new();
    let mut objects = 0usize;

    for &start in &cand {
        if visited.contains(&start) { continue; }
        let mut comp: Vec<usize> = Vec::new();
        let mut q: VecDeque<usize> = VecDeque::new();
        visited.insert(start);
        q.push_back(start);
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        while let Some(pi) = q.pop_front() {
            let p = points[pi];
            comp.push(pi);
            for k in 0..3 {
                if p[k] < min[k] { min[k] = p[k]; }
                if p[k] > max[k] { max[k] = p[k]; }
            }
            let vk = vkey(p, vox);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(bucket) = grid.get(&(vk.0 + dx, vk.1 + dy, vk.2 + dz)) {
                            for &ni in bucket {
                                if !visited.contains(&ni) {
                                    visited.insert(ni);
                                    q.push_back(ni);
                                }
                            }
                        }
                    }
                }
            }
        }
        let w = max[0] - min[0];
        let l = max[1] - min[1];
        let h = max[2] - min[2];
        let max_dim = w.max(l).max(h);
        let area = w * l;
        if h >= 0.3 && h <= 3.0 && max_dim <= 6.5 && area <= 16.0 {
            for pi in comp { removed.insert(pi); }
            objects += 1;
        }
    }
    (removed, objects)
}

/// Применяет очистку к активному облаку. Исходные точки сохраняются в `full`,
/// поэтому сброс восстанавливает их без перезагрузки.
pub fn run_cleanup_on_active(app: &mut crate::app::App) {
    let idx = app.active;
    if idx >= app.full.len() || idx >= app.clouds.len() {
        let msg = "Нет активного облака для очистки".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg);
        return;
    }
    let pts: Vec<[f32; 3]> = app.full[idx].points.iter().map(|p| p.position).collect();
    let mut hidden: HashSet<usize> = HashSet::new();
    let mut noise_points = 0usize;
    let mut objects = 0usize;

    if app.auto_plan.cleanup.remove_air_noise {
        let noise = filter_noise(&pts, app.auto_plan.cleanup.neighbor_radius_m, app.auto_plan.cleanup.min_points);
        noise_points = noise.len();
        hidden.extend(noise);
    }
    if app.auto_plan.cleanup.remove_vehicles_people {
        let (obj, count) = filter_objects(&pts, &hidden);
        hidden.extend(obj);
        objects = count;
    }

    app.record_cleanup_undo("Очистка от шумов");
    app.auto_plan.cleanup_hidden = hidden.clone();
    app.auto_plan.cleanup_cloud = Some(idx);
    app.cleanup_hidden = hidden.clone();

    // Собираем отображение только из видимых точек; full остаётся исходным.
    let visible_pts: Vec<_> = app.full[idx].points.iter().enumerate()
        .filter(|(i, _)| !hidden.contains(i))
        .map(|(_, p)| *p)
        .collect();
    app.clouds[idx].points = visible_pts;
    app.clouds[idx].recalc_bounds();
    app.cloud_dirty = true;

    let total_hidden = hidden.len();
    let msg = format!(
        "Очищено: скрыто {} точек (шум {}, объектов {})",
        total_hidden, noise_points, objects
    );
    app.auto_plan.report(msg.clone());
    app.say(msg);
}

/// Полный сброс фильтра: возвращает все исходные точки активного облака.
pub fn reset_cleanup_on_active(app: &mut crate::app::App) {
    let idx = app.active;
    app.record_cleanup_undo("Сброс фильтра очистки");
    app.auto_plan.cleanup_hidden.clear();
    app.auto_plan.cleanup_cloud = None;
    app.cleanup_hidden.clear();
    if idx < app.full.len() && idx < app.clouds.len() {
        app.clouds[idx].points = app.full[idx].points.clone();
        app.clouds[idx].recalc_bounds();
        app.cloud_dirty = true;
    }
    let msg = "Фильтр очистки сброшен: исходные точки возвращены".to_string();
    app.auto_plan.report(msg.clone());
    app.say(msg);
}

/// Обрабатывает нажатия кнопок очистки из UI-панели.
pub fn apply_requests(app: &mut crate::app::App) {
    if app.auto_plan.request_run_cleanup {
        app.auto_plan.request_run_cleanup = false;
        start_cleanup_task(app);
    }
    if app.auto_plan.request_reset_cleanup {
        app.auto_plan.request_reset_cleanup = false;
        reset_cleanup_on_active(app);
    }
}

/// Заглушки совместимости (используются только внутренне).
#[allow(dead_code)]
pub fn run_cleanup(state: &mut AutoPlanState) -> String {
    let msg = format!(
        "Очистка: радиус {:.2} м, мин. точек {}, авто/люди {}, воздушный шум {}",
        state.cleanup.neighbor_radius_m,
        state.cleanup.min_points,
        if state.cleanup.remove_vehicles_people { "да" } else { "нет" },
        if state.cleanup.remove_air_noise { "да" } else { "нет" },
    );
    state.report(msg.clone());
    msg
}

#[allow(dead_code)]
pub fn reset_cleanup(state: &mut AutoPlanState) -> String {
    state.cleanup_hidden.clear();
    state.cleanup_cloud = None;
    let msg = "Фильтр очистки сброшен: исходные точки возвращены".to_string();
    state.report(msg.clone());
    msg
}


/// Запускает очистку активного облака в фоне с прогрессом и отменой.
pub fn start_cleanup_task(app: &mut crate::app::App) {
    let idx = app.active;
    if idx >= app.full.len() || idx >= app.clouds.len() {
        let msg = "Нет активного облака для очистки".to_string();
        app.auto_plan.report(msg.clone());
        app.say(msg);
        return;
    }
    if app.cleanup_rx.is_some() || app.task.active {
        app.say("Дождитесь завершения текущей операции...");
        return;
    }
    let pts: Vec<[f32; 3]> = app.full[idx].points.iter().map(|p| p.position).collect();
    let radius = app.auto_plan.cleanup.neighbor_radius_m;
    let min_points = app.auto_plan.cleanup.min_points;
    let rm_noise = app.auto_plan.cleanup.remove_air_noise;
    let rm_objects = app.auto_plan.cleanup.remove_vehicles_people;
    let ctx = app.task.begin("Очистка облака...");
    let (tx, rx) = std::sync::mpsc::channel();
    app.cleanup_rx = Some((idx, rx));
    std::thread::spawn(move || {
        let res: Result<(HashSet<usize>, usize, usize), String> = (|| {
            let mut hidden: HashSet<usize> = HashSet::new();
            let mut noise_points = 0usize;
            let mut objects = 0usize;
            if rm_noise {
                if ctx.tick(10) { return Err("__CANCELLED__".into()); }
                let noise = filter_noise_ctx(&pts, radius, min_points, Some(&ctx));
                if ctx.is_cancelled() { return Err("__CANCELLED__".into()); }
                noise_points = noise.len();
                hidden.extend(noise);
            }
            if rm_objects {
                if ctx.tick(55) { return Err("__CANCELLED__".into()); }
                let (obj, count) = filter_objects(&pts, &hidden);
                if ctx.is_cancelled() { return Err("__CANCELLED__".into()); }
                hidden.extend(obj);
                objects = count;
            }
            if ctx.tick(100) { return Err("__CANCELLED__".into()); }
            Ok((hidden, noise_points, objects))
        })();
        let _ = tx.send(res);
    });
}
