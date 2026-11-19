use crate::data::point_cloud::PointCloud;
use anyhow::Result;
use std::path::Path;

pub fn load_dwg(_path: &Path) -> Result<PointCloud> {
    // В реальной разработке здесь используется ODA File Converter или аналогичная библиотека.
    // Пока возвращаем заглушку, чтобы проект компилировался.
    Err(anyhow::anyhow!("DWG requires external converter. Please save as DXF first."))
}