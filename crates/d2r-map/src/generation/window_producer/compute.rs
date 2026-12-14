//! Original terrain cache compute stage (step C phase 2) behind a trait.
//!
//! The GPU implementation (original `original.dxbc` over the BMTC1101 packet) is
//! being brought up separately; until it lands, [`RetainedRingFiles`] returns the
//! retained from_window_sources region-5 outputs of the original compute run
//! (`terrain/ring-X-Z/gpu/u4..u7.d12`, produced by `BloodMoorComposite23.exe`).
use super::{ProducerError, Result, sha256_hex};
use crate::generation::window_packets::RingOutputs;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Original terrain cache compute: BMTC1101 ring packet bytes -> u4..u7 outputs.
/// Implementations must be deterministic and callable from producer threads.
pub trait TerrainCompute: Send + Sync {
    fn compute(&self, packet: &[u8]) -> Result<RingOutputs>;
    /// [`Self::compute`] with the packet's SHA-256 (hex) the producer already computed. A
    /// GPU-resident implementation (b3ring S1b) names its ring textures by it. deps 1209
    /// lh-grass: the window producer passes [`RingPacket::identity_name`] (a name unique to the
    /// packet content, `tcpk-` and 64 hex digits, or the SHA-256 hex when the masks have no
    /// identities); implementations use it as a name only.
    ///
    /// [`RingPacket::identity_name`]: crate::generation::terrain_cache::RingPacket::identity_name
    fn compute_named(&self, packet: &[u8], packet_sha256: &str) -> Result<RingOutputs> {
        let _ = packet_sha256;
        self.compute(packet)
    }
    /// mixed: a window whose ring tiles name several biomes. `packet` is the primary biome's
    /// composite input; each part is another biome's input (same stamps, floors and masks) and the physical ring slots
    /// of the tiles it owns. Each part's tile regions replace the primary composite's (both mips of u4..u7).
    /// `name_sha256` names the merged ring. The default composites on the CPU outputs; a GPU-resident implementation
    /// copies the regions on the device.
    fn compute_mixed(&self, packet: &[u8], name_sha256: &str, parts: &[MixedInput<'_>]) -> Result<RingOutputs> {
        let _ = name_sha256;
        let mut out = self.compute(packet)?;
        for part in parts {
            let other = self.compute(part.packet)?;
            merge_ring_tiles(&mut out, &other, part.slots)?;
        }
        Ok(out)
    }
    /// loadperf Report 88: compute directly from a [`RingPacket`] so a GPU backend can
    /// upload and share the biome base texture arrays (`t10..t13, t34`) once per `BasePacket`
    /// (`D2R_TC_BASE_CACHE=0`: serialize to a contiguous byte buffer and call `compute_named`).
    fn compute_ring(
        &self,
        packet: &crate::generation::terrain_cache::RingPacket,
        packet_sha256: &str,
    ) -> Result<RingOutputs> {
        let mut bytes = Vec::with_capacity(packet.byte_len() as usize);
        packet.write_to(&mut bytes).map_err(|e| ProducerError::Failed(e.to_string()))?;
        self.compute_named(&bytes, packet_sha256)
    }
    /// deps 1209 lh-grass (no large-data hashing on load): [`Self::compute_mixed`]
    /// from the window's [`RingPacket`]s, named by the producer (`name` = `terrain_cache::mixed_name`,
    /// each part by `RingPacket::identity_name`), so the producer neither serializes nor hashes the
    /// packets. The default serializes each packet once for [`Self::compute_mixed`] (the former bytes
    /// and names, no hashing); a backend that uploads ring packets directly (`compute_ring`) overrides
    /// it to skip the serialization too.
    ///
    /// [`RingPacket`]: crate::generation::terrain_cache::RingPacket
    fn compute_mixed_ring(
        &self,
        packet: &crate::generation::terrain_cache::RingPacket,
        name: &str,
        parts: &[MixedRing<'_>],
    ) -> Result<RingOutputs> {
        let write = |p: &crate::generation::terrain_cache::RingPacket| -> Result<Vec<u8>> {
            let mut bytes = Vec::with_capacity(p.byte_len() as usize);
            p.write_to(&mut bytes).map_err(|e| ProducerError::Failed(e.to_string()))?;
            Ok(bytes)
        };
        let primary = write(packet)?;
        let bytes = parts.iter().map(|part| write(part.packet)).collect::<Result<Vec<_>>>()?;
        let inputs: Vec<MixedInput<'_>> = parts
            .iter()
            .zip(&bytes)
            .map(|(part, b)| MixedInput { packet: b, packet_sha256: part.name, slots: part.slots })
            .collect();
        self.compute_mixed(&primary, name, &inputs)
    }
    /// Short provenance label carried in the window row.
    fn label(&self) -> String;
    /// What, besides the packet,
    /// decides this producer's ring output bytes. A GPU producer names its adapters (vendor and
    /// device id, name, driver and driver version string, backend) and shader route. The stage
    /// cache keys inline ring outputs by the packet and this, so a driver or GPU change rebuilds it.
    /// Default: the label (fixed-output and file-backed producers).
    fn device_identity(&self) -> Vec<u8> {
        self.label().into_bytes()
    }
}

/// FNV-1a 64 step over `bytes`, starting from `h` (offset basis `0xcbf29ce484222325`).
pub const fn fnv1a64_update(mut h: u64, bytes: &[u8]) -> u64 {
    let mut k = 0;
    while k < bytes.len() {
        h ^= bytes[k] as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        k += 1;
    }
    h
}

/// FNV-1a 64 over `parts`, each preceded by its length (u64 LE). A `const fn`: a generator folds its pinned
/// identity strings into a compile-time fingerprint for cache keys (user decision 2026-12-09: no hashing at
/// run time on load). Not a content hash and not collision resistant.
pub const fn fnv1a64_parts(parts: &[&[u8]]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < parts.len() {
        h = fnv1a64_update(h, &(parts[i].len() as u64).to_le_bytes());
        h = fnv1a64_update(h, parts[i]);
        i += 1;
    }
    h
}

/// mixed: one more biome's composite input of a mixed window ([`TerrainCompute::compute_mixed`]).
pub struct MixedInput<'a> {
    pub packet: &'a [u8],
    pub packet_sha256: &'a str,
    /// Physical ring slots `[x, z]` (0..18) of the tiles this biome owns.
    pub slots: &'a [[u32; 2]],
}

/// deps 1209 lh-grass: one more biome's ring packet of a mixed window
/// ([`TerrainCompute::compute_mixed_ring`]).
pub struct MixedRing<'a> {
    pub packet: &'a crate::generation::terrain_cache::RingPacket,
    /// `RingPacket::identity_name` of `packet`.
    pub name: &'a str,
    /// Physical ring slots `[x, z]` (0..18) of the tiles this biome owns.
    pub slots: &'a [[u32; 2]],
}

/// mixed: copies the regions of `slots` from `src` into `dst` (CPU outputs: u4/u5 at 128 texels per tile, u6/u7 at
/// 64; the ring is 18 x 18 tiles).
pub fn merge_ring_tiles(dst: &mut RingOutputs, src: &RingOutputs, slots: &[[u32; 2]]) -> Result<()> {
    if dst.resident.is_some() || src.resident.is_some() || dst.format != src.format {
        return Err(ProducerError::Unresolved("mixed: CPU merge needs two read-back rings of one format".into()));
    }
    let texel = dst.format.texel_bytes();
    let merge = |d: &mut std::sync::Arc<[u8]>, s: &std::sync::Arc<[u8]>| -> Result<()> {
        let size = u32::from_le_bytes(d[8..12].try_into().unwrap()) as usize;
        if d.len() != s.len() || size % 18 != 0 {
            return Err(ProducerError::Failed("mixed: ring output sizes differ".into()));
        }
        let tile = size / 18;
        let mut v = d.to_vec();
        for &[x, z] in slots {
            let (x, z) = (x as usize, z as usize);
            if x >= 18 || z >= 18 {
                return Err(ProducerError::Failed(format!("mixed: ring slot {x},{z} outside 18x18")));
            }
            for row in z * tile..(z + 1) * tile {
                let at = 16 + (row * size + x * tile) * texel;
                v[at..at + tile * texel].copy_from_slice(&s[at..at + tile * texel]);
            }
        }
        *d = v.into();
        Ok(())
    };
    merge(&mut dst.u4, &src.u4)?;
    merge(&mut dst.u5, &src.u5)?;
    merge(&mut dst.u6, &src.u6)?;
    merge(&mut dst.u7, &src.u7)
}

struct RingRecord {
    key: String,
    gpu: PathBuf,
    /// Output SHA-256 of u4..u7 recorded by the original run's proof.
    outputs: [String; 4],
}

/// Retained original compute outputs of from_window_sources region-5 (windows 224/240/256/272 x
/// 16/32 and 288-16). Content-addressed: a packet is served only when its SHA-256
/// equals the `packetSHA256` of a region-5 ring proof, so the outputs are exactly the
/// original compute's result for these input bytes. Any other packet (every window
/// outside region-5, or a region-5 key whose packet differs) is
/// [`ProducerError::Unresolved`]: the GPU terrain compute is not available yet.
pub struct RetainedRingFiles {
    by_packet: HashMap<String, RingRecord>,
}

impl RetainedRingFiles {
    pub fn region5(repo: &Path) -> Result<Self> {
        let terrain = repo.join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
        let mut by_packet = HashMap::new();
        let dir = std::fs::read_dir(&terrain).map_err(|e| ProducerError::Failed(format!("{}: {e}", terrain.display())))?;
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(key) = name.strip_prefix("ring-") else { continue };
            let proof = entry.path().join("proof.json");
            let gpu = entry.path().join("gpu");
            if !proof.exists() || !gpu.exists() {
                continue;
            }
            let v: Value = serde_json::from_slice(&std::fs::read(&proof).map_err(|e| ProducerError::Failed(e.to_string()))?)
                .map_err(|e| ProducerError::Failed(format!("{}: {e}", proof.display())))?;
            let sha = |p: &Value| p.as_str().map(str::to_owned).ok_or_else(|| ProducerError::Failed(format!("{name}: proof sha")));
            let packet = sha(&v["packetSHA256"])?;
            let outputs = [sha(&v["outputs"]["4"]["sha256"])?, sha(&v["outputs"]["5"]["sha256"])?, sha(&v["outputs"]["6"]["sha256"])?, sha(&v["outputs"]["7"]["sha256"])?];
            by_packet.insert(packet, RingRecord { key: key.to_owned(), gpu, outputs });
        }
        if by_packet.is_empty() {
            return Err(ProducerError::Failed(format!("no ring proofs under {}", terrain.display())));
        }
        Ok(Self { by_packet })
    }
    /// Region-5 window keys covered (sorted).
    pub fn keys(&self) -> Vec<String> {
        let mut k: Vec<String> = self.by_packet.values().map(|r| r.key.clone()).collect();
        k.sort();
        k
    }
}

impl TerrainCompute for RetainedRingFiles {
    fn compute(&self, packet: &[u8]) -> Result<RingOutputs> {
        let sha = sha256_hex(packet);
        let Some(rec) = self.by_packet.get(&sha) else {
            return Err(ProducerError::Unresolved(format!(
                "terrain compute: no original compute output for packet {sha} (pipeline17 region-5 ring files cover {}; GPU terrain compute not available yet)",
                self.keys().join(",")
            )));
        };
        let mut u: Vec<Arc<[u8]>> = Vec::with_capacity(4);
        for (i, want) in rec.outputs.iter().enumerate() {
            let p = rec.gpu.join(format!("u{}.d12", i + 4));
            let b: Arc<[u8]> = std::fs::read(&p).map_err(|e| ProducerError::Failed(format!("{}: {e}", p.display())))?.into();
            if sha256_hex(&b) != *want {
                return Err(ProducerError::Failed(format!("{}: output SHA differs from the ring proof", p.display())));
            }
            u.push(b);
        }
        let mut u = u.into_iter();
        RingOutputs::new(u.next().unwrap(), u.next().unwrap(), u.next().unwrap(), u.next().unwrap())
            .map_err(|e| ProducerError::Failed(e.to_string()))
    }
    fn label(&self) -> String {
        "pipeline17-region5-ring-files (retained original compute outputs, content-addressed by packet SHA-256)".into()
    }
}
