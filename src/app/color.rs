use super::*;

pub const MONO_PALETTE: [[f32; 3]; 6] = [
    [0.90, 0.90, 0.95], [0.30, 0.75, 1.00], [1.00, 0.65, 0.20],
    [0.55, 0.95, 0.45], [0.95, 0.45, 0.75], [1.00, 0.90, 0.30],
];

pub fn ramp_bgyr(t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    if t < 0.25 { let k = t / 0.25; [0.0, k, 1.0] }
    else if t < 0.5 { let k = (t - 0.25) / 0.25; [0.0, 1.0, 1.0 - k] }
    else if t < 0.75 { let k = (t - 0.5) / 0.25; [k, 1.0, 0.0] }
    else { let k = (t - 0.75) / 0.25; [1.0, 1.0 - k, 0.0] }
}

pub fn ramp_for(kind: Ramp, t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    match kind {
        Ramp::Bgyr => ramp_bgyr(t),
        Ramp::Gray => [t, t, t],
        Ramp::Thermal => {
            if t < 0.5 { let k = t / 0.5; [k, 0.0, 0.0] }
            else if t < 0.8 { let k = (t - 0.5) / 0.3; [1.0, k, 0.0] }
            else { let k = (t - 0.8) / 0.2; [1.0, 1.0, k] }
        }
        Ramp::Viridis => {
            if t < 0.25 { let k = t / 0.25; [0.267 + k * 0.05, 0.005 + k * 0.32, 0.329 + k * 0.23] }
            else if t < 0.5 { let k = (t - 0.25) / 0.25; [0.283 - k * 0.10, 0.325 + k * 0.20, 0.559 - k * 0.10] }
            else if t < 0.75 { let k = (t - 0.5) / 0.25; [0.183 + k * 0.30, 0.525 + k * 0.20, 0.459 - k * 0.20] }
            else { let k = (t - 0.75) / 0.25; [0.483 + k * 0.51, 0.725 + k * 0.19, 0.259 - k * 0.13] }
        }
    }
}

fn brighten(c: [f32; 3]) -> [f32; 3] {
    let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
    let mut o = [0.0f32; 3];
    for i in 0..3 { o[i] = ((l + (c[i] - l) * 1.7) * 1.45).clamp(0.0, 1.0); }
    o
}

impl App {
    pub(crate) fn rebuild_one(&mut self, idx: usize) {
        if idx >= self.full.len() || idx >= self.clouds.len() { return; }
        let classified = self.classified;
        let vis = self.class_visible;
        let mode = self.color_mode;
        let ramp_kind = self.ramp;
        let mc = self.mono_colors.get(idx).copied().unwrap_or([0.8, 0.8, 0.8]);
        let bright = self.brightness;
        let sat = self.saturation;

        let src = &self.full[idx];
        let zmin = src.bounds_min.z;
        let zspan = (src.bounds_max.z - zmin).max(0.001);
        let mut imax = 0.0f32;
        for p in src.points.iter() { if p.intensity > imax { imax = p.intensity; } }
        if imax <= 1e-6 { imax = 1.0; }

        let adjust = |c: [f32; 3]| -> [f32; 3] {
            let l = c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
            let mut o = [0.0f32; 3];
            for i in 0..3 {
                let s = l + (c[i] - l) * sat;
                o[i] = (s * bright).clamp(0.0, 1.0);
            }
            o
        };

        // Раскраска по классам сегментации (стены/пол/потолок/прочее) и фильтр видимости классов.
        let seg_opt = if idx == self.active { self.seg_result.take() } else { None };
        if let Some(seg) = seg_opt.as_ref() {
            let mut out: Vec<Point> = Vec::with_capacity(src.points.len());
            for (i, p) in src.points.iter().enumerate() {
                let cls = seg.classes.get(i).copied().unwrap_or(crate::segmentation::CLS_OTHER);
                let vis_ok = match cls {
                    crate::segmentation::CLS_WALL => self.seg_show_walls,
                    crate::segmentation::CLS_FLOOR => self.seg_show_floor,
                    crate::segmentation::CLS_CEILING => self.seg_show_ceiling,
                    _ => self.seg_show_other,
                };
                if !vis_ok { continue; }
                let mut c = if self.seg_color_mode {
                    if cls == crate::segmentation::CLS_WALL {
                        let wid = seg.point_wall.get(i).map(|&pi| {
                            seg.planes.get(pi as usize).map(|pl| pl.wall_id).unwrap_or(0)
                        }).unwrap_or(0);
                        if wid > 0 { crate::segmentation::wall_rgb(wid) } else { crate::segmentation::class_rgb(cls) }
                    } else {
                        crate::segmentation::class_rgb(cls)
                    }
                } else {
                    match mode {
                        ColorMode::Rgb => p.color,
                        ColorMode::Bright => brighten(p.color),
                        ColorMode::Height => ramp_for(ramp_kind, (p.position[2] - zmin) / zspan),
                        ColorMode::Intensity => ramp_for(ramp_kind, (p.intensity / imax).clamp(0.0, 1.0)),
                        ColorMode::Mono => mc,
                    }
                };
                c = adjust(c);
                out.push(Point { position: p.position, color: c, intensity: p.intensity });
            }
            let origin = src.origin;
            let d = &mut self.clouds[idx];
            d.points = out;
            d.origin = origin;
            d.recalc_bounds();
            self.cloud_dirty = true;
            return;
        }

        let mut pts: Vec<Point> = Vec::with_capacity(src.points.len());
        for (i, p) in src.points.iter().enumerate() {
            let cl = if classified { self.classes.get(i).copied().unwrap_or(3) as usize } else { 0usize };
            if classified && cl < 8 && !vis[cl] { continue; }
            let base = if classified && cl < 8 {
                classify::CLASS_COLORS[cl]
            } else {
                match mode {
                    ColorMode::Rgb => p.color,
                    ColorMode::Bright => brighten(p.color),
                    ColorMode::Height => ramp_for(ramp_kind, (p.position[2] - zmin) / zspan),
                    ColorMode::Intensity => ramp_for(ramp_kind, (p.intensity / imax).clamp(0.0, 1.0)),
                    ColorMode::Mono => mc,
                }
            };
            pts.push(Point { position: p.position, color: adjust(base), intensity: p.intensity });
        }

        let origin = src.origin;
        let d = &mut self.clouds[idx];
        d.points = pts;
        d.origin = origin;
        d.recalc_bounds();
        self.cloud_dirty = true;
    }

    pub(crate) fn rebuild_display(&mut self) {
        let i = self.active;
        self.rebuild_one(i);
    }

    pub fn recolor_all(&mut self) {
        let n = self.full.len().min(self.clouds.len());
        for i in 0..n { self.rebuild_one(i); }
        self.cloud_dirty = false;
        self.replan_all = true;
        self.applied_brightness = self.brightness;
        self.applied_saturation = self.saturation;
        self.say("Раскраска применена ко всем облакам");
    }
}