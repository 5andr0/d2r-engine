use super::*;
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    std::env::var_os("D2R_TERRAIN_SCENE_ROOT")
        .expect("actual private source root")
        .into()
}
fn original() -> Arc<SourceWitness> {
    use crate::water_mixed::HostInput;
    let r = root();
    let h = r.join("artifacts/developer-update43/bank45");
    let paths = [
        "native/src/source_water45.h",
        "native/src/source_light_grid26.h",
        "native/src/particle_capture_loop.h",
        "native/src/main.cpp",
        "layout28/water.bin",
        "waypoint26/lights.bin",
        "unit-world.bin",
    ];
    Arc::new(SourceWitness::seal(|role| {
        let at = HostInput::ALL.iter().position(|p| *p == role).unwrap();
        Ok(fs::read(if role == HostInput::ControlledConfig {
            r.join("artifacts/rust-migration192/review/material-binding-astra34/continuation35/CURRENT_CONTROLLED_FIXTURE35.json")
        } else { h.join(paths[at]) })?)
    }, |p| Ok(fs::read(r.join("artifacts/blood-moor-reflections-worker/source").join(p))?)).unwrap())
}
#[test]
fn pure_grid_record_shape_and_homogeneous_fail_closed_controls() {
    let view = std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. });
    assert!(pack(&[0; 47], &[0; 64], &view).is_err());
    assert!(pack(&[0; 144], &[0; 64], &view).is_err());
    assert!(pack(&[], &[0; 63], &view).is_err());
    assert!(pack(&[], &[0; 64], &[0.; 16]).is_err());
    let mut bad = view;
    bad[0] = f32::NAN;
    assert!(pack(&[], &[0; 64], &bad).is_err());
}
#[test]
#[ignore = "authenticated source and actual prior producer payloads required"]
fn actual_selected_source_preserves_owner_pair_bytes_and_empty_point_recipe() {
    let source = original();
    let pair = SelectedSource::seal(
        source.clone(),
        GridEmitterSelection::RetainedWaypointPairAndUnit,
    )
    .unwrap();
    let unit = source
        .clone()
        .select_scene_lights(GridEmitterSelection::UnitOnlyNoWaypointObject)
        .unwrap();
    assert!(Arc::ptr_eq(pair.source(), unit.source()));
    let a = source.shared_packet_bytes();
    let b = unit.source().shared_packet_bytes();
    assert!(Arc::ptr_eq(&a, &b));
    let f = source.controlled_frame();
    let view = f.view_row_major_f32_bits.map(f32::from_bits);
    let points = pair.point_world_records(114).unwrap();
    assert_eq!(points.len(), 96);
    assert!(unit.point_world_records(114).unwrap().is_empty());
    assert!(unit.point_world_records(240).is_err());
    let pair_data = pair.expected_packed(f.seconds_bits, &view).unwrap();
    let dir =
        root().join("artifacts/rust-migration192/map/terrain40-provider/tests02/actual-terrain");
    for (n, expected) in ["counts.bin", "indices.bin", "records.bin"]
        .into_iter()
        .zip(&pair_data)
    {
        assert_eq!(fs::read(dir.join(n)).unwrap(), *expected);
    }
    let unit_data = unit.expected_packed(f.seconds_bits, &view).unwrap();
    assert_eq!(unit_data[0], 0x01000000u32.to_le_bytes());
    assert_eq!(unit_data[1], vec![0; 1024]);
    assert_eq!(unit_data[2].len(), 160);
    assert!(unit_data[2][64..].iter().all(|b| *b == 0));
    // Identical original transformed unit record, moved only by original pointCount.
    assert_eq!(unit_data[2][..64], pair_data[2][96..160]);
    unit.validate_packed(
        f.seconds_bits,
        &view,
        [&unit_data[0], &unit_data[1], &unit_data[2]],
    )
    .unwrap();
    assert!(
        unit.validate_packed(
            f.seconds_bits,
            &view,
            [&pair_data[0], &pair_data[1], &pair_data[2]]
        )
        .is_err()
    );
    assert!(
        pair.validate_packed(
            f.seconds_bits,
            &view,
            [&unit_data[0], &unit_data[1], &unit_data[2]]
        )
        .is_err()
    );
    assert!(unit.expected_packed(f.seconds_bits ^ 1, &view).is_err());
    let mut wrong = view;
    wrong[0] = f32::from_bits(wrong[0].to_bits() ^ 1);
    assert!(unit.expected_packed(f.seconds_bits, &wrong).is_err());
    for role in 0..3 {
        let mut bad = unit_data.clone();
        bad[role][0] ^= 1;
        assert!(
            unit.validate_packed(f.seconds_bits, &view, [&bad[0], &bad[1], &bad[2]])
                .is_err()
        );
    }
    let mut bad = unit_data.clone();
    bad[2][159] = 1;
    assert!(
        unit.validate_packed(f.seconds_bits, &view, [&bad[0], &bad[1], &bad[2]])
            .is_err()
    );
}
#[test]
#[ignore = "actual Terrain40 bank and original complete shader evidence required"]
fn selected_terrain_reuses_exact_program_and_old_seal_remains_strict() {
    use crate::terrain_scene::{self as t, Host, HostRole, Inputs, OwnedFrame, Source};
    let r = root();
    let paths: serde_json::Value = serde_json::from_slice(&fs::read(r.join("artifacts/rust-migration192/shader/terrain-scene40/negative-source-substitution01/actual-host-files.json")).unwrap()).unwrap();
    let host = Arc::new(
        Host::seal(|role| Ok(fs::read(paths[format!("{role:?}")].as_str().unwrap())?.into()))
            .unwrap(),
    );
    assert_eq!(HostRole::ALL.len(), 10);
    let sources = crate::terrain::TerrainSources::load(|p| {
        Ok(fs::read(
            r.join("artifacts/synchronous-water/native08/source")
                .join(p),
        )?)
    })
    .unwrap();
    let source = Arc::new(
        Source::seal(
            &sources,
            fs::read(r.join("artifacts/developer-update43/bank45/layout28/draw-32-16/packet.bin"))
                .unwrap()
                .into(),
            host,
            fs::read(
                r.join("artifacts/rust-migration192/map/terrain40-provider/INPUTS40-private.json"),
            )
            .unwrap()
            .into(),
        )
        .unwrap(),
    );
    let selected = Arc::new(
        SelectedSource::seal(original(), GridEmitterSelection::UnitOnlyNoWaypointObject).unwrap(),
    );
    let frame = source.frame();
    let bytes = selected
        .expected_packed(frame.seconds.to_bits(), &frame.view)
        .unwrap();
    let old = r.join("artifacts/rust-migration192/map/terrain40-provider/tests02/actual-terrain");
    let banks: Arc<[u8]> = fs::read(old.join("bank-32-16.bin")).unwrap().into();
    // CPU adapter-recipe test; actual new scene/current upload authority is not claimed.
    let owned = || OwnedFrame {
        banks: banks.clone(),
        counts: bytes[0].clone().into(),
        indices: bytes[1].clone().into(),
        records: bytes[2].clone().into(),
        source_epoch: 1,
    };
    assert!(Inputs::seal(source.clone(), owned()).is_err());
    let w = Inputs::seal_selected(source.clone(), owned(), selected).unwrap();
    assert_eq!(
        w.light_grid_selection(),
        GridEmitterSelection::UnitOnlyNoWaypointObject
    );
    let dir = r.join("artifacts/rust-migration192/shader/terrain-scene40/probe01");
    let p: t::FragmentProgram =
        serde_json::from_slice(&fs::read(dir.join("fragment-program.json")).unwrap()).unwrap();
    let binary = fs::read(dir.join("pixel-lowered.spv")).unwrap();
    t::validate(&sources, &w, &p, &binary).unwrap();
    let key = p.identity.key().unwrap();
    assert_eq!(
        key,
        "31afc932e1801c2ee1b171d0f33f09be47c4ebe88321049e11543d892de1c785"
    );
    let cache: PathBuf = std::env::var_os("D2R_GRID_SELECTED_CACHE")
        .expect("fresh private output")
        .into();
    assert!(!cache.exists());
    t::store(&cache, &sources, &w, &p, &binary).unwrap();
    let (loaded, b) = t::load(&cache, &sources, &w, &p.identity).unwrap().unwrap();
    assert_eq!(b, binary);
    assert_eq!(loaded.shader.wgsl, p.shader.wgsl);
    let (v, vb) = crate::terrain::compose(&sources).unwrap();
    assert_eq!(
        t::link(&sources, &w, &v, &vb, &p, &binary).unwrap().key,
        "c306bd684e3df95c306413949e032bfbd57bb05e3bb6f9d147fc34a6655ba200"
    );
    let pair = Arc::new(
        SelectedSource::seal(
            original(),
            GridEmitterSelection::RetainedWaypointPairAndUnit,
        )
        .unwrap(),
    );
    assert!(Inputs::seal_selected(source.clone(), owned(), pair).is_err());
    let mut corrupted = owned();
    let mut b = corrupted.banks.to_vec();
    b[16 * 1536 + 320] |= 16;
    corrupted.banks = b.into();
    let selected = Arc::new(
        SelectedSource::seal(original(), GridEmitterSelection::UnitOnlyNoWaypointObject).unwrap(),
    );
    assert!(Inputs::seal_selected(source, corrupted, selected).is_err());
}
