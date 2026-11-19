use crate::data::point_cloud::PointCloud;
use anyhow::Result;
use std::path::Path;

pub fn load_e57(_path: &Path) -> Result<PointCloud> {
    Err(anyhow::anyhow!("E57 loading is currently under maintenance. Please use LAS/LAZ."))
}