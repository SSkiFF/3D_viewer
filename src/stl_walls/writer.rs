use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use super::mesh::{tri_normal, Tri};

/// Быстрая запись валидного Binary STL:
/// 80 байт заголовка + u32 (число треугольников) + N * 50 байт.
pub fn write_binary_stl(path: &Path, tris: &[Tri]) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let mut header = [0u8; 80];
    let text = b"Wall model by viewer_3d (binary STL, mm)";
    let n = text.len().min(80);
    header[..n].copy_from_slice(&text[..n]);
    w.write_all(&header)?;
    w.write_all(&(tris.len() as u32).to_le_bytes())?;
    let mut buf = Vec::with_capacity(tris.len() * 50);
    for t in tris {
        let nrm = tri_normal(t);
        for v in nrm { buf.extend_from_slice(&v.to_le_bytes()); }
        for p in [t.a, t.b, t.c] {
            for v in p { buf.extend_from_slice(&v.to_le_bytes()); }
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
    }
    w.write_all(&buf)?;
    w.flush()
}
