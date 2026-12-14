//! perfb pairfirst (root 09:27 item 1, cold-start commit peak): the grass/foliage facts worker
//! takes a window's foliage facts (and with the first foliage window the pair translations, on their
//! pairthread threads) before its grass prebuild.
//!
//! Evidence (GPU, pretrans night4 runs off / on / none / noload and n47 cold / kept, 2026-11-22):
//! the first grass prebuild creates the grass_clutter domain once (13-35 s with an empty translator
//! cache, 3 s warm). The foliage facts and the pair spawn of the first window queued behind it, so
//! the foliage pipelines (FOLIAGE_OPAQUE) came 17 s after it. No start window settled (bank_template
//! P3: every domain bound) before them, so each one kept its content-store copy and its CPU payload.
//! In every run the first store release followed FOLIAGE_OPAQUE by 0.1-1.7 s. Run off: commit
//! peak 12.08 GiB at +88 s, store release from +89 s (4.72 GiB freed).
//!
//! Change (AUTHORED host order, no rendering change): only the order on the worker. Each window
//! still gets the same grass and foliage facts, the same pair, and the same message to the frame
//! thread. The pair translations then run during the clutter setup. `D2R_PAIR_FIRST=0` restores
//! the former order (grass first).
use std::sync::OnceLock;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_PAIR_FIRST").map_or(true, |v| v.trim() != "0");
        println!(
            "906 PAIRFIRST {} (facts worker: foliage facts and the foliage pair spawn before the grass prebuild / clutter setup; D2R_PAIR_FIRST=0 = grass first)",
            if on { "on" } else { "OFF" }
        );
        on
    })
}
