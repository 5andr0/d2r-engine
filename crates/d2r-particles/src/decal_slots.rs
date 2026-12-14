//! Decal texture slots (diablo D2, monfx decal plan): the three decal texture namespaces
//! and the per-decal slot request that fills the eight u16 slots of the 112-byte record ([`crate::decal`]).
//!
//! SOURCE (STATIC):
//! - Three namespaces, one shared texture array each: RGB (capacity 84, source format tag 58, BC1 sRGB),
//!   NRM (42, tag 61, BC3), MISC (252, tag 63, BC4). Shader bindings t30 / t31 / t32 in that order.
//! - A fresh namespace fills its free list ascending 0..capacity-1; a new key pops the LAST free slot.
//! - Registry: entries {FNV-1a 64 of the raw decorated path bytes, slot, refs}, sorted by hash. Equality is hash only.
//!   An existing hash adds a reference and returns the same slot; exhaustion returns 0xffff.
//! - Release: refs - 1; at zero the slot returns to the free list and the entry is removed. 0xffff is ignored.
//! - Decorated path: the prefix before the last case-sensitive ".texture", then "$", the selector, ".texture".
//! - Request order: slot 0 RGB (diffuseMap, flag 1), 1 A (diffuseMap, no flag guard), 2 NRM (normalMap, flag 2),
//!   4 R / 5 G / 6 B (ormMap, flags 4 / 8 / 16), 3 A (ormMap, flag 64), 7 R (extra path, flag 32).
//!   Slots 0 and 2 live in RGB and NRM, all others in MISC.
//! - Default alpha: the manager decorates data/hd/global/textures/default_decal_A.texture to `..._A$A.texture` and
//!   allocates its MISC slot first, at construction. A request whose slot 1 stayed 0xffff uses that slot. Releasing a
//!   decal never frees the permanent default slot.
//!
//! Array size (decal plan item 2, SOURCE, static read 2026-11-22): extent `1 << n` and mip count `n` with n = 9 from the
//! renderer description's default filler; the quality preset function is applied with preset 0 (no change) on the only
//! renderer construction path. See [`DECAL_ARRAY_LOG2`].
//! The physical upload (per-mip copy of the requested top-left region) belongs to the GPU side. The legacy
//! particle path's request flags (six booleans to flags; decal07 measured 0x5f) are taken from the caller as is.

/// Shader binding order of the three namespaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecalNamespace {
    Rgb = 0,
    Nrm = 1,
    Misc = 2,
}

impl DecalNamespace {
    /// Layer capacity of a fresh namespace (SOURCE).
    pub const fn capacity(self) -> u32 {
        match self {
            Self::Rgb => 84,
            Self::Nrm => 42,
            Self::Misc => 252,
        }
    }
    /// Source texture format tag (SOURCE): 58 BC1 sRGB, 61 BC3, 63 BC4.
    pub const fn format_tag(self) -> u16 {
        match self {
            Self::Rgb => 58,
            Self::Nrm => 61,
            Self::Misc => 63,
        }
    }
}

/// Decal array mip parameter n (SOURCE): every namespace array is `1 << n` square with `n` mips (512 x 512, 9 mips).
/// The unused preset table would give 7 / 8 / 9 / 9 for presets 1..4.
pub const DECAL_ARRAY_LOG2: u32 = 9;
/// Array extent and mip count derived from [`DECAL_ARRAY_LOG2`] (SOURCE shifts: not n + 1 mips).
pub const fn decal_array_shape() -> (u32, u32) {
    (1 << DECAL_ARRAY_LOG2, DECAL_ARRAY_LOG2)
}

pub const NO_SLOT16: u32 = 0xffff;
pub const DEFAULT_ALPHA_SOURCE: &str = "data/hd/global/textures/default_decal_A.texture";

/// Which source path a slot reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecalPath {
    Diffuse,
    Normal,
    Orm,
    Extra,
}

/// One record slot's request recipe (SOURCE, in request order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRecipe {
    pub slot: usize,
    pub path: DecalPath,
    pub selector: &'static str,
    /// None = no flag guard.
    pub flag: Option<u8>,
    pub namespace: DecalNamespace,
}

pub const SLOT_RECIPES: [SlotRecipe; 8] = [
    SlotRecipe { slot: 0, path: DecalPath::Diffuse, selector: "RGB", flag: Some(1), namespace: DecalNamespace::Rgb },
    SlotRecipe { slot: 1, path: DecalPath::Diffuse, selector: "A", flag: None, namespace: DecalNamespace::Misc },
    SlotRecipe { slot: 2, path: DecalPath::Normal, selector: "NRM", flag: Some(2), namespace: DecalNamespace::Nrm },
    SlotRecipe { slot: 4, path: DecalPath::Orm, selector: "R", flag: Some(4), namespace: DecalNamespace::Misc },
    SlotRecipe { slot: 5, path: DecalPath::Orm, selector: "G", flag: Some(8), namespace: DecalNamespace::Misc },
    SlotRecipe { slot: 6, path: DecalPath::Orm, selector: "B", flag: Some(16), namespace: DecalNamespace::Misc },
    SlotRecipe { slot: 3, path: DecalPath::Orm, selector: "A", flag: Some(64), namespace: DecalNamespace::Misc },
    SlotRecipe { slot: 7, path: DecalPath::Extra, selector: "R", flag: Some(32), namespace: DecalNamespace::Misc },
];

/// FNV-1a 64 (offset 0xcbf29ce484222325, prime 0x100000001b3) over the raw path bytes (SOURCE).
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// `<prefix before the last ".texture">$<selector>.texture`; None without the extension (SOURCE refuses).
pub fn decorate(path: &str, selector: &str) -> Option<String> {
    let at = path.rfind(".texture")?;
    Some(format!("{}${selector}.texture", &path[..at]))
}

/// One namespace registry (one shared texture array).
#[derive(Debug, Clone)]
pub struct Namespace {
    pub kind: DecalNamespace,
    free: Vec<u32>,
    /// (hash, slot, refs), sorted by hash.
    entries: Vec<(u64, u32, u32)>,
}

impl Namespace {
    pub fn new(kind: DecalNamespace) -> Self {
        Self { kind, free: (0..kind.capacity()).collect(), entries: Vec::new() }
    }
    /// Acquire the slot of a decorated path: same hash = same slot plus a reference; new = pop the last free slot.
    pub fn acquire(&mut self, decorated: &str) -> u32 {
        let h = fnv1a64(decorated.as_bytes());
        let at = self.entries.partition_point(|e| e.0 < h);
        if let Some(e) = self.entries.get_mut(at).filter(|e| e.0 == h) {
            e.2 += 1;
            return e.1;
        }
        let Some(slot) = self.free.pop() else {
            return NO_SLOT16;
        };
        self.entries.insert(at, (h, slot, 1));
        slot
    }
    /// Drop one reference. 0xffff is ignored; an unallocated slot is an error (SOURCE diagnoses it).
    pub fn release(&mut self, slot: u32) -> crate::Result<()> {
        if slot == NO_SLOT16 {
            return Ok(());
        }
        let Some(at) = self.entries.iter().position(|e| e.1 == slot) else {
            return crate::fail(&format!("decal {:?} slot {slot} is not allocated", self.kind));
        };
        self.entries[at].2 -= 1;
        if self.entries[at].2 == 0 {
            self.entries.remove(at);
            self.free.push(slot);
        }
        Ok(())
    }
    pub fn refs(&self, slot: u32) -> u32 {
        self.entries.iter().find(|e| e.1 == slot).map_or(0, |e| e.2)
    }
    pub fn live(&self) -> usize {
        self.entries.len()
    }
}

/// The source paths of one decal request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecalPaths {
    pub diffuse: Option<String>,
    pub normal: Option<String>,
    pub orm: Option<String>,
    pub extra: Option<String>,
}

/// The decal texture manager: three namespaces plus the permanent default alpha slot.
#[derive(Debug, Clone)]
pub struct DecalTextures {
    pub rgb: Namespace,
    pub nrm: Namespace,
    pub misc: Namespace,
    pub default_alpha: u32,
    /// Decorated path per acquired (namespace, slot) for the upload side: one copy per channel texture.
    pub requested: Vec<(DecalNamespace, u32, String)>,
}

impl Default for DecalTextures {
    fn default() -> Self {
        Self::new()
    }
}

impl DecalTextures {
    pub fn new() -> Self {
        let mut misc = Namespace::new(DecalNamespace::Misc);
        let path = decorate(DEFAULT_ALPHA_SOURCE, "A").expect("default alpha path");
        let default_alpha = misc.acquire(&path);
        Self {
            rgb: Namespace::new(DecalNamespace::Rgb),
            nrm: Namespace::new(DecalNamespace::Nrm),
            misc,
            default_alpha,
            requested: vec![(DecalNamespace::Misc, default_alpha, path)],
        }
    }
    fn ns(&mut self, kind: DecalNamespace) -> &mut Namespace {
        match kind {
            DecalNamespace::Rgb => &mut self.rgb,
            DecalNamespace::Nrm => &mut self.nrm,
            DecalNamespace::Misc => &mut self.misc,
        }
    }
    /// ECS definition request flags (SOURCE): 0x60 | the five channel enables as bits 1, 2, 4, 8, 16.
    pub fn definition_flags(enables: [bool; 5]) -> u8 {
        enables.iter().enumerate().fold(0x60, |f, (i, on)| if *on { f | (1 << i) } else { f })
    }
    /// One decal request: the eight slot indices in record order, acquired in source order. A path that is missing or
    /// empty, a missing ".texture", or a clear flag leaves its slot 0xffff. Slot 1 falls back to the default alpha.
    pub fn request(&mut self, paths: &DecalPaths, flags: u8) -> [u32; 8] {
        let mut out = [NO_SLOT16; 8];
        for r in SLOT_RECIPES {
            let path = match r.path {
                DecalPath::Diffuse => &paths.diffuse,
                DecalPath::Normal => &paths.normal,
                DecalPath::Orm => &paths.orm,
                DecalPath::Extra => &paths.extra,
            };
            let Some(path) = path.as_deref().filter(|p| !p.is_empty()) else { continue };
            if r.flag.is_some_and(|f| flags & f == 0) {
                continue;
            }
            let Some(decorated) = decorate(path, r.selector) else { continue };
            let slot = self.ns(r.namespace).acquire(&decorated);
            if slot != NO_SLOT16 && !self.requested.iter().any(|(k, s, _)| *k == r.namespace && *s == slot) {
                self.requested.push((r.namespace, slot, decorated));
            }
            out[r.slot] = slot;
        }
        if out[1] == NO_SLOT16 {
            out[1] = self.default_alpha;
        }
        out
    }
    /// Release one decal's slots; the permanent default alpha slot is skipped (SOURCE).
    pub fn release(&mut self, slots: &[u32; 8]) -> crate::Result<()> {
        for r in SLOT_RECIPES {
            let slot = slots[r.slot];
            if r.namespace == DecalNamespace::Misc && slot == self.default_alpha {
                continue;
            }
            self.ns(r.namespace).release(slot)?;
            if slot != NO_SLOT16 && self.ns(r.namespace).refs(slot) == 0 {
                self.requested.retain(|(k, s, _)| !(*k == r.namespace && *s == slot));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blood() -> DecalPaths {
        DecalPaths {
            diffuse: Some("data/hd/vfx/textures/decal/t_fx_blood_splaters_decal_03_alb.texture".into()),
            normal: Some("data/hd/vfx/textures/decal/t_fx_blood_splaters_decal_03_nrm.texture".into()),
            orm: Some("data/hd/vfx/textures/decal/t_fx_blood_pool_decal_organic_02_orm.texture".into()),
            extra: None,
        }
    }

    #[test]
    fn array_shape_is_512_with_9_mips() {
        assert_eq!(decal_array_shape(), (512, 9));
    }
    #[test]
    fn fnv_and_decoration() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(
            decorate("data/hd/global/textures/default_decal_A.texture", "A").unwrap(),
            "data/hd/global/textures/default_decal_A$A.texture"
        );
        assert_eq!(decorate("x.texture.texture", "RGB").unwrap(), "x.texture$RGB.texture");
        assert_eq!(decorate("x.dds", "RGB"), None);
    }

    /// The blood decal's slots through the source allocator (legacy flags 0x5f as measured in decal07): the default
    /// alpha takes MISC 251, then RGB 83, A 250, NRM 41, R 249, G 248, B 247, ORM A 246; slot 7 stays empty.
    #[test]
    fn blood_decal_slots_follow_the_allocator() {
        let mut t = DecalTextures::new();
        assert_eq!(t.default_alpha, 251);
        let s = t.request(&blood(), 0x5f);
        assert_eq!(s, [83, 250, 41, 246, 249, 248, 247, NO_SLOT16]);
        // The same decal again shares every slot.
        let s2 = t.request(&blood(), 0x5f);
        assert_eq!(s2, s);
        assert_eq!(t.misc.refs(250), 2);
        assert_eq!(t.requested.len(), 8);
        t.release(&s2).unwrap();
        t.release(&s).unwrap();
        assert_eq!(t.misc.live(), 1);
        assert_eq!(t.rgb.live() + t.nrm.live(), 0);
        assert_eq!(t.requested.len(), 1);
        // Freed slots return to the end of the free list: the next new key takes the last freed one.
        let again = t.request(&blood(), 0x5f);
        assert_eq!(again[0], 83);
    }

    #[test]
    fn missing_alpha_uses_the_default_slot_and_exhaustion_returns_ffff() {
        let mut t = DecalTextures::new();
        let paths = DecalPaths { diffuse: Some("a.texture".into()), ..Default::default() };
        let flags = DecalTextures::definition_flags([false; 5]);
        assert_eq!(flags, 0x60);
        let s = t.request(&paths, flags);
        // RGB needs flag 1: empty. A has no guard: a.texture$A in MISC.
        assert_eq!(s[0], NO_SLOT16);
        assert_eq!(s[1], 250);
        let none = t.request(&DecalPaths::default(), 0x7f);
        assert_eq!(none[1], t.default_alpha);
        t.release(&none).unwrap();
        assert_eq!(t.misc.refs(t.default_alpha), 1);
        let mut rgb = Namespace::new(DecalNamespace::Rgb);
        for i in 0..84 {
            assert_ne!(rgb.acquire(&format!("p{i}$RGB.texture")), NO_SLOT16);
        }
        assert_eq!(rgb.acquire("full$RGB.texture"), NO_SLOT16);
        assert!(rgb.release(500).is_err());
        assert!(rgb.release(NO_SLOT16).is_ok());
    }
}
