use glam::Vec3;
use crate::data::octree::PointCloudOctree; // Добавь импорт

#[derive(Debug, Clone, Default)]
pub struct PointCloud {
    pub name: String,
    pub points: Vec<Point>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub octree: Option<PointCloudOctree>, // Новое поле
}

impl PointCloud {
    // ... (старые методы остаются)

    /// Построение Octree после загрузки точек
    pub fn build_octree(&mut self) {
        if !self.points.is_empty() {
            self.octree = Some(PointCloudOctree::from_points(&self.points, self.bounds_min, self.bounds_max));
        }
    }
}

/// Одно поле в облаке точек (X, Y, Z, интенсивность, цвет и т.д.)
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Point {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
}

/// Облако точек — основная структура данных
#[derive(Debug, Clone, Default)]
pub struct PointCloud {
    pub name: String,
    pub points: Vec<Point>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl PointCloud {
    pub fn new(name: String) -> Self {
        Self {
            name,
            points: Vec::new(),
            bounds_min: Vec3::splat(f32::MAX),
            bounds_max: Vec3::splat(f32::MIN),
        }
    }

    /// Пересчёт границ после добавления точек
    pub fn recalc_bounds(&mut self) {
        if self.points.is_empty() {
            return;
        }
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

    pub fn center(&self) -> Vec3 {
        (self.bounds_min + self.bounds_max) * 0.5
    }

    pub fn size(&self) -> Vec3 {
        self.bounds_max - self.bounds_min
    }
}