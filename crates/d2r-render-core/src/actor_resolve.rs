//! Exact accepted host inputs/layout/state for the ORIGINAL transparency resolve.
//! Program admission/binding follows the shader owner's frozen resolve09 pair.
//! These CPU helpers contain no replacement resolve expression.
//! The raw-wgpu consumers (map display, particles, SMAA/ASSAO) use the admitted
//! WGSL pair, the packed quad bytes and the host constants; the Bevy resolve node was removed.
use crate::{Result, actor_materials::sha, need};
use d2r_shader::{ConvertedShader, cache::CacheIdentity, link::LinkedShaderPair};
use std::path::Path;
/// Exact original pair admission; an arbitrary resolve shader cannot construct
/// this token. The final producer receipt SHA is an explicit reviewed input.
#[derive(Clone)]
pub struct OriginalResolveProgram {
    pair: LinkedShaderPair,
    pub receipt_sha256: String,
}
impl OriginalResolveProgram {
    pub fn load(path: &Path, expected_sha256: &str, workspace: &Path) -> Result<Self> {
        Self::load_bytes(std::fs::read(path)?.into(),expected_sha256,&crate::actor_input_source::DiagnosticScene(workspace))
    }
    /// Identical to the 866 product additions: admitted resolve09 receipt and the
    /// read-only admitted WGSL (vertex, fragment) for raw-wgpu consumers.
    pub fn load_frozen_resolve(workspace: &Path) -> Result<Self> {
        Self::load(&workspace.join("artifacts/rust-migration192/shader/resolve09/probe-final/receipt.json"), "df472c02ff9914d44ee3ede6b266ba9f2a9936059a2f47d9e93922318b2b4fc1", workspace)
    }
    pub fn wgsl(&self) -> (&str, &str) {
        (&self.pair.vertex_wgsl, &self.pair.fragment_wgsl)
    }
    fn load_bytes(bytes: std::sync::Arc<[u8]>, expected_sha256: &str, input: &dyn crate::actor_input_source::SceneInput) -> Result<Self> {
        let freeze = input.read(Path::new("artifacts/rust-migration192/shader/resolve09/FROZEN-RESOLVE09.json"))?;
        need(
            sha(&freeze) == "41150872d88c1d5f47800756ac6ef61d81a07a9d14360169dbbe2f5428c800f9",
            "Original resolve producer freeze identity differs",
        )?;
        let contract = input.read(Path::new("artifacts/rust-migration192/shader/resolve09/CONSUMER_CONTRACT09.json"))?;
        need(
            sha(&contract) == "1e766bd50606a648cece65371a5701d2d59e979981bcdf84e1e5f2a956717d06"
                && sha(&quad_bytes())
                    == "26b8277a6ffd0728ca341270e2fdae78736242fe93ac5487ba1c9e2d0dc58631"
                && sha(&constants())
                    == "321548ff55f5811d08a044deeb9165fa0c0a148a6cbe4a6cf698728eb3789bc7",
            "Original resolve CPU quad/constants/host contract differs",
        )?;
        let source = input.read(Path::new("artifacts/sorc-face-quality177/hair-camera177/native/src/source_foliage_resolve23.h"))?;
        need(
            sha(&source) == "6970624b89a28fc9a9c232190a7f0a21412f52e0bf3f74f101df80a673781385",
            "Original accepted resolve host contract changed",
        )?;
        need(
            expected_sha256 == "df472c02ff9914d44ee3ede6b266ba9f2a9936059a2f47d9e93922318b2b4fc1"
                && sha(&bytes) == expected_sha256,
            "Original resolve receipt SHA differs",
        )?;
        let value: serde_json::Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
        let pair: LinkedShaderPair = serde_json::from_value(value["pair"].clone())?;
        let vertex: ConvertedShader = serde_json::from_value(value["vertex_artifact"].clone())?;
        let fragment: ConvertedShader = serde_json::from_value(value["fragment_artifact"].clone())?;
        let vi: CacheIdentity = serde_json::from_value(value["vertex_identity"].clone())?;
        let fi: CacheIdentity = serde_json::from_value(value["fragment_identity"].clone())?;
        need(
            pair.key == "d6570e33ecee456e5dd96866e6218df37e9e7bc4f7184d2dcb1389f0820725ad"
                && pair.identity.key()? == pair.key
                && pair.identity.vertex_stage_key == vi.key()?
                && pair.identity.fragment_stage_key == fi.key()?
                && pair.cpu_validated
                && vertex.cpu_validated
                && fragment.cpu_validated,
            "Resolve pair/stage identity differs",
        )?;
        need(
            vi.original_dxbc_sha256
                == "a23789185ad92ecd1f4fda84538b3e114498e0d3d68da36dcff0c3a81ca9a177"
                && fi.original_dxbc_sha256
                    == "37c94a4e28eae010f720e258267f9035b8b9fcfe83c3ffa5486eadddfac4364c"
                && vi.source_profile == "accepted177-transparent-resolve0-v1"
                && fi.source_profile == vi.source_profile
                && !vertex.layout.coordinate_adjustment_applied
                && !fragment.layout.coordinate_adjustment_applied,
            "Resolve original source/coordinate profile differs",
        )?;
        need(
            pair.vertex_wgsl == vertex.wgsl
                && pair.fragment_wgsl == fragment.wgsl
                && sha(vertex.wgsl.as_bytes()) == pair.vertex_wgsl_sha256
                && sha(fragment.wgsl.as_bytes()) == pair.fragment_wgsl_sha256,
            "Resolve WGSL bytes differ",
        )?;
        need(
            vertex.layout.resources.len() == 1
                && vertex.layout.resources[0].group == 0
                && vertex.layout.resources[0].binding == 3
                && vertex.layout.resources[0].kind == "uniform-buffer"
                && vertex.layout.resources[0].minimum_binding_size == Some(64),
            "Resolve VS source CB minimum differs",
        )?;
        let expected = [42u32, 43, 44, 45, 64];
        need(
            fragment.layout.resources.len() == 5
                && fragment.material_entrypoint_resource_usage.len() == 5
                && expected.iter().all(|b| {
                    fragment.layout.resources.iter().any(|r| {
                        r.group == 1
                            && r.binding == *b
                            && r.kind
                                == if *b == 64 {
                                    "sampler-comparison-false"
                                } else {
                                    "image-D2-arrayfalse-Sampled { kind: Float, multi: false }"
                                }
                    })
                })
                && expected.iter().all(|b| {
                    fragment
                        .material_entrypoint_resource_usage
                        .iter()
                        .any(|u| u.group == 1 && u.binding == *b && u.entrypoint_used)
                }),
            "Resolve used resource contract differs",
        )?;
        Ok(Self {
            pair,
            receipt_sha256: sha(&bytes),
        })
    }
}
/// The accepted resolve quad as the vertex buffer bytes: six vertices, each the Float32x3 position
/// followed by the Float32x2 UV (20 B, little-endian), the layout the retired Bevy mesh packed
/// (attributes in id order 0x177100, 0x177101). The admission above pins its SHA-256.
pub fn quad_bytes() -> Vec<u8> {
    const POSITION: [[f32; 3]; 6] = [[-1., 1., 0.], [1., 1., 0.], [-1., -1., 0.], [-1., -1., 0.], [1., 1., 0.], [1., -1., 0.]];
    const UV: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [0., 1.], [0., 1.], [1., 0.], [1., 1.]];
    let mut bytes = Vec::with_capacity(6 * 20);
    for (p, uv) in POSITION.iter().zip(UV.iter()) {
        for v in p.iter().chain(uv.iter()) {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    bytes
}
pub fn constants() -> [u8; 256] {
    let mut bytes = [0; 256];
    for word in [12, 13] {
        bytes[word * 4..word * 4 + 4].copy_from_slice(&1f32.to_le_bytes());
    }
    bytes
}
#[cfg(test)]
mod quad {
    #[test]
    fn quad_bytes_and_constants_keep_the_admitted_sha256() {
        assert_eq!(super::quad_bytes().len(), 120);
        assert_eq!(super::sha(&super::quad_bytes()), "26b8277a6ffd0728ca341270e2fdae78736242fe93ac5487ba1c9e2d0dc58631");
        assert_eq!(super::sha(&super::constants()), "321548ff55f5811d08a044deeb9165fa0c0a148a6cbe4a6cf698728eb3789bc7");
    }
}
