use std::path::PathBuf;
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


/// Ищет rc.exe: переменная RC, PATH, затем Windows Kits (x64).
fn find_rc_exe() -> Option<std::ffi::OsString> {
    if let Ok(p) = std::env::var("RC") {
        if std::path::Path::new(&p).exists() { return Some(p.into()); }
    }
    if let Ok(out) = Command::new("where").arg("rc.exe").output() {
        if out.status.success() {
            if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let line = line.trim();
                if !line.is_empty() && std::path::Path::new(line).exists() { return Some(line.into()); }
            }
        }
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(base) = std::env::var(var) {
            let kits = std::path::Path::new(&base).join("Windows Kits").join("10").join("bin");
            if let Ok(rd) = std::fs::read_dir(&kits) {
                let mut versions: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
                versions.sort();
                for v in versions.into_iter().rev() {
                    for arch in ["x64", "x86"] {
                        let cand = v.join(arch).join("rc.exe");
                        if cand.exists() { return Some(cand.into_os_string()); }
                    }
                }
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=resources/qr.png");
    println!("cargo::rustc-check-cfg=cfg(has_qr)");
    if std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/qr.png")).exists() {
        println!("cargo:rustc-cfg=has_qr");
    }
    println!("cargo:rerun-if-env-changed=GITHUB_RUN_NUMBER");
    println!("cargo:rustc-env=BUILD_NUMBER={}", build_number());
    println!("cargo:rustc-env=BUILD_DATE={}", build_date());

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let icon_path = manifest_dir.join("icon.ico");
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

        let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR not set"));
        let rc_path = out_dir.join("app.rc");
        let icon_for_rc = icon_path.to_string_lossy().replace('\\', "/");
        let version = env!("CARGO_PKG_VERSION");
        let rc = format!(
            "32512 ICON \"{}\"\n1 ICON \"{}\"\n\n1 VERSIONINFO\nFILEVERSION 0,2,1,0\nPRODUCTVERSION 0,2,1,0\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904b0\"\n    BEGIN\n      VALUE \"FileVersion\", \"{}\"\n      VALUE \"ProductVersion\", \"{}\"\n      VALUE \"ProductName\", \"3D Point Cloud Viewer by АртЁм!\"\n      VALUE \"FileDescription\", \"3D Point Cloud Viewer by АртЁм!\"\n      VALUE \"LegalCopyright\", \"Copyright (C) 2026\"\n    END\n  END\nEND\n",
            icon_for_rc, icon_for_rc, version, version
        );
        std::fs::write(&rc_path, rc).expect("failed to write app.rc");

        let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
        if env == "gnu" {
            let windres = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".to_string());
            let windres = if std::path::Path::new(&windres).exists()
                || Command::new(&windres).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
            {
                windres
            } else {
                ["x86_64-w64-mingw32-windres", "windres"]
                    .iter()
                    .find(|c| Command::new(c).arg("--version").output().map(|o| o.status.success()).unwrap_or(false))
                    .map(|c| c.to_string())
                    .unwrap_or(windres)
            };
            let obj_path = out_dir.join("app_icon.o");
            let status = std::process::Command::new(&windres)
                .arg("--input")
                .arg(&rc_path)
                .arg("--output")
                .arg(&obj_path)
                .arg("--output-format")
                .arg("coff")
                .status()
                .unwrap_or_else(|e| panic!("windres failed to start ({}): {e}. Установите mingw-w64.", windres));
            assert!(status.success(), "windres failed to compile app.rc (status {:?})", status);
            println!("cargo:rustc-link-arg-bins={}", obj_path.display());
        } else if env == "msvc" {
            let rc_exe = find_rc_exe().expect("rc.exe not found (install Windows SDK / VS Build Tools)");
            let res_path = out_dir.join("app_icon.res");
            let status = std::process::Command::new(&rc_exe)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg(&rc_path)
                .status()
                .unwrap_or_else(|e| panic!("attempted to execute rc.exe at {rc_exe:?}: {e}"));
            assert!(status.success(), "rc.exe failed to compile app.rc (status {:?})", status);
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        } else {
            panic!("Unsupported Windows target env '{}' for icon resource", env);
        }
        println!("cargo:rerun-if-changed={}", icon_path.display());
    }
}
