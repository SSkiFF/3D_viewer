use std::collections::{HashMap, HashSet};
use crate::stl_walls::mesh::Tri;

type Key = (i64, i64, i64);
type Face = [u32; 3];

fn vkey(p: &[f32; 3]) -> Key {
    ((p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64, (p[2] * 1e4).round() as i64)
}

fn area2(a: &[f32; 3], b: &[f32; 3], c: &[f32; 3]) -> f32 {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}

fn weld(tris: &[Tri]) -> (Vec<[f32; 3]>, Vec<Face>) {
    let mut map: HashMap<Key, u32> = HashMap::new();
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<Face> = Vec::new();
    let mut seen: HashSet<(u32, u32, u32)> = HashSet::new();
    for t in tris {
        let mut idx = [0u32; 3];
        for (k, p) in [t.a, t.b, t.c].iter().enumerate() {
            let kk = vkey(p);
            let id = *map.entry(kk).or_insert_with(|| {
                verts.push(*p);
                (verts.len() - 1) as u32
            });
            idx[k] = id;
        }
        if idx[0] == idx[1] || idx[1] == idx[2] || idx[0] == idx[2] { continue; }
        if area2(&t.a, &t.b, &t.c) < 1e-12 { continue; }
        let mut s = idx;
        s.sort_unstable();
        if !seen.insert((s[0], s[1], s[2])) { continue; }
        faces.push(idx);
    }
    (verts, faces)
}

fn undirected_edge_counts(faces: &[Face]) -> HashMap<(u32, u32), usize> {
    let mut m: HashMap<(u32, u32), usize> = HashMap::new();
    for f in faces {
        for (a, b) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
            let k = if a < b { (a, b) } else { (b, a) };
            *m.entry(k).or_insert(0) += 1;
        }
    }
    m
}

pub fn count_open_edges(tris: &[Tri]) -> usize {
    let (_, faces) = weld(tris);
    undirected_edge_counts(&faces).values().filter(|&&c| c == 1).count()
}

fn remove_nonmanifold(faces: &mut Vec<Face>) {
    for _ in 0..4 {
        let mut m: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (fi, f) in faces.iter().enumerate() {
            for (a, b) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                let k = if a < b { (a, b) } else { (b, a) };
                m.entry(k).or_default().push(fi);
            }
        }
        let mut bad: HashSet<usize> = HashSet::new();
        for v in m.values() {
            if v.len() > 2 { bad.extend(v.iter().copied()); }
        }
        // «Висячие» грани: все три ребра открытые (единичные).
        for (fi, f) in faces.iter().enumerate() {
            let all_open = [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])].iter().all(|&(a, b)| {
                let k = if a < b { (a, b) } else { (b, a) };
                m.get(&k).map(|v| v.len() == 1).unwrap_or(false)
            });
            if all_open && faces.len() > 1 { bad.insert(fi); }
        }
        if bad.is_empty() { return; }
        let mut i = 0usize;
        faces.retain(|_| { let keep = !bad.contains(&i); i += 1; keep });
    }
}

fn close_holes(verts: &mut Vec<[f32; 3]>, faces: &mut Vec<Face>) {
    for _ in 0..3 {
        let mut dir: HashMap<(u32, u32), usize> = HashMap::new();
        for f in faces.iter() {
            for e in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                *dir.entry(e).or_insert(0) += 1;
            }
        }
        let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&(a, b), &c) in dir.iter() {
            if c == 1 && !dir.contains_key(&(b, a)) {
                out.entry(a).or_default().push(b);
            }
        }
        if out.is_empty() { return; }

        let mut used: HashSet<(u32, u32)> = HashSet::new();
        let mut loops: Vec<Vec<u32>> = Vec::new();
        let starts: Vec<(u32, u32)> = out.iter()
            .flat_map(|(&a, bs)| bs.iter().map(move |&b| (a, b)))
            .collect();
        for (start, first) in starts {
            if used.contains(&(start, first)) { continue; }
            used.insert((start, first));
            let mut lp: Vec<u32> = vec![start, first];
            let mut prev = start;
            let mut cur = first;
            for _ in 0..50_000 {
                if cur == start { break; }
                let a = verts[prev as usize];
                let b = verts[cur as usize];
                let ix = b[0] - a[0]; let iy = b[1] - a[1]; let iz = b[2] - a[2];
                let ilen = (ix * ix + iy * iy + iz * iz).sqrt().max(1e-9);
                let mut best: Option<u32> = None;
                let mut best_dot = -2.0f32;
                if let Some(cands) = out.get(&cur) {
                    for &cand in cands {
                        if used.contains(&(cur, cand)) { continue; }
                        let c = verts[cand as usize];
                        let nx = c[0] - b[0]; let ny = c[1] - b[1]; let nz = c[2] - b[2];
                        let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
                        // Минимальный угол поворота = максимальный косинус.
                        let dot = (ix * nx + iy * ny + iz * nz) / (ilen * nlen);
                        if dot > best_dot { best_dot = dot; best = Some(cand); }
                    }
                }
                let Some(nxt) = best else { break; };
                used.insert((cur, nxt));
                if nxt == start { break; }
                lp.push(nxt);
                prev = cur;
                cur = nxt;
                if lp.len() >= 50_000 { break; }
            }
            if lp.len() >= 3 { loops.push(lp); }
        }
        if loops.is_empty() { return; }

        for lp in loops {
            let mut c = [0.0f32; 3];
            for &vi in &lp {
                let p = verts[vi as usize];
                c[0] += p[0]; c[1] += p[1]; c[2] += p[2];
            }
            let n = lp.len() as f32;
            c[0] /= n; c[1] /= n; c[2] /= n;
            let ci = verts.len() as u32;
            verts.push(c);
            for w in lp.windows(2) { faces.push([w[1], w[0], ci]); }
            faces.push([lp[0], *lp.last().unwrap(), ci]);
        }
    }
}

/// Сварка/чистка/закрытие дыр. Цвета пересчитываются по ближайшим граням.
pub fn repair_mesh(tris: &[Tri], colors: &[[f32; 3]]) -> (Vec<Tri>, Vec<[f32; 3]>, usize) {
    let (mut verts, mut faces) = weld(tris);
    remove_nonmanifold(&mut faces);
    close_holes(&mut verts, &mut faces);
    remove_nonmanifold(&mut faces);
    close_holes(&mut verts, &mut faces);
    remove_nonmanifold(&mut faces);

    let mut out: Vec<Tri> = Vec::with_capacity(faces.len());
    for f in &faces {
        let a = verts[f[0] as usize];
        let b = verts[f[1] as usize];
        let c = verts[f[2] as usize];
        out.push(Tri { a, b, c });
    }
    let open = undirected_edge_counts(&faces).values().filter(|&&c| c == 1).count();
    let out_colors = resample_colors(tris, colors, &out);
    (out, out_colors, open)
}

/// Зашивает открытые граничные рёбра, попавшие в выделенную область,
/// тонкой однослойной веерной триангуляцией (без толщины).
pub fn stitch_boundary_inside<F: Fn([f32; 3]) -> bool>(
    tris: &[Tri], colors: &[[f32; 3]], inside: F,
) -> (Vec<Tri>, Vec<[f32; 3]>, usize) {
    let (mut verts, mut faces) = weld(tris);
    let mut dir: HashMap<(u32, u32), usize> = HashMap::new();
    for f in faces.iter() {
        for e in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
            *dir.entry(e).or_insert(0) += 1;
        }
    }
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&(a, b), &c) in dir.iter() {
        if c == 1 && !dir.contains_key(&(b, a))
            && (inside(verts[a as usize]) || inside(verts[b as usize])) {
            out.entry(a).or_default().push(b);
        }
    }
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let mut loops: Vec<Vec<u32>> = Vec::new();
    let mut open: Vec<Vec<u32>> = Vec::new();
    let starts: Vec<(u32, u32)> = out.iter()
        .flat_map(|(&a, bs)| bs.iter().map(move |&b| (a, b)))
        .collect();
    for (start, first) in starts {
        if used.contains(&(start, first)) { continue; }
        used.insert((start, first));
        let mut lp: Vec<u32> = vec![start, first];
        let mut prev = start;
        let mut cur = first;
        let mut closed = false;
        for _ in 0..50_000 {
            if cur == start { closed = true; break; }
            let a = verts[prev as usize];
            let b = verts[cur as usize];
            let ix = b[0] - a[0]; let iy = b[1] - a[1]; let iz = b[2] - a[2];
            let ilen = (ix * ix + iy * iy + iz * iz).sqrt().max(1e-9);
            let mut best: Option<u32> = None;
            let mut best_dot = -2.0f32;
            if let Some(cands) = out.get(&cur) {
                for &cand in cands {
                    if used.contains(&(cur, cand)) { continue; }
                    let c = verts[cand as usize];
                    let nx = c[0] - b[0]; let ny = c[1] - b[1]; let nz = c[2] - b[2];
                    let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
                    let dot = (ix * nx + iy * ny + iz * nz) / (ilen * nlen);
                    if dot > best_dot { best_dot = dot; best = Some(cand); }
                }
            }
            let Some(nxt) = best else { break; };
            used.insert((cur, nxt));
            if nxt == start { closed = true; break; }
            lp.push(nxt);
            prev = cur;
            cur = nxt;
        }
        if lp.len() >= 3 {
            if closed { loops.push(lp); } else { open.push(lp); }
        }
    }
    // Соединяем ближайшие концы разорванных цепочек в один контур.
    while open.len() > 1 {
        let mut base = open.remove(0);
        let end = *base.last().unwrap();
        let pe = verts[end as usize];
        let mut bi = 0usize;
        let mut bd = f32::MAX;
        let mut brev = false;
        for (i, ch) in open.iter().enumerate() {
            for (rev, vi) in [(false, ch[0]), (true, *ch.last().unwrap())] {
                let p = verts[vi as usize];
                let d = (p[0] - pe[0]).powi(2) + (p[1] - pe[1]).powi(2) + (p[2] - pe[2]).powi(2);
                if d < bd { bd = d; bi = i; brev = rev; }
            }
        }
        let mut other = open.remove(bi);
        if brev { other.reverse(); }
        base.extend(other);
        open.push(base);
    }
    if let Some(lp) = open.pop() { if lp.len() >= 3 { loops.push(lp); } }
    for lp in loops {
        let mut c = [0.0f32; 3];
        for &vi in &lp {
            let p = verts[vi as usize];
            c[0] += p[0]; c[1] += p[1]; c[2] += p[2];
        }
        let n = lp.len() as f32;
        c[0] /= n; c[1] /= n; c[2] /= n;
        let ci = verts.len() as u32;
        verts.push(c);
        for w in lp.windows(2) { faces.push([w[1], w[0], ci]); }
        faces.push([lp[0], *lp.last().unwrap(), ci]);
    }
    let mut out = Vec::with_capacity(faces.len());
    for f in &faces {
        out.push(Tri { a: verts[f[0] as usize], b: verts[f[1] as usize], c: verts[f[2] as usize] });
    }
    let open = undirected_edge_counts(&faces).values().filter(|&&c| c == 1).count();
    let out_colors = resample_colors(tris, colors, &out);
    (out, out_colors, open)
}

/// Переносит цвета на новую сетку: средний цвет ближайшей исходной грани.
fn resample_colors(old: &[Tri], colors: &[[f32; 3]], new: &[Tri]) -> Vec<[f32; 3]> {
    let default = [0.843f32, 0.824, 0.784];
    if colors.len() != old.len() * 3 || old.is_empty() { return Vec::new(); }
    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for t in old {
        for p in [t.a, t.b, t.c] {
            for k in 0..3 { mn[k] = mn[k].min(p[k]); mx[k] = mx[k].max(p[k]); }
        }
    }
    let max_ext = (mx[0] - mn[0]).max(mx[1] - mn[1]).max(mx[2] - mn[2]).max(1e-6);
    let cell = (max_ext / 64.0).max(1e-6);
    let key = |p: [f32; 3]| -> (i32, i32, i32) {
        (((p[0] - mn[0]) / cell).floor() as i32,
         ((p[1] - mn[1]) / cell).floor() as i32,
         ((p[2] - mn[2]) / cell).floor() as i32)
    };
    let mut grid: HashMap<(i32, i32, i32), [f32; 4]> = HashMap::new();
    for (ti, t) in old.iter().enumerate() {
        let c = [
            (t.a[0] + t.b[0] + t.c[0]) / 3.0,
            (t.a[1] + t.b[1] + t.c[1]) / 3.0,
            (t.a[2] + t.b[2] + t.c[2]) / 3.0,
        ];
        let col = [
            (colors[ti * 3][0] + colors[ti * 3 + 1][0] + colors[ti * 3 + 2][0]) / 3.0,
            (colors[ti * 3][1] + colors[ti * 3 + 1][1] + colors[ti * 3 + 2][1]) / 3.0,
            (colors[ti * 3][2] + colors[ti * 3 + 1][2] + colors[ti * 3 + 2][2]) / 3.0,
        ];
        let e = grid.entry(key(c)).or_insert([0.0; 4]);
        e[0] += col[0]; e[1] += col[1]; e[2] += col[2]; e[3] += 1.0;
    }
    let sample = |p: [f32; 3]| -> [f32; 3] {
        let (ki, kj, kk) = key(p);
        for r in 1..=4i32 {
            let mut best: Option<([f32; 3], f32)> = None;
            for dk in -r..=r {
                for dj in -r..=r {
                    for di in -r..=r {
                        if let Some(e) = grid.get(&(ki + di, kj + dj, kk + dk)) {
                            let n = e[3].max(1.0);
                            let col = [e[0] / n, e[1] / n, e[2] / n];
                            let d2 = (di * di + dj * dj + dk * dk) as f32;
                            if best.map(|(_, bd)| d2 < bd).unwrap_or(true) { best = Some((col, d2)); }
                        }
                    }
                }
            }
            if let Some((col, _)) = best { return col; }
        }
        default
    };
    let mut out = Vec::with_capacity(new.len() * 3);
    for t in new {
        for p in [t.a, t.b, t.c] { out.push(sample(p)); }
    }
    out
}
