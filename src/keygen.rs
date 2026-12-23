//! Keygen — генератор лицензионных ключей (ветка `keygen`).
//! Содержит приватный ключ Ed25519, парный публичному ключу из ветки `main`.

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};

/// Приватный ключ Ed25519 (32 байта, Base64). Парный публичному в `main`.
const PRIVATE_KEY_B64: &str = "bZ6cREtFm4INoQ/jcRQRm4Be7dSHC3ba2N9yAQRNIlM=";

#[derive(Clone, Default)]
struct KeygenState {
    hwid: String,
    expires: i64,
    perpetual: bool,
    manual: String,
    key: String,
    error: Option<String>,
}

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
    let id = normalize_id(hwid);
    if id.len() != 16 {
        return Err("Hardware ID должен содержать 16 символов (XXXX-XXXX-XXXX-XXXX)".into());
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

#[cfg(not(target_os = "android"))]
fn paste_clipboard() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok())
}

#[cfg(target_os = "android")]
fn paste_clipboard() -> Option<String> {
    crate::android_native::read_clipboard()
}

pub fn ui(ctx: &egui::Context) {
    if ctx.screen_rect().width() < 700.0 {
        ctx.set_zoom_factor(1.1);
    }
    let id = egui::Id::new("keygen_state");
    let mut st: KeygenState = ctx.data(|d| d.get_temp(id).unwrap_or_default());
    let mut do_copy = false;
    let mut do_paste = false;

    egui::CentralPanel::default().show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(8.0);
            ui.heading("🔑 Keygen — генератор ключей");
            ui.label(
                egui::RichText::new("Выдаёт ключ активации для конкретного Hardware ID.")
                    .weak(),
            );
            ui.add_space(12.0);

            ui.group(|ui| {
                ui.label(egui::RichText::new("1. ID пользователя (Hardware ID)").strong().size(18.0));
                ui.add_space(4.0);
                ui.add_sized(
                    [ui.available_width().min(620.0), 36.0],
                    egui::TextEdit::singleline(&mut st.hwid)
                        .hint_text("XXXX-XXXX-XXXX-XXXX")
                        .font(egui::TextStyle::Monospace),
                );
                ui.add_space(4.0);
                if ui
                    .add_sized([220.0, 36.0], egui::Button::new("📋 Вставить из буфера"))
                    .clicked()
                {
                    do_paste = true;
                }
            });
            ui.add_space(10.0);

            ui.group(|ui| {
                ui.label(egui::RichText::new("2. Дата окончания действия").strong().size(18.0));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let now = now_unix();
                    if ui.add_sized([110.0, 34.0], egui::Button::new("+30 дней")).clicked() {
                        st.expires = now + 30 * 86_400;
                        st.perpetual = false;
                        st.manual = format_date(st.expires);
                    }
                    if ui.add_sized([110.0, 34.0], egui::Button::new("+90 дней")).clicked() {
                        st.expires = now + 90 * 86_400;
                        st.perpetual = false;
                        st.manual = format_date(st.expires);
                    }
                    if ui.add_sized([110.0, 34.0], egui::Button::new("+1 год")).clicked() {
                        st.expires = now + 365 * 86_400;
                        st.perpetual = false;
                        st.manual = format_date(st.expires);
                    }
                    if ui.add_sized([120.0, 34.0], egui::Button::new("Бессрочно")).clicked() {
                        st.perpetual = true;
                        st.expires = 0;
                        st.manual = String::new();
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Вручную ДД.ММ.ГГГГ:");
                    if ui
                        .add_sized(
                            [150.0, 34.0],
                            egui::TextEdit::singleline(&mut st.manual).hint_text("31.12.2026"),
                        )
                        .changed()
                    {
                        if let Some(ts) = parse_manual(&st.manual) {
                            st.expires = ts;
                            st.perpetual = false;
                        }
                    }
                });
                ui.add_space(4.0);
                let label = if st.perpetual {
                    "Срок: Бессрочно".to_string()
                } else if st.expires > 0 {
                    format!("Срок: {}", format_date(st.expires))
                } else {
                    "Срок не выбран".to_string()
                };
                ui.label(egui::RichText::new(label).strong());
            });
            ui.add_space(10.0);

            if ui
                .add_sized(
                    [ui.available_width().min(620.0), 46.0],
                    egui::Button::new(egui::RichText::new("⚙ Сгенерировать ключ").strong().size(20.0)),
                )
                .clicked()
            {
                if !st.perpetual && st.expires <= 0 {
                    st.error = Some("Выберите дату окончания или «Бессрочно»".into());
                } else {
                    match make_key(&st.hwid, if st.perpetual { 0 } else { st.expires }) {
                        Ok(k) => {
                            st.key = k;
                            st.error = None;
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
            }
            if let Some(err) = &st.error {
                ui.colored_label(egui::Color32::from_rgb(255, 90, 90), err);
            }
            ui.add_space(10.0);

            ui.group(|ui| {
                ui.label(egui::RichText::new("3. Готовый ключ").strong().size(18.0));
                ui.add_space(4.0);
                ui.add_sized(
                    [ui.available_width().min(620.0), 110.0],
                    egui::TextEdit::multiline(&mut st.key.clone())
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace),
                );
                ui.add_space(6.0);
                if ui
                    .add_enabled(
                        !st.key.is_empty(),
                        egui::Button::new(
                            egui::RichText::new("📋 Скопировать ключ").strong().size(20.0),
                        )
                        .min_size(egui::vec2(240.0, 46.0)),
                    )
                    .clicked()
                {
                    do_copy = true;
                }
            });
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new("Ключ привязан к Hardware ID и проверяется подписью Ed25519.")
                    .weak()
                    .small(),
            );
        });
    });

    if do_paste {
        if let Some(text) = paste_clipboard() {
            st.hwid = text.trim().to_string();
        } else {
            st.error = Some("Буфер обмена недоступен — вставьте ID вручную".into());
        }
    }
    if do_copy && !st.key.is_empty() {
        ctx.copy_text(st.key.clone());
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_key_verifies_with_public_key() {
        let hwid = "ABCD-1234-EF56-7890";
        let key = make_key(hwid, 0).expect("key");
        assert_eq!(crate::license::verify_key(&key, hwid).unwrap(), 0);
        let exp = 2_000_000_000i64;
        let key2 = make_key(hwid, exp).expect("key");
        assert_eq!(crate::license::verify_key(&key2, hwid).unwrap(), exp);
        assert!(crate::license::verify_key(&key2, "AAAA-BBBB-CCCC-DDDD").is_err());
    }

    #[test]
    fn date_helpers_roundtrip() {
        assert_eq!(days_from_civil(2026, 12, 31), 20818);
        assert_eq!(civil_from_days(20818), (2026, 12, 31));
        assert_eq!(format_date(parse_manual("31.12.2026").unwrap()), "31.12.2026");
        assert!(parse_manual("32.13.2026").is_none());
    }
}
