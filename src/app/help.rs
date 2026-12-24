use super::*;

/// Короткая справка (всплывающее окно)
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.show_help { return; }
    let mut open = true;
    egui::Window::new("📖 Справка")
        .open(&mut open)
        .movable(true).collapsible(true).resizable(true)
        .default_pos(egui::pos2(360.0, 140.0))
        .default_size(egui::vec2(470.0, 430.0))
        .min_width(320.0).min_height(240.0)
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
                ui.label("🔍 Лупа: 0 — вкл/позиция (8 мест), ←→ — размер, ↑↓ — зум, Shift+↑↓ — глубина");
                ui.label("Esc — закрыть окно / отменить инструмент / закрыть лупу");
                ui.separator();
                ui.strong("🔑 Лицензия и регистрация");
                if ui.button("🔑 Регистрация / ввод ключа").clicked() {
                    app.license.open();
                }
                ui.label(format!("Ключ и оплата: {}", crate::license::CONTACTS));
                ui.separator();
                ui.label(egui::RichText::new("Спасибо писать сюда").strong());
                ui.hyperlink_to(
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44",
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44");
            });
        });
    app.show_help = open;
}

/// Полная справка — весь текст инструкции
pub fn show_full(app: &mut App, ctx: &egui::Context) {
    if !app.show_full_help { return; }
    let mut open = true;
    egui::Window::new("📗 Полная справка")
        .open(&mut open)
        .movable(true).collapsible(true).resizable(true)
        .default_pos(egui::pos2(240.0, 90.0))
        .default_size(egui::vec2(720.0, 600.0))
        .min_width(420.0).min_height(300.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let h = |ui: &mut egui::Ui, s: &str| { ui.label(egui::RichText::new(s).strong().size(15.0)); };
                let sep = |ui: &mut egui::Ui| { ui.separator(); };

                h(ui, "🚀 Запуск и загрузка");
                ui.label("• 📂 Открыть — загрузить облако или CAD: LAS, LAZ, E57, TXT, DXF, DWG");
                ui.label("• Можно перетащить файл прямо в окно");
                ui.label("• Формат определяется автоматически, строится октодерево для быстрого рендера");
                sep(ui);

                h(ui, "🖱 Навигация в 3D");
                ui.label("• ЛКМ — вращение камеры");
                ui.label("• ЛКМ удержание >200 мс в режиме «Выделить» — вращение без постановки точки");
                ui.label("• ПКМ / СКМ — панорамирование");
                ui.label("• Колесо — зум (при упоре — пролёт сквозь облако)");
                ui.label("• 2×ЛКМ — центр вращения в точку под курсором");
                ui.label("• 2×СКМ — вписать облако в экран");
                ui.label("• W/S — вперёд/назад, A/D — влево/вправо, Q/E — вверх/вниз");
                ui.label("• Shift + WASD/QE — ускоренный полёт (×4)");
                ui.label("• Кнопки «Вписать», «Сверху», «Спереди», «Изо» — быстрые виды");
                sep(ui);

                h(ui, "📏 Инструменты");
                ui.label("🖱 Навигация — осмотр облака (режим по умолчанию)");
                ui.label("📏 Измерить: ЛКМ — 1-я точка, ЛКМ — 2-я точка → расстояние; ПКМ — очистить");
                ui.label("⬚ Выделить: 1) Рамка (2 клика)  2) Полилиния (ЛКМ — вершины, ПКМ — меню)");
                ui.label("   3) Загрузить DXF  4) Полилиния на карте (из ранее загруженных)");
                ui.label("   После выделения: ✂ Оставить, 🗑 Удалить, 🟢 Вырезать внутри, 🔴 Снаружи");
                ui.label("📐 Сечение: выбрать ось X/Y/H в окне профиля, ЛКМ — начало, ЛКМ — конец → профиль");
                sep(ui);

                h(ui, "🔍 Лупа");
                ui.label("• 0 — включить / переместить (8 позиций по часовой стрелке)");
                ui.label("• ← → — размер окна (5% … 20% экрана)");
                ui.label("• ↑ ↓ — зум (1× … 10×)");
                ui.label("• Shift + ↑ ↓ — глубина выборки точек (радиус 3D-сферы, 0.5 … 100 м)");
                ui.label("• Esc — закрыть лупу, выделение продолжается");
                ui.label("• Окно квадратное, жёлтый кант, красный прицел в центре");
                sep(ui);

                h(ui, "🎨 Раскраска");
                ui.label("• RGB / Яркий цвет / По высоте Z / По интенсивности / Монохром");
                ui.label("• Ползунки Яркость и Насыщенность (0.2 … 3.0)");
                sep(ui);

                h(ui, "🧱 Стены и 🏷 Классификация");
                ui.label("• 🧱 Стены — поиск плоскостей (жёлтые линии); 💾 DXF — экспорт стен");
                ui.label("• 🏷 Классификация — 8 классов; в Легенде чекбоксы видимости классов");
                sep(ui);

                h(ui, "📋 Свойства / 🗂 Легенда / 📊 Состояние / 📜 Журнал");
                ui.label("• Свойства (кнопка или F2): имя, точки, габариты, скалярные поля, сдвиг/масштаб");
                ui.label("• Легенда: цвета выделений, измерений, сечения, цели привязки");
                ui.label("• Состояние: всего/показано/недорисовано точек, CPU/RAM, классы");
                ui.label("• Журнал: все действия с временем; кнопки Очистить и Копировать");
                sep(ui);

                h(ui, "🧲 Привязка (Snap)");
                ui.label("• Вкл: клик притягивается к ближайшей точке (радиус 12 px)");
                ui.label("• Выкл: свободная точка на плоскости земли (сетка 24×24 вне габаритов)");
                ui.label("• Прицел (4 засечки, пустой центр) показывает точку привязки в 3D-виде");
                sep(ui);

                h(ui, "⌨️ Горячие клавиши");
                ui.label("• Esc — закрыть окно / отменить инструмент / закрыть лупу");
                ui.label("• F2 — Свойства   • 0 — лупа   • ←→↑↓ — параметры лупы");
                ui.label("• Shift+↑↓ — глубина лупы   • WASD/QE — полёт   • Shift — ускорение");
                sep(ui);

                h(ui, "💾 Экспорт");
                ui.label("• 💾 DXF (стены) • ПКМ по облаку → Экспорт текущего отображения (LAS/LAZ/XYZ)");
                ui.label("• 💾 Экспорт в DXF (окно профиля): точки сечения (POINT) + линии измерений (LINE)");
                sep(ui);

                ui.label(egui::RichText::new("Спасибо писать сюда").strong());
                ui.hyperlink_to(
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44",
                    "https://max.ru/join/BuCfxc_DodGMaNfUD9kDQWuounXOx7ABKS3nfNKGI44");
            });
        });
    app.show_full_help = open;
}