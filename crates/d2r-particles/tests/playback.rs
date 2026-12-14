use d2r_assets::source::AssetBytes;
use d2r_particles::playback::*;
use std::{fs, path::PathBuf, sync::Arc};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}
fn snapshot() -> Arc<RecordingSnapshot> {
    let path = "artifacts/rust-migration192/particles/playback14/snapshot-manifest.json";
    let bytes = fs::read(root().join(path)).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&bytes).unwrap();
    let mut inputs = Vec::new();
    for f in manifest
        .files
        .iter()
        .chain(std::iter::once(&manifest.original_source))
    {
        let path = if f.key.starts_with("data/") {
            root().join(".local/extracted").join(&f.key)
        } else {
            root().join(&f.key)
        };
        inputs.push(AssetBytes::new(f.key.clone(), fs::read(path).unwrap()));
    }
    RecordingSnapshot::new(AssetBytes::new(path, bytes), inputs).unwrap()
}
fn scene() -> RecordedScene {
    let snap = snapshot();
    RecordedScene::read(
        snap,
        "artifacts/ice-blast-worker/bundles/fx-231402a7c39a/effect.d12",
        "artifacts/ice-blast-worker/bundles/fx-231402a7c39a/asset.d12",
    )
    .unwrap()
}
fn emitter() -> Arc<EmitterSnapshot> {
    Arc::new(EmitterSnapshot {
        transform_bits: [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 13., 17., 19., 1.,
        ]
        .map(f32::to_bits),
        basis_id: "explicit-test-source-basis".into(),
        placement_provenance: "authored test transport matrix only; no recovered host basis".into(),
        owner: 7,
        session: 11,
        generation: 3,
        tick: 29,
    })
}
fn hash(bytes: &[u8]) -> String {
    AssetBytes::new("hash-only", bytes.to_vec()).sha256_hex()
}
#[test]
#[ignore = "requires corrected showcase100 retained packet corpus"]
fn corrected_streams_match_independent_packet_slices() {
    let scene = scene();
    assert_eq!(scene.draws().len(), 6);
    assert_eq!(scene.mesh_parts().len(), 6);
    assert_eq!(scene.duration(), 6.);
    let oracle: serde_json::Value = serde_json::from_slice(
        &fs::read(
            root().join("artifacts/rust-migration192/particles/playback14/packet-oracle.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut checked = 0;
    for case in oracle["cases"].as_array().unwrap() {
        let time = f32::from_bits(case["time_bits"].as_u64().unwrap() as u32);
        let sample = scene
            .sample(
                ClockInput {
                    absolute_scene_time: 1042.25,
                    effect_local_age: time,
                },
                PlaybackPolicy::ClampCapturedEnd,
                emitter(),
            )
            .unwrap();
        assert_eq!(sample.clocks.absolute_scene_time, 1042.25);
        let index = case["draw"].as_u64().unwrap() as usize;
        let draw = &sample.draws[index];
        assert_eq!(draw.source_frame, case["frame"].as_u64().unwrap() as usize);
        assert_eq!(draw.frame.enabled, case["enabled"].as_u64().unwrap() as u32);
        assert_eq!(hash(draw.frame.raw.bytes()), case["raw_sha256"]);
        assert_eq!(hash(draw.frame.record.bytes()), case["record_sha256"]);
        assert_eq!(
            draw.frame.record.range().start,
            case["record_offset"].as_u64().unwrap() as usize
        );
        let material: Vec<_> = draw
            .material_words
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        assert_eq!(hash(&material), case["material_sha256"]);
        assert!(Arc::ptr_eq(
            &draw.frame.raw.backing().shared_bytes(),
            &scene.draws()[index].packet_identity.shared_bytes()
        ));
        assert!(!sample.full_live_vm);
        assert_eq!(
            sample.ribbon_channel,
            ChannelState::AbsentFromSelectedRecording
        );
        assert_eq!(
            sample.light_channel,
            ChannelState::AbsentFromSelectedRecording
        );
        checked += 1;
    }
    assert_eq!(checked, 60);
    assert!(!scene.draws()[0].source_billboard);
    assert!(scene.draws()[1..].iter().all(|d| d.source_billboard));
    assert!(scene.draws()[1].camera_axis_stream.is_some());
    assert_eq!(
        scene.draws()[1].original_vs.backing().original_path(),
        "artifacts/ice-blast-worker/bundles/fx-231402a7c39a/1/billboard-source.d12"
    );
    let alive = scene
        .sample(
            ClockInput {
                absolute_scene_time: 999.,
                effect_local_age: 5.5,
            },
            PlaybackPolicy::Finite,
            emitter(),
        )
        .unwrap();
    assert_eq!(alive.draws.len(), 6);
    let end = scene
        .sample(
            ClockInput {
                absolute_scene_time: 999.,
                effect_local_age: 6.,
            },
            PlaybackPolicy::Finite,
            emitter(),
        )
        .unwrap();
    assert!(end.draws.is_empty());
    assert!(end.source_sample_time.is_none());
    let looped = scene
        .sample(
            ClockInput {
                absolute_scene_time: 2000.,
                effect_local_age: 7.25,
            },
            PlaybackPolicy::RepeatCaptured { loop_start: 2. },
            emitter(),
        )
        .unwrap();
    assert_eq!(looped.source_sample_time, Some(3.25));
}
#[test]
#[ignore = "requires corrected showcase100 retained packet corpus"]
fn corrected_sequence_preserves_clocks_and_tail() {
    let snap = snapshot();
    let seq = RecordedSequence::read(
        snap.get("artifacts/developer-update43/far-target92/collision92/sequence.d12")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(seq.name, "Ice Bolt");
    assert_eq!(seq.layers[1].effect_id, "231402a7c39a");
    assert_eq!(seq.timeline.release.to_bits(), 0.333333343f32.to_bits());
    assert_eq!(seq.speed_bits, 28.125f32.to_bits());
    assert!(!seq.timeline.at(Stage::Projectile, 3.5).unwrap().active);
    assert!(seq.timeline.captured_lifecycle(3.5, 6.).unwrap().active);
    assert_eq!(
        seq.timeline
            .captured_lifecycle(3.5, 6.)
            .unwrap()
            .age
            .to_bits(),
        (3.5f32 - seq.timeline.release).to_bits()
    );
    assert!(
        !seq.timeline
            .captured_lifecycle(seq.timeline.release + 6., 6.)
            .unwrap()
            .active
    );
    let scene = scene();
    let input = ClockInput {
        absolute_scene_time: 100.25,
        effect_local_age: 0.25,
    };
    let before = emitter();
    let out = scene
        .sample(input, PlaybackPolicy::Finite, Arc::clone(&before))
        .unwrap();
    assert!(Arc::ptr_eq(&before, &out.emitter));
    assert_eq!(out.emitter.transform_bits, before.transform_bits);
    assert_eq!(out.clocks.absolute_scene_time, 100.25);
    assert_eq!(out.source_sample_time, Some(0.25));
}
#[test]
#[ignore = "requires corrected showcase100 retained packet corpus"]
fn snapshot_rejects_change_and_missing_context() {
    let snap = snapshot();
    assert!(RecordingSnapshot::new(snap.identity().clone(), Vec::new()).is_err());
    let mut changed = Vec::new();
    for f in snap
        .manifest()
        .files
        .iter()
        .chain(std::iter::once(&snap.manifest().original_source))
    {
        let original = snap.get(&f.key).unwrap();
        if changed.is_empty() {
            let mut bytes = original.bytes().to_vec();
            bytes[0] ^= 1;
            changed.push(AssetBytes::new(f.key.clone(), bytes));
        } else {
            changed.push(original);
        }
    }
    assert!(RecordingSnapshot::new(snap.identity().clone(), changed).is_err());
    let scene = scene();
    let bad = ClockInput {
        absolute_scene_time: f32::NAN,
        effect_local_age: 0.,
    };
    assert!(
        scene
            .sample(bad, PlaybackPolicy::Finite, emitter())
            .is_err()
    );
    let mut e = (*emitter()).clone();
    e.basis_id.clear();
    assert!(
        scene
            .sample(
                ClockInput {
                    absolute_scene_time: 1.,
                    effect_local_age: 0.
                },
                PlaybackPolicy::Finite,
                Arc::new(e)
            )
            .is_err()
    );
    assert!(
        scene
            .sample(
                ClockInput {
                    absolute_scene_time: 1.,
                    effect_local_age: 0.
                },
                PlaybackPolicy::RepeatCaptured { loop_start: 6. },
                emitter()
            )
            .is_err()
    );
}
#[test]
fn truncated_playback_packets_fail() {
    assert!(RecordedSequence::read(AssetBytes::new("test", b"D2SEQ002".to_vec())).is_err());
    assert!(ByteView::new(AssetBytes::new("test", vec![0; 4]), 0..5).is_err());
}

#[test]
fn snapshot_requires_unique_exact_keys_and_declared_bindings() {
    use std::collections::BTreeMap;
    let declared = AssetBytes::new("declared", vec![1]);
    let origin = AssetBytes::new("origin", vec![2]);
    let undeclared = AssetBytes::new("undeclared", vec![3]);
    let expected = |value: &AssetBytes| ExpectedFile {
        key: value.original_path().into(),
        sha256: value.sha256_hex(),
    };
    let base = RecordingManifest {
        schema: 1,
        profile: "captured-effect-playback-v1".into(),
        provenance: "derived-capture-qualified-host".into(),
        limitations: vec!["test fixture only".into()],
        original_source: expected(&origin),
        files: vec![expected(&declared)],
        ribbon_channel: "absent-from-selected-recording".into(),
        light_channel: "absent-from-selected-recording".into(),
        path_bindings: BTreeMap::from([("captured-path".into(), "declared".into())]),
    };
    let construct = |manifest: &RecordingManifest, inputs: Vec<AssetBytes>| {
        RecordingSnapshot::new(
            AssetBytes::new("manifest", serde_json::to_vec(manifest).unwrap()),
            inputs,
        )
    };
    assert!(construct(&base, vec![declared.clone(), origin.clone()]).is_ok());
    // Exact independent-review reproduction: repeated manifest key concealed an unhashed extra input.
    let mut repeated = base.clone();
    repeated.files.push(expected(&declared));
    repeated
        .path_bindings
        .insert("captured-path".into(), "undeclared".into());
    let error = construct(
        &repeated,
        vec![declared.clone(), origin.clone(), undeclared.clone()],
    )
    .unwrap_err();
    assert!(error.0.contains("duplicate expected key"));
    let mut collision = base.clone();
    collision.files.push(expected(&origin));
    assert!(
        construct(&collision, vec![declared.clone(), origin.clone()])
            .unwrap_err()
            .0
            .contains("original source collision")
    );
    assert!(
        construct(
            &base,
            vec![declared.clone(), origin.clone(), declared.clone()]
        )
        .unwrap_err()
        .0
        .contains("duplicate snapshot key")
    );
    assert!(
        construct(&base, vec![origin.clone()])
            .unwrap_err()
            .0
            .contains("key set differs")
    );
    assert!(
        construct(
            &base,
            vec![declared.clone(), origin.clone(), undeclared.clone()]
        )
        .unwrap_err()
        .0
        .contains("key set differs")
    );
    assert!(
        construct(
            &base,
            vec![declared.clone(), AssetBytes::new("origin", vec![9])]
        )
        .unwrap_err()
        .0
        .contains("original source hash mismatch")
    );
    assert!(
        construct(
            &base,
            vec![AssetBytes::new("declared", vec![9]), origin.clone()]
        )
        .unwrap_err()
        .0
        .contains("snapshot hash mismatch")
    );
    let mut absent_binding = base.clone();
    absent_binding
        .path_bindings
        .insert("unused-captured-path".into(), "undeclared".into());
    assert!(
        construct(&absent_binding, vec![declared.clone(), origin.clone()])
            .unwrap_err()
            .0
            .contains("binding target")
    );
    let mut source_binding = base.clone();
    source_binding
        .path_bindings
        .insert("captured-path".into(), "origin".into());
    assert!(
        construct(&source_binding, vec![declared.clone(), origin.clone()])
            .unwrap_err()
            .0
            .contains("binding target")
    );
    let mut empty_binding = base.clone();
    empty_binding
        .path_bindings
        .insert("".into(), "declared".into());
    assert!(
        construct(&empty_binding, vec![declared.clone(), origin.clone()])
            .unwrap_err()
            .0
            .contains("invalid captured path")
    );
    let mut folder = base.clone();
    folder
        .path_bindings
        .insert("draw-folder".into(), "draw".into());
    let mut inputs = vec![declared.clone(), origin.clone()];
    for name in ["mesh-preview.d12", "samplers.d12", "textures.d12"] {
        let value = AssetBytes::new(format!("draw/{name}"), vec![4]);
        folder.files.push(expected(&value));
        inputs.push(value);
    }
    assert!(construct(&folder, inputs.clone()).is_ok());
    folder.files.pop();
    inputs.pop();
    assert!(
        construct(&folder, inputs)
            .unwrap_err()
            .0
            .contains("binding target")
    );
}
