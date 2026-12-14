//! Print the GR2 field tree of installed model files (names, member kinds,
//! scalars, strings, array counts) so every authored field of a model, mesh, material and their
//! `ExtendedData` can be read. Large arrays print their count and the first `--items` elements.
//! Usage: gr2_tree [--items 2] [--depth 8] FILE...  (FILE = a path, or an installed `data/...` path)
//!        GR2_BULK=1 also prints the first `--items` elements of bulk arrays (vertices, indices)
//!        gr2_tree --texture REL...  (installed `data/...` texture: mip 0 size, format and
//!        per-channel min / mean / max, alpha histogram; fetched through D2R_GAME_FILES)
use d2r_assets::gr2::{Field, Node, Reader};

const BULK: &[&str] = &["Vertices", "Indices", "Indices16", "Triangles", "Groups", "Curves", "Knots", "Controls"];

fn walk(r: &mut Reader, n: Node, indent: usize, depth: usize, items: usize) {
    if depth == 0 || !n.type_ref.valid() || !n.data.valid() {
        return;
    }
    let members = match r.members(n) {
        Ok(m) => m,
        Err(e) => return println!("{:indent$}<{e}>", ""),
    };
    for m in members {
        let pad = " ".repeat(indent);
        let f = match r.find(n, &m.name) {
            Ok(f) => f,
            Err(e) => {
                println!("{pad}{} <{e}>", m.name);
                continue;
            }
        };
        match m.kind {
            8 => println!("{pad}{} = {:?}", m.name, r.string(f).unwrap_or_else(|e| format!("<{e}>"))),
            10..=21 => {
                let n = m.array.max(1).min(16);
                let v: Vec<String> = (0..n).map(|i| r.number(Field { member: f.member.clone(), data: f.data }, i).map(|x| format!("{x}")).unwrap_or_else(|e| format!("<{e}>"))).collect();
                println!("{pad}{} [k{}] = {}", m.name, m.kind, v.join(", "));
            }
            1 | 2 | 5 => match r.object(f) {
                Ok(o) if o.data.valid() && o.type_ref.valid() => {
                    println!("{pad}{} {{", m.name);
                    walk(r, o, indent + 2, depth - 1, items);
                    println!("{pad}}}");
                }
                _ => println!("{pad}{} = null", m.name),
            },
            3 | 4 | 7 => match r.array(f) {
                Ok(a) => {
                    let take = if BULK.contains(&m.name.as_str()) { if std::env::var_os("GR2_BULK").is_some() { items } else { 0 } } else if m.name == "Bones" { items.min(1) } else { items.max(64) };
                    println!("{pad}{} [{}]", m.name, a.len());
                    for (i, e) in a.iter().take(take).enumerate() {
                        println!("{pad}  [{i}] {{");
                        walk(r, *e, indent + 4, depth - 1, items);
                        println!("{pad}  }}");
                    }
                }
                Err(e) => println!("{pad}{} <{e}>", m.name),
            },
            k => println!("{pad}{} [kind {k}]", m.name),
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--texture") {
        let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES not set")?;
        for rel in &args[1..] {
            let bytes = g.read(rel)?;
            let t = d2r_assets::texture::read_texture(&bytes)?;
            let m = &t.mips[0];
            let px = t.rgba8(0)?;
            let n = (px.len() / 4) as f64;
            let mut lo = [255u8; 4];
            let mut hi = [0u8; 4];
            let mut sum = [0f64; 4];
            let mut hist = [0u64; 8];
            for p in px.chunks_exact(4) {
                for c in 0..4 {
                    lo[c] = lo[c].min(p[c]);
                    hi[c] = hi[c].max(p[c]);
                    sum[c] += p[c] as f64;
                }
                hist[(p[3] / 32) as usize] += 1;
            }
            let mean: Vec<String> = sum.iter().map(|s| format!("{:.1}", s / n)).collect();
            println!("{rel}: {}x{} mips {} format {:?}; min {lo:?} mean [{}] max {hi:?}; alpha /32 histogram {hist:?}", m.width, m.height, t.mips.len(), t.format, mean.join(", "));
        }
        return Ok(());
    }
    let mut items = 2;
    let mut depth = 8;
    let mut files = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--items" => { items = args[i + 1].parse()?; i += 1; }
            "--depth" => { depth = args[i + 1].parse()?; i += 1; }
            f => files.push(f.to_string()),
        }
        i += 1;
    }
    for f in files {
        println!("== {f}");
        // installed `data/...` paths are fetched through D2R_GAME_FILES
        let bytes = if f.starts_with("data/") {
            d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES not set")?.read(&f)?
        } else {
            std::fs::read(&f)?
        };
        let mut r = Reader::new(&bytes).map_err(|e| format!("{e:?}"))?;
        let root = r.root();
        walk(&mut r, root, 0, depth, items);
    }
    Ok(())
}
