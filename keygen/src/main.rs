#![windows_subsystem = "windows"]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result<()> {
    keygen::run_desktop()
}

/// Android: точка входа экспортируется из lib.rs (`android_main`).
#[cfg(target_os = "android")]
fn main() {}
