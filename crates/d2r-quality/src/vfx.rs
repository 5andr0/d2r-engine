//! Vfx Quality: the original particle budget and its LOD bias (STATIC unless marked).
//!
//! The option stores 0..4 (Low, Medium, High, Very High, Ultra; descriptor default 3 = Very High) and its setter
//! keeps `stored + 1` as the budget key. Once per frame, before the particle simulation, the original computes:
//! - `load = clamp((count - lo) / (hi - lo), 0, 1)`, `count` = particles rendered in the previous frame and
//!   `[lo, hi]` = the key's window ([`window`]);
//! - `f = max(load, 1 - clamp(2 * sqrt(drs) - 1, 0, 1))`, `drs` = the dynamic-resolution scale (1.0 at native
//!   resolution, where the second term is 0);
//! - the particle medium collection's LOD bias = `clamp(f, -1, 1)`.
//!
//! The authored effects read that bias through `sim.lodQueryPoint` (308 installed programs, 471 layers, all in
//! their per-frame scopes: DATA, `vfx-census`) and spawn fewer particles as it rises (CPU test,
//! `vfx-lod`). No other reader of the key was found. The original count is the per-draw particle count
//! summed over the frame's rendered particle draws; the viewer's equivalent is one particle per drawn record
//! (HYPOTHESIS for ribbon and mesh records).
//!
//! The viewer default stays Ultra (no budget, bias 0), the former behaviour. Selector: `D2R_VFX_QUALITY`
//! (low / medium / high / very-high / ultra, or the stored value 0..4). The `Settings.json` key name
//! "Vfx Quality" is a HYPOTHESIS (wiki row name; absent from the reference file).

/// The selector variable.
pub const ENV: &str = "D2R_VFX_QUALITY";

/// One Vfx Quality value (the stored option value 0..4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier(pub u8);

impl Tier {
    /// Ultra: no budget (window up to `i32::MAX`), the viewer default.
    pub const ULTRA: Tier = Tier(4);
    /// Very High: the option descriptor default of the original client.
    pub const VERY_HIGH: Tier = Tier(3);

    /// From the stored value, clamped to 0..4 like the option descriptor.
    pub fn from_stored(stored: i64) -> Self {
        Tier(stored.clamp(0, 4) as u8)
    }

    /// Menu word or stored value; `None` for anything else.
    pub fn parse(s: &str) -> Option<Self> {
        let w = s.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        Some(match w.as_str() {
            "low" | "0" => Tier(0),
            "medium" | "1" => Tier(1),
            "high" | "2" => Tier(2),
            "very-high" | "veryhigh" | "3" => Tier(3),
            "ultra" | "4" => Tier(4),
            _ => return None,
        })
    }

    /// `D2R_VFX_QUALITY`, else Ultra. An unknown value counts as Ultra and is reported in the second field.
    pub fn from_env() -> (Self, Option<String>) {
        match std::env::var(ENV) {
            Ok(v) => match Tier::parse(&v) {
                Some(t) => (t, None),
                None => (Tier::ULTRA, Some(v)),
            },
            Err(_) => (Tier::ULTRA, None),
        }
    }

    /// Menu word.
    pub fn word(self) -> &'static str {
        ["Low", "Medium", "High", "Very High", "Ultra"][self.0.min(4) as usize]
    }

    /// The budget key the setter stores (`stored + 1`).
    pub fn key(self) -> u8 {
        self.0.min(4) + 1
    }

    /// The particle count window `[lo, hi]` of this tier.
    pub fn window(self) -> (i32, i32) {
        window(self.key())
    }

    /// Whether the tier can ever produce a nonzero bias at native resolution.
    pub fn budgeted(self) -> bool {
        self.window().0 < i32::MAX - 1
    }

    /// Budget load of the previous frame's rendered particle count.
    pub fn load(self, count: u64) -> f32 {
        let (lo, hi) = self.window();
        let c = count.min(i32::MAX as u64) as f32;
        ((c - lo as f32) / (hi - lo) as f32).clamp(0.0, 1.0)
    }

    /// The medium collection LOD bias for the next frame (`drs` = dynamic-resolution scale, 1.0 = native).
    pub fn bias(self, count: u64, drs: f32) -> f32 {
        let resolution = 1.0 - (2.0 * drs.max(0.0).sqrt() - 1.0).clamp(0.0, 1.0);
        self.load(count).max(resolution).clamp(-1.0, 1.0)
    }
}

/// The original budget table, key 1..5 (stored value + 1): rendered particle count window `[lo, hi]`.
/// Key 5 (Ultra) is effectively unlimited. Keys outside 1..5 fall back to key 5.
pub fn window(key: u8) -> (i32, i32) {
    match key {
        1 => (1000, 1800),
        2 => (1500, 3500),
        3 => (2000, 7000),
        4 => (3000, 10000),
        _ => (2147483646, 2147483647),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_bias() {
        assert_eq!(Tier(0).window(), (1000, 1800));
        assert_eq!(Tier::VERY_HIGH.window(), (3000, 10000));
        assert!(!Tier::ULTRA.budgeted());
        assert!(Tier(0).budgeted());
        // Ultra never biases at native resolution, even at any count.
        assert_eq!(Tier::ULTRA.bias(u64::MAX, 1.0), 0.0);
        assert_eq!(Tier::ULTRA.bias(50_000, 1.0), 0.0);
        // Low: 1000 -> 0, 1400 -> 0.5, 1800 and above -> 1.
        assert_eq!(Tier(0).bias(900, 1.0), 0.0);
        assert_eq!(Tier(0).bias(1400, 1.0), 0.5);
        assert_eq!(Tier(0).bias(5000, 1.0), 1.0);
        // Very High: 6500 -> 0.5.
        assert_eq!(Tier::VERY_HIGH.bias(6500, 1.0), 0.5);
        // Dynamic resolution: drs 0.25 -> sqrt 0.5 -> 2*0.5-1 = 0 -> resolution term 1.
        assert_eq!(Tier::ULTRA.bias(0, 0.25), 1.0);
        // drs 0.5625 -> sqrt 0.75 -> 0.5 -> term 0.5.
        assert_eq!(Tier::ULTRA.bias(0, 0.5625), 0.5);
    }

    #[test]
    fn words() {
        assert_eq!(Tier::parse("very-high"), Some(Tier(3)));
        assert_eq!(Tier::parse("Very High"), Some(Tier(3)));
        assert_eq!(Tier::parse("LOW"), Some(Tier(0)));
        assert_eq!(Tier::parse("4"), Some(Tier::ULTRA));
        assert_eq!(Tier::parse("5"), None);
        assert_eq!(Tier::from_stored(9), Tier::ULTRA);
        assert_eq!(Tier(2).word(), "High");
        assert_eq!(Tier(2).key(), 3);
    }
}
