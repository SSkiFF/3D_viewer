use crate::data::point_cloud::PointCloud;
use anyhow::Result;
use std::path::Path;

pub fn load_dwg(_path: &Path) -> Result<PointCloud> {
    // Пока используем заглушку, так как стабильных pure-Rust библиотек для DWG мало
    Err(anyhow::anyhow!("DWG format is not supported in this build yet. Please convert to DXF."))
}