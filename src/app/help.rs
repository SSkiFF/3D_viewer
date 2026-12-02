use super::*;

/// Окно «Справка»: управление, инструменты, экспорт + благодарность.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.show_help { return; }
    let mut open = true;
    egui::Window::new("📖 Справка")
        .open(&mut open)
        .movable(true)
        .collapsible(true)
        .resizable(true)
        .default_pos(egui::pos2(360.0, 140.0))
        .default_size(egui::vec2(470.0, 430.0))
        .min_width(320.0)
        .min_height(240.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.strong("Навигация");
                ui.label("ЛКМ — вращение / инструмент");
                ui.label("ПКМ/СКМ — панорама, колесо — зум/полёт");
                ui.label("2×ЛКМ — центр вращения, W/S/A/D/Q/E — полёт");
                ui.separator();
                ui.strong("Инструменты");
                ui.label("🧲 Привязка — клик по точке или свободно (плоскость земли)");
                ui.label("⬚ Выделить: рамка / полилиния / DXF / контур");
                ui.label("📐 Сечение: ось X/Y/H + ЛИНИЯ + ширина → профиль");
                ui.label("🔍 Лупа: 0 — вкл/позиция (8 мест), ←→ — размер 5–20%, ↑↓ — зум, Shift+↑↓ — глубина");
                ui.label("Esc — закрыть окно / отменить инструмент / закрыть лупу");
                ui.separator();
                ui.strong("Экспорт");
                ui.label("💾 DXF — экспорт стен в DXF");
                ui.label("💾 Экспорт в DXF (окно профиля) — точки сечения (POINT) + линии измерений (LINE)");
                ui.separator();
                ui.label(egui::RichText::new("Спасибо писать сюда").strong());
                ui.hyperlink_to(
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44",
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44");
            });
        });
    app.show_help = open;
}