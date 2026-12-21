pub mod ransac;
pub mod merge;
pub mod ui;

pub use ransac::{SegmentParams, SegResult, CLS_OTHER, CLS_WALL, CLS_FLOOR, CLS_CEILING};

use crate::data::point_cloud::PointCloud;

pub fn run(cloud: &PointCloud, params: &SegmentParams) -> SegResult {
    run_ctx(cloud, params, None)
}

/// Сегментация с прогрессом (0..=100) и отменой.
pub fn run_ctx(cloud: &PointCloud, params: &SegmentParams, ctx: Option<crate::task_guard::TaskCtx>) -> SegResult {
    let mut res = ransac::segment_cloud_ctx(cloud, params, ctx.clone());
    if let Some(c) = &ctx { if c.is_cancelled() { return res; } }
    merge::merge_walls_ctx(cloud, &mut res, params, ctx);
    res
}

/// Базовые цвета классов (стены перекрашиваются по wall_id отдельно).
pub fn class_rgb(cls: u8) -> [f32; 3] {
    match cls {
        CLS_FLOOR => [0.18, 0.18, 0.20],
        CLS_CEILING => [0.45, 0.75, 0.95],
        CLS_WALL => [1.0, 0.75, 0.15],
        _ => [0.42, 0.42, 0.44],
    }
}

pub fn wall_rgb(wall_id: usize) -> [f32; 3] {
    const PALETTE: [[f32; 3]; 12] = [
        [1.00, 0.35, 0.25], [0.30, 0.90, 0.45], [0.35, 0.60, 1.00],
        [1.00, 0.80, 0.20], [0.80, 0.40, 1.00], [0.20, 0.95, 0.90],
        [1.00, 0.50, 0.75], [0.75, 1.00, 0.30], [1.00, 0.60, 0.30],
        [0.55, 0.70, 1.00], [0.95, 0.95, 0.35], [0.65, 0.95, 0.80],
    ];
    PALETTE[wall_id.saturating_sub(1) % PALETTE.len()]
}
