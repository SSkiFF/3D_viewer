#![allow(deprecated)]

pub mod android_native;
pub mod app;
pub mod auto_plan;
pub mod data;
pub mod file_browser;
pub mod license;
pub mod loaders;
pub mod mobile_ui;
pub mod platform_io;
pub mod renderer;
pub mod runner;
pub mod segmentation;
pub mod stl_smooth;
pub mod map_tiles;
pub mod stl_walls;
pub mod task_guard;
pub mod virtual_cursor;
pub mod tools;
pub mod ui;

/// Точка входа Android: android-activity вызывает `android_main` на главном
/// потоке приложения (см. winit `AndroidApp`).
#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_native::store_app(app.clone());
    runner::run_mobile(app);
}
