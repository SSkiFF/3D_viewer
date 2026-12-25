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

/// `Referer` с активным слоем: так делает QGIS-плагин НСПД
/// (`https://nspd.gov.ru/map?active_layers=<id>`), иначе WMS может отказать.
fn nspd_referer(url: &str) -> String {
    if let Some(i) = url.find("/v3/") {
        let id: String = url[i + 4..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !id.is_empty() {
            return format!("{NSPD_REFERER}?active_layers={id}");
        }
    }
    NSPD_REFERER.to_string()
}

/// Настоящая ли это картинка. WAF и зеркала умеют отдавать 200 с HTML или
/// JSON; такой «тайл» раньше писался в кэш, считался загруженным и давал
/// пустые квадраты вместо карты.
pub fn is_image(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF])                       // JPEG
        || b.starts_with(&[0x89, b'P', b'N', b'G'])           // PNG
        || (b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP")
        || b.starts_with(b"GIF8")
        || b.starts_with(b"BM")
}

/// Глубже этого уровня не опускаемся при заполнении «дыр» подложки.
const MIN_FILL_ZOOM: u8 = 9;

/// Максимум одновременных запросов тайлов за кадр.
pub const MAX_PARALLEL_REQUESTS: usize = 6;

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
                if is_image(&bytes) {
                    let _ = tx.send(TileReply { key, bytes: Ok(bytes), data_z: key.z, url });
                    ctx.request_repaint();
                    return;
                }
                cache::remove_tile(source_dir, key.z, key.x, key.y);
            }
            let result = download(&url, timeout_secs, referer.as_deref(), None)
                .and_then(|b| if is_image(&b) { Ok(b) } else { Err(format!("не картинка ({} байт)", b.len())) });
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
            if is_image(&bytes) {
                return (Ok(bytes), z, url);
            }
            // В кэше лежал HTML/JSON вместо тайла — выбрасываем и качаем заново.
            cache::remove_tile(src.dir(), z, x, y);
        }
        let res = download(&url, 20, src.referer(), src.user_agent()).and_then(|b| {
            if is_image(&b) {
                Ok(b)
            } else {
                let head: String = String::from_utf8_lossy(&b[..b.len().min(80)])
                    .replace(['\n', '\r'], " ");
                Err(format!("не картинка ({} байт): {head}", b.len()))
            }
        });
        match res {
            Ok(bytes) => {
                cache::write_tile(src.dir(), z, x, y, &bytes);
                return (Ok(bytes), z, url);
            }
            Err(e) => {
                // Не только 404: серверы подложек режут частые запросы (403/429)
                // и отдают мусор. В любом случае берём тайл уровнем выше и
                // растягиваем его на эту ячейку — иначе подложка «в островках».
                if z > MIN_FILL_ZOOM {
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
/// Порядок попыток: запомненный рабочий вариант → встроенный шаблон → запасные
/// форматы портала → имена слоёв из GetCapabilities. НСПД в `LAYERS` не всегда
/// принимает числовой id: при ошибке WMS (`ServiceException`, HTTP 500) имя
/// слоя подбирается автоматически по возможностям сервера.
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

    let try_url = |url: &str| -> Result<Vec<u8>, String> {
        match download_nspd(url) {
            Ok(bytes) if crate::map_tiles::is_png(&bytes) => Ok(bytes),
            Ok(bytes) => Err(format!(
                "не PNG ({} байт): {}",
                bytes.len(),
                brief_xml_error(&String::from_utf8_lossy(&bytes))
            )),
            Err(e) => Err(e),
        }
    };

    loop {
        if let Some(bytes) = cache::read_tile(dir, z, x, y) {
            if crate::map_tiles::is_png(&bytes) {
                let url = crate::map_tiles::nspd_tile_url_tpl(template, layer_id, z, x, y);
                return (Ok(bytes), z, url);
            }
            // Битый кэш (HTML/XML вместо PNG) — удаляем и качаем заново.
            cache::remove_tile(dir, z, x, y);
        }

        let base = crate::map_tiles::nspd_tile_url_tpl(template, layer_id, z, x, y);
        let mut urls: Vec<String> = Vec::new();
        if let Some(name) = nspd_working_layer(layer_id) {
            urls.push(with_layers(&base, &name));
        }
        urls.push(base.clone());
        for u in crate::map_tiles::nspd_candidates(template, layer_id, z, x, y) {
            if !urls.iter().any(|v| *v == u) {
                urls.push(u);
            }
        }

        for url in &urls {
            last_url = url.clone();
            match try_url(url) {
                Ok(bytes) => {
                    cache::write_tile(dir, z, x, y, &bytes);
                    return (Ok(bytes), z, url.clone());
                }
                Err(e) => last_err = e,
            }
        }

        // Сервер понял запрос, но отверг параметры: подбираем имя слоя.
        if is_wms_param_error(&last_err) {
            for name in nspd_capability_layers(template, layer_id) {
                let url = with_layers(&urls[0], &name);
                last_url = url.clone();
                match try_url(&url) {
                    Ok(bytes) => {
                        cache::write_tile(dir, z, x, y, &bytes);
                        remember_nspd_layer(layer_id, &name);
                        return (Ok(bytes), z, url);
                    }
                    Err(e) => last_err = format!("{e} · LAYERS={name}"),
                }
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

/// Кэш имён слоёв из GetCapabilities по id слоя.
static NSPD_CAPS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<u32, Vec<String>>>,
> = std::sync::OnceLock::new();

/// Подобранное рабочее имя слоя: следующие тайлы запрашиваются сразу с ним.
static NSPD_WORKING: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<u32, String>>,
> = std::sync::OnceLock::new();

fn nspd_working_layer(layer_id: u32) -> Option<String> {
    let m = NSPD_WORKING.get_or_init(Default::default).lock().ok()?;
    m.get(&layer_id).cloned()
}

fn remember_nspd_layer(layer_id: u32, name: &str) {
    if let Ok(mut m) = NSPD_WORKING.get_or_init(Default::default).lock() {
        m.insert(layer_id, name.to_string());
    }
}

/// Имена слоёв из `GetCapabilities` (кэшируются на процесс).
fn nspd_capability_layers(template: &str, layer_id: u32) -> Vec<String> {
    let cache = NSPD_CAPS.get_or_init(Default::default);
    if let Ok(m) = cache.lock() {
        if let Some(v) = m.get(&layer_id) {
            return v.clone();
        }
    }
    let base = template.split('?').next().unwrap_or(template).trim();
    let base = base
        .replace("{layer_id}", &layer_id.to_string())
        .replace("{layer}", &layer_id.to_string());
    let url = format!("{base}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetCapabilities");
    let mut names: Vec<String> = Vec::new();
    if let Ok(bytes) = download_nspd(&url) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        // Служебное <Name>WMS</Name> стоит в блоке <Service>: разбираем только
        // список слоёв из <Capability>.
        let caps = text.find("<Capability").map(|i| &text[i..]).unwrap_or(&text);
        let mut rest = caps;
        while let Some(i) = rest.find("<Name>") {
            rest = &rest[i + 6..];
            let Some(j) = rest.find("</Name>") else { break };
            let n = rest[..j].trim().to_string();
            if !n.is_empty() && !n.eq_ignore_ascii_case("wms") && !names.iter().any(|x| *x == n) {
                names.push(n);
            }
            rest = &rest[j + 7..];
            if names.len() >= 24 {
                break;
            }
        }
    }
    if let Ok(mut m) = cache.lock() {
        m.insert(layer_id, names.clone());
    }
    names
}

/// Ошибка, из-за которой виноваты параметры запроса (а не сеть и не зум).
fn is_wms_param_error(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("serviceexception")
        || e.contains("http 500")
        || e.contains("invalid")
        || e.contains("layer")
        || e.contains("srs")
}

/// Подменяет значение параметра `LAYERS` в готовом URL.
fn with_layers(url: &str, name: &str) -> String {
    for key in ["LAYERS=", "layers="] {
        if let Some(i) = url.find(key) {
            let start = i + key.len();
            let end = url[start..]
                .find('&')
                .map(|j| start + j)
                .unwrap_or(url.len());
            return format!("{}{}{}", &url[..start], name, &url[end..]);
        }
    }
    url.to_string()
}

/// Короткое читаемое сообщение из WMS-ответа об ошибке.
///
/// `ServiceException` из НСПД приходит как XML; вытаскиваем код, локатор и
/// текст, иначе показываем начало тела — легче понять, что просит сервер.
fn brief_xml_error(body: &str) -> String {
    let b = body.replace(['\n', '\r'], " ");
    let mut out = String::new();
    for (attr, q) in [("code=\"", '"'), ("locator=\"", '"')] {
        if let Some(i) = b.find(attr) {
            let rest = &b[i + attr.len()..];
            if let Some(j) = rest.find(q) {
                out.push_str(rest[..j].trim());
                out.push(' ');
            }
        }
    }
    if let Some(i) = b.find("ServiceException") {
        let after = &b[i..];
        if let Some(gt) = after.find('>') {
            let rest = &after[gt + 1..];
            if let Some(lt) = rest.find('<') {
                let msg = rest[..lt].trim();
                if !msg.is_empty() {
                    out.push_str(msg);
                }
            }
        }
    }
    let out = out.trim();
    let out = if out.is_empty() {
        b.chars().take(240).collect::<String>()
    } else {
        out.to_string()
    };
    out.chars().take(300).collect()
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
            .set("Referer", &nspd_referer(url))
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
                let _ = resp.into_reader().take(8192).read_to_string(&mut body);
                return Err(format!("HTTP {code} ({ct}): {}", brief_xml_error(&body)));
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

/// Ошибка про сертификат (а не про сеть и не про HTTP-код).
fn is_cert_error(e: &str) -> bool {
    let e = e.to_ascii_lowercase();
    e.contains("certificate")
        || e.contains("unknownissuer")
        || e.contains("tls")
        || e.contains("ssl")
}

/// Ошибка «сервер ответил кодом» — второй раз с другим TLS смысла нет.
fn is_status_error(e: &str) -> bool {
    e.starts_with("HTTP ") || e.contains("status code")
}

/// Загрузка тайла подложки.
///
/// Сначала — системное хранилище сертификатов Windows: корпоративный прокси,
/// антивирусный MITM и корни НУЦ Минцифры есть только там, а bundled
/// `webpki-roots` их не знает (иначе Google/OSM падают с `UnknownIssuer`).
/// Затем обычный агент, и в крайнем случае — без строгой проверки цепочки.
fn download(
    url: &str,
    timeout_secs: u64,
    referer: Option<&str>,
    user_agent: Option<&str>,
) -> Result<Vec<u8>, String> {
    let ua = user_agent.unwrap_or(USER_AGENT);
    let mut first_err: Option<String> = None;

    if let Some(agent) = system_agent(false) {
        match fetch_with_agent(&agent, url, timeout_secs, referer, ua) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if is_status_error(&e) => return Err(e),
            Err(e) => first_err = Some(e),
        }
    }

    let plain = ureq::AgentBuilder::new().build();
    match fetch_with_agent(&plain, url, timeout_secs, referer, ua) {
        Ok(bytes) => Ok(bytes),
        Err(e) => {
            if is_status_error(&e) {
                return Err(e);
            }
            if is_cert_error(&e) {
                if let Some(agent) = system_agent(true) {
                    if let Ok(bytes) = fetch_with_agent(&agent, url, timeout_secs, referer, ua) {
                        return Ok(bytes);
                    }
                }
            }
            Err(first_err.unwrap_or(e))
        }
    }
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
