//! terrain_packet CPU test: t10..t13 and t34 built from the installed game (GameFiles) equal the
//! arrays of the captured `artifacts/blood-moor-map-worker/region24/cache-packet.bin`, array by
//! array and mip by mip.
//!
//! Ignored by default; needs (it fails without them):
//! * the private capture: `D2R_TERRAIN_CAPTURE`, else `<root>/artifacts/...` with `<root>` =
//!   `D2R_WINDOW_FIXTURE_ROOT` or this checkout;
//! * GameFiles: `D2R_GAME_FILES=<cache dir>` (+ `D2R_CASCLIB` / `D2R_GAME` if not found).
//!
//! Run: `cargo test -p d2r-assets --test terrain_arrays --release -- --ignored --nocapture`.
use d2r_assets::terrain_arrays::{base_packet_rgba8, base_packet_stored, terrain_arrays, StoredArray};
use d2r_assets::Result;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const BIOME: &str = "data/hd/env/biome/act1_outdoors.json";
const REL: &str = "artifacts/blood-moor-map-worker/region24/cache-packet.bin";

fn capture_path() -> PathBuf {
    if let Some(p) = std::env::var_os("D2R_TERRAIN_CAPTURE") {
        return p.into();
    }
    let root = std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into());
    PathBuf::from(root).join(REL)
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// Captured array: descriptor and `(offset, len)` of every subresource, layer-major.
struct Captured {
    desc: [u32; 6],
    subs: Vec<(usize, usize)>,
}

fn parse_capture(b: &[u8]) -> (Vec<Captured>, usize) {
    assert_eq!(&b[..8], b"BMTC1101");
    let mut at = 1088;
    let n = u32_at(b, at);
    at += 4;
    let mut out = vec![];
    for _ in 0..n {
        let desc: [u32; 6] = std::array::from_fn(|i| u32_at(b, at + 4 * i));
        at += 24;
        let mut subs = vec![];
        for _ in 0..desc[3] * desc[4] {
            let len = u32_at(b, at) as usize;
            subs.push((at + 4, len));
            at += 4 + len;
        }
        out.push(Captured { desc, subs });
    }
    (out, at)
}

#[test]
#[ignore = "reads the private region24 cache packet capture outside git (D2R_TERRAIN_CAPTURE or D2R_WINDOW_FIXTURE_ROOT)"]
fn terrain_arrays_equal_the_capture() {
    let cap_path = capture_path();
    let cap = std::fs::read(&cap_path).unwrap_or_else(|e| panic!("private capture {} (D2R_TERRAIN_CAPTURE): {e}", cap_path.display()));
    let gf = d2r_assets::gamefiles::require();
    let (captured, end) = parse_capture(&cap);
    let trailing = &cap[end..];
    eprintln!("capture {} bytes; {} arrays; trailing {} bytes", cap.len(), captured.len(), trailing.len());
    // The trailing bytes are a u32 count 324 + 324 x 400-byte tile records (unread, see report).
    assert_eq!(trailing.len(), 4 + 324 * 400);
    assert_eq!(u32_at(trailing, 0), 324);

    let t = Instant::now();
    let mut files = 0usize;
    let mut read = |rel: &str| -> Result<Arc<[u8]>> {
        files += 1;
        Ok(Arc::from(gf.read(rel)?))
    };
    let arrays: Vec<StoredArray> = terrain_arrays(BIOME, "Ultra", &mut read).expect("terrain arrays from the installed game");
    let read_ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!("read + parse {files} file reads in {read_ms:.0} ms (GameFiles {:?})", gf.stats());

    let mut all_equal = true;
    let (mut decode_ms, mut stored_total, mut rgba_total) = (0.0, 0u64, 0u64);
    for a in &arrays {
        let c = captured.iter().find(|c| c.desc[0] == a.slot).unwrap_or_else(|| panic!("capture has no t{}", a.slot));
        let ours = [a.slot, a.width, a.height, a.layers(), a.mips, a.srgb() as u32];
        eprintln!("t{}: ours {:?} capture {:?} (format {} -> DXGI {:?})", a.slot, ours, c.desc, a.source_format, a.dxgi_format());
        assert_eq!(ours, c.desc, "t{} descriptor", a.slot);
        let t = Instant::now();
        let decoded = a.decode_rgba8().expect("decode");
        decode_ms += t.elapsed().as_secs_f64() * 1e3;
        stored_total += a.stored_bytes();
        let (mut eq, mut total, mut first) = (0u64, 0u64, None::<String>);
        let mut per_mip = vec![(0u64, 0u64); a.mips as usize];
        for (layer, levels) in decoded.iter().enumerate() {
            for (mip, ours) in levels.iter().enumerate() {
                let (off, len) = c.subs[layer * a.mips as usize + mip];
                let theirs = &cap[off..off + len];
                assert_eq!(ours.len(), len, "t{} layer {layer} mip {mip} size", a.slot);
                let e = ours.iter().zip(theirs).filter(|(x, y)| x == y).count() as u64;
                if e != len as u64 && first.is_none() {
                    let i = ours.iter().zip(theirs).position(|(x, y)| x != y).unwrap();
                    first = Some(format!("layer {layer} mip {mip} byte {i}: ours {} capture {}", ours[i], theirs[i]));
                }
                eq += e;
                total += len as u64;
                per_mip[mip].0 += e;
                per_mip[mip].1 += len as u64;
            }
        }
        rgba_total += total;
        let mips: Vec<String> = per_mip.iter().enumerate().map(|(m, (e, n))| format!("m{m} {e}/{n}")).collect();
        eprintln!("t{}: bytes equal {eq}/{total}; per mip {}; first difference {}", a.slot, mips.join(", "), first.as_deref().unwrap_or("none"));
        all_equal &= eq == total;
    }
    eprintln!("decode {decode_ms:.0} ms; stored (compressed) {stored_total} B; RGBA8 {rgba_total} B");

    // The whole base packet as the reader takes it (header CB4 from the capture: consts's).
    let t = Instant::now();
    let packet = base_packet_rgba8(&cap[16..688], &arrays).unwrap();
    eprintln!("base packet {} bytes in {:.0} ms", packet.len(), t.elapsed().as_secs_f64() * 1e3);
    assert_eq!(&packet[..1088], &cap[..1088], "header");
    let stored = base_packet_stored(&cap[16..688], &arrays).unwrap();
    let expect = 1092 + arrays.iter().map(|a| 24 + 4 * (a.layers() * a.mips) as usize + a.stored_bytes() as usize).sum::<usize>();
    eprintln!("stored-block base packet {} bytes (RGBA8 {})", stored.len(), packet.len());
    assert_eq!(stored.len(), expect);
    assert!(all_equal, "arrays differ from the capture (see lines above)");
}
