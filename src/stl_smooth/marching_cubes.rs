use std::collections::HashMap;
use glam::Vec3;
use super::mc_tables::{EDGE_TABLE, TRI_TABLE};
use super::voxel_sdf::Field3D;
use crate::stl_walls::mesh::Tri;

/// Классический Marching Cubes: извлекает замкнутую треугольную сетку
/// по изоповерхности `iso` из поля `field`.
///
/// Вершины свариваются через общую хэш-таблицу рёбер воксельной сетки,
/// поэтому соседние треугольники используют одни и те же координаты и не
/// образуют микро-щелей. Мелкие висячие островки отбрасываются.
pub fn extract(field: &Field3D, iso: f32) -> Vec<Tri> {
    let (nx, ny, nz) = (field.nx, field.ny, field.nz);
    let mut verts: Vec<Vec3> = Vec::new();
    // Ключ ребра: ((x, y, z), edge_axis) -> индекс вершины.
    let mut edge_index: HashMap<u64, u32> = HashMap::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();

    let node_pos = |i: usize, j: usize, k: usize| -> Vec3 {
        Vec3::new(
            field.origin[0] + i as f32 * field.voxel,
            field.origin[1] + j as f32 * field.voxel,
            field.origin[2] + k as f32 * field.voxel,
        )
    };

    // 0:(0,0,0) 1:(1,0,0) 2:(1,1,0) 3:(0,1,0) 4:(0,0,1) 5:(1,0,1) 6:(1,1,1) 7:(0,1,1)
    const CORNERS: [(usize, usize, usize); 8] = [
        (0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0),
        (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1),
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    const EDGE_DIR: [u8; 12] = [0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2];

    let edge_key = |gi: usize, gj: usize, gk: usize, dir: u8| -> u64 {
        ((gi as u64) | ((gj as u64) << 16) | ((gk as u64) << 32)) * 4 + dir as u64
    };

    let interp = |va: Vec3, vb: Vec3, fa: f32, fb: f32| -> Vec3 {
        let denom = fb - fa;
        let t = if denom.abs() > 1e-9 { ((iso - fa) / denom).clamp(0.0, 1.0) } else { 0.5 };
        va + (vb - va) * t
    };

    for k in 0..nz.saturating_sub(1) {
        for j in 0..ny.saturating_sub(1) {
            for i in 0..nx.saturating_sub(1) {
                let mut vals = [0.0f32; 8];
                let mut ci = [0usize; 8];
                let mut cj = [0usize; 8];
                let mut ck = [0usize; 8];
                let mut cube_index = 0usize;
                for c in 0..8 {
                    let (di, dj, dk) = CORNERS[c];
                    let ii = i + di; let jj = j + dj; let kk = k + dk;
                    ci[c] = ii; cj[c] = jj; ck[c] = kk;
                    let v = field.at(ii, jj, kk);
                    vals[c] = v;
                    if v > iso { cube_index |= 1 << c; }
                }
                if cube_index == 0 || cube_index == 255 { continue; }
                if cube_index >= EDGE_TABLE.len() || cube_index >= TRI_TABLE.len() { continue; }
                if EDGE_TABLE[cube_index] == 0 { continue; }

                // Заполняем вершины для всех 12 рёбер куба, чтобы индексы из
                // TRI_TABLE никогда не оставались маркером u32::MAX.
                let mut local_idx: [u32; 12] = [u32::MAX; 12];
                for e in 0..12 {
                    let (a, b) = EDGES[e];
                    let (gi, gj, gk) = if (ci[a], cj[a], ck[a]) <= (ci[b], cj[b], ck[b]) {
                        (ci[a], cj[a], ck[a])
                    } else {
                        (ci[b], cj[b], ck[b])
                    };
                    let key = edge_key(gi, gj, gk, EDGE_DIR[e]);
                    let vi = if let Some(&vi) = edge_index.get(&key) {
                        vi
                    } else {
                        let pa = node_pos(ci[a], cj[a], ck[a]);
                        let pb = node_pos(ci[b], cj[b], ck[b]);
                        let p = interp(pa, pb, vals[a], vals[b]);
                        let vi = verts.len() as u32;
                        verts.push(p);
                        edge_index.insert(key, vi);
                        vi
                    };
                    local_idx[e] = vi;
                }

                let row = &TRI_TABLE[cube_index];
                let mut t = 0usize;
                while t + 2 < row.len() && row[t] >= 0 && row[t + 1] >= 0 && row[t + 2] >= 0 {
                    let e0 = row[t] as usize;
                    let e1 = row[t + 1] as usize;
                    let e2 = row[t + 2] as usize;
                    if e0 >= 12 || e1 >= 12 || e2 >= 12 {
                        t += 3;
                        continue;
                    }
                    let i0 = local_idx[e0];
                    let i1 = local_idx[e1];
                    let i2 = local_idx[e2];
                    if i0 == u32::MAX || i1 == u32::MAX || i2 == u32::MAX
                        || i0 as usize >= verts.len()
                        || i1 as usize >= verts.len()
                        || i2 as usize >= verts.len()
                    {
                        t += 3;
                        continue;
                    }
                    let a = verts[i0 as usize];
                    let b = verts[i1 as usize];
                    let c = verts[i2 as usize];
                    let n = (b - a).cross(c - a);
                    if n.length_squared() > 1e-16 {
                        let center = (a + b + c) / 3.0;
                        // Градиент поля = внутрь; внешняя нормаль противоположна.
                        let grad = field_gradient(field, center);
                        if n.dot(grad) > 0.0 {
                            faces.push([i0, i2, i1]);
                        } else {
                            faces.push([i0, i1, i2]);
                        }
                    }
                    t += 3;
                }
            }
        }
    }

    keep_main_components(verts, faces)
}

/// Оставляет главную связную компоненту и крупные детали, отбрасывая
/// висячие островки меньше 30 треугольников.
fn keep_main_components(verts: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Vec<Tri> {
    if faces.is_empty() {
        return Vec::new();
    }
    let nv = verts.len();
    let mut parent: Vec<u32> = (0..nv as u32).collect();
    for f in &faces {
        uf_union(&mut parent, f[0], f[1]);
        uf_union(&mut parent, f[1], f[2]);
    }
    let mut counts: HashMap<u32, usize> = HashMap::new();
    let mut roots: Vec<u32> = Vec::with_capacity(faces.len());
    for f in &faces {
        let r = uf_find(&mut parent, f[0]);
        *counts.entry(r).or_insert(0) += 1;
        roots.push(r);
    }
    let largest = counts.iter().max_by_key(|(_, &c)| c).map(|(&r, _)| r).unwrap_or(0);
    let largest_count = counts.get(&largest).copied().unwrap_or(0);
    let thr = ((largest_count as f32 * 0.05).ceil() as usize).max(30);

    let mut out: Vec<Tri> = Vec::with_capacity(faces.len());
    for (f, &r) in faces.iter().zip(roots.iter()) {
        let c = counts.get(&r).copied().unwrap_or(0);
        if c >= thr || r == largest {
            out.push(Tri {
                a: [verts[f[0] as usize].x, verts[f[0] as usize].y, verts[f[0] as usize].z],
                b: [verts[f[1] as usize].x, verts[f[1] as usize].y, verts[f[1] as usize].z],
                c: [verts[f[2] as usize].x, verts[f[2] as usize].y, verts[f[2] as usize].z],
            });
        }
    }
    out
}

fn uf_find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        let p = parent[x as usize];
        parent[x as usize] = parent[p as usize];
        x = p;
    }
    x
}

fn uf_union(parent: &mut [u32], a: u32, b: u32) {
    let ra = uf_find(parent, a);
    let rb = uf_find(parent, b);
    if ra != rb {
        parent[ra as usize] = rb;
    }
}

fn field_gradient(field: &Field3D, p: Vec3) -> Vec3 {
    let gx = (p.x - field.origin[0]) / field.voxel;
    let gy = (p.y - field.origin[1]) / field.voxel;
    let gz = (p.z - field.origin[2]) / field.voxel;
    let i = gx.round().clamp(0.0, (field.nx - 1) as f32) as usize;
    let j = gy.round().clamp(0.0, (field.ny - 1) as f32) as usize;
    let k = gz.round().clamp(0.0, (field.nz - 1) as f32) as usize;
    let at = |ii: isize, jj: isize, kk: isize| -> f32 {
        if ii < 0 || jj < 0 || kk < 0
            || ii >= field.nx as isize || jj >= field.ny as isize || kk >= field.nz as isize {
            return 0.0;
        }
        field.at(ii as usize, jj as usize, kk as usize)
    };
    let dx = at(i as isize + 1, j as isize, k as isize) - at(i as isize - 1, j as isize, k as isize);
    let dy = at(i as isize, j as isize + 1, k as isize) - at(i as isize, j as isize - 1, k as isize);
    let dz = at(i as isize, j as isize, k as isize + 1) - at(i as isize, j as isize, k as isize - 1);
    Vec3::new(dx, dy, dz)
}
