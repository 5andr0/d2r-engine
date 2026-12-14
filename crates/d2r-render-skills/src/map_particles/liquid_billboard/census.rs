//! paladin liquid: CPU census of every installed `Diablo_Liquid.pkma` renderer. The rows feed the
//! original material-reader control (flags, shader requests, stream descriptors).
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")).join(".local/extracted")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out)
        } else if p.extension().is_some_and(|x| x == "particles") {
            out.push(p)
        }
    }
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `D2R_LIQUID_CENSUS=<out.json>`: one row per liquid renderer, the all-plan layout of the Arachnid control
/// (family, source, layer, renderer, props {name: {path, words}}, fields [{name, semantic, storage}]).
#[test]
#[ignore = "reads every installed particle program"]
fn liquid_renderer_census() {
    let base = root();
    let mut files = Vec::new();
    walk(&base.join("data/hd/vfx/particles"), &mut files);
    files.sort();
    let mut rows = Vec::new();
    let (mut programs, mut failed) = (0, Vec::new());
    for f in &files {
        let bytes = std::fs::read(f).unwrap();
        if !bytes.windows(13).any(|w| w == b"Diablo_Liquid") {
            continue;
        }
        let rel = f.strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/");
        let program = match d2r_particles::pvm::EffectProgram::bind(&bytes) {
            Ok(p) => p,
            Err(e) => {
                failed.push(format!("{rel}: {e}"));
                continue;
            }
        };
        programs += 1;
        let model = program.model();
        for (li, lp) in program.layers.iter().enumerate() {
            let Some(cache) = model.objects.iter().find(|o| o.uid_string() == lp.source_uid) else { continue };
            for (ri, rid) in cache.links("Renderers").into_iter().enumerate() {
                let Some(rr) = model.object(rid) else { continue };
                let family = rr.string("FeatureSetPath");
                if !family.contains("Diablo_Liquid") {
                    continue;
                }
                let mut props = Vec::new();
                for u in rr.links("Properties") {
                    let Some(o) = model.object(u) else { continue };
                    let num = o.bytes("PropertyValueNumeric");
                    let words: Vec<String> = num.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap()).to_string()).collect();
                    props.push(format!("\"{}\":{{\"path\":\"{}\",\"words\":[{}]}}", esc(o.string("PropertyName")), esc(o.string("PropertyValueStr")), words.join(",")));
                }
                let fields: Vec<String> = lp
                    .renderers
                    .get(ri)
                    .map(|r| r.inputs.iter().map(|i| format!("{{\"name\":\"{}\",\"semantic\":{},\"storage\":{}}}", esc(&i.name), i.semantic, i.storage)).collect())
                    .unwrap_or_default();
                rows.push(format!(
                    "{{\"family\":\"{}\",\"source\":\"{rel}\",\"layer\":{li},\"renderer\":{ri},\"props\":{{{}}},\"fields\":[{}]}}",
                    esc(family),
                    props.join(","),
                    fields.join(",")
                ));
            }
        }
    }
    eprintln!("LIQUID CENSUS: {programs} programs, {} renderers, {} bind failures {failed:?}", rows.len(), failed.len());
    if let Ok(out) = std::env::var("D2R_LIQUID_CENSUS") {
        std::fs::write(out, format!("[\n{}\n]\n", rows.join(",\n"))).unwrap();
    }
    assert!(failed.is_empty());
}
