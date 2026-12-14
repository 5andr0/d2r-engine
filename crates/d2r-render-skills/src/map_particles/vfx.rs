//! vfx: the Vfx Quality particle budget of the map particles (rule: `d2r_quality::vfx`).
//!
//! Once per frame, after the frame's particle draws are selected, the drawn particle count (one per drawn
//! record; HYPOTHESIS for ribbon and mesh records) sets the medium collection LOD bias that the next frame's
//! live ticks read through `sim.lodQueryPoint` (`d2r_particles::pvm::lod`), like the original, which
//! sets it from the previous frame's rendered particle count before its simulation. The viewer has no
//! dynamic resolution scale: `drs` = 1, so only the count term acts.
//!
//! Ultra (the default, `D2R_VFX_QUALITY` unset) does nothing and keeps the bias at 0: the former behaviour.
//! Preparation runs with bias 0 (`lod::fixed_scope`), so prepared recordings and their cache identity do
//! not depend on the tier; recorded prefixes stay at LOD 0 (gap: the original simulates them live).
use d2r_particles::pvm::lod;
use d2r_quality::vfx::{ENV, Tier};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

/// Frames between two budget summary lines.
const REPORT_FRAMES: u64 = 600;

static TIER: AtomicU8 = AtomicU8::new(u8::MAX); // u8::MAX = not read yet
static FRAMES: AtomicU64 = AtomicU64::new(0);
static BIASED: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0); // (bias bits << 32) | count of the highest bias in the window

/// The selected tier: [`set_tier`], else `D2R_VFX_QUALITY` read at the first call, else Ultra.
pub fn tier() -> Tier {
    match TIER.load(Ordering::Relaxed) {
        u8::MAX => {
            let (t, unknown) = Tier::from_env();
            if let Some(v) = unknown {
                println!("906 vfx: {ENV}={v:?} is not low / medium / high / very-high / ultra / 0..4; Ultra (no budget)");
            }
            match TIER.compare_exchange(u8::MAX, t.0, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => {
                    announce(t, ENV);
                    t
                }
                Err(set) => Tier(set),
            }
        }
        v => Tier(v),
    }
}

/// Options binding: selects the tier from now on (takes effect on the next frame; Ultra clears the bias).
pub fn set_tier(t: Tier) {
    let t = Tier::from_stored(t.0 as i64);
    if TIER.swap(t.0, Ordering::Relaxed) != t.0 {
        announce(t, "Options");
    }
    if !t.budgeted() {
        lod::set_bias(0.0);
    }
}

fn announce(t: Tier, from: &str) {
    if t.budgeted() {
        let (lo, hi) = t.window();
        println!("906 vfx Vfx Quality {} ({from}): rendered particle budget {lo}..{hi} -> sim.lodQueryPoint bias 0..1 from the previous frame's drawn particles; preparation stays at bias 0", t.word());
    } else if from != ENV {
        println!("906 vfx Vfx Quality Ultra ({from}): no particle budget");
    }
}

/// Sets the next frame's bias from this frame's drawn particle count (no-op at Ultra).
pub fn note_frame(drawn: usize) {
    let t = tier();
    if !t.budgeted() {
        return;
    }
    let b = t.bias(drawn as u64, 1.0);
    lod::set_bias(b);
    let frames = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    if b > 0.0 {
        BIASED.fetch_add(1, Ordering::Relaxed);
    }
    let packed = ((b.to_bits() as u64) << 32) | (drawn.min(u32::MAX as usize) as u64);
    PEAK.fetch_max(packed, Ordering::Relaxed); // positive f32 bits order like the values
    if frames % REPORT_FRAMES == 0 {
        let biased = BIASED.swap(0, Ordering::Relaxed);
        let peak = PEAK.swap(0, Ordering::Relaxed);
        println!(
            "906 vfx frames {frames}: biased {biased} of the last {REPORT_FRAMES}; peak bias {:.3} at {} drawn particles; now bias {b:.3} at {drawn}",
            f32::from_bits((peak >> 32) as u32),
            peak & 0xffff_ffff
        );
    }
}

/// vfx integration checks. They change the process-wide tier and bias, so they are ignored by default and
/// run alone in one launch: `cargo test -p d2r-render-skills --features map-viewer --lib tests -- --ignored`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepared::packaging::{self, PackOptions, EffectSpec};
    use d2r_assets::prepared::{Inputs, Outputs, Preparer};
    use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy};
    use std::sync::{Arc, Mutex};

    static SERIAL: Mutex<()> = Mutex::new(());

    /// The original rule written out independently of `Tier::bias` (native resolution).
    fn expected(stored: u8, count: u64) -> f32 {
        let (lo, hi) = [(1000.0, 1800.0), (1500.0, 3500.0), (2000.0, 7000.0), (3000.0, 10000.0), (2147483646.0, 2147483647.0)][stored as usize];
        (((count as f64 - lo) / (hi - lo)).clamp(0.0, 1.0)) as f32
    }

    /// All five levels, selected by menu word through the Options binding, reach the original bias for the
    /// drawn count; Ultra keeps 0 at any count and switching back to Ultra clears a held bias.
    #[test]
    #[ignore = "changes the process-wide Vfx Quality tier and LOD bias"]
    fn five_levels_reach_bias() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let words = ["low", "medium", "high", "very-high", "ultra"];
        let counts = [0u64, 999, 1000, 1400, 1800, 2500, 3000, 4750, 6500, 7000, 10000, 50_000, 5_000_000];
        let mut lines = Vec::new();
        for (stored, w) in words.iter().enumerate() {
            let t = Tier::parse(w).expect("menu word");
            assert_eq!(t, Tier(stored as u8), "{w}");
            set_tier(t);
            assert_eq!(tier(), t);
            let mut row = Vec::new();
            for &c in &counts {
                note_frame(c as usize);
                let (got, want) = (lod::bias(), expected(stored as u8, c));
                assert!((got - want).abs() < 1e-6, "{w} at {c}: bias {got} != {want}");
                assert_eq!(got, t.bias(c, 1.0), "{w} at {c}");
                {
                    let _f = lod::fixed_scope();
                    assert_eq!(lod::applied(), 0.0, "{w} at {c}: preparation scope");
                }
                assert_eq!(lod::applied(), got, "{w} at {c}: live tick");
                row.push(format!("{c}:{got:.3}"));
            }
            lines.push(format!("{w:>9} window {:?}: {}", t.window(), row.join(" ")));
        }
        set_tier(Tier(0));
        note_frame(5000);
        assert_eq!(lod::bias(), 1.0);
        set_tier(Tier::ULTRA);
        assert_eq!(lod::bias(), 0.0, "Ultra clears the held bias");
        note_frame(5_000_000);
        assert_eq!(lod::bias(), 0.0);
        for l in &lines {
            eprintln!("vfx {l}");
        }
    }

    const SOURCES: [&str; 2] = ["data/hd/vfx/particles/env/vis/vfx_generic_vis_motes.particles", "data/hd/vfx/particles/env/act3/jungle/fx_gnatswarm_heavy.particles"];

    struct Pack(f32);
    impl Preparer for Pack {
        fn kind(&self) -> String {
            "vfx-test-pack".into()
        }
        fn params(&self) -> Vec<u8> {
            crate::prepared::packaging::pack_rev_tag().into_bytes() // Native vector field / soft ribbon pair (empty when both are off)
        }
        fn version(&self) -> u32 {
            1
        }
        fn label(&self) -> String {
            "vfx bias-independence (test)".into()
        }
        fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
            lod::set_bias(self.0); // the live bias while the cache converts (e.g. Low after heavy frames)
            let s = packaging::Session::new(input, "vfx")?;
            // Use the map packer's native billboard modes (vis). The default only admits modes 0 and 5.
            let opt = PackOptions { axial_quads: true, variant_seeds: 4, ..Default::default() };
            for (n, src) in SOURCES.iter().enumerate() {
                let spec = EffectSpec {
                    key: format!("1179vfx{n}"),
                    source: (*src).into(),
                    frames: 240,
                    sim: InstanceConfig { seed: SeedPolicy::Reference, ..Default::default() },
                    soft_ps: true,
                    atlas_screen_aligned: true,
                    lit: false,
                    withhold_capsule_quads: false,
                };
                assert_eq!(lod::applied(), self.0, "{src}: live bias before capture");
                let draws = packaging::pack_with(&s, &spec, &opt, out).map_err(|e| d2r_assets::Error(format!("{src}: {}", e.0)))?;
                assert!(draws > 0, "{src}: empty pack at bias {}", self.0);
                assert_eq!(lod::applied(), self.0, "{src}: live bias after capture");
            }
            s.write_textures(out)
        }
    }

    /// Prepared output does not depend on the live bias: the same entry converted under bias 0 and bias 1 is
    /// byte-identical (capture and seed-variant runs both sit in `fixed_scope`). Control: the same programs
    /// ticked live do react to bias 1, so the equality is not vacuous.
    #[test]
    #[ignore = "reads the installed game (D2R_GAME_FILES); changes the process-wide LOD bias; CPU only"]
    fn prepared_output_independent_of_bias() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        struct RestoreBias(f32);
        impl Drop for RestoreBias {
            fn drop(&mut self) {
                lod::set_bias(self.0);
            }
        }
        let _restore = RestoreBias(lod::bias());
        let files = d2r_assets::gamefiles::require();
        // Control: live ticks of the packed programs under bias 0 and 1.
        for src in SOURCES {
            let program = Arc::new(EffectProgram::bind(&files.read(src).unwrap()).unwrap());
            let mut means = Vec::new();
            for b in [0.0f32, 1.0] {
                lod::set_bias(b);
                let mut inst = EffectInstance::new(program.clone(), InstanceConfig { seed: SeedPolicy::Reference, ..Default::default() }).unwrap();
                let mut sum = 0usize;
                for _ in 0..240 {
                    inst.tick_frame(1.0 / 60.0).unwrap();
                    sum += (0..inst.layer_count()).map(|l| inst.alive(l)).sum::<usize>();
                }
                means.push(sum as f64 / 240.0);
            }
            eprintln!("vfx control {src}: mean live particles bias 0 {:.1}, bias 1 {:.1}", means[0], means[1]);
            assert!(means[1] < means[0], "{src} does not react to the bias");
        }
        let source = d2r_assets::prepared::InstalledGame;
        let mut trees = Vec::new();
        for b in [0.0f32, 1.0] {
            let dir = std::env::temp_dir().join(format!("vfx-pack-{}-{}", std::process::id(), b as u8));
            let _ = std::fs::remove_dir_all(&dir);
            let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
            let e = cache.ensure(&Pack(b), &source).unwrap_or_else(|e| panic!("bias {b}: {}", e.0));
            assert!(e.converted, "bias {b}: cache hit instead of conversion");
            for (n, src) in SOURCES.iter().enumerate() {
                let prefix = format!("bundles/fx-1179vfx{n}/");
                assert!(e.files.contains_key(&format!("{prefix}effect.d12")), "{src}: missing effect at bias {b}");
                assert!(
                    e.files.keys().any(|k| k.starts_with(&prefix) && k.ends_with("/mesh-preview.d12")),
                    "{src}: missing capture samples at bias {b}"
                );
            }
            assert!(e.files.keys().any(|k| k.ends_with("/billboard-mode.d12")), "bias {b}: native billboard modes untested");
            eprintln!("vfx bias {b}: {} output files, {} bytes", e.files.len(), e.files.values().map(|f| f.0).sum::<u64>());
            trees.push(e.files.clone());
            let _ = std::fs::remove_dir_all(&dir);
        }
        assert_eq!(trees[0].keys().collect::<Vec<_>>(), trees[1].keys().collect::<Vec<_>>(), "output lists differ");
        let diff: Vec<&String> = trees[0].iter().filter(|(k, v)| trees[1][*k] != **v).map(|(k, _)| k).collect();
        assert!(diff.is_empty(), "{} outputs differ under bias 1: {diff:?}", diff.len());
    }
}
