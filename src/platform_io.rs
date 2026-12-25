//! Кроссплатформенные файловые диалоги.
//! На Windows/Linux/macOS используется привычный `rfd::FileDialog`.
//! На Android нативный `rfd` недоступен, поэтому используется компактный
//! файловый браузер по папке `/sdcard/Download` (и родным папкам приложения).

use std::path::PathBuf;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Clone, Debug)]
pub struct FileDialog {
    filters: Vec<(String, Vec<String>)>,
    file_name: Option<String>,
    dir: Option<PathBuf>,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl FileDialog {
    pub fn new() -> Self { Self { filters: Vec::new(), file_name: None, dir: None } }
    pub fn add_filter(mut self, name: impl Into<String>, exts: &[&str]) -> Self {
        self.filters.push((name.into(), exts.iter().map(|s| s.to_string()).collect()));
        self
    }
    pub fn set_file_name(mut self, name: impl Into<String>) -> Self { self.file_name = Some(name.into()); self }
    pub fn set_directory(mut self, dir: impl AsRef<std::path::Path>) -> Self { self.dir = Some(dir.as_ref().to_path_buf()); self }
    pub fn pick_file(self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new();
        for (n, exts) in &self.filters { d = d.add_filter(n, exts); }
        if let Some(dir) = &self.dir { d = d.set_directory(dir); }
        d.pick_file()
    }
    pub fn save_file(self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new();
        for (n, exts) in &self.filters { d = d.add_filter(n, exts); }
        if let Some(name) = &self.file_name { d = d.set_file_name(name); }
        if let Some(dir) = &self.dir { d = d.set_directory(dir); }
        d.save_file()
    }
}

/// На Android без JNI-контекста нативный диалог показать нельзя; вместо этого
/// используем папку загрузок («Загрузки» телефона): туда кладут исходники и туда
/// же сохраняются результаты. Для чтения берём самый свежий подходящий файл.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[derive(Clone, Debug)]
pub struct FileDialog {
    filters: Vec<(String, Vec<String>)>,
    file_name: Option<String>,
    dir: Option<PathBuf>,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
impl FileDialog {
    pub fn new() -> Self { Self { filters: Vec::new(), file_name: None, dir: None } }
    pub fn add_filter(mut self, name: impl Into<String>, exts: &[&str]) -> Self {
        self.filters.push((name.into(), exts.iter().map(|s| s.to_string()).collect()));
        self
    }
    pub fn set_file_name(mut self, name: impl Into<String>) -> Self { self.file_name = Some(name.into()); self }
    pub fn set_directory(mut self, dir: impl AsRef<std::path::Path>) -> Self { self.dir = Some(dir.as_ref().to_path_buf()); self }
    pub fn save_file(self) -> Option<PathBuf> { android_pick(&self, true) }
    pub fn pick_file(self) -> Option<PathBuf> { android_pick(&self, false) }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn android_base_dir(dlg: &FileDialog) -> PathBuf {
    if let Some(d) = &dlg.dir {
        if d.is_dir() { return d.clone(); }
    }
    android_download_dir()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn android_pick(dlg: &FileDialog, save: bool) -> Option<PathBuf> {
    let base = android_base_dir(dlg);
    if save {
        let name = dlg.file_name.clone().unwrap_or_else(|| "export.bin".to_string());
        return Some(base.join(name));
    }
    let exts: Vec<String> = dlg.filters.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
    let rd = std::fs::read_dir(&base).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() { continue; }
        if !exts.is_empty() {
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            if !exts.iter().any(|x| x.eq_ignore_ascii_case(&ext)) { continue; }
        }
        let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) { best = Some((t, p)); }
    }
    best.map(|(_, p)| p)
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn android_download_dir() -> PathBuf {
    // iOS: песочница приложения — папка Documents (видна в приложении «Файлы»).
    #[cfg(target_os = "ios")]
    {
        if let Some(d) = dirs::document_dir() {
            if d.is_dir() { return d; }
        }
        if let Some(h) = dirs::home_dir() {
            let docs = h.join("Documents");
            let _ = std::fs::create_dir_all(&docs);
            return docs;
        }
        return std::env::temp_dir();
    }
    #[cfg(target_os = "android")]
    {
        for cand in ["/sdcard/Download", "/storage/emulated/0/Download", "/sdcard"] {
            let p = PathBuf::from(cand);
            if p.is_dir() { return p; }
        }
        std::env::temp_dir()
    }
}

/// Диалог ошибки (на Android — просто пишем в лог, без нативного окна).
pub fn show_error(title: &str, msg: &str) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error)
            .set_title(title).set_description(msg).show();
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = title;
        eprintln!("{}: {}", title, msg);
        let _ = std::fs::write(android_download_dir().join("viewer_crash.log"), msg);
    }
}
