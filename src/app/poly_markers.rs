use glam::{Vec3, Mat4, Vec4};
use egui::{Pos2, Color32, Painter};

pub fn draw_poly_markers(
    painter: &Painter,
    pts: &[Vec3],
    view_proj: &[[f32; 4]; 4],
    screen_size: [f32; 2],
    color: Color32,
) {
    let vp = Mat4::from_cols_array_2d(view_proj);
    let mut last_drawn: Option<Pos2> = None;
    
    for &p in pts {
        let clip = vp * Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w > 0.0 {
            let px = (clip.x / clip.w * 0.5 + 0.5) * screen_size[0];
            let py = (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * screen_size[1];
            let pos = Pos2::new(px, py);
            
            // Проверка: не рисовать, если ближе 10 пикселей к предыдущей нарисованной
            let draw = match last_drawn {
                Some(lp) => pos.distance(lp) >= 10.0,
                None => true,
            };
            
            if draw {
                painter.circle_filled(pos, 3.0, color); // Микросфера 3 пикселя
                last_drawn = Some(pos);
            }
        }
    }
}