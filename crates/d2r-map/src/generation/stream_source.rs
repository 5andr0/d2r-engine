//! Generated-world streamer source (908 stage "streamer handoff").
//!
//! Windows produced at runtime arrive as in-memory bytes for the five original
//! renderer roles (bank BMMP2101, foliage BMMP2101, grass-runtime D2GRRUN1,
//! grass-input .d12, source-wind D2GWIND1). This module carries them into the
//! existing renderer preparation without the disk/pinned-owner chain
//! (`VerifiedWorld::load`, `WindowValidator`, `CacheJournal`), which require
//! disk paths and the pinned native-host17 catalogue:
//!
//! * [`WindowKey`]: unbounded signed window keys `X-Z` in tiles (negative X/Z).
//! * [`ContentStore`]: content-addressed immutable bytes (SHA-256 computed at
//!   production) implementing [`encoded::Resolver`]; shared allocations are
//!   deduplicated across windows (texture payloads are shared).
//! * [`GeneratedWorld`]: world identity (Authority over a world descriptor),
//!   the generated catalogue and the texture-reference conversion at production.
//! * [`GeneratedValidator`]: the generated-world equivalent of `WindowValidator`
//!   producing the same `PreparedWindow` graph from produced bytes.
//! * [`GeneratedDriver`]: sibling of `streaming_runtime::Driver` with the same
//!   publish/poll/Event contract, emitting genuine `RendererPrepared` handoffs.
//! * [`WindowDriver`]: object-safe driver surface implemented by both drivers
//!   so the viewer's `Source` can hold either.
//!
//! The texture split (thin bytes + typed texture payloads) reproduces the pinned
//! offline converter's `d2r-texture-packet/v1` metadata byte-for-value; it is
//! a lossless re-encoding, verified by full logical SHA reconstruction in
//! `encoded::resolve_packet`. No game data is embedded here.
use crate::encoded;

mod convert;
mod driver;
mod fingerprint;
mod key;
mod store;
mod validate;
mod world;

pub use convert::{ConvertedPacket, PacketKind, convert_packet, convert_packet_with, payload_share_enabled, payload_share_stats};
pub use convert::{payload_sha_ahead_bytes, payload_sha_memo_stats, payload_sha_tex_cache_bytes};
pub use convert::SplitMemoRelease;
pub(crate) use convert::{payload_sha_ahead_get, payload_sha_insert};
pub use driver::{GeneratedDriver, PublishTiming, WindowDriver, demand_reference_bytes};
pub use fingerprint::prepared_fingerprint;
pub use key::WindowKey;
pub use store::{ContentStore, SegmentedStats, content_label};
pub use validate::GeneratedValidator;
pub use world::{DEMAND_FAST_ENV, GeneratedWindow, GeneratedWorld, GrassRuntimePacket, ROW_SCHEMA, Released, StreamPacket, demand_fast_for, demand_fast_on, runtime_grass_input_label};
pub(crate) use world::{note_hashed, note_small_digest};
// Digests the Bestiary stage cache stores at build time and registers on read.
pub(crate) use convert::{StageDigests, note_stage_digests, stage_digests};
pub use world::note_resident_ring;

pub type Result<T> = encoded::Result<T>;
pub(crate) fn invalid<T>(why: &'static str) -> Result<T> {
    Err(encoded::Error::Invalid(why))
}
pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
