//! Immutable CPU inputs for the explicit retained inactive-grid request.
//! Not a UNIT witness, shader projection, physical binding or upload permit.
use super::{BASE, BackgroundInputs, Result, SharedSources, bad, hash, need, pins};
use std::sync::Arc;

const UNIT: &str = "artifacts/developer-update43/bank45/unit-world.bin";
const COMMAND: &str = "artifacts/sorc-face-quality177/scene4k177/render01/command.json";
const PRODUCER: &str = "artifacts/sorc-face-quality177/scene4k177/native/src/source_bank45.h";
// Full authenticated BMMP2101 traversal433 establishes this final field.
const POINT_COUNT_OFFSET: usize = 256_467_908;

/// The actual bytes a later background upload must consume and retain.
/// Private construction and immutable owners prevent summary-based admission.
pub struct InactiveStorage {
    counts: Arc<[u8]>,
    indices: Arc<[u8]>,
    initial_unit: Arc<[u8]>,
    source_packet: Arc<[u8]>,
    source_command: Arc<[u8]>,
    source_producer: Arc<[u8]>,
}

fn authenticated(inputs: &BackgroundInputs, name: &str) -> Result<Arc<[u8]>> {
    let owner = inputs.source(name)?;
    let expected = pins()
        .remove(name)
        .ok_or_else(|| bad("storage unknown source"))?;
    need(
        owner.len() == expected.bytes && hash(&owner) == expected.sha256,
        "storage source owner bytes differ",
    )?;
    Ok(owner)
}

impl InactiveStorage {
    pub(super) fn prepare(
        inputs: &BackgroundInputs,
        pool: &mut SharedSources,
    ) -> Result<Self> {
        let source_packet = authenticated(inputs, BASE)?;
        need(
            source_packet.len() == POINT_COUNT_OFFSET + 4,
            "storage complete source packet extent",
        )?;
        let point_count =
            u32::from_le_bytes(source_packet[POINT_COUNT_OFFSET..].try_into().unwrap());
        need(
            point_count == 0,
            "storage retained empty point grid required",
        )?;
        let initial_unit = authenticated(inputs, UNIT)?;
        need(initial_unit.len() == 64, "storage source unit extent")?;
        let source_command = authenticated(inputs, COMMAND)?;
        let command: serde_json::Value = serde_json::from_slice(&source_command)?;
        need(
            command["environment"]["D2R_BANK_UNIT_LIGHT"] == "1",
            "storage explicit retained global storage request required",
        )?;
        let source_producer = authenticated(inputs, PRODUCER)?;
        // Original SourceBank: the explicit global UNIT storage request
        // requires zero point lights, sets gridCount=1<<24 and gridIndices[0]=0.
        // This does not turn on the separate background bank UNIT bit.
        let counts = pool.intern_storage((1u32 << 24).to_le_bytes().to_vec())?;
        let indices = pool.intern_storage(vec![0; 1024])?;
        Ok(Self {
            counts,
            indices,
            initial_unit,
            source_packet,
            source_command,
            source_producer,
        })
    }

    /// PS t4: one structured element, stride4, first element0.
    pub fn counts(&self) -> &Arc<[u8]> {
        &self.counts
    }
    /// PS t5: one structured element, stride1024, first element0.
    pub fn indices(&self) -> &Arc<[u8]> {
        &self.indices
    }
    /// Initial PS t8: four R32G32B32A32_FLOAT elements, first element0.
    /// Later current-frame position updates still need their own checked owner.
    pub fn initial_unit(&self) -> &Arc<[u8]> {
        &self.initial_unit
    }
    pub fn source_packet(&self) -> &Arc<[u8]> {
        &self.source_packet
    }
    pub fn source_command(&self) -> &Arc<[u8]> {
        &self.source_command
    }
    pub fn source_producer(&self) -> &Arc<[u8]> {
        &self.source_producer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    #[ignore = "requires the authenticated retained source inventory"]
    fn actual_sources_share_storage_and_survive_peer_and_pool_retirement() {
        let root = std::env::var_os("BACKGROUND_SOURCE_ROOT").expect("explicit source root");
        let mut pool = SharedSources::default();
        let first = BackgroundInputs::load(Path::new(&root), &mut pool).unwrap();
        let second = BackgroundInputs::load(Path::new(&root), &mut pool).unwrap();
        let a = first.inactive_storage(&mut pool).unwrap();
        let b = second.inactive_storage(&mut pool).unwrap();
        assert!(Arc::ptr_eq(a.counts(), b.counts()));
        assert!(Arc::ptr_eq(a.indices(), b.indices()));
        assert!(Arc::ptr_eq(a.initial_unit(), b.initial_unit()));
        assert!(Arc::ptr_eq(a.source_packet(), b.source_packet()));
        assert_eq!(a.counts().as_ref(), [0, 0, 0, 1]);
        assert_eq!(
            u32::from_le_bytes(a.counts().as_ref().try_into().unwrap()) >> 16 & 255,
            0
        );
        assert_eq!(a.indices().as_ref(), &[0u8; 1024]);
        assert_eq!(
            hash(a.initial_unit()),
            "5a2e3567bc4f288759480c34d26a2924c3660f771ce9c5054dc4b977083c47ca"
        );
        drop(a);
        drop(first);
        drop(second);
        drop(pool);
        assert_eq!(b.counts().as_ref(), [0, 0, 0, 1]);
        assert_eq!(b.source_packet().len(), POINT_COUNT_OFFSET + 4);
    }

    #[test]
    #[ignore = "requires the authenticated retained source inventory"]
    fn different_count_and_unit_bytes_cannot_become_authenticated_inputs() {
        let root = std::env::var_os("BACKGROUND_SOURCE_ROOT").expect("explicit source root");
        let mut pool = SharedSources::default();
        let inputs = BackgroundInputs::load(Path::new(&root), &mut pool).unwrap();
        let mut base = inputs.source(BASE).unwrap().to_vec();
        base[POINT_COUNT_OFFSET..].copy_from_slice(&1u32.to_le_bytes());
        assert!(pool.authenticate(BASE, base).is_err());
        let mut unit = inputs.source(UNIT).unwrap().to_vec();
        unit[0] ^= 1;
        assert!(pool.authenticate(UNIT, unit).is_err());
        assert!(pool.authenticate(UNIT, vec![0; 63]).is_err());
    }
}
