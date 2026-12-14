//! clientsorc diagnosis (root round 29, item 4): what the Fallen death sprays and the Shaman's attack2 flash emit on
//! the CPU under the clip path's instance settings (`CastFx::from_bound_unit`: native seed, native slot rule,
//! native axes, `impact_host`, a static owner, velocity 0, `effect.isRunning` until the clip end), so their
//! particle sizes and lifetimes can be set against the 1080p camera. Nothing is tuned.
//!
//! Output: `$SPRAY_DUMP/<program>.jsonl` (`captureFrame` lines at the ticks in [`DUMP_TICKS`]) and
//! `<program>-layers.txt` (renderer classes and properties per layer); one `SPRAY` line per program with the
//! alive count per layer over time.

use std::fmt::Write as _;
use std::sync::Arc;

use d2r_particles::pvm::{EffectProgram, InstanceConfig, SeedPolicy, SlotRule, capture};

/// (program, seconds `effect.isRunning` holds: the clip end minus the event time, as the clip path's life).
const PROGRAMS: [(&str, f32); 3] = [
    ("data/hd/vfx/particles/character/enemy/fallen1/death/vfx_fallen_bloodspray.particles", 0.933_333_4 - 0.105),
    ("data/hd/vfx/particles/character/enemy/fallen1/death/vfx_fallen_bloodarc.particles", 0.933_333_4 - 0.300_000_04),
    ("data/hd/vfx/particles/character/enemy/fallenshaman1/attack2/vfx_fallenshaman1_attack1_cast.particles", 0.0),
];

/// 60 Hz ticks with a full capture line.
const DUMP_TICKS: [u64; 10] = [1, 2, 3, 6, 12, 18, 30, 45, 60, 90];

fn read_game(rel: &str) -> Vec<u8> {
    let root = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    d2r_assets::gamefiles::read_under(&root.join(".local/extracted"), rel).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn layers(p: &EffectProgram) -> String {
    let mut o = String::new();
    for (li, lp) in p.layers.iter().enumerate() {
        let _ = writeln!(o, "== layer {li} id {} source {}", lp.id, lp.source_uid);
        for (name, w) in &lp.attribute_defaults {
            let _ = writeln!(o, "  attribute {name} = f32 {:?}", w.map(f32::from_bits));
        }
        for (ri, r) in lp.renderers.iter().enumerate() {
            let inputs: Vec<&str> = r.inputs.iter().map(|i| i.name.as_str()).collect();
            let _ = writeln!(o, "  renderer {ri} class {} inputs {inputs:?}", r.class);
            match crate::map_particles::native_particles::renderer_properties(p, li, ri as u64) {
                Ok(props) => {
                    let _ = writeln!(o, "  renderer {ri} properties {props:?}");
                }
                Err(e) => {
                    let _ = writeln!(o, "  renderer {ri} properties error {e}");
                }
            }
        }
    }
    o
}

#[test]
#[ignore = "needs the installed game files (D2R_GAME_FILES); writes SPRAY_DUMP"]
fn fallen_death_sprays_dump() {
    let _ = d2r_assets::gamefiles::init_from_env();
    let out = std::path::PathBuf::from(std::env::var("SPRAY_DUMP").unwrap_or_else(|_| "spray-dump".into()));
    std::fs::create_dir_all(&out).unwrap();
    for (rel, running_s) in PROGRAMS {
        let stem = rel.rsplit('/').next().unwrap().trim_end_matches(".particles").to_string();
        let program = Arc::new(EffectProgram::bind(&read_game(rel)).unwrap());
        std::fs::write(out.join(format!("{stem}-layers.txt")), layers(&program)).unwrap();
        let plans = capture::plan(&program).unwrap();
        let mut cfg = InstanceConfig {
            seed: SeedPolicy::Native { root_word: d2r_particles::pvm::set::root_word_policy(rel, 1) },
            slot_rule: SlotRule::Native,
            effect_id: 2,
            native_axes: true,
            ..Default::default()
        };
        crate::map_particles::hitend::impact_host(rel, &mut cfg);
        let mut inst = crate::map_particles::cast::new_instance(program.clone(), cfg).unwrap();
        let q = crate::map_particles::diablo::heading_quat([1.0, 0.0, 0.0]);
        let mut lines = String::new();
        let mut peaks = vec![0usize; inst.layer_count()];
        let mut last_alive = vec![0u64; inst.layer_count()];
        let mut summary = Vec::new();
        for k in 1..=180u64 {
            let t = (k - 1) as f32 / 60.0;
            inst.set_owner_velocity([0.0; 3]);
            inst.set_owner_pose([0.0; 3], q);
            if t >= running_s && !inst.is_stopped() {
                inst.stop_effect();
            }
            inst.tick_frame(1.0 / 60.0).unwrap();
            for (l, p) in peaks.iter_mut().enumerate() {
                let a = inst.alive(l);
                *p = (*p).max(a);
                if a > 0 {
                    last_alive[l] = k;
                }
            }
            if DUMP_TICKS.contains(&k) {
                lines.push_str(&inst.frame_json(&plans, k, 64));
                lines.push('\n');
                summary.push(format!("t{k}:{:?}", (0..inst.layer_count()).map(|l| inst.alive(l)).collect::<Vec<_>>()));
            }
        }
        std::fs::write(out.join(format!("{stem}.jsonl")), lines).unwrap();
        println!("SPRAY {stem}: running {running_s:.3} s; alive per layer {}; peak {peaks:?}; last alive tick {last_alive:?}", summary.join(" "));
    }
}
