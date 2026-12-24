//! Геодезические системы координат (ГОСТ 32453-2017) и Web Mercator.
//!
//! Реализованы проекция Гаусса-Крюгера и поперечная Меркатора (UTM) в f64,
//! пересчёт геодезических координат в ECEF и 7-параметрическое преобразование
//! Гельмерта. Параметры местных систем (МСК) заданы приближённо — уточняйте
//! по документации региона.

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
    pub name: &'static str,
    pub region: &'static str,
    pub proj: ProjParams,
}

fn gk(ellipsoid: Ellipsoid, lon0: f64, fe: f64) -> ProjParams {
    ProjParams::new(ellipsoid, lon0, fe, 1.0)
}

/// Библиотека МСК (параметры ориентировочные, по документации регионов).
/// МСК-78 (Санкт-Петербург): L0 = 30°, Гаусс-Крюгер на эллипсоиде Красовского.
fn msk78(false_easting: f64, false_northing: f64) -> ProjParams {
    let mut p = ProjParams::new(Ellipsoid::Krasovsky, 30.0, false_easting, 1.0);
    p.false_northing = false_northing;
    p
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

pub fn builtin_msk() -> Vec<BuiltinCrs> {
    vec![
        BuiltinCrs { name: "МСК-78, Санкт-Петербург (FE 1 450 000)", region: "СПб", proj: msk78(1_450_000.0, 0.0) },
        BuiltinCrs { name: "МСК-78, Санкт-Петербург (FE 1 250 000)", region: "СПб", proj: msk78(1_250_000.0, 0.0) },
        BuiltinCrs { name: "МСК-78, Ленинградская обл. (FN −6 000 000)", region: "ЛО", proj: msk78(1_450_000.0, -6_000_000.0) },
        BuiltinCrs { name: "МСК-47, Ленинградская обл., зона 1", region: "ЛО-1", proj: gk(Ellipsoid::Krasovsky, 29.0, 0.0) },
        BuiltinCrs { name: "МСК-47, Ленинградская обл., зона 2", region: "ЛО-2", proj: gk(Ellipsoid::Krasovsky, 31.0, 0.0) },
        BuiltinCrs { name: "МСК-77, Москва", region: "Москва", proj: gk(Ellipsoid::Krasovsky, 37.5, 0.0) },
        BuiltinCrs { name: "МСК-50, Московская обл., зона 1", region: "МО-1", proj: gk(Ellipsoid::Krasovsky, 36.0, 0.0) },
        BuiltinCrs { name: "МСК-50, Московская обл., зона 2", region: "МО-2", proj: gk(Ellipsoid::Krasovsky, 39.0, 0.0) },
        BuiltinCrs { name: "МСК-23, Краснодарский край", region: "23", proj: gk(Ellipsoid::Krasovsky, 38.0, 0.0) },
        BuiltinCrs { name: "МСК-54, Новосибирская обл.", region: "54", proj: gk(Ellipsoid::Krasovsky, 82.0, 0.0) },
        BuiltinCrs { name: "МСК-66, Свердловская обл.", region: "66", proj: gk(Ellipsoid::Krasovsky, 60.0, 0.0) },
        BuiltinCrs { name: "МСК-16, Республика Татарстан", region: "16", proj: gk(Ellipsoid::Krasovsky, 49.0, 0.0) },
        BuiltinCrs { name: "МСК-02, Республика Башкортостан", region: "02", proj: gk(Ellipsoid::Krasovsky, 56.0, 0.0) },
        BuiltinCrs { name: "МСК-36, Воронежская обл.", region: "36", proj: gk(Ellipsoid::Krasovsky, 39.0, 0.0) },
        BuiltinCrs { name: "МСК-61, Ростовская обл.", region: "61", proj: gk(Ellipsoid::Krasovsky, 39.0, 0.0) },
    ]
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
