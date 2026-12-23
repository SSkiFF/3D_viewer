use glam::{Mat4, Vec3, Vec4};
use crate::app::{App, SelectState};

#[derive(Clone, Debug)]
pub enum ScreenRegion {
    Frame { x0: f32, x1: f32, y0: f32, y1: f32 },
    Poly(Vec<(f32, f32)>),
}

pub fn to_screen(vp: &Mat4, p: Vec3, sw: f32, sh: f32) -> Option<(f32, f32)> {
    let clip = *vp * Vec4::new(p.x, p.y, p.z, 1.0);
    if clip.w <= 0.0 { return None; }
    Some(((clip.x / clip.w * 0.5 + 0.5) * sw, (1.0 - (clip.y / clip.w * 0.5 + 0.5)) * sh))
}

fn point_in_polygon_2d(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let n = poly.len();
    if n < 3 { return false; }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-9) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn inside_region(r: &ScreenRegion, x: f32, y: f32) -> bool {
    match r {
        ScreenRegion::Frame { x0, x1, y0, y1 } => x >= *x0 && x <= *x1 && y >= *y0 && y <= *y1,
        ScreenRegion::Poly(poly) => point_in_polygon_2d(x, y, poly),
    }
}

/// Проверка точки в мировых координатах через экранную проекцию.
pub fn inside_region_world(r: &ScreenRegion, vp: &[[f32; 4]; 4], sw: f32, sh: f32, p: [f32; 3]) -> bool {
    let vp = Mat4::from_cols_array_2d(vp);
    match to_screen(&vp, Vec3::from(p), sw, sh) {
        Some((x, y)) => inside_region(r, x, y),
        None => false,
    }
}

impl App {
    /// Экранная область текущего выделения (рамка или замкнутая полилиния).
    pub fn selection_region(&self) -> Option<ScreenRegion> {
        let vp = Mat4::from_cols_array_2d(&self.view_proj);
        let (sw, sh) = (self.screen_size[0], self.screen_size[1]);
        match &self.select_state {
            SelectState::Frame { a, b } => {
                let sa = to_screen(&vp, *a, sw, sh)?;
                let sb = to_screen(&vp, *b, sw, sh)?;
                Some(ScreenRegion::Frame {
                    x0: sa.0.min(sb.0), x1: sa.0.max(sb.0),
                    y0: sa.1.min(sb.1), y1: sa.1.max(sb.1),
                })
            }
            SelectState::Closed(pts) if pts.len() >= 3 => {
                let mut poly: Vec<(f32, f32)> = Vec::with_capacity(pts.len());
                for p in pts {
                    if let Some(s) = to_screen(&vp, *p, sw, sh) { poly.push(s); }
                }
                if poly.len() >= 3 { Some(ScreenRegion::Poly(poly)) } else { None }
            }
            _ => None,
        }
    }

    /// Экранная область выделения с запасом по краям (пиксели).
    pub fn selection_region_padded(&self, pad: f32) -> Option<ScreenRegion> {
        Some(match self.selection_region()? {
            ScreenRegion::Frame { x0, x1, y0, y1 } => ScreenRegion::Frame {
                x0: x0 - pad, x1: x1 + pad, y0: y0 - pad, y1: y1 + pad,
            },
            ScreenRegion::Poly(poly) => {
                let n = poly.len().max(1) as f32;
                let cx = poly.iter().map(|p| p.0).sum::<f32>() / n;
                let cy = poly.iter().map(|p| p.1).sum::<f32>() / n;
                ScreenRegion::Poly(poly.into_iter().map(|(x, y)| {
                    let dx = x - cx; let dy = y - cy;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len < 1e-3 { (x, y) } else {
                        let k = (len + pad) / len;
                        (cx + dx * k, cy + dy * k)
                    }
                }).collect())
            }
        })
    }

    /// Помечает треугольники preview_mesh, попавшие в текущее выделение.
    pub fn compute_selected_triangles(&mut self) {
        self.selected_triangles.clear();
        let Some(region) = self.selection_region() else {
            self.smooth_preview_dirty = true;
            return;
        };
        let (sw, sh) = (self.screen_size[0], self.screen_size[1]);
        let vp = self.view_proj;
        for (ti, t) in self.smooth_preview_mesh.iter().enumerate() {
            let c = [
                (t.a[0] + t.b[0] + t.c[0]) / 3.0,
                (t.a[1] + t.b[1] + t.c[1]) / 3.0,
                (t.a[2] + t.b[2] + t.c[2]) / 3.0,
            ];
            if inside_region_world(&region, &vp, sw, sh, c) {
                self.selected_triangles.push(ti);
            }
        }
        self.smooth_preview_dirty = true;
    }
}
