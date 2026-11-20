use glam::{Vec3, Vec4};
use crate::data::point_cloud::PointCloud;
use crate::renderer::camera::Camera;

pub fn screen_to_ray(camera: &Camera, w: f32, h: f32, sx: f64, sy: f64) -> (Vec3, Vec3) {
    let ndc_x = (sx as f32 / w) * 2.0 - 1.0;
    let ndc_y = 1.0 - (sy as f32 / h) * 2.0;
    let inv = camera.build_view_projection_matrix().inverse();
    let near = inv * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
    let far = inv * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let n = near.truncate() / near.w;
    let f = far.truncate() / far.w;
    (n, (f - n).normalize_or_zero())
}

pub fn pick(cloud: &PointCloud, origin: Vec3, dir: Vec3) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, p) in cloud.points.iter().enumerate() {
        let v = Vec3::from(p.position) - origin;
        let t = v.dot(dir);
        if t <= 0.0 { continue; }
        let perp = (v - dir * t).length();
        let thr = (t * 0.008).max(0.02);
        if perp < thr && best.map(|(b, _)| perp < b).unwrap_or(true) {
            best = Some((perp, i));
        }
    }
    best.map(|(_, i)| i)
}

pub fn select_rect(cloud: &PointCloud, camera: &Camera, w: f32, h: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<usize> {
    let (minx, maxx) = (x0.min(x1), x0.max(x1));
    let (miny, maxy) = (y0.min(y1), y0.max(y1));
    let vp = camera.build_view_projection_matrix();
    let mut out = Vec::new();
    for (i, p) in cloud.points.iter().enumerate() {
        let c = vp * Vec4::new(p.position[0], p.position[1], p.position[2], 1.0);
        if c.w <= 0.0 { continue; }
        let x = (c.x / c.w * 0.5 + 0.5) * w;
        let y = (1.0 - (c.y / c.w * 0.5 + 0.5)) * h;
        if x >= minx && x <= maxx && y >= miny && y <= maxy { out.push(i); }
    }
    out
}