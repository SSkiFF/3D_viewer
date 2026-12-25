use glam::{Mat4, Vec3};
use winit::event::{ElementState, MouseButton, MouseScrollDelta};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode { None, Orbit, Pan }

pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub aspect: f32,
    pub fovy: f32,
    pub znear: f32,
    pub zfar: f32,
    pub fly_step: f32,
    pub ortho: bool,
    mode: DragMode,
    last: (f64, f64),
}

impl Camera {
    pub fn new() -> Self {
        let mut c = Self {
            eye: Vec3::new(0.0, 0.0, 10.0), target: Vec3::ZERO, distance: 10.0,
            yaw: 0.7, pitch: 0.5, aspect: 1.0, fovy: 45f32.to_radians(),
            znear: 0.01, zfar: 1e7, fly_step: 1.0, ortho: false, mode: DragMode::None, last: (0.0, 0.0),
        };
        c.update_eye();
        c
    }

    pub fn update_eye(&mut self) {
        let cp = self.pitch.cos();
        self.eye = self.target + Vec3::new(
            self.distance * cp * self.yaw.cos(),
            self.distance * cp * self.yaw.sin(),
            self.distance * self.pitch.sin(),
        );
    }

    pub fn build_view_projection_matrix(&self) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye, self.target, Vec3::Z);
        let proj = if self.ortho {
            let half_h = (self.distance.max(0.01) * (self.fovy * 0.5).tan()).max(0.01);
            let half_w = half_h * self.aspect.max(0.01);
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, 0.001, self.zfar.max(1e6))
        } else {
            Mat4::perspective_rh(self.fovy, self.aspect.max(0.01), self.znear, self.zfar)
        };
        proj * view
    }

    pub fn is_dragging(&self) -> bool { self.mode != DragMode::None }
    pub fn forward(&self) -> Vec3 { (self.target - self.eye).normalize_or_zero() }
    pub fn right(&self) -> Vec3 { self.forward().cross(Vec3::Z).normalize_or_zero() }
    pub fn up(&self) -> Vec3 { self.right().cross(self.forward()).normalize_or_zero() }

    pub fn dolly(&mut self, amount: f32) { let f = self.forward(); self.target += f * amount; self.eye += f * amount; }
    pub fn strafe(&mut self, amount: f32) { let r = self.right(); self.target += r * amount; self.eye += r * amount; }
    pub fn lift(&mut self, amount: f32) { self.target.z += amount; self.eye.z += amount; }

    /// Двойной клик: центр вращения = точка, камера сохраняет положение
    pub fn set_pivot(&mut self, point: Vec3) {
        let v = self.eye - point;
        let d = v.length().max(0.05);
        self.target = point;
        self.distance = d;
        self.pitch = (v.z / d).clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55);
        self.yaw = v.y.atan2(v.x);
    }

    pub fn handle_button(&mut self, button: MouseButton, state: ElementState, pos: (f64, f64)) {
        match state {
            ElementState::Pressed => {
                self.mode = match button {
                MouseButton::Left | MouseButton::Middle => DragMode::Orbit,
                MouseButton::Right => DragMode::Pan,
                    _ => DragMode::None,
                };
                self.last = pos;
            }
            ElementState::Released => { self.mode = DragMode::None; }
        }
    }

    pub fn handle_move(&mut self, pos: (f64, f64)) {
        if self.mode == DragMode::None { return; }
        let dx = pos.0 - self.last.0;
        let dy = pos.1 - self.last.1;
        self.last = pos;
        match self.mode {
            DragMode::Orbit => {
                self.yaw -= dx as f32 * 0.005;
                self.pitch = (self.pitch + dy as f32 * 0.005).clamp(-1.55, 1.55);
                self.update_eye();
            }
            DragMode::Pan => {
                let r = self.right(); let u = self.up();
                let s = self.distance * 0.0016;
                self.target -= r * (dx as f32) * s;
                self.target += u * (dy as f32) * s;
                self.update_eye();
            }
            DragMode::None => {}
        }
    }

    /// Сенсорное вращение (палец): те же коэффициенты, что и у мыши.
    pub fn orbit_by(&mut self, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 { return; }
        self.yaw -= dx * 0.005;
        self.pitch = (self.pitch + dy * 0.005).clamp(-1.55, 1.55);
        self.update_eye();
    }

    /// Сенсорный зум: factor < 1 — приблизиться, > 1 — отдалиться.
    pub fn zoom_by(&mut self, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 { return; }
        let min_d = 0.05;
        self.distance = (self.distance * factor).clamp(min_d, 1e6);
        self.sync_clip();
        self.update_eye();
    }

    /// Сенсорное панорамирование двумя пальцами (в пикселях экрана).
    pub fn pan_pixels(&mut self, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 { return; }
        let r = self.right(); let u = self.up();
        let s = self.distance * 0.0016;
        self.target -= r * dx * s;
        self.target += u * dy * s;
        self.update_eye();
    }

    /// Колесо: зум; упёрся в минимум — летишь СКВОЗЬ облако вперёд/назад
    pub fn handle_scroll(&mut self, delta: MouseScrollDelta) {
        let y = match delta {
            MouseScrollDelta::LineDelta(_, y) => y as f64,
            MouseScrollDelta::PixelDelta(p) => p.y / 120.0,
        };
        let factor = (-y * 0.15).exp() as f32;
        let min_d = 0.05;
        if factor < 1.0 {
            if self.distance > min_d * 2.0 {
                self.distance = (self.distance * factor).max(min_d);
                self.sync_clip();
                self.update_eye();
            } else {
                self.dolly(self.fly_step);
            }
        } else if self.distance <= min_d * 2.0 {
            self.dolly(-self.fly_step);
        } else {
            self.distance = (self.distance * factor).min(1e6);
            self.sync_clip();
            self.update_eye();
        }
    }

    fn sync_clip(&mut self) {
        self.znear = (self.distance * 0.001).clamp(0.001, 1000.0);
        self.zfar = (self.distance * 1000.0).max(self.zfar.min(1e9)).max(self.znear * 1000.0);
    }

    pub fn fit(&mut self, center: Vec3, size: f32) {
        // Битые габариты (inf/NaN) давали distance = inf: пустая сцена и
        // масштабная линейка в 0.1 м. Центр и размер обязаны быть конечными.
        let center = if center.is_finite() { center } else { Vec3::ZERO };
        let size = if size.is_finite() { size.max(1e-3) } else { 1.0 };
        self.target = center;
        self.distance = (size * 1.2).max(0.1);
        self.fly_step = (size * 0.02).max(0.05);
        self.mode = DragMode::None;
        self.znear = (self.distance * 0.001).clamp(0.001, 1000.0);
        self.zfar = (self.distance + size * 200.0).max(self.znear * 1000.0);
        self.update_eye();
    }

    pub fn set_ortho(&mut self, on: bool) {
        self.ortho = on;
        if on { self.znear = 0.001; self.zfar = self.zfar.max(1e7); }
    }

    pub fn set_orientation(&mut self, yaw_deg: f32, pitch_deg: f32) {
        self.yaw = yaw_deg.to_radians();
        self.pitch = pitch_deg.to_radians();
        self.update_eye();
    }
}
