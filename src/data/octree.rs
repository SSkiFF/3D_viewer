use crate::data::point_cloud::Point;
use glam::Vec3;

#[derive(Debug, Clone)]
pub struct OctreeNode {
    pub center: Vec3,
    pub half_size: f32,
    pub points: Vec<Point>,
    pub children: Option<Box<[OctreeNode; 8]>>,
    pub max_points_per_node: usize,
}

impl OctreeNode {
    pub fn new(center: Vec3, half_size: f32, max_points: usize) -> Self {
        Self { center, half_size, points: Vec::new(), children: None, max_points_per_node: max_points }
    }

    pub fn insert(&mut self, point: Point) {
        if !self.contains_point(Vec3::from(point.position)) { return; }
        if self.children.is_none() {
            if self.points.len() < self.max_points_per_node {
                self.points.push(point);
                return;
            } else {
                self.subdivide();
            }
        }
        if let Some(ref mut children) = self.children {
            for child in children.iter_mut() { child.insert(point); }
        }
    }

    fn subdivide(&mut self) {
        let new_half = self.half_size / 2.0;
        let offset = new_half;
        let mut children_arr: [OctreeNode; 8] = core::array::from_fn(|i| {
            let x = if i & 1 == 0 { -offset } else { offset };
            let y = if i & 2 == 0 { -offset } else { offset };
            let z = if i & 4 == 0 { -offset } else { offset };
            OctreeNode::new(self.center + Vec3::new(x, y, z), new_half, self.max_points_per_node)
        });
        
        for p in self.points.drain(..) {
            for child in children_arr.iter_mut() {
                if child.contains_point(Vec3::from(p.position)) {
                    child.insert(p);
                    break;
                }
            }
        }
        self.children = Some(Box::new(children_arr));
    }

    fn contains_point(&self, point: Vec3) -> bool {
        (point.x - self.center.x).abs() <= self.half_size &&
        (point.y - self.center.y).abs() <= self.half_size &&
        (point.z - self.center.z).abs() <= self.half_size
    }

    pub fn gather_points_lod(&self, camera_pos: Vec3, lod_threshold: f32, result: &mut Vec<Point>) {
        let dist = (self.center - camera_pos).length();
        if dist > self.half_size * lod_threshold || self.children.is_none() {
            if !self.points.is_empty() {
                let avg = self.points.iter().fold(Vec3::ZERO, |acc, p| acc + Vec3::from(p.position)) / self.points.len() as f32;
                result.push(Point { position: avg.to_array(), color: self.points[0].color, intensity: 0.0 });
            }
        } else {
            if let Some(ref children) = self.children {
                for child in children.iter() { child.gather_points_lod(camera_pos, lod_threshold, result); }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct PointCloudOctree { pub root: OctreeNode }

impl PointCloudOctree {
    pub fn from_points(points: &[Point], bounds_min: Vec3, bounds_max: Vec3) -> Self {
        let center = (bounds_min + bounds_max) * 0.5;
        let size = (bounds_max - bounds_min).max_element();
        let mut root = OctreeNode::new(center, size / 2.0, 100);
        for &p in points { root.insert(p); }
        Self { root }
    }
    pub fn get_lod_points(&self, camera_pos: Vec3, lod_factor: f32) -> Vec<Point> {
        let mut result = Vec::new();
        self.root.gather_points_lod(camera_pos, lod_factor, &mut result);
        result
    }
}