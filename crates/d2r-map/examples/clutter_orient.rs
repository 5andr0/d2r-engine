//! CPU orientation audit of installed models (winding, stored normals, tangent frame, transforms).
//!
//! `clutter_orient [--biomes] [--prefix DATA_PREFIX]... [MODEL...]` reads through `D2R_GAME_FILES`.
//! `--biomes` adds every Clutter model of every `data/hd/env/biome/*.json` tier and prints the table scale ranges
//! (a negative scale would mirror an instance). `--prefix` adds every `.model` below a `data/...` prefix.
//!
//! Per part it prints one `part` line:
//! - `agree` / `oppose` / `ortho`: triangle area whose CCW winding normal `cross(p1 - p0, p2 - p0)` points with,
//!   against or across (|cos| < 0.05) the mean stored vertex normal of the triangle;
//! - the oppose share split by the stored tangent.w sign, by the UV orientation (sign of the UV triangle area) and
//!   by whether tangent.w equals the handedness the stored normal gives with the UV derivatives;
//! - cards: connected components over shared vertex indices, counted as all-agree, all-oppose or mixed (both sides
//!   above 2 % of the card area), and the area of the mixed cards;
//! - the skeleton bone and model placement determinants (a negative one is a mirrored node).
use d2r_assets::gr2::{Field, Node, Reader};
use d2r_map::generation::model_import::{import_model, ImportedModel, ImportedPart};
use std::collections::BTreeMap;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-12 { scale(a, 1.0 / l) } else { [0.0; 3] }
}
fn det3(m: &[f32]) -> f64 {
    let a = |i: usize| m[i] as f64;
    a(0) * (a(4) * a(8) - a(5) * a(7)) - a(1) * (a(3) * a(8) - a(5) * a(6)) + a(2) * (a(3) * a(7) - a(4) * a(6))
}

fn field(r: &mut Reader, n: Node, name: &str) -> Option<Field> {
    if r.has(n, name).ok()? { r.find(n, name).ok() } else { None }
}
fn array(r: &mut Reader, n: Node, name: &str) -> Vec<Node> {
    field(r, n, name).and_then(|f| r.array(f).ok()).unwrap_or_default()
}
fn object(r: &mut Reader, n: Node, name: &str) -> Option<Node> {
    let f = field(r, n, name)?;
    let o = r.object(f).ok()?;
    o.data.valid().then_some(o)
}
/// Determinant of the 3x3 ScaleShear of a granny transform field (flags, position 3, orientation 4, scale/shear 9),
/// times the sign of the quaternion's rotation (always +1 for a unit quaternion).
fn transform_det(r: &mut Reader, f: Field) -> Option<(f64, [f32; 4])> {
    let b = r.bytes(f.data, 68).ok()?;
    let fl = |i: usize| f32::from_le_bytes(b[4 + i * 4..8 + i * 4].try_into().unwrap());
    let q = [fl(3), fl(4), fl(5), fl(6)];
    let ss: Vec<f32> = (7..16).map(fl).collect();
    Some((det3(&ss), q))
}

/// (art tool basis right/up/back and its determinant, bone and placement determinants).
fn file_frames(bytes: &[u8]) -> String {
    let Ok(mut r) = Reader::new(bytes) else { return "frames <unreadable>".into() };
    let root = r.root();
    let mut out = Vec::new();
    if let Some(art) = object(&mut r, root, "ArtToolInfo") {
        let mut m = Vec::new();
        for name in ["RightVector", "UpVector", "BackVector"] {
            for i in 0..3 {
                let v = field(&mut r, art, name).and_then(|f| r.number(f, i).ok()).unwrap_or(f32::NAN);
                m.push(v);
            }
        }
        let tool = field(&mut r, art, "FromArtToolName").and_then(|f| r.string(f).ok()).unwrap_or_default();
        out.push(format!("art {tool} basis det {:+.0}", det3(&m)));
    }
    let mut dets = Vec::new();
    for sk in array(&mut r, root, "Skeletons") {
        for bone in array(&mut r, sk, "Bones") {
            if let Some(f) = field(&mut r, bone, "Transform") {
                if let Some((d, _)) = transform_det(&mut r, f) {
                    dets.push(d);
                }
            }
            if let Some(f) = field(&mut r, bone, "InverseWorldTransform") {
                let m: Vec<f32> = (0..16).map(|i| r.number(f.clone(), i).unwrap_or(f32::NAN)).collect();
                let m3 = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]];
                dets.push(det3(&m3));
            }
        }
    }
    for model in array(&mut r, root, "Models") {
        if let Some(f) = field(&mut r, model, "InitialPlacement") {
            if let Some((d, _)) = transform_det(&mut r, f) {
                dets.push(d);
            }
        }
    }
    let neg = dets.iter().filter(|d| **d < 0.0).count();
    out.push(format!("node dets {} negative {neg} min {:+.3}", dets.len(), dets.iter().cloned().fold(f64::INFINITY, f64::min)));
    out.join(" | ")
}

#[derive(Default)]
struct Acc {
    total: f64,
    agree: f64,
    oppose: f64,
    ortho: f64,
    oppose_tw_neg: f64,
    agree_tw_neg: f64,
    oppose_uv_neg: f64,
    agree_uv_neg: f64,
    oppose_tw_matches_n: f64,
    agree_tw_matches_n: f64,
    oppose_tw_matches_g: f64,
    agree_tw_matches_g: f64,
    normal_up: usize,
    verts: usize,
    tw_neg_verts: usize,
}

struct Tri {
    area: f64,
    class: i8,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn part_report(m: &ImportedModel, p: &ImportedPart) -> String {
    let mat = p.material_row.and_then(|r| m.materials.get(r));
    let material = mat.and_then(|m| m.material.as_deref()).unwrap_or("-");
    let double_sided = mat.map_or(-1, |m| m.grunge.is_double_sided as i32);
    let tangents: Vec<[f32; 4]> = m.raw.get(p.raw_mesh).and_then(|r| r.vertices.as_ref()).map_or_else(Vec::new, |b| {
        let Some(f) = b.fields.iter().find(|f| f.name == "Tangent") else { return Vec::new() };
        b.bytes
            .chunks_exact(b.stride as usize)
            .map(|row| {
                d2r_assets::vertex::attribute_lanes::<4>(f.kind, &row[f.offset as usize..(f.offset + f.size) as usize])
                    .unwrap_or([0.0; 4])
            })
            .collect()
    });
    let pos = |i: u32| -> V3 { [0, 1, 2].map(|k| p.positions[i as usize * 3 + k] as f64) };
    let nrm = |i: u32| -> V3 { [0, 1, 2].map(|k| p.normals[i as usize * 3 + k] as f64) };
    let uv = |i: u32| -> [f64; 2] { [p.uvs[i as usize * 2] as f64, p.uvs[i as usize * 2 + 1] as f64] };
    let mut a = Acc { verts: p.normals.len() / 3, ..Default::default() };
    for i in 0..a.verts {
        if p.normals[i * 3 + 1] > 0.0 {
            a.normal_up += 1;
        }
        if tangents.get(i).is_some_and(|t| t[3] < 0.0) {
            a.tw_neg_verts += 1;
        }
    }
    let mut tris = Vec::new();
    for t in p.indices.chunks_exact(3) {
        let (p0, p1, p2) = (pos(t[0]), pos(t[1]), pos(t[2]));
        let (e1, e2) = (sub(p1, p0), sub(p2, p0));
        let g = cross(e1, e2);
        let area = 0.5 * dot(g, g).sqrt();
        if area <= 1e-12 {
            tris.push(Tri { area: 0.0, class: 0 });
            continue;
        }
        let gn = norm(g);
        let n = norm([0, 1, 2].map(|k| nrm(t[0])[k] + nrm(t[1])[k] + nrm(t[2])[k]));
        let c = dot(gn, n);
        let class = if c > 0.05 { 1 } else if c < -0.05 { -1 } else { 0 };
        a.total += area;
        match class {
            1 => a.agree += area,
            -1 => a.oppose += area,
            _ => a.ortho += area,
        }
        // Tangent frame: stored tangent.w (vertex mean) against the UV-derivative handedness with the stored normal
        // and with the winding normal.
        let tw: f64 = t.iter().map(|&i| tangents.get(i as usize).map_or(0.0, |v| v[3] as f64)).sum();
        let (u0, u1, u2) = (uv(t[0]), uv(t[1]), uv(t[2]));
        let (du1, dv1, du2, dv2) = (u1[0] - u0[0], u1[1] - u0[1], u2[0] - u0[0], u2[1] - u0[1]);
        let r = du1 * dv2 - du2 * dv1;
        let tu = sub(scale(e1, dv2), scale(e2, dv1));
        let bu = sub(scale(e2, du1), scale(e1, du2));
        let (tu, bu) = if r != 0.0 { (scale(tu, 1.0 / r), scale(bu, 1.0 / r)) } else { (tu, bu) };
        let w_n = dot(cross(n, tu), bu).signum();
        let w_g = dot(cross(gn, tu), bu).signum();
        let tws = tw.signum();
        if class != 0 {
            let (tw_neg, uv_neg, m_n, m_g) = if class < 0 {
                (&mut a.oppose_tw_neg, &mut a.oppose_uv_neg, &mut a.oppose_tw_matches_n, &mut a.oppose_tw_matches_g)
            } else {
                (&mut a.agree_tw_neg, &mut a.agree_uv_neg, &mut a.agree_tw_matches_n, &mut a.agree_tw_matches_g)
            };
            if tws < 0.0 {
                *tw_neg += area;
            }
            if r < 0.0 {
                *uv_neg += area;
            }
            if tws == w_n {
                *m_n += area;
            }
            if tws == w_g {
                *m_g += area;
            }
        }
        tris.push(Tri { area, class });
    }
    // Cards: connected components over shared vertex indices.
    let mut parent: Vec<usize> = (0..a.verts.max(1)).collect();
    for t in p.indices.chunks_exact(3) {
        let r0 = find(&mut parent, t[0] as usize);
        for &v in &t[1..] {
            let rv = find(&mut parent, v as usize);
            parent[rv] = r0;
        }
    }
    let mut cards: BTreeMap<usize, (f64, f64, f64)> = BTreeMap::new();
    for (t, tri) in p.indices.chunks_exact(3).zip(&tris) {
        let c = cards.entry(find(&mut parent, t[0] as usize)).or_default();
        c.0 += tri.area;
        match tri.class {
            1 => c.1 += tri.area,
            -1 => c.2 += tri.area,
            _ => {}
        }
    }
    let (mut all_agree, mut all_oppose, mut mixed, mut mixed_area, mut ortho_cards) = (0, 0, 0, 0.0, 0);
    for (area, ag, op) in cards.values() {
        if *area <= 0.0 {
            continue;
        }
        let (fa, fo) = (ag / area, op / area);
        if fa > 0.02 && fo > 0.02 {
            mixed += 1;
            mixed_area += area;
        } else if fo > 0.02 {
            all_oppose += 1;
        } else if fa > 0.02 {
            all_agree += 1;
        } else {
            ortho_cards += 1;
        }
    }
    let t = a.total.max(1e-12);
    let share = |x: f64, of: f64| if of > 0.0 { x / of } else { f64::NAN };
    format!(
        "part {} tris {} verts {} normal.y>0 {} tangent.w<0 {} material {} double_sided {} | agree {:.3} oppose {:.3} \
         ortho {:.3} | tw<0: oppose {:.3} agree {:.3} | uv<0: oppose {:.3} agree {:.3} | tw==w(stored n): oppose {:.3} \
         agree {:.3} | tw==w(winding n): oppose {:.3} agree {:.3} | cards {} agree {} oppose {} mixed {} ortho {} \
         mixed-area {:.3}",
        p.name,
        p.indices.len() / 3,
        a.verts,
        a.normal_up,
        a.tw_neg_verts,
        material,
        double_sided,
        a.agree / t,
        a.oppose / t,
        a.ortho / t,
        share(a.oppose_tw_neg, a.oppose),
        share(a.agree_tw_neg, a.agree),
        share(a.oppose_uv_neg, a.oppose),
        share(a.agree_uv_neg, a.agree),
        share(a.oppose_tw_matches_n, a.oppose),
        share(a.agree_tw_matches_n, a.agree),
        share(a.oppose_tw_matches_g, a.oppose),
        share(a.agree_tw_matches_g, a.agree),
        cards.len(),
        all_agree,
        all_oppose,
        mixed,
        ortho_cards,
        mixed_area / t,
    )
}

fn biome_models(g: &d2r_assets::gamefiles::GameFiles, models: &mut Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let mut biomes: Vec<String> =
        g.paths().filter(|p| p.starts_with("data/hd/env/biome/") && p.ends_with(".json")).map(str::to_string).collect();
    biomes.sort();
    let mut seen: BTreeMap<String, (f64, f64, Vec<String>)> = BTreeMap::new();
    for b in &biomes {
        let Ok(bytes) = g.read(b) else { continue };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
        let Some(obj) = v.as_object() else { continue };
        for (tier, data) in obj.iter().filter(|(k, _)| k.starts_with("terrainData")) {
            for layer in data.get("terrainLayers").and_then(|l| l.as_array()).into_iter().flatten() {
                for c in layer.get("Clutter").and_then(|c| c.as_array()).into_iter().flatten() {
                    let Some(model) = c.get("ModelFilename").and_then(|m| m.as_str()) else { continue };
                    let s = |axis: &str| c.get("Scale").and_then(|s| s.get(axis)).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
                    let e = seen.entry(model.to_ascii_lowercase()).or_insert((f64::INFINITY, f64::NEG_INFINITY, Vec::new()));
                    e.0 = e.0.min(s("x"));
                    e.1 = e.1.max(s("y"));
                    let tag = format!("{}:{}", b.rsplit('/').next().unwrap_or(b).trim_end_matches(".json"), tier.trim_start_matches("terrainData"));
                    if !e.2.contains(&tag) {
                        e.2.push(tag);
                    }
                }
            }
        }
    }
    for (model, (lo, hi, tags)) in &seen {
        let lod0 = d2r_map::clutter_table::lod0_path(model);
        println!("clutter {lod0} scale {lo:.2}..{hi:.2}{} biomes {}", if *lo < 0.0 { " MIRRORED" } else { "" }, tags.join(","));
        models.push(lod0);
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES not set")?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut models = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--biomes" => biome_models(g, &mut models)?,
            "--prefix" => {
                i += 1;
                let prefix = args.get(i).ok_or("--prefix needs a value")?.to_ascii_lowercase();
                let mut v: Vec<String> =
                    g.paths().filter(|p| p.starts_with(prefix.as_str()) && p.ends_with(".model")).map(str::to_string).collect();
                v.sort();
                models.extend(v);
            }
            m => models.push(m.to_string()),
        }
        i += 1;
    }
    models.sort();
    models.dedup();
    for path in &models {
        let bytes = match g.read(path) {
            Ok(b) => b,
            Err(e) => {
                println!("model {path}: <{e}>");
                continue;
            }
        };
        let m = match import_model(path, &bytes) {
            Ok(m) => m,
            Err(e) => {
                println!("model {path}: <{e:?}>");
                continue;
            }
        };
        println!("model {path}: parts {} | {}", m.parts.len(), file_frames(&bytes));
        for p in &m.parts {
            println!("  {}", part_report(&m, p));
        }
    }
    Ok(())
}
