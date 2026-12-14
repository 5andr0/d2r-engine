//! Census of the installed SoftParticles ribbon renderers and the
//! soft ribbon pair selection of the packaging HOOK. CPU only.
//! Gate: every SoftParticles ribbon renderer that gets a ribbon pair (plain, CorrectDeformation or Atlas)
//! also selects the SOFT_PARTICLES=1 variant of that pair; the VS stays the hard pair's VS, the PS differs.
use super::shaders::{Features, Uber};
use std::cell::RefCell;
use std::sync::Arc;

#[test]
#[ignore = "installed game files (D2R_GAME_FILES); CPU only"]
fn soft_ribbon_census() {
    let g = d2r_assets::gamefiles::require();
    let uber = Uber::new(&|rel| g.read(rel).map(Arc::from)).unwrap();
    let paths: Vec<String> = g.paths().filter(|p| p.ends_with(".particles")).map(str::to_owned).collect();
    let (mut programs, mut ribbons, mut soft_ribbons, mut paired) = (0usize, 0usize, 0usize, 0usize);
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for path in &paths {
        let Ok(bytes) = g.read(path) else { continue };
        let Ok(program) = d2r_particles::pvm::EffectProgram::bind(&bytes) else { continue };
        programs += 1;
        for li in 0..program.layers.len() {
            let Ok(sources) = super::renderer_props(&program, li) else { continue };
            for r in sources {
                if r.props.num("GeometryRibbon") == 0 {
                    continue;
                }
                ribbons += 1;
                if r.props.num("SoftParticles") == 0 {
                    continue;
                }
                soft_ribbons += 1;
                let d = r.props.words("SoftParticles.SoftnessDistance").ok().and_then(|w| w.first().copied()).map(f32::from_bits);
                let blend = r.props.num_or("Transparent.Type", r.props.num_or("Transparency.Type", 2)); // packaging additive rule (sorccold overrides not applied)
                let additive = (r.props.num("Transparent") != 0 || r.props.num("Transparency") != 0) && blend <= 1;
                let lit = r.props.num("FastLit") != 0 || r.props.num("FullLit") != 0;
                // (soft, [VS sha, PS sha]) of every selection the ribbon builders make.
                let seen: RefCell<Vec<(bool, [String; 2])>> = RefCell::default();
                let select = |f: &Features, soft: bool| {
                    let mut f = f.clone();
                    if soft {
                        f.insert("SOFT_PARTICLES".into(), "1".into());
                    }
                    let sel = uber.select(&f, true);
                    if let Ok(s) = &sel {
                        seen.borrow_mut().push((soft, [s[0].1.sha256.clone(), s[1].1.sha256.clone()]));
                    }
                    sel
                };
                let num = |n: &str| r.props.num(n);
                let words = |n: &str| r.props.words(n).ok().map(<[u32]>::to_vec);
                let mut kinds = Vec::new();
                for soft in [false, true] {
                    match crate::map_particles::enchant::ribbon_source(&num, additive, false, 1, &|f| select(f, soft)) {
                        Ok(Some((name, _))) => kinds.push(format!("{name}{}", if soft { " soft" } else { "" })),
                        Ok(None) => {}
                        Err(e) => failures.push(format!("{path} layer {li} renderer {}: {} pair (soft {soft}): {}", r.ri, "ribbon", e.0)),
                    }
                    match crate::map_particles::atlasribbon::ribbon_atlas_source(&num, &words, additive, false, 1, &|f| select(f, soft)) {
                        Ok(Some(_)) => kinds.push(format!("atlas{}", if soft { " soft" } else { "" })),
                        Ok(None) => {}
                        Err(e) => failures.push(format!("{path} layer {li} renderer {}: atlas pair (soft {soft}): {}", r.ri, e.0)),
                    }
                }
                let s = seen.borrow();
                let hard: Vec<&[String; 2]> = s.iter().filter(|x| !x.0).map(|x| &x.1).collect();
                let softs: Vec<&[String; 2]> = s.iter().filter(|x| x.0).map(|x| &x.1).collect();
                if !hard.is_empty() {
                    paired += 1;
                    if softs.len() != hard.len() {
                        failures.push(format!("{path} layer {li} renderer {}: {} hard pairs, {} soft pairs", r.ri, hard.len(), softs.len()));
                    }
                    for (h, s) in hard.iter().zip(&softs) {
                        if h[0] != s[0] || h[1] == s[1] {
                            failures.push(format!("{path} layer {li} renderer {}: soft pair VS same {} PS differs {}", r.ri, h[0] == s[0], h[1] != s[1]));
                        }
                    }
                }
                let stem = path.rsplit('/').next().unwrap_or(path);
                rows.push(format!("{stem} layer {li} renderer {} softness {:?} additive {additive} lit {lit} atlas {} deform {} pairs {:?}", r.ri, d, num("Atlas"), num("CorrectDeformation"), kinds));
            }
        }
    }
    for r in &rows {
        eprintln!("softribbon {r}");
    }
    eprintln!("softribbon programs {programs}, ribbon renderers {ribbons}, SoftParticles ribbons {soft_ribbons}, with a ribbon pair {paired}, failures {}", failures.len());
    if let Some(p) = std::env::var_os("SOFTRIBBON_OUT") {
        std::fs::write(p, serde_json::to_vec_pretty(&serde_json::json!({"programs": programs, "ribbons": ribbons, "soft_ribbons": soft_ribbons, "paired": paired, "rows": rows, "failures": failures})).unwrap()).unwrap();
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
