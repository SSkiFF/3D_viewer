//! Фоновая загрузка тайлов (сеть + дисковый кэш) без блокировки UI.

use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::map_tiles::cache;
use crate::map_tiles::MapSource;

/// Ключ тайла.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TileKey {
    pub src: u8,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

/// OSM и Google блокируют запросы без внятного User-Agent.
const USER_AGENT: &str = "Mozilla/5.0 (compatible; 3DPointCloudViewer/0.2.1)";

/// Браузерные заголовки портала НСПД: без них WAF отдаёт 403.
const NSPD_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const NSPD_REFERER: &str = "https://nspd.gov.ru/map";
const NSPD_ORIGIN: &str = "https://nspd.gov.ru";

/// Максимум одновременных запросов тайлов за кадр.
pub const MAX_PARALLEL_REQUESTS: usize = 16;

/// Бюджет тайлов на всю площадь квартала (22 x 22): больше — «кусок» карты
/// вокруг центра вместо полного покрытия, плюс сотни МБ GPU-памяти.
pub const MAX_TILES_PER_PASS: usize = 484;

/// Ответ загрузчика тайла.
pub struct TileReply {
    /// Запрошенный ключ (z, x, y — как их просил рендер).
    pub key: TileKey,
    pub bytes: Result<Vec<u8>, String>,
    /// Зум, с которого реально получены данные (< key.z при 404-фолбэке).
    pub data_z: u8,
    /// Последний запрошенный URL — для диагностики в окне карты.
    pub url: String,
}

/// Очередь загрузки тайлов: запросы уходят в отдельные потоки.
pub struct TileLoader {
    tx: Sender<TileReply>,
    rx: Receiver<TileReply>,
}

impl TileLoader {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }

    /// Ставит тайл в очередь: сначала диск, затем сеть.
    pub fn request(
        &self,
        key: TileKey,
        url: String,
        source_dir: &'static str,
        ctx: egui::Context,
    ) {
        self.request_timeout(key, url, source_dir, ctx, 20);
    }

    /// То же, но с явным таймаутом сети (НСПД Росреестра — 5 с).
    pub fn request_timeout(
        &self,
        key: TileKey,
        url: String,
        source_dir: &'static str,
        ctx: egui::Context,
        timeout_secs: u64,
    ) {
        self.request_referer(key, url, source_dir, ctx, timeout_secs, None);
    }

    /// Запрос со своим заголовком `Referer` (портал НСПД требует
    /// `Referer: https://nspd.gov.ru/map`, иначе отдаёт отказ).
    pub fn request_referer(
        &self,
        key: TileKey,
        url: String,
        source_dir: &'static str,
        ctx: egui::Context,
        timeout_secs: u64,
        referer: Option<String>,
    ) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(bytes) = cache::read_tile(source_dir, key.z, key.x, key.y) {
                let _ = tx.send(TileReply { key, bytes: Ok(bytes), data_z: key.z, url });
                ctx.request_repaint();
                return;
            }
            let result = download(&url, timeout_secs, referer.as_deref(), None);
            if let Ok(bytes) = &result {
                cache::write_tile(source_dir, key.z, key.x, key.y, bytes);
            }
            let _ = tx.send(TileReply { key, bytes: result, data_z: key.z, url });
            // Тайл готов — сразу просим перерисовку, чтобы текстура попала на экран.
            ctx.request_repaint();
        });
    }

    /// Тайл подложки: заголовки источника (Яндекс требует Referer и UA) и
    /// автопонижение зума, если сервер ответил 404 на текущем зуме.
    pub fn request_map_tile(&self, key: TileKey, src: MapSource, ctx: egui::Context) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (bytes, data_z, url) = fetch_map_tile(src, key);
            let _ = tx.send(TileReply { key, bytes, data_z, url });
            ctx.request_repaint();
        });
    }

    /// Прозрачный тайл НСПД Росреестра: WMS 1.1.1 с браузерными заголовками,
    /// системным хранилищем сертификатов и автопонижением зума при 403/404.
    pub fn request_nspd(
        &self,
        key: TileKey,
        template: String,
        layer_id: u32,
        ctx: egui::Context,
    ) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (bytes, data_z, url) = fetch_nspd_tile(&template, layer_id, key);
            let _ = tx.send(TileReply { key, bytes, data_z, url });
            ctx.request_repaint();
        });
    }

    /// Забирает готовые тайлы (не блокирует).
    pub fn poll(&mut self) -> Vec<TileReply> {
        let mut out = Vec::new();
        while let Ok(item) = self.rx.try_recv() {
            out.push(item);
        }
        out
    }

    /// Отбрасывает все уже пришедшие, но не забранные тайлы: после «Выкл»
    /// запоздавшие загрузки не должны возвращать подложку на сцену.
    pub fn discard(&mut self) {
        while self.rx.try_recv().is_ok() {}
    }
}

/// Скачивает тайл подложки, при 404/403/пустом ответе поднимается на зум
/// выше (родитель).
///
/// Возвращает (данные, фактический зум данных, последний URL).
fn fetch_map_tile(src: MapSource, key: TileKey) -> (Result<Vec<u8>, String>, u8, String) {
    let max_z = src.max_zoom();
    let mut z = key.z.min(max_z);
    let mut x = if z == key.z { key.x } else { key.x >> (key.z - z) };
    let mut y = if z == key.z { key.y } else { key.y >> (key.z - z) };
    let mut last_url = String::new();
    loop {
        let Some(url) = src.url(z, x, y) else {
            return (Err("Источник выключен".to_string()), z, last_url);
        };
        last_url = url.clone();
        if let Some(bytes) = cache::read_tile(src.dir(), z, x, y) {
            return (Ok(bytes), z, url);
        }
        match download(&url, 20, src.referer(), src.user_agent()) {
            Ok(bytes) => {
                cache::write_tile(src.dir(), z, x, y, &bytes);
                return (Ok(bytes), z, url);
            }
            Err(e) => {
                // Вне крупных городов у Яндекса снимков на z=19..20 нет — 404.
                if soft_failure(&e) && z > 12 {
                    z -= 1;
                    x /= 2;
                    y /= 2;
                    continue;
                }
                return (Err(e), z, url);
            }
        }
    }
}

/// Скачивает прозрачный тайл WMS НСПД с автопонижением зума.
///
/// Пробует пользовательский шаблон, затем запасные форматы портала. Кэш
/// проверяется по сигнатуре PNG: WAF умеет отдавать HTML с кодом 200, и такой
/// файл раньше «залипал» в кэше навсегда.
fn fetch_nspd_tile(
    template: &str,
    layer_id: u32,
    key: TileKey,
) -> (Result<Vec<u8>, String>, u8, String) {
    let dir = crate::map_tiles::nspd_dir(layer_id);
    let mut z = key.z.min(crate::map_tiles::NSPD_MAX_ZOOM);
    let mut x = key.x >> (key.z - z);
    let mut y = key.y >> (key.z - z);
    let mut last_err = String::new();
    let mut last_url = String::new();
    loop {
        if let Some(bytes) = cache::read_tile(dir, z, x, y) {
            if crate::map_tiles::is_png(&bytes) {
                let url = crate::map_tiles::nspd_candidates(template, layer_id, z, x, y)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                return (Ok(bytes), z, url);
            }
            // Битый кэш (HTML/JSON вместо PNG) — удаляем и качаем заново.
            cache::remove_tile(dir, z, x, y);
        }
        for url in crate::map_tiles::nspd_candidates(template, layer_id, z, x, y) {
            last_url = url.clone();
            match download_nspd(&url) {
                Ok(bytes) if crate::map_tiles::is_png(&bytes) => {
                    cache::write_tile(dir, z, x, y, &bytes);
                    return (Ok(bytes), z, url);
                }
                Ok(bytes) => {
                    let head: String = String::from_utf8_lossy(&bytes[..bytes.len().min(120)])
                        .replace(['\n', '\r'], " ");
                    last_err = format!("не PNG ({} байт): {head}", bytes.len());
                }
                Err(e) => last_err = e,
            }
        }
        // НСПД на высоких зумах отдаёт пустые/403/404 тайлы.
        if soft_failure(&last_err) && z > 12 {
            z -= 1;
            x /= 2;
            y /= 2;
            continue;
        }
        return (Err(last_err), z, last_url);
    }
}

/// Ошибка, при которой имеет смысл понизить зум (нет тайла / нет доступа).
fn soft_failure(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("404")
        || e.contains("403")
        || e.contains("410")
        || e.contains("not found")
        || e.contains("forbidden")
        || e.contains("пустой ответ")
}

/// Похоже ли на ошибку TLS/сертификата (НУЦ Минцифры РФ в nspd.gov.ru).
fn is_tls_error(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("certificate")
        || e.contains("cert")
        || e.contains("tls")
        || e.contains("ssl")
        || e.contains("handshake")
        || e.contains("unknown issuer")
        || e.contains("bad signature")
}

/// HTTP-клиент с системным хранилищем сертификатов.
///
/// На Windows `native-tls` использует schannel и доверяет корневым
/// сертификатам из хранилища ОС, где и лежит НУЦ Минцифры РФ. `insecure`
/// отключает строгую проверку цепочки — fallback для nspd.gov.ru.
#[cfg(target_os = "windows")]
fn system_agent(insecure: bool) -> Option<ureq::Agent> {
    let mut builder = native_tls::TlsConnector::builder();
    if insecure {
        builder.danger_accept_invalid_certs(true);
    }
    let connector = builder.build().ok()?;
    Some(
        ureq::AgentBuilder::new()
            .tls_connector(std::sync::Arc::new(connector))
            .build(),
    )
}

#[cfg(not(target_os = "windows"))]
fn system_agent(_insecure: bool) -> Option<ureq::Agent> {
    None
}

/// Загрузка с явным набором заголовков.
fn fetch_with_agent(
    agent: &ureq::Agent,
    url: &str,
    timeout_secs: u64,
    referer: Option<&str>,
    user_agent: &str,
) -> Result<Vec<u8>, String> {
    let mut req = agent
        .get(url)
        .set("User-Agent", user_agent)
        .set("Accept", "image/png,image/*,*/*;q=0.8")
        .set("Accept-Language", "ru-RU,ru;q=0.9")
        .timeout(std::time::Duration::from_secs(timeout_secs.max(1)));
    if let Some(r) = referer {
        req = req.set("Referer", r);
    }
    let resp = req.call().map_err(|e| format!("{e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(8 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| format!("{e}"))?;
    if buf.is_empty() {
        return Err("пустой ответ".to_string());
    }
    Ok(buf)
}

/// Тайл НСПД: браузерные заголовки WAF + системные корневые сертификаты,
/// при ошибке цепочки УЦ — повтор без строгой проверки корня.
fn download_nspd(url: &str) -> Result<Vec<u8>, String> {
    const TIMEOUT: u64 = 8;
    let headers = |agent: &ureq::Agent| {
        agent
            .get(url)
            .set("User-Agent", NSPD_UA)
            .set("Referer", NSPD_REFERER)
            .set("Origin", NSPD_ORIGIN)
            .set("Accept", "image/png,image/*,*/*;q=0.8")
            .set("Accept-Language", "ru-RU,ru;q=0.9")
            .set("Sec-Fetch-Dest", "image")
            .set("Sec-Fetch-Mode", "no-cors")
            .set("Sec-Fetch-Site", "same-origin")
            .timeout(std::time::Duration::from_secs(TIMEOUT))
    };
    let read = |req: ureq::Request| -> Result<Vec<u8>, String> {
        let resp = match req.call() {
            Ok(r) => r,
            // Сервер ответил кодом ошибки: показываем статус и начало тела,
            // чтобы в панели было видно, что именно ответил НСПД (403/WAF и т.п.).
            Err(ureq::Error::Status(code, resp)) => {
                let ct = resp.header("content-type").unwrap_or("").to_string();
                let mut body = String::new();
                let _ = resp.into_reader().take(4096).read_to_string(&mut body);
                let body: String = body.chars().take(140).collect();
                return Err(format!(
                    "HTTP {code} ({ct}): {}",
                    body.replace(['\n', '\r'], " ")
                ));
            }
            Err(e) => return Err(format!("{e}")),
        };
        let ct = resp.header("content-type").unwrap_or("").to_string();
        let mut buf = Vec::new();
        resp.into_reader()
            .take(8 * 1024 * 1024)
            .read_to_end(&mut buf)
            .map_err(|e| format!("{e}"))?;
        if buf.is_empty() {
            return Err(format!("пустой ответ ({ct})"));
        }
        Ok(buf)
    };

    if let Some(agent) = system_agent(false) {
        match read(headers(&agent)) {
            Ok(bytes) => return Ok(bytes),
            Err(e) => {
                // Не ошибка УЦ (403/404 и т.п.) — понижаем зум выше, не клиент.
                if !is_tls_error(&e) {
                    return Err(e);
                }
                if let Some(agent) = system_agent(true) {
                    return read(headers(&agent));
                }
                return Err(e);
            }
        }
    }
    read(headers(&ureq::AgentBuilder::new().build()))
}

fn download(
    url: &str,
    timeout_secs: u64,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new().build();
    fetch_with_agent(
        &agent,
        url,
        timeout_secs,
        referer,
        user_agent.unwrap_or(USER_AGENT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_hashable() {
        let mut set = std::collections::HashSet::new();
        let k = TileKey { src: 1, z: 10, x: 20, y: 30 };
        assert!(set.insert(k));
        assert!(!set.insert(k));
    }
}
