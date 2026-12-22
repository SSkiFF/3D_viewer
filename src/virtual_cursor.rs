//! Виртуальный тач-курсор со стрелкой для мобильного экрана.
//!
//! В правом нижнем углу (над Safe Area) живёт круглая шайба-держатель со
//! стрелкой-указателем у верхнего левого края. В состоянии парковки шайба
//! примагничена к углу и не мешает вращению/масштабированию сцены. Если
//! потянуть шайбу из зоны парковки — она следует за пальцем, а кончик стрелки
//! работает как курсор мыши (подсветка, координаты, клики).

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

pub const PUCK_RADIUS: f32 = 26.0;
const DOCK_RADIUS: f32 = 40.0;
const CORNER_MARGIN: f32 = 14.0;
const TAP_MAX_MS: u128 = 300;
const TAP_MAX_MOVE: f32 = 6.0;
const DOUBLE_TAP_MS: u128 = 350;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClickKind { Single, Double }

struct State {
    pos: Pos2,
    parked: bool,
    initialized: bool,
    screen: Rect,
    bottom_inset: f32,
    right_inset: f32,
    dragging_id: Option<u64>,
    drag_start: Option<(Pos2, Instant)>,
    grab_offset: Vec2,
    moved: f32,
    last_press: Option<(Pos2, Instant)>,
    last_tap: Option<Instant>,
    tap_candidate_id: Option<u64>,
    tap_candidate_start: Option<(Pos2, Instant)>,
    tap_candidate_moved: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            pos: Pos2::ZERO,
            parked: true,
            initialized: false,
            screen: Rect::NOTHING,
            bottom_inset: 0.0,
            right_inset: 0.0,
            dragging_id: None,
            drag_start: None,
            grab_offset: Vec2::ZERO,
            moved: 0.0,
            last_press: None,
            last_tap: None,
            tap_candidate_id: None,
            tap_candidate_start: None,
            tap_candidate_moved: 0.0,
        }
    }
}

static PENDING_CLICK: OnceLock<Mutex<Option<ClickKind>>> = OnceLock::new();
fn pending_click() -> &'static Mutex<Option<ClickKind>> {
    PENDING_CLICK.get_or_init(|| Mutex::new(None))
}

/// Забирает отложенный клик курсора (из egui-интеракции шайбы).
pub fn take_click() -> Option<ClickKind> {
    pending_click().lock().ok().and_then(|mut p| p.take())
}

fn state() -> &'static Mutex<State> {
    static ST: OnceLock<Mutex<State>> = OnceLock::new();
    ST.get_or_init(|| Mutex::new(State::default()))
}

/// Логический центр угловой парковки в правом нижнем углу экрана.
fn dock_center(st: &State) -> Pos2 {
    let r = PUCK_RADIUS + CORNER_MARGIN;
    Pos2::new(
        st.screen.right() - st.right_inset - r,
        st.screen.bottom() - st.bottom_inset - r,
    )
}

fn ensure_layout(st: &mut State, screen: Rect, _left_inset: f32, right_inset: f32, bottom_inset: f32) {
    st.screen = screen;
    st.right_inset = right_inset;
    st.bottom_inset = bottom_inset;
    if !st.initialized {
        st.initialized = true;
        st.parked = true;
    }
    if st.parked {
        let c = dock_center(st);
        st.pos = c;
    }
}

fn clamp_to_screen(st: &mut State, p: Pos2) {
    let pad = PUCK_RADIUS;
    let min_x = st.screen.left() + pad;
    let max_x = (st.screen.right() - pad).max(min_x);
    let min_y = st.screen.top() + pad;
    let max_y = (st.screen.bottom() - pad).max(min_y);
    st.pos = Pos2::new(p.x.clamp(min_x, max_x), p.y.clamp(min_y, max_y));
}

/// Смещение острия стрелки относительно центра шайбы (вверх-влево под 45°).
pub const TIP_OFFSET: Vec2 = Vec2::new(-22.0, -68.0);

/// Остриё стрелки в логических пикселях: шайба под пальцем, стрелка снаружи.
fn tip_of(pos: Pos2) -> Pos2 {
    Pos2::new(pos.x + TIP_OFFSET.x, pos.y + TIP_OFFSET.y)
}

/// Текущий кончик стрелки в логических координатах.
pub fn tip_pos() -> Option<Pos2> {
    let st = state().lock().ok()?;
    if !st.initialized { return None; }
    Some(tip_of(st.pos))
}

pub fn is_parked() -> bool {
    state().lock().map(|s| s.parked).unwrap_or(true)
}

/// Вывести курсор из парковки программно (на случай внешних вызовов).
pub fn undock() {
    if let Ok(mut st) = state().lock() {
        st.parked = false;
        let c = dock_center(&st);
        let p = Pos2::new(c.x - 90.0, c.y - 120.0);
        clamp_to_screen(&mut st, p);
    }
}

pub fn dock() {
    if let Ok(mut st) = state().lock() {
        st.parked = true;
        st.pos = dock_center(&st);
        st.dragging_id = None;
    }
}

pub fn is_captured(id: u64) -> bool {
    state().lock().map(|s| s.dragging_id == Some(id)).unwrap_or(false)
}

/// Начало касания в логических пикселях. Возвращает `true`, если касание
/// захвачено шайбой курсора и не должно уходить в камеру.
/// Захват проверяется строго по центру круглой шайбы (puck_center), а не по
/// острию стрелки — палец ставится прямо на кружок.
pub fn on_touch_start(id: u64, p: Pos2) -> bool {
    let Ok(mut st) = state().lock() else { return false; };
    if !st.initialized { return false; }
    let corner = dock_center(&st);
    if st.parked {
        if (p - corner).length() <= DOCK_RADIUS + PUCK_RADIUS * 0.5 {
            st.dragging_id = Some(id);
            st.drag_start = Some((p, Instant::now()));
            st.grab_offset = corner - p;
            st.moved = 0.0;
            return true;
        }
        return false;
    }
    // Курсор активен: касание по центру шайбы — тянуть/кликнуть.
    if (p - st.pos).length() <= PUCK_RADIUS + 10.0 {
        st.dragging_id = Some(id);
        st.drag_start = Some((p, Instant::now()));
        st.grab_offset = st.pos - p;
        st.moved = 0.0;
        st.tap_candidate_id = Some(id);
        st.tap_candidate_start = Some((p, Instant::now()));
        st.tap_candidate_moved = 0.0;
        return true;
    }
    // Второй палец по экрану при активном курсоре: кандидат на тап-клик,
    // но движение по-прежнему может вращать/масштабировать сцену.
    st.tap_candidate_id = Some(id);
    st.tap_candidate_start = Some((p, Instant::now()));
    st.tap_candidate_moved = 0.0;
    false
}

/// Движение касания. Возвращает `true`, если шайба перетаскивается.
pub fn on_touch_move(id: u64, p: Pos2) -> bool {
    let Ok(mut st) = state().lock() else { return false; };
    if st.tap_candidate_id == Some(id) {
        if let Some((start, _)) = st.tap_candidate_start {
            st.tap_candidate_moved = st.tap_candidate_moved.max((p - start).length());
        }
    }
    if st.dragging_id != Some(id) { return false; }
    let Some((start, _)) = st.drag_start else { return false; };
    let dist = (p - start).length();
    if st.parked {
        // Пока палец не выведен из зоны парковки — шайба стоит.
        if dist < DOCK_RADIUS * 0.6 { return true; }
        st.parked = false;
    }
    st.moved = dist;
    // Шайба держится ровно под подушечкой пальца (с сохранением точки захвата).
    let target = Pos2::new(p.x + st.grab_offset.x, p.y + st.grab_offset.y);
    clamp_to_screen(&mut st, target);
    true
}

/// Завершение касания. Возвращает клик, если распознан тап/двойной тап.
pub fn on_touch_end(id: u64, p: Pos2) -> Option<ClickKind> {
    let Ok(mut st) = state().lock() else { return None; };
    let mut click: Option<ClickKind> = None;

    // Распознавание тапа: короткое касание без заметного движения.
    if st.tap_candidate_id == Some(id) {
        if let Some((start, when)) = st.tap_candidate_start {
            let moved = st.tap_candidate_moved.max((p - start).length());
            let dt = when.elapsed().as_millis();
            if dt <= TAP_MAX_MS && moved <= TAP_MAX_MOVE {
                let now = Instant::now();
                let dbl = st.last_tap
                    .map(|t| now.duration_since(t).as_millis() <= DOUBLE_TAP_MS)
                    .unwrap_or(false);
                click = Some(if dbl { ClickKind::Double } else { ClickKind::Single });
                st.last_tap = if dbl { None } else { Some(now) };
            }
        }
        st.tap_candidate_id = None;
        st.tap_candidate_start = None;
        st.tap_candidate_moved = 0.0;
    }

    if st.dragging_id == Some(id) {
        st.dragging_id = None;
        st.drag_start = None;
        if !st.parked {
            let corner = dock_center(&st);
            if (st.pos - corner).length() <= DOCK_RADIUS {
                st.parked = true;
                st.pos = corner;
            }
        }
    }
    click
}

pub fn cancel_touch(id: u64) {
    if let Ok(mut st) = state().lock() {
        if st.dragging_id == Some(id) {
            st.dragging_id = None;
            st.drag_start = None;
            if !st.parked {
                let corner = dock_center(&st);
                if (st.pos - corner).length() <= DOCK_RADIUS {
                    st.parked = true;
                    st.pos = corner;
                }
            }
        }
        if st.tap_candidate_id == Some(id) {
            st.tap_candidate_id = None;
            st.tap_candidate_start = None;
            st.tap_candidate_moved = 0.0;
        }
    }
}

/// Перетаскивание шайбы через egui-интеракцию (для указателя/мыши).
pub fn drag_by(delta: Vec2) {
    if let Ok(mut st) = state().lock() {
        if !st.initialized { return; }
        if st.parked {
            if delta.length() < DOCK_RADIUS * 0.6 { return; }
            st.parked = false;
        }
        let target = Pos2::new(st.pos.x + delta.x, st.pos.y + delta.y);
        clamp_to_screen(&mut st, target);
    }
}

/// Отрисовка шайбы со стрелкой поверх мобильного UI.
pub fn show(ctx: &egui::Context, is_mobile: bool) {
    if !is_mobile { return; }
    let scr = ctx.screen_rect();
    let ins = crate::mobile_ui::screen_insets(ctx);
    let right_pad = ins.right.max(4.0);
    let bottom_pad = ins.bottom.max(4.0);
    {
        if let Ok(mut st) = state().lock() {
            ensure_layout(&mut st, scr, ins.left, right_pad, bottom_pad);
        }
    }
    let (pos, parked) = match state().lock() {
        Ok(st) => (st.pos, st.parked),
        Err(_) => return,
    };
    // Невидимая зона взаимодействия строго по центру круглой шайбы (64×64).
    let area_pos = pos - Vec2::splat(32.0);
    let mut drag_delta = Vec2::ZERO;
    let mut drag_stopped = false;
    egui::Area::new(egui::Id::new("virtual_cursor_puck"))
        .fixed_pos(area_pos)
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(64.0), egui::Sense::click_and_drag());
            let _ = rect;
            if resp.dragged() { drag_delta = resp.drag_delta(); }
            if resp.drag_stopped() { drag_stopped = true; }
            if !parked {
                if resp.double_clicked() {
                    if let Ok(mut p) = pending_click().lock() { *p = Some(ClickKind::Double); }
                } else if resp.clicked() {
                    if let Ok(mut p) = pending_click().lock() { *p = Some(ClickKind::Single); }
                }
            }
        });
    if drag_delta != Vec2::ZERO { drag_by(drag_delta); }
    if drag_stopped {
        if let Ok(mut st) = state().lock() {
            if !st.parked {
                let corner = dock_center(&st);
                if (st.pos - corner).length() <= DOCK_RADIUS {
                    st.parked = true;
                    st.pos = corner;
                }
            }
        }
    }
    let (pos, parked) = match state().lock() {
        Ok(st) => (st.pos, st.parked),
        Err(_) => return,
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("virtual_cursor_overlay"),
    ));
    // Круглая шайба-держатель.
    let fill = if parked {
        Color32::from_rgba_unmultiplied(35, 35, 45, 170)
    } else {
        Color32::from_rgba_unmultiplied(20, 60, 110, 190)
    };
    let border = if parked {
        Color32::from_rgba_unmultiplied(255, 255, 255, 120)
    } else {
        Color32::from_rgb(90, 200, 255)
    };
    painter.circle_filled(pos, PUCK_RADIUS, fill);
    painter.circle_stroke(pos, PUCK_RADIUS, Stroke::new(2.0_f32, border));
    // Внутренняя точка-центр.
    painter.circle_filled(pos, 4.0, border);

    // Контрастная выносная ножка от края шайбы к хвосту стрелки.
    let tip = tip_of(pos);
    let s = 1.35_f32;
    let tail = Pos2::new(tip.x + 12.0 * s, tip.y + 11.0 * s);
    let leg_end = Pos2::new(pos.x - PUCK_RADIUS * 0.45, pos.y - PUCK_RADIUS * 0.45);
    painter.line_segment([tail, leg_end], Stroke::new(4.0_f32, Color32::from_black_alpha(180)));
    painter.line_segment([tail, leg_end], Stroke::new(2.0_f32, Color32::WHITE));
    // Стрелка-указатель: остриё снаружи, хвост стыкуется с верхним левым краем шайбы.
    let pts: Vec<Pos2> = [
        (0.0, 0.0), (0.0, 16.0), (4.3, 12.0), (7.6, 19.0), (10.4, 17.7), (7.2, 11.0), (12.0, 11.0),
    ].iter().map(|(x, y)| Pos2::new(tip.x + x * s, tip.y + y * s)).collect();
    // Тёмная обводка + белая заливка для читаемости на любом фоне.
    painter.add(egui::Shape::closed_line(pts.clone(), Stroke::new(3.0_f32, Color32::from_black_alpha(200))));
    painter.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::new(1.2_f32, Color32::BLACK)));

    // Подсветка активного курсора.
    if !parked {
        painter.circle_stroke(tip, 6.0, Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(255, 230, 60, 120)));
    }
}

/// Смещение кончика стрелки относительно центра шайбы (для расчётов в runner).
pub fn tip_offset() -> Vec2 {
    TIP_OFFSET
}
