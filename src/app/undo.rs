//! Единая история действий (Ctrl+Z) для всех модулей редактирования.
//!
//! Снимки хранятся по возможности точечно (удалённые точки/объекты, обратные
//! преобразования), чтобы не копировать облако целиком: глубина истории
//! ограничена [`UNDO_LIMIT`] шагами.

use std::time::{Duration, Instant};

use crate::app::{App, SmoothSnapshot};
use crate::data::point_cloud::{CadLine, CadText, Point, PointCloud};
use crate::data::wall::WallPolyline;
use crate::segmentation::SegResult;

/// Предел глубины истории отмены (защита от переполнения RAM).
pub const UNDO_LIMIT: usize = 12;

/// Окно, в котором повторы одного действия (перетаскивание значения)
/// склеиваются в один шаг истории.
const COALESCE_WINDOW: Duration = Duration::from_millis(800);

/// Данные, необходимые для отката одного действия.
#[derive(Clone)]
pub enum UndoAction {
    /// Удалённые точки облака: исходный индекс и сама точка.
    Points { cloud: usize, items: Vec<(usize, Point)> },
    /// Удалённые примитивы и подписи чертежа DWG/DXF со слоями.
    Cad { cloud: usize, lines: Vec<(usize, CadLine, u16)>, texts: Vec<(usize, CadText, u16)> },
    /// Обратный сдвиг/масштаб облака: p = (p - shift) / scale.
    ShiftScale { cloud: usize, shift: [f32; 3], scale: f32 },
    /// Обратный сдвиг по Z (включая кнопку «К низу облака»).
    ZShift { cloud: usize, dz: f32, plan: bool },
    /// Прежняя юстировка чертежа (dX, dY, dZ, поворот).
    CadFix { cloud: usize, prev: [f32; 4] },
    /// Обратное преобразование привязки по точкам.
    GeorefReset,
    /// Прежние наборы скрытых очисткой точек.
    Cleanup { hidden: std::collections::HashSet<usize>, plan_hidden: std::collections::HashSet<usize> },
    /// Прежние линии плана «Автоплан».
    PlanLines { lines: Vec<crate::auto_plan::edit::PlanLine> },
    /// Прежний результат сегментации и полилинии стен.
    Seg { result: Option<SegResult>, walls: Vec<WallPolyline> },
    /// Прежняя сетка «Гладкий STL».
    Smooth(Box<SmoothSnapshot>),
}

/// Шаг истории отмены.
pub struct UndoEntry {
    pub label: String,
    pub action: UndoAction,
    pushed: Instant,
}

/// История действий с ограничением глубины.
#[derive(Default)]
pub struct UndoHistory {
    entries: Vec<UndoEntry>,
}

impl UndoHistory {
    pub fn push(&mut self, label: impl Into<String>, action: UndoAction) {
        let label = label.into();
        if let Some(last) = self.entries.last_mut() {
            if last.label == label && last.pushed.elapsed() < COALESCE_WINDOW {
                // Держим самое раннее состояние: откат вернёт значение до серии правок.
                let merged = match (&mut last.action, &action) {
                    (UndoAction::CadFix { .. }, UndoAction::CadFix { .. }) => true,
                    (UndoAction::ZShift { dz, .. }, UndoAction::ZShift { dz: add, .. }) => {
                        *dz += *add;
                        true
                    }
                    _ => false,
                };
                if merged {
                    last.pushed = Instant::now();
                    return;
                }
            }
        }
        self.entries.push(UndoEntry { label, action, pushed: Instant::now() });
        while self.entries.len() > UNDO_LIMIT {
            self.entries.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<UndoEntry> { self.entries.pop() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn last_label(&self) -> Option<&str> { self.entries.last().map(|e| e.label.as_str()) }
}

fn insert_points(c: &mut PointCloud, items: Vec<(usize, Point)>) {
    for (i, p) in items {
        let at = i.min(c.points.len());
        c.points.insert(at, p);
    }
    c.recalc_bounds();
}

fn insert_cad(
    c: &mut PointCloud,
    lines: &[(usize, CadLine, u16)],
    texts: &[(usize, CadText, u16)],
) {
    for (i, l, layer) in lines {
        let at = (*i).min(c.lines.len());
        c.lines.insert(at, *l);
        let lat = (*i).min(c.line_layers.len());
        c.line_layers.insert(lat, *layer);
    }
    for (i, t, layer) in texts {
        let at = (*i).min(c.texts.len());
        c.texts.insert(at, t.clone());
        let lat = (*i).min(c.text_layers.len());
        c.text_layers.insert(lat, *layer);
    }
    c.recalc_bounds();
}

impl App {
    /// Показывает название последнего действия для пункта меню «Отменить».
    pub fn undo_label(&self) -> Option<&str> { self.undo.last_label() }

    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }

    /// Запоминает удалённые точки облака.
    pub fn record_points_undo(&mut self, cloud: usize, items: Vec<(usize, Point)>, label: &str) {
        if items.is_empty() { return; }
        self.undo.push(label, UndoAction::Points { cloud, items });
    }

    /// Запоминает удалённые примитивы и подписи чертежа.
    pub fn record_cad_undo(
        &mut self,
        cloud: usize,
        lines: Vec<(usize, CadLine, u16)>,
        texts: Vec<(usize, CadText, u16)>,
        label: &str,
    ) {
        if lines.is_empty() && texts.is_empty() { return; }
        self.undo.push(label, UndoAction::Cad { cloud, lines, texts });
    }

    /// Запоминает обратное преобразование сдвига/масштаба.
    pub fn record_shift_undo(&mut self, cloud: usize, shift: [f32; 3], scale: f32, label: &str) {
        self.undo.push(label, UndoAction::ShiftScale { cloud, shift, scale });
    }

    /// Запоминает обратный сдвиг по Z.
    pub fn record_z_undo(&mut self, cloud: usize, dz: f32, plan: bool, label: &str) {
        if dz.abs() < 1e-9 { return; }
        self.undo.push(label, UndoAction::ZShift { cloud, dz, plan });
    }

    /// Запоминает текущую юстировку чертежа перед изменением.
    pub fn record_cad_fix_undo(&mut self, cloud: usize, label: &str) {
        let Some(c) = self.clouds.get(cloud) else { return; };
        let prev = c.cad_fix;
        self.undo.push(label, UndoAction::CadFix { cloud, prev });
    }

    /// Запоминает текущие наборы скрытых очисткой точек.
    pub fn record_cleanup_undo(&mut self, label: &str) {
        self.undo.push(
            label,
            UndoAction::Cleanup {
                hidden: self.cleanup_hidden.clone(),
                plan_hidden: self.auto_plan.cleanup_hidden.clone(),
            },
        );
    }

    /// Запоминает текущие линии плана «Автоплан».
    pub fn record_plan_lines_undo(&mut self, label: &str) {
        self.undo.push(label, UndoAction::PlanLines { lines: self.auto_plan.plan_lines.clone() });
    }

    /// Запоминает текущий результат сегментации стен.
    pub fn record_seg_undo(&mut self, label: &str) {
        self.undo.push(
            label,
            UndoAction::Seg { result: self.seg_result.clone(), walls: self.walls.clone() },
        );
    }

    /// Запоминает применение привязки по точкам (откат — обратное преобразование).
    pub fn record_georef_undo(&mut self, label: &str) {
        self.undo.push(label, UndoAction::GeorefReset);
    }

    /// Единая отмена последнего действия (Ctrl+Z).
    pub fn undo_last(&mut self) -> bool {
        let Some(entry) = self.undo.pop() else {
            self.say("История отмены пуста (Ctrl+Z)");
            return false;
        };
        let label = entry.label;
        match entry.action {
            UndoAction::Points { cloud, items } => {
                if cloud < self.full.len() {
                    let mut items = items;
                    items.sort_by_key(|(i, _)| *i);
                    for (i, _) in &items {
                        // Удаление помечало эти индексы скрытыми — снимаем пометки.
                        self.cleanup_hidden.remove(i);
                        self.auto_plan.cleanup_hidden.remove(i);
                    }
                    insert_points(&mut self.full[cloud], items);
                    self.classified = false;
                    self.classes.clear();
                    self.active = cloud;
                    self.selection.clear();
                    self.select_points.clear();
                    self.selection_dirty = true;
                    self.plan_lines_dirty = true;
                    self.rebuild_display();
                }
            }
            UndoAction::Cad { cloud, lines, texts } => {
                if cloud < self.full.len() {
                    let mut lines = lines;
                    let mut texts = texts;
                    lines.sort_by_key(|(i, _, _)| *i);
                    texts.sort_by_key(|(i, _, _)| *i);
                    insert_cad(&mut self.full[cloud], &lines, &texts);
                    if cloud < self.clouds.len() {
                        insert_cad(&mut self.clouds[cloud], &lines, &texts);
                    }
                    self.active = cloud;
                    self.cad_lines_dirty = true;
                }
            }
            UndoAction::ShiftScale { cloud, shift, scale } => {
                if scale.abs() > 1e-6 {
                    if let Some(c) = self.full.get_mut(cloud) {
                        for p in &mut c.points {
                            for a in 0..3 {
                                p.position[a] = (p.position[a] - shift[a]) / scale;
                            }
                        }
                        c.recalc_bounds();
                    }
                    self.active = cloud;
                    self.hist_key = (usize::MAX, 0);
                    self.rebuild_display();
                }
            }
            UndoAction::ZShift { cloud, dz, plan } => {
                self.shift_cloud_z(cloud, -dz, plan);
            }
            UndoAction::CadFix { cloud, prev } => {
                if let Some(c) = self.clouds.get_mut(cloud) { c.cad_fix = prev; }
                if let Some(c) = self.full.get_mut(cloud) { c.cad_fix = prev; }
                self.cad_lines_dirty = true;
            }
            UndoAction::GeorefReset => {
                if self.georef_can_reset() {
                    self.georef_reset();
                } else {
                    self.say("Привязка не применялась — откат не требуется");
                    return false;
                }
            }
            UndoAction::Cleanup { hidden, plan_hidden } => {
                self.cleanup_hidden = hidden;
                self.auto_plan.cleanup_hidden = plan_hidden;
                let idx = self.active;
                if idx < self.full.len() && idx < self.clouds.len() {
                    let pts: Vec<Point> = {
                        let hidden = &self.cleanup_hidden;
                        self.full[idx].points.iter().enumerate()
                            .filter(|(i, _)| !hidden.contains(i))
                            .map(|(_, p)| *p)
                            .collect()
                    };
                    self.clouds[idx].points = pts;
                    self.clouds[idx].recalc_bounds();
                }
                self.cloud_dirty = true;
            }
            UndoAction::PlanLines { lines } => {
                self.auto_plan.plan_lines = lines;
                self.auto_plan.selected_line = None;
                crate::auto_plan::edit::recalc_counts(&mut self.auto_plan);
                let idx = self.active;
                crate::auto_plan::edit::sync_plan(self, idx);
            }
            UndoAction::Seg { result, walls } => {
                self.seg_result = result;
                self.walls = walls;
                self.walls_dirty = true;
                self.refresh_segmentation();
            }
            UndoAction::Smooth(s) => {
                self.smooth_stl_mesh = s.stl;
                self.smooth_preview_mesh = s.world;
                self.smooth_preview_colors = s.colors;
                self.smooth_open_edges = s.open_edges;
                self.smooth_preview_ready = s.ready;
                self.wall_patches = s.patches;
                self.selected_triangles.clear();
                self.smooth_preview_dirty = true;
            }
        }
        let left = self.undo.len();
        self.say(format!("Отменено: {} (осталось шагов: {})", label, left));
        true
    }
}
