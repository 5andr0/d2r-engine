//! terrain_packet: the `terrain-base-act1_outdoors` prepared entry (and its stored-form twin) (prep cache) on a fresh cache folder:
//! first start converts, a second start (new `Cache`, as a new process) is a hit; both give the
//! bytes of the direct build, and the packet parses as the window producer's base packet.
//! The entry holds the packet as stored (a Zstd frame unless `D2R_TERRAIN_COMPRESS=0`); the
//! tests compare it decoded through the terrain_packet reader, so they hold with compression on or off.
//!
//! Needs the installed game files (`D2R_GAME_FILES`).
//! Cache folder: `D2R_TERRAIN_PREP_DIR`, else a fresh folder under the system temp dir
//! (removed at the end). Run:
//! `cargo test -p d2r-map --profile iter --test terrain_prepared -- --nocapture`.
use d2r_assets::prepared::{Cache, InstalledGame, Mode, Preparer};
use d2r_map::generation::terrain_cache::BasePacket;
use d2r_map::terrain_packet::{
    build, build_biome_form, decode_packet_entry, kind_of, terrain_compress_on, Form, TerrainBase, ACT1_OUTDOORS, PACKET,
};
use std::sync::Arc;
use std::time::Instant;

#[test]
fn prepared_entry_first_and_second_start() {
    let gf = d2r_assets::gamefiles::require();
    let (dir, remove) = match std::env::var_os("D2R_TERRAIN_PREP_DIR") {
        Some(d) => (std::path::PathBuf::from(d), false),
        None => (std::env::temp_dir().join(format!("terrain-prep-{}", std::process::id())), true),
    };
    let _ = std::fs::remove_dir_all(dir.join(TerrainBase::default().kind()));

    let t = Instant::now();
    let direct = build(&mut |rel: &str| gf.read(rel).map(Arc::from)).expect("direct build");
    eprintln!("direct build: {} B in {:.2} s", direct.len(), t.elapsed().as_secs_f64());

    let mut times = vec![];
    for start in ["first", "second"] {
        let t = Instant::now();
        let cache = Cache::open(&dir, Mode::On).unwrap();
        let e = cache.ensure(&TerrainBase::default(), &InstalledGame).expect("ensure");
        let ensured = t.elapsed().as_secs_f64();
        let entry = e.read(PACKET).unwrap();
        let raw_entry = entry == direct;
        let packet = decode_packet_entry(entry).expect("terrain reader decodes the entry");
        let total = t.elapsed().as_secs_f64();
        eprintln!("{start} start: converted {} ensure {ensured:.2} s, + packet read and decode {:.2} s = {total:.2} s (entry {})", e.converted, total - ensured, if raw_entry { "raw" } else { "zstd" });
        assert_eq!(e.converted, start == "first");
        assert!(packet == direct, "{start} start: decoded cached packet differs from the direct build");
        if !terrain_compress_on() {
            assert!(raw_entry, "{start} start: compression off stores the raw packet");
        }
        times.push(total);
    }
    let base = BasePacket::parse(direct.into()).expect("window producer parses the packet");
    let slots: Vec<u32> = base.arrays.iter().map(|a| a.slot).collect();
    assert_eq!(slots, [10, 11, 12, 13, 34]);
    eprintln!("terrain prepared: first {:.2} s, second {:.2} s, slots {slots:?}", times[0], times[1]);
    if remove {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The stored form has its own entry: ensuring it beside the RGBA8 entry converts it once and
/// leaves the RGBA8 entry a hit (no rewrite when switching forms), and its packet is the direct
/// stored build (act1_outdoors: 43,838,532 B, the game files' blocks).
#[test]
fn stored_form_is_its_own_entry() {
    let gf = d2r_assets::gamefiles::require();
    let dir = std::env::temp_dir().join(format!("terrain-prep-stored-{}", std::process::id()));
    let rgba8 = TerrainBase { biome: ACT1_OUTDOORS.into(), form: Form::Rgba8 };
    let stored = TerrainBase { biome: ACT1_OUTDOORS.into(), form: Form::Stored };
    assert_eq!(rgba8.kind(), "terrain-base-act1_outdoors");
    assert_eq!(stored.kind(), kind_of(ACT1_OUTDOORS, Form::Stored));
    assert_ne!(rgba8.kind(), stored.kind());

    let direct = build_biome_form(ACT1_OUTDOORS, Form::Stored, &mut |rel: &str| gf.read(rel).map(Arc::from), &mut |_, _| {}).expect("stored build");
    assert_eq!(direct.len(), 43_838_532);
    let cache = Cache::open(&dir, Mode::On).unwrap();
    assert!(cache.ensure(&rgba8, &InstalledGame).expect("rgba8").converted);
    let e = cache.ensure(&stored, &InstalledGame).expect("stored");
    assert!(e.converted);
    let entry = decode_packet_entry(e.read(PACKET).unwrap()).expect("terrain reader decodes the stored entry");
    assert!(entry == direct, "decoded stored entry differs from the direct stored build");
    let again = Cache::open(&dir, Mode::On).unwrap();
    assert!(!again.ensure(&rgba8, &InstalledGame).expect("rgba8 again").converted, "rgba8 entry rewritten");
    assert!(!again.ensure(&stored, &InstalledGame).expect("stored again").converted, "stored entry rewritten");
    // The window producer's base-packet reader takes the stored blocks with their
    // DXGI format words (t10 BC3 sRGB 78, t11/t12 BC3 77, t13/t34 BC4 80).
    let base = BasePacket::parse(direct.clone().into()).expect("window producer parses the stored packet");
    let words: Vec<(u32, u32)> = base.arrays.iter().map(|a| (a.slot, a.srgb)).collect();
    assert_eq!(words, [(10, 78), (11, 77), (12, 77), (13, 80), (34, 80)]);
    eprintln!("terrain prepared stored: {} B, both entries resident, words {words:?}", direct.len());
    let _ = std::fs::remove_dir_all(&dir);
}
