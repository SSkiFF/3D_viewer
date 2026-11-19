use glam::Vec3;

/// Представляет найденную стену в виде осевой полилинии с отметкой
#[derive(Debug, Clone)]
pub struct WallPolyline {
    pub start: Vec3,      // Начало полилинии
    pub end: Vec3,        // Конец полилинии
    pub avg_z: f32,       // Средняя отметка (высота) стены
    pub point_count: usize, // Количество точек, участвовавших в построении
}

impl WallPolyline {
    pub fn length(&self) -> f32 {
        (self.end - self.start).length()
    }
}