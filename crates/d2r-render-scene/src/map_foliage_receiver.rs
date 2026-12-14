//! bush receiver: Foliage reads the directional shadow array, as the original does.
//!
//! STATIC (`ps_foliage_p` keys 0 and 1, the opaque and the weighted
//! foliage colour programs): both read t39 (the directional shadow array) through s6
//! (comparison) and s3 (PCSS blocker search, filter modes 4/5):
//! - key light: slice 0, matrix CB10[14..17], filter mode CB10[31].w, texel CB10[30].zw;
//!   inside `CB1[0].x == 1` (directional) and `CB1[2].w == 0`;
//! - character light: slice 1, matrix CB10[18..21], filter mode CB10[33].w, texel CB10[32].zw;
//!   `1 + CB10[49].x * (s - 1)` scales all direct light.
//!
//! These are the rows `map_shadows::ReceiverRows` writes for the terrain (PS CB10 rows 14..33,
//! 48, 49). Before this module the Foliage23 caller left t39 NULL (a matched NULL read folded to
//! zero) and the foliage bank carried zero rows 14..33, so both shadow branches were skipped.
//!
//! The port (ON by default; `D2R_FOLIAGE_SHADOW=0` turns it off, the same switch as the
//! light1124 foliage casters):
//! - the receiving Foliage23 caller keeps t39 (eleven NULL images instead of twelve; s3 and s6
//!   stay live), [`d2r_shader_iridia::caller_projection::foliage_policy::RECEIVER_NULLS`];
//! - t39 binds the shared shadow array and s3/s6 bind the original samplers of the shadow
//!   targets (the same objects the terrain receiver binds);
//! - each frame the receiver rows go into PS root 24 (b10) of every foliage group root, only
//!   while the shadow array is bound and the key light selects `slice0 * slice1`
//!   (`CB1[2].w == 0`, as `patch_terrain_bank` checks).
//!
//! t40 (spot shadows) stays a NULL slot: it is read only inside the spot-light loop, whose count
//! (`(t4 >> 16) & 255`) is zero in every consumed t4 (map_lights writes no spot records).

/// Off switch shared with the foliage casters (light1124).
pub const SHADOW_ENV: &str = "D2R_FOLIAGE_SHADOW";
/// PS root of b10 in the 28-root bank (stage 1 * 14 + 10).
pub const PS_B10_ROOT: usize = 24;
/// PS root of b1 (key light rows).
pub const PS_B1_ROOT: usize = 15;
const BLOCK: usize = 1536;

/// A switch value: only "0" turns it off.
pub fn switch_on(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}
/// The foliage receiver is on unless `D2R_FOLIAGE_SHADOW=0` (read once).
pub fn receiver_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var(SHADOW_ENV).ok().as_deref()))
}

/// The shared directional shadow array (t39) and the original s3 / s6 samplers.
#[derive(Clone)]
pub struct ShadowReceiver {
    pub array: wgpu::TextureView,
    pub s3: wgpu::Sampler,
    pub s6: wgpu::Sampler,
}

/// True when the key-light block (PS b1, 1536 B) selects `slice0 * slice1` (`CB1[2].w == 0`).
pub fn key_light_selects_slices(b1: &[u8]) -> bool {
    b1.len() == BLOCK && b1[2 * 16 + 12..2 * 16 + 16] == [0; 4]
}
/// True when the key light is one of the two types whose shadow reads are gated by CB10[31].w
/// (`CB1[0].x` == 1 or 2, integer compare). STATIC: any other type runs an ungated 4-tap
/// slice-0 filter. `map_environment::setter_rows` writes type 1 and `CB1[2].w = 0` for every
/// bank, so neither the skip nor the ungated path is expected.
pub fn key_light_gated(b1: &[u8]) -> bool {
    b1.len() == BLOCK && matches!(u32::from_le_bytes(b1[0..4].try_into().unwrap()), 1 | 2)
}

/// Writes receiver rows (`map_shadows::ReceiverRows::rows`) into one PS b10 block (1536 B).
pub fn patch_b10(b10: &mut [u8], rows: &[(usize, [f32; 4])]) -> Result<(), String> {
    if b10.len() != BLOCK {
        return Err(format!("PS b10 block is {} B, expected {BLOCK}", b10.len()));
    }
    for (row, v) in rows {
        if *row >= BLOCK / 16 {
            return Err(format!("receiver row {row} outside b10"));
        }
        for (i, x) in v.iter().enumerate() {
            let at = row * 16 + i * 4;
            b10[at..at + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
    Ok(())
}

/// Patches the receiver rows into every group of a grouped foliage frame (group-major,
/// `SETTER_ROOTS[1..]` order: roots 3, 10, 14, 15, 17, 24). Groups whose key light does not
/// select the slices are left unchanged. Returns the number of patched groups.
pub fn patch_grouped_frame(bytes: &mut [u8], setter_roots: &[usize], rows: &[(usize, [f32; 4])]) -> Result<usize, String> {
    let roots = &setter_roots[1..];
    let k = roots.len();
    let b10 = roots.iter().position(|r| *r == PS_B10_ROOT).ok_or("PS b10 is not a setter root")?;
    let b1 = roots.iter().position(|r| *r == PS_B1_ROOT).ok_or("PS b1 is not a setter root")?;
    if bytes.len() % (k * BLOCK) != 0 {
        return Err("grouped foliage frame size".into());
    }
    let (mut patched, mut skipped, mut ungated) = (0, 0, 0);
    for g in bytes.chunks_mut(k * BLOCK) {
        let key = &g[b1 * BLOCK..(b1 + 1) * BLOCK];
        ungated += usize::from(!key_light_gated(key));
        if !key_light_selects_slices(key) {
            skipped += 1;
            continue;
        }
        patch_b10(&mut g[b10 * BLOCK..(b10 + 1) * BLOCK], rows)?;
        patched += 1;
    }
    // light1124 review note 2/3: a non-zero count is printed once per process.
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if (skipped > 0 || ungated > 0) && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("906 FOLIAGE_SHADOW: {skipped} foliage group(s) skipped (CB1[2].w != 0), {ungated} with key-light type not 1/2 (ungated slice-0 filter); expected 0");
    }
    Ok(patched)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_turns_off_only_on_zero() {
        assert!(switch_on(None));
        assert!(switch_on(Some("1")));
        assert!(switch_on(Some("")));
        assert!(!switch_on(Some("0")));
        assert!(!switch_on(Some(" 0 ")));
    }

    #[test]
    fn grouped_frame_patch_writes_b10_rows_of_selecting_groups() {
        let roots = crate::map_foliage::SETTER_ROOTS;
        let k = roots.len() - 1;
        let mut bytes = vec![0u8; 2 * k * BLOCK];
        // group 1: key light CB1[2].w != 0 (not the slice product)
        let b1 = roots[1..].iter().position(|r| *r == 15).unwrap();
        bytes[k * BLOCK + b1 * BLOCK + 44..k * BLOCK + b1 * BLOCK + 48].copy_from_slice(&1f32.to_le_bytes());
        let rows = vec![(14, [1.0, 2.0, 3.0, 4.0]), (31, [0.5, 0.25, 0.125, f32::from_bits(3)])];
        assert_eq!(patch_grouped_frame(&mut bytes, &roots, &rows).unwrap(), 1);
        let b10 = roots[1..].iter().position(|r| *r == 24).unwrap() * BLOCK;
        let f = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(f(b10 + 14 * 16 + 8), 3.0);
        assert_eq!(u32::from_le_bytes(bytes[b10 + 31 * 16 + 12..b10 + 31 * 16 + 16].try_into().unwrap()), 3);
        // the second group is untouched
        assert!(bytes[k * BLOCK + b10..k * BLOCK + b10 + BLOCK].iter().all(|b| *b == 0));
        assert!(patch_b10(&mut [0u8; 16], &rows).is_err());
        let mut b1 = vec![0u8; BLOCK];
        assert!(!key_light_gated(&b1));
        b1[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert!(key_light_gated(&b1) && key_light_selects_slices(&b1));
        assert!(patch_grouped_frame(&mut [0u8; 7], &roots, &rows).is_err());
    }

    /// STATIC: the receiving caller's NULL / dead-sampler sets differ from the source host's only
    /// by t39 and s3/s6.
    #[test]
    fn receiver_sets_drop_only_t39_and_its_samplers() {
        use d2r_shader_iridia::caller_projection::foliage_policy as fp;
        let (n, d) = fp::null_sets(true);
        let (n0, d0) = fp::null_sets(false);
        assert_eq!(n0.iter().copied().filter(|s| *s != 39).collect::<Vec<_>>(), n);
        assert_eq!(d0.iter().copied().filter(|s| !matches!(s, 3 | 6)).collect::<Vec<_>>(), d);
        assert_eq!(fp::fixture_set(fp::PS, &fp::receiver_fixtures_for(fp::PS)), Some(true));
        assert_eq!(fp::fixture_set(fp::PS, &fp::fixtures_for(fp::PS)), Some(false));
        assert_eq!(fp::fixture_set(fp::PS0, &fp::receiver_fixtures_for(fp::PS0)), Some(true));
        assert_eq!(fp::fixture_set(fp::PS, &fp::receiver_fixtures_for(fp::PS0)), None);
    }
}
