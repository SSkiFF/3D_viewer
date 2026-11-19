use glam::{Mat4, Vec3};
use winit::event::{MouseScrollDelta, ElementState};

pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub aspect: f32,
    pub fovy: f32,
    pub znear: f32,
    pub zfar: f32,
    pub is_dragging: bool,
    pub last_mouse: (f64, f64),
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Camera {
    pub fn new() -> Self {
        Self {
            eye: Vec3::new(0.0, 0.0, 10.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            aspect: 1.0,
            fovy: 45.0f32.to_radians(),
            znear: 0.1,
            zfar: 100000.0,
            is_dragging: false,
            last_mouse: (0.0, 0.0),
            distance: 10.0,
            yaw: 0.0,
            pitch: 0.0,
        }
    }

    pub fn handle_mouse_input(&mut self, state: ElementState, position: (f64, f64)) {
        match state {
            ElementState::Pressed => {
                self.is_dragging = true;
                self.last_mouse = position;
            }
            ElementState::Released => self.is_dragging = false,
        }
    }

    pub fn handle_mouse_move(&mut self, position: (f64, f64)) {
        if self.is_dragging {
            let dx = (position.0 - self.last_mouse.0) * 0.005;
            let dy = (position.1 - self.last_mouse.1) * 0.005;
            
            self.yaw -= dx as f32;
            self.pitch -= dy as f32;
            self.pitch = self.pitch.clamp(-1.5, 1.5); // Ограничение по вертикали
            
            self.update_eye();
            self.last_mouse = position;
        }
    }

    pub fn handle_scroll(&mut self, delta: MouseScrollDelta) {
        let scroll_speed = 0.5;
        match delta {
            MouseScrollDelta::LineDelta(_, y) => self.distance -= y * scroll_speed,
            MouseScrollDelta::PixelDelta(pos) => self.distance -= pos.y as f32 * 0.005,
        }
        self.distance = self.distance.max(0.1);
        self.update_eye();
    }

    fn update_eye(&mut self) {
        self.eye.x = self.target.x + self.distance * self.yaw.cos() * self.pitch.cos();
        self.eye.y = self.target.y + self.distance * self.pitch.sin();
        self.eye.z = self.target.z + self.distance * self.yaw.sin() * self.pitch.cos();
    }

    pub fn build_view_projection_matrix(&self) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye, self.target, Vec3::Y);
        let proj = Mat4::perspective_rh(self.fovy, self.aspect, self.znear, self.zfar);
        proj * view
    }
}