//! early_vegetation (pretrans, root 09:40 / perfb cold-start k1): the start work of the first window's grass and
//! foliage facts that does not depend on any window starts when the grass domain exists, on its own thread, instead
//! of after the first window arrives on the facts worker.
//!
//! On the cold first start the facts worker did, for the first window, one after another:
//! 1. the first grass prebuild, which creates the grass_clutter domain (13-35 s cold);
//! 2. the window's foliage facts;
//! 3. the foliage pair thread (raw24 pair + bush prepass/opaque + light1124 caster pair, 17-26 s cold).
//!
//! No start window settles before the foliage pipelines exist, so every start window kept its content-store copy
//! until then (the commit peak). Of that chain, these parts take no window input:
//! - the grass_clutter domain (`GrassDomain::grass_clutter`, a `OnceLock`): created here; the first grass prebuild
//!   finds it (or waits for this creation instead of starting its own);
//! - the light1124 caster pair (`map_foliage_shadow::prepare(route)`) and the bush key-4 prepass
//!   (`map_foliage_opaque::warm_prepass(route)`): translated here and dropped; the pair thread's own calls
//!   later find the results in the translation cache (translator program builds only).
//!
//! The raw24 pair and the key-1 opaque pair read the window's first draw and stay on the pair thread.
//! Same requests, programs and results; only when they start changes.
//! `D2R_PRETRANS_EARLY=0` or `D2R_PRETRANS_PREFETCH=0`: off (all of it at the first window, as before).
//!
//! The prefetched clutter domain was always the Act I outdoors one
//! (`GrassDomain::grass_clutter`), also for a start level of another act, whose windows never ask for it: 0.5-2 s
//! of every join there and its shared assets. A plan of another act now prefetches the domains of the biomes its
//! start windows name (`generated::window_biome`, the rule of the windows' own grass facts), so the prefetch
//! creates what the first grass prebuild would create and nothing else. An Act I plan, a hybrid world and a run
//! without a plan keep the Act I domain at once, as before. `D2R_EARLY_BIOME=0`: the Act I domain always.

use std::sync::Arc;

use crate::map_grass as gr;

pub const ENV: &str = "D2R_PRETRANS_EARLY";

fn on(early: Option<&str>, prefetch: Option<&str>) -> bool {
    early.is_none_or(|v| v.trim() != "0") && prefetch.is_none_or(|v| v.trim() != "0")
}

pub const BIOME_ENV: &str = "D2R_EARLY_BIOME";

/// The clutter biomes the start prefetch creates. `act`: the open plan's act (0 = Act I; None: no
/// plan, or the switch is off). Act I and no plan: the Act I outdoors domain, as before (`window_biomes` is not
/// asked). Another act: the distinct biomes of the start windows in their order; a window without a resolved
/// biome names none (its first grass prebuild creates its domain, as before).
fn prefetch_biomes(act: Option<u32>, window_biomes: impl FnOnce() -> Vec<Option<String>>) -> Vec<String> {
    if act.is_none_or(|a| a == 0) {
        return vec![crate::map_clutter_draw::DEFAULT_BIOME.to_owned()];
    }
    let mut biomes: Vec<String> = Vec::new();
    for b in window_biomes().into_iter().flatten() {
        if !biomes.contains(&b) {
            biomes.push(b);
        }
    }
    biomes
}

/// Starts the window-independent grass/foliage start work (see the module text). Returns at once.
pub(super) fn start(workers: &super::scene_workers::Spawner, device: &wgpu::Device, queue: &wgpu::Queue, grass: Option<&Arc<gr::GrassDomain>>, foliage: bool, route: &str, start_keys: &[String]) {
    if !on(std::env::var(ENV).ok().as_deref(), std::env::var("D2R_PRETRANS_PREFETCH").ok().as_deref()) {
        println!("906 early1177: off ({ENV}=0 or D2R_PRETRANS_PREFETCH=0); the clutter domain and the foliage pass translations start at the first window");
        return;
    }
    // In-process builds have no translation cache to fill: only the clutter domain moves.
    let warm = foliage && crate::pretrans::client();
    let (device, queue, grass, route) = (device.clone(), queue.clone(), grass.cloned(), route.to_owned());
    // The plan's act selects the prefetched clutter biomes (`prefetch_biomes`).
    let act = super::generated::plan_area().map(|(act, _)| act).filter(|_| !std::env::var(BIOME_ENV).is_ok_and(|v| v.trim() == "0"));
    let start_keys = start_keys.to_vec();
    if grass.is_none() && !warm {
        return;
    }
    let spawned = workers.spawn("906 start prefetch (early1177)".into(), move |_| {
        let t0 = std::time::Instant::now();
        let (mut clutter_s, mut shadow_s, mut prepass_s) = (None, None, None);
        let mut biomes: Vec<String> = Vec::new();
        let mut jobs: Vec<Box<dyn FnOnce() + Send + '_>> = vec![];
        if let Some(gd) = &grass {
            jobs.push(Box::new(|| {
                let t = std::time::Instant::now();
                // The start windows' biomes wait for the plan's piece, which the start builds in any case.
                biomes = prefetch_biomes(act, || start_keys.iter().map(|k| super::generated::window_biome(k)).collect());
                for biome in &biomes {
                    let _ = gd.clutter_biome(&device, &queue, biome);
                }
                clutter_s = Some(t.elapsed().as_secs_f64());
            }));
        }
        if warm {
            jobs.push(Box::new(|| {
                let t = std::time::Instant::now();
                // A refusal is reported where the pair thread prepares the pair, as before.
                let _ = crate::map_foliage_shadow::prepare(&route);
                shadow_s = Some(t.elapsed().as_secs_f64());
            }));
            jobs.push(Box::new(|| {
                let t = std::time::Instant::now();
                crate::map_foliage_opaque::warm_prepass(&route);
                prepass_s = Some(t.elapsed().as_secs_f64());
            }));
        }
        crate::pretrans::at_once(jobs);
        let s = |v: Option<f64>| v.map_or("-".to_owned(), |v| format!("{v:.1} s"));
        println!(
            "906 early1177: start prefetch done in {:.1} s (clutter domain {} of {biomes:?}, light1124 caster pair {}, bush prepass {}; {ENV}=0 off, {BIOME_ENV}=0: the Act I domain always)",
            t0.elapsed().as_secs_f64(),
            s(clutter_s),
            s(shadow_s),
            s(prepass_s)
        );
        Ok(())
    });
    match spawned {
        Ok(_) => println!("906 early1177: clutter domain{} started at the grass domain ({ENV}=0 off)", if warm { ", light1124 caster pair and bush prepass translations" } else { "" }),
        Err(e) => println!("906 early1177: thread refused ({e}); everything starts at the first window"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn on_unless_either_switch_is_zero() {
        assert!(super::on(None, None));
        assert!(super::on(Some("1"), Some("")));
        assert!(!super::on(Some("0"), None));
        assert!(!super::on(None, Some(" 0")));
    }

    /// Only an Act I plan (or no plan) prefetches the Act I domain.
    #[test]
    fn the_prefetched_clutter_biomes_are_the_start_windows() {
        let act1 = vec![crate::map_clutter_draw::DEFAULT_BIOME.to_owned()];
        let unasked = || -> Vec<Option<String>> { panic!("Act I and no plan do not ask the windows") };
        assert_eq!(super::prefetch_biomes(None, unasked), act1, "no plan or the switch off: as before");
        assert_eq!(super::prefetch_biomes(Some(0), unasked), act1, "Act I: as before, at once");
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(super::prefetch_biomes(Some(3), || vec![s("act4_fort"), None, s("act4_mesa"), s("act4_fort")]), ["act4_fort", "act4_mesa"]);
        assert_eq!(super::prefetch_biomes(Some(3), || vec![None, None]), Vec::<String>::new(), "no resolved window: nothing");
        // A start window of another act with tiles of several biomes names Act I outdoors (the windows' rule).
        assert_eq!(super::prefetch_biomes(Some(4), || vec![s("act1_outdoors"), s("act5_snow")]), ["act1_outdoors", "act5_snow"]);
    }
}
