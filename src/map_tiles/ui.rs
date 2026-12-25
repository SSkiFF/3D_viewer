//! Плавающее окно «Подложка карты и привязка СК» и отрисовка тайлов в сцене.

use glam::Mat4;

use crate::app::App;
use crate::map_tiles::loader::TileKey;
use crate::map_tiles::loader::{MAX_PARALLEL_REQUESTS, MAX_TILES_PER_PASS};
use crate::map_tiles::{
    cache, crs, tile_mercator_bounds, AreaMode, CoordFormat, CrsKind, MapInstance, MapSource,
    PkkLayer, TileMercator, INSTANCE_SRC, LABELS_SRC, NSPD_MAX_ZOOM, NSPD_WMS_TEMPLATE, PKK_SRC,
};

/// Бюджет тайлов на всю площадь квартала (22 x 22 = 484).
const MAX_TILES: usize = MAX_TILES_PER_PASS;
/// Максимум новых запросов за кадр.
const MAX_REQUESTS: usize = MAX_PARALLEL_REQUESTS;
/// Подложка рисуется на 5 см ниже плоскости чертежа (Z = 0): иначе плоские
/// линии КПТ/DWG мерцают из-за Z-fighting.
const MAP_QUAD_DEPTH_OFFSET: f32 = 0.05;
/// Оверлей НСПД лежит чуть выше подложки, но по-прежнему ниже чертежа.
const NSPD_QUAD_DEPTH_OFFSET: f32 = 0.04;

/// Каталог рядом с исполняемым файлом (на Android — кэш приложения).
fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| dirs::cache_dir())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// Окно подложки и привязки.
pub fn show(app: &mut App, ctx: &egui::Context) {
    // Низ облака: отфильтрованный (нижний процентиль) минимум Z в реальных координатах.
    let bottom_z = app.cloud_bottom_real_z();
    let now = ctx.input(|i| i.time);
    let map = &mut app.map;

    if !map.open {
        return;
    }

    let mut open = true;
    egui::Window::new("🗺 Подложка карты и привязка СК")
        .open(&mut open)
        .collapsible(true)
        .resizable(true)
        // Уже и выше: узкая колонка не закрывает сцену, а контент идёт вниз.
        .default_width(340.0)
        .min_width(300.0)
        .max_width(400.0)
        .default_height(760.0)
        .min_height(420.0)
        .vscroll(true)
        // Ниже верхней панели инструментов и правее окна привязки по точкам.
        .default_pos([420.0, 96.0])
        // Непрозрачный фон: карта и кнопки тулбара не просвечивают сквозь текст.
        .frame(egui::Frame::window(&ctx.style()).fill(egui::Color32::from_rgb(28, 31, 38)))
        .show(ctx, |ui| {
            ui.label("Источник");
            ui.horizontal_wrapped(|ui| {
                let mut changed = false;
                for (label, source) in MapSource::ALL {
                    if ui.selectable_label(map.source == source, label).clicked() {
                        map.source = source;
                        changed = true;
                    }
                }
                if changed {
                    // Любая смена источника, включая «Выкл», гасит старые тайлы
                    // сразу: текстуры, GPU-квады и очередь загрузок. Дисковый
                    // кэш при этом сохраняется.
                    map.reset_tiles();
                    map.warn = None;
                    // При включении подложки сразу подтягиваем её к низу облака.
                    if map.source != MapSource::Off && map.auto_z {
                        if let Some(z) = bottom_z {
                            map.z_height = z as f32;
                        }
                    }
                    // Мгновенная перерисовка сцены без подложки.
                    ctx.request_repaint();
                }
            });
            ui.separator();
            // --- Слой НСПД: каждый элемент своей строкой (панель узкая) ---
            let mut pkk = map.pkk;
            if ui
                .checkbox(&mut pkk, "Слой НСПД Росреестр")
                .on_hover_text("Прозрачный WMS-оверлей портала НСПД (nspd.gov.ru, EPSG:3857)")
                .changed()
            {
                map.pkk = pkk;
                map.reset_pkk();
            }
            if map.pkk {
                ui.indent("nspd_block", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (label, layer) in PkkLayer::ALL {
                            if ui
                                .selectable_label(map.pkk_layer_id == layer.nspd_id(), label)
                                .clicked()
                                && map.pkk_layer_id != layer.nspd_id()
                            {
                                map.pkk_layer = layer;
                                map.pkk_layer_id = layer.nspd_id();
                                map.reset_pkk();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("ID слоя:");
                        let mut id = map.pkk_layer_id;
                        if ui
                            .add(egui::DragValue::new(&mut id).speed(1.0).clamp_range(1..=9_999_999u32))
                            .on_hover_text("Номер слоя сервиса НСПД (36048, 36049, 36071, 36940…)")
                            .changed()
                            && id != map.pkk_layer_id
                        {
                            map.pkk_layer_id = id;
                            map.reset_pkk();
                        }
                        if ui
                            .small_button("↺")
                            .on_hover_text("Сбросить к «Земельные участки» (36048)")
                            .clicked()
                        {
                            map.pkk_layer = PkkLayer::Parcels;
                            map.pkk_layer_id = PkkLayer::Parcels.nspd_id();
                            map.reset_pkk();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Прозрачность НСПД:");
                        ui.add(egui::Slider::new(&mut map.pkk_opacity, 0.1..=1.0).show_value(true));
                    });
                    ui.collapsing("Шаблон URL WMS (НСПД)", |ui| {
                        let mut tpl = map.nspd_template.clone();
                        if ui
                            .add(
                                egui::TextEdit::multiline(&mut tpl)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(NSPD_WMS_TEMPLATE),
                            )
                            .on_hover_text(
                                "Подстановки: {layer}, {z}, {x}, {y}, {min_x}, {min_y}, {max_x}, {max_y}, {bbox}",
                            )
                            .changed()
                        {
                            map.nspd_template = tpl;
                            map.reset_pkk();
                        }
                        ui.label(
                            egui::RichText::new(
                                "Пусто — встроенный WMS 1.1.1 nspd.gov.ru (EPSG:3857, PNG)",
                            )
                            .weak()
                            .small(),
                        );
                        if ui
                            .small_button("Сброс шаблона")
                            .on_hover_text("Вернуть встроенный шаблон WMS НСПД")
                            .clicked()
                        {
                            map.nspd_template.clear();
                            map.reset_pkk();
                        }
                    });
                });
            }
            if let Some(err) = &map.pkk_error {
                ui.label(
                    egui::RichText::new(format!("⚠ НСПД недоступен (слой {})", map.pkk_layer_id))
                        .color(egui::Color32::from_rgb(240, 170, 90))
                        .small(),
                );
                // Полный ответ сервера: по нему видно, что именно он просит.
                ui.collapsing("Что ответил НСПД", |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(err.as_str()).small().monospace())
                            .wrap()
                            .selectable(true),
                    );
                    ui.horizontal(|ui| {
                        if ui.small_button("📋 Копировать").clicked() {
                            ui.ctx().copy_text(err.clone());
                        }
                        ui.label(
                            egui::RichText::new("Карта работает и без оверлея")
                                .weak()
                                .small(),
                        );
                    });
                });
            }
            if map.pkk {
                let done = map.pkk_loaded.len();
                let pend = map.pkk_pending.len();
                let fail = map.pkk_failed.len();
                ui.label(
                    egui::RichText::new(format!(
                        "НСПД: загружено {done}, в очереди {pend}, ошибок {fail}"
                    ))
                    .weak()
                    .small(),
                );
                if let Some(last) = &map.pkk_last {
                    let short: String = last.chars().take(70).collect();
                    ui.add(
                        egui::Label::new(egui::RichText::new(short).weak().small())
                            .truncate(),
                    )
                    .on_hover_text(last);
                }
            }
            ui.horizontal(|ui| {
                ui.label("Прозрачность подложки:");
                ui.add(egui::Slider::new(&mut map.opacity, 0.0..=1.0).show_value(true));
            });
            ui.separator();
            ui.label(egui::RichText::new("Чёткость / Зум тайлов").strong());
            let mut auto = map.zoom_auto;
            if ui
                .checkbox(&mut auto, "Авто-зум")
                .on_hover_text("Подбирать зум по размеру области (иначе — вручную ползунком)")
                .changed()
            {
                map.zoom_auto = auto;
            }
            // НСПД отдаёт WMS только до z = 18 — не даём уехать глубже.
            let max_z = if map.pkk {
                map.source.max_zoom().min(NSPD_MAX_ZOOM).max(12)
            } else {
                map.source.max_zoom().max(12)
            };
            let mut z_sel = map.zoom_manual.clamp(12, max_z);
            ui.horizontal(|ui| {
                ui.label("Детализация (Z):");
                if ui
                    .add(egui::Slider::new(&mut z_sel, 12..=max_z).show_value(true))
                    .on_hover_text("Чем больше Z, тем детальнее и читаемее тайлы (12..19)")
                    .changed()
                {
                    map.zoom_manual = z_sel;
                    // Ручная подстройка чёткости сама выключает авто-режим.
                    map.zoom_auto = false;
                }
            });
            let active_z = if map.zoom_auto { map.last_zoom } else { map.zoom_manual };
            let res = map.zoom_resolution_m(active_z);
            ui.label(
                egui::RichText::new(format!(
                    "Z = {} ({}) ~{:.2} м/пикс · тайлов: {}/{}",
                    active_z,
                    if map.zoom_auto { "авто" } else { "вручную" },
                    res,
                    map.tiles_loaded,
                    map.tiles_wanted
                ))
                .small(),
            );
            // Реальный зум мог быть понижен, чтобы покрыть весь квартал целиком.
            if map.last_zoom < active_z.min(19) {
                ui.label(
                    egui::RichText::new(format!(
                        "Зум понижен до Z = {} — иначе весь квартал не влез бы в {} тайлов (был бы «кусок» карты).",
                        map.last_zoom, MAX_TILES
                    ))
                    .weak()
                    .small(),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("🔄 Обновить тайлы")
                    .on_hover_text(
                        "Перезагрузить видимую область с новой детализацией (дисковый кэш сохраняется)",
                    )
                    .clicked()
                {
                    map.reset_tiles();
                    ctx.request_repaint();
                }
                if ui
                    .small_button("🔎 Максимум")
                    .on_hover_text("Максимальная детализация источника")
                    .clicked()
                {
                    map.zoom_auto = false;
                    map.zoom_manual = map.source.max_zoom();
                    map.reset_tiles();
                    ctx.request_repaint();
                }
                if ui
                    .small_button("🔭 Авто")
                    .on_hover_text("Вернуть авто-подбор зума по области")
                    .clicked()
                {
                    map.zoom_auto = true;
                    map.reset_tiles();
                    ctx.request_repaint();
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut map.auto_z, "Z по низу облака");
                ui.add_enabled_ui(!map.auto_z, |ui| {
                    ui.label("Высота Z, м:");
                    ui.add(egui::DragValue::new(&mut map.z_height).speed(0.5));
                });
                if ui
                    .button("⤓ К низу облака")
                    .on_hover_text("Поставить подложку на подошву облака точек")
                    .clicked()
                {
                    if let Some(z) = bottom_z {
                        map.z_height = z as f32;
                    }
                }
            });
            if map.auto_z {
                if let Some(z) = bottom_z {
                    map.z_height = z as f32;
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("Поиск и создание тайлов по точке").strong());
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut map.area_mode, AreaMode::Scene, "По облаку / чертежу");
                ui.selectable_value(&mut map.area_mode, AreaMode::Coord, "По координате и радиусу");
            });
            if map.area_mode == AreaMode::Coord {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut map.coord_format, CoordFormat::Msk, "МСК (X, Y)");
                    ui.selectable_value(
                        &mut map.coord_format,
                        CoordFormat::Wgs84,
                        "WGS84 (Широта, Долгота)",
                    );
                });
                ui.horizontal_wrapped(|ui| match map.coord_format {
                    CoordFormat::Msk => {
                        ui.label("X:");
                        ui.add(egui::DragValue::new(&mut map.coord_x).speed(1.0).max_decimals(3));
                        ui.label("Y:");
                        ui.add(egui::DragValue::new(&mut map.coord_y).speed(1.0).max_decimals(3));
                    }
                    CoordFormat::Wgs84 => {
                        ui.label("Широта:");
                        ui.add(
                            egui::DragValue::new(&mut map.coord_lat)
                                .speed(0.000_01)
                                .max_decimals(7),
                        );
                        ui.label("Долгота:");
                        ui.add(
                            egui::DragValue::new(&mut map.coord_lon)
                                .speed(0.000_01)
                                .max_decimals(7),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let picking = map.pt_pick;
                    let label = if picking { "🎯 Кликните по сцене..." } else { "🎯 Указать на сцене" };
                    if ui
                        .add_enabled(!picking, egui::Button::new(label))
                        .on_hover_text("Заполнить координаты точки кликом по 3D-сцене")
                        .clicked()
                    {
                        map.pt_pick = true;
                        map.status = Some("Укажите точку кликом по 3D-сцене (Esc — отмена)".to_string());
                        ctx.request_repaint();
                    }
                    if picking && ui.small_button("✕").clicked() {
                        map.pt_pick = false;
                        map.status = Some("Выбор точки отменён".to_string());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Радиус, м:");
                    ui.add(egui::DragValue::new(&mut map.radius_m).speed(5.0).max_decimals(0).clamp_range(20.0..=20000.0));
                    let can = map.source != MapSource::Off;
                    if ui
                        .add_enabled(can, egui::Button::new("📥 Создать подложку"))
                        .on_hover_text(
                            "Добавить отдельную подложку в дерево сцены (по центру и радиусу)",
                        )
                        .clicked()
                    {
                        let (cx, cy) = match map.coord_format {
                            CoordFormat::Msk => (map.coord_x, map.coord_y),
                            CoordFormat::Wgs84 => {
                                map.latlon_to_xy(map.coord_lat, map.coord_lon)
                            }
                        };
                        let r = map.radius_m.max(20.0);
                        let id = map.next_instance;
                        map.next_instance += 1;
                        let name = format!("Подложка {} ({:.0} м)", id, r);
                        let status = format!("Добавлена подложка: {name}");
                        map.instances.push(MapInstance {
                            id,
                            name,
                            source: map.source,
                            center: (cx, cy),
                            half: (r, r),
                            radius: r,
                            z: map.z_height as f64,
                            visible: true,
                            opacity: map.opacity,
                            textures: Default::default(),
                            loaded: Default::default(),
                            pending: Default::default(),
                            failed: Default::default(),
                        });
                        map.status = Some(status);
                        ctx.request_repaint();
                    }
                });
            }
            ui.separator();

            ui.label(egui::RichText::new("Система координат (ГОСТ 32453-2017)").strong());
            ui.horizontal_wrapped(|ui| {
                for (label, kind) in CrsKind::ALL {
                    if ui.selectable_label(map.crs_kind == kind, label).clicked() {
                        if kind == CrsKind::Custom {
                            let name = format!("{} (клон)", map.crs_name());
                            let proj = map.params();
                            map.custom = crs::CustomCrs { name, proj };
                        }
                        map.crs_kind = kind;
                    }
                }
                if ui
                    .button("📂 Открыть СК...")
                    .on_hover_text("JSON, Trimble DAM/CSD/DC, .prj (WKT), PROJ, файлы без расширения")
                    .clicked()
                {
                    let dlg = crate::platform_io::FileDialog::new()
                        .set_directory(exe_dir())
                        .add_filter("Все файлы", &["*"])
                        .add_filter("СК (JSON)", &["json"])
                        .add_filter("Trimble (DAM/CSD/DC)", &["dam", "csd", "dc", "txt"])
                        .add_filter("Проекция (PRJ/WKT)", &["prj", "wkt"])
                        .add_filter("PROJ", &["proj", "txt"]);
                    if let Some(path) = dlg.pick_file() {
                        match crs::import_crs(&path) {
                            Ok(c) => {
                                map.custom = c;
                                map.crs_kind = CrsKind::Custom;
                                map.status =
                                    Some("СК импортирована — проверьте параметры справа".into());
                            }
                            Err(e) => map.status = Some(format!("Ошибка СК: {e}")),
                        }
                    }
                }
            });

            match map.crs_kind {
                CrsKind::Msk => {
                    let list = crs::builtin_msk();
                    if map.msk_idx >= list.len() {
                        map.msk_idx = 0;
                    }
                    let current = list
                        .get(map.msk_idx)
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "МСК".to_string());
                    ui.horizontal(|ui| {
                        ui.label("🔎 Поиск СК:");
                        ui.text_edit_singleline(&mut map.msk_search);
                    });
                    let query = map.msk_search.clone();
                    let found = crs::search_presets(&list, &query);
                    egui::ComboBox::from_label("МСК")
                        .selected_text(current)
                        .width(340.0)
                        .show_ui(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(280.0)
                                .id_source("msk_presets")
                                .show(ui, |ui| {
                                    for i in found.iter().copied() {
                                        let name = list[i].name.as_str();
                                        if ui.selectable_label(map.msk_idx == i, name).clicked() {
                                            map.msk_idx = i;
                                        }
                                    }
                                });
                        });
                    ui.horizontal(|ui| {
                        ui.label("Поправка FE/FN, м:");
                        ui.add(egui::DragValue::new(&mut map.fe_extra).speed(1000.0).prefix("FE "));
                        if ui
                            .add(egui::DragValue::new(&mut map.fn_extra).speed(1000.0).prefix("FN "))
                            .changed()
                        {
                            map.fn_manual = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("FN −6 000 000").clicked() {
                            map.fn_extra = -6_000_000.0;
                            map.fn_manual = true;
                        }
                        if ui.button("FN −7 000 000").clicked() {
                            map.fn_extra = -7_000_000.0;
                            map.fn_manual = true;
                        }
                        if ui.button("Авто FN").clicked() {
                            map.fn_extra = 0.0;
                            map.fn_manual = false;
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Справочник: {} записей (МСК-01..92, зоны, СК-63) · найдено {}",
                            list.len(),
                            found.len()
                        ))
                        .weak(),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Если точка уехала в Африку — задайте FN (север) выбранной СК или импортируйте DAM/.prj",
                        )
                        .weak(),
                    );
                }
                CrsKind::Sk42 => {
                    ui.add(egui::Slider::new(&mut map.sk42_zone, 1..=32).text("Зона СК-42"));
                }
                CrsKind::Gsk2011 => {
                    ui.add(egui::Slider::new(&mut map.gsk_zone, 1..=32).text("Зона ГСК-2011"));
                }
                CrsKind::Utm => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut map.utm_zone, 1..=60).text("Зона UTM"));
                        ui.checkbox(&mut map.utm_south, "Южное полушарие");
                    });
                }
                CrsKind::Custom => {
                    let mut c = map.custom.clone();
                    ui.horizontal(|ui| {
                        ui.label("Название:");
                        ui.text_edit_singleline(&mut c.name);
                    });
                    {
                        let p = &mut c.proj;
                        ui.horizontal(|ui| {
                            ui.label("Осевой меридиан L0:");
                            ui.checkbox(&mut map.lon_dms, "ГМС");
                            if map.lon_dms {
                                if map.lon_dms_text.is_empty() {
                                    map.lon_dms_text = crs::format_dms(p.lon0_deg);
                                }
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut map.lon_dms_text)
                                            .desired_width(150.0)
                                            .hint_text("30° 57' 00.00\""),
                                    )
                                    .changed()
                                {
                                    if let Some(v) = crs::parse_dms(&map.lon_dms_text) {
                                        p.lon0_deg = v;
                                    }
                                }
                            } else {
                                if ui
                                    .add(egui::DragValue::new(&mut p.lon0_deg).speed(0.1))
                                    .changed()
                                {
                                    map.lon_dms_text = crs::format_dms(p.lon0_deg);
                                }
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "= {} ({:.5}°)",
                                    crs::format_dms(p.lon0_deg),
                                    p.lon0_deg
                                ))
                                .weak(),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("False Easting FE / False Northing FN, м:");
                            ui.add(egui::DragValue::new(&mut p.false_easting).speed(1.0));
                            ui.add(egui::DragValue::new(&mut p.false_northing).speed(1.0));
                        });
                        ui.horizontal(|ui| {
                            ui.label("Масштаб m0:");
                            ui.add(egui::DragValue::new(&mut p.k0).speed(0.000001));
                        });
                        let ell = p.ellipsoid;
                        egui::ComboBox::from_label("Эллипсоид")
                            .selected_text(ell.name())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut p.ellipsoid,
                                    crs::Ellipsoid::Krasovsky,
                                    "Красовского",
                                );
                                ui.selectable_value(
                                    &mut p.ellipsoid,
                                    crs::Ellipsoid::Gsk2011,
                                    "ГСК-2011",
                                );
                                ui.selectable_value(
                                    &mut p.ellipsoid,
                                    crs::Ellipsoid::Wgs84,
                                    "WGS-84",
                                );
                            });
                        ui.label("Гельмерт: сдвиги dx, dy, dz в м, повороты wx, wy, wz в угл. сек '', m в ppm:");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut p.helmert.dx).speed(0.1).prefix("dx "));
                            ui.add(egui::DragValue::new(&mut p.helmert.dy).speed(0.1).prefix("dy "));
                            ui.add(egui::DragValue::new(&mut p.helmert.dz).speed(0.1).prefix("dz "));
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut p.helmert.wx).speed(0.01).prefix("wx "));
                            ui.add(egui::DragValue::new(&mut p.helmert.wy).speed(0.01).prefix("wy "));
                            ui.add(egui::DragValue::new(&mut p.helmert.wz).speed(0.01).prefix("wz "));
                        });
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut p.helmert.m).speed(0.01).prefix("m "));
                        });
                    }
                    if ui.button("💾 Сохранить СК...").clicked() {
                        let dlg = crate::platform_io::FileDialog::new()
                            .set_directory(exe_dir())
                            .set_file_name("crs.json")
                            .add_filter("СК (JSON)", &["json"]);
                        if let Some(path) = dlg.save_file() {
                            map.status = Some(match crs::save_custom(&path, &c) {
                                Ok(_) => "СК сохранена".to_string(),
                                Err(e) => format!("Ошибка сохранения: {e}"),
                            });
                        }
                    }
                    map.custom = c;
                }
            }

            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut map.swap_xy, "Поменять оси X ↔ Y (геодезический порядок)")
                    .on_hover_text(
                        "Выкл.: X = Восток (Easting), Y = Север (Northing) — как в CAD/LAS. \
                         Вкл.: X = Север, Y = Восток — геодезический порядок.",
                    )
                    .changed()
                {
                    map.swap_manual = true;
                }
                ui.label(format!("Текущая: {}", map.crs_name()));
            });
            if let Some(url) = &map.first_url {
                ui.label(
                    egui::RichText::new(format!("URL тайла: {url}"))
                        .weak()
                        .small(),
                );
            }
            if let Some(warn) = &map.warn {
                ui.label(egui::RichText::new(format!("⚠ {warn}")).color(egui::Color32::LIGHT_RED));
            }
            ui.separator();

            ui.label(egui::RichText::new("Сдвиг карты относительно чертежа").strong());
            ui.label(
                egui::RichText::new(
                    "Двигается растр (карта/НСПД), чертёж стоит на месте. Шаг не влияет на масштаб — только сдвиг.",
                )
                .weak()
                .small(),
            );
            ui.horizontal(|ui| {
                ui.label("Шаг:");
                for step in [0.1f64, 1.0, 5.0, 20.0, 100.0] {
                    ui.selectable_value(&mut map.nudge_step, step, format!("{step} м"));
                }
            });
            let step = map.nudge_step;
            // Каждое нажатие применяется сразу: пересчёт и кнопка «Сместить» не нужны.
            ui.horizontal(|ui| {
                ui.label("Сдвинуть:");
                for (glyph, hint, east, north) in [
                    ("⬆", "Карта на север", 0.0, 1.0),
                    ("⬇", "Карта на юг", 0.0, -1.0),
                    ("⬅", "Карта на запад", -1.0, 0.0),
                    ("➡", "Карта на восток", 1.0, 0.0),
                ] {
                    if ui.button(glyph).on_hover_text(hint).clicked() {
                        map.nudge_east += step * east;
                        map.nudge_north += step * north;
                        map.commit_nudge();
                        ctx.request_repaint();
                    }
                }
                if ui
                    .button("↺ Сбросить")
                    .on_hover_text("Вернуть карту в исходное положение (все сдвиги = 0)")
                    .clicked()
                {
                    map.reset_nudge();
                    ctx.request_repaint();
                }
            });
            ui.label(
                egui::RichText::new(format!(
                    "карта сдвинута: dE {:+.1} м, dN {:+.1} м",
                    map.offset_east, map.offset_north
                ))
                .weak()
                .small(),
            );
            ui.separator();

            // Прогресс загрузки тайлов и диагностика.
            if map.source != MapSource::Off {
                let loaded = map.tiles_loaded;
                let pending = map.pending.len();
                let wanted = map.tiles_wanted.max(loaded + pending);
                let frac = if wanted > 0 {
                    loaded as f32 / wanted as f32
                } else {
                    0.0
                };
                let text = format!(
                    "Загружено тайлов: {loaded} / В очереди: {pending} / Ошибок: {}",
                    map.tiles_failed
                );
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(text)
                        .desired_width(ui.available_width()),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Z = {}", map.last_zoom));
                    if let Some((lat, lon)) = map.center {
                        ui.label(format!("центр: {lat:.5}°, {lon:.5}°"));
                    }
                    if map.cancel {
                        if ui.button("▶ Продолжить загрузку").clicked() {
                            map.cancel = false;
                        }
                    } else if ui.button("⏹ Отмена загрузки").clicked() {
                        map.cancel = true;
                        map.pending.clear();
                    }
                    if ui.button("🔄 Перезагрузить тайлы").clicked() {
                        map.graveyard.extend(map.textures.drain().map(|(_, h)| h));
                        map.loaded.clear();
                        map.gpu_quads.clear();
                        map.gpu_epoch += 1;
                        map.pending.clear();
                        map.failed.clear();
                        map.tiles_failed = 0;
                        map.last_error = None;
                        map.cancel = false;
                    }
                });
                if map.tiles_wanted == 0 {
                    ui.label(
                        egui::RichText::new(
                            "Подложке не к чему привязаться: нет видимого облака точек",
                        )
                        .weak(),
                    );
                }
            }
            if now - map.cache_checked_at > 5.0 {
                map.cache_size = cache::current_size();
                map.cache_checked_at = now;
            }
            ui.horizontal(|ui| {
                let size = if map.cache_size >= 1024 * 1024 {
                    format!("{:.1} МБ", map.cache_size as f64 / (1024.0 * 1024.0))
                } else {
                    format!("{:.0} КБ", map.cache_size as f64 / 1024.0)
                };
                ui.label(format!("Кэш тайлов: {size} (лимит 2 ГБ)"));
                if ui.button("🧹 Очистить карты и выйти").clicked() {
                    let _ = cache::clear_all();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            if let Some(status) = &map.status {
                ui.label(egui::RichText::new(status).weak());
            }
            if let Some(err) = &map.last_error {
                ui.label(egui::RichText::new(format!("⚠ {err}")).color(egui::Color32::LIGHT_RED));
            }
        });
    map.open = open;
}

/// Рисует тайлы подложки поверх 3D-сцены (проекция углов тайлов камерой).
/// Упаковка ключа тайла в u64 для GPU-кэша.
fn tile_uid(k: &TileKey) -> u64 {
    ((k.src as u64) << 56) | ((k.z as u64) << 48) | ((k.x as u64) << 24) | (k.y as u64)
}

pub fn draw_scene(app: &mut App, ctx: &egui::Context) {
    let Some(view) = app.map_view else { return };
    let offset = app.real_offset();
    let rect = ctx.available_rect();

    if !app.map.is_on() && !app.map.pkk {
        // «Выкл»: основная подложка гаснет сразу — освобождаем текстуры,
        // GPU-квады и очередь загрузок, запоздавшие ответы mpsc отбрасываем.
        let map = &mut app.map;
        // Текстуры, освобождённые в прошлом кадре, удаляем сейчас.
        map.graveyard.clear();
        let had = !map.gpu_quads.is_empty()
            || !map.gpu_tiles.is_empty()
            || !map.loaded.is_empty()
            || !map.textures.is_empty()
            || !map.pending.is_empty()
            || !map.pkk_loaded.is_empty()
            || !map.pkk_pending.is_empty();
        if had {
            map.reset_tiles();
            map.reset_pkk();
            ctx.request_repaint();
        } else {
            // Запоздавшие ответы фоновых загрузок не возвращают подложку.
            map.loader.discard();
        }
    } else if let Some((mn, mx)) = app.scene_bounds_real() {
    let auto_bottom = app.cloud_bottom_real_z();

    let map = &mut app.map;
    // Освобождаем текстуры прошлого кадра: их меши уже отрисованы.
    map.graveyard.clear();
    let vp = Mat4::from_cols_array_2d(&view.vp);

    // Подложка всегда подтягивается к низу облака (нижний процентиль Z, без
    // шумовых выбросов вниз). Работает и при закрытом окне настроек.
    if map.auto_z {
        if let Some(z) = auto_bottom {
            map.z_height = z as f32;
        }
    }

    // Автоопределение осей: Восток не превышает ~4.5 млн, Север (с учётом
    // False Northing) бывает 6+ млн. Если X > 4.5 млн, а Y < 4.5 млн — в файле
    // геодезический порядок (X = Север), включаем перестановку осей.
    if !map.swap_manual {
        let cx = (mn.x + mx.x) * 0.5;
        let cy = (mn.y + mx.y) * 0.5;
        map.swap_xy = cx.abs() > 4_500_000.0 && cy.abs() < 4_500_000.0;
    }

    // Автоподбор False Northing: у местных СК север часто записан без префикса
    // (644 000 вместо 6 644 000). Если центр уехал вне России — пробуем варианты.
    if !map.fn_manual && map.crs_kind != CrsKind::Custom {
        let cx = (mn.x + mx.x) * 0.5;
        let cy = (mn.y + mx.y) * 0.5;
        let in_ru = |la: f64, lo: f64| (41.0..=82.0).contains(&la) && (19.0..=191.0).contains(&lo);
        let (la0, lo0) = map.xy_to_latlon(cx, cy);
        if !in_ru(la0, lo0) {
            let base = map.fn_extra;
            for cand in [-6_000_000.0, -7_000_000.0, 6_000_000.0, 7_000_000.0, -6_500_000.0, -7_500_000.0] {
                map.fn_extra = base + cand;
                let (la, lo) = map.xy_to_latlon(cx, cy);
                if in_ru(la, lo) {
                    break;
                }
            }
            if !in_ru(map.xy_to_latlon(cx, cy).0, map.xy_to_latlon(cx, cy).1) {
                map.fn_extra = base;
            }
        }
    }

    // Только 4 угла габаритной коробки (f64) -> WGS84 -> Web Mercator.
    let mut m_min = (f64::INFINITY, f64::INFINITY);
    let mut m_max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let src_merc = map.source.mercator();
    for (x, y) in [(mn.x, mn.y), (mx.x, mn.y), (mx.x, mx.y), (mn.x, mx.y)] {
        let (lat, lon) = map.xy_to_latlon(x, y);
        // Номер тайла Яндекса считается в эллиптическом Меркаторе EPSG:3395,
        // остальные источники — в сферическом Web Mercator.
        let (mx_, my_) = match src_merc {
            TileMercator::Elliptic => crs::lonlat_to_mercator_3395(lat, lon),
            TileMercator::Web => crs::lonlat_to_mercator(lat, lon),
        };
        m_min.0 = m_min.0.min(mx_);
        m_min.1 = m_min.1.min(my_);
        m_max.0 = m_max.0.max(mx_);
        m_max.1 = m_max.1.max(my_);
    }
    // Запас 500 м по периметру, чтобы подложка «коробом» выходила за облако.
    const MARGIN_M: f64 = 500.0;
    let mut m_min = (m_min.0 - MARGIN_M, m_min.1 - MARGIN_M);
    let mut m_max = (m_max.0 + MARGIN_M, m_max.1 + MARGIN_M);
    m_min.0 += map.offset_east;
    m_max.0 += map.offset_east;
    m_min.1 += map.offset_north;
    m_max.1 += map.offset_north;

    // Диагностика: центр подложки в градусах.
    let (clat, clon) =
        crs::mercator_to_lonlat((m_min.0 + m_max.0) * 0.5, (m_min.1 + m_max.1) * 0.5);
    map.center = Some((clat, clon));
    map.warn = crs::validate_latlon(clat, clon);

    // Габариты сетки тайлов на заданном зуме.
    let tiles_at = |z: u8| -> (u32, u32, u32, u32, f64) {
        let n = 2f64.powi(z as i32);
        let size = crs::MERC_WORLD / n;
        let limit = n - 1.0;
        let x0 = ((m_min.0 + crs::MERC_WORLD / 2.0) / size).floor().clamp(0.0, limit);
        let x1 = ((m_max.0 + crs::MERC_WORLD / 2.0) / size).floor().clamp(0.0, limit);
        let y0 = ((crs::MERC_WORLD / 2.0 - m_max.1) / size).floor().clamp(0.0, limit);
        let y1 = ((crs::MERC_WORLD / 2.0 - m_min.1) / size).floor().clamp(0.0, limit);
        (
            x0 as u32,
            x1 as u32,
            y0 as u32,
            y1 as u32,
            (x1 - x0 + 1.0) * (y1 - y0 + 1.0),
        )
    };

    let src = map.source;
    let max_z = src.max_zoom().max(2);
    // Полное покрытие квартала важнее сверхдетализации: если на запрошенном
    // зуме площадь не влезает в бюджет тайлов, зум понижается — иначе на
    // экране оказывается «кусок» карты вокруг центра, а не весь квартал.
    let fit_zoom = |z_req: u8| -> u8 {
        let mut z = z_req;
        while z > 2 {
            if tiles_at(z).4 <= MAX_TILES as f64 { break; }
            z -= 1;
        }
        z
    };
    let z_req = if map.zoom_auto { max_z } else { map.zoom_manual.clamp(12, max_z) };
    let z = fit_zoom(z_req);
    let z_auto = fit_zoom(max_z);
    let (tx0, tx1, ty0, ty1, area_count) = tiles_at(z);

    let merc = src.mercator();
    let z_local = (map.z_height as f64 - offset[2]) as f32;
    map.last_zoom = z;

    // Подгрузка: тайлы идут от центра взгляда камеры к краям.
    let mut requested = 0usize;
    // Окно вокруг центра взгляда камеры (или центра области, если камера вне
    // габаритов): при сдвиге камеры догружаются новые тайлы.
    let (mut cx_tile, mut cy_tile) = ((tx0 + tx1) / 2, (ty0 + ty1) / 2);
    if let Some((vx, vy)) = map.view_center {
        let (lat, lon) = map.xy_to_latlon(vx - map.offset_east, vy - map.offset_north);
        let (vmx, vmy) = match merc {
            TileMercator::Elliptic => crs::lonlat_to_mercator_3395(lat, lon),
            TileMercator::Web => crs::lonlat_to_mercator(lat, lon),
        };
        if vmx.is_finite() && vmy.is_finite() {
            let size = crs::MERC_WORLD / 2f64.powi(z as i32);
            let ctx_ = ((vmx + crs::MERC_WORLD / 2.0) / size).floor();
            let cty = ((crs::MERC_WORLD / 2.0 - vmy) / size).floor();
            if ctx_.is_finite() && cty.is_finite() {
                cx_tile = (ctx_.max(0.0) as u32).clamp(tx0, tx1);
                cy_tile = (cty.max(0.0) as u32).clamp(ty0, ty1);
            }
        }
    }
    // Весь квартал, а не окно вокруг центра: тайлы обходятся от центра взгляда
    // камеры к краям, поэтому первым приходит то, что видно на экране.
    let mut cells: Vec<(u32, u32, u32)> = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let d = (tx as i64 - cx_tile as i64).abs() + (ty as i64 - cy_tile as i64).abs();
            cells.push((d as u32, tx, ty));
        }
    }
    cells.sort_by_key(|c| c.0);
    let budget = (MAX_TILES as f64).min(area_count).max(1.0) as usize;
    let wanted: Vec<TileKey> = cells
        .iter()
        .take(budget)
        .map(|(_, tx, ty)| TileKey { src: src.id(), z, x: *tx, y: *ty })
        .collect();
    map.tiles_wanted = wanted.len();
    map.tiles_loaded = wanted
        .iter()
        .filter(|key| map.loaded.contains(*key) || map.textures.contains_key(*key))
        .count();
    // Защита от переполнения GPU-памяти: при сотнях тайлов (частые смены зума)
    // сбрасываем набор и перечитываем видимое окно из дискового кэша.
    if map.gpu && map.loaded.len() + map.pkk_loaded.len() > 2 * MAX_TILES + 64 {
        map.reset_tiles();
        map.reset_pkk();
        ctx.request_repaint();
    }
    if !map.cancel {
        for key in &wanted {
            if map.loaded.contains(key)
                || map.textures.contains_key(key)
                || map.pending.contains(key)
                || map.failed.contains(key)
            {
                continue;
            }
            // Ограничиваем не кадр, а число одновременных запросов: иначе за
            // полсекунды улетают сотни запросов и сервер начинает отказывать.
            if requested >= MAX_REQUESTS || map.pending.len() >= MAX_REQUESTS {
                break;
            }
            if src.url(key.z, key.x, key.y).is_some() {
                if map.first_url.is_none() {
                    map.first_url = src.url(key.z, key.x, key.y);
                }
                map.pending.insert(*key);
                map.loader.request_map_tile(*key, src, ctx.clone());
                requested += 1;
            }
        }
    }

    // Готовые тайлы -> текстуры. Ключ источника различает основную подложку,
    // оверлей ПКК и отдельные подложки сцены.
    for reply in map.loader.poll() {
        let key = reply.key;
        let result = reply.bytes;
        let data_z = reply.data_z;
        let url = reply.url;
        if key.src == LABELS_SRC {
            map.label_pending.remove(&key);
            match result {
                Ok(bytes) => match make_texture(ctx, &key, &bytes, "labels") {
                    Ok(tex) => { map.label_textures.insert(key, tex); }
                    Err(_) => { map.label_failed.insert(key); }
                },
                Err(_) => { map.label_failed.insert(key); }
            }
            continue;
        }
        if key.src >= PKK_SRC {
            map.pkk_pending.remove(&key);
            map.pkk_last = Some(match &result {
                Ok(bytes) => format!("OK {:.0} КБ · z{} {}/{} · {}", bytes.len() as f64 / 1024.0, key.z, key.x, key.y, url),
                Err(e) => format!("ERR z{} {}/{} · {e}", key.z, key.x, key.y),
            });
            match result {
                // Прозрачный PNG НСПД: альфа-канал сохраняется в RGBA-текстуре.
                Ok(bytes) => match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let img = if data_z < key.z { crop_fallback(img, key, data_z) } else { img };
                        let rgba = img.to_rgba8();
                        map.pkk_loaded.insert(key);
                        if map.gpu {
                            map.gpu_tiles.push((
                                tile_uid(&key),
                                rgba.width(),
                                rgba.height(),
                                rgba.into_raw(),
                            ));
                        } else {
                            let size = [rgba.width() as usize, rgba.height() as usize];
                            let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                            let tex = ctx.load_texture(
                                format!("pkk_{}_{}_{}_{}", key.src, key.z, key.x, key.y),
                                color,
                                egui::TextureOptions::LINEAR,
                            );
                            map.pkk_textures.insert(key, tex);
                        }
                        map.pkk_error = None;
                    }
                    Err(e) => {
                        map.pkk_failed.insert(key);
                        map.pkk_error = Some(e.to_string());
                    }
                },
                Err(e) => {
                    map.pkk_failed.insert(key);
                    map.pkk_error = Some(e);
                }
            }
            continue;
        }
        if key.src >= INSTANCE_SRC {
            let id = (key.src - INSTANCE_SRC) as u64;
            if let Some(inst) = map.instances.iter_mut().find(|i| i.id == id) {
                inst.pending.remove(&key);
                match result {
                    Ok(bytes) => match make_texture(ctx, &key, &bytes, "inst") {
                        Ok(tex) => {
                            inst.loaded.insert(key);
                            inst.textures.insert(key, tex);
                        }
                        Err(_) => {
                            inst.failed.insert(key);
                        }
                    },
                    Err(_) => {
                        inst.failed.insert(key);
                    }
                }
            }
            continue;
        }
        map.pending.remove(&key);
        map.tile_data_z.insert(key, data_z);
        match result {
            Ok(bytes) => match image::load_from_memory(&bytes) {
                Ok(img) => {
                    // Фолбэк по зуму: сервер отдал тайл z-1 — вырезаем нужную
                    // четверть и растягиваем её на габариты запрошенного тайла.
                    let img = if data_z < key.z { crop_fallback(img, key, data_z) } else { img };
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    map.loaded.insert(key);
                    if map.gpu {
                        map.gpu_tiles.push((
                            tile_uid(&key),
                            rgba.width(),
                            rgba.height(),
                            rgba.into_raw(),
                        ));
                    } else {
                        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                        let handle = ctx.load_texture(
                            format!("tile_{}_{}_{}_{}", key.src, key.z, key.x, key.y),
                            color,
                            egui::TextureOptions::LINEAR,
                        );
                        if let Some(old) = map.textures.insert(key, handle) {
                            map.graveyard.push(old);
                        }
                    }
                }
                Err(e) => {
                    map.tiles_failed += 1;
                    map.failed.insert(key);
                    map.last_error = Some(format!("Тайл: {e} — {url}"));
                }
            },
            Err(e) => {
                map.tiles_failed += 1;
                map.failed.insert(key);
                map.last_error = Some(format!("{e} — {url}"));
            }
        }
    }

    // Отрисовка подложки: в GPU-режиме — квады в 3D-проходе (под облаком),
    // иначе — mesh в egui-слое.
    map.gpu_quads.clear();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::new("map_tiles_layer"),
    ));
    let painter = painter.with_clip_rect(rect);
    let tint = egui::Color32::from_white_alpha((map.opacity.clamp(0.0, 1.0) * 255.0) as u8);
    if !map.gpu && map.opacity <= 0.01 {
        return;
    }

    let params = map.params();
    let swap = map.swap_xy;
    let nudge = (map.offset_east, map.offset_north);
    let local = |mx: f64, my: f64| -> [f32; 3] {
        // Яндекс отдаёт тайлы в эллиптическом Меркаторе (EPSG:3395) — без
        // обратного пересчёта через него снимки уезжают по широте.
        let (lat, lon) = match merc {
            TileMercator::Elliptic => crs::mercator_3395_to_lonlat(mx, my),
            TileMercator::Web => crs::mercator_to_lonlat(mx, my),
        };
        let (e, n) = crs::wgs84_to_proj(&params, lat, lon);
        let (x, y) = if swap { (n, e) } else { (e, n) };
        [
            (x + nudge.0 - offset[0]) as f32,
            (y + nudge.1 - offset[1]) as f32,
            z_local,
        ]
    };

    for key in &wanted {
        if map.gpu {
            if !map.loaded.contains(key) {
                continue;
            }
        } else if !map.textures.contains_key(key) {
            continue;
        }
        let (bx0, by0, bx1, by1) = tile_mercator_bounds(key.z, key.x, key.y);
        let c3 = [
            local(bx0, by1),
            local(bx1, by1),
            local(bx1, by0),
            local(bx0, by0),
        ];
        if map.gpu {
            let mut q = c3;
            for p in q.iter_mut() {
                p[2] -= MAP_QUAD_DEPTH_OFFSET;
            }
            map.gpu_quads.push((tile_uid(key), q, map.opacity));
            continue;
        }
        let Some(tex) = map.textures.get(key) else { continue };
        let uv = [
            egui::pos2(0.0, 0.0),
            egui::pos2(1.0, 0.0),
            egui::pos2(1.0, 1.0),
            egui::pos2(0.0, 1.0),
        ];
        let mut pts: [Option<egui::Pos2>; 4] = [None; 4];
        for i in 0..4 {
            let clip = vp * glam::Vec3::from(c3[i]).extend(1.0);
            if clip.w <= 1e-5 {
                break;
            }
            let ndc = clip.truncate() / clip.w;
            pts[i] = Some(egui::pos2(
                rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
                rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
            ));
        }
        let (Some(p0), Some(p1), Some(p2), Some(p3)) = (pts[0], pts[1], pts[2], pts[3]) else {
            continue;
        };
        let mut mesh = egui::Mesh::with_texture(tex.id());
        let base = mesh.vertices.len() as u32;
        for (pos, u) in [(p0, uv[0]), (p1, uv[1]), (p2, uv[2]), (p3, uv[3])] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: u, color: tint });
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        painter.add(egui::Shape::mesh(mesh));
    }

    // --- Слой подписей и дорог «Яндекс Гибрид» ---
    if map.source == MapSource::YandexHybrid && !wanted.is_empty() {
        let mut req = 0usize;
        for key in &wanted {
            let lk = TileKey { src: LABELS_SRC, z: key.z, x: key.x, y: key.y };
            if map.label_textures.contains_key(&lk)
                || map.label_pending.contains(&lk)
                || map.label_failed.contains(&lk)
            {
                continue;
            }
            if req >= MAX_REQUESTS || map.label_pending.len() >= MAX_REQUESTS {
                break;
            }
            if let Some(url) = map.source.labels_url(lk.z, lk.x, lk.y) {
                map.label_pending.insert(lk);
                let referer = map.source.referer().map(|r| r.to_string());
                map.loader.request_referer(
                    lk,
                    url,
                    "yandex_labels",
                    ctx.clone(),
                    20,
                    referer,
                );
                req += 1;
            }
        }
        for key in &wanted {
            let lk = TileKey { src: LABELS_SRC, z: key.z, x: key.x, y: key.y };
            if let Some(tex) = map.label_textures.get(&lk) {
                draw_tile_mesh(
                    &painter,
                    rect,
                    &vp,
                    offset,
                    z_local,
                    TileMercator::Elliptic,
                    &params,
                    swap,
                    nudge,
                    1.0,
                    &lk,
                    tex,
                );
            }
        }
        if !map.label_pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    // --- Оверлей НСПД Росреестра поверх подложки ---
    if map.pkk && !wanted.is_empty() {
        let layer_id = map.pkk_layer_id;
        let template = map.nspd_template().to_string();
        // НСПД не отдаёт WMS глубже z = 18: ключ слоя строится по этому зуму.
        let pkk_key = |key: &TileKey| -> TileKey {
            let z = key.z.min(NSPD_MAX_ZOOM);
            let d = key.z - z;
            TileKey { src: PKK_SRC, z, x: key.x >> d, y: key.y >> d }
        };
        let mut req = 0usize;
        for key in &wanted {
            let pk = pkk_key(key);
            if map.pkk_loaded.contains(&pk)
                || map.pkk_textures.contains_key(&pk)
                || map.pkk_pending.contains(&pk)
                || map.pkk_failed.contains(&pk)
            {
                continue;
            }
            if req >= MAX_REQUESTS || map.pkk_pending.len() >= MAX_REQUESTS {
                break;
            }
            map.pkk_pending.insert(pk);
            map.loader
                .request_nspd(pk, template.clone(), layer_id, ctx.clone());
            req += 1;
        }
        // Оверлей лежит чуть выше подложки, но ниже плоскости чертежа: так он
        // виден и не конфликтует по глубине с линиями КПТ/DWG на Z = 0.0.
        let z_pkk = z_local - NSPD_QUAD_DEPTH_OFFSET;
        for key in &wanted {
            let pk = pkk_key(key);
            if map.gpu {
                if !map.pkk_loaded.contains(&pk) {
                    continue;
                }
                let (bx0, by0, bx1, by1) = tile_mercator_bounds(pk.z, pk.x, pk.y);
                let mut q = [
                    local(bx0, by1),
                    local(bx1, by1),
                    local(bx1, by0),
                    local(bx0, by0),
                ];
                for p in q.iter_mut() {
                    p[2] = z_pkk;
                }
                map.gpu_quads.push((tile_uid(&pk), q, map.pkk_opacity));
                continue;
            }
            if let Some(tex) = map.pkk_textures.get(&pk) {
                draw_tile_mesh(
                    &painter,
                    rect,
                    &vp,
                    offset,
                    z_pkk,
                    TileMercator::Web,
                    &params,
                    swap,
                    nudge,
                    map.pkk_opacity,
                    &pk,
                    tex,
                );
            }
        }
        if !map.pkk_pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    if !map.cancel && (map.tiles_loaded < map.tiles_wanted || !map.pending.is_empty()) {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    }

    // --- Отдельные подложки сцены (загружены по координате и радиусу) ---
    let params_i = app.map.params();
    let swap_i = app.map.swap_xy;
    let nudge_i = (app.map.offset_east, app.map.offset_north);
    let vp_i = Mat4::from_cols_array_2d(&view.vp);
    let painter_i = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("map_tiles_layer"),
        ))
        .with_clip_rect(rect);
    for ii in 0..app.map.instances.len() {
        if !app.map.instances[ii].visible {
            continue;
        }
        let (src, center, half, z_real, id) = {
            let inst = &app.map.instances[ii];
            (inst.source, inst.center, inst.half, inst.z, inst.id)
        };
        if src == MapSource::Off {
            continue;
        }
        let merc = src.mercator();
        let z_local = (z_real - offset[2]) as f32;
        // Габариты подложки в метрах проекции её источника.
        let mut m_min = (f64::INFINITY, f64::INFINITY);
        let mut m_max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (x, y) in [
            (center.0 - half.0, center.1 - half.1),
            (center.0 + half.0, center.1 - half.1),
            (center.0 + half.0, center.1 + half.1),
            (center.0 - half.0, center.1 + half.1),
        ] {
            let (e, n) = if swap_i { (y, x) } else { (x, y) };
            let (lat, lon) = crs::proj_to_wgs84(&params_i, e, n);
            let (mx_, my_) = match merc {
                TileMercator::Elliptic => crs::lonlat_to_mercator_3395(lat, lon),
                TileMercator::Web => crs::lonlat_to_mercator(lat, lon),
            };
            m_min.0 = m_min.0.min(mx_ + nudge_i.0);
            m_min.1 = m_min.1.min(my_ + nudge_i.1);
            m_max.0 = m_max.0.max(mx_ + nudge_i.0);
            m_max.1 = m_max.1.max(my_ + nudge_i.1);
        }
        if !m_min.0.is_finite() || !m_min.1.is_finite() {
            continue;
        }
        // Уровень детализации: не более 16 тайлов на одну подложку.
        let mut z = 18u8;
        let (mut tx0, mut tx1, mut ty0, mut ty1) = (0u32, 0u32, 0u32, 0u32);
        loop {
            let n = 2f64.powi(z as i32);
            let size = crs::MERC_WORLD / n;
            let limit = n - 1.0;
            let x0 = ((m_min.0 + crs::MERC_WORLD / 2.0) / size).floor().clamp(0.0, limit);
            let x1 = ((m_max.0 + crs::MERC_WORLD / 2.0) / size).floor().clamp(0.0, limit);
            let y0 = ((crs::MERC_WORLD / 2.0 - m_max.1) / size).floor().clamp(0.0, limit);
            let y1 = ((crs::MERC_WORLD / 2.0 - m_min.1) / size).floor().clamp(0.0, limit);
            tx0 = x0 as u32;
            tx1 = x1 as u32;
            ty0 = y0 as u32;
            ty1 = y1 as u32;
            if (x1 - x0 + 1.0) * (y1 - y0 + 1.0) <= 16.0 || z <= 3 {
                break;
            }
            z -= 1;
        }
        let inst_src = INSTANCE_SRC + (id % 64) as u8;
        let mut keys: Vec<TileKey> = Vec::new();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                keys.push(TileKey { src: inst_src, z, x: tx, y: ty });
            }
        }
        let mut req = 0usize;
        {
            let inst = &mut app.map.instances[ii];
            for key in &keys {
                if inst.loaded.contains(key)
                    || inst.textures.contains_key(key)
                    || inst.pending.contains(key)
                    || inst.failed.contains(key)
                {
                    continue;
                }
                if req >= 8 {
                    break;
                }
                if let Some(url) = src.url(key.z, key.x, key.y) {
                    inst.pending.insert(*key);
                    // Яндекс отдаёт тайлы только с Referer и «браузерным» UA.
                    if src.is_yandex() {
                        let referer = src.referer().map(|r| r.to_string());
                        app.map.loader.request_referer(
                            *key,
                            url,
                            src.dir(),
                            ctx.clone(),
                            20,
                            referer,
                        );
                    } else {
                        app.map.loader.request(*key, url, src.dir(), ctx.clone());
                    }
                }
                req += 1;
            }
        }
        let inst = &app.map.instances[ii];
        for key in &keys {
            if let Some(tex) = inst.textures.get(key) {
                draw_tile_mesh(
                    &painter_i,
                    rect,
                    &vp_i,
                    offset,
                    z_local,
                    merc,
                    &params_i,
                    swap_i,
                    nudge_i,
                    inst.opacity,
                    key,
                    tex,
                );
            }
        }
        if !inst.pending.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }
}

/// Текстура тайла из PNG/JPEG-ответа сервера.
/// Вырезает из родительского тайла (зум `data_z`) ту четверть, которая
/// соответствует запрошенному тайлу `key`, и растягивает её до его размера.
fn crop_fallback(
    img: image::DynamicImage,
    key: TileKey,
    data_z: u8,
) -> image::DynamicImage {
    let dz = key.z.saturating_sub(data_z);
    if dz == 0 || dz > 8 {
        return img;
    }
    let n = 1u32 << dz;
    let (w, h) = (img.width(), img.height());
    let cw = (w / n).max(1);
    let ch = (h / n).max(1);
    let sx = (key.x % n) * cw;
    let sy = (key.y % n) * ch;
    let crop = img.crop_imm(sx.min(w.saturating_sub(1)), sy.min(h.saturating_sub(1)), cw, ch);
    let resized = image::imageops::resize(&crop.to_rgba8(), w, h, image::imageops::FilterType::Triangle);
    image::DynamicImage::ImageRgba8(resized)
}

fn make_texture(
    ctx: &egui::Context,
    key: &TileKey,
    bytes: &[u8],
    tag: &str,
) -> Result<egui::TextureHandle, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Ok(ctx.load_texture(
        format!("{tag}_{}_{}_{}_{}", key.src, key.z, key.x, key.y),
        color,
        egui::TextureOptions::LINEAR,
    ))
}

/// Рисует один тайл подложки как текстурированный квад в экранных координатах.
#[allow(clippy::too_many_arguments)]
fn draw_tile_mesh(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: &Mat4,
    offset: [f64; 3],
    z_local: f32,
    merc: TileMercator,
    params: &crs::ProjParams,
    swap: bool,
    nudge: (f64, f64),
    opacity: f32,
    key: &TileKey,
    tex: &egui::TextureHandle,
) {
    let (bx0, by0, bx1, by1) = tile_mercator_bounds(key.z, key.x, key.y);
    let local = |mx: f64, my: f64| -> [f32; 3] {
        let (lat, lon) = match merc {
            TileMercator::Elliptic => crs::mercator_3395_to_lonlat(mx, my),
            TileMercator::Web => crs::mercator_to_lonlat(mx, my),
        };
        let (e, n) = crs::wgs84_to_proj(params, lat, lon);
        let (x, y) = if swap { (n, e) } else { (e, n) };
        [
            (x + nudge.0 - offset[0]) as f32,
            (y + nudge.1 - offset[1]) as f32,
            z_local,
        ]
    };
    let c3 = [
        local(bx0, by1),
        local(bx1, by1),
        local(bx1, by0),
        local(bx0, by0),
    ];
    let mut pts: [Option<egui::Pos2>; 4] = [None; 4];
    for i in 0..4 {
        let clip = *vp * glam::Vec3::from(c3[i]).extend(1.0);
        if clip.w <= 1e-5 {
            return;
        }
        let ndc = clip.truncate() / clip.w;
        pts[i] = Some(egui::pos2(
            rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
            rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
        ));
    }
    let (Some(p0), Some(p1), Some(p2), Some(p3)) = (pts[0], pts[1], pts[2], pts[3]) else {
        return;
    };
    let tint = egui::Color32::from_white_alpha((opacity.clamp(0.0, 1.0) * 255.0) as u8);
    let uv = [
        egui::pos2(0.0, 0.0),
        egui::pos2(1.0, 0.0),
        egui::pos2(1.0, 1.0),
        egui::pos2(0.0, 1.0),
    ];
    let mut mesh = egui::Mesh::with_texture(tex.id());
    for (pos, u) in [(p0, uv[0]), (p1, uv[1]), (p2, uv[2]), (p3, uv[3])] {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv: u, color: tint });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}
