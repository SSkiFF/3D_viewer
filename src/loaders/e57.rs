use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::path::Path;

pub fn load_e57(path: &Path) -> Result<PointCloud> {
    // Временно заглушка, так как API e57 crate часто меняется
    Err(anyhow::anyhow!("E57 loading is currently under maintenance. Please use LAS/LAZ."))
}