use std::collections::HashMap;
use crate::stl_walls::mesh::Tri;

/// Сглаживание Таубина (λ/μ): итерации λ (сжатие) и μ (раздутие) с μ = -λ * 1.05.
/// Убирает воксельную «лесенку», не сжимая форму (в отличие от лапласова сжатия).
/// `iters` — число шагов пары λ+μ (1..10).
pub fn taubin_smooth(tris: &[Tri], iters: usize) -> Vec<Tri> {
    if tris.is_empty() { return Vec::new(); }
    // Строим сварку вершин: ключ — квантованные координаты (1e-5 мм).
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut indices: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    let quant = |v: [f32; 3]| -> (i64, i64, i64) {
        ((v[0] as f64 * 1e5).round() as i64, (v[1] as f64 * 1e5).round() as i64, (v[2] as f64 * 1e5).round() as i64)
    };
    let mut intern = |p: [f32; 3], verts: &mut Vec<[f32; 3]>, map: &mut HashMap<(i64, i64, i64), u32>| -> u32 {
        let key = quant(p);
        if let Some(&idx) = map.get(&key) { return idx; }
        let idx = verts.len() as u32;
        verts.push(p);
        map.insert(key, idx);
        idx
    };
    for t in tris {
        let a = intern(t.a, &mut verts, &mut map);
        let b = intern(t.b, &mut verts, &mut map);
        let c = intern(t.c, &mut verts, &mut map);
        indices.push([a, b, c]);
    }
    let n = verts.len();
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for idx in &indices {
        let [a, b, c] = [idx[0] as usize, idx[1] as usize, idx[2] as usize];
        for &(x, y) in &[(a, b), (b, c), (c, a)] {
            if !adj[x].contains(&(y as u32)) { adj[x].push(y as u32); }
            if !adj[y].contains(&(x as u32)) { adj[y].push(x as u32); }
        }
    }
    let step = |verts: &mut Vec<[f32; 3]>, lambda: f32| {
        let mut next = verts.clone();
        for i in 0..n {
            if adj[i].is_empty() { continue; }
            let mut sx = 0.0f32; let mut sy = 0.0f32; let mut sz = 0.0f32;
            for &j in &adj[i] {
                let p = verts[j as usize];
                sx += p[0]; sy += p[1]; sz += p[2];
            }
            let k = adj[i].len() as f32;
            let lx = sx / k; let ly = sy / k; let lz = sz / k;
            let p = verts[i];
            next[i] = [
                p[0] + lambda * (lx - p[0]),
                p[1] + lambda * (ly - p[1]),
                p[2] + lambda * (lz - p[2]),
            ];
        }
        *verts = next;
    };
    let lambda = 0.5f32;
    let mu = -0.53f32;
    for _ in 0..iters.clamp(1, 10) {
        step(&mut verts, lambda);
        step(&mut verts, mu);
    }
    let mut out: Vec<Tri> = Vec::with_capacity(indices.len());
    for &[a, b, c] in &indices {
        out.push(Tri { a: verts[a as usize], b: verts[b as usize], c: verts[c as usize] });
    }
    out
}

/// Пересчёт внешних нормалей: разворачивает треугольники так, чтобы нормали
/// смотрели наружу от центра масс модели (для замкнутой оболочки).
pub fn ensure_outward_normals(tris: &mut [Tri]) {
    if tris.is_empty() { return; }
    let mut c = [0.0f64; 3];
    let mut cnt = 0.0f64;
    for t in tris.iter() {
        for p in [t.a, t.b, t.c] { for k in 0..3 { c[k] += p[k] as f64; } cnt += 1.0; }
    }
    for k in 0..3 { c[k] /= cnt; }
    let center = [c[0] as f32, c[1] as f32, c[2] as f32];
    for t in tris.iter_mut() {
        let u = [t.b[0] - t.a[0], t.b[1] - t.a[1], t.b[2] - t.a[2]];
        let v = [t.c[0] - t.a[0], t.c[1] - t.a[1], t.c[2] - t.a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let mid = [
            (t.a[0] + t.b[0] + t.c[0]) / 3.0 - center[0],
            (t.a[1] + t.b[1] + t.c[1]) / 3.0 - center[1],
            (t.a[2] + t.b[2] + t.c[2]) / 3.0 - center[2],
        ];
        // Если нормаль смотрит к центру — разворачиваем.
        if n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2] < 0.0 {
            std::mem::swap(&mut t.b, &mut t.c);
        }
    }
}

/// Сварка/кластеризация вершин с шагом `cell` и ремонт сетки.
/// Уменьшает число треугольников в 3-4 раза, удаляет вырожденные грани
/// и оставляет только главную связную компоненту с крупными деталями.
pub fn weld_and_optimize(tris: &[Tri], cell: f32) -> Vec<Tri> {
    if tris.is_empty() { return Vec::new(); }
    let cell = cell.max(1e-6) as f64;
    let key = |p: [f32; 3]| -> (i64, i64, i64) {
        ((p[0] as f64 / cell).round() as i64,
         (p[1] as f64 / cell).round() as i64,
         (p[2] as f64 / cell).round() as i64)
    };
    let mut map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut sums: Vec<[f64; 3]> = Vec::new();
    let mut counts: Vec<u32> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    for t in tris {
        let mut ids = [0u32; 3];
        for (slot, p) in [t.a, t.b, t.c].iter().enumerate() {
            let k = key(*p);
            let id = if let Some(&id) = map.get(&k) {
                id
            } else {
                let id = sums.len() as u32;
                map.insert(k, id);
                sums.push([0.0; 3]);
                counts.push(0);
                id
            };
            sums[id as usize][0] += p[0] as f64;
            sums[id as usize][1] += p[1] as f64;
            sums[id as usize][2] += p[2] as f64;
            counts[id as usize] += 1;
            ids[slot] = id;
        }
        if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] { continue; }
        faces.push(ids);
    }
    let reps: Vec<[f32; 3]> = sums.iter().zip(counts.iter()).map(|(s, &c)| {
        let c = (c.max(1)) as f64;
        [(s[0] / c) as f32, (s[1] / c) as f32, (s[2] / c) as f32]
    }).collect();

    // Удаляем вырожденные треугольники (площадь < 1e-10).
    faces.retain(|f| {
        let a = reps[f[0] as usize];
        let b = reps[f[1] as usize];
        let c = reps[f[2] as usize];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cx = u[1] * v[2] - u[2] * v[1];
        let cy = u[2] * v[0] - u[0] * v[2];
        let cz = u[0] * v[1] - u[1] * v[0];
        let len2 = cx * cx + cy * cy + cz * cz;
        0.5 * (len2 as f64).sqrt() >= 1e-10
    });
    if faces.is_empty() { return Vec::new(); }

    // Оставляем главную компоненту и крупные детали (>= 30 треугольников).
    let nv = reps.len();
    let mut parent: Vec<u32> = (0..nv as u32).collect();
    for f in &faces {
        sm_union(&mut parent, f[0], f[1]);
        sm_union(&mut parent, f[1], f[2]);
    }
    let mut counts2: HashMap<u32, usize> = HashMap::new();
    let mut roots: Vec<u32> = Vec::with_capacity(faces.len());
    for f in &faces {
        let r = sm_find(&mut parent, f[0]);
        *counts2.entry(r).or_insert(0) += 1;
        roots.push(r);
    }
    let largest = counts2.iter().max_by_key(|(_, &c)| c).map(|(&r, _)| r).unwrap_or(0);
    let mut out: Vec<Tri> = Vec::with_capacity(faces.len());
    for (f, &r) in faces.iter().zip(roots.iter()) {
        let c = counts2.get(&r).copied().unwrap_or(0);
        if c >= 30 || r == largest {
            out.push(Tri { a: reps[f[0] as usize], b: reps[f[1] as usize], c: reps[f[2] as usize] });
        }
    }
    out
}

fn sm_find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        let p = parent[x as usize];
        parent[x as usize] = parent[p as usize];
        x = p;
    }
    x
}

fn sm_union(parent: &mut [u32], a: u32, b: u32) {
    let ra = sm_find(parent, a);
    let rb = sm_find(parent, b);
    if ra != rb {
        parent[ra as usize] = rb;
    }
}
