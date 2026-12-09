use crate::data::point_cloud::{Point, PointCloud};
use anyhow::Result;
use std::io::{BufRead, BufReader};
use std::path::Path;
fn push_pt(pts: &mut Vec<Point>, x: f32, y: f32, z: f32) {
    pts.push(Point { position: [x, y, z], color: [1.0, 1.0, 0.0], intensity: 0.0 });
}
fn read_xyz(codes: &[(i32,String)], start: usize) -> (f32,f32,f32) {
    let (mut x,mut y,mut z)=(0f32,0f32,0f32); let mut j=start+1;
    while j<codes.len() && codes[j].0!=0 { match codes[j].0 { 10=>x=codes[j].1.trim().parse().unwrap_or(0.0),20=>y=codes[j].1.trim().parse().unwrap_or(0.0),30=>z=codes[j].1.trim().parse().unwrap_or(0.0),_=>{} } j+=1; }
    (x,y,z)
}
fn read_code(codes: &[(i32,String)], start: usize, code: i32) -> f32 {
    let mut j=start+1; while j<codes.len() && codes[j].0!=0 { if codes[j].0==code { return codes[j].1.trim().parse().unwrap_or(0.0); } j+=1; } 0.0
}
fn read_line(codes: &[(i32,String)], start: usize) -> (f32,f32,f32,f32,f32,f32) {
    let (mut x1,mut y1,mut z1,mut x2,mut y2,mut z2)=(0f32,0f32,0f32,0f32,0f32,0f32); let mut j=start+1;
    while j<codes.len() && codes[j].0!=0 { match codes[j].0 { 10=>x1=codes[j].1.trim().parse().unwrap_or(0.0),20=>y1=codes[j].1.trim().parse().unwrap_or(0.0),30=>z1=codes[j].1.trim().parse().unwrap_or(0.0),11=>x2=codes[j].1.trim().parse().unwrap_or(0.0),21=>y2=codes[j].1.trim().parse().unwrap_or(0.0),31=>z2=codes[j].1.trim().parse().unwrap_or(0.0),_=>{} } j+=1; }
    (x1,y1,z1,x2,y2,z2)
}
pub fn load_dxf(path: &Path) -> Result<PointCloud> {
    let mut cloud = PointCloud::new(path.file_name().unwrap().to_string_lossy().to_string());
    let file = std::fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut codes: Vec<(i32,String)> = Vec::new();
    let mut lines = reader.lines();
    while let Some(Ok(c)) = lines.next() {
        let v = match lines.next() { Some(Ok(v)) => v, _ => break };
        codes.push((c.trim().parse().unwrap_or(-1), v));
    }
    let mut pts: Vec<Point> = Vec::new();
    let mut i = 0;
    while i < codes.len() {
        if codes[i].0 == 0 {
            let ent = codes[i].1.trim();
            match ent {
                "LINE" => { let (x1,y1,z1,x2,y2,z2)=read_line(&codes,i); let n=50; for k in 0..=n { let t=k as f32/n as f32; push_pt(&mut pts,x1+(x2-x1)*t,y1+(y2-y1)*t,z1+(z2-z1)*t); } }
                "LWPOLYLINE" => { let mut j=i+1; let mut verts: Vec<(f32,f32)>=Vec::new(); let mut cx: Option<f32>=None;
                    while j<codes.len() && codes[j].0!=0 { match codes[j].0 { 10=>cx=codes[j].1.trim().parse().ok(),20=>{ if let Some(x)=cx { if let Ok(y)=codes[j].1.trim().parse::<f32>() { verts.push((x,y)); } } cx=None; } _=>{} } j+=1; }
                    for w in verts.windows(2) { let n=30; for k in 0..=n { let t=k as f32/n as f32; push_pt(&mut pts,w[0].0+(w[1].0-w[0].0)*t,w[0].1+(w[1].1-w[0].1)*t,0.0); } } i=j; continue; }
                "POLYLINE" => { let mut j=i+1; let mut verts: Vec<(f32,f32,f32)>=Vec::new();
                    while j<codes.len() { if codes[j].0==0 { let e=codes[j].1.trim(); if e=="SEQEND" { break; } if e!="VERTEX" { break; } let (x,y,z)=read_xyz(&codes,j); verts.push((x,y,z)); j+=1; while j<codes.len() && codes[j].0!=0 { j+=1; } continue; } j+=1; }
                    for w in verts.windows(2) { let n=30; for k in 0..=n { let t=k as f32/n as f32; push_pt(&mut pts,w[0].0+(w[1].0-w[0].0)*t,w[0].1+(w[1].1-w[0].1)*t,w[0].2+(w[1].2-w[0].2)*t); } } i=j; continue; }
                "POINT" => { let (x,y,z)=read_xyz(&codes,i); push_pt(&mut pts,x,y,z); }
                "CIRCLE" => { let (cx,cy,cz)=read_xyz(&codes,i); let r=read_code(&codes,i,40); let n=64; for k in 0..n { let a=k as f32/n as f32*std::f32::consts::TAU; push_pt(&mut pts,cx+a.cos()*r,cy+a.sin()*r,cz); } }
                "ARC" => { let (cx,cy,cz)=read_xyz(&codes,i); let r=read_code(&codes,i,40); let a0=read_code(&codes,i,50).to_radians(); let a1=read_code(&codes,i,51).to_radians(); let mut span=a1-a0; if span<=0.0 { span+=std::f32::consts::TAU; } let n=48; for k in 0..=n { let a=a0+span*(k as f32/n as f32); push_pt(&mut pts,cx+a.cos()*r,cy+a.sin()*r,cz); } }
                _ => {}
            }
        }
        i += 1;
    }
    cloud.points = pts;
    cloud.recalc_bounds();
    Ok(cloud)
}
