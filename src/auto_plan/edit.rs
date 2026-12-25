use super::AutoPlanState;
use crate::data::point_cloud::CadLine;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlanLayer {
    Walls,
    Fences,
    Stairs,
    Windows,
    Doors,
}

impl PlanLayer {
    #[allow(dead_code)]
    pub fn title(self) -> &'static str {
        match self {
            PlanLayer::Walls => "Стены",
            PlanLayer::Fences => "Заборы",
            PlanLayer::Stairs => "Лестницы",
            PlanLayer::Windows => "Окна",
            PlanLayer::Doors => "Двери",
        }
    }
    pub fn dxf_name(self) -> &'static str {
        match self {
            PlanLayer::Walls => "WALLS",
            PlanLayer::Fences => "FENCES",
            PlanLayer::Stairs => "STAIRS",
            PlanLayer::Windows => "WINDOWS",
            PlanLayer::Doors => "DOORS",
        }
    }
    pub fn aci(self) -> u32 {
        match self {
            PlanLayer::Walls => 1,
            PlanLayer::Fences => 2,
            PlanLayer::Stairs => 30,
            PlanLayer::Windows => 4,
            PlanLayer::Doors => 3,
        }
    }
    #[allow(dead_code)]
    pub fn color(self) -> [f32; 3] {
        super::layer_color(self)
    }
}

#[derive(Clone, Debug)]
pub struct PlanLine {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub layer: PlanLayer,
}

impl PlanLine {
    pub fn from_cad(c: CadLine) -> Self {
        let layer = classify_color(c.color);
        Self { start: c.start, end: c.end, layer }
    }
    pub fn to_cad(&self, color: [f32; 3]) -> CadLine {
        CadLine { start: self.start, end: self.end, color }
    }
}

fn classify_color(c: [f32; 3]) -> PlanLayer {
    let d = |a: [f32; 3]| {
        (a[0] - c[0]).powi(2) + (a[1] - c[1]).powi(2) + (a[2] - c[2]).powi(2)
    };
    let mut best = PlanLayer::Walls;
    let mut bd = f32::MAX;
    for (l, col) in [
        (PlanLayer::Walls, super::COL_WALL),
        (PlanLayer::Fences, super::COL_FENCE),
        (PlanLayer::Stairs, super::COL_STAIR),
        (PlanLayer::Windows, super::COL_WINDOW),
        (PlanLayer::Doors, super::COL_DOOR),
    ] {
        let v = d(col);
        if v < bd { bd = v; best = l; }
    }
    best
}

/// Слой и его состояние визуализации.
pub fn layer_ref(state: &AutoPlanState, layer: PlanLayer) -> &super::LayerState {
    match layer {
        PlanLayer::Walls => &state.layers.walls,
        PlanLayer::Fences => &state.layers.fences,
        PlanLayer::Stairs => &state.layers.stairs,
        PlanLayer::Windows => &state.layers.windows,
        PlanLayer::Doors => &state.layers.doors,
    }
}

#[allow(dead_code)]
pub fn layer_ref_mut(state: &mut AutoPlanState, layer: PlanLayer) -> &mut super::LayerState {
    match layer {
        PlanLayer::Walls => &mut state.layers.walls,
        PlanLayer::Fences => &mut state.layers.fences,
        PlanLayer::Stairs => &mut state.layers.stairs,
        PlanLayer::Windows => &mut state.layers.windows,
        PlanLayer::Doors => &mut state.layers.doors,
    }
}

pub fn recalc_counts(state: &mut AutoPlanState) {
    let mut counts = [0usize; 5];
    for l in &state.plan_lines {
        let k = match l.layer {
            PlanLayer::Walls => 0,
            PlanLayer::Fences => 1,
            PlanLayer::Stairs => 2,
            PlanLayer::Windows => 3,
            PlanLayer::Doors => 4,
        };
        counts[k] += 1;
    }
    state.layers.walls.count = counts[0];
    state.layers.fences.count = counts[1];
    state.layers.stairs.count = counts[2];
    state.layers.windows.count = counts[3];
    state.layers.doors.count = counts[4];
}

/// Формирует видимые линии для GPU с учётом видимости и цветов слоёв.
pub fn visible_cad_lines(state: &AutoPlanState) -> Vec<CadLine> {
    let mut out = Vec::with_capacity(state.plan_lines.len());
    for l in &state.plan_lines {
        let ls = layer_ref(state, l.layer);
        if !ls.visible { continue; }
        out.push(l.to_cad(ls.color));
    }
    out
}

/// Обновляет линии активного облака и просит рендерер перерисовать.
pub fn sync_plan(app: &mut crate::app::App, idx: usize) {
    if idx >= app.clouds.len() { return; }
    app.clouds[idx].lines = visible_cad_lines(&app.auto_plan);
    app.plan_lines_dirty = true;
}

pub fn delete_selected(app: &mut crate::app::App) {
    let Some(sel) = app.auto_plan.selected_line else {
        app.auto_plan.report("Элемент плана не выбран");
        return;
    };
    if sel >= app.auto_plan.plan_lines.len() {
        app.auto_plan.selected_line = None;
        return;
    }
    app.record_plan_lines_undo("Автоплан: удаление элемента");
    app.auto_plan.plan_lines.remove(sel);
    recalc_counts(&mut app.auto_plan);
    app.auto_plan.selected_line = None;
    let idx = app.active;
    sync_plan(app, idx);
    let msg = "Элемент плана удалён".to_string();
    app.auto_plan.report(msg.clone());
    app.say(msg);
}

pub fn clear_plan(app: &mut crate::app::App) {
    app.record_plan_lines_undo("Автоплан: очистка плана");
    app.auto_plan.plan_lines.clear();
    app.auto_plan.selected_line = None;
    recalc_counts(&mut app.auto_plan);
    let idx = app.active;
    sync_plan(app, idx);
    let msg = "Векторы плана очищены".to_string();
    app.auto_plan.report(msg.clone());
    app.say(msg);
}

/// Проекция локальной точки в экранные координаты.
fn project(app: &crate::app::App, p: [f32; 3]) -> Option<(f32, f32)> {
    let vp = glam::Mat4::from_cols_array_2d(&app.view_proj);
    let c = vp * glam::Vec4::new(p[0], p[1], p[2], 1.0);
    if c.w <= 0.0 { return None; }
    let w = app.screen_size[0];
    let h = app.screen_size[1];
    Some(((c.x / c.w * 0.5 + 0.5) * w, (1.0 - (c.y / c.w * 0.5 + 0.5)) * h))
}

fn point_seg_dist2(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-9 {
        return (px - ax).powi(2) + (py - ay).powi(2);
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0);
    let cx = ax + dx * t;
    let cy = ay + dy * t;
    (px - cx).powi(2) + (py - cy).powi(2)
}

/// Левая кнопка мыши в режиме редактирования: выбор вершины (начало перетаскивания) или отрезка.
pub fn on_click(app: &mut crate::app::App, sx: f32, sy: f32) -> bool {
    if !app.auto_plan.edit_mode { return false; }
    let mut best_vertex: Option<(f32, usize, bool)> = None;
    let mut best_line: Option<(f32, usize)> = None;
    for (i, l) in app.auto_plan.plan_lines.iter().enumerate() {
        if !layer_ref(&app.auto_plan, l.layer).visible { continue; }
        if let Some((ax, ay)) = project(app, l.start) {
            if let Some((bx, by)) = project(app, l.end) {
                let da = (sx - ax).powi(2) + (sy - ay).powi(2);
                let db = (sx - bx).powi(2) + (sy - by).powi(2);
                if da <= 100.0 && best_vertex.map(|(b, _, _)| da < b).unwrap_or(true) {
                    best_vertex = Some((da, i, true));
                }
                if db <= 100.0 && best_vertex.map(|(b, _, _)| db < b).unwrap_or(true) {
                    best_vertex = Some((db, i, false));
                }
                let dl = point_seg_dist2(sx, sy, ax, ay, bx, by);
                if dl <= 144.0 && best_line.map(|(b, _)| dl < b).unwrap_or(true) {
                    best_line = Some((dl, i));
                }
            }
        }
    }
    if let Some((_, idx, is_start)) = best_vertex {
        app.record_plan_lines_undo("Автоплан: перемещение вершины");
        app.auto_plan.selected_line = Some(idx);
        app.auto_plan.drag_vertex = Some((idx, is_start));
        let msg = format!("Перетаскивание вершины #{}", idx + 1);
        app.auto_plan.report(msg.clone());
        app.say(msg);
        return true;
    }
    if let Some((_, idx)) = best_line {
        app.auto_plan.selected_line = Some(idx);
        app.auto_plan.drag_vertex = None;
        let msg = format!("Выбран элемент #{}", idx + 1);
        app.auto_plan.report(msg.clone());
        app.say(msg);
        true
    } else {
        app.auto_plan.selected_line = None;
        app.auto_plan.drag_vertex = None;
        false
    }
}

/// Перемещение мыши: если тянем вершину — переносим её в плоскости XY с сохранением Z.
pub fn on_move(app: &mut crate::app::App, sx: f32, sy: f32) {
    let Some((idx, is_start)) = app.auto_plan.drag_vertex else { return };
    if idx >= app.auto_plan.plan_lines.len() { app.auto_plan.drag_vertex = None; return; }
    // луч через курсор на горизонтальную плоскость z вершины
    let z = if is_start { app.auto_plan.plan_lines[idx].start[2] } else { app.auto_plan.plan_lines[idx].end[2] };
    let inv = glam::Mat4::from_cols_array_2d(&app.view_proj).inverse();
    let w = app.screen_size[0].max(1.0);
    let h = app.screen_size[1].max(1.0);
    let nx = (sx / w) * 2.0 - 1.0;
    let ny = 1.0 - (sy / h) * 2.0;
    let near = inv * glam::Vec4::new(nx, ny, 0.0, 1.0);
    let far = inv * glam::Vec4::new(nx, ny, 1.0, 1.0);
    if near.w.abs() < 1e-9 || far.w.abs() < 1e-9 { return; }
    let a = glam::Vec3::new(near.x / near.w, near.y / near.w, near.z / near.w);
    let b = glam::Vec3::new(far.x / far.w, far.y / far.w, far.z / far.w);
    let d = b - a;
    if d.z.abs() < 1e-7 { return; }
    let t = (z - a.z) / d.z;
    if t <= 0.0 { return; }
    let hit = a + d * t;
    let line = &mut app.auto_plan.plan_lines[idx];
    if is_start {
        line.start[0] = hit.x;
        line.start[1] = hit.y;
    } else {
        line.end[0] = hit.x;
        line.end[1] = hit.y;
    }
    let active = app.active;
    sync_plan(app, active);
}

/// Клавиша Delete.
pub fn on_delete(app: &mut crate::app::App) {
    delete_selected(app);
}

/// Рисует узловые точки и выделение в экранных координатах поверх 3D-вида.
pub fn draw_overlay(app: &crate::app::App, ctx: &egui::Context) {
    if !app.auto_plan.edit_mode || app.auto_plan.plan_lines.is_empty() { return; }
    let mut painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("auto_plan_edit")));
    let clip = ctx.input(|i| i.screen_rect()).intersect(ctx.available_rect());
    painter.set_clip_rect(clip);
    for (i, l) in app.auto_plan.plan_lines.iter().enumerate() {
        if !layer_ref(&app.auto_plan, l.layer).visible { continue; }
        let selected = app.auto_plan.selected_line == Some(i);
        let col = if selected { egui::Color32::from_rgb(255, 80, 80) } else { egui::Color32::from_rgb(255, 230, 60) };
        for p in [l.start, l.end] {
            if let Some((x, y)) = project(app, p) {
                let r = if selected { 5.0 } else { 3.5 };
                painter.circle_filled(egui::pos2(x, y), r, col);
                painter.circle_stroke(egui::pos2(x, y), r, egui::Stroke::new(1.0_f32, egui::Color32::BLACK));
            }
        }
    }
}

pub fn apply_requests(app: &mut crate::app::App) {
    if app.auto_plan.request_sync_plan {
        app.auto_plan.request_sync_plan = false;
        let idx = app.active;
        recalc_counts(&mut app.auto_plan);
        sync_plan(app, idx);
    }
    if app.auto_plan.request_delete_selected {
        app.auto_plan.request_delete_selected = false;
        delete_selected(app);
    }
    if app.auto_plan.request_clear_plan {
        app.auto_plan.request_clear_plan = false;
        clear_plan(app);
    }
    // Синхронизация слоёв плана только когда есть распознанные/редактируемые линии плана.
    // Иначе не трогаем линии загруженных DWG/DXF (они приходят из загрузчика).
    if app.auto_plan.plan_lines.is_empty() { return; }
    let idx = app.active;
    if idx < app.clouds.len() {
        let want = visible_cad_lines(&app.auto_plan);
        let cur = &app.clouds[idx].lines;
        let differs = cur.len() != want.len() || cur.iter().zip(want.iter()).any(|(a, b)| {
            a.start != b.start || a.end != b.end || a.color != b.color
        });
        if differs { sync_plan(app, idx); }
    }
}
