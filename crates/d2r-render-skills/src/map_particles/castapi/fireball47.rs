//! CL1.skill-47 Fire Ball: the trail program's Default_Billboard sparks.
//!
//! `vfx_fireball_trail.particles` carries two Default_Billboard renderers in BillboardingMode 2 (AxisAligned):
//! layer 8 and layer 10, 19 recorded sparks at the 25 Hz Range. Each has `Diffuse.DiffuseMap =
//! data/hd/vfx/textures/debug/white.texture`, a `Diffuse.Color` and `MonsterFade`. The original draws that
//! material with the default pair `vs_popcorn_default_v` #37 / `ps_popcorn_default_p` #181 (wiki Hydra source scene,
//! restore_birth). The pair multiplies the white map by `Diffuse.Color`.
//!
//! The cast pack ran these renderers through the camp axial port on the retained Uber binding
//! ("legacy-unverified", shaders 0/192). That binding has no Diffuse slot, and the sample colour stayed at the
//! `Color.Color` default `[1, 1, 1, 1]`, so the sparks drew white. The pack now selects packaging's
//! `default_billboard_mode2` for this one program: the original pair, `material[1] = 1`, `material[28] = 0`,
//! additive, per-frame `axis-camera.d12` and the authored `Diffuse.Color` / `MonsterFade.Fade` sample fields
//! (`live_particles`). The property set is asserted by packaging (`default_pair_props`). A program outside that set
//! refuses the pack instead of drawing a guess.
//!
//! `D2R_FIREBALL_SPARKS47=0` restores the former white axial draw. The cast entry parameters get a token, so cached
//! packs rebuild.
//!
//! Open (not covered here): the explosion's mode-4 Default_Billboard capsules (`vfx_exp_arrow_explode` layer 7) keep the
//! capsule binding. The Diffuse.Color capsule rule of enchant lives only in the native_particles record path.

/// The Fire Ball trail program (missiles.txt `fireball` -> `vfx_fireball_trail`).
pub const PROGRAM: &str = "data/hd/vfx/particles/missiles/fireball/vfx_fireball_trail.particles";
/// `D2R_FIREBALL_SPARKS47=0`: the trail sparks keep the former axial Uber binding (white).
pub const SPARKS_ENV47: &str = "D2R_FIREBALL_SPARKS47";

fn sparks_on47() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(SPARKS_ENV47).map_or(true, |v| v.trim() != "0" && v.trim() != "off"))
}

/// Packaging `default_billboard_mode2` for the trail program only.
pub fn default_pair47(source: &str) -> bool {
    sparks_on47() && source.eq_ignore_ascii_case(PROGRAM)
}

/// Cast entry parameter token, so an entry packed with the other choice is not reused.
pub fn sparks_params47() -> &'static str {
    if sparks_on47() { " fireball-default-sparks47" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast::{missile_pack_options, missile_pack_spec, plan, variant_seeds, MissilePlan};
    use crate::prepared::packaging::{pack_with, PackOptions, Session};
    use d2r_assets::prepared::{Cache, ExtractedRoots, Inputs, Mode, Outputs, Preparer};
    use serde_json::Value;
    use std::path::PathBuf;

    fn extracted() -> PathBuf {
        PathBuf::from(std::env::var_os("D2R_ROOT").expect("D2R_ROOT")).join(crate::map_particles::cast::EXTRACTED)
    }

    /// The trail and explosion programs, packed exactly as `CastSorc` packs them: the cast base options, then
    /// `missile_pack_options` (`.0` = false skips the hook: the former options).
    struct Pack47(bool);
    impl Preparer for Pack47 {
        fn kind(&self) -> String {
            // prepared::Cache keeps one ready entry per kind: one kind per variant.
            format!("cast-fireball47-test-{}", if self.0 { "hook" } else { "former" })
        }
        fn version(&self) -> u32 {
            1
        }
        fn label(&self) -> String {
            "fireball47 trail pack".into()
        }
        fn params(&self) -> Vec<u8> {
            format!("hook {}{}", self.0, crate::prepared::packaging::pack_rev_tag()).into_bytes() // Native vector field / soft ribbon pair (empty when both are off)
        }
        fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
            let read = |rel: &str| input.game(rel).map(|b| b.to_vec()).map_err(|e| e.0);
            let p: MissilePlan = plan(&read, 47).map_err(d2r_assets::Error)?;
            let s = Session::new(input, "cast_fireball47")?;
            let spec = missile_pack_spec(&p);
            let base = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: variant_seeds(), ..Default::default() };
            let mut opt = missile_pack_options(&spec, &p, base.clone());
            if !self.0 {
                opt.default_billboard_mode2 = false;
            }
            pack_with(&s, &spec, &opt, out)?;
            // The explosion (ExplosionMissile `explodingarrowexp`), packed through the same options function.
            let x = p.subs.iter().find(|sp| sp.plan.missile == "explodingarrowexp").ok_or_else(|| d2r_assets::Error("no explodingarrowexp sub-plan".into()))?;
            let xspec = missile_pack_spec(&x.plan);
            pack_with(&s, &xspec, &missile_pack_options(&xspec, &x.plan, base.clone()), out)?;
            out.put("exp47.txt", format!("{} {} {} {}", x.plan.bundle_key(), x.plan.program, x.plan.range_frames, p.speed_world_per_s).into_bytes())?;
            out.put("key47.txt", p.bundle_key().into_bytes())
        }
    }

    #[test]
    fn sparks_hook_only_for_the_trail_program() {
        if std::env::var_os(SPARKS_ENV47).is_some() {
            return; // an explicit switch decides
        }
        assert!(default_pair47(PROGRAM));
        assert!(default_pair47(&PROGRAM.to_ascii_uppercase()));
        assert!(!default_pair47("data/hd/vfx/particles/missiles/exp_arrow_explode/vfx_exp_arrow_explode.particles"));
        assert!(!default_pair47("data/hd/vfx/particles/missiles/fire_bolt/vfx_firebolt_trail.particles"));
        assert_eq!(sparks_params47(), " fireball-default-sparks47");
    }

    /// Installed trail: under the cast hook the Default_Billboard mode-2 sparks pack with the original default pair
    /// and the authored Diffuse.Color; without it they pack on the axial legacy binding with the white default colour.
    #[test]
    #[ignore = "packs the installed Fire Ball trail (D2R_ROOT)"]
    fn trail_sparks_take_the_default_pair_and_diffuse_color() {
        if std::env::var_os(SPARKS_ENV47).is_some() {
            return;
        }
        let root = extracted();
        let dir = std::env::temp_dir().join(format!("fireball47-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::open(&dir, Mode::On).unwrap();
        let mut white_before = 0;
        for hook in [false, true] {
            let e = cache.ensure(&Pack47(hook), &ExtractedRoots(vec![root.clone()])).unwrap();
            let key = String::from_utf8(e.read("key47.txt").unwrap().to_vec()).unwrap();
            let bundle = format!("bundles/fx-{key}");
            let json: Value = serde_json::from_slice(&e.read(&format!("{bundle}/effect.json")).unwrap()).unwrap();
            let effect = crate::map_particles::ParticleEffect::load(PROGRAM, &e.path(&bundle), &e.path("")).unwrap();
            let records = json["records"].as_array().unwrap();
            let sparks: Vec<&Value> = records.iter().filter(|r| r["featureSetPath"].as_str().is_some_and(|f| f.ends_with("Default_Billboard.pkma"))).collect();
            let layers: std::collections::BTreeSet<u64> = sparks.iter().map(|r| r["layer"].as_u64().unwrap()).collect();
            assert_eq!(layers, [8u64, 10].into_iter().collect(), "hook {hook}: Default_Billboard layers");
            let (mut live, mut colored, mut white, mut faded) = (0usize, 0usize, 0usize, 0usize);
            let mut first = None;
            for r in &sparks {
                let folder = r["folder"].as_str().unwrap();
                let rec = effect.records.iter().find(|x| x.folder.ends_with(folder.rsplit('/').next().unwrap())).expect("spark record loaded");
                let shaders: Vec<u64> = r["shaders"].as_array().unwrap().iter().map(|x| x["index"].as_u64().unwrap_or(u64::MAX)).collect();
                if hook {
                    assert_eq!(shaders, [37, 181], "layer {}: default pair vs_popcorn_default_v #37 / ps_popcorn_default_p #181", r["layer"]);
                    assert!(rec.additive && rec.files.contains_key("billboard-source.d12") && rec.files.contains_key("axis-camera.d12"));
                    assert!(!rec.files.contains_key("billboard-mode.d12"), "the default pair VS billboards itself");
                    assert_eq!((u32::from_le_bytes(rec.material[4..8].try_into().unwrap()), rec.physical), (1, 0), "material[1], material[28]");
                } else {
                    assert_ne!(shaders, [37, 181]);
                    assert!(rec.files.contains_key("billboard-mode.d12"));
                }
                for f in 0..rec.store.frames() {
                    let s = rec.store.frame(f).unwrap().sample;
                    if s[304..308] != 1u32.to_le_bytes() {
                        continue;
                    }
                    live += 1;
                    let c: [f32; 4] = std::array::from_fn(|k| f32::from_le_bytes(s[112 + 4 * k..116 + 4 * k].try_into().unwrap()));
                    let fade = f32::from_le_bytes(s[200..204].try_into().unwrap());
                    first.get_or_insert((r["layer"].as_u64().unwrap(), f, c, fade));
                    if c == [1.; 4] {
                        white += 1;
                    } else {
                        colored += 1;
                    }
                    if hook && fade != 0. {
                        faded += 1;
                    }
                }
            }
            println!("fireball47 hook {hook}: {} spark records (layers {layers:?}), {live} live samples: {colored} coloured, {white} white, {faded} with MonsterFade.Fade; first {first:?}", sparks.len());
            assert!(live > 0, "hook {hook}: live spark samples");
            if hook {
                assert_eq!(white, 0, "authored Diffuse.Color replaces the white default");
                assert!(faded > 0, "MonsterFade.Fade written");
            } else {
                white_before = white;
            }
        }
        assert!(white_before > 0, "the former binding drew the white default colour");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The run-time path: the cast draws `NativeEffect::frames` of a live instance (cast `effect.frames`), which
    /// converts every sample again with `native_particles::native_records` (168 rule for mode 2, enchant capsule rule for
    /// mode 4). Prints, per Default_Billboard record group, the shader pair, the live colour at raw 64 and the
    /// installed renderer properties of the explosion capsules.
    #[test]
    #[ignore = "packs and runs the installed Fire Ball trail and explosion (D2R_ROOT)"]
    fn live_default_billboard_colour_and_installed_material() {
        use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
        use std::sync::Arc;
        let root = extracted();
        let dir = std::env::temp_dir().join(format!("fireball47-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::open(&dir, Mode::On).unwrap();
        let read = |rel: &str| d2r_assets::gamefiles::read_under(&root, rel).map(|b| b.to_vec()).map_err(|e| e.to_string());
        for hook in [false, true] {
            let e = cache.ensure(&Pack47(hook), &ExtractedRoots(vec![root.clone()])).unwrap();
            let trail_key = String::from_utf8(e.read("key47.txt").unwrap().to_vec()).unwrap();
            let exp = String::from_utf8(e.read("exp47.txt").unwrap().to_vec()).unwrap();
            let w: Vec<&str> = exp.split(' ').collect();
            let (exp_key, exp_program, exp_range, speed): (&str, &str, f32, f32) = (w[0], w[1], w[2].parse().unwrap(), w[3].parse().unwrap());
            for (key, program, range, velocity) in [(trail_key.as_str(), PROGRAM, 50.0f32, speed), (exp_key, exp_program, exp_range, 0.0)] {
                if !hook && program != PROGRAM {
                    continue; // the explosion is the same in both variants
                }
                let bundle = format!("bundles/fx-{key}");
                let json: Value = serde_json::from_slice(&e.read(&format!("{bundle}/effect.json")).unwrap()).unwrap();
                let effect = crate::map_particles::ParticleEffect::load(program, &e.path(&bundle), &e.path("")).unwrap();
                let native = crate::map_particles::native_particles::NativeEffect::load(&root, effect.clone()).unwrap();
                let prog = Arc::new(EffectProgram::bind(&read(program).unwrap()).unwrap());
                // The run-time instance settings of a cast unit (cast), moved like the pack's missile host (the
                // trail's sparks are emitted only while the owner moves).
                let host = crate::prepared::packaging::EffectFlight {
                    sim: InstanceConfig { seed: SeedPolicy::Native { root_word: 17 }, slot_rule: SlotRule::Native, effect_id: 1, missile_frames: Some((range, 25.0)), native_axes: true, ..Default::default() },
                    velocity: [0.0, 0.0, velocity], q: [0.0, 0.0, 0.0, 1.0], range_s: Some(range / 25.0),
                };
                use crate::prepared::packaging::EffectSimulation;
                let mut vm: EffectInstance = host.instance(prog.clone()).unwrap();
                // per (layer, mode, shader pair): live samples, white, first colour
                let mut groups: std::collections::BTreeMap<(u64, u32, String), (usize, usize, Option<[f32; 4]>)> = Default::default();
                for f in 0..150 {
                    host.before_frame(&mut vm, f);
                    host.tick_frame(&mut vm, f).unwrap();
                    host.after_frame(&vm, f);
                    let frames = native.frames(&vm).unwrap();
                    for (r, (rec, f)) in effect.records.iter().zip(&frames).enumerate() {
                        let m = json["records"].as_array().unwrap().iter().find(|m| m["part"].as_u64() == Some(rec.part as u64)).unwrap();
                        if !m["featureSetPath"].as_str().is_some_and(|x| x.ends_with("Default_Billboard.pkma")) || f.sample[304..308] != 1u32.to_le_bytes() {
                            continue;
                        }
                        let c: [f32; 4] = std::array::from_fn(|k| f32::from_le_bytes(f.sample[112 + 4 * k..116 + 4 * k].try_into().unwrap()));
                        let pair = m["shaders"].as_array().unwrap().iter().map(|x| format!("{}#{}", x["family"].as_str().unwrap_or("?"), x["index"])).collect::<Vec<_>>().join("/");
                        let g = groups.entry((m["layer"].as_u64().unwrap(), native.configs[r].mode, pair)).or_default();
                        g.0 += 1;
                        g.1 += (c == [1.; 4]) as usize;
                        g.2.get_or_insert(c);
                    }
                }
                for ((layer, mode, pair), (live, white, first)) in &groups {
                    println!("fireball47 live hook {hook} {key}: layer {layer} mode {mode} {pair}: {live} live samples, {white} white, first colour {first:?}");
                }
                if program != PROGRAM {
                    for li in groups.keys().map(|g| g.0 as usize).collect::<std::collections::BTreeSet<_>>() {
                        for ri in 0..4u64 {
                            if let Ok(props) = crate::map_particles::native_particles::renderer_properties(&prog, li, ri) {
                                let keep: Vec<_> = props.iter().filter(|(k, _)| !k.contains('.') || k.starts_with("General.") || k.starts_with("Transparent") || k.starts_with("Diffuse") || k.starts_with("MonsterFade")).collect();
                                println!("fireball47 installed material {exp_program} layer {li} renderer {ri}: {keep:?}");
                            }
                        }
                    }
                }
                assert!(!groups.is_empty(), "{key}: live Default_Billboard samples");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
