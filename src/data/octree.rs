use crate::data::point_cloud::Point;
use glam::Vec3;

#[derive(Debug)]
pub struct OctreeNode {
    pub center: Vec3,
    pub half_size: f32,
    pub points: Vec<Point>,
    pub children: Option<Box<[OctreeNode; 8]>>,
    pub max_points_per_node: usize,
}

impl OctreeNode {
    pub fn new(center: Vec3, half_size: f32, max_points: usize) -> Self {
        Self {
            center,
            half_size,
            points: Vec::new(),
            children: None,
            max_points_per_node: max_points,
        }
    }

    /// Вставляет точку в дерево, рекурсивно разделяя узлы при необходимости
    pub fn insert(&mut self, point: Point) {
        if !self.contains_point(Vec3::from(point.position)) {
            return;
        }

        if self.children.is_none() {
            if self.points.len() < self.max_points_per_node {
                self.points.push(point);
                return;
            } else {
                self.subdivide();
            }
        }

        if let Some(ref mut children) = self.children {
            for child in children.iter_mut() {
                child.insert(point);
            }
        }
    }

    fn subdivide(&mut self) {
        let new_half = self.half_size / 2.0;
        let offset = new_half;
        let mut children = Vec::with_capacity(8);

        for i in 0..8 {
            let x = if i & 1 == 0 { -offset } else { offset };
            let y = if i & 2 == 0 { -offset } else { offset };
            let z = if i & 4 == 0 { -offset } else { offset };
            
            let mut child = OctreeNode::new(
                self.center + Vec3::new(x, y, z),
                new_half,
                self.max_points_per_node,
            );
            
            // Переносим существующие точки в детей
            for p in self.points.drain(..) {
                child.insert(p);
            }
            children.push(child);
        }
        self.children = Some(children.into_boxed_slice());
    }

    fn contains_point(&self, point: Vec3) -> bool {
        (point.x - self.center.x).abs() <= self.half_size &&
        (point.y - self.center.y).abs() <= self.half_size &&
        (point.z - self.center.z).abs() <= self.half_size
    }

    /// Собирает точки для рендеринга с учетом LOD (уровня детализации)
    pub fn gather_points_lod(&self, camera_pos: Vec3, lod_threshold: f32, result: &mut Vec<Point>) {
        let dist = (self.center - camera_pos).length();
        
        // Если мы далеко или узел маленький — берем代表性ную точку (центр масс или первую)
        if dist > self.half_size * lod_threshold || self.children.is_none() {
            if !self.points.is_empty() {
                // Берем среднюю точку узла для LOD
                let avg = self.points.iter().fold(Vec3::ZERO, |acc, p| acc + Vec3::from(p.position)) / self.points.len() as f32;
                result.push(Point {
                    position: avg.to_array(),
                    color: self.points[0].color, // Берем цвет первой точки как пример
                    intensity: 0.0,
                });
            }
        } else {
            // Если близко и есть дети — идем глубже
            if let Some(ref children) = self.children {
                for child in children.iter() {
                    child.gather_points_lod(camera_pos, lod_threshold, result);
                }
            }
        }
    }
}

/// Обертка для всего облака точек
pub struct PointCloudOctree {
    pub root: OctreeNode,
}

impl PointCloudOctree {
    pub fn from_points(points: &[Point], bounds_min: Vec3, bounds_max: Vec3) -> Self {
        let center = (bounds_min + bounds_max) * 0.5;
        let size = (bounds_max - bounds_min).max_element();
        let root = OctreeNode::new(center, size / 2.0, 100); // 100 точек на узел
        
        let mut octree = Self { root };
        for &p in points {
            octree.root.insert(p);
        }
        octree
    }

    pub fn get_lod_points(&self, camera_pos: Vec3, lod_factor: f32) -> Vec<Point> {
        let mut result = Vec::new();
        self.root.gather_points_lod(camera_pos, lod_factor, &mut result);
        result
    }
}