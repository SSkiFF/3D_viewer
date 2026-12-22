//! Общий прогресс и отмена длительных операций (загрузка, очистка, стены,
//! сегментация, STL) + модальный диалог сохранения сцены перед выходом.
//!
//! Все фоновые задачи получают `Arc<AtomicBool>` (флаг отмены) и обновляют
//! общий `Arc<AtomicU8>` (0..=100). UI в левом нижнем углу статус-панели
//! показывает `egui::ProgressBar` с процентами и красную кнопку «Отмена».

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

/// Разделяемый между UI и рабочим потоком контекст прогресса и отмены.
#[derive(Clone)]
pub struct TaskCtx {
    percent: Arc<AtomicU8>,
    cancel: Arc<AtomicBool>,
    /// Контекст egui для фоновой перерисовки прогресс-бара из рабочего потока.
    repaint: Arc<OnceLock<egui::Context>>,
}

impl Default for TaskCtx {
    fn default() -> Self { Self::new() }
}

impl TaskCtx {
    pub fn new() -> Self {
        Self {
            percent: Arc::new(AtomicU8::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            repaint: Arc::new(OnceLock::new()),
        }
    }
    /// Привязывает egui-контекст, чтобы фоновый поток будил UI при обновлении прогресса.
    pub fn attach_repaint(&self, ctx: egui::Context) { let _ = self.repaint.set(ctx); }
    pub fn request_repaint(&self) {
        if let Some(ctx) = self.repaint.get() { ctx.request_repaint(); }
    }
    pub fn set(&self, p: u8) {
        self.percent.store(p.min(100), Ordering::Relaxed);
        self.request_repaint();
    }
    pub fn get(&self) -> u8 { self.percent.load(Ordering::Relaxed) }
    pub fn cancel(&self) { self.cancel.store(true, Ordering::Relaxed); }
    pub fn is_cancelled(&self) -> bool { self.cancel.load(Ordering::Relaxed) }
    pub fn reset(&self) {
        self.percent.store(0, Ordering::Relaxed);
        self.cancel.store(false, Ordering::Relaxed);
    }
    /// Обновляет проценты и возвращает `true`, если операцию пора прервать.
    pub fn tick(&self, p: u8) -> bool {
        self.set(p);
        self.is_cancelled()
    }
    pub fn cancelled(&self) -> bool { self.is_cancelled() }
}

impl From<Arc<AtomicBool>> for TaskCtx {
    fn from(flag: Arc<AtomicBool>) -> Self {
        Self { percent: Arc::new(AtomicU8::new(0)), cancel: flag, repaint: Arc::new(OnceLock::new()) }
    }
}

/// Состояние текущей длительной операции для UI.
#[derive(Clone, Default)]
pub struct TaskGuard {
    pub active: bool,
    /// Текст рядом с прогресс-баром, например «Построение сетки STL...»
    pub label: String,
    pub ctx: TaskCtx,
}

impl TaskGuard {
    pub fn begin(&mut self, label: impl Into<String>) -> TaskCtx {
        self.ctx = TaskCtx::new();
        self.label = label.into();
        self.active = true;
        self.ctx.clone()
    }
    pub fn finish(&mut self) {
        self.active = false;
        self.label.clear();
    }
    pub fn cancel(&mut self) { self.ctx.cancel(); }
    pub fn is_cancelled(&self) -> bool { self.ctx.is_cancelled() }
    pub fn percent(&self) -> u8 { self.ctx.get() }
}

/// Текст прогресса: «45% — Построение сетки STL...»
pub fn progress_text(percent: u8, label: &str) -> String {
    if label.is_empty() { format!("{}%", percent) } else { format!("{}% — {}", percent, label) }
}

/// Вспомогательный счётчик для разбиения тяжёлого цикла на шаги с процентами.
pub fn pct(done: usize, total: usize) -> u8 {
    if total == 0 { 100 } else { ((done.min(total) as f64 / total as f64) * 100.0).round() as u8 }
}

/// Выбор пользователя в модальном диалоге «Сохранить перед выходом?».
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExitChoice { Save, DontSave, Cancel }

/// Флаги окна подтверждения выхода.
#[derive(Default)]
pub struct ExitPrompt {
    pub open: bool,
    /// Результат нажатия пользователя (забирает runner).
    pub choice: Option<ExitChoice>,
}
