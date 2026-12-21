use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn build_number() -> String {
    // Нумерация сборок стартует с 001 для версии 0.2.1 (базовое смещение общей истории).
    const BASE_OFFSET: u64 = 219;
    if let Ok(v) = std::env::var("GITHUB_RUN_NUMBER") {
        if let Ok(n) = v.trim().parse::<u64>() {
            return format!("{:03}", n.saturating_sub(BASE_OFFSET).max(1));
        }
    }
    if let Ok(out) = Command::new("git").args(["rev-list", "--count", "HEAD"]).output() {
        if out.status.success() {
            if let Ok(t) = String::from_utf8(out.stdout) {
                if let Ok(n) = t.trim().parse::<u64>() {
                    return format!("{:03}", n.saturating_sub(BASE_OFFSET).max(1));
                }
            }
        }
    }
    "001".to_string()
}

fn build_date() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs / 86400;
    // Преобразование дней от 1970-01-01 в календарную дату (алгоритм Hinnant).
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:02}.{:02}.{:04}", d, m, y)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-env-changed=GITHUB_RUN_NUMBER");
    println!("cargo:rustc-env=BUILD_NUMBER={}", build_number());
    println!("cargo:rustc-env=BUILD_DATE={}", build_date());

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            let windres = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".to_string());
            let ar = std::env::var("AR").unwrap_or_else(|_| "x86_64-w64-mingw32-ar".to_string());
            res.set_windres_path(&windres);
            res.set_ar_path(&ar);
            // При кросс-сборке без MinGW cargo не сможет собрать ресурсы —
            // сообщаем понятную причину вместо «No such file or directory».
            if std::process::Command::new(&windres).arg("--version").output().is_err() {
                panic!("Для Windows GNU сборки нужен {}, установите mingw-w64 (например, gcc-mingw-w64-x86-64).", windres);
            }
        }
        let icon_path = format!("{}/icon.ico", env!("CARGO_MANIFEST_DIR"));
        let icon_bytes = std::fs::read(&icon_path).expect("icon.ico missing");
        assert!(icon_bytes.len() > 6 && icon_bytes[0] == 0 && icon_bytes[1] == 0
            && icon_bytes[2] == 1 && icon_bytes[3] == 0, "icon.ico is not a valid ICO file");
        let icon_count = u16::from_le_bytes([icon_bytes[4], icon_bytes[5]]);
        let mut have = [false; 6];
        let want = [16u8, 24, 32, 48, 64, 0]; // 0 = 256px в ICO-заголовке
        for i in 0..icon_count as usize {
            let off = 6 + i * 16;
            if off + 16 > icon_bytes.len() { continue; }
            let w = icon_bytes[off];
            if let Some(pos) = want.iter().position(|&x| x == w) { have[pos] = true; }
        }
        assert!(have.iter().all(|&v| v), "icon.ico must contain 16/24/32/48/64/256 px sizes");
        res.set_icon(&icon_path);
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductName", "3D Point Cloud Viewer by АртЁм!");
        res.set("FileDescription", "3D Point Cloud Viewer by АртЁм!");
        res.set("LegalCopyright", "Copyright (C) 2026");
        res.compile().expect("Failed to compile Windows icon resource");
    }
}
