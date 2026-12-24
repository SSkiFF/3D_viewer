//! Keygen — отдельное приложение для генерации лицензионных ключей.
//! Содержит приватный ключ Ed25519, парный публичному ключу основного приложения.

use base64::Engine as _;
use eframe::egui;
use egui::{Color32, RichText};

/// Приватный ключ Ed25519 (32 байта, Base64).
const PRIVATE_KEY_B64: &str = "bZ6cREtFm4INoQ/jcRQRm4Be7dSHC3ba2N9yAQRNIlM=";

const FUN_LINES: [&str; 12] = [
    "Ключи наготове — раздавай с улыбкой! 🔑",
    "Лицензия — это забота о пользователе 💚",
    "Пусть у всех будет отличный день! ☀️",
    "Один клик — и ключ готов ✨",
    "Сегодня отличный день для новых лицензий 🚀",
    "Ключики звенят, пользователи довольны 🎉",
    "Генерируем хорошее настроение вместе 😄",
    "Ты молодец, даже если просто открыл Keygen 👏",
    "Больше ключей, хороших и разных! 🔑",
    "Сделаем мир чуть более лицензионным 🌍",
    "Пусть оплата придёт, а ключ — вовремя 💌",
    "Кофе, ключ и хорошее настроение ☕",
];

const BG: Color32 = Color32::from_rgb(24, 20, 40);
const CARD: Color32 = Color32::from_rgb(38, 32, 60);
const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);
const GREEN: Color32 = Color32::from_rgb(90, 220, 140);
const PINK: Color32 = Color32::from_rgb(255, 130, 190);

pub struct KeygenApp {
    hwid: String,
    expires: i64,
    perpetual: bool,
    manual: String,
    key: String,
    error: Option<String>,
    toast: Option<String>,
    fun: &'static str,
    celebrate_until: f32,
    styled: bool,
}

impl KeygenApp {
    pub fn new() -> Self {
        Self {
            hwid: String::new(),
            expires: 0,
            perpetual: false,
            manual: String::new(),
            key: String::new(),
            error: None,
            toast: None,
            fun: FUN_LINES[fastrand::usize(..FUN_LINES.len())],
            celebrate_until: 0.0,
            styled: false,
        }
    }

    fn spin_fun(&mut self) {
        let mut next = self.fun;
        while next == self.fun && FUN_LINES.len() > 1 {
            next = FUN_LINES[fastrand::usize(..FUN_LINES.len())];
        }
        self.fun = next;
    }

    fn generate(&mut self, now: f32) {
        if !self.perpetual && self.expires <= 0 {
            self.error = Some("Выбери дату окончания или «Бессрочно»".into());
            return;
        }
        match make_key(&self.hwid, if self.perpetual { 0 } else { self.expires }) {
            Ok(key) => {
                self.key = key;
                self.error = None;
                self.toast = Some("Готово! Ключ ждёт копирования ✨".into());
                self.celebrate_until = now + 2.5;
                self.spin_fun();
            }
            Err(e) => self.error = Some(e),
        }
    }
}

impl eframe::App for KeygenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.styled {
            setup_style(ctx);
            self.styled = true;
        }
        let now = ctx.input(|i| i.time) as f32;
        let mut do_paste = false;
        let mut do_copy = false;
        let mut do_generate = false;

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🔑").size(34.0));
                    ui.label(
                        RichText::new("KEYGEN")
                            .size(34.0)
                            .strong()
                            .color(rainbow(now, 0.0)),
                    );
                    if ui
                        .add(egui::Button::new(RichText::new("🎲").size(20.0)).frame(false))
                        .on_hover_text("Другая фраза")
                        .clicked()
                    {
                        self.spin_fun();
                    }
                });
                ui.label(RichText::new(self.fun).italics().color(PINK).size(16.0));
                ui.add_space(12.0);

                card(ui, CARD, |ui| {
                    ui.label(RichText::new("1. ID пользователя").strong().size(18.0).color(ACCENT));
                    ui.label(RichText::new("Hardware ID из окна лицензии").small().weak());
                    ui.add_space(6.0);
                    ui.add_sized(
                        [ui.available_width(), 38.0],
                        egui::TextEdit::singleline(&mut self.hwid)
                            .hint_text("XXXX-XXXX-XXXX-XXXX")
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_sized([220.0, 38.0], egui::Button::new("📋 Вставить из буфера"))
                        .clicked()
                    {
                        do_paste = true;
                    }
                });
                ui.add_space(10.0);

                card(ui, CARD, |ui| {
                    ui.label(
                        RichText::new("2. Дата окончания")
                            .strong()
                            .size(18.0)
                            .color(ACCENT),
                    );
                    ui.add_space(6.0);
                    let now_ts = now_unix();
                    ui.horizontal_wrapped(|ui| {
                        let quick = |ui: &mut egui::Ui, label: &str, days: i64, me: &mut Self| {
                            if ui.add_sized([100.0, 36.0], egui::Button::new(label)).clicked() {
                                me.expires = now_ts + days * 86_400;
                                me.perpetual = false;
                                me.manual = format_date(me.expires);
                            }
                        };
                        quick(ui, "🗓 +30", 30, self);
                        quick(ui, "🗓 +90", 90, self);
                        quick(ui, "🗓 +1 год", 365, self);
                        if ui.add_sized([110.0, 36.0], egui::Button::new("♾ Бессрочно")).clicked() {
                            self.perpetual = true;
                            self.expires = 0;
                            self.manual.clear();
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Вручную:");
                        if ui
                            .add_sized(
                                [150.0, 36.0],
                                egui::TextEdit::singleline(&mut self.manual).hint_text("31.12.2026"),
                            )
                            .changed()
                        {
                            if let Some(ts) = parse_manual(&self.manual) {
                                self.expires = ts;
                                self.perpetual = false;
                            }
                        }
                        let shown = if self.perpetual {
                            "Бессрочно".to_string()
                        } else if self.expires > 0 {
                            format_date(self.expires)
                        } else {
                            "—".to_string()
                        };
                        ui.label(RichText::new(shown).strong().color(GREEN));
                    });
                });
                ui.add_space(10.0);

                if ui
                    .add_sized(
                        [ui.available_width(), 50.0],
                        egui::Button::new(
                            RichText::new("🚀 Сгенерировать ключ")
                                .strong()
                                .size(20.0)
                                .color(Color32::BLACK),
                        )
                        .fill(GREEN),
                    )
                    .clicked()
                {
                    do_generate = true;
                }

                if let Some(err) = &self.error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("⚠ {err}")).color(Color32::from_rgb(255, 120, 120)));
                }
                if let Some(t) = &self.toast {
                    ui.add_space(4.0);
                    ui.label(RichText::new(t).color(GREEN));
                }
                ui.add_space(10.0);

                card(ui, CARD, |ui| {
                    ui.label(RichText::new("3. Готовый ключ").strong().size(18.0).color(ACCENT));
                    ui.add_space(6.0);
                    ui.add_sized(
                        [ui.available_width(), 110.0],
                        egui::TextEdit::multiline(&mut self.key.clone())
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(
                            !self.key.is_empty(),
                            egui::Button::new(
                                RichText::new("📋 Скопировать ключ").strong().size(20.0),
                            )
                            .min_size(egui::vec2(240.0, 48.0))
                            .fill(if self.key.is_empty() { CARD } else { PINK }),
                        )
                        .clicked()
                    {
                        do_copy = true;
                    }
                });

                if now < self.celebrate_until {
                    let bounce = ((now * 10.0).sin().abs()) * 12.0;
                    ui.add_space(8.0);
                    ui.label(RichText::new("🎉").size(24.0 + bounce));
                }
                ui.add_space(12.0);
                ui.label(
                    RichText::new("Ключ подписан Ed25519 и привязан к Hardware ID.")
                        .small()
                        .weak(),
                );
            });
        });

        if do_paste {
            if let Some(text) = paste_clipboard() {
                self.hwid = text.trim().to_string();
            } else {
                self.error = Some("Буфер обмена недоступен — вставь ID вручную".into());
            }
        }
        if do_generate {
            self.generate(now);
        }
        if do_copy && !self.key.is_empty() {
            copy_text(ctx, &self.key);
            self.toast = Some("Ключ скопирован — можно отправлять 💌".into());
            self.celebrate_until = now + 1.5;
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }
}

fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(58, 48, 88);
    visuals.widgets.active.bg_fill = Color32::from_rgb(70, 60, 110);
    visuals.selection.bg_fill = ACCENT;
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(16.0),
        );
        s.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(16.0),
        );
    });
}

fn card<R>(ui: &mut egui::Ui, fill: Color32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(fill)
        .rounding(egui::Rounding::same(12.0))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, add)
        .inner
}

fn rainbow(t: f32, phase: f32) -> Color32 {
    let f = |p: f32| ((t * 2.0 + p).sin() * 0.5 + 0.5) * 255.0;
    Color32::from_rgb(
        f(phase) as u8,
        f(phase + 2.1) as u8,
        f(phase + 4.2) as u8,
    )
}

// ---------------------------------------------------------------------------
// Генерация ключа
// ---------------------------------------------------------------------------
fn normalize_id(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn format_date(ts: i64) -> String {
    if ts <= 0 {
        return "Бессрочно".to_string();
    }
    let (y, m, d) = civil_from_days(ts / 86_400);
    format!("{:02}.{:02}.{:04}", d, m, y)
}

fn parse_manual(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.trim().split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let d: u32 = parts[0].trim().parse().ok()?;
    let m: u32 = parts[1].trim().parse().ok()?;
    let y: i64 = parts[2].trim().parse().ok()?;
    if !(1..=31).contains(&d) || !(1..=12).contains(&m) || !(1970..=2200).contains(&y) {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + 86_399)
}

fn make_key(hwid: &str, expires: i64) -> Result<String, String> {
    use ed25519_dalek::{Signer, SigningKey};

    let id = normalize_id(hwid);
    if id.len() != 16 {
        return Err("Hardware ID должен содержать 16 символов".into());
    }
    let seed = base64::engine::general_purpose::STANDARD
        .decode(PRIVATE_KEY_B64)
        .map_err(|_| "Приватный ключ повреждён")?;
    let seed: [u8; 32] = seed
        .as_slice()
        .try_into()
        .map_err(|_| "Приватный ключ неверной длины")?;
    let signing = SigningKey::from_bytes(&seed);

    let mut payload = Vec::with_capacity(28);
    payload.extend_from_slice(b"V3D1");
    payload.extend_from_slice(id.as_bytes());
    payload.extend_from_slice(&expires.to_le_bytes());
    let sig = signing.sign(&payload);

    let mut raw = payload;
    raw.extend_from_slice(&sig.to_bytes());
    Ok(base64::engine::general_purpose::STANDARD.encode(raw))
}

// ---------------------------------------------------------------------------
// Буфер обмена
// ---------------------------------------------------------------------------
#[cfg(not(target_os = "android"))]
fn paste_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok())
}

#[cfg(target_os = "android")]
fn paste_clipboard() -> Option<String> {
    android_clip::read()
}

#[cfg(target_os = "android")]
fn copy_text(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_string());
    android_clip::write(text);
}

#[cfg(not(target_os = "android"))]
fn copy_text(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_string());
}

#[cfg(target_os = "android")]
mod android_clip {
    use jni::objects::{JObject, JString, JValue};
    use jni::JavaVM;
    use std::sync::OnceLock;

    static PTRS: OnceLock<(usize, usize)> = OnceLock::new();

    pub fn store(app: &winit::platform::android::activity::AndroidApp) {
        let _ = PTRS.set((app.vm_as_ptr() as usize, app.activity_as_ptr() as usize));
    }

    fn had_exception(env: &mut jni::JNIEnv) -> bool {
        let has = env.exception_check().unwrap_or(false);
        if has {
            let _ = env.exception_clear();
        }
        has
    }

    fn with_env<F: FnOnce(&mut jni::JNIEnv, &JObject)>(f: F) {
        let Some(&(vm_ptr, activity_ptr)) = PTRS.get() else {
            return;
        };
        let vm = match unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) } {
            Ok(v) => v,
            Err(_) => return,
        };
        let mut env = match vm.attach_current_thread() {
            Ok(e) => e,
            Err(_) => return,
        };
        let activity = unsafe { JObject::from_raw(activity_ptr as jni::sys::jobject) };
        f(&mut env, &activity);
        let _ = env.exception_clear();
    }

    fn manager<'a>(env: &mut jni::JNIEnv<'a>, activity: &JObject) -> Option<JObject<'a>> {
        let name = env.new_string("clipboard").ok()?;
        let svc = env
            .call_method(
                activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::from(&name)],
            )
            .ok()?;
        svc.l().ok()
    }

    pub fn read() -> Option<String> {
        let mut out = None;
        with_env(|env, activity| {
            if had_exception(env) {
                return;
            }
            let Some(cm) = manager(env, activity) else { return; };
            let Ok(clip) = env.call_method(&cm, "getPrimaryClip", "()Landroid/content/ClipData;", &[]) else {
                let _ = env.exception_clear();
                return;
            };
            if had_exception(env) {
                return;
            }
            let Ok(clip) = clip.l() else { return; };
            let Ok(count) = env.call_method(&clip, "getItemCount", "()I", &[]) else { return; };
            let Ok(count) = count.i() else { return; };
            if count <= 0 {
                return;
            }
            let Ok(item) = env.call_method(
                &clip,
                "getItemAt",
                "(I)Landroid/content/ClipData$Item;",
                &[JValue::from(0i32)],
            ) else { return; };
            let Ok(item) = item.l() else { return; };
            let Ok(text) = env.call_method(&item, "getText", "()Ljava/lang/CharSequence;", &[]) else { return; };
            if had_exception(env) {
                return;
            }
            let Ok(text) = text.l() else { return; };
            let Ok(text) = env.call_method(&text, "toString", "()Ljava/lang/String;", &[]) else { return; };
            let Ok(text) = text.l() else { return; };
            let text = JString::from(text);
            let value = match env.get_string(&text) {
                Ok(s) => Some(s.to_string_lossy().into_owned()),
                Err(_) => None,
            };
            if let Some(v) = value {
                out = Some(v);
            }
        });
        out
    }

    pub fn write(text: &str) {
        with_env(|env, activity| {
            if had_exception(env) {
                return;
            }
            let Some(cm) = manager(env, activity) else { return; };
            let Ok(label) = env.new_string("keygen") else { return; };
            let Ok(value) = env.new_string(text) else { return; };
            let Ok(clip) = env.call_static_method(
                "android/content/ClipData",
                "newPlainText",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                &[JValue::from(&label), JValue::from(&value)],
            ) else {
                let _ = env.exception_clear();
                return;
            };
            let Ok(clip) = clip.l() else { return; };
            let _ = env.call_method(
                &cm,
                "setPrimaryClip",
                "(Landroid/content/ClipData;)V",
                &[JValue::from(&clip)],
            );
            let _ = env.exception_clear();
        });
    }
}

// ---------------------------------------------------------------------------
// Точки входа
// ---------------------------------------------------------------------------
pub fn run_desktop() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 760.0])
            .with_min_inner_size([420.0, 560.0])
            .with_title("Keygen — генератор ключей"),
        ..Default::default()
    };
    eframe::run_native(
        "Keygen",
        options,
        Box::new(|_cc| Ok(Box::new(KeygenApp::new()))),
    )
}

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_clip::store(&app);
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |builder| {
            builder.with_android_app(app);
        })),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Keygen",
        options,
        Box::new(|_cc| Ok(Box::new(KeygenApp::new()))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, VerifyingKey};

    const PUBKEY_B64: &str = "iV+AQyMk7Hbp0BfYGN3BB0cvY1eTUZbzFw1aJohgDnA=";

    fn verify(key: &str, hwid: &str) -> Result<i64, String> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(key)
            .map_err(|_| "b64")?;
        let (payload, sig) = raw.split_at(raw.len() - 64);
        let pk = base64::engine::general_purpose::STANDARD
            .decode(PUBKEY_B64)
            .map_err(|_| "pk")?;
        let vk = VerifyingKey::from_bytes(pk.as_slice().try_into().map_err(|_| "len")?)
            .map_err(|_| "vk")?;
        vk.verify_strict(payload, &Signature::from_slice(sig).map_err(|_| "sig")?)
            .map_err(|_| "bad signature")?;
        let id = std::str::from_utf8(&payload[4..20]).map_err(|_| "id")?;
        if normalize_id(id) != normalize_id(hwid) {
            return Err("other hwid".into());
        }
        Ok(i64::from_le_bytes(payload[20..28].try_into().map_err(|_| "exp")?))
    }

    #[test]
    fn generated_key_verifies() {
        let hwid = "ABCD-1234-EF56-7890";
        let key = make_key(hwid, 0).expect("key");
        assert_eq!(verify(&key, hwid).unwrap(), 0);
        let exp = 2_000_000_000i64;
        let key2 = make_key(hwid, exp).expect("key");
        assert_eq!(verify(&key2, hwid).unwrap(), exp);
        assert!(verify(&key2, "AAAA-BBBB-CCCC-DDDD").is_err());
    }

    #[test]
    fn date_helpers_roundtrip() {
        assert_eq!(days_from_civil(2026, 12, 31), 20818);
        assert_eq!(civil_from_days(20818), (2026, 12, 31));
        assert_eq!(format_date(parse_manual("31.12.2026").unwrap()), "31.12.2026");
        assert!(parse_manual("32.13.2026").is_none());
    }

    #[test]
    fn fun_lines_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for line in FUN_LINES {
            assert!(seen.insert(line));
        }
    }
}
