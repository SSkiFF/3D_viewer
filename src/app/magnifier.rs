use egui::Pos2;

#[derive(Clone, Copy)]
pub struct MagnifierState {
    pub active: bool,
    pub pos_idx: usize,
    pub size_pct: f32,
    pub zoom: f32,
    pub radius_3d: f32,
}

impl Default for MagnifierState {
    fn default() -> Self {
        Self { active: false, pos_idx: 0, size_pct: 0.05, zoom: 2.0, radius_3d: 5.0 }
    }
}

impl MagnifierState {
    pub fn handle_key(&mut self, is_left: bool, is_right: bool, is_up: bool, is_down: bool, is_digit0: bool, shift: bool) {
        if is_digit0 {
            self.active = true;
            self.pos_idx = (self.pos_idx + 1) % 8;
        }
        if self.active {
            if is_left  { self.size_pct = (self.size_pct - 0.01).max(0.05); }
            if is_right { self.size_pct = (self.size_pct + 0.01).min(0.20); }
            if shift {
                if is_up    { self.radius_3d = (self.radius_3d * 1.5).min(100.0); }
                if is_down  { self.radius_3d = (self.radius_3d / 1.5).max(0.5); }
            } else {
                if is_up    { self.zoom = (self.zoom * 1.2).min(10.0); }
                if is_down  { self.zoom = (self.zoom / 1.2).max(1.0); }
            }
        }
    }

    pub fn get_position(&self, cursor: Pos2, screen_size: [f32; 2]) -> (Pos2, f32) {
        let (ww, wh) = (screen_size[0], screen_size[1]);
        let mag_size = (ww.max(wh) * self.size_pct).min(ww).min(wh);
        let r = mag_size * 0.5;
        let place = mag_size * 1.1;
        let angle = self.pos_idx as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
        let mut mx = cursor.x + place * angle.cos();
        let mut my = cursor.y + place * angle.sin();
        mx = mx.clamp(r, ww - r);
        my = my.clamp(r, wh - r);
        (Pos2::new(mx, my), mag_size)
    }
}