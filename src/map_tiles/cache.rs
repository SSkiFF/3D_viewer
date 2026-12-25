//! Дисковый кэш тайлов: `cache_dir/3d_viewer_tiles/{source}/{z}/{x}/{y}.img`.
//!
//! Лимит — 2 ГБ. При превышении удаляются самые старые файлы (по времени
//! создания), пока размер не опустится до 1.8 ГБ.

use std::path::{Path, PathBuf};

/// Верхний предел размера кэша — 2 ГБ.
pub const CACHE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
/// Целевой размер после очистки — 1.8 ГБ.
pub const CACHE_TARGET: u64 = 1_800_000_000;

/// Корень кэша тайлов.
pub fn cache_root() -> PathBuf {
    if let Some(dir) = dirs::cache_dir() {
        return dir.join("3d_viewer_tiles");
    }
    if let Ok(dir) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(dir).join("3d_viewer_tiles");
    }
    std::env::temp_dir().join("3d_viewer_tiles")
}

/// Путь к файлу тайла.
pub fn tile_path(source: &str, z: u8, x: u32, y: u32) -> PathBuf {
    cache_root()
        .join(source)
        .join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.img"))
}

/// Читает тайл из кэша.
pub fn read_tile(source: &str, z: u8, x: u32, y: u32) -> Option<Vec<u8>> {
    std::fs::read(tile_path(source, z, x, y)).ok().filter(|b| !b.is_empty())
}

/// Удаляет тайл из кэша (битый ответ: HTML/JSON вместо картинки).
pub fn remove_tile(source: &str, z: u8, x: u32, y: u32) {
    let _ = std::fs::remove_file(tile_path(source, z, x, y));
}

/// Записывает тайл в кэш (ошибки игнорируются — кэш не критичен).
pub fn write_tile(source: &str, z: u8, x: u32, y: u32, bytes: &[u8]) {
    let path = tile_path(source, z, x, y);
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let _ = std::fs::write(path, bytes);
    prune_if_needed();
}

/// Суммарный размер каталога.
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            total += dir_size(&entry.path());
        } else {
            total += meta.len();
        }
    }
    total
}

/// Размер текущего кэша.
pub fn current_size() -> u64 {
    dir_size(&cache_root())
}

/// Удаляет самые старые тайлы, если кэш превысил лимит.
pub fn prune_if_needed() {
    let root = cache_root();
    let mut size = dir_size(&root);
    if size <= CACHE_LIMIT {
        return;
    }
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    collect_files(&root, &mut files);
    files.sort_by_key(|(time, _, _)| *time);
    for (_, len, path) in files {
        if size <= CACHE_TARGET {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            size = size.saturating_sub(len);
        }
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(std::time::SystemTime, u64, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            collect_files(&path, out);
        } else {
            let time = meta
                .created()
                .or_else(|_| meta.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            out.push((time, meta.len(), path));
        }
    }
}

/// Полностью удаляет кэш тайлов («Очистить карты и выйти»).
pub fn clear_all() -> Result<(), String> {
    let root = cache_root();
    if !root.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&root).map_err(|e| format!("Не удалось очистить кэш: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_path_layout() {
        let p = tile_path("osm", 12, 3456, 2345);
        assert!(p.ends_with("3d_viewer_tiles/osm/12/3456/2345.img"));
    }
}
