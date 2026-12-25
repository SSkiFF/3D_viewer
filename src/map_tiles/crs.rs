//! Геодезические системы координат (ГОСТ 32453-2017) и Web Mercator.
//!
//! Реализованы проекция Гаусса-Крюгера и поперечная Меркатора (UTM) в f64,
//! пересчёт геодезических координат в ECEF и 7-параметрическое преобразование
//! Гельмерта. Библиотека МСК России построена из точных файлов `.dam`
//! (Russia.zip), без приблизительных формул по номеру субъекта.

use serde::{Deserialize, Serialize};

/// Радиус шара Web Mercator (EPSG:3857).
pub const MERC_R: f64 = 6_378_137.0;
/// Большая полуось WGS84.
pub const WGS84_A: f64 = MERC_R;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Ellipsoid {
    Krasovsky,
    Gsk2011,
    Wgs84,
}

impl Ellipsoid {
    pub fn a(self) -> f64 {
        match self {
            Ellipsoid::Krasovsky => 6_378_245.0,
            Ellipsoid::Gsk2011 => 6_378_136.5,
            Ellipsoid::Wgs84 => WGS84_A,
        }
    }

    pub fn inv_f(self) -> f64 {
        match self {
            Ellipsoid::Krasovsky => 298.3,
            Ellipsoid::Gsk2011 => 298.256_415_1,
            Ellipsoid::Wgs84 => 298.257_223_563,
        }
    }

    pub fn f(self) -> f64 {
        1.0 / self.inv_f()
    }

    pub fn e2(self) -> f64 {
        let f = self.f();
        2.0 * f - f * f
    }

    pub fn name(self) -> &'static str {
        match self {
            Ellipsoid::Krasovsky => "Красовского",
            Ellipsoid::Gsk2011 => "ГСК-2011",
            Ellipsoid::Wgs84 => "WGS-84",
        }
    }
}

/// 7 параметров Гельмерта: сдвиги (м), повороты (угл. сек.), масштаб (ppm).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Helmert {
    pub dx: f64,
    pub dy: f64,
    pub dz: f64,
    pub wx: f64,
    pub wy: f64,
    pub wz: f64,
    pub m: f64,
}

impl Helmert {
    pub fn is_identity(&self) -> bool {
        self.dx == 0.0
            && self.dy == 0.0
            && self.dz == 0.0
            && self.wx == 0.0
            && self.wy == 0.0
            && self.wz == 0.0
            && self.m == 0.0
    }
}

/// Параметры плоской прямоугольной проекции.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjParams {
    pub ellipsoid: Ellipsoid,
    /// Осевой меридиан, градусы.
    pub lon0_deg: f64,
    /// Ложный восток, м.
    pub false_easting: f64,
    /// Ложный север, м.
    pub false_northing: f64,
    /// Масштабный коэффициент на осевом меридиане.
    pub k0: f64,
    pub helmert: Helmert,
}

impl ProjParams {
    pub fn new(ellipsoid: Ellipsoid, lon0_deg: f64, false_easting: f64, k0: f64) -> Self {
        Self {
            ellipsoid,
            lon0_deg,
            false_easting,
            false_northing: 0.0,
            k0,
            helmert: Helmert::default(),
        }
    }
}

/// Пользовательская СК: клон встроенной с редактируемыми параметрами.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomCrs {
    pub name: String,
    pub proj: ProjParams,
}

impl Default for CustomCrs {
    fn default() -> Self {
        Self {
            name: "Моя СК".to_string(),
            proj: ProjParams::new(Ellipsoid::Krasovsky, 30.0, 0.0, 1.0),
        }
    }
}

/// Встроенная СК из библиотеки.
#[derive(Clone, Debug)]
pub struct BuiltinCrs {
    pub name: String,
    pub region: &'static str,
    pub proj: ProjParams,
}

/// Проверка результата пересчёта: понятная ошибка вместо «молча ничего».
pub fn validate_latlon(lat: f64, lon: f64) -> Option<String> {
    if !lat.is_finite() || !lon.is_finite() {
        return Some(
            "Пересчёт координат дал NaN. Проверьте исходные X/Y облака и выбранную СК.".to_string(),
        );
    }
    if !(-85.051_128_78..=85.051_128_78).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Some(format!(
            "Пересчёт вне допустимого диапазона: lat = {lat:.5}°, lon = {lon:.5}°. \
             Смените СК, осевой меридиан L0 или поменяйте X/Y местами."
        ));
    }
    None
}

/// Градусы -> строка ГМС: 30° 57' 00.00".
pub fn format_dms(v: f64) -> String {
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    let mut d = a.floor();
    let mut m = ((a - d) * 60.0).floor();
    let mut sec = (a - d - m / 60.0) * 3600.0;
    if sec >= 59.999_999 {
        sec = 0.0;
        m += 1.0;
    }
    if m >= 60.0 {
        m = 0.0;
        d += 1.0;
    }
    format!("{sign}{d:.0}° {m:.0}' {sec:05.2}\"")
}

/// Разбор ГМС из строки вида `30° 57' 00.00000"`, `30 57 0`, `-30,95`.
pub fn parse_dms(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .map(|c| match c {
            '°' | 'º' | '′' | '\'' | '″' | '"' | ';' | ',' => ' ',
            c => c,
        })
        .collect();
    let nums: Vec<f64> = cleaned
        .split_whitespace()
        .filter_map(|t| t.replace(',', ".").parse::<f64>().ok())
        .collect();
    if nums.is_empty() {
        return None;
    }
    let sign = if nums[0] < 0.0 { -1.0 } else { 1.0 };
    let d = nums[0].abs();
    let m = nums.get(1).copied().unwrap_or(0.0).abs();
    let sec = nums.get(2).copied().unwrap_or(0.0).abs();
    Some(sign * (d + m / 60.0 + sec / 3600.0))
}

/// Точная библиотека координатных систем России.
///
/// Данные сгенерированы из 449 файлов `.dam` архива Russia.zip без
/// приблизительных формул: осевой меридиан, ложные смещения и параметры
/// Гельмерта взяты из файлов; МСК-78 Санкт-Петербург добавлена вручную.
/// Параметры Гельмерта приведены к направлению «местная СК -> WGS84»,
/// в котором их применяет `proj_to_wgs84`.
const RU_MSK_TABLE: &str = include_str!("russia_msk.tsv");

fn region_label(code: &str) -> &'static str {
    match code {
        "CK42" => "СК-42",
        "CK42TD" => "СК-42 (Trimble)",
        "CK95" => "СК-95",
        "MCK" => "МСК",
        _ => "Россия",
    }
}

/// Полная библиотека СК России: СК-42, СК-42 (Trimble), СК-95 и МСК.
pub fn builtin_msk() -> Vec<BuiltinCrs> {
    let mut list = Vec::with_capacity(451);
    for line in RU_MSK_TABLE.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 12 {
            continue;
        }
        let num = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
        let mut proj = ProjParams::new(Ellipsoid::Krasovsky, num(2), num(3), 1.0);
        proj.false_northing = num(4);
        proj.helmert = Helmert {
            dx: num(5),
            dy: num(6),
            dz: num(7),
            wx: num(8),
            wy: num(9),
            wz: num(10),
            m: num(11),
        };
        list.push(BuiltinCrs {
            name: f[1].to_string(),
            region: region_label(f[0]),
            proj,
        });
    }
    list
}

/// Поиск по названию региона, номеру и коду СК.
pub fn search_presets(list: &[BuiltinCrs], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..list.len()).collect();
    }
    let mut out = Vec::new();
    for (i, c) in list.iter().enumerate() {
        let hay = format!("{} {}", c.name, c.region).to_lowercase();
        let code = format!("{i:03}");
        if hay.contains(&q) || hay.contains(&format!("мск-{q}")) || code == q {
            out.push(i);
        }
    }
    out
}

/// Параметры для СК-42/ГСК-2011: зона Гаусса-Крюгера 1..32.
pub fn gk_zone(ellipsoid: Ellipsoid, zone: i32) -> ProjParams {
    let z = zone.clamp(1, 32);
    ProjParams::new(
        ellipsoid,
        (z as f64) * 6.0 - 3.0,
        500_000.0 + (z as f64) * 1_000_000.0,
        1.0,
    )
}

/// Параметры UTM: зона 1..60, полушарие.
pub fn utm_zone(zone: i32, south: bool) -> ProjParams {
    let z = zone.clamp(1, 60);
    let mut p = ProjParams::new(
        Ellipsoid::Wgs84,
        (z as f64) * 6.0 - 183.0,
        500_000.0,
        0.9996,
    );
    if south {
        p.false_northing = 10_000_000.0;
    }
    p
}

fn meridian_arc(ell: Ellipsoid, lat: f64) -> f64 {
    let a = ell.a();
    let e2 = ell.e2();
    let e4 = e2 * e2;
    let e6 = e4 * e2;
    let n = a * (1.0 - e2 / 4.0 - 3.0 * e4 / 64.0 - 5.0 * e6 / 256.0);
    let b = a * (3.0 * e2 / 8.0 + 3.0 * e4 / 32.0 + 45.0 * e6 / 1024.0);
    let c = a * (15.0 * e4 / 256.0 + 45.0 * e6 / 1024.0);
    let d = a * (35.0 * e6 / 3072.0);
    n * lat - b * (2.0 * lat).sin() + c * (4.0 * lat).sin() - d * (6.0 * lat).sin()
}

/// Прямая проекция Гаусса-Крюгера / поперечная Меркатора.
pub fn proj_forward(p: &ProjParams, lat_deg: f64, lon_deg: f64) -> (f64, f64) {
    let ell = p.ellipsoid;
    let a = ell.a();
    let e2 = ell.e2();
    let ep2 = e2 / (1.0 - e2);
    let lat = lat_deg.to_radians();
    let dl = (lon_deg - p.lon0_deg).to_radians();
    let sin = lat.sin();
    let cos = lat.cos();
    let t = lat.tan();
    let n = a / (1.0 - e2 * sin * sin).sqrt();
    let eta2 = ep2 * cos * cos;
    let l = dl * cos;
    let l2 = l * l;
    let t2 = t * t;

    let x = p.k0
        * (meridian_arc(ell, lat)
            + n * t
                * (l2 / 2.0
                    + (5.0 - t2 + 9.0 * eta2 + 4.0 * eta2 * eta2) * l2 * l2 / 24.0
                    + (61.0 - 58.0 * t2 + t2 * t2) * l2 * l2 * l2 / 720.0))
        + p.false_northing;

    let y = p.k0
        * (n
            * (l
                + (1.0 - t2 + eta2) * l * l2 / 6.0
                + (5.0 - 18.0 * t2 + t2 * t2 + 14.0 * eta2 - 58.0 * eta2 * t2) * l * l2 * l2
                    / 120.0))
        + p.false_easting;

    (y, x)
}

/// Обратная проекция Гаусса-Крюгера / поперечная Меркатора.
pub fn proj_inverse(p: &ProjParams, easting: f64, northing: f64) -> (f64, f64) {
    let ell = p.ellipsoid;
    let a = ell.a();
    let e2 = ell.e2();
    let ep2 = e2 / (1.0 - e2);

    let m = (northing - p.false_northing) / p.k0;
    let mu = m / (a * (1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2 * e2 * e2 / 256.0));
    let e1 = (1.0 - (1.0 - e2).sqrt()) / (1.0 + (1.0 - e2).sqrt());
    let e1_2 = e1 * e1;
    let e1_3 = e1_2 * e1;
    let e1_4 = e1_3 * e1;

    let lat1 = mu + (3.0 * e1 / 2.0 - 27.0 * e1_3 / 32.0) * (2.0 * mu).sin()
        + (21.0 * e1_2 / 16.0 - 55.0 * e1_4 / 32.0) * (4.0 * mu).sin()
        + (151.0 * e1_3 / 96.0) * (6.0 * mu).sin()
        + (1097.0 * e1_4 / 512.0) * (8.0 * mu).sin();

    let sin1 = lat1.sin();
    let cos1 = lat1.cos();
    let tan1 = lat1.tan();
    let c1 = ep2 * cos1 * cos1;
    let t1 = tan1 * tan1;
    let n1 = a / (1.0 - e2 * sin1 * sin1).sqrt();
    let r1 = a * (1.0 - e2) / (1.0 - e2 * sin1 * sin1).powf(1.5);
    let d = (easting - p.false_easting) / (n1 * p.k0);
    let d2 = d * d;

    let lat = lat1
        - (n1 * tan1 / r1)
            * (d2 / 2.0
                - (5.0 + 3.0 * t1 + 10.0 * c1 - 4.0 * c1 * c1 - 9.0 * ep2) * d2 * d2 / 24.0
                + (61.0 + 90.0 * t1 + 298.0 * c1 + 45.0 * t1 * t1 - 252.0 * ep2 - 3.0 * c1 * c1)
                    * d2 * d2 * d2
                    / 720.0);
    let lon = p.lon0_deg.to_radians()
        + (d - (1.0 + 2.0 * t1 + c1) * d * d2 / 6.0
            + (5.0 - 2.0 * c1 + 28.0 * t1 - 3.0 * c1 * c1 + 8.0 * ep2 + 24.0 * t1 * t1) * d * d2 * d2
                / 120.0)
            / cos1;

    (lat.to_degrees(), lon.to_degrees())
}

fn geodetic_to_ecef(ell: Ellipsoid, lat_deg: f64, lon_deg: f64, h: f64) -> (f64, f64, f64) {
    let a = ell.a();
    let e2 = ell.e2();
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let n = a / (1.0 - e2 * lat.sin() * lat.sin()).sqrt();
    (
        (n + h) * lat.cos() * lon.cos(),
        (n + h) * lat.cos() * lon.sin(),
        (n * (1.0 - e2) + h) * lat.sin(),
    )
}

fn ecef_to_geodetic(ell: Ellipsoid, x: f64, y: f64, z: f64) -> (f64, f64) {
    let a = ell.a();
    let e2 = ell.e2();
    let lon = y.atan2(x);
    let p = (x * x + y * y).sqrt();
    let mut lat = z.atan2(p * (1.0 - e2));
    for _ in 0..6 {
        let n = a / (1.0 - e2 * lat.sin() * lat.sin()).sqrt();
        lat = (z + e2 * n * lat.sin()).atan2(p);
    }
    (lat.to_degrees(), lon.to_degrees())
}

fn apply_helmert(h: &Helmert, p: (f64, f64, f64)) -> (f64, f64, f64) {
    let arc = std::f64::consts::PI / (180.0 * 3600.0);
    let (wx, wy, wz) = (h.wx * arc, h.wy * arc, h.wz * arc);
    let m = h.m * 1e-6;
    (
        h.dx + (1.0 + m) * p.0 - wz * p.1 + wy * p.2,
        h.dy + wz * p.0 + (1.0 + m) * p.1 - wx * p.2,
        h.dz - wy * p.0 + wx * p.1 + (1.0 + m) * p.2,
    )
}

/// Проекционные координаты -> WGS84 (lat, lon в градусах).
pub fn proj_to_wgs84(p: &ProjParams, easting: f64, northing: f64) -> (f64, f64) {
    let (lat, lon) = proj_inverse(p, easting, northing);
    if p.helmert.is_identity() && p.ellipsoid == Ellipsoid::Wgs84 {
        return (lat, lon);
    }
    let ecef = geodetic_to_ecef(p.ellipsoid, lat, lon, 0.0);
    let ecef = apply_helmert(&p.helmert, ecef);
    ecef_to_geodetic(Ellipsoid::Wgs84, ecef.0, ecef.1, ecef.2)
}

/// WGS84 (lat, lon) -> проекционные координаты (easting, northing).
pub fn wgs84_to_proj(p: &ProjParams, lat: f64, lon: f64) -> (f64, f64) {
    if p.helmert.is_identity() && p.ellipsoid == Ellipsoid::Wgs84 {
        return proj_forward(p, lat, lon);
    }
    let arc = std::f64::consts::PI / (180.0 * 3600.0);
    let inv = Helmert {
        dx: -p.helmert.dx,
        dy: -p.helmert.dy,
        dz: -p.helmert.dz,
        wx: -p.helmert.wx,
        wy: -p.helmert.wy,
        wz: -p.helmert.wz,
        m: -p.helmert.m,
    };
    let _ = arc;
    let ecef = geodetic_to_ecef(Ellipsoid::Wgs84, lat, lon, 0.0);
    let ecef = apply_helmert(&inv, ecef);
    let (lat2, lon2) = ecef_to_geodetic(p.ellipsoid, ecef.0, ecef.1, ecef.2);
    proj_forward(p, lat2, lon2)
}

/// WGS84 (lat, lon) -> Web Mercator (EPSG:3857), метры.
pub fn lonlat_to_mercator(lat: f64, lon: f64) -> (f64, f64) {
    let x = MERC_R * lon.to_radians();
    let y = MERC_R * ((std::f64::consts::PI / 4.0) + (lat.to_radians() / 2.0)).tan().ln();
    (x, y)
}

/// Web Mercator -> WGS84 (lat, lon).
pub fn mercator_to_lonlat(x: f64, y: f64) -> (f64, f64) {
    let lon = x / MERC_R * 180.0 / std::f64::consts::PI;
    let lat = (2.0 * (y / MERC_R).exp().atan() - std::f64::consts::PI / 2.0) * 180.0
        / std::f64::consts::PI;
    (lat, lon)
}

/// Эксцентриситет эллипсоида WGS-84 (EPSG:3395).
pub const WGS84_E: f64 = 0.081_819_190_842_6;

/// WGS84 (lat, lon) -> эллиптический Меркатор EPSG:3395, метры.
///
/// y = a * ln( tan(pi/4 + lat/2) * ((1 - e*sin(lat)) / (1 + e*sin(lat)))^(e/2) )
pub fn lonlat_to_mercator_3395(lat: f64, lon: f64) -> (f64, f64) {
    let e = WGS84_E;
    let la = lat.to_radians().clamp(-89.9, 89.9);
    let x = MERC_R * lon.to_radians();
    let s = la.sin();
    let y = MERC_R
        * ((std::f64::consts::PI / 4.0 + la / 2.0).tan()
            * ((1.0 - e * s) / (1.0 + e * s)).powf(e / 2.0))
        .ln();
    (x, y)
}

/// Эллиптический Меркатор EPSG:3395 -> WGS84 (lat, lon).
///
/// Обратная задача решается итерациями по широте (обратной формулы нет).
pub fn mercator_3395_to_lonlat(x: f64, y: f64) -> (f64, f64) {
    let e = WGS84_E;
    let lon = x / MERC_R * 180.0 / std::f64::consts::PI;
    let t = (-y / MERC_R).exp();
    let mut phi = std::f64::consts::PI / 2.0 - 2.0 * t.atan();
    let eps = 1e-9f64;
    phi = phi.clamp(-std::f64::consts::FRAC_PI_2 + eps, std::f64::consts::FRAC_PI_2 - eps);
    for _ in 0..15 {
        let es = e * phi.sin();
        let next = std::f64::consts::PI / 2.0
            - 2.0 * (t * ((1.0 - es) / (1.0 + es)).powf(e / 2.0)).atan();
        if (next - phi).abs() < 1e-12 {
            phi = next;
            break;
        }
        phi = next;
    }
    (phi.to_degrees(), lon)
}

/// Полная ширина мира в Web Mercator на уровне z=0.
pub const MERC_WORLD: f64 = 40_075_016.685_578_5;

/// Сохраняет пользовательскую СК в JSON.
pub fn save_custom(path: &std::path::Path, crs: &CustomCrs) -> Result<(), String> {
    let text = serde_json::to_string_pretty(crs).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// Загружает пользовательскую СК из JSON.
pub fn load_custom(path: &std::path::Path) -> Result<CustomCrs, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

// ---------- Импорт СК из файлов контроллеров, WKT и PROJ ----------

fn numbers_in(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        let is_num = c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E';
        if is_num {
            if (c == '-' || c == '+') && !cur.is_empty() && !cur.ends_with('e') && !cur.ends_with('E') {
                if let Ok(v) = cur.parse::<f64>() {
                    out.push(v);
                }
                cur.clear();
            }
            cur.push(c);
        } else if !cur.is_empty() {
            let mut tok = cur.clone();
            cur.clear();
            while tok.ends_with('e') || tok.ends_with('E') || tok.ends_with('+') || tok.ends_with('-') {
                tok.pop();
            }
            if let Ok(v) = tok.parse::<f64>() {
                out.push(v);
            }
        }
    }
    if !cur.is_empty() {
        if let Ok(v) = cur.parse::<f64>() {
            out.push(v);
        }
    }
    out
}

fn as_degrees(v: f64) -> f64 {
    if v.abs() <= std::f64::consts::PI + 0.05 && v.abs() > 1e-9 {
        v.to_degrees()
    } else {
        v
    }
}

fn ellipsoid_for(a: Option<f64>) -> Ellipsoid {
    match a {
        Some(a) if (a - 6_378_245.0).abs() < 200.0 => Ellipsoid::Krasovsky,
        Some(a) if (a - 6_378_137.0).abs() < 200.0 => Ellipsoid::Wgs84,
        _ => Ellipsoid::Krasovsky,
    }
}

/// Автоопределение формата СК и импорт параметров.
pub fn import_crs(path: &std::path::Path) -> Result<CustomCrs, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Не удалось прочитать файл: {e}"))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let head = text.trim_start();
    if ext == "json" || head.starts_with('{') {
        return load_custom(path).map_err(|e| e.to_string());
    }
    if head.contains("PROJCS") || head.contains("PROJCRS") || head.contains("GEOGCS") {
        return parse_wkt(&text, path);
    }
    if text.contains("+proj=") || text.contains("+proj ") {
        return parse_proj(&text, path);
    }
    parse_trimble(&text, path)
}

fn file_name_of(path: &std::path::Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Импорт СК")
        .to_string()
}

/// DAM / CSD / DC / файл без расширения из геодезических контроллеров.
fn parse_trimble(text: &str, path: &std::path::Path) -> Result<CustomCrs, String> {
    let mut p = ProjParams::new(Ellipsoid::Krasovsky, 0.0, 0.0, 1.0);
    let mut a: Option<f64> = None;
    let mut inv_f: Option<f64> = None;
    let mut has_l0 = false;
    let mut has_fe = false;
    let mut has_fn = false;
    let mut helm_scale: Option<f64> = None;
    let mut ell_name = String::new();

    // Формат «метка: значение» (Trimble DAM/CSD/DC, в т.ч. русские подписи).
    for line in text.lines() {
        let low = line.to_lowercase();
        let label = low
            .split_once(':')
            .map(|(k, _)| k.trim())
            .or_else(|| low.split_once('\t').map(|(k, _)| k.trim()))
            .unwrap_or(low.trim());
        let nums = numbers_in(line.split_once(':').map(|(_, v)| v).unwrap_or(line));
        if nums.is_empty() {
            continue;
        }
        let dms = || -> Option<f64> {
            if nums.len() >= 2 && nums[0].abs() < 360.0 && nums[1].abs() < 60.0 {
                let sec = if nums.len() > 2 && nums[2].abs() < 60.0 { nums[2] } else { 0.0 };
                let sign = if nums[0] < 0.0 { -1.0 } else { 1.0 };
                return Some(sign * (nums[0].abs() + nums[1].abs() / 60.0 + sec.abs() / 3600.0));
            }
            None
        };
        let is_l0 = label.contains("осевой меридиан")
            || label.contains("central meridian")
            || label.contains("longitude of origin")
            || label.contains("lon_0")
            || label.contains("долгота осевого");
        let is_fn = label.contains("сдвиг на север")
            || label.contains("ложный север")
            || label.contains("false northing")
            || label.contains("northing");
        let is_fe = label.contains("сдвиг на восток")
            || label.contains("ложный восток")
            || label.contains("false easting")
            || label.contains("easting");
        let is_dx = label.contains("сдвиг по x") || label.contains("translation x") || label == "dx";
        let is_dy = label.contains("сдвиг по y") || label.contains("translation y") || label == "dy";
        let is_dz = label.contains("сдвиг по z") || label.contains("translation z") || label == "dz";
        let is_wx = label.contains("разворот по x") || label.contains("rotation x") || label == "wx";
        let is_wy = label.contains("разворот по y") || label.contains("rotation y") || label == "wy";
        let is_wz = label.contains("разворот по z") || label.contains("rotation z") || label == "wz";
        let is_helm_scale = label.contains("масштабный коэффициент")
            || label.contains("scale factor ppm")
            || label.contains("ppm");
        let is_k0 = !is_helm_scale
            && (label == "масштаб" || label.contains("масштаб:") || label.contains("scale factor"));

        if is_l0 {
            p.lon0_deg = dms().unwrap_or_else(|| as_degrees(nums[0]));
            has_l0 = true;
        } else if is_fn {
            p.false_northing = nums[0];
            has_fn = true;
        } else if is_fe {
            p.false_easting = nums[0];
            has_fe = true;
        } else if is_dx {
            p.helmert.dx = nums[0];
        } else if is_dy {
            p.helmert.dy = nums[0];
        } else if is_dz {
            p.helmert.dz = nums[0];
        } else if is_wx {
            p.helmert.wx = nums[0];
        } else if is_wy {
            p.helmert.wy = nums[0];
        } else if is_wz {
            p.helmert.wz = nums[0];
        } else if is_helm_scale {
            let v = nums[0];
            helm_scale = Some(if v > 1.0 { (v - 1.0) * 1_000_000.0 } else { v });
        } else if is_k0 && nums[0] > 0.5 && nums[0] < 2.0 {
            p.k0 = nums[0];
        } else if label.contains("большая полуось") || label.contains("semi-major") || label.contains("semi major") {
            a = Some(nums[0]);
        } else if label.contains("сжатие") || label.contains("1/f") || label.contains("inverse flattening") {
            inv_f = Some(nums[0]);
        } else if label.contains("эллипсоид") || label.contains("ellipsoid") || label.contains("datum") {
            ell_name = line.to_lowercase();
        }
    }

    let all = numbers_in(text);
    // Позиционный блок проекции идёт сразу за строкой геоида (.GGF / EGM08):
    // порядок L0 (рад), [0.0], False Northing, False Easting, масштаб k0.
    if !has_l0 || !has_fn || !has_fe {
        let probe = |vals: &[f64]| -> Option<(f64, f64, f64, Option<f64>)> {
            for i in 0..vals.len() {
                let v = vals[i];
                if !(v.abs() > 0.03 && v.abs() < 3.2) {
                    continue;
                }
                let mut j = i + 1;
                while j < vals.len() && vals[j].abs() < 1e-6 {
                    j += 1;
                }
                if j + 1 < vals.len() && vals[j].abs() > 100_000.0 && vals[j + 1].abs() > 100_000.0 {
                    // False Northing обычно отрицательный, False Easting — положительный.
                    let (fn_c, fe_c) = if vals[j] >= 0.0 && vals[j + 1] < 0.0 {
                        (vals[j + 1], vals[j])
                    } else {
                        (vals[j], vals[j + 1])
                    };
                    let k0 = vals.get(j + 2).copied().filter(|k| *k > 0.5 && *k < 2.0);
                    return Some((as_degrees(v), fn_c, fe_c, k0));
                }
            }
            None
        };
        let lines: Vec<&str> = text.lines().collect();
        let anchor = lines.iter().position(|l| {
            let u = l.to_uppercase();
            u.contains(".GGF") || u.contains("EGM") || u.contains("GEOID") || u.contains("ГЕОИД")
        });
        let block = anchor
            .and_then(|a| probe(&numbers_in(&lines[a..].join("\n"))))
            .or_else(|| probe(&all));
        if let Some((lon0, fn_c, fe_c, k0)) = block {
            if !has_l0 {
                p.lon0_deg = lon0;
                has_l0 = true;
            }
            if !has_fn {
                p.false_northing = fn_c;
                has_fn = true;
            }
            if !has_fe {
                p.false_easting = fe_c;
                has_fe = true;
            }
            if let Some(k) = k0 {
                p.k0 = k;
            }
        }
    }
    // Блок 7 параметров Гельмерта: масштаб чуть больше 1.0 (напр. 1.00000104),
    // перед ним dx, dy, dz (м) и wx, wy, wz (угл. сек.).
    if all.len() > 6 {
        for j in (6..all.len()).rev() {
            let sc = all[j];
            if !(sc > 1.0 && sc < 1.001) {
                continue;
            }
            let (dx, dy, dz) = (all[j - 6], all[j - 5], all[j - 4]);
            let (wx, wy, wz) = (all[j - 3], all[j - 2], all[j - 1]);
            // Сдвиги — десятки метров, повороты — единицы угловых секунд.
            if dx.abs() < 1e4
                && dy.abs() < 1e4
                && dz.abs() < 1e4
                && wx.abs() < 100.0
                && wy.abs() < 100.0
                && wz.abs() < 100.0
            {
                p.helmert = Helmert {
                    dx,
                    dy,
                    dz,
                    wx,
                    wy,
                    wz,
                    m: (sc - 1.0) * 1_000_000.0,
                };
                break;
            }
        }
    }
    // Параметры DAM заданы как прямой переход местная СК (Красовский / СК-42) ->
    // WGS84 (Trimble 7-parameter Position Vector), поэтому используем их как есть.
    if let Some(m) = helm_scale {
        p.helmert.m = m;
    }
    if a.is_none() {
        a = all
            .iter()
            .copied()
            .find(|v| (*v - 6_378_245.0).abs() < 300.0 || (*v - 6_378_137.0).abs() < 300.0);
    }
    if inv_f.is_none() {
        inv_f = all.iter().copied().find(|v| *v > 290.0 && *v < 310.0);
    }
    p.ellipsoid = if ell_name.contains("гск") {
        Ellipsoid::Gsk2011
    } else {
        ellipsoid_for(a)
    };
    let _ = inv_f;
    if !has_l0 && !has_fe && !has_fn {
        return Err("Не удалось распознать параметры СК в файле".to_string());
    }
    Ok(CustomCrs {
        name: format!("{} (из файла)", file_name_of(path)),
        proj: p,
    })
}

fn wkt_value(text: &str, key: &str) -> Option<f64> {
    let low = text.to_lowercase();
    let k = key.to_lowercase();
    let i = low.find(&k)?;
    let rest = &text[i + k.len()..];
    let start = rest.find(|c: char| c.is_ascii_digit() || c == '-' || c == '.')?;
    let tail = &rest[start..];
    let end = tail
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E'))
        .unwrap_or(tail.len());
    let mut tok = &tail[..end];
    while tok.ends_with('e') || tok.ends_with('E') || tok.ends_with('+') || tok.ends_with('-') {
        tok = &tok[..tok.len() - 1];
    }
    tok.parse().ok()
}

fn parse_wkt(text: &str, path: &std::path::Path) -> Result<CustomCrs, String> {
    let mut p = ProjParams::new(Ellipsoid::Krasovsky, 0.0, 0.0, 1.0);
    if let Some(v) = wkt_value(text, "central_meridian") {
        p.lon0_deg = as_degrees(v);
    }
    if let Some(v) = wkt_value(text, "false_easting") {
        p.false_easting = v;
    }
    if let Some(v) = wkt_value(text, "false_northing") {
        p.false_northing = v;
    }
    if let Some(v) = wkt_value(text, "scale_factor") {
        p.k0 = v;
    }
    let spheroid: Vec<f64> = numbers_in(text);
    let a = spheroid
        .iter()
        .copied()
        .find(|v| (*v - 6_378_245.0).abs() < 500.0 || (*v - 6_378_137.0).abs() < 500.0);
    p.ellipsoid = ellipsoid_for(a);
    if let Some(i) = text.to_uppercase().find("TOWGS84") {
        let tail = &text[i..];
        let nums = numbers_in(tail.split(']').next().unwrap_or(tail));
        if nums.len() >= 3 {
            p.helmert.dx = nums[0];
            p.helmert.dy = nums[1];
            p.helmert.dz = nums[2];
        }
        if nums.len() >= 6 {
            p.helmert.wx = nums[3];
            p.helmert.wy = nums[4];
            p.helmert.wz = nums[5];
        }
        if nums.len() >= 7 {
            p.helmert.m = nums[6];
        }
    }
    Ok(CustomCrs {
        name: format!("{} (WKT)", file_name_of(path)),
        proj: p,
    })
}

fn parse_proj(text: &str, path: &std::path::Path) -> Result<CustomCrs, String> {
    let mut p = ProjParams::new(Ellipsoid::Krasovsky, 0.0, 0.0, 1.0);
    for token in text.split_whitespace() {
        let Some(rest) = token.strip_prefix('+') else { continue };
        let mut it = rest.splitn(2, '=');
        let key = it.next().unwrap_or("");
        let val = it.next().unwrap_or("");
        match key {
            "lon_0" | "lon0" | "c" => {
                if let Ok(v) = val.parse::<f64>() {
                    p.lon0_deg = as_degrees(v);
                }
            }
            "x_0" | "x0" => {
                if let Ok(v) = val.parse::<f64>() {
                    p.false_easting = v;
                }
            }
            "y_0" | "y0" => {
                if let Ok(v) = val.parse::<f64>() {
                    p.false_northing = v;
                }
            }
            "k" | "k_0" => {
                if let Ok(v) = val.parse::<f64>() {
                    p.k0 = v;
                }
            }
            "towgs84" => {
                let vv: Vec<f64> = val.split(',').filter_map(|s| s.parse().ok()).collect();
                if vv.len() >= 3 {
                    p.helmert.dx = vv[0];
                    p.helmert.dy = vv[1];
                    p.helmert.dz = vv[2];
                }
                if vv.len() >= 6 {
                    p.helmert.wx = vv[3];
                    p.helmert.wy = vv[4];
                    p.helmert.wz = vv[5];
                }
                if vv.len() >= 7 {
                    p.helmert.m = vv[6];
                }
            }
            "a" | "ellps" => {
                if let Ok(v) = val.parse::<f64>() {
                    p.ellipsoid = ellipsoid_for(Some(v));
                } else if val.contains("krass") || val.contains("kras") {
                    p.ellipsoid = Ellipsoid::Krasovsky;
                } else if val.contains("WGS84") || val.contains("wgs84") {
                    p.ellipsoid = Ellipsoid::Wgs84;
                }
            }
            _ => {}
        }
    }
    Ok(CustomCrs {
        name: format!("{} (PROJ)", file_name_of(path)),
        proj: p,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utm_roundtrip_is_stable() {
        let p = utm_zone(37, false);
        let (e, n) = wgs84_to_proj(&p, 59.93, 30.31);
        assert!(e > 400_000.0 && e < 700_000.0, "easting {e}");
        let (lat, lon) = proj_to_wgs84(&p, e, n);
        assert!((lat - 59.93).abs() < 1e-4, "lat {lat}");
        assert!((lon - 30.31).abs() < 1e-4, "lon {lon}");
    }

    #[test]
    fn gk_roundtrip_is_stable() {
        let p = gk_zone(Ellipsoid::Krasovsky, 6);
        let (e, n) = proj_forward(&p, 55.75, 37.61);
        let (lat, lon) = proj_inverse(&p, e, n);
        assert!((lat - 55.75).abs() < 1e-5);
        assert!((lon - 37.61).abs() < 1e-5);
    }

    #[test]
    fn russia_library_contains_all_dam_entries() {
        let list = builtin_msk();
        assert_eq!(list.len(), 451, "library size");
        let mck51 = list
            .iter()
            .find(|c| c.name == "MCK-51 Zone 1")
            .expect("MCK-51 Zone 1");
        assert!((mck51.proj.lon0_deg - 32.033_333_333_3).abs() < 1e-6);
        assert!((mck51.proj.false_easting - 1_400_000.0).abs() < 1e-6);
        assert!((mck51.proj.false_northing + 7_011_057.628).abs() < 1e-6);
        assert!((mck51.proj.helmert.dx - 23.9).abs() < 1e-9);
        assert!((mck51.proj.helmert.dy + 141.3).abs() < 1e-9);
        assert!((mck51.proj.helmert.m + 0.12).abs() < 1e-9);
    }

    #[test]
    fn spb_axis_order_and_msk_47_zone2() {
        // scene_x — Easting, scene_y — Northing (CAD/LAS). FN вычитается из scene_y,
        // FE — из scene_x, истинный север даёт широту, истинный восток — долготу.
        let mut p = ProjParams::new(Ellipsoid::Krasovsky, 30.95, 2_250_000.0, 1.0);
        p.false_northing = -6_211_057.628;
        let (lat, lon) = proj_to_wgs84(&p, 2_215_000.0, 430_000.0);
        assert!((59.8..=60.1).contains(&lat), "lat {lat}");
        assert!((30.1..=30.6).contains(&lon), "lon {lon}");
    }

    #[test]
    fn library_has_spb_and_msk_47_zone2() {
        let list = builtin_msk();
        assert!(list.iter().any(|c| c.name.starts_with("MCK-78")), "MCK-78");
        let z = list
            .iter()
            .find(|c| c.name == "MCK-47 Zone 2")
            .expect("MCK-47 Zone 2");
        assert!((z.proj.lon0_deg - 30.95).abs() < 1e-6);
        assert!((z.proj.false_easting - 2_250_000.0).abs() < 1e-6);
        assert!((z.proj.false_northing + 6_211_057.628).abs() < 1e-6);
    }

    #[test]
    fn mercator_roundtrip() {
        let (x, y) = lonlat_to_mercator(59.93, 30.31);
        let (lat, lon) = mercator_to_lonlat(x, y);
        assert!((lat - 59.93).abs() < 1e-9);
        assert!((lon - 30.31).abs() < 1e-9);
    }

    #[test]
    fn custom_crs_json_roundtrip() {
        let mut c = CustomCrs::default();
        c.name = "Тест".into();
        c.proj.helmert.dx = 12.5;
        let text = serde_json::to_string(&c).unwrap();
        let back: CustomCrs = serde_json::from_str(&text).unwrap();
        assert_eq!(back, c);
    }
}

#[cfg(test)]
mod yandex_mercator_tests {
    use super::*;

    #[test]
    fn mercator_3395_roundtrip() {
        // Мурманск, Санкт-Петербург, Москва.
        for (lat, lon) in [(68.97, 33.08), (59.94, 30.31), (55.75, 37.61)] {
            let (x, y) = lonlat_to_mercator_3395(lat, lon);
            let (la, lo) = mercator_3395_to_lonlat(x, y);
            assert!((la - lat).abs() < 1e-7, "lat {la} != {lat}");
            assert!((lo - lon).abs() < 1e-7, "lon {lo} != {lon}");
        }
    }

    #[test]
    fn mercator_3395_equals_web_on_equator() {
        let (ax, ay) = lonlat_to_mercator(0.0, 45.0);
        let (bx, by) = lonlat_to_mercator_3395(0.0, 45.0);
        assert!((ax - bx).abs() < 1e-6);
        assert!((ay - by).abs() < 1e-6);
    }
}
