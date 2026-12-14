//! Named integer event payloads for the shared Telekinesis, Energy Shield and
//! Thunder Storm cast effect.
//!
//! - The shared cast accepted for beta used the Telekinesis profile with
//!   `D2R_TELE_TYPED_INT=1`. That prototype preserved each named integer
//!   in the event payload. For `light_cast_2` these fields are PID, Seed
//!   and EmittedCount. The single integer carrier retains only the last
//!   integer written, so distinct names can return the same value.
//!
//! - The MainBranch electrical layer compares
//!   the parity of an integer identifier with a separate integer selector. Through the single carrier both reads see
//!   the same field and every branch check requests removal (MainBranch 0 particles, layer 12 packs 0 records);
//!   with the named fields the original program keeps 256 of 276 checks (peak 288 points).
//! - Ported rules (unchanged from the prototype): only integer fields that are not the index semantic 0x300 and
//!   whose two endpoint values are bit-identical are staged (unequal endpoints and the index path stay on the
//!   former code); the built records reset per scope run; a named append stores the value under the declared name
//!   (16 slots per pending event); the extract of a declared name returns that field, lanes past its width 0;
//!   anything else falls through to the former single carrier.
//! - Off switch: `D2R_TYPED_INT=0` (the former single carrier only).
//! - UNRESOLVED (as recorded for the prototype): the native authored name-ID ABI and native event scheduling.

/// Off switch (unset or anything but "0" = ON).
pub const ENV: &str = "D2R_TYPED_INT";
/// Slots per pending event / particle (prototype `kMaxPayloadFloatSlots`).
pub const SLOTS: usize = 16;

/// Read once per process.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on_from(std::env::var(ENV).ok().as_deref()))
}
/// The decision of [`on`] for an [`ENV`] value (`None` = unset).
pub fn on_from(value: Option<&str>) -> bool {
    value.map_or(true, |v| v.trim() != "0")
}

/// `PayloadIntSlot`: one named integer field of a pending event / spawned particle.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct IntSlot {
    pub name_id: u32,
    pub width: u8,
    pub value: [i32; 4],
}

/// `BuiltPayloadInt`: an integer payload element built in the current scope run.
#[derive(Clone, Copy, Default, Debug)]
pub struct BuiltInt {
    pub valid: bool,
    pub element_id: u32,
    pub width: u8,
    pub value: [i32; 4],
}

/// The per-scope builder records (`builtPayloadInts`, 16).
#[derive(Clone, Copy, Default, Debug)]
pub struct Built(pub [BuiltInt; 16]);

impl Built {
    /// `resetPerScopeRun`.
    pub fn reset(&mut self) {
        for b in &mut self.0 {
            b.valid = false;
        }
    }
    /// `dispatchBuildPayloadElement` (prototype block): stage an integer element whose endpoints are equal.
    /// `a` / `b` are the endpoint lanes; `packed` the packed semantic; returns whether it was staged.
    pub fn build(&mut self, on: bool, is_int: bool, packed: u32, width: u8, element: u32, a: [i32; 4], b: [i32; 4]) -> bool {
        if !on || !is_int || packed == 0x300 || !(1..=4).contains(&width) {
            return false;
        }
        let w = width as usize;
        if a[..w] != b[..w] {
            return false;
        }
        let mut bits = [0i32; 4];
        bits[..w].copy_from_slice(&a[..w]);
        let rec = BuiltInt { valid: true, element_id: element, width, value: bits };
        let slot = match self.0.iter().position(|v| v.valid && v.element_id == element) {
            Some(i) => Some(i),
            None => self.0.iter().position(|v| !v.valid),
        };
        match slot {
            Some(i) => {
                self.0[i] = rec;
                true
            }
            None => false,
        }
    }
    /// The staged record of an element.
    pub fn find(&self, element: u32) -> Option<BuiltInt> {
        self.0.iter().find(|b| b.valid && b.element_id == element).copied()
    }
}

/// `appendPayload` (prototype block): store a built integer under its declared name in the pending slots.
pub fn append(on: bool, built: &Built, element: u32, name_id: u32, slots: &mut Vec<IntSlot>) {
    if !on || name_id == 0 {
        return;
    }
    let Some(b) = built.find(element) else { return };
    let rec = IntSlot { name_id, width: b.width, value: b.value };
    if let Some(d) = slots.iter_mut().find(|s| s.name_id == name_id) {
        *d = rec;
    } else if slots.len() < SLOTS {
        slots.push(rec);
    }
}

/// `extractPayloadElementI*` (prototype block): the lanes of the declared name, `None` = former path.
pub fn extract(on: bool, decl: u32, width: u8, slots: &[IntSlot]) -> Option<[i32; 4]> {
    if !on || decl == 0 {
        return None;
    }
    let s = slots.iter().find(|s| s.name_id == decl)?;
    let mut out = [0i32; 4];
    for i in 0..(width.min(4) as usize) {
        out[i] = if i < s.width as usize { s.value[i] } else { 0 };
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // typed01: PID = edf81142, Seed = d07208cc, EmittedCount = 073edc5a (existing internal name hashes).
    const PID: u32 = 0xedf8_1142;
    const SEED: u32 = 0xd072_08cc;

    #[test]
    fn named_fields_stay_independent() {
        let mut built = Built::default();
        assert!(built.build(true, true, 1, 1, 3, [7, 0, 0, 0], [7, 0, 0, 0]));
        assert!(built.build(true, true, 1, 1, 4, [1, 0, 0, 0], [1, 0, 0, 0]));
        let mut slots = Vec::new();
        append(true, &built, 3, PID, &mut slots);
        append(true, &built, 4, SEED, &mut slots);
        // The single carrier keeps only the last built integer (1) for both names; the named slots keep both.
        assert_eq!(extract(true, PID, 1, &slots), Some([7, 0, 0, 0]));
        assert_eq!(extract(true, SEED, 1, &slots), Some([1, 0, 0, 0]));
        assert_eq!(extract(true, 0x1234, 1, &slots), None);
        assert_eq!(extract(false, PID, 1, &slots), None);
        assert_eq!(extract(true, PID, 2, &slots), Some([7, 0, 0, 0]));
    }

    #[test]
    fn index_semantic_unequal_endpoints_and_off_are_not_staged() {
        let mut built = Built::default();
        assert!(!built.build(true, true, 0x300, 1, 1, [2, 0, 0, 0], [2, 0, 0, 0]));
        assert!(!built.build(true, true, 1, 1, 2, [2, 0, 0, 0], [3, 0, 0, 0]));
        assert!(!built.build(false, true, 1, 1, 3, [2, 0, 0, 0], [2, 0, 0, 0]));
        assert!(!built.build(true, false, 1, 1, 4, [2, 0, 0, 0], [2, 0, 0, 0]));
        assert!(!built.build(true, true, 1, 0, 5, [2, 0, 0, 0], [2, 0, 0, 0]));
        assert!(built.find(1).is_none() && built.find(2).is_none());
        // lanes past the width are not compared
        assert!(built.build(true, true, 1, 1, 6, [2, 9, 0, 0], [2, 8, 0, 0]));
        built.reset();
        assert!(built.find(6).is_none());
    }

    #[test]
    fn append_overwrites_same_name_and_caps_slots() {
        let mut built = Built::default();
        built.build(true, true, 1, 1, 1, [5, 0, 0, 0], [5, 0, 0, 0]);
        let mut slots = Vec::new();
        for n in 1..=20u32 {
            append(true, &built, 1, n, &mut slots);
        }
        assert_eq!(slots.len(), SLOTS);
        append(true, &built, 1, 1, &mut slots);
        assert_eq!(slots.len(), SLOTS);
        append(true, &built, 99, 77, &mut slots); // element not built
        assert!(slots.iter().all(|s| s.name_id != 77));
    }
}
