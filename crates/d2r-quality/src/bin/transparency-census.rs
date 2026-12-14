//! transparency-census: one launch over every installed `.particles` program.
//!
//! For each renderer it reports `General.DrawResolution` in two places:
//! - the input with semantic 111, resolved the way the original common reader does: the stored field
//!   constant, or an external binding (VM-computed);
//! - the renderer property `General.DrawResolution`.
//!
//! It then counts the renderers that a lower Transparency Quality would route to the half or quarter pass:
//! `clamp(A + DR, 0, C)` with A = 3 - v and C = clamp(A + 2, 0, 2).
//!
//! Needs `D2R_GAME_FILES` (default `%LOCALAPPDATA%/D2RVS/cache`). Prints a plain report and writes one JSON
//! line per renderer with DR != 0 to the path in the first argument, when given.
use d2r_particles::pvm::bind::EffectProgram;
use d2r_particles::pvm::capture;
use std::collections::BTreeMap;
use std::io::Write;

fn main() {
    if std::env::var_os(d2r_assets::gamefiles::ENV).is_none() {
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            // SAFETY: single-threaded start, before any other thread exists.
            unsafe { std::env::set_var(d2r_assets::gamefiles::ENV, std::path::Path::new(&l).join("D2RVS/cache")) };
        }
    }
    let files = match d2r_assets::gamefiles::init_from_env() {
        Ok(Some(f)) => f,
        other => {
            eprintln!("transp-census: GameFiles unavailable: {:?}", other.err());
            std::process::exit(2);
        }
    };
    let mut out = std::env::args().nth(1).map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("output file")));
    let paths: Vec<String> = files.paths().filter(|p| p.ends_with(".particles")).map(str::to_owned).collect();
    let (mut programs, mut failed, mut renderers) = (0usize, 0usize, 0usize);
    // (source kind, value) -> renderer count
    let mut by_value: BTreeMap<(String, u32), usize> = BTreeMap::new();
    let mut by_feature: BTreeMap<(String, u32), usize> = BTreeMap::new();
    let mut programs_with_dr = 0usize;
    let mut disagree = 0usize;
    let mut range_shapes: BTreeMap<String, usize> = BTreeMap::new();
    let mut dumped = std::collections::BTreeSet::new();
    let (mut lib_failed, mut lib_mismatch) = (0usize, 0usize);
    for p in &paths {
        let Ok(bytes) = files.read(p) else {
            failed += 1;
            continue;
        };
        let program = match EffectProgram::bind(&bytes) {
            Ok(x) => x,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let Ok(plans) = capture::plan(&program) else {
            failed += 1;
            continue;
        };
        programs += 1;
        let model = program.model();
        let mut any = false;
        // The shared rule (`d2r_quality::transparency`) must give the census value for every renderer.
        let lib = d2r_quality::transparency::draw_resolutions(&program);
        lib_failed += lib.is_err() as usize;
        for (li, lp) in program.layers.iter().enumerate() {
            let cache = model.objects.iter().find(|o| o.uid_is(&lp.source_uid));
            let rids: Vec<_> = cache.map(|c| c.links("Renderers")).unwrap_or_default();
            for (ri, _r) in lp.renderers.iter().enumerate() {
                renderers += 1;
                let input = plans[li].inputs.iter().find(|i| i.renderer == ri && i.name == "General.DrawResolution");
                // The original common reader takes the field's stored constant (FieldType 25, 4 bytes, the
                // first lane of ConstantData[4 + 32 * FieldConstantSlot]) even when the VM binds an external of
                // that name; a value above 2 leaves the material at 0 (full).
                let (kind, value) = match input {
                    None => ("no-input".to_string(), 0),
                    Some(i) => {
                        let field = cache.and_then(|c| c.links("Fields").get(i.storage as usize).copied()).and_then(|u| model.object(u));
                        match field {
                            None => ("no-field".to_string(), u32::MAX),
                            Some(f) if f.uint("FieldType") != Some(25) || f.uint("FieldStorageSize") != Some(4) => {
                                let t = f.uint("FieldType").unwrap_or(0);
                                if std::env::var_os("TRANSP_DUMP").is_some() && dumped.insert(t) {
                                    println!("dump type {t} field object {} ({p} layer {li} renderer {ri}) input name {} field {} native {} storage {}:", f.kind, i.name, i.field, i.native_type, i.storage);
                                    for (k, u) in cache.map(|c| c.links("Fields")).unwrap_or_default().iter().enumerate() {
                                        if let Some(o) = model.object(*u) {
                                            println!("    field[{k}] type {:?} size {:?} slot {:?} nameid {:?}", o.uint("FieldType"), o.uint("FieldStorageSize"), o.int("FieldConstantSlot"), o.uint("FieldNameID"));
                                        }
                                    }
                                    for ii in plans[li].inputs.iter().filter(|x| x.renderer == ri) {
                                        println!("    input sem {} name {} storage {} field {} native {} slot {:?} const {:?}", ii.semantic, ii.name, ii.storage, ii.field, ii.native_type, ii.slot, ii.constant);
                                    }
                                    for x in &f.fields {
                                        println!("    {} {} {:?} {:?}", x.name, x.kind, &x.bytes[..x.bytes.len().min(48)], x.string);
                                    }
                                    if let Some(c) = cache {
                                        for x in &c.fields {
                                            println!("  cache {} {} len {} {:?}", x.name, x.kind, x.bytes.len(), &x.bytes[..x.bytes.len().min(16)]);
                                        }
                                    }
                                }
                                (format!("type{}-size{}", f.uint("FieldType").unwrap_or(0), f.uint("FieldStorageSize").unwrap_or(0)), u32::MAX)
                            }
                            Some(f) => match f.int("FieldConstantSlot").and_then(|v| usize::try_from(v).ok()) {
                                // No stored constant: the original reads the first dword of the field's 64-byte
                                // range record (RangeData[4 + 64 * FieldRangeSlot]).
                                None => match f.int("FieldRangeSlot").and_then(|v| usize::try_from(v).ok()) {
                                    None => ("no-slot".to_string(), u32::MAX),
                                    Some(rs) => {
                                        let data = cache.unwrap().bytes("RangeData");
                                        let off = 4 + rs * 64;
                                        if off + 64 > data.len() {
                                            ("range-outside".to_string(), u32::MAX)
                                        } else {
                                            let w: Vec<u32> = (0..8).map(|k| u32::from_le_bytes(data[off + 4 * k..off + 4 * k + 4].try_into().unwrap())).collect();
                                            *range_shapes.entry(format!("{:?}", &w[..8])).or_default() += 1;
                                            ("range".to_string(), w[0])
                                        }
                                    }
                                },
                                Some(slot) => {
                                    let data = cache.unwrap().bytes("ConstantData");
                                    let off = 4 + slot * 32;
                                    if off + 4 > data.len() {
                                        ("outside".to_string(), u32::MAX)
                                    } else {
                                        let v = u32::from_le_bytes(data[off..off + 4].try_into().unwrap());
                                        (if i.slot.is_some() { "constant+ext" } else { "constant" }.to_string(), v)
                                    }
                                }
                            },
                        }
                    }
                };
                if let Ok(l) = &lib {
                    let want = if value <= 2 { value } else { 0 };
                    lib_mismatch += (l.get(li).and_then(|r| r.get(ri)).copied() != Some(want)) as usize;
                }
                let robj = rids.get(ri).and_then(|u| model.object(*u));
                let mut prop = None;
                let mut feature = String::new();
                if let Some(r) = robj {
                    feature = r.string("FeatureSetPath").to_owned();
                    for u in r.links("Properties") {
                        if let Some(o) = model.object(u) {
                            if o.string("PropertyName") == "General.DrawResolution" {
                                let b = o.bytes("PropertyValueNumeric");
                                prop = Some(if b.len() >= 4 { u32::from_le_bytes(b[..4].try_into().unwrap()) } else { 0 });
                            }
                        }
                    }
                }
                *by_value.entry((kind.clone(), value)).or_default() += 1;
                if let Some(pv) = prop {
                    *by_value.entry(("property".into(), pv)).or_default() += 1;
                    if kind.starts_with("constant") && pv != value {
                        disagree += 1;
                    }
                }
                if value != 0 {
                    any = true;
                    *by_feature.entry((feature.clone(), value)).or_default() += 1;
                    if let Some(o) = out.as_mut() {
                        let _ = writeln!(o, "{}", serde_json::json!({"program": p, "layer": li, "renderer": ri, "kind": kind, "value": value, "property": prop, "featureSetPath": feature}));
                    }
                }
            }
        }
        programs_with_dr += any as usize;
    }
    println!("programs {} bound {programs} failed {failed} renderers {renderers}", paths.len());
    println!("shared rule transparency::draw_resolutions: programs failed {lib_failed}, renderer mismatches {lib_mismatch}");
    println!("semantic-111 resolution and renderer property values (kind, value) -> renderers:");
    for ((k, v), n) in &by_value {
        let v = if *v == u32::MAX { "-".to_string() } else { v.to_string() };
        println!("  {k:<11} {v:>3}  {n}");
    }
    println!("programs with a renderer DR != 0: {programs_with_dr}; constant vs property disagreements: {disagree}");
    println!("DR != 0 by FeatureSetPath:");
    for ((f, v), n) in &by_feature {
        let v = if *v == u32::MAX { "-".to_string() } else { v.to_string() };
        println!("  {v:>3}  {n:>5}  {f}");
    }
    println!("range record first 8 dwords -> renderers:");
    for (k, n) in &range_shapes {
        println!("  {n:>5}  {k}");
    }
    for (tier, v) in [("High", 3i32), ("VeryHigh", 4), ("Ultra", 5)] {
        let a = 3 - v;
        let c = (a + 2).clamp(0, 2);
        let mut lv = [0usize; 3];
        for ((k, dr), n) in &by_value {
            if k.starts_with("constant") || k == "no-input" || k == "range" {
                if *dr > 2 { lv[0] += n; continue; }
                lv[(a + *dr as i32).clamp(0, c) as usize] += n;
            }
        }
        println!("{tier}: renderers at full {} half {} quarter {} (constant/no-input DR only)", lv[0], lv[1], lv[2]);
    }
}
