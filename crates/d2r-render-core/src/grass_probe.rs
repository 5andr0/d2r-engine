//! Run-time variant switches for the camp grass parity batch
//! (`bin/client-camp`). The batch sets a variant between shots in one launch, so every variant of a view
//! shares the build and the preload. Every switch is OFF by default and nothing here changes a source value;
//! each named switch only selects between two code paths that are being compared.
use std::sync::atomic::{AtomicU64, Ordering};

static FLAGS: AtomicU64 = AtomicU64::new(0);
/// Clutter layer keep mask (bit l = keep table layer l of every biome); 0 = keep all.
static LAYERS: AtomicU64 = AtomicU64::new(0);

/// Known switch names, in bit order.
pub const NAMES: &[&str] = &[
    "nograss",   // skip the frame grass blade draw
    "noclutter", // skip every terrain-layer Clutter draw (weighted, prepass, opaque, Standard)
    "nodecals", // receives_decals: skip the preset DecalDefinitionComponent decals (A/B in one launch)
    "nomodeldecals", // receives_decals: keep bit 16 off on the model decal receiver banks (A/B in one launch)
    "nolightmask", // Per-draw PS CB2[20].x from the setter word alone (A/B in one launch)
    "noatcolour", // skip the AlphaThreshold colour draws (which pixels they cover; A/B in one launch)
];

fn bit(name: &str) -> Option<u64> {
    NAMES.iter().position(|n| *n == name).map(|i| 1u64 << i)
}

/// Sets the active variant: a `+`-separated list of switch names ("base" or "" = all off).
pub fn set(variant: &str) -> Result<(), String> {
    let (mut f, mut layers) = (0u64, 0u64);
    for n in variant.split('+').map(str::trim).filter(|n| !n.is_empty() && *n != "base") {
        // `L<n>`: keep only the Clutter of terrain layer n (several L tokens keep several layers).
        if let Some(l) = n.strip_prefix('L').and_then(|l| l.parse::<u32>().ok()).filter(|l| *l < 10) {
            layers |= 1 << l;
            continue;
        }
        f |= bit(n).ok_or_else(|| format!("unknown grass probe switch {n:?} (known: {NAMES:?}, L0..L9)"))?;
    }
    FLAGS.store(f, Ordering::Relaxed);
    LAYERS.store(layers, Ordering::Relaxed);
    Ok(())
}

/// Whether switch `name` is on in the active variant.
pub fn on(name: &str) -> bool {
    bit(name).is_some_and(|b| FLAGS.load(Ordering::Relaxed) & b != 0)
}

/// Zeroes the CB11 Clutter entry counts (rows `b*10 + l`, .x) of the layers outside the active `L` mask, so
/// the original placement CS places only the kept layers' models. No-op without an `L` token.
pub fn mask_clutter_layers(c11: &mut [u8]) {
    let keep = LAYERS.load(Ordering::Relaxed);
    if keep == 0 {
        return;
    }
    for b in 0..4usize {
        for l in 0..10usize {
            if keep & (1 << l) == 0 {
                let at = (b * 10 + l) * 16;
                c11[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
            }
        }
    }
}
