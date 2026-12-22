//! Кроссплатформенное модальное окно выбора файла: проводник по папкам +
//! быстрый многопоточный автопоиск DWG/DXF/LAS по всем дискам.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::app::App;

const SUPPORTED_ALL: &[&str] = &["las", "laz", "txt", "xyz", "dwg", "dxf"];
const SUPPORTED_CAD: &[&str] = &["dwg", "dxf"];
const SUPPORTED_LAS: &[&str] = &["las", "laz"];
const SUPPORTED_TXT: &[&str] = &["txt", "xyz"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FormatFilter {
    All,
    Cad,
    Las,
    Txt,
}

impl FormatFilter {
    fn exts(self) -> &'static [&'static str] {
        match self {
            FormatFilter::All => SUPPORTED_ALL,
            FormatFilter::Cad => SUPPORTED_CAD,
            FormatFilter::Las => SUPPORTED_LAS,
            FormatFilter::Txt => SUPPORTED_TXT,
        }
    }
    fn label(self) -> &'static str {
        match self {
            FormatFilter::All => "Все",
            FormatFilter::Cad => "DWG / DXF",
            FormatFilter::Las => "LAS / LAZ",
            FormatFilter::Txt => "TXT / XYZ",
        }
    }
}

#[derive(Clone)]
pub struct FoundFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub ext: String,
}

struct BrowserState {
    open: bool,
    filter: FormatFilter,
    search: String,
    current_dir: PathBuf,
    selected: Option<PathBuf>,
    found: Arc<Mutex<Vec<FoundFile>>>,
    stop: Arc<AtomicBool>,
    scanning: Arc<AtomicBool>,
    active_threads: Arc<AtomicUsize>,
    scanned_dirs: Arc<AtomicUsize>,
}

fn initial_state() -> BrowserState {
    BrowserState {
        open: false,
        filter: FormatFilter::All,
        search: String::new(),
        current_dir: initial_dir(),
        selected: None,
        found: Arc::new(Mutex::new(Vec::new())),
        stop: Arc::new(AtomicBool::new(false)),
        scanning: Arc::new(AtomicBool::new(false)),
        active_threads: Arc::new(AtomicUsize::new(0)),
        scanned_dirs: Arc::new(AtomicUsize::new(0)),
    }
}

thread_local! {
    static STATE: std::cell::RefCell<BrowserState> = std::cell::RefCell::new(initial_state());
}

#[cfg(target_os = "android")]
use std::sync::OnceLock;

#[cfg(target_os = "android")]
fn android_pick_result() -> &'static Mutex<Option<PathBuf>> {
    static PICK: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    PICK.get_or_init(|| Mutex::new(None))
}

/// Запускает системный Android-выбор файла через rfd (ACTION_OPEN_DOCUMENT),
/// без разрешений на хранилище: rfd читает content:// через ContentResolver.
#[cfg(target_os = "android")]
pub fn android_pick_file() {
    std::thread::spawn(|| {
        let picked = pollster::block_on(rfd::AsyncFileDialog::new().pick_file());
        let Some(handle) = picked else { return; };
        let name = handle.file_name();
        let mut out: Option<PathBuf> = None;
        if let Some(p) = handle.path() {
            if p.is_file() { out = Some(p.to_path_buf()); }
        }
        if out.is_none() {
            // content:// — читаем поток через ContentResolver и сохраняем во временный файл.
            if let Ok(bytes) = pollster::block_on(handle.read()) {
                let mut dir = std::env::temp_dir();
                dir.push("viewer3d_picked");
                let _ = std::fs::create_dir_all(&dir);
                let dst = dir.join(name.replace('/', "_"));
                if std::fs::write(&dst, &bytes).is_ok() { out = Some(dst); }
            }
        }
        if let Some(p) = out {
            if let Ok(mut slot) = android_pick_result().lock() {
                *slot = Some(p);
            }
        }
    });
}

#[cfg(target_os = "android")]
fn take_android_pick_result() -> Option<PathBuf> {
    android_pick_result().lock().ok().and_then(|mut s| s.take())
}

pub fn is_open() -> bool {
    STATE.try_with(|st| st.borrow().open).unwrap_or(false)
}

pub fn open() {
    STATE.with(|st| {
        let mut st = st.borrow_mut();
        st.open = true;
        st.search.clear();
        st.selected = None;
        st.current_dir = initial_dir();
    });
}

pub fn show(ctx: &egui::Context, app: &mut App) {
    let is_open = STATE.with(|st| st.borrow().open);
    if !is_open { return; }
    #[cfg(target_os = "android")]
    {
        if crate::android_native::take_rescan_request()
            && crate::android_native::is_all_files_access_granted()
        {
            STATE.with(|st_rc| {
                let mut st = st_rc.borrow_mut();
                st.current_dir = initial_dir();
                st.selected = None;
                start_search(&mut st);
            });
        }
    }
    let is_mobile = crate::mobile_ui::is_mobile(ctx);
    let mut open_flag = true;
    let mut picked: Option<PathBuf> = None;
    let mut close_clicked = false;
    #[cfg(target_os = "android")]
    if let Some(p) = take_android_pick_result() {
        picked = Some(p);
        open_flag = false;
    }

    STATE.with(|st_rc| {
        let mut st = st_rc.borrow_mut();
        let scr = ctx.screen_rect();
        let ins = crate::mobile_ui::screen_insets(ctx);
        let size = egui::vec2(
            (scr.width() * 0.90).max(200.0),
            ((scr.height() - ins.top - ins.bottom) * 0.90).max(160.0),
        );
        let pos = egui::pos2(
            scr.left() + (scr.width() - size.x) * 0.5,
            scr.top() + ins.top + (scr.height() - ins.top - ins.bottom - size.y) * 0.5,
        );
        // Затемнение 3D-сцены под модальным окном.
        let dim = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::new("file_browser_dim"),
        ));
        dim.rect_filled(scr, 0.0, egui::Color32::from_black_alpha(140));
        let mut win = egui::Window::new("📂 Открыть файл")
            .open(&mut open_flag)
            .collapsible(false)
            .resizable(!is_mobile)
            .movable(true)
            .constrain_to(crate::mobile_ui::window_safe_rect(ctx))
            .default_pos(pos)
            .default_size(size)
            .max_width((scr.width() - 16.0).max(200.0))
            .max_height((scr.height() - ins.top - ins.bottom - 12.0).max(160.0));
        if !is_mobile { win = win.default_size(egui::vec2(722.0, 494.0)); }
        win.show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("📂 Открыть файл").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("✕ Закрыть").clicked() {
                        close_clicked = true;
                    }
                });
            });
            ui.separator();
            #[cfg(target_os = "android")]
            {
                let w = ui.available_width();
                let btn = egui::Button::new(
                    egui::RichText::new("📂 Выбрать файл (Память телефона / Загрузки / SD)").strong().size(15.0))
                    .min_size(egui::vec2(w, 44.0));
                if ui.add(btn).clicked() {
                    android_pick_file();
                }
                let btn2 = egui::Button::new(
                    egui::RichText::new("📁 Открыть через системный проводник Android").size(13.0))
                    .min_size(egui::vec2(w, 32.0));
                if ui.add(btn2).clicked() {
                    crate::android_native::open_system_document_picker();
                }
                let granted = crate::android_native::is_all_files_access_granted();
                let status = if granted {
                    egui::RichText::new("✔ Доступ: РАЗРЕШЁН").strong()
                        .color(egui::Color32::from_rgb(60, 200, 90))
                } else {
                    egui::RichText::new("✖ Доступ: ЗАБЛОКИРОВАН СИСТЕМОЙ").strong()
                        .color(egui::Color32::from_rgb(230, 70, 70))
                };
                ui.label(status);
                let pbtn = egui::Button::new(
                    egui::RichText::new("🔑 Включить доступ ко всем файлам").strong().size(14.0))
                    .min_size(egui::vec2(w, 34.0));
                if ui.add(pbtn).clicked() {
                    crate::android_native::open_all_files_settings();
                }
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Формат:").strong());
                for f in [FormatFilter::All, FormatFilter::Cad, FormatFilter::Las, FormatFilter::Txt] {
                    if ui.selectable_label(st.filter == f, f.label()).clicked() {
                        st.filter = f;
                    }
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut st.search)
                    .hint_text("Поиск по имени файла...")
                    .desired_width(if is_mobile { 140.0 } else { 240.0 }));
                if st.scanning.load(Ordering::Relaxed) {
                    let stop_btn = egui::Button::new(
                        egui::RichText::new("⏹ Стоп").color(egui::Color32::WHITE))
                        .fill(egui::Color32::from_rgb(200, 40, 40));
                    if ui.add(stop_btn).clicked() {
                        st.stop.store(true, Ordering::Relaxed);
                    }
                    ui.spinner();
                } else if ui.button("🔍 Автопоиск по всем дискам").clicked() {
                    start_search(&mut st);
                }
                #[cfg(not(target_os = "android"))]
                if ui.button("Системный диалог...").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Cloud/CAD", SUPPORTED_ALL).pick_file() {
                        picked = Some(p);
                        st.open = false;
                    }
                }
            });
            ui.separator();
            let roots = quick_roots();
            ui.horizontal_wrapped(|ui| {
                for (label, path) in &roots {
                    if ui.small_button(label).clicked() {
                        st.current_dir = path.clone();
                        st.selected = None;
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("⬆ Наверх").clicked() {
                    if let Some(p) = st.current_dir.parent() {
                        st.current_dir = p.to_path_buf();
                        st.selected = None;
                    }
                }
                ui.label(egui::RichText::new(st.current_dir.display().to_string()).small());
            });
            ui.separator();
            let searching = st.scanning.load(Ordering::Relaxed)
                || st.active_threads.load(Ordering::Relaxed) > 0;
            if searching { ctx.request_repaint(); }
            let res = if searching || st.scanned_dirs.load(Ordering::Relaxed) > 0 {
                show_found_list(ui, &mut st, is_mobile)
            } else {
                show_dir_list(ui, &mut st, is_mobile)
            };
            if let Some(p) = res { picked = Some(p); st.open = false; }
            ui.separator();
            ui.horizontal(|ui| {
                let can_open = st.selected.is_some();
                ui.add_enabled_ui(can_open, |ui| {
                    let txt = if is_mobile { "Открыть" } else { "Открыть выбранный" };
                    if ui.button(txt).clicked() {
                        if let Some(p) = st.selected.clone() {
                            picked = Some(p);
                            st.open = false;
                        }
                    }
                });
            });
        });
        if close_clicked { open_flag = false; }
        if !open_flag {
            st.open = false;
            st.stop.store(true, Ordering::Relaxed);
        }
    });
    if let Some(p) = picked {
        app.request_load(p);
    }
}

fn row_clicked(resp: &egui::Response, is_mobile: bool) -> (bool, bool) {
    if is_mobile { return (resp.clicked(), resp.clicked()); }
    (resp.clicked(), resp.double_clicked())
}

fn show_dir_list(ui: &mut egui::Ui, st: &mut BrowserState, is_mobile: bool) -> Option<PathBuf> {
    let mut out = None;
    let filter = st.filter;
    let search = st.search.to_lowercase();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<FoundFile> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&st.current_dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') { continue; }
            if p.is_dir() {
                dirs.push(p);
            } else if p.is_file() {
                let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                if !filter.exts().iter().any(|x| *x == ext) { continue; }
                if !search.is_empty() && !name.to_lowercase().contains(&search) { continue; }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                files.push(FoundFile { path: p, name, size, ext });
            }
        }
    }
    dirs.sort();
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let h = (ui.available_height() - 10.0).max(80.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(h).show(ui, |ui| {
        for d in &dirs {
            let name = d.file_name().unwrap_or_default().to_string_lossy().to_string();
            if ui.selectable_label(false, format!("📁 {}", name)).clicked() {
                st.current_dir = d.clone();
                st.selected = None;
            }
        }
        for f in &files {
            let selected = st.selected.as_ref().map(|p| p == &f.path).unwrap_or(false);
            let resp = file_card(ui, f, selected, is_mobile);
            let (clicked, double) = row_clicked(&resp, is_mobile);
            if clicked { st.selected = Some(f.path.clone()); }
            if double { out = Some(f.path.clone()); }
        }
        if dirs.is_empty() && files.is_empty() {
            ui.label("Папка пуста или нет доступа");
        }
    });
    out
}

fn show_found_list(ui: &mut egui::Ui, st: &mut BrowserState, is_mobile: bool) -> Option<PathBuf> {
    let mut out = None;
    let filter = st.filter;
    let search = st.search.to_lowercase();
    let snapshot: Vec<FoundFile> = st.found.lock().map(|v| v.clone()).unwrap_or_default();
    let h = (ui.available_height() - 10.0).max(80.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(h).show(ui, |ui| {
        let mut shown = 0usize;
        for f in snapshot.iter() {
            if !filter.exts().iter().any(|x| *x == f.ext) { continue; }
            if !search.is_empty() && !f.name.to_lowercase().contains(&search) { continue; }
            let selected = st.selected.as_ref().map(|p| p == &f.path).unwrap_or(false);
            let resp = file_card(ui, f, selected, is_mobile);
            let (clicked, double) = row_clicked(&resp, is_mobile);
            if clicked { st.selected = Some(f.path.clone()); }
            if double { out = Some(f.path.clone()); }
            shown += 1;
            if shown > 2000 { break; }
        }
        if shown == 0 && !st.scanning.load(Ordering::Relaxed) {
            ui.label("Ничего не найдено");
        }
    });
    out
}

fn file_card(ui: &mut egui::Ui, f: &FoundFile, selected: bool, is_mobile: bool) -> egui::Response {
    let tag = match f.ext.as_str() {
        "dwg" => "[DWG]",
        "dxf" => "[DXF]",
        "las" | "laz" => "[LAS]",
        _ => "[TXT]",
    };
    let fill = if selected { ui.visuals().selection.bg_fill } else { ui.visuals().extreme_bg_color };
    let height = if is_mobile { 56.0 } else { 44.0 };
    let card = egui::Frame::none().fill(fill)
        .rounding(egui::Rounding::same(4.0))
        .inner_margin(egui::Margin::symmetric(8.0, 4.0));
    let resp = card.show(ui, |ui| {
        ui.set_min_height(height - 8.0);
        ui.set_width(ui.available_width());
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{} {}", tag, f.name)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(fmt_size(f.size)).small().weak());
                });
            });
            ui.label(egui::RichText::new(f.path.display().to_string()).small().weak());
        });
    }).response;
    resp.interact(egui::Sense::click())
}

fn fmt_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 { format!("{:.1} ГБ", bytes as f64 / 1_073_741_824.0) }
    else if bytes >= 1_048_576 { format!("{:.1} МБ", bytes as f64 / 1_048_576.0) }
    else if bytes >= 1024 { format!("{:.1} КБ", bytes as f64 / 1024.0) }
    else { format!("{} Б", bytes) }
}
fn initial_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        return crate::platform_io::android_download_dir();
    }
    #[cfg(not(target_os = "android"))]
    {
        for cand in [
            std::env::var_os("USERPROFILE").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
        ].into_iter().flatten() {
            let dl = cand.join("Downloads");
            if dl.is_dir() { return dl; }
            if cand.is_dir() { return cand; }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }
}

fn quick_roots() -> Vec<(String, PathBuf)> {
    let mut roots = Vec::new();
    #[cfg(target_os = "android")]
    {
        for (label, p) in [
            ("📱 Внутренняя память", "/storage/emulated/0"),
            ("⬇ Загрузки", "/storage/emulated/0/Download"),
            ("📄 Документы", "/storage/emulated/0/Documents"),
            ("📂 Android/media", "/storage/emulated/0/Android/media"),
            ("📂 /sdcard", "/sdcard"),
        ] {
            let pb = PathBuf::from(p);
            if pb.is_dir() { roots.push((label.to_string(), pb)); }
        }
        if let Ok(rd) = std::fs::read_dir("/storage") {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name == "emulated" || name == "self" { continue; }
                let p = e.path();
                if p.is_dir() { roots.push((format!("💾 {}", name), p)); }
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        for letter in b'A'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", letter as char));
            if p.is_dir() { roots.push((format!("{}:\\", letter as char), p)); }
        }
        if roots.is_empty() {
            roots.push(("/".to_string(), PathBuf::from("/")));
        }
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        {
            let desktop = home.join("Desktop");
            if desktop.is_dir() { roots.push(("🖥 Рабочий стол".to_string(), desktop)); }
            let dl = home.join("Downloads");
            if dl.is_dir() { roots.push(("⬇ Загрузки".to_string(), dl)); }
        }
    }
    roots
}

fn start_search(st: &mut BrowserState) {
    st.stop.store(true, Ordering::Relaxed);
    if let Ok(mut v) = st.found.lock() { v.clear(); }
    st.scanned_dirs.store(0, Ordering::Relaxed);
    let stop = Arc::new(AtomicBool::new(false));
    let scanning = Arc::new(AtomicBool::new(true));
    let active = Arc::new(AtomicUsize::new(0));
    let scanned = Arc::new(AtomicUsize::new(0));
    st.stop = stop.clone();
    st.scanning = scanning.clone();
    st.active_threads = active.clone();
    st.scanned_dirs = scanned.clone();
    let found = st.found.clone();
    let filter = st.filter;
    let mut roots: Vec<PathBuf> = Vec::new();
    for (_label, p) in quick_roots() {
        if !roots.contains(&p) { roots.push(p); }
    }
    if roots.is_empty() { roots.push(initial_dir()); }
    active.store(roots.len(), Ordering::Relaxed);
    scanning.store(true, Ordering::Relaxed);
    for root in roots {
        let stop = stop.clone();
        let found = found.clone();
        let active = active.clone();
        let scanning = scanning.clone();
        let scanned = scanned.clone();
        std::thread::spawn(move || {
            scan_root(root, filter, &stop, &found, &scanned);
            if active.fetch_sub(1, Ordering::SeqCst) == 1 {
                scanning.store(false, Ordering::Relaxed);
            }
        });
    }
}

fn is_skipped_name(name: &str) -> bool {
    if name.starts_with('.') { return true; }
    matches!(name,
        "Windows" | "Program Files" | "Program Files (x86)" | "ProgramData"
        | "$Recycle.Bin" | "System Volume Information" | "AppData"
        | "node_modules" | "target" | "proc" | "sys" | "dev")
}

fn is_skipped_path(p: &Path) -> bool {
    let s = p.to_string_lossy().replace('\\', "/");
    s.contains("/storage/emulated/0/Android/data") || s.contains("/storage/emulated/0/Android/obb")
}

fn scan_root(
    root: PathBuf,
    filter: FormatFilter,
    stop: &AtomicBool,
    found: &Arc<Mutex<Vec<FoundFile>>>,
    scanned: &Arc<AtomicUsize>,
) {
    let exts = filter.exts();
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    queue.push_back(root);
    let mut batch: Vec<FoundFile> = Vec::new();
    let mut visited: u32 = 0;
    while let Some(dir) = queue.pop_front() {
        if stop.load(Ordering::Relaxed) { break; }
        if is_skipped_path(&dir) { continue; }
        let rd = match std::fs::read_dir(&dir) { Ok(r) => r, Err(_) => continue };
        visited = visited.wrapping_add(1);
        if visited % 32 == 0 { scanned.fetch_add(32, Ordering::Relaxed); }
        for e in rd.flatten() {
            if stop.load(Ordering::Relaxed) { break; }
            let name = e.file_name();
            let name_str = name.to_string_lossy();
            if is_skipped_name(&name_str) { continue; }
            let ft = match e.file_type() { Ok(t) => t, Err(_) => continue };
            let p = e.path();
            if ft.is_dir() {
                queue.push_back(p);
            } else if ft.is_file() {
                let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                if !exts.iter().any(|x| *x == ext) { continue; }
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                batch.push(FoundFile { path: p, name: name_str.to_string(), size, ext });
            }
        }
        if !batch.is_empty() {
            if let Ok(mut v) = found.lock() { v.append(&mut batch); }
        }
    }
    if !batch.is_empty() {
        if let Ok(mut v) = found.lock() { v.append(&mut batch); }
    }
}
