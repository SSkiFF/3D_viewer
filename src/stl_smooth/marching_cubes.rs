use glam::Vec3;
use super::mc_tables::{EDGE_TABLE, TRI_TABLE};
use super::voxel_sdf::Field3D;
use crate::stl_walls::mesh::Tri;

/// Классический Marching Cubes: извлекает замкнутую треугольную сетку
/// по изоповерхности `iso` из поля `field`.
/// Возвращает треугольники в координатах поля (локальные метры от origin).
pub fn extract(field: &Field3D, iso: f32) -> Vec<Tri> {
    let (nx, ny, nz) = (field.nx, field.ny, field.nz);
    let mut tris: Vec<Tri> = Vec::new();
    // Кэш рёбер: ключ — узел + направление ребра (0=X,1=Y,2=Z).
    let mut edge_cache: std::collections::HashMap<u64, Vec3> = std::collections::HashMap::new();

    let node_pos = |i: usize, j: usize, k: usize| -> Vec3 {
        Vec3::new(
            field.origin[0] + i as f32 * field.voxel,
            field.origin[1] + j as f32 * field.voxel,
            field.origin[2] + k as f32 * field.voxel,
        )
    };

    // Порядок углов куба (стандартная таблица MC):
    // 0:(0,0,0) 1:(1,0,0) 2:(1,1,0) 3:(0,1,0) 4:(0,0,1) 5:(1,0,1) 6:(1,1,1) 7:(0,1,1)
    const CORNERS: [(usize, usize, usize); 8] = [
        (0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0),
        (0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1),
    ];
    // Рёбра куба: (угол A, угол B).
    const EDGES: [(usize, usize); 12] = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    // Направление ребра для кэширования: 0=X, 1=Y, 2=Z.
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
                let edge_bits = EDGE_TABLE[cube_index];
                if edge_bits == 0 { continue; }

                let mut local_pos: [Vec3; 12] = [Vec3::ZERO; 12];
                for e in 0..12 {
                    if edge_bits & (1 << e) == 0 { continue; }
                    let (a, b) = EDGES[e];
                    // Глобальный ключ ребра — по минимальному из двух узлов.
                    let (gi, gj, gk) = if (ci[a], cj[a], ck[a]) <= (ci[b], cj[b], ck[b]) {
                        (ci[a], cj[a], ck[a])
                    } else {
                        (ci[b], cj[b], ck[b])
                    };
                    let key = edge_key(gi, gj, gk, EDGE_DIR[e]);
                    let pos = if let Some(&p) = edge_cache.get(&key) {
                        p
                    } else {
                        let pa = node_pos(ci[a], cj[a], ck[a]);
                        let pb = node_pos(ci[b], cj[b], ck[b]);
                        let p = interp(pa, pb, vals[a], vals[b]);
                        edge_cache.insert(key, p);
                        p
                    };
                    local_pos[e] = pos;
                }

                let row = &TRI_TABLE[cube_index];
                let mut t = 0usize;
                while t + 2 < row.len() && row[t] >= 0 && row[t + 1] >= 0 && row[t + 2] >= 0 {
                    let e0 = row[t] as usize;
                    let e1 = row[t + 1] as usize;
                    let e2 = row[t + 2] as usize;
                    let a = local_pos[e0];
                    let b = local_pos[e1];
                    let c = local_pos[e2];
                    // Ориентация: нормаль должна указывать наружу (в сторону меньших значений поля,
                    // т.к. внутри field > iso). Для конфигурации MC по умолчанию (внутри > iso)
                    // грани ориентированы правильно; проверяем и при необходимости меняем порядок.
                    let n = (b - a).cross(c - a);
                    if n.length_squared() > 1e-16 {
                        let center = (a + b + c) / 3.0;
                        // Градиент поля = внутрь; внешняя нормаль противоположна градиенту.
                        let grad = field_gradient(field, center);
                        let tri = if n.dot(grad) > 0.0 {
                            // Нормаль совпадает с градиентом (внутрь) — разворачиваем.
                            Tri { a: [a.x, a.y, a.z], b: [c.x, c.y, c.z], c: [b.x, b.y, b.z] }
                        } else {
                            Tri { a: [a.x, a.y, a.z], b: [b.x, b.y, b.z], c: [c.x, c.y, c.z] }
                        };
                        tris.push(tri);
                    }
                    t += 3;
                }
            }
        }
    }
    tris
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
