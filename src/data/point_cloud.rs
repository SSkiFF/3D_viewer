use glam::Vec3;
use crate::data::octree::PointCloudOctree;

#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Point {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
}

#[derive(Debug, Clone, Default)]
pub struct PointCloud {
    pub name: String,
    pub points: Vec<Point>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    /// реальный мировой центр (для перевода локальных координат обратно в проектные)
    pub origin: [f64; 3],
    pub octree: Option<PointCloudOctree>,
    pub lines: Vec<CadLine>,
}

#[derive(Debug, Clone, Copy)]
pub struct CadLine {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 3],
}

impl PointCloud {
    pub fn new(name: String) -> Self {
        Self {
            name,
            points: Vec::new(),
            bounds_min: Vec3::splat(f32::MAX),
            bounds_max: Vec3::splat(f32::MIN),
            origin: [0.0; 3],
            octree: None,
            lines: Vec::new(),
        }
    }
    pub fn recalc_bounds(&mut self) {
        if self.points.is_empty() { return; }
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for p in &self.points {
            let v = Vec3::from(p.position);
            min = min.min(v);
            max = max.max(v);
        }
        self.bounds_min = min;
        self.bounds_max = max;
    }
    pub fn center(&self) -> Vec3 { (self.bounds_min + self.bounds_max) * 0.5 }
    pub fn size(&self) -> Vec3 { self.bounds_max - self.bounds_min }
    pub fn build_octree(&mut self) {
        if !self.points.is_empty() {
            self.octree = Some(PointCloudOctree::from_points(&self.points, self.bounds_min, self.bounds_max));
        }
    }
}