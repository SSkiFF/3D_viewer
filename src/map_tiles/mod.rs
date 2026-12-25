//! Онлайн-подложки карт (OSM, Google, Esri, OpenTopoMap), библиотека СК
//! по ГОСТ 32453-2017, дисковый кэш тайлов и плавающее окно привязки.

pub mod cache;
pub mod crs;
pub mod loader;
pub mod ui;

use std::collections::{HashMap, HashSet};

use egui::TextureHandle;
use loader::{TileKey, TileLoader};

/// Источник тайлов.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MapSource {
    #[default]
    Off,
    Osm,
    GoogleSat,
    GoogleHybrid,
    EsriSat,
    OpenTopo,
    /// Яндекс Спутник — тайлы в эллиптическом Меркаторе (EPSG:3395).
    YandexSat,
    /// Яндекс Схема — тайлы в эллиптическом Меркаторе (EPSG:3395).
    YandexMap,
    /// Яндекс Гибрид — снимки (l=sat) + слой подписей и дорог (l=skl).
    YandexHybrid,
}

/// User-Agent, с которым серверы Яндекса отдают тайлы (как в SAS.Planet).
pub const YANDEX_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// Referer, обязательный для тайлов Яндекса.
pub const YANDEX_REFERER: &str = "https://yandex.ru/maps/";

/// Проекция тайлов источника: всё, кроме Яндекса, — сферический Web Mercator.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TileMercator {
    Web,
    Elliptic,
}

impl MapSource {
    pub const ALL: [(&'static str, MapSource); 9] = [
        ("🚫 Выкл", MapSource::Off),
        ("OpenStreetMap", MapSource::Osm),
        ("Google Спутник", MapSource::GoogleSat),
        ("Google Гибрид", MapSource::GoogleHybrid),
        ("Esri Спутник", MapSource::EsriSat),
        ("OpenTopoMap", MapSource::OpenTopo),
        ("Яндекс Спутник", MapSource::YandexSat),
        ("Яндекс Схема", MapSource::YandexMap),
        ("Яндекс Гибрид", MapSource::YandexHybrid),
    ];

    /// Проекция тайловых координат источника.
    pub fn mercator(self) -> TileMercator {
        match self {
            MapSource::YandexSat | MapSource::YandexMap | MapSource::YandexHybrid => {
                TileMercator::Elliptic
            }
            _ => TileMercator::Web,
        }
    }

    pub fn label(self) -> &'static str {
        for (label, value) in Self::ALL {
            if value == self {
                return label;
            }
        }
        "🚫 Выкл"
    }

    pub fn dir(self) -> &'static str {
        match self {
            MapSource::Off => "off",
            MapSource::Osm => "osm",
            MapSource::GoogleSat => "google_sat",
            MapSource::GoogleHybrid => "google_hybrid",
            MapSource::EsriSat => "esri_sat",
            MapSource::OpenTopo => "opentopo",
            MapSource::YandexSat => "yandex_sat",
            MapSource::YandexMap => "yandex_map",
            MapSource::YandexHybrid => "yandex_hybrid",
        }
    }

    pub fn id(self) -> u8 {
        match self {
            MapSource::Off => 0,
            MapSource::Osm => 1,
            MapSource::GoogleSat => 2,
            MapSource::GoogleHybrid => 3,
            MapSource::EsriSat => 4,
            MapSource::OpenTopo => 5,
            MapSource::YandexSat => 6,
            MapSource::YandexMap => 7,
            MapSource::YandexHybrid => 8,
        }
    }

    pub fn url(self, z: u8, x: u32, y: u32) -> Option<String> {
        Some(match self {
            MapSource::Off => return None,
            MapSource::Osm => format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"),
            // Четыре зеркала Google: по одному запросу на хост быстрее и
            // меньше шансов получить отказ по частоте.
            MapSource::GoogleSat => {
                format!("https://mt{}/vt/lyrs=s&x={x}&y={y}&z={z}", x % 4)
            }
            MapSource::GoogleHybrid => {
                format!("https://mt{}/vt/lyrs=y&x={x}&y={y}&z={z}", x % 4)
            }
            MapSource::EsriSat => format!(
                "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"
            ),
            MapSource::OpenTopo => format!("https://a.tile.opentopomap.org/{z}/{x}/{y}.png"),
            // SAS.Planet (YaSat.zmp): без протухающего параметра `v=`,
            // с ротацией серверов sat01..sat04.
            MapSource::YandexSat | MapSource::YandexHybrid => {
                let n = (x + y) % 4 + 1;
                format!("https://sat0{n}.maps.yandex.net/tiles?l=sat&x={x}&y={y}&z={z}&lang=ru_RU")
            }
            MapSource::YandexMap => format!(
                "https://core-renderer-tiles.maps.yandex.net/tiles?l=map&x={x}&y={y}&z={z}&scale=1&lang=ru_RU"
            ),
        })
    }

    /// Максимальный зум источника: у Яндекса вне крупных городов снимки
    /// заканчиваются на z = 18 (дальше сервер отдаёт 404).
    pub fn max_zoom(self) -> u8 {
        match self {
            MapSource::YandexSat | MapSource::YandexMap | MapSource::YandexHybrid => 18,
            _ => 19,
        }
    }

    pub fn is_yandex(self) -> bool {
        matches!(
            self,
            MapSource::YandexSat | MapSource::YandexMap | MapSource::YandexHybrid
        )
    }

    /// Обязательный `Referer` для серверов Яндекса.
    pub fn referer(self) -> Option<&'static str> {
        if self.is_yandex() { Some(YANDEX_REFERER) } else { None }
    }

    /// «Браузерный» `User-Agent` для серверов Яндекса.
    pub fn user_agent(self) -> Option<&'static str> {
        if self.is_yandex() { Some(YANDEX_UA) } else { None }
    }

    /// Слой подписей и дорог для «Гибрида» (рисуется поверх снимков).
    pub fn labels_url(self, z: u8, x: u32, y: u32) -> Option<String> {
        if self == MapSource::YandexHybrid {
            Some(format!(
                "https://core-renderer-tiles.maps.yandex.net/tiles?l=skl&x={x}&y={y}&z={z}&scale=1&lang=ru_RU"
            ))
        } else {
            None
        }
    }
}

/// Способ задания системы координат.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CrsKind {
    #[default]
    Msk,
    Sk42,
    Gsk2011,
    Utm,
    Custom,
}

impl CrsKind {
    pub const ALL: [(&'static str, CrsKind); 5] = [
        ("МСК", CrsKind::Msk),
        ("СК-42", CrsKind::Sk42),
        ("ГСК-2011", CrsKind::Gsk2011),
        ("UTM", CrsKind::Utm),
        ("На основе...", CrsKind::Custom),
    ];

    pub fn label(self) -> &'static str {
        for (label, value) in Self::ALL {
            if value == self {
                return label;
            }
        }
        "МСК"
    }
}

/// Слой ПКК Росреестра (прозрачный оверлей).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PkkLayer {
    #[default]
    Parcels,
    Buildings,
    Quarters,
    Borders,
}

impl PkkLayer {
    pub const ALL: [(&'static str, PkkLayer); 4] = [
        ("Земельные участки", PkkLayer::Parcels),
        ("Здания / ОКС", PkkLayer::Buildings),
        ("Кадастровые кварталы", PkkLayer::Quarters),
        ("Границы", PkkLayer::Borders),
    ];

    pub fn label(self) -> &'static str {
        for (label, value) in Self::ALL {
            if value == self {
                return label;
            }
        }
        "Земельные участки"
    }

    pub fn id(self) -> u8 {
        match self {
            PkkLayer::Parcels => 0,
            PkkLayer::Buildings => 1,
            PkkLayer::Quarters => 2,
            PkkLayer::Borders => 3,
        }
    }

    /// Идентификатор слоя на портале НСПД (nspd.gov.ru).
    pub fn nspd_id(self) -> u32 {
        match self {
            PkkLayer::Parcels => 36048,
            PkkLayer::Buildings => 36049,
            PkkLayer::Quarters => 36071,
            PkkLayer::Borders => 36940,
        }
    }

    pub fn dir(self) -> &'static str {
        nspd_dir(self.nspd_id())
    }
}

/// Область загрузки подложки.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AreaMode {
    /// По габаритам облака точек / чертежа.
    #[default]
    Scene,
    /// По введённой координате и радиусу.
    Coord,
}

/// Формат ручного ввода координаты.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CoordFormat {
    #[default]
    Msk,
    Wgs84,
}

/// Отдельная подложка сцены (загружена по координате и радиусу).
pub struct MapInstance {
    pub id: u64,
    pub name: String,
    pub source: MapSource,
    /// Центр и половина габаритов в реальных координатах сцены (x, y).
    pub center: (f64, f64),
    pub half: (f64, f64),
    pub radius: f64,
    /// Высота плоскости подложки, реальные метры.
    pub z: f64,
    pub visible: bool,
    pub opacity: f32,
    pub textures: HashMap<TileKey, TextureHandle>,
    pub loaded: HashSet<TileKey>,
    pub pending: HashSet<TileKey>,
    pub failed: HashSet<TileKey>,
}

/// Состояние подложки карты.
pub struct MapState {
    pub source: MapSource,
    /// Подложка разрешена (источник не «Выкл»): рендер полностью пропускается.
    pub enabled: bool,
    pub open: bool,
    pub opacity: f32,
    /// Высота плоскости подложки, м (в реальных координатах).
    pub z_height: f32,
    pub auto_z: bool,
    pub crs_kind: CrsKind,
    pub msk_idx: usize,
    pub sk42_zone: i32,
    pub gsk_zone: i32,
    pub utm_zone: i32,
    pub utm_south: bool,
    /// Перестановка осей: `false` — X = Восток, Y = Север (CAD/LAS);
    /// `true` — X = Север, Y = Восток (геодезический порядок).
    pub swap_xy: bool,
    pub custom: crs::CustomCrs,
    pub offset_east: f64,
    pub offset_north: f64,
    pub nudge_east: f64,
    pub nudge_north: f64,
    pub nudge_step: f64,
    pub status: Option<String>,
    pub cache_size: u64,
    pub cache_checked_at: f64,
    pub textures: HashMap<TileKey, TextureHandle>,
    /// Текстуры, освобождённые в этом кадре: удаляем их в начале следующего,
    /// иначе egui-wgpu падает с «texture has been destroyed».
    pub graveyard: Vec<TextureHandle>,
    /// Загруженные тайлы (независимо от способа отрисовки).
    pub loaded: std::collections::HashSet<TileKey>,
    /// Подложка рисуется в 3D-проходе (под облаком), а не в egui.
    pub gpu: bool,
    /// Квады подложки для GPU: (ключ тайла, 4 угла в координатах сцены, альфа).
    pub gpu_quads: Vec<(u64, [[f32; 3]; 4], f32)>,
    /// Новые тайлы для загрузки в GPU: (ключ, ширина, высота, RGBA).
    pub gpu_tiles: Vec<(u64, u32, u32, Vec<u8>)>,
    /// Поколение тайлов: при смене источника старые GPU-текстуры сбрасываются.
    pub gpu_epoch: u64,
    /// Прозрачный оверлей ПКК Росреестра поверх подложки.
    pub pkk: bool,
    pub pkk_layer: PkkLayer,
    /// Текущий ID слоя НСПД (может быть введён вручную).
    pub pkk_layer_id: u32,
    /// Пользовательский шаблон URL WMS НСПД (пусто — встроенный `NSPD_WMS_TEMPLATE`).
    pub nspd_template: String,
    /// Авто-подбор зума тайлов по размеру области.
    pub zoom_auto: bool,
    /// Ручной уровень детализации (Z), когда авто-зум выключен.
    pub zoom_manual: u8,
    pub pkk_opacity: f32,
    pub pkk_textures: HashMap<TileKey, TextureHandle>,
    pub pkk_loaded: HashSet<TileKey>,
    pub pkk_pending: HashSet<TileKey>,
    pub pkk_failed: HashSet<TileKey>,
    pub pkk_error: Option<String>,
    /// Диагностика последнего ответа НСПД: статус/размер/URL.
    pub pkk_last: Option<String>,
    /// Фактический зум данных тайла (ниже запрошенного при 404-фолбэке).
    pub tile_data_z: HashMap<TileKey, u8>,
    /// Слой подписей «Яндекс Гибрид».
    pub label_textures: HashMap<TileKey, TextureHandle>,
    pub label_pending: HashSet<TileKey>,
    pub label_failed: HashSet<TileKey>,
    /// Первый запрошенный URL подложки — для диагностики в окне карты.
    pub first_url: Option<String>,
    /// Ожидание клика по 3D-сцене, чтобы заполнить точку поиска тайлов.
    pub pt_pick: bool,
    /// Область загрузки подложки и формат ручного ввода координаты.
    pub area_mode: AreaMode,
    pub coord_format: CoordFormat,
    pub coord_x: f64,
    pub coord_y: f64,
    pub coord_lat: f64,
    pub coord_lon: f64,
    pub radius_m: f64,
    /// Подложки, загруженные по координате и радиусу (отдельные объекты сцены).
    pub instances: Vec<MapInstance>,
    pub next_instance: u64,
    pub pending: HashSet<TileKey>,
    pub loader: TileLoader,
    pub last_error: Option<String>,
    /// Загрузка приостановлена пользователем.
    pub cancel: bool,
    /// Сколько тайлов нужно на текущий экран.
    pub tiles_wanted: usize,
    /// Сколько из них уже в памяти.
    pub tiles_loaded: usize,
    /// Сколько запросов завершилось ошибкой.
    pub tiles_failed: usize,
    /// Уровень детализации, выбранный для текущего вида.
    pub last_zoom: u8,
    /// Центр взгляда камеры в реальных координатах (X, Y) — окно подгрузки
    /// тайлов на высоких зумах скользит за камерой.
    pub view_center: Option<(f64, f64)>,
    /// Центр подложки в WGS84 (lat, lon).
    pub center: Option<(f64, f64)>,
    /// Тайлы, загрузка которых уже провалилась (не долбим сеть повторно).
    pub failed: HashSet<TileKey>,
    /// Предупреждение о некорректном пересчёте координат.
    pub warn: Option<String>,
    /// Пользователь вручную переключал перестановку осей X ↔ Y.
    pub swap_manual: bool,
    /// Строка поиска по справочнику МСК / СК-63.
    pub msk_search: String,
    /// Поправка ложного востока/севера выбранной МСК (м).
    pub fe_extra: f64,
    pub fn_extra: f64,
    /// Ввод осевого меридиана в градусах-минутах-секундах.
    /// Пользователь задал FN вручную — авто-подбор отключён.
    pub fn_manual: bool,
    pub lon_dms: bool,
    pub lon_dms_text: String,
}

impl MapState {
    pub fn new() -> Self {
        Self {
            source: MapSource::Off,
            enabled: true,
            open: false,
            opacity: 0.6,
            graveyard: Vec::new(),
            loaded: std::collections::HashSet::new(),
            gpu: true,
            gpu_quads: Vec::new(),
            gpu_tiles: Vec::new(),
            gpu_epoch: 1,
            pkk: false,
            pkk_layer: PkkLayer::Parcels,
            pkk_layer_id: PkkLayer::Parcels.nspd_id(),
            nspd_template: String::new(),
            zoom_auto: true,
            zoom_manual: 18,
            pkk_opacity: 0.75,
            pkk_textures: HashMap::new(),
            pkk_loaded: HashSet::new(),
            pkk_pending: HashSet::new(),
            pkk_failed: HashSet::new(),
            pkk_error: None,
            pkk_last: None,
            tile_data_z: HashMap::new(),
            label_textures: HashMap::new(),
            label_pending: HashSet::new(),
            label_failed: HashSet::new(),
            first_url: None,
            pt_pick: false,
            area_mode: AreaMode::Scene,
            coord_format: CoordFormat::Msk,
            coord_x: 0.0,
            coord_y: 0.0,
            coord_lat: 55.75,
            coord_lon: 37.61,
            radius_m: 300.0,
            instances: Vec::new(),
            next_instance: 1,
            z_height: 0.0,
            auto_z: true,
            crs_kind: CrsKind::Msk,
            msk_idx: 0,
            sk42_zone: 6,
            gsk_zone: 6,
            utm_zone: 36,
            utm_south: false,
            swap_xy: false,
            custom: crs::CustomCrs::default(),
            offset_east: 0.0,
            offset_north: 0.0,
            nudge_east: 0.0,
            nudge_north: 0.0,
            nudge_step: 1.0,
            status: None,
            cache_size: 0,
            cache_checked_at: 0.0,
            textures: HashMap::new(),
            pending: HashSet::new(),
            loader: TileLoader::new(),
            last_error: None,
            cancel: false,
            tiles_wanted: 0,
            tiles_loaded: 0,
            tiles_failed: 0,
            last_zoom: 0,
            view_center: None,
            center: None,
            failed: HashSet::new(),
            warn: None,
            swap_manual: false,
            msk_search: String::new(),
            fe_extra: 0.0,
            fn_extra: 0.0,
            fn_manual: false,
            lon_dms: false,
            lon_dms_text: String::new(),
        }
    }

    /// Подложку нужно рисовать: источник выбран и не «Выкл».
    pub fn is_on(&self) -> bool {
        self.enabled && self.source != MapSource::Off
    }

    /// Полный сброс тайлов подложки в памяти приложения: текстуры, GPU-квады и
    /// очередь загрузок. Дисковый кэш (`dirs::cache_dir()`) не трогаем.
    pub fn reset_tiles(&mut self) {
        self.graveyard.extend(self.textures.drain().map(|(_, h)| h));
        self.loaded.clear();
        self.gpu_quads.clear();
        self.gpu_tiles.clear();
        self.pending.clear();
        self.failed.clear();
        self.loader.discard();
        self.gpu_epoch = self.gpu_epoch.wrapping_add(1);
        self.tiles_failed = 0;
        self.last_error = None;
        self.tile_data_z.clear();
        self.label_textures.clear();
        self.label_pending.clear();
        self.label_failed.clear();
        self.first_url = None;
        // GPU-текстуры оверлея НСПД сбрасываются вместе с поколением, поэтому
        // тайлы перезапрашиваются (мгновенно из дискового кэша).
        self.pkk_textures.clear();
        self.pkk_loaded.clear();
        self.pkk_pending.clear();
        self.pkk_failed.clear();
        self.pkk_error = None;
        self.pkk_last = None;
    }

    /// Сброс оверлея ПКК (смена слоя / включение-выключение).
    pub fn reset_pkk(&mut self) {
        self.pkk_textures.clear();
        self.pkk_loaded.clear();
        self.pkk_pending.clear();
        self.pkk_failed.clear();
        self.pkk_error = None;
        self.pkk_last = None;
    }

    /// Шаблон WMS слоя НСПД: пользовательский или встроенный.
    pub fn nspd_template(&self) -> &str {
        let t = self.nspd_template.trim();
        if t.is_empty() {
            NSPD_WMS_TEMPLATE
        } else {
            t
        }
    }

    /// URL тайла НСПД для активного слоя и шаблона.
    pub fn nspd_url(&self, z: u8, x: u32, y: u32) -> String {
        nspd_tile_url_tpl(self.nspd_template(), self.pkk_layer_id, z, x, y)
    }

    /// Примерное разрешение подложки на выбранном зуме, м/пиксель
    /// (256-пиксельные тайлы в Меркаторе, с поправкой на широту центра).
    pub fn zoom_resolution_m(&self, z: u8) -> f64 {
        let lat = self.center.map(|(la, _)| la).unwrap_or(55.0);
        let world = crs::MERC_WORLD * lat.to_radians().cos().abs().max(0.02);
        world / (256.0 * 2f64.powi(z as i32))
    }

    /// Габариты подложки в реальных координатах сцены.
    pub fn instance_bounds(&self, inst: &MapInstance) -> ((f64, f64), (f64, f64)) {
        (
            (inst.center.0 - inst.half.0, inst.center.1 - inst.half.1),
            (inst.center.0 + inst.half.0, inst.center.1 + inst.half.1),
        )
    }

    /// Активная проекция.
    pub fn params(&self) -> crs::ProjParams {
        match self.crs_kind {
            CrsKind::Msk => {
                let list = crs::builtin_msk();
                let idx = self.msk_idx.min(list.len().saturating_sub(1));
                let mut proj = list[idx].proj.clone();
                proj.false_easting += self.fe_extra;
                proj.false_northing += self.fn_extra;
                proj
            }
            CrsKind::Sk42 => crs::gk_zone(crs::Ellipsoid::Krasovsky, self.sk42_zone),
            CrsKind::Gsk2011 => crs::gk_zone(crs::Ellipsoid::Gsk2011, self.gsk_zone),
            CrsKind::Utm => crs::utm_zone(self.utm_zone, self.utm_south),
            CrsKind::Custom => self.custom.proj.clone(),
        }
    }

    /// Название выбранной СК.
    pub fn crs_name(&self) -> String {
        match self.crs_kind {
            CrsKind::Msk => {
                let list = crs::builtin_msk();
                let idx = self.msk_idx.min(list.len().saturating_sub(1));
                list[idx].name.to_string()
            }
            CrsKind::Sk42 => format!("СК-42, зона {}", self.sk42_zone),
            CrsKind::Gsk2011 => format!("ГСК-2011, зона {}", self.gsk_zone),
            CrsKind::Utm => format!(
                "UTM, зона {}{}",
                self.utm_zone,
                if self.utm_south { "S" } else { "N" }
            ),
            CrsKind::Custom => self.custom.name.clone(),
        }
    }

    /// Пересчёт координат облака в WGS84 (lat, lon).
    pub fn xy_to_latlon(&self, x: f64, y: f64) -> (f64, f64) {
        let (e, n) = if self.swap_xy { (y, x) } else { (x, y) };
        crs::proj_to_wgs84(&self.params(), e, n)
    }

    /// Обратный пересчёт: географические координаты -> X/Y в выбранной СК сцены.
    /// Нужен, чтобы ставить тайлы карты ровно туда, где лежит облако.
    pub fn latlon_to_xy(&self, lat: f64, lon: f64) -> (f64, f64) {
        let (e, n) = crs::proj_forward(&self.params(), lat, lon);
        if self.swap_xy { (n, e) } else { (e, n) }
    }

    /// Применяет накопленный сдвиг привязки.
    pub fn commit_nudge(&mut self) {
        self.offset_east += self.nudge_east;
        self.offset_north += self.nudge_north;
        self.nudge_east = 0.0;
        self.nudge_north = 0.0;
    }

    pub fn reset_nudge(&mut self) {
        self.nudge_east = 0.0;
        self.nudge_north = 0.0;
        self.offset_east = 0.0;
        self.offset_north = 0.0;
    }
}

impl Default for MapState {
    fn default() -> Self {
        Self::new()
    }
}

/// Матрица вида-проекции камеры (заполняется в рендер-цикле).
#[derive(Clone, Copy)]
pub struct MapView {
    pub vp: [[f32; 4]; 4],
}

/// Положение точки в Web Mercator по тайлу.
pub fn tile_mercator_bounds(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    let world = crs::MERC_WORLD;
    let n = 2f64.powi(z as i32);
    let size = world / n;
    let min_x = -world / 2.0 + (x as f64) * size;
    let max_y = world / 2.0 - (y as f64) * size;
    (min_x, max_y - size, min_x + size, max_y)
}

/// Ключ-источник тайлов ПКК Росреестра в общем канале загрузчика.
pub const PKK_SRC: u8 = 200;
/// Ключ-источник тайлов отдельных подложек сцены (0..63 — id).
pub const INSTANCE_SRC: u8 = 64;
/// Ключ-источник слоя подписей «Яндекс Гибрид».
pub const LABELS_SRC: u8 = 201;
/// Окно подгрузки высоких зумов: не более 12 x 12 тайлов за один проход.
pub const ZOOM_WINDOW_TILES: u32 = 12;

/// Каталог дискового кэша тайлов НСПД для слоя.
pub fn nspd_dir(layer_id: u32) -> &'static str {
    match layer_id {
        36048 => "nspd_parcels",
        36049 => "nspd_buildings",
        36071 => "nspd_quarters",
        36940 => "nspd_borders",
        _ => "nspd_custom",
    }
}

/// Максимальный зум WMS НСПД: глубже портал отдаёт пустые тайлы/ошибку.
pub const NSPD_MAX_ZOOM: u8 = 18;

/// Шаблон URL тайла НСПД по умолчанию: WMS 1.1.1, EPSG:3857, прозрачный PNG.
///
/// `BBOX` передаётся в порядке min_x, min_y, max_x, max_y (метры EPSG:3857).
/// Без заголовка `Referer: https://nspd.gov.ru/map` сервер отклоняет запрос.
pub const NSPD_WMS_TEMPLATE: &str = "https://nspd.gov.ru/api/aeggis/v3/{layer}/wms?SERVICE=WMS&VERSION=1.1.1&REQUEST=GetMap&FORMAT=image/png&TRANSPARENT=true&LAYERS={layer}&STYLES=&SRS=EPSG:3857&WIDTH=256&HEIGHT=256&BBOX={min_x},{min_y},{max_x},{max_y}";

/// URL тайла НСПД по шаблону (пользовательский шаблон может быть любым).
///
/// Подстановки: `{layer}` / `{layer_id}`, `{z}`, `{x}`, `{y}`, `{min_x}`,
/// `{min_y}`, `{max_x}`, `{max_y}`, `{bbox}`.
pub fn nspd_tile_url_tpl(template: &str, layer_id: u32, z: u8, x: u32, y: u32) -> String {
    let (min_x, min_y, max_x, max_y) = tile_mercator_bounds(z, x, y);
    let tpl = if template.trim().is_empty() { NSPD_WMS_TEMPLATE } else { template.trim() };
    let bbox = format!("{min_x:.3},{min_y:.3},{max_x:.3},{max_y:.3}");
    tpl.replace("{layer}", &layer_id.to_string())
        .replace("{layer_id}", &layer_id.to_string())
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
        .replace("{min_x}", &format!("{min_x:.3}"))
        .replace("{min_y}", &format!("{min_y:.3}"))
        .replace("{max_x}", &format!("{max_x:.3}"))
        .replace("{max_y}", &format!("{max_y:.3}"))
        .replace("{bbox}", &bbox)
}

/// URL прозрачного тайла НСПД Росреестра по встроенному шаблону.
pub fn nspd_tile_url(layer_id: u32, z: u8, x: u32, y: u32) -> String {
    nspd_tile_url_tpl(NSPD_WMS_TEMPLATE, layer_id, z, x, y)
}

/// Варианты URL тайла НСПД: сначала пользовательский/встроенный шаблон, затем
/// схемы, проверенные на живом портале сторонними клиентами:
///   * WMS 1.3.0 + `CRS=EPSG:3857` — так запрашивает QGIS-плагин НСПД;
///   * WMS 1.3.0 + `CRS=EPSG:4326` в градусах — схема клиента pynspd;
///   * растровые тайлы `/api/geoportal/v2/tiles/...` и резерв ПКК.
/// Первый ответивший PNG и выигрывает.
pub fn nspd_candidates(template: &str, layer_id: u32, z: u8, x: u32, y: u32) -> Vec<String> {
    let mut out = vec![nspd_tile_url_tpl(template, layer_id, z, x, y)];
    if template.trim().is_empty() {
        let (min_x, min_y, max_x, max_y) = tile_mercator_bounds(z, x, y);
        let (lat0, lon0) = crs::mercator_to_lonlat(min_x, min_y);
        let (lat1, lon1) = crs::mercator_to_lonlat(max_x, max_y);
        let base = format!("https://nspd.gov.ru/api/aeggis/v3/{layer_id}/wms");
        let meters = format!("{min_x:.3},{min_y:.3},{max_x:.3},{max_y:.3}");
        let degrees = format!("{lon0:.7},{lat0:.7},{lon1:.7},{lat1:.7}");
        let tail = "&STYLES=&WIDTH=256&HEIGHT=256";
        // WMS 1.3.0 в метрах — как в QGIS-плагине НСПД.
        out.push(format!(
            "{base}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&FORMAT=image/png&TRANSPARENT=true&LAYERS={layer_id}{tail}&CRS=EPSG:3857&BBOX={meters}"
        ));
        // WMS 1.3.0 в градусах — как в клиенте pynspd.
        out.push(format!(
            "{base}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&FORMAT=image/png&TRANSPARENT=true&LAYERS={layer_id}{tail}&CRS=EPSG:4326&BBOX={degrees}"
        ));
        // WMS 1.1.1 в градусах (`SRS`, порядок осей x,y).
        out.push(format!(
            "{base}?SERVICE=WMS&VERSION=1.1.1&REQUEST=GetMap&FORMAT=image/png&TRANSPARENT=true&LAYERS={layer_id}{tail}&SRS=EPSG:4326&BBOX={degrees}"
        ));
        // Строчные имена параметров: прокси aeggis бывает чувствителен к регистру.
        out.push(format!(
            "{base}?service=WMS&version=1.3.0&request=GetMap&format=image/png&transparent=true&layers={layer_id}&styles=&width=256&height=256&crs=EPSG:3857&bbox={meters}"
        ));
        // Растровые тайлы портала.
        out.push(format!(
            "https://nspd.gov.ru/api/geoportal/v2/tiles/{layer_id}/{z}/{x}/{y}"
        ));
        // Резерв — растровые тайлы ПКК (ArcGIS) для участков.
        if layer_id == 36048 {
            out.push(format!(
                "https://pkk.rosreestr.ru/arcgis/rest/services/PKKBase/Parcels/MapServer/tile/{z}/{y}/{x}"
            ));
        }
    }
    out
}

/// PNG ли это (сигнатура файла): WAF иногда отдаёт HTML/JSON с кодом 200.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
}

/// Номер тайла по долготе/широте.
pub fn lonlat_to_tile(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = 2f64.powi(z as i32);
    let x = (lon + 180.0) / 360.0 * n;
    let lat_rad = lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
    let y = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_bounds_match_world() {
        let (min_x, min_y, max_x, max_y) = tile_mercator_bounds(0, 0, 0);
        assert!((min_x + crs::MERC_WORLD / 2.0).abs() < 1.0);
        assert!((max_y - crs::MERC_WORLD / 2.0).abs() < 1.0);
        assert!((max_x - min_x - crs::MERC_WORLD).abs() < 1.0);
        assert!((max_y - min_y - crs::MERC_WORLD).abs() < 1.0);
    }

    #[test]
    fn osm_url_contains_coords() {
        let url = MapSource::Osm.url(10, 20, 30).unwrap();
        assert!(url.contains("/10/20/30.png"));
    }

    #[test]
    fn source_labels_are_unique() {
        let mut set = HashSet::new();
        for (label, _) in MapSource::ALL {
            assert!(set.insert(label));
        }
    }
}
