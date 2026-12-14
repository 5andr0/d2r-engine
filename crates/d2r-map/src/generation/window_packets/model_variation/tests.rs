//! New configured standalone source controls only. No old selector/audio/native replay.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[test]
fn actual_initial_configuration_survives_with_request_owner() {
    let mut cx = ProcessingContext::new(config(0, "explicit-zero-input")).unwrap();
    let probe = cx.metadata_probe();
    let initial = cx.state();
    assert_eq!(
        initial.words[0], 1,
        "characterized builder maps explicit seed0 to1"
    );
    assert_eq!(
        cx.configuration().rng_origin,
        RngConfigurationOrigin::ConfiguredStandaloneSeed(0)
    );
    let reg = cx.load_definition(small(), "load".into()).unwrap();
    let batch = cx.instantiate(reg.sources(), "instantiate".into()).unwrap();
    let pass = cx.process(&batch, "process".into()).unwrap();
    let request = pass.requests()[0].clone();
    drop(cx);
    drop(reg);
    drop(batch);
    drop(pass);
    let receipt = request.event().configuration();
    assert_eq!(
        receipt.rng_origin,
        RngConfigurationOrigin::ConfiguredStandaloneSeed(0)
    );
    assert_eq!(*receipt.initial_state, initial);
    assert_eq!(receipt.lifecycle, "explicit-zero-input");
    assert!(receipt.provenance.contains("authored standalone"));
    drop(request);
    assert_eq!(probe.charged_bytes(), 0);
}

fn config(seed: u32, lifecycle: &str) -> VariationProcessingContextConfig {
    VariationProcessingContextConfig {
        lifecycle: lifecycle.into(),
        provenance: "authored standalone CPU configuration, not native/world-seed parity".into(),
        invocation_history_origin:
            "actual fresh registry construction; test records each explicit event".into(),
        rng: RngInput::ConfiguredStandaloneSeed {
            seed,
            provenance: "explicit test seed, original builder algorithm only".into(),
        },
        limits: VariationLimits {
            sources: 32,
            destinations: 64,
            events: 64,
            candidates_per_component: 32,
            path_bytes: 1024,
            definition_bytes: 256 * 1024,
            metadata_bytes: 32 * 1024 * 1024,
        },
    }
}
fn inputs() -> (AssetBytes, Value) {
    let p = PathBuf::from(
        std::env::var("D2R_VARIATION_INPUTS")
            .expect("mandatory authenticated source inputs, no skip"),
    );
    let manifest: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
    for row in manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .chain(std::iter::once(&manifest["oracle"]))
    {
        let b = std::fs::read(row["path"].as_str().unwrap()).unwrap();
        assert_eq!(b.len() as u64, row["bytes"].as_u64().unwrap());
        assert_eq!(
            format!("{:x}", Sha256::digest(&b)),
            row["sha256"].as_str().unwrap()
        );
    }
    let original = &manifest["original"];
    let bytes = std::fs::read(original["path"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len(), 116784);
    let asset = AssetBytes::new("data/hd/env/preset/act1/outdoors/bord6.json", bytes);
    assert_eq!(
        asset.sha256_hex(),
        "dd5dfa65c5ce3c73f08458628a450c38147366f173aad906c000b9e160250d04"
    );
    let oracle = serde_json::from_slice(
        &std::fs::read(manifest["oracle"]["path"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    (asset, oracle)
}
fn authored(entries: Value) -> AssetBytes {
    AssetBytes::new("data/test/model-variation-authored.json", serde_json::to_vec(&json!({
        "entities":[{"components":[{"type":"ModelVariationDefinitionComponent","variations":entries}]}]
    })).unwrap())
}
fn entry(path: &str, weight: f64) -> Value {
    json!({"filename":path,"weight":weight})
}
fn small() -> AssetBytes {
    authored(json!([entry("data/test/actual-request.model", 1.0)]))
}
fn snapshot(v: &Value) -> StateSnapshot {
    let words: Vec<u32> = v["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as u32)
        .collect();
    StateSnapshot {
        words: words.try_into().unwrap(),
        index: v["index"].as_u64().unwrap() as u32,
        draws: v["draws"].as_u64().unwrap(),
    }
}
fn opt(v: &Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize)
}
fn check_phase(cx: &ProcessingContext, result: &ProcessingResult, oracle: &Value) {
    assert_eq!(
        cx.state(),
        snapshot(&oracle["state"]),
        "entire owned MT state/cursor, independent pinned reference"
    );
    assert_eq!(result.visits().len(), 10);
    for (v, e) in result
        .visits()
        .iter()
        .zip(oracle["visits"].as_array().unwrap())
    {
        assert_eq!(
            *v,
            Visit {
                source: e["source"].as_u64().unwrap() as u32,
                cursor_before: e["cursor_before"].as_u64().unwrap() as usize,
                cursor_after: e["cursor_after"].as_u64().unwrap() as usize,
                mapping: opt(&e["mapping"]),
                candidate: opt(&e["candidate"])
            }
        );
    }
    assert_eq!(
        result.requests().len(),
        oracle["requests"].as_array().unwrap().len()
    );
    for (r, e) in result
        .requests()
        .iter()
        .zip(oracle["requests"].as_array().unwrap())
    {
        assert_eq!(r.source().id(), e["source"].as_u64().unwrap() as u32);
        assert_eq!(
            r.candidate_index(),
            e["candidate"].as_u64().unwrap() as usize
        );
        assert_eq!(r.logical_model_path(), e["path"].as_str().unwrap());
        assert!(
            !r.logical_model_path().contains("_lod0"),
            "no guessed resource rewrite"
        );
        assert_eq!(
            r.properties()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            e["properties_hex"].as_str().unwrap()
        );
        assert_eq!(
            r.draw(),
            DrawReceipt {
                word: e["word"].as_u64().unwrap() as u32,
                ordinal: e["ordinal"].as_u64().unwrap(),
                state_index_before: e["index_before"].as_u64().unwrap() as u32,
                state_index_after: e["index_after"].as_u64().unwrap() as u32,
                threshold_bits: e["threshold_bits"].as_u64().unwrap() as u32
            }
        );
        assert!(!r.native_padding_22_23_known());
        assert_eq!(&r.properties()[14..16], &[255, 255]);
    }
}

#[test]
#[ignore = "needs D2R_VARIATION_INPUTS (private authenticated inputs manifest)"]
fn actual_bord6_ten_groups_shared_context_and_persistent_requests() {
    let (asset, oracle) = inputs();
    let weak = Arc::downgrade(&asset.shared_bytes());
    let mut cx = ProcessingContext::new(config(
        oracle["seed"].as_u64().unwrap() as u32,
        "actual-bord6-owned-context",
    ))
    .unwrap();
    let probe = cx.metadata_probe();
    let registered = cx
        .load_definition(asset, "actual-source-load".into())
        .unwrap();
    assert_eq!(registered.sources().len(), 10);
    for (i, s) in registered.sources().iter().enumerate() {
        assert_eq!(s.id(), i as u32);
        assert_eq!(s.generation(), i as u64 + 1);
        assert_eq!(s.candidate_count(), 9);
        assert_eq!(s.total_weight().to_bits(), 6.0f32.to_bits());
        assert_eq!(
            s.source_indices(),
            (
                oracle["groups"][i]["entity"].as_u64().unwrap() as usize,
                oracle["groups"][i]["component"].as_u64().unwrap() as usize
            )
        );
    }
    // Six r groups, four l groups; repeated r path has two genuine weighted entries.
    for s in &registered.sources()[..6] {
        assert_eq!(s.candidate(2).unwrap().0, s.candidate(8).unwrap().0);
    }
    assert_eq!(size_of::<MappingRecord>(), 8);
    let ordered: Vec<_> = oracle["phases"][0]["order"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| registered.sources()[x.as_u64().unwrap() as usize].clone())
        .collect();
    let batch = cx
        .instantiate(&ordered, "actual-instantiation-permutation".into())
        .unwrap();
    for (i, (m, s)) in batch.records().iter().zip(&ordered).enumerate() {
        assert_eq!(m.source(), s.id());
        assert_eq!(m.destination(), i as u32);
        assert_eq!(&m.bytes()[..4], &s.id().to_le_bytes());
        assert_eq!(batch.destination(i).unwrap().generation(), i as u64 + 1);
    }
    let first = cx
        .process(&batch, "actual-explicit-processing-event-1".into())
        .unwrap();
    check_phase(&cx, &first, &oracle["phases"][0]);
    let retained = first.requests()[0].clone();
    assert!(Arc::ptr_eq(
        &retained.source().record,
        &registered.sources()[retained.source().id() as usize].record
    ));
    let before = cx.state();
    let history = cx.history().len();
    let reused = cx.output(retained.destination()).unwrap().unwrap();
    assert!(Arc::ptr_eq(&reused, &retained));
    assert_eq!(cx.state(), before);
    assert_eq!(cx.history().len(), history);
    assert!(matches!(
        cx.process(&batch, "actual-explicit-processing-event-1".into()),
        Err(VariationError::Replay)
    ));
    assert_eq!(cx.state(), before);
    let second = cx
        .process(&batch, "actual-explicit-processing-event-2".into())
        .unwrap();
    check_phase(&cx, &second, &oracle["phases"][1]);
    assert_eq!(retained.event().sequence(), 2);
    assert_eq!(retained.instantiation_event().sequence(), 1);
    let subset: Vec<_> = [0, 7, 2]
        .iter()
        .map(|i| registered.sources()[*i].clone())
        .collect();
    let subset_batch = cx
        .instantiate(&subset, "actual-second-instantiation-subset".into())
        .unwrap();
    let third = cx
        .process(&subset_batch, "actual-explicit-processing-event-3".into())
        .unwrap();
    check_phase(&cx, &third, &oracle["phases"][2]);
    assert_eq!(
        third
            .visits()
            .iter()
            .filter(|v| v.mapping.is_none())
            .count(),
        7
    );
    assert_eq!(cx.state().draws, 23);
    let path = retained.logical_model_path().to_owned();
    drop(reused);
    drop(first);
    drop(second);
    drop(third);
    drop(batch);
    drop(subset_batch);
    drop(ordered);
    drop(subset);
    drop(registered);
    drop(cx);
    assert!(
        weak.upgrade().is_some(),
        "selected request retains actual source bytes after context destruction"
    );
    assert_eq!(retained.logical_model_path(), path);
    assert_eq!(retained.definition().bytes().len(), 116784);
    assert!(probe.charged_bytes() > 0);
    drop(retained);
    assert!(weak.upgrade().is_none());
    assert_eq!(probe.charged_bytes(), 0);
    eprintln!(
        "1147 SOURCE_POSITIVE: actual bord6 10 components/90 candidates, 23 new configured draws, reverse/cursor/duplicate/property/full-state matches; request ownership final0; model resource unresolved"
    );
}

#[test]
fn fresh_empty_and_unmatched_do_not_draw() {
    let mut cx = ProcessingContext::new(config(0x1147, "empty-and-unmatched")).unwrap();
    let probe = cx.metadata_probe();
    let empty = cx
        .load_definition(authored(json!([])), "empty-load".into())
        .unwrap();
    let nonempty = cx.load_definition(small(), "nonempty-load".into()).unwrap();
    let before = cx.state();
    let batch = cx
        .instantiate(empty.sources(), "empty-instantiation".into())
        .unwrap();
    let result = cx.process(&batch, "empty-process".into()).unwrap();
    assert_eq!(result.requests().len(), 0);
    assert_eq!(result.visits().len(), 2);
    assert_eq!(result.visits()[0].mapping, None);
    assert_eq!(result.visits()[1].mapping, Some(0));
    assert!(cx.output(batch.destination(0).unwrap()).unwrap().is_none());
    assert_eq!(cx.state(), before);
    let no_mappings = cx
        .instantiate(&[], "no-mappings-instantiation".into())
        .unwrap();
    let unmatched = cx
        .process(&no_mappings, "unmatched-process".into())
        .unwrap();
    assert!(unmatched.visits().iter().all(|v| v.mapping.is_none()));
    assert_eq!(cx.state(), before);
    drop(unmatched);
    drop(no_mappings);
    drop(result);
    drop(batch);
    drop(empty);
    drop(nonempty);
    drop(cx);
    assert_eq!(probe.charged_bytes(), 0);
}

#[test]
fn real_foreign_stale_duplicate_and_event_refusals() {
    let mut a = ProcessingContext::new(config(0x1147, "registry-a")).unwrap();
    let mut b = ProcessingContext::new(config(0x1148, "registry-b")).unwrap();
    let source_a = a.load_definition(small(), "load-a".into()).unwrap();
    let source_b = b.load_definition(small(), "load-b".into()).unwrap();
    assert_eq!(source_a.sources()[0].id(), source_b.sources()[0].id());
    assert!(matches!(
        a.instantiate(source_b.sources(), "foreign".into()),
        Err(VariationError::Foreign)
    ));
    assert!(matches!(
        a.instantiate(
            &[source_a.sources()[0].clone(), source_a.sources()[0].clone()],
            "duplicate".into()
        ),
        Err(VariationError::Invalid("duplicate mapping source"))
    ));
    let mut stale = source_a.sources()[0].clone();
    stale.generation += 1;
    assert!(matches!(
        a.instantiate(&[stale], "stale".into()),
        Err(VariationError::Stale)
    ));
    assert_eq!(a.destination_count(), 0);
    assert_eq!(a.history().len(), 1);
    let batch_a = a
        .instantiate(source_a.sources(), "instantiate-a".into())
        .unwrap();
    let batch_b = b
        .instantiate(source_b.sources(), "instantiate-b".into())
        .unwrap();
    let before = a.state();
    assert!(matches!(
        a.process(&batch_b, "foreign-process".into()),
        Err(VariationError::Foreign)
    ));
    assert_eq!(a.state(), before);
    let mut dest = batch_a.destination(0).unwrap().clone();
    dest.generation += 1;
    assert!(matches!(a.output(&dest), Err(VariationError::Stale)));
    assert!(matches!(
        a.load_definition(small(), "load-a".into()),
        Err(VariationError::Replay)
    ));
    let result = a.process(&batch_a, "explicit-once".into()).unwrap();
    let before = a.state();
    assert!(matches!(
        a.process(&batch_a, "explicit-once".into()),
        Err(VariationError::Replay)
    ));
    assert_eq!(a.state(), before);
    assert_eq!(
        result.requests()[0].logical_model_path(),
        "data/test/actual-request.model"
    );
}

#[test]
#[ignore = "needs D2R_VARIATION_INPUTS (private authenticated inputs manifest)"]
fn carried_state_crosses_refill_and_invalid_state_refuses() {
    let (_, oracle) = inputs();
    let carried = &oracle["carried_state"];
    let mut cfg = config(0x1147, "explicit-carried-state");
    cfg.rng = RngInput::ConfiguredState {
        state: snapshot(&carried["before"]),
        provenance: "authored explicit carry-in cursor/state fixture; not native invocation parity"
            .into(),
    };
    let mut cx = ProcessingContext::new(cfg).unwrap();
    let reg = cx.load_definition(small(), "carry-load".into()).unwrap();
    let batch = cx
        .instantiate(reg.sources(), "carry-instantiation".into())
        .unwrap();
    for i in 0..3 {
        let result = cx
            .process(&batch, format!("explicit-carry-event-{i}"))
            .unwrap();
        assert_eq!(
            result.requests()[0].draw().word,
            carried["words"][i].as_u64().unwrap() as u32
        );
    }
    assert_eq!(cx.state(), snapshot(&carried["after"]));
    for state in [
        StateSnapshot {
            words: [0; 624],
            index: 0,
            draws: 0,
        },
        StateSnapshot {
            words: [1; 624],
            index: 625,
            draws: 0,
        },
    ] {
        let mut cfg = config(1, "invalid-state");
        cfg.rng = RngInput::ConfiguredState {
            state,
            provenance: "explicit invalid test input".into(),
        };
        assert!(matches!(
            ProcessingContext::new(cfg),
            Err(VariationError::Invalid("MT state/index"))
        ));
    }
}

#[test]
fn source_defaults_low_payload_opaque_bytes_and_ignored_floor() {
    let mut cfg = config(1, "inclusive-zero-state");
    let mut words = [0; 624];
    words[623] = 1;
    cfg.rng = RngInput::ConfiguredState {
        state: StateSnapshot {
            words,
            index: 0,
            draws: 0,
        },
        provenance: "explicit authored state makes first tempered word zero".into(),
    };
    let mut cx = ProcessingContext::new(cfg).unwrap();
    let source = authored(json!([
        {"filename":"data/test/zero-weight.model","visibleLayers":4294967297u64,"lightMask":-1,"shadowMask":3,
         "terrainBlendMode":257,"ghostShadows":true,"floorModel":{"unread":true}},
        entry("data/test/positive.model",1.0)
    ]));
    let reg = cx.load_definition(source, "literal-load".into()).unwrap();
    assert_eq!(
        reg.sources()[0].candidate(0).unwrap().1.to_bits(),
        0.0f32.to_bits()
    );
    let batch = cx
        .instantiate(reg.sources(), "literal-instantiation".into())
        .unwrap();
    let result = cx.process(&batch, "literal-process".into()).unwrap();
    let r = &result.requests()[0];
    assert_eq!(
        r.candidate_index(),
        0,
        "first zero-weight entry wins exact threshold0 inclusively"
    );
    assert_eq!(r.draw().word, 0);
    assert_eq!(
        r.properties(),
        &[
            1, 0, 0, 0, 255, 255, 255, 255, 3, 0, 0, 0, 0, 1, 255, 255, 1, 0, 0, 0
        ]
    );
}

#[test]
fn production_arithmetic_order_inclusive_and_last_fallback() {
    // Direct private common-helper control. Inconsistent total exercises the
    // literal last fallback; it is not admitted registry state or native proof.
    let c = [
        Candidate {
            weight: 0.0,
            properties: [0; 20],
        },
        Candidate {
            weight: 1.0,
            properties: [0; 20],
        },
    ];
    assert_eq!(weighted(&c, 1.0, 0).0, 0);
    assert_eq!(weighted(&c, 2.0, 0x7fffff).0, 1);
    let mut cx = ProcessingContext::new(config(0x1147, "f32-source-order")).unwrap();
    let a = cx
        .load_definition(
            authored(json!([
                entry("data/test/a.model", 16777216.),
                entry("data/test/b.model", 1.),
                entry("data/test/c.model", 1.)
            ])),
            "order-a".into(),
        )
        .unwrap();
    let b = cx
        .load_definition(
            authored(json!([
                entry("data/test/b.model", 1.),
                entry("data/test/c.model", 1.),
                entry("data/test/a.model", 16777216.)
            ])),
            "order-b".into(),
        )
        .unwrap();
    assert_eq!(
        a.sources()[0].total_weight().to_bits(),
        16777216.0f32.to_bits()
    );
    assert_eq!(
        b.sources()[0].total_weight().to_bits(),
        16777218.0f32.to_bits()
    );
}

#[test]
#[ignore = "needs D2R_VARIATION_INPUTS (private authenticated inputs manifest)"]
fn bounded_admission_and_journal_refusals() {
    let bad = [
        json!({}),
        json!([{"filename":"data/test/a.model","weight":-1.}]),
        json!([{"filename":"data/test/a.model","weight":1e39}]),
        json!([{"filename":"data/test/a.model","weight":1.,"visibleLayers":"1"}]),
        json!([{"filename":"data/test/a.model","weight":1.,"ghostShadows":0}]),
        json!([{"filename":"data/../escape.model","weight":1.}]),
        json!([{"weight":1.}]),
    ];
    let mut cx = ProcessingContext::new(config(0x1147, "bounded-refusals")).unwrap();
    let probe = cx.metadata_probe();
    let before = probe.charged_bytes();
    let state = cx.state();
    for (i, v) in bad.into_iter().enumerate() {
        assert!(cx.load_definition(authored(v), format!("bad-{i}")).is_err());
        assert_eq!(probe.charged_bytes(), before);
        assert_eq!(cx.source_count(), 0);
        assert_eq!(cx.history().len(), 0);
        assert_eq!(cx.state(), state);
    }
    let duplicate=AssetBytes::new("data/test/duplicate.json",serde_json::to_vec(&json!({"entities":[{"components":[
        {"type":"ModelVariationDefinitionComponent","variations":[]},{"type":"ModelVariationDefinitionComponent","variations":[]}
    ]}]})).unwrap());
    assert!(matches!(
        cx.load_definition(duplicate, "duplicate-live".into()),
        Err(VariationError::Invalid(
            "duplicate live variation registration"
        ))
    ));
    drop(cx);
    assert_eq!(probe.charged_bytes(), 0);
    let mut cfg = config(1, "journal-bound");
    cfg.limits.events = 2;
    let mut cx = ProcessingContext::new(cfg).unwrap();
    let reg = cx.load_definition(small(), "load".into()).unwrap();
    let batch = cx.instantiate(reg.sources(), "instantiate".into()).unwrap();
    let state = cx.state();
    assert!(matches!(
        cx.process(&batch, "overflow".into()),
        Err(VariationError::Limit("event journal"))
    ));
    assert_eq!(cx.state(), state);
    let (asset, _) = inputs();
    let mut cfg = config(1, "source-bound");
    cfg.limits.sources = 9;
    let mut cx = ProcessingContext::new(cfg).unwrap();
    assert!(matches!(
        cx.load_definition(asset, "actual-too-many".into()),
        Err(VariationError::Limit("source registry"))
    ));
    assert_eq!(cx.source_count(), 0);
}

#[test]
#[ignore = "needs D2R_VARIATION_INPUTS (private authenticated inputs manifest)"]
fn actual_definition_budget_and_partial_process_refusal_preserve_owners() {
    let (asset, _) = inputs();
    let mut cfg = config(0x1147, "actual-definition-budget");
    cfg.limits.metadata_bytes = 2 * 1024 * 1024;
    let mut small_cx = ProcessingContext::new(cfg).unwrap();
    let small_probe = small_cx.metadata_probe();
    let before = small_probe.charged_bytes();
    assert!(matches!(
        small_cx.load_definition(asset.clone(), "under-budget".into()),
        Err(VariationError::Limit("metadata custody"))
    ));
    assert_eq!(small_probe.charged_bytes(), before);
    drop(small_cx);
    assert_eq!(small_probe.charged_bytes(), 0);
    let mut cx = ProcessingContext::new(config(0x1147, "actual-partial-plan")).unwrap();
    let probe = cx.metadata_probe();
    let reg = cx.load_definition(asset, "actual-load".into()).unwrap();
    let batch = cx
        .instantiate(reg.sources(), "actual-instantiation".into())
        .unwrap();
    let first = cx.process(&batch, "actual-first".into()).unwrap();
    let before = cx.state();
    let events = cx.history().len();
    let retained = first.requests()[0].clone();
    let label = "actual-partial-budget".to_owned();
    let n = 10;
    // Real domain reservation allows the actual planner's vectors/event and
    // fewer than two selected records; refusal occurs after partial handovers.
    let plan = size_of::<ContextEvent>()
        + 2 * size_of::<usize>()
        + label.capacity()
        + n * (size_of::<Arc<SelectedModelRequest>>()
            + size_of::<Visit>()
            + size_of::<Option<Arc<SelectedModelRequest>>>());
    let request = size_of::<SelectedModelRequest>() + 2 * size_of::<usize>();
    let held = cx
        .budget
        .reserve(cx.budget.limit - probe.charged_bytes() - (plan + 2 * request - 1))
        .unwrap();
    assert!(matches!(
        cx.process(&batch, label),
        Err(VariationError::Limit("metadata custody"))
    ));
    assert_eq!(cx.state(), before);
    assert_eq!(cx.history().len(), events);
    assert!(Arc::ptr_eq(
        &cx.output(retained.destination()).unwrap().unwrap(),
        &retained
    ));
    drop(held);
    drop(first);
    drop(retained);
    drop(batch);
    drop(reg);
    drop(cx);
    assert_eq!(probe.charged_bytes(), 0);
}
