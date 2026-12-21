#![windows_subsystem = "windows"]

#[cfg(not(target_os = "android"))]
fn main() -> anyhow::Result<()> {
    viewer_3d::runner::run_desktop()
}

/// Точка входа для Android-сборки (cdylib). `cargo apk` ожидает
/// символ `android_main` в crate-type = cdylib; он экспортируется из lib.rs.
#[cfg(target_os = "android")]
fn main() {}
