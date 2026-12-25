use glam::Vec3;
use crate::data::octree::PointCloudOctree;

#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Point {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct CadLine {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct CadText {
    /// Локальная точка вставки (относительно origin облака).
    pub position: [f32; 3],
    /// Цвет подписи в формате линейного RGB.
    pub color: [f32; 3],
    pub value: String,
    pub height: f32,
}

#[derive(Debug, Clone)]
pub struct CadLayer {
    pub name: String,
    pub color: [f32; 3],
    /// Количество линий и подписей в слое.
    pub count: usize,
    /// Включён ли слой (ACAD «On» / DXF 62 >= 0).
    pub on: bool,
}

/// Произвольный 2D/3D полигон для слоя (например, HATCH/контур).
#[derive(Debug, Clone)]
pub struct CadPolygon {
    pub points: Vec<[f32; 3]>,
    pub color: [f32; 3],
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
    /// Подписи (TEXT/MTEXT/ATTRIB), отображаются поверх сцены.
    pub texts: Vec<CadText>,
    /// Слои DWG/DXF для раскрывающегося дерева и фильтра видимости.
    pub cad_layers: Vec<CadLayer>,
    /// Номер слоя у каждой линии (индекс в cad_layers).
    pub line_layers: Vec<u16>,
    /// Номер слоя у каждой подписи.
    pub text_layers: Vec<u16>,
    /// Чертёж был полностью плоским (Z=0) и ещё ждёт подтяжки к облаку точек
    pub cad_auto_z: bool,
    /// Объект загружен из DWG/DXF (векторный чертёж)
    pub is_cad: bool,
    /// Ручная юстировка чертежа: dX, dY, dZ (м) и поворот вокруг Z (градусы).
    pub cad_fix: [f32; 4],
    /// Полное число точек в исходном файле (до прореживания); 0 — неизвестно.
    pub source_total_points: usize,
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
            texts: Vec::new(),
            cad_layers: Vec::new(),
            line_layers: Vec::new(),
            text_layers: Vec::new(),
            cad_auto_z: false,
            is_cad: false,
            cad_fix: [0.0; 4],
            source_total_points: 0,
        }
    }
    pub fn recalc_bounds(&mut self) {
        if self.points.is_empty() && self.lines.is_empty() && self.texts.is_empty() { return; }
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for p in &self.points {
            let v = Vec3::from(p.position);
            min = min.min(v);
            max = max.max(v);
        }
        for l in &self.lines {
            let a = Vec3::from(l.start);
            let b = Vec3::from(l.end);
            min = min.min(a).min(b);
            max = max.max(a).max(b);
        }
        for t in &self.texts {
            let p = Vec3::from(t.position);
            min = min.min(p);
            max = max.max(p);
        }
        // Пустые/битые данные не должны давать f32::MAX/f32::MIN (в UI это inf).
        for a in 0..3 {
            if !min[a].is_finite() || min[a].abs() > 1.0e30 { min[a] = 0.0; }
            if !max[a].is_finite() || max[a].abs() > 1.0e30 { max[a] = 0.0; }
            if max[a] < min[a] { max[a] = min[a]; }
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