use super::*;
impl App {
fn swatch(ui: &mut egui::Ui, color: egui::Color32) {
let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
ui.painter().rect_filled(r, 2.0, color);
}
fn class_color(k: usize) -> egui::Color32 {
let c = classify::CLASS_COLORS[k];
egui::Color32::from_rgb(
(c[0] * 255.0).clamp(0.0, 255.0) as u8,
(c[1] * 255.0).clamp(0.0, 255.0) as u8,
(c[2] * 255.0).clamp(0.0, 255.0) as u8,
)
}
pub fn ui(&mut self, ctx: &egui::Context) {
    crate::map_tiles::ui::show(self, ctx);
    crate::map_tiles::ui::draw_scene(self, ctx);
self.egui_ctx = Some(ctx.clone());
if self.resume_frames > 0 {
    self.resume_frames -= 1;
    ctx.request_repaint();
    self.selection_dirty = true;
    self.measure_dirty = true;
    self.cad_lines_dirty = true;
    ctx.request_repaint_after(std::time::Duration::from_millis(16));
}
if self.show_splash {
let elapsed = self.splash_start.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.0);
if elapsed < 2.0 {
let sr = ctx.screen_rect();
let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("splash")));
painter.rect_filled(sr, 0.0, egui::Color32::from_rgb(10, 10, 15));
let font = egui::FontId::proportional(72.0);
let galley = ctx.fonts(|f| f.layout_no_wrap("АртЁм!".to_string(), font, egui::Color32::from_rgb(255, 200, 50)));
let pos = egui::pos2(sr.center().x - galley.size().x * 0.5, sr.center().y - galley.size().y * 0.5);
painter.galley(pos, galley, egui::Color32::WHITE);
ctx.request_repaint();
return;
}
self.show_splash = false;
}
if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.esc_action(); }
if self.license.is_locked() && self.tool != Tool::Navigate {
    self.tool = Tool::Navigate;
}
self.sync_log();
self.poll_tasks(ctx);
if self.is_processing {
if self.task.active && self.task.is_cancelled() {
self.is_processing = false;
self.temp_walls_ref = None;
self.temp_status_ref = None;
self.task.finish();
self.say("Операция отменена пользователем");
} else
if let (Some(w), Some(s)) = (&self.temp_walls_ref, &self.temp_status_ref) {
if let Ok(st) = s.try_lock() {
if st.contains("Готово") || st.contains("__CANCELLED__") {
let cancelled = st.contains("__CANCELLED__");
if !cancelled {
if let Ok(wl) = w.try_lock() { self.walls = wl.clone(); self.walls_dirty = true; }
}
self.status_message = if cancelled { "Операция отменена пользователем".to_string() } else { st.clone() };
self.is_processing = false;
self.task.finish();
}
}
}
ctx.request_repaint();
}
self.seg_poll(ctx);
if self.is_classifying {
let rx = self.classify_rx.take();
if let Some(rx) = rx {
match rx.try_recv() {
Ok(cl) => { self.apply_classes(cl); self.is_classifying = false; }
Err(mpsc::TryRecvError::Empty) => { self.classify_rx = Some(rx); }
Err(mpsc::TryRecvError::Disconnected) => { self.is_classifying = false; }
}
} else { self.is_classifying = false; }
ctx.request_repaint();
}
if self.is_loading { ctx.request_repaint(); }
if self.tool != self.prev_tool {
self.reset_select();
self.reset_section();
self.snap_marker = None;
self.show_polyline_menu = false;
self.prev_tool = self.tool;
}
let mobile = crate::mobile_ui::is_mobile(ctx);
self.is_mobile = mobile;
// Выход из узкого окна: возвращаем обычный масштаб, иначе десктопный
// интерфейс остаётся на мобильном зуме (0.82) и выглядит «двоящимся».
if !mobile && (ctx.zoom_factor() - 1.0).abs() > 0.001 {
    ctx.set_zoom_factor(1.0);
}
if mobile {
// По умолчанию все окна закрыты — 3D-сцена занимает весь экран.
if !self.mobile_layers_open && !self.mobile_props_open {
    self.show_props = false;
}
// Мобильная раскладка собирается РОВНО в одном месте (mobile_ui):
// масштаб + верхняя полоса + нижняя панель + всплывающие панели + курсор.
// Раньше эти же вызовы дублировались здесь, из-за чего интерфейс
// отрисовывался дважды и «двоился».
self.mobile_ui(ctx);
crate::app::ui_overlays::draw_overlays(self, ctx);
crate::auto_plan::edit::draw_overlay(self, ctx);
self.seg_panel(ctx);
self.smooth_panel(ctx);
self.auto_plan.show(ctx);
crate::auto_plan::cleanup::apply_requests(self);
crate::auto_plan::apply_requests(self);
crate::app::help::show(self, ctx);
crate::app::help::show_full(self, ctx);
crate::app::georef::show(self, ctx);
self.license_show(ctx);
self.exit_prompt_modal(ctx);
crate::file_browser::show(ctx, self);
return;
}
    egui::TopBottomPanel::top("top").show(ctx, |ui| {
        // Крупный читаемый шрифт меню.
        ui.style_mut().spacing.button_padding = egui::vec2(10.0, 6.0);
        ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(16.0));
        ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(16.0));
        let license_locked = self.license.is_locked();

        egui::menu::bar(ui, |ui| {
            ui.menu_button("📁 Файл", |ui| {
                ui.set_min_width(300.0);
                if ui.button("📂 Открыть файл (облако / DWG / DXF / проект)").clicked() {
                    crate::file_browser::open();
                    ui.close_menu();
                }
                if ui.button("🔎 Поиск файлов по дискам").clicked() {
                    crate::file_browser::open();
                    ui.close_menu();
                }
                ui.separator();
                ui.add_enabled_ui(!license_locked, |ui| {
                    if ui.button("💾 Сохранить DXF (изменённый)").clicked() {
                        self.save_walls_dxf();
                        ui.close_menu();
                    }
                    if ui.button("📤 Экспорт модели").clicked() {
                        self.export_active();
                        ui.close_menu();
                    }
                });
                ui.separator();
                if ui
                    .button("🧹 Очистить карты и выйти")
                    .on_hover_text("Удалить кэш тайлов (до 2 ГБ) и закрыть программу")
                    .clicked()
                {
                    let _ = crate::map_tiles::cache::clear_all();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close_menu();
                }
                if cfg!(not(target_os = "android")) {
                    ui.separator();
                    if ui.button("🚪 Выход").clicked() {
                        self.exit_prompt.open = true;
                        ui.close_menu();
                    }
                }
            });

            let undo_text = match self.undo_label() {
                Some(l) => format!("↶ Отменить (Ctrl+Z): {}", l),
                None => "↶ Отменить (Ctrl+Z)".to_string(),
            };
            ui.menu_button("✏ Правка", |ui| {
                ui.set_min_width(340.0);
                if ui
                    .add_enabled(self.can_undo(), egui::Button::new(undo_text))
                    .on_hover_text("Отменить последнее действие редактирования (Ctrl+Z)")
                    .clicked()
                {
                    self.undo_last();
                    ui.close_menu();
                }
                ui.label(
                    egui::RichText::new(format!(
                        "Шагов в истории: {} из {}",
                        self.undo.len(),
                        crate::app::undo::UNDO_LIMIT
                    ))
                    .weak()
                    .small(),
                );
            });

            ui.menu_button("👁 Вид", |ui| {
                ui.set_min_width(280.0);
                if ui
                    .button(if self.ortho { "📐 Орто (включено)" } else { "🧊 Перспектива (включена)" })
                    .clicked()
                {
                    self.ortho = !self.ortho;
                    ui.close_menu();
                }
                if ui.button("🎯 Сброс камеры (вписать)").clicked() {
                    self.view_cmd = Some(ViewCmd::Fit);
                    ui.close_menu();
                }
                ui.menu_button("🧭 Виды", |ui| {
                    ui.set_min_width(160.0);
                    if ui.button("Сверху").clicked() { self.view_cmd = Some(ViewCmd::Top); ui.close_menu(); }
                    if ui.button("Спереди").clicked() { self.view_cmd = Some(ViewCmd::Front); ui.close_menu(); }
                    if ui.button("Сбоку").clicked() { self.view_cmd = Some(ViewCmd::Right); ui.close_menu(); }
                    if ui.button("Изометрия").clicked() { self.view_cmd = Some(ViewCmd::Iso); ui.close_menu(); }
                });
                ui.separator();
                ui.checkbox(&mut self.show_tree, "🗂 Дерево слоёв CAD");
                ui.checkbox(&mut self.show_cad_labels, "🏷 Подписи чертежа (TEXT)");
                ui.menu_button(format!("🗺 Подложка карты: {}", self.map.source.label()), |ui| {
                    ui.set_min_width(240.0);
                    for (label, src) in crate::map_tiles::MapSource::ALL {
                        if ui.selectable_label(self.map.source == src, label).clicked() {
                            self.map.source = src;
                            self.map.open = true;
                            self.map.textures.clear();
                            self.map.pending.clear();
                        }
                    }
                    ui.separator();
                    if ui.button("⚙ Окно подложки и СК...").clicked() {
                        self.map.open = true;
                        ui.close_menu();
                    }
                });
                ui.separator();
                ui.label(egui::RichText::new("Панели").weak().small());
                if ui.button("🎨 Раскраска").clicked() { self.show_color_menu = !self.show_color_menu; ui.close_menu(); }
                if ui.button("📊 Состояние").clicked() { self.show_state = !self.show_state; ui.close_menu(); }
                if ui.button("🗂 Легенда").clicked() { self.show_legend = !self.show_legend; ui.close_menu(); }
                if ui.button("📋 Свойства").clicked() { self.show_props = !self.show_props; ui.close_menu(); }
                if ui.button("🗺 План").clicked() { self.show_plan_window = !self.show_plan_window; ui.close_menu(); }
            });

            ui.menu_button("🛠 Инструменты", |ui| {
                ui.set_min_width(320.0);
                ui.add_enabled_ui(!license_locked, |ui| {
                    if ui.button("📐 Автоплан и векторизация").clicked() {
                        self.auto_plan.open = !self.auto_plan.open;
                        ui.close_menu();
                    }
                    if ui.button("🧱 Классификация стен (RANSAC)").clicked() {
                        self.show_segment_panel = true;
                        if !self.clouds.is_empty() && !self.is_processing {
                            self.start_segmentation();
                        }
                        ui.close_menu();
                    }
                    if ui.button("⚙ Настройки классификации").clicked() {
                        self.show_classify_settings = true;
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.selectable_value(&mut self.tool, Tool::Measure, "📏 Измерения");
                    ui.checkbox(&mut self.snap_enabled, "🧲 Привязка к точкам облака");
                    if ui.button("📍 Привязка координат (геопривязка)").clicked() {
                        self.open_georef();
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.selectable_value(&mut self.tool, Tool::Select, "⬚ Выделить");
                    ui.selectable_value(&mut self.tool, Tool::Section, "📐 Сечение");
                    ui.selectable_value(&mut self.tool, Tool::Navigate, "🖱 Навигация");
                    ui.separator();
                    if ui.button("✂ Оставить выделенное").clicked() { self.crop_keep(); ui.close_menu(); }
                    if ui.button("🗑 Удалить выделенное").clicked() { self.crop_remove(); ui.close_menu(); }
                    if ui.button("🟢 Вырезать внутри").clicked() { self.cut_inside(); ui.close_menu(); }
                    if ui.button("🔴 Вырезать снаружи").clicked() { self.cut_outside(); ui.close_menu(); }
                });
            });

            ui.menu_button("🖨 3D-печать", |ui| {
                ui.set_min_width(320.0);
                ui.add_enabled_ui(!license_locked, |ui| {
                    if ui.button("🗿 Гладкий STL (скульптуры / мосты)").clicked() {
                        self.show_smooth_panel = !self.show_smooth_panel;
                        ui.close_menu();
                    }
                    if ui.button("🏗 Плиты стен STL").clicked() {
                        self.show_segment_panel = true;
                        if !self.clouds.is_empty() && !self.is_processing {
                            self.start_segmentation();
                        }
                        ui.close_menu();
                    }
                });
            });

            ui.menu_button("❓ Справка", |ui| {
                ui.set_min_width(260.0);
                if ui.button("🔑 Регистрация / Лицензия").clicked() {
                    self.license.open();
                    ui.close_menu();
                }
                if ui.button("ℹ О программе").clicked() {
                    self.show_about = true;
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("📖 Краткая справка").clicked() { self.show_help = !self.show_help; ui.close_menu(); }
                if ui.button("📗 Полная справка").clicked() { self.show_full_help = !self.show_full_help; ui.close_menu(); }
            });
        });

        ui.separator();

        // Крупные кнопки самых частых действий.
        egui::ScrollArea::horizontal()
            .id_source("main_toolbar")
            .max_height(48.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let h = 40.0;
                    let txt = |t: &str| egui::RichText::new(t).size(17.0).strong();
                    if ui.add_sized([140.0, h], egui::Button::new(txt("📂 Открыть"))).clicked() {
                        crate::file_browser::open();
                    }
                    if ui.add_sized([140.0, h], egui::Button::new(txt("💾 Сохранить"))).clicked() {
                        self.save_walls_dxf();
                    }
                    if ui.add_sized([130.0, h], egui::Button::new(txt("🗺 Карта"))).clicked() {
                        self.map.open = true;
                    }
                    ui.add_enabled_ui(!license_locked, |ui| {
                        if ui.add_sized([150.0, h], egui::Button::new(txt("📐 Автоплан"))).clicked() {
                            self.auto_plan.open = !self.auto_plan.open;
                        }
                        if ui.add_sized([130.0, h], egui::Button::new(txt("🧱 Стены"))).clicked() {
                            self.show_segment_panel = true;
                            if !self.clouds.is_empty() && !self.is_processing {
                                self.start_segmentation();
                            }
                        }
                        if ui.add_sized([170.0, h], egui::Button::new(txt("🗿 Гладкий STL"))).clicked() {
                            self.show_smooth_panel = !self.show_smooth_panel;
                        }
                        if ui.add_sized([150.0, h], egui::Button::new(txt("🏗 Плиты STL"))).clicked() {
                            self.show_segment_panel = true;
                            if !self.clouds.is_empty() && !self.is_processing {
                                self.start_segmentation();
                            }
                        }
                    });
                });
            });
    });

    if self.show_about {
        let mut open = true;
        egui::Window::new("ℹ О программе")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.strong("3D Point Cloud Viewer");
                ui.label(format!("Версия {}", env!("CARGO_PKG_VERSION")));
                ui.label("Просмотр облаков точек и CAD, геопривязка по точкам, 3D-печать.");
                ui.separator();
                ui.label(format!("Связь: {}", crate::license::CONTACTS));
                ui.label("Telegram: @artsskiff");
            });
        if !open {
            self.show_about = false;
        }
    }

egui::TopBottomPanel::bottom("statusbar").show(ctx, |ui| {
ui.horizontal(|ui| {
if self.task.active {
if self.show_progress_ui(ui) { return; }
}
if ui.small_button(if self.show_log { "📜 Лог ▲" } else { "📜 Лог ▼" }).clicked() {
self.show_log = !self.show_log;
}
ui.separator();
ui.label(egui::RichText::new(&self.status_message).strong());
ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
ui.label(format!("Показано: {}", self.shown_points));
ui.separator();
ui.label(format!("CPU {:.0}%   RAM {:.1} ГБ",
self.cpu_usage, self.mem_used as f64 / 1_073_741_824.0));
});
});
});
if self.show_log {
egui::TopBottomPanel::bottom("logpanel").resizable(true).default_height(150.0).show(ctx, |ui| {
ui.horizontal(|ui| {
ui.strong("Журнал");
if ui.small_button("Очистить").clicked() { self.clear_log(); }
if ui.small_button("Копировать").clicked() {
let txt: String = self.log.iter()
.map(|e| format!("[{}] {}", e.time, e.msg))
.collect::<Vec<_>>().join("\n");
ctx.output_mut(|o| o.copied_text = txt);
self.say("Журнал скопирован");
}
ui.label(format!("{} записей", self.log.len()));
});
ui.separator();
egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
for e in &self.log {
let col = match e.level {
LogLevel::Ok => egui::Color32::from_rgb(120, 220, 140),
LogLevel::Warn => egui::Color32::from_rgb(240, 190, 90),
LogLevel::Info => egui::Color32::from_rgb(190, 190, 200),
};
ui.label(egui::RichText::new(format!("[{}] {}", e.time, e.msg)).color(col).monospace());
}
});
});
}
egui::SidePanel::left("tree").default_width(280.0).show_animated(ctx, self.show_tree, |ui| {
ui.heading("Проект");
ui.separator();
ui.label("Облака точек:");
if self.clouds.is_empty() { ui.label("(пусто)"); }
for i in 0..self.clouds.len() {
if i >= self.visible.len() { continue; }
// Безопасный доступ: облако могло быть удалено в этом же кадре.
let Some((is_cad, layers_n)) = self.clouds.get(i).map(|c| (c.is_cad, c.cad_layers.len())) else { continue; };
let _shown = ui.horizontal(|ui| {
ui.checkbox(&mut self.visible[i], "");
let (cname, npts, nlines) = self.clouds.get(i)
    .map(|c| (c.name.clone(), c.points.len(), c.lines.len()))
    .unwrap_or_default();
let n = if is_cad {
format!("{} ({} лин., {} сл.)", cname, nlines, layers_n)
} else {
format!("{} ({} pts)", cname, npts)
};
let resp = ui.selectable_label(self.active == i, n);
if resp.clicked() && self.active != i {
self.active = i;
self.classified = false; self.classes.clear(); self.class_counts = [0; 8];
self.seg_result = None; self.seg_lines.clear(); self.seg_walls_dirty = true;
self.reset_select();
self.reset_section();
self.rebuild_display();
}
resp.context_menu(|ui| {
if ui.button("🗑 Удалить").clicked() { self.tree_remove = Some(i); ui.close_menu(); }
if ui.button("🔍 Приблизить").clicked() { self.view_cmd = Some(ViewCmd::FitCloud(i)); ui.close_menu(); }
if ui.button("💾 Экспорт текущего отображения").clicked() { self.active = i; self.export_active(); ui.close_menu(); }
});
}).response;
if is_cad && layers_n > 0 {
let cloud_name = self.clouds.get(i).map(|c| c.name.clone()).unwrap_or_default();
let layers_meta: Vec<(String, [f32; 3], bool, usize)> = self.clouds.get(i)
.map(|c| c.cad_layers.iter().map(|l| (l.name.clone(), l.color, l.on, l.count)).collect())
.unwrap_or_default();
let layer_vis = |app: &Self, k: usize| -> bool {
app.cad_layer_visible.get(i).and_then(|v| v.get(k).copied())
    .unwrap_or(layers_meta[k].2)
};
let mut all_visible = (0..layers_n).all(|k| layer_vis(self, k));
let mut any_changed = false;
let mut set_all: Option<bool> = None;
let id = egui::Id::new(("cad_layers", i));
let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
    ui.ctx(), id, i == self.active);
let header_resp = state.show_header(ui, |ui| {
    ui.label(format!("Слои ({}): {}", layers_n, cloud_name));
    if ui.checkbox(&mut all_visible, "")
        .on_hover_text("Включить / выключить все слои")
        .changed()
    {
        set_all = Some(all_visible);
    }
});
if let Some(all) = set_all {
    if let Some(arr) = self.cad_layer_visible.get_mut(i) {
        if arr.len() < layers_n {
            let defaults: Vec<bool> = layers_meta.iter().map(|m| m.2).collect();
            arr.extend_from_slice(&defaults[arr.len()..]);
        }
        for k in 0..layers_n { arr[k] = all; }
    }
    any_changed = true;
}
header_resp.body(|ui| {
    for (k, (name, color, _on, count)) in layers_meta.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut vis = layer_vis(self, k);
            let resp = ui.checkbox(&mut vis, "").on_hover_text("Показать/скрыть слой");
            if resp.changed() {
                if let Some(arr) = self.cad_layer_visible.get_mut(i) {
                    if k >= arr.len() {
                        let defaults: Vec<bool> = layers_meta.iter().map(|m| m.2).collect();
                        arr.extend_from_slice(&defaults[arr.len()..]);
                    }
                    arr[k] = vis;
                }
                any_changed = true;
            }
            Self::swatch(ui, egui::Color32::from_rgb(
                (color[0] * 255.0).clamp(0.0, 255.0) as u8,
                (color[1] * 255.0).clamp(0.0, 255.0) as u8,
                (color[2] * 255.0).clamp(0.0, 255.0) as u8));
            ui.label(format!("{} ({})", name, count));
        });
    }
});
if any_changed {
    self.cad_lines_dirty = true;
    self.visible[i] = true;
}
}
}
// Отложенное удаление: строго после обхода дерева и всех циклов кадра.
self.apply_tree_removal();
ui.separator();
ui.label(egui::RichText::new("Подложки карт").strong());
// Активная подложка и слой НСПД регистрируются в дереве автоматически:
// видимость, приближение к габаритам сцены и удаление — как у подложек сцены.
if self.map.source != crate::map_tiles::MapSource::Off {
    let mut vis = self.map.enabled;
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut vis, "")
            .on_hover_text("Показать/скрыть подложку карты")
            .changed()
        {
            self.map.enabled = vis;
        }
        ui.label(format!("🗺 Подложка: {}", self.map.source.label()));
        if ui
            .small_button("🔍 К подложке")
            .on_hover_text("Приблизиться к габаритам сцены с подложкой")
            .clicked()
        {
            self.view_cmd = Some(ViewCmd::Fit);
        }
    });
}
if self.map.pkk {
    let mut vis = self.map.pkk;
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut vis, "")
            .on_hover_text("Показать/скрыть слой НСПД Росреестра")
            .changed()
            && !vis
        {
            self.map.pkk = false;
            self.map.reset_pkk();
        }
        ui.label(format!("🗺 НСПД Росреестр (слой {})", self.map.pkk_layer_id));
        if ui
            .small_button("🔍 К подложке")
            .on_hover_text("Приблизиться к габаритам сцены со слоем НСПД")
            .clicked()
        {
            self.view_cmd = Some(ViewCmd::Fit);
        }
    });
}
if self.map.instances.is_empty()
    && self.map.source == crate::map_tiles::MapSource::Off
    && !self.map.pkk
{
    ui.label(egui::RichText::new("(нет — загрузите в окне «Подложка карты»)").weak());
}
let mut remove_inst: Option<usize> = None;
for i in 0..self.map.instances.len() {
    let mut vis = self.map.instances[i].visible;
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut vis, "")
            .on_hover_text("Показать/скрыть подложку")
            .changed()
        {
            self.map.instances[i].visible = vis;
        }
        let name = self.map.instances[i].name.clone();
        ui.label(name);
        if ui
            .small_button("🔍 К подложке")
            .on_hover_text("Приблизиться к центру и габаритам подложки")
            .clicked()
        {
            let off = self.real_offset();
            let inst = &self.map.instances[i];
            let center = [
                (inst.center.0 - off[0]) as f32,
                (inst.center.1 - off[1]) as f32,
                (inst.z - off[2]) as f32,
            ];
            let size = (inst.half.0.max(inst.half.1) * 2.0) as f32;
            self.view_cmd = Some(ViewCmd::FitBox(center, size));
        }
        if ui.small_button("🗑").on_hover_text("Удалить подложку").clicked() {
            remove_inst = Some(i);
        }
    });
}
if let Some(i) = remove_inst {
    if i < self.map.instances.len() {
        self.map.instances.remove(i);
    }
}
ui.separator();
egui::CollapsingHeader::new(format!("3D-модели (меши): {}", self.project_meshes.len()))
.default_open(true)
.show(ui, |ui| {
if self.project_meshes.is_empty() {
ui.label(egui::RichText::new("(пусто — постройте STL или откройте .stl/.obj/.ply)").weak());
}
let mut clicked: Option<usize> = None;
for i in 0..self.project_meshes.len() {
// Безопасный доступ: меш мог быть удалён в этом же кадре.
let Some((mut vis, name, kind)) = self.project_meshes.get(i)
.map(|m| (m.visible, m.name.clone(), m.source_kind)) else { continue; };
let active = self.active_mesh == Some(i);
let row = ui.horizontal(|ui| {
let changed = ui.checkbox(&mut vis, "")
.on_hover_text("Показать/скрыть меш в 3D-сцене")
.changed();
if changed {
if let Some(m) = self.project_meshes.get_mut(i) { m.visible = vis; }
// Синхронизация с окном инструмента «Гладкий STL».
if kind == crate::app::MeshSourceKind::SmoothStl {
self.show_smooth_preview = vis;
self.smooth_preview_dirty = true;
}
self.mesh_dirty = true;
}
let col = if active { egui::Color32::from_rgb(255, 200, 80) } else { egui::Color32::GRAY };
if ui.selectable_label(active, egui::RichText::new(&name).color(col)).clicked() {
clicked = Some(i);
}
});
row.response.context_menu(|ui| {
if ui.button("🎯 Приблизиться").clicked() {
self.focus_project_mesh(i);
ui.close_menu();
}
if ui.button("💾 Экспорт в STL...").clicked() {
self.export_project_mesh_stl(i);
ui.close_menu();
}
if ui.button("🗑 Удалить").clicked() {
self.pending_mesh_delete = Some(i);
ui.close_menu();
}
});
}
if let Some(i) = clicked { self.active_mesh = Some(i); }
// Отложенное удаление — строго после обхода списка.
self.apply_pending_mesh_delete();
});
ui.separator();
ui.checkbox(&mut self.walls_visible, "Стены (линии)");
let wall_off = self.real_offset();
for (i, w) in self.walls.iter().enumerate() {
ui.label(format!("Стена #{}: L={:.2} Z={:.3}", i + 1, w.length(), w.avg_z as f64 + wall_off[2]));
}
ui.separator();
ui.label(format!("Выделено: {}", self.selection.len()));
ui.horizontal(|ui| {
ui.label("Измерения:");
if !self.measurements.is_empty() && ui.small_button("очистить").clicked() { self.clear_measures(); }
});
for (i, (a, b)) in self.measurements.iter().enumerate() {
ui.label(format!("#{}: {:.3} м", i + 1, (*a - *b).length()));
}
});
if self.show_state {
egui::SidePanel::right("state").default_width(260.0).show(ctx, |ui| {
ui.heading("Состояние");
ui.separator();
let total: u64 = self.clouds.iter().map(|c| c.points.len() as u64).sum();
ui.label(format!("Загружено всего: {}", total));
ui.label(format!("Показано сейчас: {}", self.shown_points));
ui.label(format!("Недорисовано: {}", total.saturating_sub(self.shown_points)));
ui.separator();
ui.label(format!("CPU: {:.1}%", self.cpu_usage));
let gb = 1024.0 * 1024.0 * 1024.0;
ui.label(format!("RAM: {:.2} / {:.2} ГБ", self.mem_used as f64 / gb, self.mem_total as f64 / gb));
if self.classified {
ui.separator();
ui.label("Классы:");
let mut changed = false;
for &k in &[1usize, 3] {
ui.horizontal(|ui| {
Self::swatch(ui, Self::class_color(k));
if ui.checkbox(&mut self.class_visible[k],
format!("{} ({})", classify::CLASS_NAMES[k], self.class_counts[k])).changed() { changed = true; }
});
}
if changed { self.rebuild_display(); }
}
});
}
if self.show_color_menu {
let mut open = true;
let mut dragging = false;
egui::Window::new("Раскраска")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(320.0, 430.0)).default_size(egui::vec2(270.0, 270.0))
.show(ctx, |ui| {
let mut changed = false;
changed |= ui.radio_value(&mut self.color_mode, ColorMode::Rgb, "В цвете (RGB)").changed();
changed |= ui.radio_value(&mut self.color_mode, ColorMode::Bright, "Яркий цвет").changed();
changed |= ui.radio_value(&mut self.color_mode, ColorMode::Height, "По высоте (Z)").changed();
changed |= ui.radio_value(&mut self.color_mode, ColorMode::Intensity, "По интенсивности").changed();
changed |= ui.radio_value(&mut self.color_mode, ColorMode::Mono, "Монохром").changed();
ui.separator();
ui.label(egui::RichText::new("Форма точек:").strong());
changed |= ui.radio_value(&mut self.point_shape, PointShape::Points, "1. Точки (1-2 px)").changed();
changed |= ui.radio_value(&mut self.point_shape, PointShape::Squares, "2. Квадраты").changed();
changed |= ui.radio_value(&mut self.point_shape, PointShape::Spheres, "3. Сферы").changed();
ui.separator();
let r1 = ui.add(egui::Slider::new(&mut self.brightness, 0.2..=3.0).text("Яркость"));
let r2 = ui.add(egui::Slider::new(&mut self.saturation, 0.0..=3.0).text("Насыщенность"));
dragging = r1.dragged() || r2.dragged();
if ui.button("Сбросить ползунки").clicked() { self.brightness = 1.0; self.saturation = 1.0; changed = true; }
if self.color_mode == ColorMode::Mono {
ui.separator();
for i in 0..self.clouds.len() {
if i >= self.visible.len() { continue; }
ui.horizontal(|ui| {
ui.label(egui::RichText::new(self.clouds[i].name.clone()).weak());
if let Some(c) = self.mono_colors.get_mut(i) {
if ui.color_edit_button_rgb(c).changed() { changed = true; }
}
});
}
}
if changed { self.recolor_all(); }
});
self.show_color_menu = open;
if !dragging && ((self.brightness - self.applied_brightness).abs() > 1e-3
|| (self.saturation - self.applied_saturation).abs() > 1e-3) {
self.recolor_all();
}
}
if self.tool == Tool::Select {
let mut open = true;
egui::Window::new("Выделение")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(320.0, 150.0)).default_size(egui::vec2(285.0, 290.0))
.show(ctx, |ui| {
ui.label(egui::RichText::new("Режим (ограничений нет):").strong());
if ui.radio_value(&mut self.select_mode, SelectMode::Frame, "1. Рамка")
.on_hover_text("2 клика — прямоугольник любого размера").changed() { self.set_select_mode(SelectMode::Frame); }
if ui.radio_value(&mut self.select_mode, SelectMode::Polyline, "2. Полилиния")
.on_hover_text("ЛКМ по облаку — вершины, ПКМ — меню").changed() { self.set_select_mode(SelectMode::Polyline); }
if ui.radio_value(&mut self.select_mode, SelectMode::Dxf, "3. Загрузить DXF")
.changed() {
self.set_select_mode(SelectMode::Dxf);
if let Some(p) = crate::platform_io::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() { self.select_load_dxf(&p); }
}
if ui.radio_value(&mut self.select_mode, SelectMode::MapPolyline, "4. Полилиния на карте")
.on_hover_text("Выбор ранее загруженного контура").changed() { self.set_select_mode(SelectMode::MapPolyline); }
ui.separator();
match self.select_mode {
SelectMode::Frame => { ui.label("ЛКМ: 1-й угол, затем 2-й угол"); }
SelectMode::Polyline => {
let n = match &self.select_state {
SelectState::Drawing(v) => v.len(),
SelectState::Closed(v) => v.len(),
_ => 0,
};
ui.label(format!("Вершин: {}", n));
ui.horizontal(|ui| {
if ui.button("✓ Замкнуть").clicked() { self.select_close(); }
if ui.button("↶ Отменить точку").clicked() { self.select_undo_last(); }
});
if ui.button("✖ Сбросить контур").clicked() { self.select_cancel(); }
}
SelectMode::Dxf => {
if ui.button("📂 Выбрать DXF...").clicked() {
if let Some(p) = crate::platform_io::FileDialog::new().add_filter("DXF", &["dxf"]).pick_file() { self.select_load_dxf(&p); }
}
}
SelectMode::MapPolyline => {
if self.loaded_polys.is_empty() {
ui.label("Нет загруженных контуров.");
ui.label("Сначала загрузите DXF (режим 3).");
} else {
ui.label("Ранее загруженные контуры:");
let names: Vec<String> = self.loaded_polys.iter().map(|p| p.name.clone()).collect();
egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
for (i, name) in names.iter().enumerate() {
if ui.button(name).clicked() { self.select_choose_loaded(i); }
}
});
}
}
}
ui.separator();
ui.checkbox(&mut self.snap_enabled, "🧲 Привязка к точкам");
ui.label(format!("Выделено точек: {}", self.select_points.len()));
});
if !open { self.cancel_tool(); }
}
if self.tool == Tool::Section {
let mut open = true;
egui::Window::new("Сечение")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(620.0, 150.0)).default_size(egui::vec2(300.0, 190.0))
.show(ctx, |ui| {
ui.label(egui::RichText::new("Линия сечения").strong());
ui.label("ЛКМ — начало линии");
ui.label("ЛКМ — конец линии → профиль");
ui.label("ПКМ — отменить");
ui.checkbox(&mut self.snap_enabled, "🧲 Привязка к точкам");
ui.separator();
let mut w = self.section_thickness;
ui.horizontal(|ui| {
ui.label("Ширина:");
if ui.add_sized([110.0, 18.0], egui::Slider::new(&mut w, 0.05..=200.0).logarithmic(true).show_value(false)).changed() {
self.set_section_thickness(w);
}
if ui.add(egui::DragValue::new(&mut w).speed(0.05).suffix(" м").clamp_range(0.001..=1000.0)).changed() {
self.set_section_thickness(w);
}
});
ui.label(format!("Ось: {} (меняется в окне профиля)", match self.section_axis { Some(SectionAxis::X)=>"X", Some(SectionAxis::Y)=>"Y", _=>"H" }));
ui.label(format!("Точек в сечении: {}", self.slice_points.len()));
ui.horizontal(|ui| {
if ui.button("🔄 Новое").clicked() { self.reset_section(); }
if !self.slice_points.is_empty() && ui.button("📈 Профиль").clicked() { self.show_slice_window = true; }
});
});
if !open { self.cancel_tool(); }
}
if self.show_polyline_menu {
if let Some((mx, my)) = self.polyline_menu_pos {
let mut open = true;
egui::Window::new("Полилиния")
.open(&mut open).movable(true).collapsible(false).title_bar(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(mx, my)).default_size(egui::vec2(215.0, 165.0))
.show(ctx, |ui| {
if ui.button("✓ Закончить (замкнуть)").clicked() { self.select_close(); self.show_polyline_menu = false; }
if ui.button("⟳ Продолжить рисовать").clicked() { self.select_resume(); self.show_polyline_menu = false; }
if ui.button("↶ Отменить последнюю").clicked() { self.select_undo_last(); self.show_polyline_menu = false; }
if ui.button("✖ Отменить выделенное").clicked() { self.select_cancel(); self.show_polyline_menu = false; }
});
if !open {
self.show_polyline_menu = false;
self.polyline_menu_pos = None;
self.cancel_tool();
}
} else { self.show_polyline_menu = false; }
}
if self.show_slice_window {
let mut open = true;
egui::Window::new("Профиль сечения")
.open(&mut open).movable(true).collapsible(true).resizable(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(120.0, 110.0)).default_size(egui::vec2(780.0, 540.0))
.min_width(380.0).min_height(260.0)
.show(ctx, |ui| {
ui.horizontal_wrapped(|ui| {
ui.label(egui::RichText::new("Ось профиля:").strong());
if ui.radio_value(&mut self.section_axis, Some(SectionAxis::Horizontal), "H (вдоль линии)").changed() { self.section_dirty = true; self.say("Ось: H"); }
if ui.radio_value(&mut self.section_axis, Some(SectionAxis::X), "X (YZ)").changed() { self.section_dirty = true; self.say("Ось: X"); }
if ui.radio_value(&mut self.section_axis, Some(SectionAxis::Y), "Y (XZ)").changed() { self.section_dirty = true; self.say("Ось: Y"); }
});
ui.horizontal_wrapped(|ui| {
ui.label(egui::RichText::new("Ширина:").strong());
let mut w = self.section_thickness;
if ui.add_sized([120.0, 18.0], egui::Slider::new(&mut w, 0.05..=200.0).logarithmic(true).show_value(false)).changed() {
self.set_section_thickness(w);
}
if ui.add(egui::DragValue::new(&mut w).speed(0.05).suffix(" м").clamp_range(0.001..=1000.0)).changed() {
self.set_section_thickness(w);
}
ui.separator();
ui.checkbox(&mut self.snap_enabled, "🧲 Привязка");
ui.separator();
if ui.selectable_label(self.sec_tool == SecTool::View, "🖐 Обзор").clicked() { self.sec_tool = SecTool::View; }
if ui.selectable_label(self.sec_tool == SecTool::Measure, "📏 Измерить").clicked() { self.sec_tool = SecTool::Measure; }
if ui.button("🗑 Сброс измер.").clicked() { self.sec_clear_measures(); }
});
ui.horizontal_wrapped(|ui| {
ui.label(format!("Точек: {}", self.slice_points.len()));
ui.separator();
ui.label("Масштаб:");
ui.add(egui::DragValue::new(&mut self.sec_zoom).speed(0.02).clamp_range(0.05..=400.0));
ui.label("Поворот°:");
let mut deg = self.sec_rot.to_degrees();
if ui.add(egui::DragValue::new(&mut deg).speed(0.5)).changed() { self.sec_rot = deg.to_radians(); }
if ui.button("🔄 Сброс вида").clicked() { self.sec_reset_view(); }
if ui.button("💾 Экспорт в DXF").clicked() { self.export_section_dxf(); }
ui.separator();
if ui.button("📐 Новое сечение").clicked() { self.reset_section(); }
ui.add_enabled_ui(self.has_cut_region(), |ui| {
if ui.button("🟢 Внутри").clicked() { self.cut_inside(); }
if ui.button("🔴 Снаружи").clicked() { self.cut_outside(); }
});
});
ui.label(egui::RichText::new("ЛКМ-drag — пан · ПКМ-drag — поворот · колесо — зум · «Измерить»: ЛКМ ставит точки").weak().small());
ui.separator();
let avail = ui.available_size();
let size = egui::vec2((avail.x - 4.0).max(160.0), (avail.y - 6.0).max(140.0));
let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
let painter = ui.painter_at(rect);
painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(18, 18, 22));
if self.slice_points.len() >= 2 {
let mut t_min = f32::MAX; let mut t_max = f32::MIN;
let mut z_min = f32::MAX; let mut z_max = f32::MIN;
for p in &self.slice_points {
t_min = t_min.min(p.t); t_max = t_max.max(p.t);
z_min = z_min.min(p.z); z_max = z_max.max(p.z);
}
let t_mid = (t_min + t_max) * 0.5;
let z_mid = (z_min + z_max) * 0.5;
let t_span = (t_max - t_min).max(0.01);
let z_span = (z_max - z_min).max(0.01);
let base = ((rect.width() - 20.0) / t_span).min((rect.height() - 20.0) / z_span);
let scale = (base * self.sec_zoom).max(1e-4);
let (sn, cs) = self.sec_rot.sin_cos();
let center = rect.center() + egui::vec2(self.sec_pan[0], self.sec_pan[1]);
let stride = (self.slice_points.len() / 24_000).max(1);
for p in self.slice_points.iter().step_by(stride) {
let lx = (p.t - t_mid) * scale;
let ly = -(p.z - z_mid) * scale;
let sx = center.x + lx * cs - ly * sn;
let sy = center.y + lx * sn + ly * cs;
if !rect.contains(egui::pos2(sx, sy)) { continue; }
painter.rect_filled(
egui::Rect::from_center_size(egui::pos2(sx, sy), egui::vec2(1.7, 1.7)), 0.0,
egui::Color32::from_rgb(
(p.color[0] * 255.0).clamp(0.0, 255.0) as u8,
(p.color[1] * 255.0).clamp(0.0, 255.0) as u8,
(p.color[2] * 255.0).clamp(0.0, 255.0) as u8));
}
let to_screen = |t: f32, z: f32| -> egui::Pos2 {
let lx = (t - t_mid) * scale;
let ly = -(z - z_mid) * scale;
egui::pos2(center.x + lx * cs - ly * sn, center.y + lx * sn + ly * cs)
};
for (a, b) in &self.sec_measures {
let pa = to_screen(a[0], a[1]);
let pb = to_screen(b[0], b[1]);
painter.line_segment([pa, pb], egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 0, 255)));
let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
painter.text((pa + pb.to_vec2()) * 0.5 + egui::vec2(6.0, -6.0),
egui::Align2::LEFT_BOTTOM, format!("{:.3} м", d),
egui::FontId::proportional(13.0), egui::Color32::from_rgb(255, 120, 255));
}
for p in &self.sec_picks {
painter.circle_stroke(to_screen(p[0], p[1]), 5.0,
egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 220, 60)));
}
if resp.dragged() {
let d = resp.drag_delta();
if ui.input(|i| i.pointer.secondary_down()) {
self.sec_rot += d.x * 0.01;
} else if self.sec_tool == SecTool::View {
self.sec_pan[0] += d.x;
self.sec_pan[1] += d.y;
}
}
if resp.hovered() {
let sc = ui.input(|i| i.raw_scroll_delta.y);
if sc != 0.0 {
self.sec_zoom = (self.sec_zoom * (sc * 0.0015).exp()).clamp(0.05, 400.0);
}
}
if resp.clicked() && self.sec_tool == SecTool::Measure {
if let Some(pp) = resp.interact_pointer_pos() {
let dx = pp.x - center.x;
let dy = pp.y - center.y;
let lx = dx * cs + dy * sn;
let ly = -dx * sn + dy * cs;
let t = lx / scale + t_mid;
let z = -ly / scale + z_mid;
let mut pick = (t, z);
if self.snap_enabled {
let mut best = f32::MAX;
for p in &self.slice_points {
let d2 = (p.t - t).powi(2) + (p.z - z).powi(2);
if d2 < best { best = d2; pick = (p.t, p.z); }
}
}
self.sec_add_pick(pick.0, pick.1);
}
}
let axis_name = match self.section_axis { Some(SectionAxis::X)=>"X", Some(SectionAxis::Y)=>"Y", _=>"Дист" };
let ro = self.real_offset();
let (rt0, rt1, rz0, rz1) = match self.section_axis {
    Some(SectionAxis::X) => (t_min as f64 + ro[0], t_max as f64 + ro[0], z_min as f64 + ro[2], z_max as f64 + ro[2]),
    Some(SectionAxis::Y) => (t_min as f64 + ro[1], t_max as f64 + ro[1], z_min as f64 + ro[2], z_max as f64 + ro[2]),
    _ => (t_min as f64, t_max as f64, z_min as f64 + ro[2], z_max as f64 + ro[2]),
};
painter.text(rect.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP,
format!("{} {:.2}–{:.2} м   Z {:.2}–{:.2} м", axis_name, rt0, rt1, rz0, rz1),
egui::FontId::proportional(12.0), egui::Color32::from_rgb(150, 150, 160));
} else {
painter.text(rect.center(), egui::Align2::CENTER_CENTER,
"Постройте линию сечения (2 клика ЛКМ по облаку)",
egui::FontId::proportional(15.0), egui::Color32::from_rgb(150, 150, 160));
}
});
self.show_slice_window = open;
}
self.seg_panel(ctx);
self.smooth_panel(ctx);
if self.show_legend {
let mut open = true;
egui::Window::new("Легенда")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(300.0, 96.0)).default_size(egui::vec2(260.0, 320.0))
.show(ctx, |ui| {
if self.classified {
ui.label(egui::RichText::new("Классы (чекбокс = видимость)").strong());
let mut changed = false;
for &k in &[1usize, 3] {
ui.horizontal(|ui| {
Self::swatch(ui, Self::class_color(k));
if ui.checkbox(&mut self.class_visible[k],
format!("{} ({})", classify::CLASS_NAMES[k], self.class_counts[k])).changed() { changed = true; }
});
}
if changed { self.rebuild_display(); }
ui.separator();
} else {
let mname = match self.color_mode {
ColorMode::Rgb => "Облако (RGB)", ColorMode::Bright => "Облако (яркий)",
ColorMode::Height => "Высота (Z)", ColorMode::Intensity => "Интенсивность",
ColorMode::Mono => "Монохром",
};
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(200, 200, 200)); ui.label(mname); });
}
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 204, 0)); ui.checkbox(&mut self.walls_visible, "Стены"); });
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(0, 255, 255)); ui.label("Выделение"); });
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 0, 255)); ui.label("Измерения"); });
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(51, 255, 102)); ui.label("Коридор сечения"); });
ui.horizontal(|ui| { Self::swatch(ui, egui::Color32::from_rgb(255, 230, 60)); ui.label("Цель привязки"); });
ui.separator();
if let Some(c) = self.clouds.get(self.active) {
ui.label(format!("Активное: {}", c.name));
ui.label(format!("Точек: {}", c.points.len()));
}
ui.separator();
ui.add_enabled_ui(!self.selection.is_empty(), |ui| {
if ui.button("💾 Экспорт выбранных").clicked() { self.export_visible_classes(); }
});
});
self.show_legend = open;
}
if self.show_plan_window {
let mut open = true;
egui::Window::new("🗺 План (DTM)")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(420.0, 200.0)).default_size(egui::vec2(320.0, 210.0))
.show(ctx, |ui| {
ui.label("Отсечь всё выше рельефа на высоту:");
ui.horizontal(|ui| {
if ui.add_sized([150.0, 18.0], egui::Slider::new(&mut self.plan_height, 0.01..=5.0).show_value(false)).changed() {}
ui.add(egui::DragValue::new(&mut self.plan_height).speed(0.05).suffix(" м").clamp_range(0.01..=5.0));
});
ui.checkbox(&mut self.plan_thin, "Прореживание");
ui.add_enabled_ui(self.plan_thin, |ui| {
ui.horizontal(|ui| {
ui.label("Шаг:");
ui.add_sized([140.0, 18.0], egui::Slider::new(&mut self.plan_spacing, 0.01..=5.0).show_value(false));
ui.add(egui::DragValue::new(&mut self.plan_spacing).speed(0.05).suffix(" м").clamp_range(0.01..=5.0));
});
});
ui.separator();
ui.horizontal(|ui| {
if ui.button("💾 GeoTIFF").clicked() { self.export_plan_geotiff(); }
if ui.button("💾 LAS").clicked() { self.export_plan_las(); }
if ui.button("💾 DXF").clicked() { self.export_plan_dxf(); }
});
ui.label(egui::RichText::new("Ровные поля режутся до 1 точки/ячейка; углы, стены и перепады сохраняются целиком.").weak().small());
});
self.show_plan_window = open;
}
if self.show_classify_settings {
let mut open = true;
egui::Window::new("⚙ Настройки классификации")
.open(&mut open).movable(true).collapsible(true)
.constrain_to(crate::mobile_ui::window_safe_rect(ctx))
.default_pos(egui::pos2(420.0, 100.0)).default_size(egui::vec2(360.0, 380.0))
.show(ctx, |ui| {
ui.label(egui::RichText::new("Параметры SMRF-классификации").strong());
ui.label(egui::RichText::new("Наведите на ползунок — подсказка").weak().small());
ui.separator();
ui.label("Допуск «точка = земля» (м):");
ui.horizontal(|ui| {
ui.add_sized([180.0, 18.0], egui::Slider::new(&mut self.classify_params.et, 0.05..=0.8).show_value(false))
.on_hover_text("Вертикальный зазор над поверхностью рельефа, в пределах которого точка считается землёй.\n\nМеньше (0.1–0.2) → строже: заборы, машины и бордюры НЕ провалятся в землю, но на холмах земля может рваться.\nБольше (0.4–0.6) → мягче: земля захватывает склоны, но низкие объекты тоже уходят в землю.\n\nДля MLS (Livox/Hesai) на ровной сцене: 0.15–0.25.");
ui.add(egui::DragValue::new(&mut self.classify_params.et).speed(0.01).clamp_range(0.05..=0.8))
.on_hover_text("Текущее значение допуска «точка = земля» в метрах.");
});
ui.label("Множитель уклона к допуску:");
ui.horizontal(|ui| {
ui.add_sized([180.0, 18.0], egui::Slider::new(&mut self.classify_params.es, 0.0..=2.0).show_value(false))
.on_hover_text("Насколько допуск «расширяется» на крутых склонах: итоговый порог = Допуск + Множитель × уклон.\n\n0 → допуск одинаков везде (ровная сцена).\n0.5–1.0 → на холмах и откосах земля не теряется.\n2.0 → очень щедро: рискует захватить стены зданий и кусты на склоне.");
ui.add(egui::DragValue::new(&mut self.classify_params.es).speed(0.05).clamp_range(0.0..=2.0))
.on_hover_text("Текущий множитель уклона.");
});
ui.label("Уклон рельефа (rise/run):");
ui.horizontal(|ui| {
ui.add_sized([180.0, 18.0], egui::Slider::new(&mut self.classify_params.slope, 0.05..=0.5).show_value(false))
.on_hover_text("Порог для морфологического открытия: перепад высот больше slope × размер_окна считается ОБЪЕКТОМ (крыша, крона, забор), а не рельефом.\n\n0.05–0.10 → агрессивно: снимает даже низкие объекты, но может срезать крутые настоящие склоны.\n0.15 → баланс (0.15 ≈ 8.5°).\n0.3–0.5 → щадит рельеф, но крыши и кроны останутся «землёй».\n\nЕсли машины/заборы уходят в землю — УМЕНЬШАЙТЕ этот параметр.");
ui.add(egui::DragValue::new(&mut self.classify_params.slope).speed(0.01).clamp_range(0.05..=0.5))
.on_hover_text("Текущий порог уклона (rise/run).");
});
ui.label("Макс. уклон для допуска:");
ui.horizontal(|ui| {
ui.add_sized([180.0, 18.0], egui::Slider::new(&mut self.classify_params.slope_cap, 0.2..=2.0).show_value(false))
.on_hover_text("Потолок для локального уклона, чтобы на отвесных стенах/обрывах допуск не раздувался до бесконечности.\n\n0.5 → стены зданий не получают «льготу» и остаются не-землёй.\n2.0 → на отвесных склонах допуск вырастет сильно (риск).");
ui.add(egui::DragValue::new(&mut self.classify_params.slope_cap).speed(0.05).clamp_range(0.2..=2.0))
.on_hover_text("Текущий потолок уклона.");
});
ui.label("Размер ячейки сетки (м):");
ui.horizontal(|ui| {
ui.add_sized([180.0, 18.0], egui::Slider::new(&mut self.classify_params.cell, 0.1..=1.0).show_value(false))
.on_hover_text("Разрешение растра, на котором работает алгоритм.\n\n0.1–0.2 → детально, тонкие бордюры/заборы видны, но медленнее и больше памяти.\n0.3 → баланс для Livox/Hesai.\n0.5–1.0 → быстро, но мелкие объекты сливаются с землёй.\n\nМелкие заборы не видны при cell > 0.3.");
ui.add(egui::DragValue::new(&mut self.classify_params.cell).speed(0.05).clamp_range(0.1..=1.0))
.on_hover_text("Текущий размер ячейки в метрах.");
});
ui.separator();
ui.label(egui::RichText::new("Быстрый старт для MLS (Livox/Hesai):").strong().small());
ui.label(egui::RichText::new("Допуск 0.2 · Множитель 0.5 · Уклон 0.12 · Потолок 0.5 · Ячейка 0.2").monospace().small());
ui.separator();
ui.horizontal(|ui| {
if ui.button("🏷 Классифицировать")
.on_hover_text("Запустить классификацию с текущими ползунками. Окно закроется, результат появится в 3D-виде.")
.clicked() {
self.start_classification();
self.show_classify_settings = false;
}
if ui.button("Сбросить")
.on_hover_text("Вернуть значения по умолчанию.")
.clicked() {
self.classify_params = crate::tools::classify::ClassifyParams::default();
}
});
});
self.show_classify_settings = open;
}
crate::auto_plan::edit::draw_overlay(self, ctx);
self.auto_plan.show(ctx);
crate::auto_plan::cleanup::apply_requests(self);
        crate::auto_plan::apply_requests(self);
crate::app::help::show(self, ctx);
crate::app::help::show_full(self, ctx);
crate::app::georef::show(self, ctx);
self.license_show(ctx);
self.exit_prompt_modal(ctx);
    // Панели уже разложены, поэтому available_rect() — это область 3D-вида,
    // а не всё окно. Оверлеи остаются на слое Background и не перекрывают панели.
    crate::app::ui_overlays::draw_overlays(self, ctx);
crate::file_browser::show(ctx, self);
}
}
