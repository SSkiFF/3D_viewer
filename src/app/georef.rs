//! Привязка облака точек по опорным (контрольным) точкам.
//! Расчёт 3D-трансформации: Helmert / Kabsch (Horn, кватернионы).

use glam::DVec3;
use std::path::Path;
use std::sync::mpsc;

use crate::data::point_cloud::{CadLine, CadText, Point};
use crate::task_guard::TaskCtx;

#[derive(Clone, Debug)]
pub struct GeoPoint {
    pub name: String,
    pub target: [f64; 3],
    pub cloud: [f64; 3],
    pub has_cloud: bool,
    pub has_target: bool,
    pub error: f64,
}

impl GeoPoint {
    fn new(n: usize) -> Self {
        Self {
            name: format!("Т{}", n),
            target: [0.0; 3],
            cloud: [0.0; 3],
            has_cloud: false,
            has_target: false,
            error: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Fit {
    pub rot: [[f64; 3]; 3],
    pub trans: [f64; 3],
    pub scale: f64,
    pub errors: Vec<f64>,
    pub rmse: f64,
    pub max_err: f64,
}

impl Fit {
    /// Все параметры конечны (защита от NaN/inf в облаке).
    pub fn is_valid(&self) -> bool {
        self.scale.is_finite()
            && self.scale.abs() > 1e-12
            && self.trans.iter().all(|v| v.is_finite())
            && self.rot.iter().flatten().all(|v| v.is_finite())
            && self.rmse.is_finite()
    }

    /// Обратное преобразование: p = M⁻¹ (q - t), где M = scale * rot.
    /// Нужно для безопасного отката привязки без копий облака в памяти.
    pub fn apply_inverse(&self, q: [f64; 3]) -> [f64; 3] {
        let s = if self.scale.abs() > 1e-12 { self.scale } else { 1.0 };
        let r = &self.rot;
        let m = [
            [s * r[0][0], s * r[0][1], s * r[0][2]],
            [s * r[1][0], s * r[1][1], s * r[1][2]],
            [s * r[2][0], s * r[2][1], s * r[2][2]],
        ];
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        if det.abs() < 1e-15 {
            return q;
        }
        let id = 1.0 / det;
        let inv = [
            [
                (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * id,
                (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * id,
                (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * id,
            ],
            [
                (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * id,
                (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * id,
                (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * id,
            ],
            [
                (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * id,
                (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * id,
                (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * id,
            ],
        ];
        let d = [q[0] - self.trans[0], q[1] - self.trans[1], q[2] - self.trans[2]];
        [
            inv[0][0] * d[0] + inv[0][1] * d[1] + inv[0][2] * d[2],
            inv[1][0] * d[0] + inv[1][1] * d[1] + inv[1][2] * d[2],
            inv[2][0] * d[0] + inv[2][1] * d[1] + inv[2][2] * d[2],
        ]
    }

    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let r = &self.rot;
        let s = self.scale;
        [
            s * (r[0][0] * p[0] + r[0][1] * p[1] + r[0][2] * p[2]) + self.trans[0],
            s * (r[1][0] * p[0] + r[1][1] * p[1] + r[1][2] * p[2]) + self.trans[1],
            s * (r[2][0] * p[0] + r[2][1] * p[1] + r[2][2] * p[2]) + self.trans[2],
        ]
    }
}

/// Снапшот привязки: только параметры для точного обратного преобразования,
/// без копий облака (копия большого облака вызывала OOM и вылет).
#[derive(Clone)]
struct Snapshot {
    fit: Fit,
    anchor: DVec3,
    idx: usize,
}

/// Результат фоновой трансформации облака.
pub struct GeorefJobResult {
    pub idx: usize,
    pub points: Vec<Point>,
    pub lines: Vec<CadLine>,
    pub texts: Vec<CadText>,
    /// Трансформация доведена до конца (не отменена).
    pub applied: bool,
    pub cancelled: bool,
    /// Обратное преобразование (кнопка «Сбросить»).
    pub inverse: bool,
    /// Новый якорь сцены.
    pub anchor: DVec3,
    pub rmse: f64,
    pub scale: f64,
}

/// Размер чанка при пересчёте точек: меньше пик по памяти, чаще прогресс.
const GEO_CHUNK: usize = 65_536;

#[allow(clippy::too_many_arguments)]
fn spawn_georef_job(
    idx: usize,
    fit: Fit,
    inverse: bool,
    origin: DVec3,
    anchor: DVec3,
    mut points: Vec<Point>,
    mut lines: Vec<CadLine>,
    mut texts: Vec<CadText>,
    ctx: TaskCtx,
    tx: mpsc::Sender<GeorefJobResult>,
) {
    std::thread::spawn(move || {
        let forward = |p: [f64; 3]| if inverse { fit.apply_inverse(p) } else { fit.apply(p) };
        let backward = |p: [f64; 3]| if inverse { fit.apply(p) } else { fit.apply_inverse(p) };
        let map_pt = |p: [f32; 3], f: &dyn Fn([f64; 3]) -> [f64; 3]| -> [f32; 3] {
            let w = origin + DVec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
            let t = DVec3::from(f(w.to_array())) - origin;
            if t.is_finite() {
                [t.x as f32, t.y as f32, t.z as f32]
            } else {
                p
            }
        };
        let total = points.len().max(1);
        let mut processed = 0usize;
        let mut cancelled = false;
        for chunk in points.chunks_mut(GEO_CHUNK) {
            if ctx.is_cancelled() {
                cancelled = true;
                break;
            }
            for p in chunk.iter_mut() {
                p.position = map_pt(p.position, &forward);
            }
            processed += chunk.len();
            // 0..85% — пересчёт точек.
            ctx.set(((processed * 85) / total).min(85) as u8);
        }
        if cancelled {
            // Откат уже пересчитанных точек: облако остаётся исходным.
            for p in points[..processed].iter_mut() {
                p.position = map_pt(p.position, &backward);
            }
            ctx.set(100);
        } else {
            for l in &mut lines {
                l.start = map_pt(l.start, &forward);
                l.end = map_pt(l.end, &forward);
            }
            for t in &mut texts {
                t.position = map_pt(t.position, &forward);
                let k = if inverse { 1.0 / fit.scale.max(1e-9) } else { fit.scale };
                t.height = (t.height as f64 * k) as f32;
            }
            // 85..95% — линии, подписи, подготовка габаритов.
            ctx.set(90);
            ctx.set(95);
        }
        let _ = tx.send(GeorefJobResult {
            idx,
            points,
            lines,
            texts,
            applied: !cancelled,
            cancelled,
            inverse,
            anchor,
            rmse: fit.rmse,
            scale: fit.scale,
        });
        ctx.set(100);
    });
}

pub struct GeorefState {
    pub open: bool,
    pub points: Vec<GeoPoint>,
    pub active: usize,
    pub use_scale: bool,
    /// Учитывать Z: false — плановая привязка X, Y (Z сдвигается единой константой).
    pub use_z: bool,
    pub picking: bool,
    /// Какой набор точек пишется кликом: false — определяемые (облако), true — целевые.
    pub pick_target: bool,
    /// Привязка к вершинам/углам объектов DWG/DXF и точкам облака.
    pub snap: bool,
    /// Радиус привязки на экране, пиксели.
    pub snap_radius: f32,
    pub fit: Option<Fit>,
    dirty: bool,
    pub status: String,
    snapshot: Option<Snapshot>,
    /// Снапшот, который станет активным только после успешного применения
    /// (при отмене не сохраняем, чтобы «Сбросить» не испортил облако).
    pending_snapshot: Option<Snapshot>,
    pub applied: bool,
}

impl Default for GeorefState {
    fn default() -> Self {
        Self {
            open: false,
            points: vec![GeoPoint::new(1)],
            active: 0,
            use_scale: true,
            use_z: false,
            picking: true,
            pick_target: false,
            snap: true,
            snap_radius: 16.0,
            fit: None,
            dirty: true,
            status: String::new(),
            snapshot: None,
            pending_snapshot: None,
            applied: false,
        }
    }
}

impl GeorefState {
    pub fn pairs(&self) -> Vec<([f64; 3], [f64; 3])> {
        self.points
            .iter()
            .filter(|p| p.has_cloud && p.has_target)
            .map(|p| (p.cloud, p.target))
            .collect()
    }

    pub fn set_cloud_point(&mut self, world: [f64; 3]) {
        if self.active >= self.points.len() {
            self.active = 0;
        }
        let i = self.active;
        self.points[i].cloud = world;
        self.points[i].has_cloud = true;
        self.dirty = true;
        self.advance(false);
    }

    pub fn set_target_point(&mut self, world: [f64; 3]) {
        if self.active >= self.points.len() {
            self.active = 0;
        }
        let i = self.active;
        self.points[i].target = world;
        self.points[i].has_target = true;
        self.dirty = true;
        self.advance(true);
    }

    fn advance(&mut self, target: bool) {
        let n = self.points.len();
        if n == 0 {
            return;
        }
        let start = (self.active + 1) % n;
        for k in 0..n {
            let i = (start + k) % n;
            let filled = if target {
                self.points[i].has_target
            } else {
                self.points[i].has_cloud
            };
            if !filled {
                self.active = i;
                return;
            }
        }
    }

    /// Переводит активную строку на первую незаполненную в текущем наборе.
    pub fn focus_first_unfilled(&mut self, target: bool) {
        for i in 0..self.points.len() {
            let filled = if target {
                self.points[i].has_target
            } else {
                self.points[i].has_cloud
            };
            if !filled {
                self.active = i;
                return;
            }
        }
    }

    pub fn add_point(&mut self) {
        let n = self.points.len() + 1;
        self.points.push(GeoPoint::new(n));
        self.active = n - 1;
        self.dirty = true;
    }

    pub fn remove_active(&mut self) {
        if self.points.len() <= 1 {
            self.points.clear();
            self.points.push(GeoPoint::new(1));
        } else {
            self.points.remove(self.active);
            if self.active >= self.points.len() {
                self.active = self.points.len() - 1;
            }
        }
        self.dirty = true;
    }

    pub fn swap_xy(&mut self) {
        for p in &mut self.points {
            p.target.swap(0, 1);
        }
        self.dirty = true;
    }

    /// Автоматическое сопоставление порядка определяемых и целевых точек.
    ///
    /// Ищет перестановку целевых точек с минимальным плановым СКО после
    /// жёсткого сдвига + поворота (правая ориентация, без отражения),
    /// затем переписывает целевые координаты строго напротив определяемых.
    pub fn match_order(&mut self) -> Result<f64, String> {
        let src_rows: Vec<usize> = (0..self.points.len())
            .filter(|&i| self.points[i].has_cloud)
            .collect();
        let dst_rows: Vec<usize> = (0..self.points.len())
            .filter(|&i| self.points[i].has_target)
            .collect();
        if src_rows.len() < 3 || dst_rows.len() < 3 {
            return Err("Нужно минимум 3 определяемых и 3 целевых точки".into());
        }
        let n = src_rows.len().min(dst_rows.len());
        let src: Vec<[f64; 2]> = src_rows
            .iter()
            .take(n)
            .map(|&i| [self.points[i].cloud[0], self.points[i].cloud[1]])
            .collect();
        let dst: Vec<[f64; 2]> = dst_rows
            .iter()
            .take(n)
            .map(|&i| [self.points[i].target[0], self.points[i].target[1]])
            .collect();
        let perm = best_planar_permutation(&src, &dst);
        let rmse = planar_perm_rmse(&src, &dst, &perm);
        let targets: Vec<[f64; 3]> = perm
            .iter()
            .map(|&k| self.points[dst_rows[k]].target)
            .collect();
        for &i in &dst_rows {
            self.points[i].has_target = false;
        }
        for k in 0..n {
            let row = src_rows[k];
            self.points[row].target = targets[k];
            self.points[row].has_target = true;
        }
        self.dirty = true;
        Ok(rmse)
    }

    fn recompute(&mut self) {
        // Только полностью заполненные и конечные пары: иначе fit даёт NaN/inf.
        let pairs: Vec<([f64; 3], [f64; 3])> = self
            .points
            .iter()
            .filter(|p| p.has_cloud && p.has_target)
            .filter(|p| {
                p.cloud.iter().all(|v| v.is_finite()) && p.target.iter().all(|v| v.is_finite())
            })
            .map(|p| (p.cloud, p.target))
            .collect();
        if pairs.len() < 3 {
            self.fit = None;
            self.status = format!(
                "Нужно минимум 3 полностью заполненные пары точек (сейчас {})",
                pairs.len()
            );
            for p in &mut self.points {
                p.error = 0.0;
            }
            return;
        }
        let src: Vec<[f64; 3]> = pairs.iter().map(|(a, _)| *a).collect();
        let dst: Vec<[f64; 3]> = pairs.iter().map(|(_, b)| *b).collect();
        let fitted = if self.use_z {
            fit_transform(&src, &dst, self.use_scale)
        } else {
            fit_transform_2d(&src, &dst, self.use_scale)
        };
        match fitted {
            Some(f) => {
                let mut k = 0;
                for p in &mut self.points {
                    if p.has_cloud && p.has_target {
                        p.error = f.errors.get(k).copied().unwrap_or(0.0);
                        k += 1;
                    } else {
                        p.error = 0.0;
                    }
                }
                self.fit = Some(f);
            }
            None => {
                self.fit = None;
                self.status =
                    "Точки вырождены (совпадают или лежат на одной линии) — расчёт отклонён"
                        .to_string();
            }
        }
    }
}

/// Helmert 3D: подбор масштаба, поворота и сдвига (Horn, кватернионы).
pub fn fit_transform(src: &[[f64; 3]], dst: &[[f64; 3]], use_scale: bool) -> Option<Fit> {
    let n = src.len().min(dst.len());
    if n < 3 {
        return None;
    }
    let mut cs = DVec3::ZERO;
    let mut cd = DVec3::ZERO;
    for i in 0..n {
        cs += DVec3::from(src[i]);
        cd += DVec3::from(dst[i]);
    }
    cs /= n as f64;
    cd /= n as f64;

    let mut s = [[0.0f64; 3]; 3];
    for i in 0..n {
        let a = DVec3::from(src[i]) - cs;
        let b = DVec3::from(dst[i]) - cd;
        for r in 0..3 {
            for c in 0..3 {
                s[r][c] += a[r] * b[c];
            }
        }
    }

    let (sxx, sxy, sxz) = (s[0][0], s[0][1], s[0][2]);
    let (syx, syy, syz) = (s[1][0], s[1][1], s[1][2]);
    let (szx, szy, szz) = (s[2][0], s[2][1], s[2][2]);

    let nn = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let (vals, vecs) = jacobi_eigen4(nn);
    let mut best = 0;
    for i in 1..4 {
        if vals[i] > vals[best] {
            best = i;
        }
    }
    let (w, x, y, z) = (vecs[0][best], vecs[1][best], vecs[2][best], vecs[3][best]);
    let rot = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ];

    // Вырожденность: все определяемые точки в одной точке/на линии — масштаб
    // и поворот не определены, вместо NaN возвращаем отказ.
    let mut spread = 0.0;
    for i in 0..n {
        spread += (DVec3::from(src[i]) - cs).length_squared();
    }
    if spread < 1e-12 {
        return None;
    }

    let mut num = 0.0;
    let mut den = 0.0;
    for i in 0..n {
        let a = DVec3::from(src[i]) - cs;
        let b = DVec3::from(dst[i]) - cd;
        let ra = DVec3::new(
            rot[0][0] * a.x + rot[0][1] * a.y + rot[0][2] * a.z,
            rot[1][0] * a.x + rot[1][1] * a.y + rot[1][2] * a.z,
            rot[2][0] * a.x + rot[2][1] * a.y + rot[2][2] * a.z,
        );
        num += b.dot(ra);
        den += a.length_squared();
    }
    if !num.is_finite() || !den.is_finite() || (use_scale && den.abs() < 1e-12) {
        return None;
    }
    let scale = if use_scale && den > 1e-12 { (num / den).abs().max(1e-9) } else { 1.0 };

    let rc = DVec3::new(
        rot[0][0] * cs.x + rot[0][1] * cs.y + rot[0][2] * cs.z,
        rot[1][0] * cs.x + rot[1][1] * cs.y + rot[1][2] * cs.z,
        rot[2][0] * cs.x + rot[2][1] * cs.y + rot[2][2] * cs.z,
    ) * scale;
    let trans = cd - rc;

    let mut fit = Fit {
        rot,
        trans: trans.to_array(),
        scale,
        errors: Vec::with_capacity(n),
        rmse: 0.0,
        max_err: 0.0,
    };
    let mut sum = 0.0;
    let mut max: f64 = 0.0;
    for i in 0..n {
        let p = fit.apply(src[i]);
        let d = DVec3::new(p[0] - dst[i][0], p[1] - dst[i][1], p[2] - dst[i][2]);
        let e = d.length();
        fit.errors.push(e);
        sum += e * e;
        max = max.max(e);
    }
    fit.rmse = (sum / n as f64).sqrt();
    fit.max_err = max;
    if !fit.is_valid() {
        return None;
    }
    Some(fit)
}

/// Плановая (2D) привязка: сдвиг X/Y, поворот в плоскости XY и опциональный
/// масштаб. Высота не перекашивается — ко всему облаку применяется единый
/// вертикальный сдвиг `dz` по первой паре с заданным целевым Z.
pub fn fit_transform_2d(src: &[[f64; 3]], dst: &[[f64; 3]], use_scale: bool) -> Option<Fit> {
    let n = src.len().min(dst.len());
    if n < 3 {
        return None;
    }
    let nf = n as f64;
    let (mut csx, mut csy, mut cdx, mut cdy) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        csx += src[i][0];
        csy += src[i][1];
        cdx += dst[i][0];
        cdy += dst[i][1];
    }
    csx /= nf;
    csy /= nf;
    cdx /= nf;
    cdy /= nf;

    // Комплексное произведение b * conj(a) накапливает и поворот, и масштаб.
    let (mut re, mut im, mut den) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let ax = src[i][0] - csx;
        let ay = src[i][1] - csy;
        let bx = dst[i][0] - cdx;
        let by = dst[i][1] - cdy;
        re += ax * bx + ay * by;
        im += ax * by - ay * bx;
        den += ax * ax + ay * ay;
    }
    if !den.is_finite() || den.abs() < 1e-12 || !re.is_finite() || !im.is_finite() {
        // Совпадающие точки: поворот и масштаб не определены.
        return None;
    }
    let (s, c) = im.atan2(re).sin_cos();
    let scale = if use_scale && den > 1e-12 {
        (re.hypot(im) / den).abs().max(1e-9)
    } else {
        1.0
    };

    let trans = [
        cdx - scale * (c * csx - s * csy),
        cdy - scale * (s * csx + c * csy),
        0.0,
    ];

    let mut fit = Fit {
        // rot[2][2] компенсирует масштаб: высота остаётся неизменной, кроме dz.
        rot: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0 / scale]],
        trans,
        scale,
        errors: Vec::with_capacity(n),
        rmse: 0.0,
        max_err: 0.0,
    };

    let mut dz = 0.0;
    for i in 0..n {
        if dst[i][2].abs() > 0.0 {
            dz = dst[i][2] - src[i][2];
            break;
        }
    }
    fit.trans[2] = dz;

    let mut sum = 0.0;
    let mut max: f64 = 0.0;
    for i in 0..n {
        let p = fit.apply(src[i]);
        let e = (p[0] - dst[i][0]).hypot(p[1] - dst[i][1]);
        fit.errors.push(e);
        sum += e * e;
        max = max.max(e);
    }
    fit.rmse = (sum / nf).sqrt();
    fit.max_err = max;
    if !fit.is_valid() {
        return None;
    }
    Some(fit)
}

/// Центроид набора плановых точек.
fn centroid(p: &[[f64; 2]]) -> (f64, f64) {
    let n = p.len().max(1) as f64;
    let (mut sx, mut sy) = (0.0, 0.0);
    for q in p {
        sx += q[0];
        sy += q[1];
    }
    (sx / n, sy / n)
}

fn dist2(p: [f64; 2], c: (f64, f64)) -> f64 {
    (p[0] - c.0).hypot(p[1] - c.1)
}

/// СКО планового жёсткого совмещения (сдвиг + поворот без отражения и масштаба)
/// для заданной перестановки целевых точек.
fn planar_perm_rmse(src: &[[f64; 2]], dst: &[[f64; 2]], perm: &[usize]) -> f64 {
    let n = src.len().min(dst.len()).min(perm.len());
    if n < 2 {
        return f64::INFINITY;
    }
    let nf = n as f64;
    let (mut csx, mut csy, mut cdx, mut cdy) = (0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        csx += src[i][0];
        csy += src[i][1];
        let d = dst[perm[i]];
        cdx += d[0];
        cdy += d[1];
    }
    csx /= nf;
    csy /= nf;
    cdx /= nf;
    cdy /= nf;
    let (mut dot, mut cross) = (0.0, 0.0);
    for i in 0..n {
        let ax = src[i][0] - csx;
        let ay = src[i][1] - csy;
        let d = dst[perm[i]];
        let bx = d[0] - cdx;
        let by = d[1] - cdy;
        dot += ax * bx + ay * by;
        cross += ax * by - ay * bx;
    }
    let (s, c) = cross.atan2(dot).sin_cos();
    let tx = cdx - (c * csx - s * csy);
    let ty = cdy - (s * csx + c * csy);
    let mut sum = 0.0;
    for i in 0..n {
        let x = c * src[i][0] - s * src[i][1] + tx;
        let y = s * src[i][0] + c * src[i][1] + ty;
        let d = dst[perm[i]];
        sum += (x - d[0]).powi(2) + (y - d[1]).powi(2);
    }
    (sum / nf).sqrt()
}

/// Все перестановки (Heap) — до 8 точек; иначе жадный поиск + 2-opt.
fn best_planar_permutation(src: &[[f64; 2]], dst: &[[f64; 2]]) -> Vec<usize> {
    let n = src.len().min(dst.len());
    if n == 0 {
        return Vec::new();
    }
    if n <= 8 {
        let mut best = f64::INFINITY;
        let mut best_perm: Vec<usize> = (0..n).collect();
        let mut cur: Vec<usize> = (0..n).collect();
        heap_permute(n, &mut cur, &mut |p: &[usize]| {
            let cost = planar_perm_rmse(src, dst, p);
            if cost < best {
                best = cost;
                best_perm.clear();
                best_perm.extend_from_slice(p);
            }
        });
        return best_perm;
    }
    let c_src = centroid(src);
    let c_dst = centroid(dst);
    let mut si: Vec<usize> = (0..n).collect();
    let mut di: Vec<usize> = (0..n).collect();
    si.sort_by(|&a, &b| {
        dist2(src[a], c_src)
            .partial_cmp(&dist2(src[b], c_src))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    di.sort_by(|&a, &b| {
        dist2(dst[a], c_dst)
            .partial_cmp(&dist2(dst[b], c_dst))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut perm = vec![0usize; n];
    for k in 0..n {
        perm[si[k]] = di[k];
    }
    let mut best = planar_perm_rmse(src, dst, &perm);
    let mut improved = true;
    let mut guard = 0;
    while improved && guard < 32 {
        improved = false;
        guard += 1;
        for i in 0..n {
            for j in (i + 1)..n {
                perm.swap(i, j);
                let cost = planar_perm_rmse(src, dst, &perm);
                if cost + 1e-12 < best {
                    best = cost;
                    improved = true;
                } else {
                    perm.swap(i, j);
                }
            }
        }
    }
    perm
}

fn heap_permute(n: usize, a: &mut Vec<usize>, f: &mut dyn FnMut(&[usize])) {
    fn rec(k: usize, a: &mut Vec<usize>, f: &mut dyn FnMut(&[usize])) {
        if k <= 1 {
            f(a);
            return;
        }
        for i in 0..k {
            rec(k - 1, a, f);
            if k % 2 == 0 {
                a.swap(i, k - 1);
            } else {
                a.swap(0, k - 1);
            }
        }
    }
    if n == 0 {
        return;
    }
    rec(n, a, f);
}

/// Собственные числа/векторы симметричной матрицы 4×4 (метод Якоби).
fn jacobi_eigen4(mut a: [[f64; 4]; 4]) -> ([f64; 4], [[f64; 4]; 4]) {
    let mut v = [[0.0f64; 4]; 4];
    for i in 0..4 {
        v[i][i] = 1.0;
    }
    for _ in 0..64 {
        let mut off = 0.0;
        for p in 0..4 {
            for q in (p + 1)..4 {
                off += a[p][q] * a[p][q];
            }
        }
        if off < 1e-24 {
            break;
        }
        for p in 0..4 {
            for q in (p + 1)..4 {
                if a[p][q].abs() < 1e-18 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..4 {
                    let akp = a[k][p];
                    let akq = a[k][q];
                    a[k][p] = c * akp - s * akq;
                    a[k][q] = s * akp + c * akq;
                }
                for k in 0..4 {
                    let apk = a[p][k];
                    let aqk = a[q][k];
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for k in 0..4 {
                    let vkp = v[k][p];
                    let vkq = v[k][q];
                    v[k][p] = c * vkp - s * vkq;
                    v[k][q] = s * vkp + c * vkq;
                }
            }
        }
    }
    ([a[0][0], a[1][1], a[2][2], a[3][3]], v)
}

// ===========================================================================
// Загрузка координат из файлов
// ===========================================================================
pub fn load_points_from_file(path: &Path) -> Result<Vec<(String, [f64; 3])>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Не удалось прочитать файл: {}", e))?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_xml = ext == "xml" || text.trim_start().starts_with('<') || text.contains("<Ordinate");
    let pts = if is_xml { parse_xml(&text) } else { parse_txt(&text) };
    if pts.is_empty() {
        return Err("В файле не найдено ни одной точки с координатами X/Y".into());
    }
    Ok(pts)
}

fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = tag.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && !chars[i].is_ascii_alphabetic() {
            i += 1;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == ':' || chars[i] == '-') {
            i += 1;
        }
        if start == i {
            break;
        }
        let name: String = chars[start..i].iter().collect();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || chars[i] != '=' {
            continue;
        }
        i += 1;
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let quote = chars[i];
        if quote == '"' || quote == '\'' {
            i += 1;
            let vstart = i;
            while i < chars.len() && chars[i] != quote {
                i += 1;
            }
            let value: String = chars[vstart..i].iter().collect();
            out.push((name, value));
            i += 1;
        }
    }
    out
}

fn parse_xml(text: &str) -> Vec<(String, [f64; 3])> {
    let mut pts = Vec::new();
    let mut rest = text;
    let mut n = 0usize;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        if tag.starts_with('?') || tag.starts_with('!') || tag.starts_with('/') {
            continue;
        }
        let name_end = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        if !(name.ends_with("ordinate") || name.ends_with("point") || name == "coord") {
            continue;
        }
        let attrs = parse_attrs(tag);
        let get = |keys: &[&str]| -> Option<f64> {
            attrs
                .iter()
                .find(|(k, _)| keys.iter().any(|key| k.eq_ignore_ascii_case(key)))
                .and_then(|(_, v)| v.replace(',', ".").trim().parse::<f64>().ok())
        };
        let (Some(x), Some(y)) = (get(&["X"]), get(&["Y"])) else { continue };
        let z = get(&["Z"]).unwrap_or(0.0);
        let name = attrs
            .iter()
            .find(|(k, _)| {
                ["Num", "N", "Name", "PointNumber", "OrdinateNum"]
                    .iter()
                    .any(|key| k.eq_ignore_ascii_case(key))
            })
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| {
                n += 1;
                format!("P{}", n)
            });
        pts.push((name, [x, y, z]));
    }
    pts
}

fn parse_txt(text: &str) -> Vec<(String, [f64; 3])> {
    let mut pts = Vec::new();
    for (li, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let sep = if line.contains(';') {
            ';'
        } else if line.contains('\t') {
            '\t'
        } else if line.contains(' ') {
            ' '
        } else {
            ','
        };
        let tokens: Vec<String> = line
            .split(sep)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        let mut nums: Vec<f64> = Vec::new();
        let mut name: Option<String> = None;
        for (k, t) in tokens.iter().enumerate() {
            let norm = t.replace(',', ".");
            match norm.parse::<f64>() {
                Ok(v) => nums.push(v),
                Err(_) => {
                    if k == 0 {
                        name = Some(t.clone());
                    }
                }
            }
        }
        if nums.len() < 2 {
            continue;
        }
        let z = if nums.len() >= 3 { nums[2] } else { 0.0 };
        let name = name.unwrap_or_else(|| format!("P{}", li + 1));
        pts.push((name, [nums[0], nums[1], z]));
    }
    pts
}

// ===========================================================================
// Интеграция с приложением
// ===========================================================================
impl crate::app::App {
    pub fn open_georef(&mut self) {
        if self.license.is_locked() {
            self.say("Доступно после активации");
            return;
        }
        if self.georef.points.is_empty() {
            self.georef.points.push(GeoPoint::new(1));
        }
        self.georef.open = true;
        self.georef.dirty = true;
    }

    pub fn georef_load_file(&mut self) {
        let Some(path) = crate::platform_io::FileDialog::new()
            .add_filter("XML Росреестра", &["xml"])
            .add_filter("Текст / CSV", &["txt", "csv"])
            .add_filter("Все файлы", &["*"])
            .pick_file()
        else {
            return;
        };
        match load_points_from_file(&path) {
            Ok(pts) => {
                self.georef.points.clear();
                for (i, (name, t)) in pts.into_iter().enumerate() {
                    let mut p = GeoPoint::new(i + 1);
                    p.name = name;
                    p.target = t;
                    p.has_target = true;
                    self.georef.points.push(p);
                }
                if self.georef.points.is_empty() {
                    self.georef.points.push(GeoPoint::new(1));
                }
                self.georef.active = 0;
                self.georef.dirty = true;
                self.say(format!("Загружено точек: {}", self.georef.points.len()));
            }
            Err(e) => self.say(format!("Ошибка файла: {}", e)),
        }
    }

    /// Запускает фоновое применение трансформации (без копий облака, с прогрессом).
    pub fn georef_apply(&mut self) {
        if self.georef_job_rx.is_some() || self.task.active {
            self.say("Дождитесь завершения текущей операции…");
            return;
        }
        // Валидация: только полные пары с конечными координатами.
        let pairs: Vec<([f64; 3], [f64; 3])> = self
            .georef
            .points
            .iter()
            .filter(|p| p.has_cloud && p.has_target)
            .filter(|p| {
                p.cloud.iter().all(|v| v.is_finite()) && p.target.iter().all(|v| v.is_finite())
            })
            .map(|p| (p.cloud, p.target))
            .collect();
        if pairs.len() < 3 {
            self.georef.fit = None;
            self.georef.status = format!(
                "Нужно минимум 3 полностью заполненные пары точек (сейчас {})",
                pairs.len()
            );
            self.say("Привязка не применена: нужно минимум 3 корректные пары точек");
            return;
        }
        let Some(fit) = self.georef.fit.clone().filter(|f| f.is_valid()) else {
            self.georef.status =
                "Трансформация вырождена (совпадающие/коллинеарные точки) — привязка отклонена"
                    .to_string();
            self.say("Привязка не применена: точки вырождены, масштаб/поворот не определены");
            return;
        };
        let idx = self.active;
        if idx >= self.clouds.len() || idx >= self.full.len() {
            self.say("Нет активного облака");
            return;
        }
        if self.clouds[idx].points.is_empty() && self.clouds[idx].lines.is_empty() {
            self.say("Активный объект не содержит точек");
            return;
        }

        let origin = {
            let c = &self.clouds[idx];
            DVec3::new(c.origin[0], c.origin[1], c.origin[2])
        };
        let center_local = {
            let c = &self.clouds[idx];
            DVec3::new(
                (c.bounds_min.x as f64 + c.bounds_max.x as f64) * 0.5,
                (c.bounds_min.y as f64 + c.bounds_max.y as f64) * 0.5,
                (c.bounds_min.z as f64 + c.bounds_max.z as f64) * 0.5,
            )
        };
        let new_anchor = DVec3::from(fit.apply((origin + center_local).to_array()));
        if !new_anchor.is_finite() {
            self.georef.status = "Расчёт дал NaN — привязка отклонена".to_string();
            self.say("Привязка не применена: получены некорректные координаты");
            return;
        }
        // Снапшот без копий облака: только параметры для обратного преобразования.
        // Активируется лишь после успешного завершения (при отмене — отбрасывается).
        if self.georef.snapshot.is_none() && self.georef.pending_snapshot.is_none() {
            self.georef.pending_snapshot = Some(Snapshot {
                fit: fit.clone(),
                anchor: DVec3::from(self.real_offset()),
                idx,
            });
        }
        self.start_georef_job(idx, fit, false, origin, new_anchor, "Применение привязки");
        self.georef.status = "Применение привязки: 0%".to_string();
    }

    /// Применена ли привязка (есть параметры для обратного преобразования).
    pub fn georef_can_reset(&self) -> bool {
        self.georef.snapshot.is_some()
    }

    /// Сброс привязки: обратное преобразование в фоне (без копий облака).
    pub fn georef_reset(&mut self) {
        if self.georef_job_rx.is_some() || self.task.active {
            self.say("Дождитесь завершения текущей операции…");
            return;
        }
        let Some(snap) = self.georef.snapshot.clone() else {
            self.say("Нет применённой трансформации");
            return;
        };
        let idx = snap.idx;
        if idx >= self.full.len() || idx >= self.clouds.len() {
            self.say("Облако не найдено");
            return;
        }
        if !snap.fit.is_valid() {
            self.say("Откат невозможен: параметры трансформации некорректны");
            return;
        }
        let origin = {
            let c = &self.clouds[idx];
            DVec3::new(c.origin[0], c.origin[1], c.origin[2])
        };
        self.start_georef_job(idx, snap.fit, true, origin, snap.anchor, "Отмена привязки");
        self.georef.status = "Отмена привязки: 0%".to_string();
    }

    /// Запуск фонового пересчёта облака: данные уходят в поток, копий не создаём.
    fn start_georef_job(
        &mut self,
        idx: usize,
        fit: Fit,
        inverse: bool,
        origin: DVec3,
        anchor: DVec3,
        label: &str,
    ) {
        let Some(full) = self.full.get_mut(idx) else { return; };
        let points = std::mem::take(&mut full.points);
        let lines = std::mem::take(&mut full.lines);
        let texts = std::mem::take(&mut full.texts);
        let ctx = self.task.begin(format!("{label}…"));
        if let Some(c) = &self.egui_ctx {
            ctx.attach_repaint(c.clone());
        }
        let (tx, rx) = mpsc::channel();
        self.georef_job_rx = Some(rx);
        spawn_georef_job(idx, fit, inverse, origin, anchor, points, lines, texts, ctx, tx);
    }

    /// Приём результата фоновой трансформации (вызывается каждый кадр).
    pub fn poll_georef_apply(&mut self) {
        let Some(rx) = self.georef_job_rx.take() else { return; };
        match rx.try_recv() {
            Ok(res) => {
                self.task.finish();
                self.georef_job_rx = None;
                let idx = res.idx;
                if let Some(full) = self.full.get_mut(idx) {
                    full.points = res.points;
                    full.lines = res.lines;
                    full.texts = res.texts;
                    full.recalc_bounds();
                }
                if res.applied {
                    self.global_offset = Some(res.anchor);
                    for i in 0..self.clouds.len() {
                        crate::app::App::rebase_cloud(&mut self.clouds[i], res.anchor);
                        if i < self.full.len() {
                            crate::app::App::rebase_cloud(&mut self.full[i], res.anchor);
                        }
                        self.clouds[i].build_octree();
                    }
                    if res.inverse {
                        self.georef.snapshot = None;
                    }
                }
                // Габариты не должны содержать inf/NaN (иначе «Z = inf» в свойствах).
                if let Some(full) = self.full.get_mut(idx) {
                    let mut mn = full.bounds_min;
                    let mut mx = full.bounds_max;
                    for a in 0..3 {
                        if !mn[a].is_finite() {
                            mn[a] = 0.0;
                        }
                        if !mx[a].is_finite() {
                            mx[a] = 0.0;
                        }
                        if mx[a] < mn[a] {
                            mx[a] = mn[a];
                        }
                    }
                    full.bounds_min = mn;
                    full.bounds_max = mx;
                }
                if idx < self.clouds.len() {
                    self.active = idx;
                    self.rebuild_display();
                }
                self.georef.applied = !res.inverse && res.applied;
                self.georef.dirty = true;
                self.cloud_dirty = true;
                self.replan_all = true;
                self.hist_key = (usize::MAX, 0);
                self.view_cmd = Some(crate::app::ViewCmd::Fit);
                if res.cancelled {
                    self.georef.pending_snapshot = None;
                    self.georef.status = "Отменено — облако не изменено".to_string();
                    self.say("Применение привязки отменено, облако не изменено");
                } else if res.inverse {
                    self.georef.pending_snapshot = None;
                    self.georef.status = "Привязка сброшена".to_string();
                    self.say("Привязка сброшена — координаты восстановлены");
                } else {
                    if self.georef.snapshot.is_none() {
                        self.georef.snapshot = self.georef.pending_snapshot.take();
                    } else {
                        self.georef.pending_snapshot = None;
                    }
                    self.record_georef_undo("Привязка по точкам");
                    self.georef.status = format!("Применено (СКО {:.4})", res.rmse);
                    self.say(format!(
                        "Трансформация применена (СКО {:.3}, масштаб {:.6})",
                        res.rmse, res.scale
                    ));
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.georef_job_rx = Some(rx);
                let p = self.task.ctx.get();
                let label = if self.task.label.contains("Отмена") {
                    "Отмена привязки"
                } else {
                    "Применение привязки"
                };
                self.georef.status = format!("{label}: {p}%");
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.task.finish();
                self.georef_job_rx = None;
                self.georef.status = "Операция прервана".to_string();
            }
        }
    }
}

// ===========================================================================
// Окно привязки
// ===========================================================================
pub fn show(app: &mut crate::app::App, ctx: &egui::Context) {
    if !app.georef.open {
        return;
    }
    if app.georef.dirty {
        app.georef.recompute();
        app.georef.dirty = false;
    }
    draw_markers(app, ctx);

    let mut open = app.georef.open;
    egui::Window::new("📍 Привязка по точкам")
        .open(&mut open)
        .default_pos([40.0, 90.0])
        .default_width(720.0)
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("📂 Загрузить файл").on_hover_text("XML Росреестра (КПТ/ЕГРН) или TXT/CSV").clicked() {
                    app.georef_load_file();
                }
                if ui.button("+ Точка").clicked() {
                    app.georef.add_point();
                }
                if ui.button("🗑 Удалить").clicked() {
                    app.georef.remove_active();
                }
                if ui.button("⇄ Поменять X и Y местами").on_hover_text("Геодезические координаты → математические").clicked() {
                    app.georef.swap_xy();
                }
                ui.checkbox(&mut app.georef.use_scale, "Учитывать масштаб")
                    .on_hover_text("Выкл — только сдвиг и поворот");
                let mut use_z = app.georef.use_z;
                if ui
                    .checkbox(&mut use_z, "Учитывать Z")
                    .on_hover_text("Вкл — 3D-привязка по высоте. Выкл — плановая привязка X, Y")
                    .changed()
                {
                    app.georef.use_z = use_z;
                    app.georef.dirty = true;
                }
                let mut pick = app.georef.picking;
                if ui.checkbox(&mut pick, "🖱 Указывать кликом").changed() {
                    app.georef.picking = pick;
                }
                let mut snap = app.georef.snap;
                if ui
                    .checkbox(&mut snap, "Привязка к объектам (вершины/углы)")
                    .on_hover_text("Магнит к вершинам линий DWG/DXF и точкам облака")
                    .changed()
                {
                    app.georef.snap = snap;
                }
            });
            ui.separator();

            let w_num = 28.0;
            let w_name = 260.0;
            let cw = 104.0;
            let w_err = 62.0;
            let row_h = 20.0;
            let use_z = app.georef.use_z;
            let mut changed = false;
            let mut pick_src = !app.georef.pick_target;
            let mut pick_dst = app.georef.pick_target;

            egui::ScrollArea::vertical()
                .id_source("georef_src_scroll")
                .max_height(190.0)
                .show(ui, |ui| {
                    egui::Grid::new("georef_src")
                        .striped(true)
                        .min_col_width(0.0)
                        .show(ui, |ui| {
                            // Заголовок таблицы — он же переключатель активного набора.
                            if ui
                                .add_sized([w_num, row_h], egui::Checkbox::new(&mut pick_src, ""))
                                .on_hover_text("Клики по сцене пишутся в определяемые точки (облако)")
                                .clicked()
                            {
                                app.georef.pick_target = false;
                                app.georef.focus_first_unfilled(false);
                            }
                            ui.add_sized(
                                [w_name, row_h],
                                egui::Label::new(
                                    egui::RichText::new("1. Определяемые точки (облако)").strong(),
                                ),
                            );
                            for h in ["X", "Y"] {
                                ui.add_sized(
                                    [cw, row_h],
                                    egui::Label::new(egui::RichText::new(h).strong()),
                                );
                            }
                            if use_z {
                                ui.add_sized(
                                    [cw, row_h],
                                    egui::Label::new(egui::RichText::new("Z").strong()),
                                );
                            }
                            ui.add_sized(
                                [w_err, row_h],
                                egui::Label::new(egui::RichText::new("Δ").strong()),
                            );
                            ui.end_row();
                            for i in 0..app.georef.points.len() {
                                let active = app.georef.active == i;
                                if ui
                                    .add_sized(
                                        [w_num, row_h],
                                        egui::SelectableLabel::new(active, format!("{}", i + 1)),
                                    )
                                    .clicked()
                                {
                                    app.georef.active = i;
                                }
                                {
                                    let p = &mut app.georef.points[i];
                                    ui.add_sized(
                                        [w_name, row_h],
                                        egui::TextEdit::singleline(&mut p.name),
                                    );
                                    let axes = if use_z { 3 } else { 2 };
                                    for k in 0..axes {
                                        if ui
                                            .add_sized(
                                                [cw, row_h],
                                                egui::DragValue::new(&mut p.cloud[k])
                                                    .speed(0.01)
                                                    .max_decimals(4),
                                            )
                                            .changed()
                                        {
                                            p.has_cloud = true;
                                            changed = true;
                                        }
                                    }
                                    let err = if p.has_cloud {
                                        format!("{:.4}", p.error)
                                    } else {
                                        "—".into()
                                    };
                                    ui.add_sized([w_err, row_h], egui::Label::new(err));
                                }
                                ui.end_row();
                            }
                        });
                });

            ui.separator();
            egui::ScrollArea::vertical()
                .id_source("georef_dst_scroll")
                .max_height(190.0)
                .show(ui, |ui| {
                    egui::Grid::new("georef_dst")
                        .striped(true)
                        .min_col_width(0.0)
                        .show(ui, |ui| {
                            if ui
                                .add_sized([w_num, row_h], egui::Checkbox::new(&mut pick_dst, ""))
                                .on_hover_text("Клики по сцене пишутся в целевые точки")
                                .clicked()
                            {
                                app.georef.pick_target = true;
                                app.georef.focus_first_unfilled(true);
                            }
                            ui.add_sized(
                                [w_name, row_h],
                                egui::Label::new(
                                    egui::RichText::new("2. Целевые точки (чертёж/эталон)")
                                        .strong(),
                                ),
                            );
                            for h in ["X", "Y"] {
                                ui.add_sized(
                                    [cw, row_h],
                                    egui::Label::new(egui::RichText::new(h).strong()),
                                );
                            }
                            if use_z {
                                ui.add_sized(
                                    [cw, row_h],
                                    egui::Label::new(egui::RichText::new("Z").strong()),
                                );
                            }
                            ui.add_sized(
                                [w_err, row_h],
                                egui::Label::new(egui::RichText::new("Δ").strong()),
                            );
                            ui.end_row();
                            for i in 0..app.georef.points.len() {
                                let active = app.georef.active == i;
                                if ui
                                    .add_sized(
                                        [w_num, row_h],
                                        egui::SelectableLabel::new(active, format!("{}", i + 1)),
                                    )
                                    .clicked()
                                {
                                    app.georef.active = i;
                                }
                                {
                                    let p = &mut app.georef.points[i];
                                    ui.add_sized(
                                        [w_name, row_h],
                                        egui::Label::new(p.name.as_str()),
                                    );
                                    let axes = if use_z { 3 } else { 2 };
                                    for k in 0..axes {
                                        if ui
                                            .add_sized(
                                                [cw, row_h],
                                                egui::DragValue::new(&mut p.target[k])
                                                    .speed(0.01)
                                                    .max_decimals(4),
                                            )
                                            .changed()
                                        {
                                            p.has_target = true;
                                            changed = true;
                                        }
                                    }
                                    let err = if p.has_target {
                                        format!("{:.4}", p.error)
                                    } else {
                                        "—".into()
                                    };
                                    ui.add_sized([w_err, row_h], egui::Label::new(err));
                                }
                                ui.end_row();
                            }
                        });
                });
            if changed {
                app.georef.dirty = true;
            }

            ui.separator();
            if let Some(fit) = &app.georef.fit {
                ui.label(format!("СКО (RMSE): {:.4}", fit.rmse));
                ui.label(format!("Максимальная ошибка: {:.4}", fit.max_err));
                let dev = (fit.scale - 1.0).abs();
                if dev > 0.01 {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 170, 40),
                        format!("⚠ Масштаб: {:.6} (отклонение {:.2}%)", fit.scale, dev * 100.0),
                    );
                } else {
                    ui.label(format!("Масштаб: {:.6}", fit.scale));
                }
            } else {
                ui.label("Задайте 3 и более пар точек — расчёт выполнится автоматически.");
            }
            // Компактный прогресс применения привязки прямо в окне.
            let busy = app.georef_job_rx.is_some() || app.task.active;
            if busy {
                let p = app.task.ctx.get();
                let text = if app.georef_job_rx.is_some() {
                    format!("Применение привязки: {p}%")
                } else {
                    format!("{}: {p}%", app.task.label.trim_end_matches('…'))
                };
                ui.add(
                    egui::ProgressBar::new(p as f32 / 100.0)
                        .show_percentage()
                        .text(text),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Трансформация облака в фоне… «Отмена» — внизу слева.")
                            .weak()
                            .small(),
                    );
                    if ui.small_button("✖ Отмена").clicked() {
                        app.task.ctx.cancel();
                    }
                });
            }
            ui.horizontal(|ui| {
                let can_apply = app.georef.fit.is_some() && !busy;
                if ui.add_enabled(can_apply, egui::Button::new("✅ Применить")).clicked() {
                    app.georef_apply();
                }
                if ui
                    .add_enabled(
                        app.georef.snapshot.is_some() && !busy,
                        egui::Button::new("↩ Сбросить"),
                    )
                    .clicked()
                {
                    app.georef_reset();
                }
                let n_src = app.georef.points.iter().filter(|p| p.has_cloud).count();
                let n_dst = app.georef.points.iter().filter(|p| p.has_target).count();
                if ui
                    .add_enabled(
                        n_src >= 3 && n_dst >= 3,
                        egui::Button::new("🔗 Сопоставить"),
                    )
                    .on_hover_text(
                        "Автоматически сопоставить порядок определяемых и целевых точек \
                         (минимальное плановое СКО)",
                    )
                    .clicked()
                {
                    match app.georef.match_order() {
                        Ok(rmse) => {
                            app.georef.status = format!("Сопоставлено, плановое СКО {rmse:.4} м")
                        }
                        Err(e) => app.georef.status = e,
                    }
                }
                if !app.georef.status.is_empty() {
                    ui.label(&app.georef.status);
                }
            });
            if app.georef.picking {
                let hint = if app.georef.pick_target {
                    "Режим «Целевые точки»: клик по DWG/DXF/эталону пишет целевую координату в активную строку."
                } else {
                    "Режим «Определяемые точки (облако)»: клик по облаку пишет координату облака в активную строку."
                };
                ui.label(egui::RichText::new(hint).weak().small());
            }
        });
    app.georef.open = open;
}

fn draw_markers(app: &crate::app::App, ctx: &egui::Context) {
    let mut painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("georef_labels"),
    ));
    painter.set_clip_rect(ctx.available_rect());
    let m = glam::Mat4::from_cols_array_2d(&app.view_proj);
    let ppp = ctx.pixels_per_point().max(0.1);
    let w = app.screen_size[0] / ppp;
    let h = app.screen_size[1] / ppp;
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let off = app.real_offset();
    // Та же матрица камеры и тот же global_offset, что и у рендера сцены.
    let project = |world: [f64; 3]| -> Option<egui::Pos2> {
        let local = glam::Vec4::new(
            (world[0] - off[0]) as f32,
            (world[1] - off[1]) as f32,
            (world[2] - off[2]) as f32,
            1.0,
        );
        let c = m * local;
        if c.w <= 0.0 {
            return None;
        }
        Some(egui::pos2(
            (c.x / c.w * 0.5 + 0.5) * w,
            (1.0 - (c.y / c.w * 0.5 + 0.5)) * h,
        ))
    };
    for (i, p) in app.georef.points.iter().enumerate() {
        if p.has_cloud {
            if let Some(pos) = project(p.cloud) {
                painter.circle_stroke(
                    pos,
                    8.0,
                    egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(255, 220, 60)),
                );
                painter.text(
                    pos + egui::vec2(10.0, -14.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{}. {}", i + 1, p.name),
                    egui::FontId::proportional(14.0),
                    egui::Color32::from_rgb(255, 230, 120),
                );
            }
        }
    }
    for (i, p) in app.georef.points.iter().enumerate() {
        if p.has_target {
            if let Some(pos) = project(p.target) {
                let col = egui::Color32::from_rgb(90, 220, 255);
                painter.rect_stroke(
                    egui::Rect::from_center_size(pos, egui::vec2(13.0, 13.0)),
                    1.0,
                    egui::Stroke::new(2.0_f32, col),
                );
                painter.text(
                    pos + egui::vec2(10.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    format!("{}. {}", i + 1, p.name),
                    egui::FontId::proportional(13.0),
                    col,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rot_z(deg: f64) -> [[f64; 3]; 3] {
        let (s, c) = deg.to_radians().sin_cos();
        [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
    }

    #[test]
    fn helmert_recovers_known_transform() {
        let src = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 1.0],
            [0.0, 10.0, 2.0],
            [10.0, 10.0, 3.0],
            [5.0, 2.0, 7.0],
        ];
        let r = rot_z(37.0);
        let s = 1.7;
        let t = [1_234_567.0, 6_543_210.0, 150.0];
        let dst: Vec<[f64; 3]> = src
            .iter()
            .map(|p| {
                [
                    s * (r[0][0] * p[0] + r[0][1] * p[1] + r[0][2] * p[2]) + t[0],
                    s * (r[1][0] * p[0] + r[1][1] * p[1] + r[1][2] * p[2]) + t[1],
                    s * (r[2][0] * p[0] + r[2][1] * p[1] + r[2][2] * p[2]) + t[2],
                ]
            })
            .collect();
        let fit = fit_transform(&src, &dst, true).expect("fit");
        assert!((fit.scale - s).abs() < 1e-9, "scale {}", fit.scale);
        assert!(fit.rmse < 1e-6, "rmse {}", fit.rmse);
        assert!(fit.max_err < 1e-6);
    }

    #[test]
    fn helmert_no_scale() {
        let src = [
            [0.0, 0.0, 0.0],
            [100.0, 0.0, 0.0],
            [0.0, 100.0, 0.0],
            [0.0, 0.0, 100.0],
        ];
        let dst: Vec<[f64; 3]> = src.iter().map(|p| [-p[1], p[0], p[2]]).collect();
        let fit = fit_transform(&src, &dst, false).expect("fit");
        assert!((fit.scale - 1.0).abs() < 1e-12);
        assert!(fit.rmse < 1e-6, "rmse {}", fit.rmse);
    }

    #[test]
    fn planar_fit_keeps_single_vertical_shift() {
        let src = [
            [0.0, 0.0, 10.0],
            [100.0, 0.0, 20.0],
            [0.0, 100.0, 30.0],
            [100.0, 100.0, 5.0],
        ];
        let (s, c) = 25f64.to_radians().sin_cos();
        let dst: Vec<[f64; 3]> = src
            .iter()
            .map(|p| {
                [
                    1000.0 + c * p[0] - s * p[1],
                    2000.0 + s * p[0] + c * p[1],
                    p[2] + 5.0,
                ]
            })
            .collect();
        let fit = fit_transform_2d(&src, &dst, false).expect("fit");
        assert!(fit.rmse < 1e-9, "rmse {}", fit.rmse);
        assert!((fit.scale - 1.0).abs() < 1e-12);
        // Высота не перекашивается: ко всем точкам прибавляется одна константа.
        assert!((fit.apply(src[2])[2] - 35.0).abs() < 1e-9);
    }

    #[test]
    fn parses_xml_and_txt() {
        let xml = r#"<xml><SpelementUnit><Ordinate X="12.5" Y="34,25" Z="1"/></SpelementUnit>
        <Point Num="7" X="1" Y="2"/></xml>"#;
        let pts = parse_xml(xml);
        assert_eq!(pts.len(), 2);
        assert!((pts[0].1[1] - 34.25).abs() < 1e-9);
        assert_eq!(pts[0].1[2], 1.0);
        assert_eq!(pts[1].1[2], 0.0);
        let txt = "T1 1.0 2.0 3.0\n4.5;5.5;6.5\n";
        let pts = parse_txt(txt);
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[0].0, "T1");
        assert!((pts[1].1[2] - 6.5).abs() < 1e-9);
    }
}
