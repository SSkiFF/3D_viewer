//! Адаптивный мобильный интерфейс (Android и узкие экраны < 750 dp).
//!
//! Вместо длинной ленты кнопок и постоянно открытых боковых панелей
//! рисуется одна узкая верхняя полоска с выпадающими меню «Файл ▾»,
//! «Вид ▾», «Инструменты ▾», «Проект / Слои ▾», «Свойства ▾».
//! Панели по умолчанию скрыты, 3D-сцена занимает почти весь экран.

use crate::app::*;
#[cfg(target_os = "android")]
use std::sync::OnceLock;

/// Порог ширины экрана (в логических пикселях), ниже которого включается мобильная раскладка.
pub const MOBILE_WIDTH: f32 = 800.0;

/// Безопасные отступы экрана (Safe Area) в логических пикселях.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScreenInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Минимальные отступы на Android: под статус-бар/вырез и под полосу навигации.
#[cfg(target_os = "android")]
const ANDROID_MIN_TOP: f32 = 38.0;
#[cfg(target_os = "android")]
const ANDROID_MIN_BOTTOM: f32 = 26.0;
#[cfg(target_os = "android")]
const ANDROID_MIN_SIDE: f32 = 16.0;

#[cfg(target_os = "android")]
static ANDROID_APP: OnceLock<winit::platform::android::activity::AndroidApp> = OnceLock::new();

/// Сохраняет `AndroidApp` для запроса системных insets (статус-бар, навигация, вырез).
#[cfg(target_os = "android")]
pub fn set_android_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID_APP.set(app);
}

/// Минимальные отступы iOS: статус-бар/вырез сверху, домашний индикатор снизу.
#[cfg(target_os = "ios")]
const IOS_MIN_TOP: f32 = 44.0;
#[cfg(target_os = "ios")]
const IOS_MIN_BOTTOM: f32 = 30.0;
#[cfg(target_os = "ios")]
const IOS_MIN_SIDE: f32 = 12.0;

/// Текущие безопасные отступы экрана.
///
/// На Android запрашивает системные insets (SystemBars + DisplayCutout) и гарантирует
/// минимум, чтобы меню не уходило под часы/камеру, а нижняя панель — под жесты.
/// На десктопе с узким окном отступы нулевые.
pub fn screen_insets(ctx: &egui::Context) -> ScreenInsets {
    if !is_mobile(ctx) {
        return ScreenInsets::default();
    }
    if !cfg!(any(target_os = "android", target_os = "ios")) {
        return ScreenInsets::default();
    }
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::activity::InsetType;
        let native_ppp = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.1);
        let mut ins = ScreenInsets::default();
        if let Some(app) = ANDROID_APP.get() {
            let mut take = |r: Option<winit::platform::android::activity::Rect>, ins: &mut ScreenInsets| {
                if let Some(r) = r {
                    let l = r.left.max(0) as f32 / native_ppp;
                    let t = r.top.max(0) as f32 / native_ppp;
                    let rr = r.right.max(0) as f32 / native_ppp;
                    let b = r.bottom.max(0) as f32 / native_ppp;
                    ins.left = ins.left.max(l);
                    ins.top = ins.top.max(t);
                    ins.right = ins.right.max(rr);
                    ins.bottom = ins.bottom.max(b);
                }
            };
            take(app.window_insets(InsetType::SystemBars), &mut ins);
            take(app.window_insets(InsetType::DisplayCutout), &mut ins);
            take(app.window_insets(InsetType::StatusBars), &mut ins);
            take(app.window_insets(InsetType::NavigationBars), &mut ins);
            // Если система не вернула insets (NativeActivity), берём разумные значения по умолчанию.
            if ins.top <= 0.0 { ins.top = ANDROID_MIN_TOP; }
            if ins.bottom <= 0.0 { ins.bottom = ANDROID_MIN_BOTTOM; }
        } else {
            ins.top = ANDROID_MIN_TOP;
            ins.bottom = ANDROID_MIN_BOTTOM;
        }
        ins.top = ins.top.max(ANDROID_MIN_TOP);
        ins.bottom = ins.bottom.max(ANDROID_MIN_BOTTOM);
        if ins.left > 0.0 { ins.left = ins.left.max(ANDROID_MIN_SIDE); }
        if ins.right > 0.0 { ins.right = ins.right.max(ANDROID_MIN_SIDE); }
        return ins;
    }
    #[cfg(target_os = "ios")]
    {
        // Safe Area iOS: вырез/статус-бар сверху и домашний индикатор снизу.
        ScreenInsets { left: IOS_MIN_SIDE, top: IOS_MIN_TOP, right: IOS_MIN_SIDE, bottom: IOS_MIN_BOTTOM }
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        ScreenInsets::default()
    }
}

/// Безопасная область для плавающих окон: с отступами под часы и полосу жестов.
pub fn window_safe_rect(ctx: &egui::Context) -> egui::Rect {
    let scr = ctx.screen_rect();
    let ins = screen_insets(ctx);
    let left = scr.left() + ins.left.max(4.0);
    let right = scr.right() - ins.right.max(4.0);
    let top = scr.top() + ins.top.max(38.0);
    let bottom = scr.bottom() - ins.bottom.max(26.0);
    if right > left + 80.0 && bottom > top + 80.0 {
        egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom))
    } else {
        scr
    }
}

/// Определяет мобильный режим: Android/iOS всегда или узкий экран.
pub fn is_mobile(ctx: &egui::Context) -> bool {
    if cfg!(any(target_os = "android", target_os = "ios")) { return true; }
    ctx.screen_rect().width() < MOBILE_WIDTH
}

/// Компактный масштаб/отступы для касания и ограниченного экрана.
pub fn apply_mobile_scale(ctx: &egui::Context) {
    let screen = ctx.screen_rect();
    // screen_rect уже поделён на текущий зум, поэтому возвращаем «незумленный»
    // размер, иначе зум считается от собственного результата и интерфейс
    // пересчитывается каждый кадр (масштаб скачет, картинка «двоится»).
    let zoom_now = ctx.zoom_factor().max(0.01);
    let short = (screen.width().min(screen.height()) * zoom_now).max(120.0);
    // На Android подгоняем масштаб по короткой стороне (примерно 400 dp),
    // на десктопе с узким окном — компактный масштаб 0.82, чтобы кнопки
    // не наползали друг на друга и не вылезали за края экрана.
    let zoom = if cfg!(any(target_os = "android", target_os = "ios")) {
        // Держим логическую ширину в портрете ~360–420 dp, без раздувания.
        (short / 390.0).clamp(0.55, 1.25)
    } else {
        0.82
    };
    ctx.set_zoom_factor(zoom);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 5.0);
        style.spacing.interact_size = egui::vec2(34.0, 22.0);
        style.spacing.window_margin = egui::Margin::same(4.0);
        style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
        style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(12.0));
        style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(15.0));
        style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(10.0));
    });
}

/// Компактная верхняя полоса с меню-«катами».
pub fn top_menu_bar(app: &mut App, ctx: &egui::Context) {
    let ins = screen_insets(ctx);
    let mut frame = egui::Frame::side_top_panel(&ctx.style());
    frame.inner_margin = egui::Margin {
        left: 8.0 + ins.left,
        right: 8.0 + ins.right,
        top: 2.0,
        bottom: 2.0,
    };
    egui::TopBottomPanel::top("mobile_top").frame(frame).show(ctx, |ui| {
        // Строго ниже часов/выреза: панель не наезжает на системный статус-бар.
        ui.add_space(ins.top.max(0.0));
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Файл ▾", |ui| {
                ui.set_min_width(190.0);
                if ui.button("📂 Открыть...").clicked() {
                    ui.close_menu();
                    crate::file_browser::open();
                }
                if ui.button("🧹 Очистить карты и выйти").clicked() {
                    ui.close_menu();
                    let _ = crate::map_tiles::cache::clear_all();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                let locked = app.license.is_locked();
                ui.add_enabled_ui(!locked, |ui| {
                if ui.button("💾 Сохранить (LAS/TXT)").clicked() {
                    ui.close_menu();
                    app.export_active();
                }
                if ui.button("💾 Экспорт стен в DXF").clicked() {
                    ui.close_menu();
                    if app.walls.is_empty() {
                        app.say("Нет стен!");
                    } else if let Some(sp) = crate::platform_io::FileDialog::new()
                        .set_file_name("walls.dxf")
                        .add_filter("DXF", &["dxf"])
                        .save_file()
                    {
                        match crate::tools::exporter::export_walls_to_dxf(&app.walls, &sp) {
                            Ok(_) => app.say("DXF сохранён"),
                            Err(e) => app.say(format!("Ошибка: {}", e)),
                        }
                    }
                }
                if ui.button("🗿 Экспорт STL (гладкий)").clicked() {
                    ui.close_menu();
                    app.show_smooth_panel = true;
                }
                ui.separator();
                if ui.button("🗑 Очистить выбранные точки").clicked() {
                    ui.close_menu();
                    app.delete_selected();
                }
                if ui.button("🧹 Очистка облака (фильтр)").clicked() {
                    ui.close_menu();
                    app.auto_plan.open = true;
                }
                }).response.on_disabled_hover_text("Доступно после активации");
            });

            ui.menu_button("Вид ▾", |ui| {
                ui.set_min_width(170.0);
                if ui.button("Вписать").clicked() { app.view_cmd = Some(ViewCmd::Fit); ui.close_menu(); }
                if ui.button("Сверху").clicked() { app.view_cmd = Some(ViewCmd::Top); ui.close_menu(); }
                if ui.button("Спереди").clicked() { app.view_cmd = Some(ViewCmd::Front); ui.close_menu(); }
                if ui.button("Изо").clicked() { app.view_cmd = Some(ViewCmd::Iso); ui.close_menu(); }
                ui.separator();
                if ui.button(if app.ortho { "Орто" } else { "Перспектива" }).clicked() {
                    app.ortho = !app.ortho;
                    ui.close_menu();
                }
                if ui.button(if app.show_legend { "Скрыть легенду" } else { "Показать легенду" }).clicked() {
                    app.show_legend = !app.show_legend;
                    ui.close_menu();
                }
                if ui.button("🎨 Раскраска").clicked() { app.show_color_menu = !app.show_color_menu; ui.close_menu(); }
            });

            ui.menu_button("Инструменты ▾", |ui| {
                ui.set_min_width(200.0);
                let locked = app.license.is_locked();
                ui.add_enabled_ui(!locked, |ui| {
                if ui.button("🧱 Стены (сегментация)").clicked() {
                    ui.close_menu();
                    app.show_segment_panel = true;
                    app.start_segmentation();
                }
                if ui.button("🗺 Авто-план").clicked() { app.auto_plan.open = !app.auto_plan.open; ui.close_menu(); }
                if ui.button("🗿 Гладкий STL").clicked() { app.show_smooth_panel = !app.show_smooth_panel; ui.close_menu(); }
                if ui.button("🧹 Очистка облака").clicked() { app.auto_plan.open = true; ui.close_menu(); }
                if ui.button("🏞 План (DTM)").clicked() { app.show_plan_window = !app.show_plan_window; ui.close_menu(); }
                if ui.button("📍 Привязать по точкам").clicked() { ui.close_menu(); app.open_georef(); }
                ui.separator();
                ui.label(egui::RichText::new("Инструмент:").weak().small());
                ui.selectable_value(&mut app.tool, Tool::Measure, "📏 Измерить");
                ui.selectable_value(&mut app.tool, Tool::Select, "⬚ Выделить");
                ui.selectable_value(&mut app.tool, Tool::Section, "📐 Сечение");
                }).response.on_disabled_hover_text("Доступно после активации");
                ui.selectable_value(&mut app.tool, Tool::Navigate, "🖱 Навигация");
                ui.checkbox(&mut app.snap_enabled, "🧲 Привязка");
                ui.separator();
                if ui.button("🤖 Авто-поворот / вид").clicked() { ui.close_menu(); }
            });

            ui.menu_button("Слои ▾", |ui| {
                app.mobile_layers_open = true;
                ui.close_menu();
            });

            ui.menu_button("Свойства ▾", |ui| {
                app.mobile_props_open = true;
                ui.close_menu();
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("🔑").on_hover_text("Лицензия").clicked() {
                    app.license.open();
                }
                if ui.small_button("❔").on_hover_text("Справка").clicked() {
                    app.show_help = !app.show_help;
                }
                if ui.small_button(if app.show_log { "📜▲" } else { "📜▼" }).clicked() {
                    app.show_log = !app.show_log;
                }
            });

            // Компактная прокручиваемая лента крупных кнопок (не перекрывает ViewCube).
            egui::ScrollArea::horizontal()
                .id_source("mobile_toolbar")
                .max_height(44.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let h = 36.0;
                        let txt = |t: &str| egui::RichText::new(t).size(16.0).strong();
                        if ui.add_sized([120.0, h], egui::Button::new(txt("📂 Открыть"))).clicked() {
                            crate::file_browser::open();
                        }
                        let locked = app.license.is_locked();
                        ui.add_enabled_ui(!locked, |ui| {
                            if ui.add_sized([130.0, h], egui::Button::new(txt("💾 Сохранить"))).clicked() {
                                app.save_walls_dxf();
                            }
                            if ui.add_sized([120.0, h], egui::Button::new(txt("🗺 Карта"))).clicked() {
                                app.map.open = true;
                            }
                            if ui.add_sized([140.0, h], egui::Button::new(txt("📐 Автоплан"))).clicked() {
                                app.auto_plan.open = !app.auto_plan.open;
                            }
                            if ui.add_sized([120.0, h], egui::Button::new(txt("🧱 Стены"))).clicked() {
                                app.show_segment_panel = true;
                                app.start_segmentation();
                            }
                            if ui.add_sized([160.0, h], egui::Button::new(txt("🗿 Гладкий STL"))).clicked() {
                                app.show_smooth_panel = !app.show_smooth_panel;
                            }
                            if ui.add_sized([150.0, h], egui::Button::new(txt("🏗 Плиты STL"))).clicked() {
                                app.show_segment_panel = true;
                                app.start_segmentation();
                            }
                        });
                    });
                });
        });
    });
}

impl App {
    /// Всплывающее содержимое меню «Проект / Слои ▾».
    pub fn mobile_layers_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(240.0);
        ui.label(egui::RichText::new("Облака и чертежи:").strong());
        if self.clouds.is_empty() {
            ui.label("(пусто — откройте файл)");
        }
        let count = self.clouds.len();
        let mut remove_idx: Option<usize> = None;
        for i in 0..count {
            if i >= self.visible.len() { continue; }
            let is_cad = self.clouds[i].is_cad;
            let n = if is_cad { self.clouds[i].lines.len() } else { self.clouds[i].points.len() };
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.visible[i], "");
                let title = if is_cad {
                    format!("{} ({} лин.)", self.clouds[i].name, n)
                } else {
                    format!("{} ({} pts)", self.clouds[i].name, n)
                };
                if ui.selectable_label(self.active == i, title).clicked() && self.active != i {
                    self.active = i;
                    self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
                    self.seg_result = None; self.seg_lines.clear(); self.seg_walls_dirty = true;
                    self.reset_select();
                    self.reset_section();
                    self.rebuild_display();
                }
                if ui.small_button("✕").on_hover_text("Убрать из проекта").clicked() {
                    remove_idx = Some(i);
                }
            });
            if remove_idx.is_some() { break; }
        }
        // Отложенное удаление: применяется после обхода списка.
        if let Some(i) = remove_idx {
            self.tree_remove = Some(i);
            self.apply_tree_removal();
        }
        let active = self.active;
        let layers_meta: Vec<(String, bool)> = self.clouds.get(active)
            .map(|c| c.cad_layers.iter().map(|l| (l.name.clone(), l.on)).collect())
            .unwrap_or_default();
        if !layers_meta.is_empty() {
            ui.separator();
            ui.label(egui::RichText::new("Слои активного чертежа:").strong());
            for (k, (name, on)) in layers_meta.iter().enumerate() {
                let mut v = self.cad_layer_visible.get(active)
                    .and_then(|arr| arr.get(k).copied())
                    .unwrap_or(*on);
                if ui.checkbox(&mut v, name).changed() {
                    if let Some(arr) = self.cad_layer_visible.get_mut(active) {
                        if k >= arr.len() { arr.resize(k + 1, true); }
                        arr[k] = v;
                    }
                    self.cad_lines_dirty = true;
                    if active < self.visible.len() { self.visible[active] = true; }
                }
            }
        }
        ui.separator();
        ui.checkbox(&mut self.walls_visible, "Стены (линии)");
        ui.label(format!("Выделено: {}", self.selection.len()));
        if !self.measurements.is_empty() {
            ui.label(format!("Измерений: {}", self.measurements.len()));
            if ui.small_button("очистить измерения").clicked() { self.clear_measures(); }
        }
    }

    /// Всплывающее содержимое меню «Свойства ▾» (скрыто по умолчанию).
    pub fn mobile_props_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(220.0);
        ui.label(egui::RichText::new("Вид и раскраска").strong());
        let mut shape_changed = false;
        ui.horizontal(|ui| {
            shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Points, "Точки").changed();
            shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Squares, "Квадр.").changed();
            shape_changed |= ui.radio_value(&mut self.point_shape, PointShape::Spheres, "Сферы").changed();
        });
        if shape_changed { self.rebuild_display(); }
        ui.horizontal(|ui| {
            ui.label("Размер точек");
            ui.add(egui::Slider::new(&mut self.point_size, 1.0..=10.0).show_value(false));
        });
        let prev = self.color_mode;
        egui::ComboBox::from_id_salt("mobile_colors")
            .selected_text(match self.color_mode {
                ColorMode::Rgb => "RGB",
                ColorMode::Bright => "Яркий",
                ColorMode::Height => "Высота",
                ColorMode::Intensity => "Интенсивность",
                ColorMode::Mono => "Монохром",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.color_mode, ColorMode::Rgb, "RGB");
                ui.selectable_value(&mut self.color_mode, ColorMode::Bright, "Яркий");
                ui.selectable_value(&mut self.color_mode, ColorMode::Height, "Высота");
                ui.selectable_value(&mut self.color_mode, ColorMode::Intensity, "Интенсивность");
                ui.selectable_value(&mut self.color_mode, ColorMode::Mono, "Монохром");
            });
        if self.color_mode != prev { self.recolor_all(); }
        ui.checkbox(&mut self.show_bounds, "Габариты");
        if let Some(c) = self.clouds.get(self.active) {
            ui.separator();
            ui.label(format!("Активное: {}", c.name));
            ui.label(format!("Точек: {}", c.points.len()));
            ui.label(format!("Линий: {}", c.lines.len()));
        }
        ui.separator();
        if ui.button("📋 Полные свойства").clicked() {
            self.show_props = !self.show_props;
        }
    }

    /// Мобильная нижняя панель состояния: компактная, с прогрессом слева.
    pub fn mobile_status_panel(&mut self, ctx: &egui::Context) {
        let ins = crate::mobile_ui::screen_insets(ctx);
        let mut frame = egui::Frame::side_top_panel(&ctx.style());
        frame.inner_margin = egui::Margin {
            left: 8.0 + ins.left,
            right: 8.0 + ins.right,
            top: 2.0,
            bottom: 2.0,
        };
        egui::TopBottomPanel::bottom("statusbar").frame(frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if !self.show_progress_ui(ui) {
                    ui.label(egui::RichText::new(&self.status_message).small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{}", self.shown_points)).small());
                    });
                }
            });
            // Строго выше полосы навигации Android.
            ui.add_space(ins.bottom.max(0.0));
        });
    }
}

/// Компактный размер видового куба на мобильном.
pub const MOBILE_VIEWCUBE_SIZE: egui::Vec2 = egui::vec2(54.0, 54.0);


impl App {
    /// Всплывающие панели «Проект / Слои» и «Свойства» поверх 3D-сцены.
    /// По умолчанию скрыты, открываются по нажатию кнопок верхней полоски.
    pub fn mobile_panels(&mut self, ctx: &egui::Context) {
        let safe = window_safe_rect(ctx);
        if self.mobile_layers_open {
            let mut open = true;
            egui::Window::new("Проект / Слои")
                .open(&mut open)
                .movable(true)
                .collapsible(true)
                .resizable(true)
                .constrain_to(safe)
                .default_pos(egui::pos2(safe.left() + 6.0, safe.top() + 4.0))
                .default_size(egui::vec2(280.0, 420.0))
                .show(ctx, |ui| {
                    self.mobile_layers_menu(ui);
                });
            if !open { self.mobile_layers_open = false; }
        }
        if self.mobile_props_open {
            let mut open = true;
            egui::Window::new("Свойства")
                .open(&mut open)
                .movable(true)
                .collapsible(true)
                .resizable(true)
                .constrain_to(safe)
                .default_pos(egui::pos2(safe.right() - 266.0, safe.top() + 4.0))
                .default_size(egui::vec2(260.0, 380.0))
                .show(ctx, |ui| {
                    self.mobile_props_menu(ui);
                });
            if !open { self.mobile_props_open = false; }
        }
    }

    /// Единая отрисовка мобильной раскладки: верхняя полоса меню + панели + статус.
    pub fn mobile_ui(&mut self, ctx: &egui::Context) {
        crate::mobile_ui::apply_mobile_scale(ctx);
        crate::mobile_ui::top_menu_bar(self, ctx);
        self.mobile_status_panel(ctx);
        self.mobile_panels(ctx);
        crate::virtual_cursor::show(ctx, true);
    }
}
