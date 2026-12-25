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

/// Максимум одновременных запросов тайлов за кадр: при ручном зуме 17..19 на
/// большой площади нельзя просить тысячи тайлов — грузим окно вокруг центра.
pub const MAX_PARALLEL_REQUESTS: usize = 12;

/// Максимум тайлов, которые запрашиваются за один проход при ручном зуме.
pub const MAX_TILES_PER_PASS: usize = 144;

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

/// Скачивает тайл подложки, при 404 поднимается на зум выше (родитель).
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
                let not_found = e.contains("404") || e.contains("410") || e.contains("Not Found");
                if not_found && z > 0 {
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

fn download(
    url: &str,
    timeout_secs: u64,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut req = ureq::get(url)
        .set("User-Agent", user_agent.unwrap_or(USER_AGENT))
        .set("Accept", "image/png,image/*;q=0.8,*/*;q=0.5")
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
