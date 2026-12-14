//! bank_template CPU test: the produced setter rows (`d2r_map::setter_rows`) that the loaders
//! `MapSetterRows::load` / `map_foliage::SetterRows::load` now return, against the retained
//! capture files they used to open.
//! - the canonical SourceBank setter output (`preflight_bank`) is byte-identical;
//! - the d2r-map packer equals `map_environment::setter_rows` (the viewer's live packer);
//! - both loaders return the same rows.
//!
//! Run: `D2R_ROOT=<repo> cargo test -p d2r-render --features "map-traversal map-foliage"
//! --test setter_rows -- --ignored`. Ignored: the streamed packet and the retained setter captures are outside git.
#![cfg(all(feature = "map-traversal", feature = "map-foliage"))]

use d2r_map::environment::{self as env, BoxFlags, EnvironmentData, GameClock, TimeOfDay};
use d2r_map::setter_rows as sr;
use d2r_render::map_environment as envm;
use d2r_render::map_foliage::SetterRows;
use d2r_render::map_terrain::{self as t, MapSetterRows};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var_os("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}
/// First terrain bank of a streamed native-host17 packet (same input as map_environment_tests).
const STREAMED_PACKET: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/store/packets/bank-b6ae9beb48e227dee3c79016-1/thin.bin";

#[test]
#[ignore = "reads the streamed packet and the retained setter captures outside git (D2R_ROOT)"]
fn produced_setter_rows_give_the_retained_setter_output() {
    let r = root();
    let packet = r.join(STREAMED_PACKET);
    let b = std::fs::read(packet).unwrap();
    assert_eq!(&b[..8], b"BMMP2101");
    let bank = &b[28..28 + t::BANK_BYTES];

    let retained = MapSetterRows::load_retained(&r).unwrap();
    let produced = MapSetterRows::load(&r).unwrap();
    let foliage = SetterRows::load(&r).unwrap();
    assert!(foliage.sh == produced.sh && foliage.day == produced.day && foliage.exposure == produced.exposure, "both loaders return the produced rows");

    let mut checked = 0;
    for focus in [[2300., 2., 220.], [1800., 2., 900.], [2600., 2., 40.]] {
        let f = t::OriginalCamera::gameplay(focus).unwrap().frame(focus, 1.0);
        let a = t::preflight_bank(bank, &f, &retained).unwrap();
        let p = t::preflight_bank(bank, &f, &produced).unwrap();
        assert_eq!(a.len(), p.len());
        let d: Vec<usize> = a.iter().zip(&p).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i).collect();
        assert!(d.is_empty(), "setter output differs at {focus:?}: {} bytes, first {:?}", d.len(), d.first());
        checked += a.len();
    }
    eprintln!("setter output byte-identical: {checked} bytes over 3 cameras");

    // The d2r-map packer equals the viewer's live packer at three clocks.
    let mut read = env::file_reader(r.join(sr::EXTRACTED_DATA));
    let biome_path = env::generated_room_biome(sr::BLOOD_MOOR.0, sr::BLOOD_MOOR.1).unwrap();
    let data = EnvironmentData::load(&[biome_path], &mut read).unwrap();
    let biome = &data.biomes[biome_path];
    for (slot, frac) in [(TimeOfDay::Day, 0.5), (TimeOfDay::Night, 0.5), (TimeOfDay::Dawn1, 0.3)] {
        let (cycle, fr) = GameClock::at(slot, frac).cycle();
        let ctx = env::time_of_day_contexts(biome, &env::time_of_day_weights(cycle, fr)).unwrap();
        let blended = env::blend(&data.profiles, &ctx, BoxFlags { global_lights: true, ibl: true }).unwrap();
        let mine = sr::pack(&blended, biome).unwrap();
        let live = envm::setter_rows(&blended, biome).unwrap();
        assert!(mine.sh == live.sh && mine.day == live.day && mine.exposure == live.exposure, "packers differ at {slot:?} {frac}");
    }
}
