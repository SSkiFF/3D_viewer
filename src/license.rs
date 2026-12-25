//! Лицензирование: пробный период 120 дней и активация ключом Ed25519.
//! Все ограничения действуют только на Windows (ПК). На Android (и при
//! отладочной сборке под Linux) приложение работает без ограничений.

use base64::Engine as _;

pub const CONTACTS: &str = "33art33@gmail.com или Telegram: @artsskiff";
/// Срок пробного периода в днях.
pub const TRIAL_DAYS: i64 = 120;
/// Напоминание о лицензии показывается каждый N-й запуск.
pub const REMIND_EVERY_LAUNCHES: i64 = 10;

const PUBKEY_B64: &str = "iV+AQyMk7Hbp0BfYGN3BB0cvY1eTUZbzFw1aJohgDnA=";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Действующая лицензия (ключ) либо платформа без ограничений.
    Licensed,
    /// Пробный период: полная работа, напоминание раз в N запусков.
    Trial,
    /// Пробный период истёк (120 дней) или обнаружен откат часов.
    Expired,
}

impl Phase {
    pub fn restricted(self) -> bool {
        self == Phase::Expired
    }
}

/// 120 коротких пожеланий, которые показываются в окне лицензии.
pub const PHRASES: [&str; 120] = [
    "Отличного дня и лёгких задач!",
    "Пусть день будет добрым и продуктивным!",
    "Хорошего настроения на весь день!",
    "Пусть всё задуманное сегодня получится!",
    "Ясной головы и верных решений!",
    "Удачного дня и приятных новостей!",
    "Пусть работа спорится, а время летит незаметно!",
    "Спокойного дня и хорошей погоды за окном!",
    "Пусть каждый час приносит радость!",
    "Бодрости духа и тепла в душе!",
    "Пусть сегодня всё идёт по плану!",
    "Лёгких дорог и добрых встреч!",
    "Пусть улыбка не сходит с лица!",
    "Мира, уюта и отличного настроения!",
    "Пусть день подарит приятные сюрпризы!",
    "Успехов в делах и радости в мелочах!",
    "Пусть силы находятся на всё важное!",
    "Светлого дня и спокойных мыслей!",
    "Пусть удача будет на вашей стороне!",
    "Хорошего отдыха после рабочего дня!",
    "Пусть всё складывается как надо!",
    "Тёплого солнца и добрых людей рядом!",
    "Пусть настроение будет на высоте!",
    "Лёгкого старта и приятного финиша дня!",
    "Пусть каждый день приносит что-то хорошее!",
    "Здоровья, сил и вдохновения!",
    "Пусть работа приносит удовольствие!",
    "Уютного вечера и крепкого сна!",
    "Пусть планы сбываются легко!",
    "Отличного настроения и верных друзей!",
    "Пусть день будет наполнен смыслом!",
    "Спокойствия и уверенности в завтрашнем дне!",
    "Пусть всё получается с первого раза!",
    "Радости от любимого дела!",
    "Пусть рядом будут только хорошие люди!",
    "Доброго утра и прекрасного дня!",
    "Пусть сердце будет спокойно!",
    "Успеха в начинаниях и тепла в доме!",
    "Пусть каждый шаг будет уверенным!",
    "Хорошей недели и лёгких решений!",
    "Пусть время работает на вас!",
    "Приятных открытий и новых идей!",
    "Пусть день пройдёт без суеты!",
    "Больше поводов для улыбки!",
    "Пусть мечты понемногу сбываются!",
    "Терпения, сил и хорошего настроения!",
    "Пусть всё будет вовремя!",
    "Радостных встреч и тёплых слов!",
    "Пусть работа радует результатом!",
    "Спокойного неба и ясных мыслей!",
    "Пусть удача не отворачивается!",
    "Хорошего самочувствия и бодрости!",
    "Пусть день принесёт хорошие вести!",
    "Лёгкости в делах и ясности в голове!",
    "Пусть всё важное случится сегодня!",
    "Добрых людей на пути!",
    "Пусть настроение будет солнечным!",
    "Уверенности и спокойствия!",
    "Пусть каждый день будет поводом для гордости!",
    "Приятной работы и достойной награды!",
    "Пусть всё ладится в руках!",
    "Хорошего дня и мягкой погоды!",
    "Пусть вдохновение не покидает!",
    "Радости в каждом моменте!",
    "Пусть всё будет по-доброму!",
    "Сил на большие дела!",
    "Пусть успех приходит вовремя!",
    "Тепла, света и уюта!",
    "Пусть день сложится наилучшим образом!",
    "Отличного настроения и попутного ветра!",
    "Пусть всё решается легко!",
    "Больше времени на важное!",
    "Пусть близкие будут здоровы!",
    "Спокойной и плодотворной работы!",
    "Пусть хорошие новости приходят чаще!",
    "Ясного ума и доброго сердца!",
    "Пусть каждый день дарит улыбку!",
    "Удачи во всех начинаниях!",
    "Пусть всё идёт своим чередом!",
    "Гармонии и внутреннего равновесия!",
    "Пусть работа будет в радость!",
    "Хорошего отдыха и вкусного чая!",
    "Пусть планы сбудутся без лишних усилий!",
    "Доброго пути и лёгкой дороги!",
    "Пусть день будет щедрым на хорошее!",
    "Успехов и признания!",
    "Пусть всё нужное приходит в срок!",
    "Мирного дня и спокойных мыслей!",
    "Пусть настроение будет отличным!",
    "Больше света и меньше забот!",
    "Пусть удача идёт рядом!",
    "Хорошей концентрации и ясных целей!",
    "Пусть каждый день будет интересным!",
    "Тёплых слов и искренних улыбок!",
    "Пусть всё получается легко и просто!",
    "Бодрости и отличного самочувствия!",
    "Пусть день принесёт удовлетворение!",
    "Спокойствия и доброжелательности вокруг!",
    "Пусть всё сложится как нельзя лучше!",
    "Отличного настроения с самого утра!",
    "Пусть работа будет спокойной!",
    "Удачи и хороших людей рядом!",
    "Пусть каждый час будет полезным!",
    "Радости от простых вещей!",
    "Пусть всё будет в радость!",
    "Хорошего дня и приятных планов!",
    "Пусть силы будут на всё задуманное!",
    "Добрых новостей и лёгких решений!",
    "Пусть день пройдёт с пользой!",
    "Успеха и хорошего настроения!",
    "Пусть всё важное получится!",
    "Света в душе и тепла рядом!",
    "Пусть каждый день будет добрым!",
    "Лёгкой работы и приятного отдыха!",
    "Пусть удача сопутствует всегда!",
    "Хорошего настроения и веры в себя!",
    "Пусть всё идёт на лад!",
    "Радостного дня и спокойного вечера!",
    "Пусть хорошее случается чаще!",
    "Отличного дня и прекрасного настроения!",
];

/// Случайная фраза, не совпадающая с предыдущей.
pub fn pick_phrase() -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static LAST: AtomicUsize = AtomicUsize::new(usize::MAX);
    let mut i = fastrand::usize(..PHRASES.len());
    let last = LAST.load(Ordering::Relaxed);
    if PHRASES.len() > 1 && i == last {
        i = (i + 1) % PHRASES.len();
    }
    LAST.store(i, Ordering::Relaxed);
    PHRASES[i].to_string()
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()
}

/// Нормализация Hardware ID: только буквы/цифры в верхнем регистре.
pub fn normalize_id(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Проверка подписи и срока действия ключа. Возвращает `expires_at`
/// (0 = бессрочно) для указанного Hardware ID.
pub fn verify_key(key: &str, hwid: &str) -> Result<i64, String> {
    use ed25519_dalek::{Signature, VerifyingKey};

    let raw = b64_decode(key).ok_or("Ключ повреждён (не Base64)")?;
    if raw.len() != 4 + 16 + 8 + 64 {
        return Err("Неверный формат ключа".into());
    }
    let (payload, sig_bytes) = raw.split_at(raw.len() - 64);
    if &payload[0..4] != b"V3D1" {
        return Err("Неверная версия ключа".into());
    }
    let id = std::str::from_utf8(&payload[4..20]).map_err(|_| "Ключ повреждён")?;
    if normalize_id(id) != normalize_id(hwid) {
        return Err("Ключ выдан для другого Hardware ID".into());
    }
    let expires = i64::from_le_bytes(payload[20..28].try_into().map_err(|_| "Ключ повреждён")?);

    let pk_bytes = b64_decode(PUBKEY_B64).ok_or("Встроенный публичный ключ повреждён")?;
    let pk_arr: [u8; 32] = pk_bytes.as_slice().try_into().map_err(|_| "Публичный ключ неверной длины")?;
    let vk = VerifyingKey::from_bytes(&pk_arr).map_err(|_| "Публичный ключ неверен")?;
    let sig = Signature::from_slice(sig_bytes).map_err(|_| "Подпись неверной длины")?;
    vk.verify_strict(payload, &sig).map_err(|_| "Подпись ключа неверна")?;
    Ok(expires)
}

// ===========================================================================
// Windows: реальная проверка триала
// ===========================================================================
#[cfg(target_os = "windows")]
pub struct LicenseState {
    pub phase: Phase,
    pub hwid: String,
    pub days_left: i64,
    pub message: String,
    pub phrase: String,
    pub key_input: String,
    pub error: Option<String>,
    pub show: bool,
    pub expires_at: i64,
    pub launches: i64,
    first_run: i64,
    last_seen: i64,
    key: String,
    rollback: bool,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::path::PathBuf;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    const APP: &str = "Viewer3D";
    const REG_SUB: &str = "Software\\Viewer3D\\SysData";
    const REG_VALUE: &str = "state";
    const STATE_SECRET: &[u8] = b"v3d-sys-state-2026-artsskiff";

    pub type State = (i64, i64, String, i64);

    pub fn now() -> i64 {
        now_unix()
    }

    fn hidden_cmd(program: &str, args: &[&str]) -> Option<std::process::Output> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new(program)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
    }

    fn machine_guid() -> String {
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Cryptography")
            .and_then(|k| k.get_value::<String, _>("MachineGuid"))
            .unwrap_or_default()
    }

    fn volume_serial() -> String {
        // vol C: → " Серийный номер тома: 1A2B-3C4D" (локаль зависит от ОС)
        let out = hidden_cmd("cmd", &["/C", "vol", "C:"]);
        if let Some(out) = out {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            for token in text.split_whitespace() {
                let t = token.trim();
                if t.len() == 9 && t.chars().filter(|c| *c == '-').count() == 1 {
                    if t.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                        return t.to_string();
                    }
                }
            }
        }
        String::new()
    }

    pub fn hardware_id() -> String {
        let mut h = Sha256::new();
        h.update(machine_guid().as_bytes());
        h.update(b"|");
        h.update(volume_serial().as_bytes());
        h.update(b"|");
        #[cfg(not(target_os = "ios"))]
        h.update(sysinfo::System::host_name().unwrap_or_default().as_bytes());
        #[cfg(target_os = "ios")]
        h.update(b"ios");
        let d = h.finalize();
        let hex: String = d.iter().take(8).map(|b| format!("{:02X}", b)).collect();
        format!("{}-{}-{}-{}", &hex[0..4], &hex[4..8], &hex[8..12], &hex[12..16])
    }

    fn xor_crypt(data: &[u8], hwid: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        let mut counter: u32 = 0;
        while out.len() < data.len() {
            let mut h = Sha256::new();
            h.update(b"V3D-state-v1");
            h.update(normalize_id(hwid).as_bytes());
            h.update(counter.to_le_bytes());
            for b in h.finalize() {
                if out.len() < data.len() {
                    out.push(b);
                }
            }
            counter = counter.wrapping_add(1);
        }
        data.iter().zip(out).map(|(a, b)| a ^ b).collect()
    }

    fn tag(data: &[u8], hwid: &str) -> [u8; 16] {
        let mut h = Sha256::new();
        h.update(STATE_SECRET);
        h.update(normalize_id(hwid).as_bytes());
        h.update(data);
        let d = h.finalize();
        let mut t = [0u8; 16];
        t.copy_from_slice(&d[..16]);
        t
    }

    fn encode_state(st: &State, hwid: &str) -> String {
        let plain = format!("{}|{}|{}|{}", st.0, st.1, st.2, st.3);
        let cipher = xor_crypt(plain.as_bytes(), hwid);
        let t = tag(&cipher, hwid);
        let mut payload = cipher;
        payload.extend_from_slice(&t);
        base64::engine::general_purpose::STANDARD.encode(payload)
    }

    fn decode_state(s: &str, hwid: &str) -> Option<State> {
        let raw = b64_decode(s)?;
        if raw.len() < 17 {
            return None;
        }
        let (cipher, t) = raw.split_at(raw.len() - 16);
        if tag(cipher, hwid) != t {
            return None;
        }
        let plain = xor_crypt(cipher, hwid);
        let text = String::from_utf8(plain).ok()?;
        let mut it = text.split('|');
        let first: i64 = it.next()?.parse().ok()?;
        let last: i64 = it.next()?.parse().ok()?;
        let key = it.next().unwrap_or("").to_string();
        let launches: i64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        Some((first, last, key, launches))
    }

    fn state_file() -> PathBuf {
        let base = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(base).join(APP).join(".sys_state")
    }

    fn read_registry() -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(REG_SUB)
            .and_then(|k| k.get_value::<String, _>(REG_VALUE))
            .ok()
    }

    fn write_registry(value: &str) {
        if let Ok((key, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(REG_SUB) {
            let _ = key.set_value(REG_VALUE, &value.to_string());
        }
    }

    fn read_file() -> Option<String> {
        std::fs::read_to_string(state_file()).ok()
    }

    fn write_file(value: &str) {
        let path = state_file();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(&path, value).is_ok() {
            let p = path.to_string_lossy().to_string();
            let _ = hidden_cmd("cmd", &["/C", "attrib", "+h", &p]);
        }
    }

    /// Читает оба хранилища, объединяет и при необходимости восстанавливает.
    pub fn load_state(hwid: &str) -> State {
        let reg = read_registry().and_then(|s| decode_state(&s, hwid));
        let file = read_file().and_then(|s| decode_state(&s, hwid));
        let mut state = match (reg, file) {
            (Some(a), Some(b)) => (
                a.0.min(b.0),
                a.1.max(b.1),
                if a.2.is_empty() { b.2 } else { a.2 },
                a.3.max(b.3),
            ),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => (now(), now(), String::new(), 0),
        };
        if state.0 <= 0 || state.0 > now() {
            state.0 = now();
        }
        save_state(hwid, &state);
        state
    }

    pub fn save_state(hwid: &str, st: &State) {
        let encoded = encode_state(st, hwid);
        write_registry(&encoded);
        write_file(&encoded);
    }
}

#[cfg(target_os = "windows")]
impl LicenseState {
    /// Состояние без проверки триала (используется веткой keygen).
    pub fn unrestricted() -> Self {
        Self {
            phase: Phase::Licensed,
            hwid: "KEYGEN".into(),
            days_left: 0,
            message: String::new(),
            phrase: String::new(),
            key_input: String::new(),
            error: None,
            show: false,
            expires_at: 0,
            launches: 0,
            first_run: 0,
            last_seen: 0,
            key: String::new(),
            rollback: false,
        }
    }

    pub fn init() -> Self {
        let hwid = imp::hardware_id();
        let mut s = Self {
            phase: Phase::Trial,
            hwid,
            days_left: TRIAL_DAYS,
            message: String::new(),
            phrase: String::new(),
            key_input: String::new(),
            error: None,
            show: false,
            expires_at: 0,
            launches: 0,
            first_run: 0,
            last_seen: 0,
            key: String::new(),
            rollback: false,
        };
        s.refresh(true);
        s.phrase = pick_phrase();
        let reminder = s.launches % REMIND_EVERY_LAUNCHES == 0 && s.phase != Phase::Licensed;
        s.show = s.phase == Phase::Expired || reminder;
        s
    }

    fn refresh(&mut self, count_launch: bool) {
        let now = imp::now();
        let (first_run, mut last_seen, key, launches) = imp::load_state(&self.hwid);
        self.first_run = first_run;
        self.key = key;
        self.launches = if count_launch { launches + 1 } else { launches };

        // Откат системных часов: текущее время меньше последнего замеченного.
        self.rollback = now + 300 < last_seen;
        if !self.rollback && last_seen < now {
            last_seen = now;
        }
        self.last_seen = last_seen;

        let mut key_expiry = None;
        if !self.key.is_empty() {
            if let Ok(exp) = verify_key(&self.key, &self.hwid) {
                if exp == 0 || (exp >= now && exp >= last_seen) {
                    key_expiry = Some(exp);
                }
            }
        }
        self.expires_at = key_expiry.unwrap_or(0);

        let days = ((now - first_run) / 86_400).max(0);
        if self.rollback {
            self.phase = Phase::Expired;
            self.days_left = 0;
            self.message = format!(
                "Обнаружен перевод системных часов назад. Срок пробного периода истёк. Получи ключ: {}",
                CONTACTS
            );
        } else if let Some(exp) = key_expiry {
            self.phase = Phase::Licensed;
            self.days_left = 0;
            self.message = if exp == 0 {
                "Лицензия активна (бессрочно).".to_string()
            } else {
                let left = ((exp - now) / 86_400).max(0);
                format!("Лицензия активна, осталось {} дн.", left)
            };
        } else if days < TRIAL_DAYS {
            self.phase = Phase::Trial;
            self.days_left = TRIAL_DAYS - days;
            self.message = format!(
                "Пробный период: осталось {} дней. Получи ключ: {}",
                self.days_left, CONTACTS
            );
        } else {
            self.phase = Phase::Expired;
            self.days_left = 0;
            self.message = format!(
                "Срок пробного периода ({} дней) истёк. Получи ключ: {}",
                TRIAL_DAYS, CONTACTS
            );
        }

        let st = (self.first_run, self.last_seen, self.key.clone(), self.launches);
        imp::save_state(&self.hwid, &st);
    }

    pub fn open(&mut self) {
        self.phrase = pick_phrase();
        self.show = true;
    }

    pub fn activate(&mut self) {
        let key = self.key_input.trim().to_string();
        if key.is_empty() {
            self.error = Some("Вставьте ключ".into());
            return;
        }
        match verify_key(&key, &self.hwid) {
            Ok(exp) => {
                let now = imp::now();
                if exp != 0 && exp < now.max(self.last_seen) {
                    self.error = Some("Срок действия ключа истёк".into());
                    return;
                }
                self.key = key;
                self.error = None;
                self.refresh(false);
                self.phrase = pick_phrase();
                self.show = self.phase != Phase::Licensed;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn is_locked(&self) -> bool {
        self.phase.restricted()
    }

    pub fn dismiss(&mut self) {
        self.show = false;
    }
}

// ===========================================================================
// Android / прочие платформы: без ограничений
// ===========================================================================
#[cfg(not(target_os = "windows"))]
pub struct LicenseState {
    pub phase: Phase,
    pub hwid: String,
    pub days_left: i64,
    pub message: String,
    pub phrase: String,
    pub key_input: String,
    pub error: Option<String>,
    pub show: bool,
    pub expires_at: i64,
    pub launches: i64,
}

#[cfg(not(target_os = "windows"))]
impl LicenseState {
    pub fn init() -> Self {
        Self {
            phase: Phase::Licensed,
            hwid: if cfg!(target_os = "android") { "ANDROID".into() } else { "PC-UNRESTRICTED".into() },
            days_left: 0,
            message: "Лицензия не требуется на этой платформе.".into(),
            phrase: pick_phrase(),
            key_input: String::new(),
            error: None,
            show: false,
            expires_at: 0,
            launches: 0,
        }
    }

    pub fn unrestricted() -> Self {
        Self::init()
    }

    pub fn open(&mut self) {
        self.phrase = pick_phrase();
        self.show = true;
    }

    pub fn activate(&mut self) {
        self.error = Some("На этой платформе активация не требуется".into());
    }

    pub fn is_locked(&self) -> bool {
        false
    }

    pub fn dismiss(&mut self) {
        self.show = false;
    }
}

// ===========================================================================
// QR-код для оплаты (встраивается, если есть assets/qr.png)
// ===========================================================================
#[cfg(has_qr)]
fn qr_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("license_qr_tex");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let image = decode_qr_png()?;
    let tex = ctx.load_texture("license_qr", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

#[cfg(has_qr)]
fn decode_qr_png() -> Option<egui::ColorImage> {
    const QR_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/qr.png"));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(QR_PNG));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &rgba,
    ))
}

// ===========================================================================
// Окно лицензии (общее для всех платформ)
// ===========================================================================
pub fn show_window(state: &mut LicenseState, ctx: &egui::Context) {
    if !state.show {
        return;
    }
    let mut open = true;
    let title = match state.phase {
        Phase::Expired => "Активация лицензии",
        _ => "Лицензия — напоминание",
    };
    egui::Window::new(title)
        .open(&mut open)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(480.0);
            ui.label(egui::RichText::new(&state.message).strong());
            if !state.phrase.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(&state.phrase)
                        .italics()
                        .color(egui::Color32::from_rgb(150, 210, 255)),
                );
            }
            ui.add_space(8.0);
            ui.label("Hardware ID:");
            ui.horizontal(|ui| {
                let mut id = state.hwid.clone();
                ui.add(egui::TextEdit::singleline(&mut id).desired_width(300.0).interactive(false));
                if ui.button("Скопировать").clicked() {
                    ctx.copy_text(state.hwid.clone());
                }
            });
            ui.add_space(8.0);
            ui.label("Ключ активации:");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.key_input)
                        .desired_width(300.0)
                        .hint_text("Вставьте ключ"),
                );
                if ui.button("Активировать").clicked() {
                    state.activate();
                }
            });
            if let Some(err) = &state.error {
                ui.colored_label(egui::Color32::from_rgb(255, 90, 90), err);
            }
            ui.add_space(6.0);
            ui.label(format!("Контакты: {}", CONTACTS));

            #[cfg(has_qr)]
            if state.phase != Phase::Licensed {
                if let Some(tex) = qr_texture(ctx) {
                    ui.add_space(8.0);
                    let size = tex.size_vec2();
                    let scale = (260.0 / size.x.max(1.0)).min(1.0);
                    ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), size * scale)));
                    ui.label(
                        egui::RichText::new("Оплати по QR, чек и ключ получи через почту").strong(),
                    );
                }
            }

            ui.add_space(8.0);
            let label = if state.phase == Phase::Expired {
                "Закрыть (режим просмотра)"
            } else {
                "Продолжить работу"
            };
            if ui.button(egui::RichText::new(label).strong()).clicked() {
                state.dismiss();
            }
        });
    if !open {
        state.dismiss();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_are_120_unique() {
        assert_eq!(PHRASES.len(), 120);
        let mut seen = std::collections::HashSet::new();
        for p in PHRASES {
            assert!(seen.insert(p), "duplicate phrase: {p}");
            assert!(!p.trim().is_empty());
        }
    }

    #[test]
    fn pick_phrase_never_repeats_consecutively() {
        let mut prev = pick_phrase();
        for _ in 0..200 {
            let next = pick_phrase();
            assert_ne!(prev, next);
            prev = next;
        }
    }

    #[cfg(has_qr)]
    #[test]
    fn qr_png_decodes() {
        let img = decode_qr_png().expect("QR PNG должен декодироваться");
        assert!(img.size[0] > 100 && img.size[1] > 100);
        assert!(img.pixels.iter().any(|p| p.r() < 128));
        assert!(img.pixels.iter().any(|p| p.r() > 200));
    }

    #[test]
    fn trial_rules() {
        assert_eq!(TRIAL_DAYS, 120);
        assert_eq!(REMIND_EVERY_LAUNCHES, 10);
        assert!(!Phase::Trial.restricted());
        assert!(!Phase::Licensed.restricted());
        assert!(Phase::Expired.restricted());
    }
}
