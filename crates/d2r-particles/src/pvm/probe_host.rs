//! The bounded host of the reference probe that recorded the Oblivion
//! Knight skull missile captures (`artifacts/oblivion-knight-effects149/probe`, run flags of the
//! `captures-staged-birth/missile-*/receipt.json` receipts). Opt-in per instance
//! (`EffectInstance::new_probe_host`); without it the functions below stay refused (fail closed).
//!
//! What the profile reproduces, each an exact port of the probe source:
//! - `xform_w2w_f_masked` mask 11 (`chain_mask11_history.h` `ChainMask11::apply`): the owner history row of
//!   the host frame (previous/current translation + quaternion, optional interpolation fractions).
//! - `xform_w2l_{f,d}_masked` (`dispatchXformW2LShared`): mask 107 = inverse of the PREVIOUS owner pose of the
//!   history row (D2R_KNIGHT_MASK107_HISTORY); in the init scope with D2R_KNIGHT_EQUAL_BIRTH the inverse of
//!   the current scene local-to-world; any other mask the generic inverse of the scene local-to-world.
//! - `scene.orientation_{f,fu}_norm` (D2R_KNIGHT_SOURCE_ORIENTATION with D2R_ICE_NATIVE_AXIS_SELECTOR=0):
//!   the bounded selector-0 identity-owner rule; every other input is refused.
//! - `effect.axisUp` / `effect.axisForward` (D2R_ICE_NATIVE_AXIS_SELECTOR=0, `dispatchSpecial`): the native
//!   selector-0 owner vectors on an identity-rotation owner (Up = column 1, Forward = -column 2, no
//!   normalisation); any other owner rotation is refused.
//! - source identities (D2R_ICE_SOURCE_IDENTITIES, `effect_runtime.cpp` spawn): per layer
//!   self = layer index << 32 | reservation counter, parent = the emitter's self identity.
//! - `scene.intersect` (D2R_NOVA_NO_SCENE_HIT): no hit, lane 3 = +inf.
//! - `dxformdt_l2w_f_masked`, `dxformdt_w2l_f_masked` and the three light functions are reference
//!   warn-and-zero stubs in probe (probe.txt `SIM_ISSUE ... FunctionCall stub`), so the profile writes
//!   the zero value of the return bank. The 887b host (light pool, mask 17 velocity) is NOT used here.
//!
//! Not reproduced (UNRESOLVED, not needed for the recordings): the native mask 107 derivative, native
//! birth interpolation and the native generate recipe. The recordings carry the reference behaviour.

/// One owner history row (`ChainMask11::History`, D2MTX011 row layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnerHistory {
    pub previous_t: [f32; 3],
    pub current_t: [f32; 3],
    pub previous_q: [f32; 4],
    pub current_q: [f32; 4],
    pub interpolate: u32,
    pub fraction_a: f32,
    pub fraction_b: f32,
}
impl OwnerHistory {
    /// Non-interpolated row from two poses (the row form of the 168 flight history: interpolate 0,
    /// fractions 1 / 0).
    pub fn from_poses(previous: &super::native_host::Pose, current: &super::native_host::Pose) -> OwnerHistory {
        OwnerHistory { previous_t: previous.t, current_t: current.t, previous_q: previous.q, current_q: current.q, interpolate: 0, fraction_a: 1.0, fraction_b: 0.0 }
    }
    /// `ChainMask11::valid`
    pub fn valid(&self) -> bool {
        if self.previous_t.iter().chain(&self.current_t).any(|x| !x.is_finite()) {
            return false;
        }
        for q in [self.previous_q, self.current_q] {
            let mut n = 0.0f32;
            for x in q {
                if !x.is_finite() {
                    return false;
                }
                n += x * x;
            }
            if (n - 1.0).abs() > 1e-4 {
                return false;
            }
        }
        self.interpolate <= 1
            && self.fraction_a.is_finite()
            && self.fraction_b.is_finite()
            && (0.0..=1.0).contains(&self.fraction_a)
            && (0.0..=1.0).contains(&self.fraction_b)
    }
}

/// Parse a D2MTX011 owner history file (`ChainMask11::load`): magic, row count, rows of 68 bytes.
pub fn parse_history_d2mtx011(bytes: &[u8], frames: usize) -> Result<Vec<OwnerHistory>, String> {
    if bytes.len() < 12 || &bytes[..8] != b"D2MTX011" {
        return Err("mask11 history header".into());
    }
    let n = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if n != frames {
        return Err(format!("mask11 history count {n} != frames {frames}"));
    }
    if bytes.len() != 12 + 68 * n {
        return Err("mask11 history size / trailing bytes".into());
    }
    let f = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let o = 12 + 68 * i;
        let h = OwnerHistory {
            previous_t: [f(o), f(o + 4), f(o + 8)],
            current_t: [f(o + 12), f(o + 16), f(o + 20)],
            previous_q: [f(o + 24), f(o + 28), f(o + 32), f(o + 36)],
            current_q: [f(o + 40), f(o + 44), f(o + 48), f(o + 52)],
            interpolate: u32::from_le_bytes(bytes[o + 56..o + 60].try_into().unwrap()),
            fraction_a: f(o + 60),
            fraction_b: f(o + 64),
        };
        if !h.valid() {
            return Err(format!("mask11 history row {i} invalid"));
        }
        rows.push(h);
    }
    Ok(rows)
}

/// The probe host profile (flags of the 168 skull capture receipts).
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeHost {
    /// D2R_KNIGHT_MASK107_HISTORY: `xform_w2l` mask 107 reads the history row.
    pub mask107_history: bool,
    /// D2R_KNIGHT_EQUAL_BIRTH: in the init scope mask 107 uses the current scene local-to-world.
    pub equal_birth: bool,
    /// D2R_KNIGHT_SOURCE_ORIENTATION with D2R_ICE_NATIVE_AXIS_SELECTOR=0.
    pub source_orientation: bool,
    /// D2R_NOVA_NO_SCENE_HIT.
    pub no_scene_hit: bool,
    /// D2R_ICE_NATIVE_AXIS_SELECTOR=0 (`effect.axisUp` / `effect.axisForward`).
    pub native_axis_selector0: bool,
    /// D2R_ICE_SOURCE_IDENTITIES: spawned particles carry the source (self, parent) identity pair; the
    /// renderer SelfID / ParentID inputs (semantic 9 / 10) read it.
    pub source_identities: bool,
    /// Explicit history rows by host frame (D2R_CHAIN_MASK11_HISTORY). `None` = each frame's row is built
    /// from the owner poses (`set_owner_pose`): previous = pose of the last simulation tick, current = this
    /// tick's pose (first tick: previous = current), interpolate 0.
    pub rows: Option<Vec<OwnerHistory>>,
}
impl ProbeHost {
    /// The flag set of the 168 skull capture receipts (all four colours).
    pub fn skull_capture(rows: Option<Vec<OwnerHistory>>) -> ProbeHost {
        ProbeHost { mask107_history: true, equal_birth: true, source_orientation: true, no_scene_hit: true, native_axis_selector0: true, source_identities: true, rows }
    }
}

/// 168 capture owner speed along +Z (HD units / s; probe main.cpp D2R_EMITTER_SPEED_Z=22).
pub const SKULL_CAPTURE_SPEED_Z: f32 = 22.0;
/// The 168 capture simulation settings (receipts of `captures-staged-birth/missile-*`): reference
/// seed, D2R_SEED_SLOT (seed not offset by the slot = `SlotRule::Native`), missile 40 frames at 25 Hz,
/// camera (3, 2, 13.46875); the stubs of the profile are reference warn-and-zero stubs.
pub fn skull_capture_config() -> super::InstanceConfig {
    super::InstanceConfig {
        seed: super::SeedPolicy::Reference,
        slot_rule: super::SlotRule::Native,
        allow_reference_stubs: true,
        missile_frames: Some((40.0, 25.0)),
        camera_position: [3.0, 2.0, 13.468_75],
        ..Default::default()
    }
}
/// Owner translation of host frame `frame` of the 168 capture (`emitterL2W.m[2][3] = speed * frame/60`).
pub fn skull_capture_owner_t(frame: u64) -> [f32; 3] {
    [0.0, 0.0, SKULL_CAPTURE_SPEED_Z * (frame as f32 / 60.0)]
}

/// Per-tick view of the profile (the selected history row).
#[derive(Clone, Copy, Debug)]
pub struct ProbeFrame {
    pub mask107_history: bool,
    pub equal_birth: bool,
    pub source_orientation: bool,
    pub no_scene_hit: bool,
    pub native_axis_selector0: bool,
    pub row: OwnerHistory,
}

pub type V = [f32; 3];
pub type Q = [f32; 4];
/// `ChainMask11::mul`
pub fn mul(a: Q, b: Q) -> Q {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
/// `ChainMask11::inv`
pub fn inv(q: Q) -> Q {
    [-q[0], -q[1], -q[2], q[3]]
}
/// `ChainMask11::rotate` (the probe's evaluation order).
pub fn rotate(q: Q, v: V) -> V {
    let t = [2.0 * (q[1] * v[2] - q[2] * v[1]), 2.0 * (q[2] * v[0] - q[0] * v[2]), 2.0 * (q[0] * v[1] - q[1] * v[0])];
    [
        v[0] + q[3] * t[0] + q[1] * t[2] - q[2] * t[1],
        v[1] + q[3] * t[1] + q[2] * t[0] - q[0] * t[2],
        v[2] + q[3] * t[2] + q[0] * t[1] - q[1] * t[0],
    ]
}
fn nlerp(previous: Q, current: Q, t: f32) -> Q {
    let mut dot = 0.0f32;
    for i in 0..4 {
        dot += previous[i] * current[i];
    }
    let sign = if dot < 0.0 { -1.0f32 } else { 1.0 };
    let mut q = [0.0f32; 4];
    let mut n = 0.0f32;
    for i in 0..4 {
        q[i] = current[i] + t * (sign * previous[i] - current[i]);
        n += q[i] * q[i];
    }
    let n = n.sqrt();
    for x in &mut q {
        *x /= n;
    }
    q
}
fn lerp(previous: V, current: V, t: f32) -> V {
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        out[i] = current[i] + t * (previous[i] - current[i]);
    }
    out
}
/// `ChainMask11::apply` (`xform_w2w_f_masked` mask 11).
pub fn apply_w2w(h: &OwnerHistory, input: V) -> V {
    let (mut qa, mut qb, mut ta, mut tb) = (h.previous_q, h.current_q, h.previous_t, h.current_t);
    if h.interpolate != 0 {
        qa = nlerp(h.previous_q, h.current_q, h.fraction_a);
        qb = nlerp(h.previous_q, h.current_q, h.fraction_b);
        ta = lerp(h.previous_t, h.current_t, h.fraction_a);
        tb = lerp(h.previous_t, h.current_t, h.fraction_b);
    }
    let dq = mul(qb, inv(qa));
    let old = rotate(dq, ta);
    let mut out = rotate(dq, input);
    for i in 0..3 {
        out[i] += tb[i] - old[i];
    }
    out
}
/// `dispatchXformW2LShared` mask 107 branch (owner-only, no payload, no interpolation; checked by the caller).
pub fn w2l_mask107(h: &OwnerHistory, scene_l2w: &[[f32; 4]; 3], equal_birth: bool, point: bool, p: V) -> V {
    let mut v = p;
    if equal_birth {
        if point {
            for i in 0..3 {
                v[i] -= scene_l2w[i][3];
            }
        }
        let mut local = [0.0f32; 3];
        for i in 0..3 {
            for j in 0..3 {
                local[i] += scene_l2w[j][i] * v[j];
            }
        }
        local
    } else {
        if point {
            for i in 0..3 {
                v[i] -= h.previous_t[i];
            }
        }
        rotate(inv(h.previous_q), v)
    }
}
/// `dispatchXformW2LShared` generic branch: inverse of the scene local-to-world (rotation transposed).
pub fn w2l_generic(m: &[[f32; 4]; 3], point: bool, p: V) -> V {
    let (mut v0, mut v1, mut v2) = (p[0], p[1], p[2]);
    if point {
        v0 -= m[0][3];
        v1 -= m[1][3];
        v2 -= m[2][3];
    }
    [m[0][0] * v0 + m[1][0] * v1 + m[2][0] * v2, m[0][1] * v0 + m[1][1] * v1 + m[2][1] * v2, m[0][2] * v0 + m[1][2] * v1 + m[2][2] * v2]
}
/// `dispatchSceneOrientation` D2R_KNIGHT_SOURCE_ORIENTATION branch (selector 0). `up` = the second
/// argument when the symbol is the `fu` form and it could be read. `None` = the probe returns failure
/// (fatal for this dispatcher).
pub fn scene_orientation(symbol: &str, forward: V, up: Option<V>) -> Option<Q> {
    let fu = symbol.contains("orientation_fu_norm");
    let f = symbol.contains("orientation_f_norm");
    if !f && !fu {
        return None;
    }
    let up_v = up.unwrap_or([0.0; 3]);
    if fu && forward == [0.0, 1.0, 0.0] && up_v == [0.0, 0.0, 1.0] {
        return Some([0.0, 0.707_106_77, 0.707_106_77, 0.0]);
    }
    if forward[0] != 0.0 || forward[1] != 0.0 || !forward[2].is_finite() {
        return None;
    }
    if fu && (up.is_none() || up_v != [0.0, 1.0, 0.0]) {
        return None;
    }
    let mut out = [0.0f32; 4];
    if fu && forward[2] < 0.0 {
        out[1] = 1.0;
    } else if f && forward[2] > 0.0 {
        out[1] = -1.0;
    } else {
        out[3] = 1.0;
    }
    Some(out)
}

/// `dispatchSpecial` D2R_ICE_NATIVE_AXIS_SELECTOR=0 branch. `None` = not an axis this rule covers;
/// `Some(None)` = the probe returns failure (owner rotation not identity).
pub fn native_axis(canonical: &str, m: &[[f32; 4]; 3]) -> Option<Option<V>> {
    const TABLE: [i32; 3] = [1, 2, 3];
    let code = match canonical {
        "effect.axisUp" => TABLE[1],
        "effect.axisForward" => -TABLE[2],
        _ => return None,
    };
    for r in 0..3 {
        for c in 0..3 {
            if m[r][c] != if r == c { 1.0 } else { 0.0 } {
                return Some(None);
            }
        }
    }
    let k = (code.unsigned_abs() - 1) as usize;
    let sign = if code < 0 { -1.0f32 } else { 1.0 };
    Some(Some([m[0][k] * sign, m[1][k] * sign, m[2][k] * sign]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scene_orientation_cases() {
        // capture trace: forward (0,0,0) and (-0,-0,-1) on the f form are identity (the generic rule gives
        // (1,0,0,0) for the second).
        assert_eq!(scene_orientation("scene.orientation_f_norm_float3", [0.0; 3], None), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(scene_orientation("scene.orientation_f_norm_float3", [-0.0, -0.0, -1.0], None), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(scene_orientation("scene.orientation_f_norm_float3", [0.0, 0.0, 1.0], None), Some([0.0, -1.0, 0.0, 0.0]));
        assert_eq!(scene_orientation("scene.orientation_fu_norm_float3_float3", [0.0, 0.0, -1.0], Some([0.0, 1.0, 0.0])), Some([0.0, 1.0, 0.0, 0.0]));
        assert_eq!(scene_orientation("scene.orientation_fu_norm_float3_float3", [0.0, 1.0, 0.0], Some([0.0, 0.0, 1.0])), Some([0.0, 0.707_106_77, 0.707_106_77, 0.0]));
        assert_eq!(scene_orientation("scene.orientation_fu_norm_float3_float3", [0.0, 0.0, -1.0], Some([1.0, 0.0, 0.0])), None);
        assert_eq!(scene_orientation("scene.orientation_f_norm_float3", [1.0, 0.0, 0.0], None), None);
    }
    #[test]
    fn native_axis_selector0() {
        let m = [[1.0, 0.0, 0.0, 3.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 5.0]];
        // capture: effect.axisForward feeds scene.orientation_f_norm with (-0,-0,-1).
        let f = native_axis("effect.axisForward", &m).unwrap().unwrap();
        assert_eq!(f.map(f32::to_bits), [0x8000_0000, 0x8000_0000, (-1.0f32).to_bits()]);
        assert_eq!(native_axis("effect.axisUp", &m), Some(Some([0.0, 1.0, 0.0])));
        assert_eq!(native_axis("effect.axisLeft", &m), None);
        let rot = [[0.0, -1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        assert_eq!(native_axis("effect.axisUp", &rot), Some(None));
    }
    /// CPU equality with the recorded 168 captures (private data, ignored; fails without it):
    /// D2R_SKULL_DIR holds `<colour>.jsonl` (decompressed `captures-staged-birth/missile-<colour>/
    /// capture.jsonl.gz`) and `flight-history22.bin`; D2R_SKULL_SOURCE is the installed
    /// `data/hd/vfx/particles/missiles` directory.
    #[test]
    #[ignore = "reads the recorded skull captures outside git (D2R_SKULL_DIR, D2R_SKULL_SOURCE)"]
    fn skull_captures_match() {
        let dir = std::env::var("D2R_SKULL_DIR").expect("D2R_SKULL_DIR");
        let src = std::env::var("D2R_SKULL_SOURCE").expect("D2R_SKULL_SOURCE");
        let dir = std::path::Path::new(&dir);
        let rows = parse_history_d2mtx011(&std::fs::read(dir.join("flight-history22.bin")).unwrap(), 180).unwrap();
        for colour in ["ice", "fire", "poison", "unholy"] {
            let bytes = std::fs::read(std::path::Path::new(&src).join(format!("skull_{colour}/vfx_skull_{colour}.particles"))).unwrap();
            let program = std::sync::Arc::new(super::super::EffectProgram::bind(&bytes).unwrap());
            assert_eq!(program.probe_host_functions.len(), 2, "{colour}: {:?}", program.probe_host_functions);
            assert!(super::super::EffectInstance::new(program.clone(), skull_capture_config()).is_err(), "refused without the profile");
            let plans = super::super::capture::plan(&program).unwrap();
            let mut inst = super::super::EffectInstance::new_probe_host(program, skull_capture_config(), ProbeHost::skull_capture(Some(rows.clone()))).unwrap();
            let capture = std::fs::read_to_string(dir.join(format!("{colour}.jsonl"))).unwrap();
            let frames: Vec<&str> = capture.lines().filter(|l| l.starts_with("{\"kind\":\"frame\"")).collect();
            assert_eq!(frames.len(), 180);
            for (n, line) in frames.iter().enumerate() {
                inst.set_owner_pose(skull_capture_owner_t(n as u64), [0.0, 0.0, 0.0, 1.0]);
                inst.tick_frame(1.0 / 60.0).unwrap();
                assert!(inst.frame_json(&plans, n as u64, 256) == *line, "{colour} frame {n} differs");
            }
        }
    }
    #[test]
    fn mask11_translation_row() {
        let h = OwnerHistory { previous_t: [0.0, 0.0, 1.1], current_t: [0.0, 0.0, 1.466_666_7], previous_q: [0.0, 0.0, 0.0, 1.0], current_q: [0.0, 0.0, 0.0, 1.0], interpolate: 0, fraction_a: 1.0, fraction_b: 0.0 };
        assert!(h.valid());
        assert_eq!(apply_w2w(&h, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0 + (1.466_666_7f32 - 1.1)]);
        let m = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 5.0]];
        assert_eq!(w2l_mask107(&h, &m, false, true, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0 - 1.1]);
        assert_eq!(w2l_mask107(&h, &m, true, true, [1.0, 2.0, 3.0]), [1.0, 2.0, -2.0]);
        assert_eq!(w2l_mask107(&h, &m, true, false, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
    }
}
