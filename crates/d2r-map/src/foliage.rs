//! Original source foliage CPU inputs for Bevy Mesh/Image consumers.
//! This fixed profile transports resources; it does not supply missing lighting,
//! AO, material constructors, shader execution or native biome/seed selection.
use crate::{
    authority::{Pin, SnapshotStore, SourceCapability, Ticket, parse_sha},
    bank::{
        BankDraw, BankPlan, BankProducer, BankProduct, Error, Exclusion, OriginalInputs, Profile,
        Result, StagingBudget,
    },
    snapshot::Snapshot,
    terrain::SceneInput,
};
pub const VERTEX_SHADER_SHA: &str =
    "73fc27a632d87206f46ad99562fd0bb8b93e337f18c91c0e67592673439cce5f";
pub const PIXEL_SHADER_SHA: &str =
    "a3e7889bda18585cbc5ddb1f9fa7aecc21e63347816c27ddd19bff51ab49fdcf";
/// Caller acquires original byte snapshots; hashes identify this retained variant,
/// not a general original material shader-selection algorithm.
#[derive(Clone)]
pub struct ShaderInputs {
    pub vertex: Snapshot,
    pub pixel: Snapshot,
}
impl ShaderInputs {
    fn check(&self) -> Result<()> {
        for (s, sha) in [
            (&self.vertex, VERTEX_SHADER_SHA),
            (&self.pixel, PIXEL_SHADER_SHA),
        ] {
            if s.sha256() != parse_sha(sha)? || !s.bytes().starts_with(b"DXBC") {
                return Err(Error::Invalid("exact foliage source shader profile"));
            }
        }
        Ok(())
    }
}
#[derive(Clone)]
pub struct FoliageProducer {
    inner: BankProducer,
    shaders: ShaderInputs,
}
#[derive(Clone)]
pub struct FoliagePlan {
    inner: BankPlan,
}
impl FoliagePlan {
    pub fn key(&self) -> &str {
        self.inner.key()
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content()
    }
}
pub struct FoliageProduct {
    inner: BankProduct,
    shaders: ShaderInputs,
}
impl FoliageProducer {
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        shaders: ShaderInputs,
    ) -> Result<Self> {
        shaders.check()?;
        let inner = BankProducer::with_profile(
            source,
            store,
            scratch,
            input,
            original,
            Profile::Foliage,
            &[shaders.vertex.sha256(), shaders.pixel.sha256()],
        )?;
        Ok(Self { inner, shaders })
    }
    pub(crate) fn for_riverbank(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: StagingBudget,
        input: SceneInput,
        original: OriginalInputs,
        shaders: ShaderInputs,
        geometry_store: crate::bank_geometry::BankGeometryStore,
    ) -> Result<Self> {
        shaders.check()?;
        let inner = BankProducer::for_riverbank(
            source,
            store,
            scratch,
            input,
            original,
            Profile::Foliage,
            &[shaders.vertex.sha256(), shaders.pixel.sha256()],
            geometry_store,
        )?;
        Ok(Self { inner, shaders })
    }
    pub fn plan(&self, x: i32, z: i32) -> Result<FoliagePlan> {
        Ok(FoliagePlan {
            inner: self.inner.plan(x, z)?,
        })
    }
    pub fn prepare(&self, plan: FoliagePlan, ticket: Ticket) -> Result<FoliageProduct> {
        let inner = self.inner.prepare(plan.inner, ticket)?;
        Ok(FoliageProduct {
            inner,
            shaders: self.shaders.clone(),
        })
    }
}
impl FoliageProduct {
    pub(crate) fn riverbank_bank(&self) -> &BankProduct {
        &self.inner
    }
    pub fn check(&self) -> Result<()> {
        self.inner.check()
    }
    pub fn draws(&self) -> Result<&[BankDraw]> {
        self.inner.draws()
    }
    pub fn exclusions(&self) -> &[Exclusion] {
        self.inner.exclusions()
    }
    pub fn pin(&self) -> Result<Pin> {
        self.inner.pin()
    }
    /// Instantaneous liveness observation, not future upload or draw authority.
    pub fn vertex_shader(&self) -> Result<&[u8]> {
        self.check()?;
        Ok(self.shaders.vertex.bytes())
    }
    pub fn pixel_shader(&self) -> Result<&[u8]> {
        self.check()?;
        Ok(self.shaders.pixel.bytes())
    }
    /// Explicit unmet renderer dependencies. These names create no default values.
    pub fn required_frame_inputs(&self) -> &'static [&'static str] {
        &[
            "source terrain-cache Pixel t35/t36",
            "source ambient-occlusion Pixel t42",
            "source material constructor constants",
            "source lighting/shadow/exposure/frame constants",
            "source shader conversion/pipeline and original pass state",
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2r_assets::source::AssetBytes;
    #[test]
    fn shader_names_or_dxbc_header_do_not_authorize_variant() {
        let a = AssetBytes::new(VERTEX_SHADER_SHA, b"DXBCwrong-original-variant".to_vec());
        let snapshot = Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap();
        assert!(
            ShaderInputs {
                vertex: snapshot.clone(),
                pixel: snapshot
            }
            .check()
            .is_err()
        );
    }
}
