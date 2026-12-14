//! camp CPU probe: wireframe views (top x/z, front x/y, side z/y) of every mesh of a .model as SVG,
//! with bounds; positions * vertex_scale as read (no node transform). Usage: bonfire_mesh <model> <out.svg>
use d2r_assets::gr2::Reader;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    let a: Vec<String> = std::env::args().collect();
    let bytes = g.read(&a[1]).map_err(|e| e.0)?;
    let model = d2r_assets::model::read_model(&mut Reader::new(&bytes)?)?;
    {
        let mut r = Reader::new(&bytes)?;
        let root = r.root();
        let f = r.find(root, "Meshes")?;
        for node in r.array(f)? {
            let f = r.find(node, "Name")?; let name = r.string(f)?;
            let f = r.find(node, "MaterialBindings")?;
            for (bi, b) in r.array(f)?.into_iter().enumerate() {
                let f = r.find(b, "Material")?; let m = r.object(f)?;
                if !(m.data.valid() && m.type_ref.valid()) { continue; }
                let mm: Vec<String> = r.members(m)?.iter().map(|x| format!("{}:{}", x.name, x.kind)).collect();
                println!("material {name}[{bi}] members {mm:?}");
                if let Ok(f) = r.find(m, "Name") { println!("  Name {:?}", r.string(f)); }
                if r.has(m, "ExtendedData")? {
                    let f = r.find(m, "ExtendedData")?; let x = r.object(f)?;
                    if x.data.valid() && x.type_ref.valid() {
                        for mem in r.members(x)? {
                            let f = r.find(x, &mem.name)?;
                            let v = match mem.kind { 8 => format!("{:?}", r.string(f)), 10 | 11 | 12 | 13 | 14 | 15 | 16 | 17 | 18 | 19 | 20 | 21 => format!("{:?}", r.number(f, 0)), k => format!("kind {k}") };
                            println!("  ext {} = {}", mem.name, v);
                        }
                    }
                }
            }
        }
    }
    let mut svg = String::from("<svg xmlns='http://www.w3.org/2000/svg' width='1500' height='1000' style='background:#fff'>");
    for (mi, m) in model.meshes.iter().enumerate() {
        let p: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.position).collect();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for q in &p { for i in 0..3 { lo[i] = lo[i].min(q[i]); hi[i] = hi[i].max(q[i]); } }
        println!("mesh {} layer {} scale {} verts {} bounds {:?} .. {:?}", m.name, m.render_layer, m.vertex_scale, p.len(), lo, hi);
        // plate probe: triangles whose three vertices lie within 0.02 of the lowest y, per topology group
        for (gi, g) in m.groups.iter().enumerate() {
            let tris = &m.indices[g.first_index as usize..(g.first_index + g.index_count) as usize];
            let (mut n, mut area, mut flo, mut fhi, mut uvlo, mut uvhi) = (0, 0f32, [f32::MAX; 3], [f32::MIN; 3], [f32::MAX; 2], [f32::MIN; 2]);
            for t in tris.chunks(3) {
                let v = [p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]];
                if v.iter().all(|q| q[1] < lo[1] + 0.02) {
                    n += 1;
                    let (e1, e2) = ([v[1][0] - v[0][0], v[1][2] - v[0][2]], [v[2][0] - v[0][0], v[2][2] - v[0][2]]);
                    area += 0.5 * (e1[0] * e2[1] - e1[1] * e2[0]).abs();
                    for q in v { for i in 0..3 { flo[i] = flo[i].min(q[i]); fhi[i] = fhi[i].max(q[i]); } }
                    for k in t { let uv = m.vertices[*k as usize].uv; for i in 0..2 { uvlo[i] = uvlo[i].min(uv[i]); uvhi[i] = uvhi[i].max(uv[i]); } }
                }
            }
            println!("  group {gi} material {} tris {} maps {:?}: flat-at-floor tris {n}, area {area:.2}, bounds {flo:?}..{fhi:?}, uv {uvlo:?}..{uvhi:?}", g.material, tris.len() / 3, g.texture_maps, );
        }
        // large horizontal triangles at any height (|n.y| > 0.98, area > 0.3)
        {
            let mut by_y: std::collections::BTreeMap<i32, (usize, f32, [f32; 4], [f32; 4])> = Default::default();
            for (ti, t) in m.indices.chunks(3).enumerate() {
                let v = [p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]];
                let e1 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
                let e2 = [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]];
                let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
                let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                if len < 1e-9 || (c[1] / len).abs() < 0.98 || len * 0.5 < 0.3 { continue; }
                let g = m.groups.iter().position(|g| (ti * 3) as u32 >= g.first_index && ((ti * 3) as u32) < g.first_index + g.index_count).unwrap_or(99);
                let e = by_y.entry((v[0][1] * 100.).round() as i32 * 1000 + g as i32).or_insert((0, 0., [f32::MAX, f32::MAX, f32::MIN, f32::MIN], [f32::MAX, f32::MAX, f32::MIN, f32::MIN]));
                e.0 += 1; e.1 += len * 0.5;
                for q in v { e.2[0] = e.2[0].min(q[0]); e.2[1] = e.2[1].min(q[2]); e.2[2] = e.2[2].max(q[0]); e.2[3] = e.2[3].max(q[2]); }
                for k in t { let uv = m.vertices[*k as usize].uv; e.3[0] = e.3[0].min(uv[0]); e.3[1] = e.3[1].min(uv[1]); e.3[2] = e.3[2].max(uv[0]); e.3[3] = e.3[3].max(uv[1]); }
                if c[1] < 0. { e.0 += 1_000_000; }
            }
            for (k, (n, a, xz, uv)) in by_y { println!("  flat y {:.2} group {}: tris {} (down-facing x1e6) area {a:.2} x/z {xz:?} uv {uv:?}", (k / 1000) as f32 / 100., k % 1000, n); }
        }
        let ext = (0..3).map(|i| hi[i] - lo[i]).fold(0f32, f32::max).max(1e-6);
        for (vi, (ax, ay)) in [(0usize, 2usize), (0, 1), (2, 1)].iter().enumerate() {
            let (ox, oy) = (vi as f32 * 500. + 10., mi as f32 * 500. + 10.);
            svg += &format!("<text x='{}' y='{}' font-size='14'>{} view {}</text><g stroke='#0005' stroke-width='0.3' fill='none'>", ox, oy + 12., m.name, ["top x/z", "front x/y", "side z/y"][vi]);
            let s = 470. / ext;
            let pt = |q: [f32; 3]| (ox + (q[*ax] - lo[*ax]) * s, oy + 480. - (q[*ay] - lo[*ay]) * s);
            for t in m.indices.chunks(3).step_by(1) {
                let (a, b, c) = (pt(p[t[0] as usize]), pt(p[t[1] as usize]), pt(p[t[2] as usize]));
                svg += &format!("<path d='M{:.1} {:.1}L{:.1} {:.1}L{:.1} {:.1}Z'/>", a.0, a.1, b.0, b.1, c.0, c.1);
            }
            svg += "</g>";
        }
    }
    svg += "</svg>";
    // albedo of each mesh (mip 1) as BMP (colour | alpha) + the UV outline of its large up-facing flat triangles
    let out_dir = std::path::Path::new(&a[2]).parent().unwrap().to_path_buf();
    let mut page = String::from("<!doctype html><html><body style='margin:0;background:#888'>");
    for (mi, m) in model.meshes.iter().enumerate() {
        let path = m.groups[0].texture_maps.get(std::env::var("PROBE_MAP").as_deref().unwrap_or("AlbedoTexture")).unwrap();
        let t = d2r_assets::texture::read_texture(&g.read(path).map_err(|e| e.0)?)?;
        let mip = 1usize;
        let rgba = t.rgba8(mip)?;
        let (w, h) = (t.mips[mip].width as usize, t.mips[mip].height as usize);
        let mut bmp = Vec::new();
        let (bw, bh) = (w * 2, h);
        let row = (bw * 3 + 3) & !3;
        let size = 54 + row * bh;
        bmp.extend_from_slice(b"BM"); bmp.extend_from_slice(&(size as u32).to_le_bytes()); bmp.extend_from_slice(&[0; 4]); bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes()); bmp.extend_from_slice(&(bw as i32).to_le_bytes()); bmp.extend_from_slice(&(-(bh as i32)).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes()); bmp.extend_from_slice(&24u16.to_le_bytes()); bmp.extend_from_slice(&[0; 24]);
        for y in 0..h { let mut r = Vec::with_capacity(row);
            for x in 0..w { let o = (y * w + x) * 4; r.extend_from_slice(&[rgba[o + 2], rgba[o + 1], rgba[o]]); }
            for x in 0..w { let o = (y * w + x) * 4; r.extend_from_slice(&[rgba[o + 3]; 3]); }
            r.resize(row, 0); bmp.extend_from_slice(&r); }
        let name = format!("albedo{mi}.bmp");
        std::fs::write(out_dir.join(&name), &bmp)?;
        let p: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.position).collect();
        let mut polys = String::new();
        let mut alphas = Vec::new();
        for t3 in m.indices.chunks(3) {
            let v = [p[t3[0] as usize], p[t3[1] as usize], p[t3[2] as usize]];
            let e1 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
            let e2 = [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]];
            let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
            if len < 1e-9 || c[1] / len < 0.98 || len * 0.5 < 0.3 { continue; }
            let uv: Vec<[f32; 2]> = t3.iter().map(|k| m.vertices[*k as usize].uv).collect();
            polys += &format!("<path d='M{} {}L{} {}L{} {}Z' stroke='red' fill='none' stroke-width='1'/>", uv[0][0] * w as f32, uv[0][1] * h as f32, uv[1][0] * w as f32, uv[1][1] * h as f32, uv[2][0] * w as f32, uv[2][1] * h as f32);
            for q in &uv { let (x, y) = (((q[0] * w as f32) as usize).min(w - 1), ((q[1] * h as f32) as usize).min(h - 1)); alphas.push(rgba[(y * w + x) * 4 + 3]); }
        }
        println!("{} albedo {}x{} (mip {mip}) source format {}: alpha at plate vertices {:?}", m.name, w, h, t.source_format, alphas);
        page += &format!("<div style='position:relative;width:{}px;height:{}px'><img src='{name}' style='position:absolute;left:0;top:0'><svg width='{w}' height='{h}' style='position:absolute;left:0;top:0'>{polys}</svg><svg width='{w}' height='{h}' style='position:absolute;left:{w}px;top:0'>{polys}</svg></div>", w * 2, h);
    }
    page += "</body></html>";
    std::fs::write(out_dir.join("albedo.html"), page)?;
    std::fs::write(&a[2], svg)?;
    Ok(())
}
