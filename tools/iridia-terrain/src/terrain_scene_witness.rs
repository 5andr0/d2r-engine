//! Scene40 witness development check (feature `witness`): seals a local Scene40 input set
//! and attaches its receipt to an otherwise unchanged source-only preparation.
use super::*;
use d2r_shader::terrain_scene::Inputs;
use std::{fs, sync::Arc};

/// Actual immutable Source40 data custody, not current World/GPU authority.
pub struct SceneWitness {
    inputs: Arc<Inputs>,
}
impl SceneWitness {
    pub fn seal(inputs: Arc<Inputs>) -> Result<Self, ShaderError> {
        inputs.validate_consumed_banks(inputs.banks())?;
        let flags = u32::from_le_bytes(
            inputs.banks()[16 * 1536 + 320..16 * 1536 + 324]
                .try_into()
                .unwrap(),
        );
        if flags != 2 || flags & 16 != 0 {
            return Err(bad("actual consumed PSb2[20].x flag2/bit16off"));
        }
        if inputs
            .source()
            .images()
            .iter()
            .map(|i| i.slot)
            .collect::<BTreeSet<_>>()
            != [34, 35, 36, 37].into_iter().collect()
        {
            return Err(bad("complete actual source40 postoverride real-image walk"));
        }
        Ok(Self { inputs })
    }
    pub(crate) fn validate(&self) -> Result<(), ShaderError> {
        self.inputs.validate_consumed_banks(self.inputs.banks())
    }
    pub(crate) fn receipt(&self) -> Value {
        json!({"revision":REVISION,"tile":self.inputs.source().tile(),
        "consumed_bank_sha256":sha256(self.inputs.banks()),
        "light_payload_sha256":self.inputs.light_bytes().map(sha256),
        "images":self.inputs.source().images(),"actual_flag_word":2,
        "source_null_capabilities":source_null_capabilities(),
        "accepted_bank45_source_sha256":d2r_shader::terrain_scene::HostRole::Bank.expected().0,
        "null_provenance":"Sealed Source40 exact Bank45, packet and final override walk; not inferred from Iridia.",
        "sampler_policy":"Retained SourceBank45 diagnostic s0 linear/wrap and s1 linear/clamp; not the game's own quality settings.",
        "host_f32_not_native_DirectXMath_parity":true,"current_World_or_GPU_authority":false})
    }
}
pub fn validate_pixel(s: &Sources, w: &SceneWitness, p: &PreparedPixel) -> Result<(), ShaderError> {
    let expected = prepare_pixel(s, w)?;
    if serde_json::to_vec(&expected).map_err(|e| bad(e.to_string()))?
        != serde_json::to_vec(p).map_err(|e| bad(e.to_string()))?
    {
        return Err(bad(
            "source/current-input reconstructed pixel payload mismatch",
        ));
    }
    Ok(())
}
/// Diagnostic IO adapter only; typed SceneWitness is the product boundary.
/// Every byte still passes existing full original Source40/Host/Inputs seals.
pub fn load_manifest(s: &Sources, path: &Path) -> Result<SceneWitness, ShaderError> {
    use d2r_shader::terrain_scene as t;
    let v: Value = serde_json::from_slice(&fs::read(path)?).map_err(|e| bad(e.to_string()))?;
    let file = |key: &str| -> Result<Vec<u8>, ShaderError> {
        Ok(fs::read(
            v[key].as_str().ok_or_else(|| bad("explicit actual path"))?,
        )?)
    };
    let roles: Value =
        serde_json::from_slice(&file("host_inputs")?).map_err(|e| bad(e.to_string()))?;
    let host = Arc::new(t::Host::seal(|role| {
        Ok(fs::read(
            roles[format!("{role:?}")]
                .as_str()
                .ok_or_else(|| bad("actual host role"))?,
        )?
        .into())
    })?);
    let source = Arc::new(t::Source::seal(
        &s.canonical,
        file("packet")?.into(),
        host,
        file("association")?.into(),
    )?);
    let f: Value = serde_json::from_slice(&file("frame")?).map_err(|e| bad(e.to_string()))?;
    let payload = |k: &str| -> Result<Arc<[u8]>, ShaderError> {
        Ok(fs::read(
            f[k].as_str()
                .ok_or_else(|| bad("actual after-setter payload path"))?,
        )?
        .into())
    };
    let inputs = Arc::new(t::Inputs::seal(
        source,
        t::OwnedFrame {
            banks: payload("banks")?,
            counts: payload("counts")?,
            indices: payload("indices")?,
            records: payload("records")?,
            source_epoch: f["source_epoch"]
                .as_u64()
                .ok_or_else(|| bad("actual source epoch"))?,
        },
    )?);
    SceneWitness::seal(inputs)
}
/// Witness development check: the Scene40 seal must hold, then the SAME
/// source-only preparation runs; only `source_scope` carries the witness
/// receipt. Every other field equals [`prepare_pixel_from_sources`].
pub fn prepare_pixel(s: &Sources, w: &SceneWitness) -> Result<PreparedPixel, ShaderError> {
    w.validate()?;
    let mut p = prepare_pixel_from_sources(s)?;
    p.source_scope = w.receipt();
    Ok(p)
}
