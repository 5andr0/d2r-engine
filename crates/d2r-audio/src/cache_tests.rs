use super::*;
use std::{sync::{Barrier, mpsc}, thread, time::{Duration, Instant}};

// Small authored PCM WAVE fixture, not bundled original game data.
fn wave(frames: usize) -> Vec<u8> {
    let bytes = (frames * 4) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF"); out.extend_from_slice(&(36 + bytes).to_le_bytes()); out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); out.extend_from_slice(&1u16.to_le_bytes()); out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&44100u32.to_le_bytes()); out.extend_from_slice(&176400u32.to_le_bytes()); out.extend_from_slice(&4u16.to_le_bytes()); out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data"); out.extend_from_slice(&bytes.to_le_bytes());
    for i in 0..frames { out.extend_from_slice(&((i as i16 + 1) * 1024).to_le_bytes()); out.extend_from_slice(&(-((i as i16 + 1) * 512)).to_le_bytes()); }
    out
}
fn identity(bytes: &[u8]) -> SourceIdentity {
    SourceIdentity::new("authored-cpu-fixture", "data/test/cache.wav", &decode::hash(bytes), DecodeProfile::OriginalFloat32V1).unwrap()
}
fn limits() -> Limits { Limits { source_entries: 8, decoded_entries: 8, prepared_entries: 8, waiters_per_key: 256, encoded_bytes_per_source: 1024 * 1024 } }
fn exact() -> Preparation { Preparation::new(100, PitchPolicy::ExactRateOnly).unwrap() }
fn joined(cache: &AudioCache) -> u64 { let m = cache.metrics(); m.source.joined_flights + m.decoded.joined_flights + m.prepared.joined_flights }
fn await_joined(cache: &AudioCache, expected: u64) {
    let end = Instant::now() + Duration::from_secs(15);
    while joined(cache) < expected { assert!(Instant::now() < end, "bounded concurrent fixture stalled"); thread::yield_now(); }
}

#[test]
fn hundred_concurrent_requests_read_decode_and_prepare_once() {
    let bytes = Arc::new(wave(8)); let key = identity(&bytes); let cache = Arc::new(AudioCache::new(limits()).unwrap());
    let start = Arc::new(Barrier::new(101)); let release = Arc::new(Barrier::new(2)); let (entered_tx, entered_rx) = mpsc::channel();
    let mut threads = Vec::new();
    for _ in 0..100 {
        let (cache, bytes, key, start, release, entered) = (cache.clone(), bytes.clone(), key.clone(), start.clone(), release.clone(), entered_tx.clone());
        threads.push(thread::spawn(move || { start.wait(); cache.acquire_clip(&key, exact(), |_| { entered.send(()).unwrap(); release.wait(); Ok(bytes.as_ref().clone()) }).unwrap() }));
    }
    start.wait(); entered_rx.recv_timeout(Duration::from_secs(15)).unwrap(); await_joined(&cache, 99); release.wait();
    let clips: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(clips.iter().all(|c| Arc::ptr_eq(c, &clips[0]) && Arc::ptr_eq(c.source(), clips[0].source())));
    assert_eq!(clips[0].samples().as_ptr(), clips[0].source().samples().as_ptr());
    let m = cache.metrics(); assert_eq!((m.source_reads, m.decode_calls, m.prepare_calls), (1, 1, 1)); assert_eq!(m.prepared.joined_flights, 99);
    assert!(entered_rx.try_recv().is_err());
    let clip_weak = Arc::downgrade(&clips[0]); let pcm_weak = Arc::downgrade(clips[0].source()); drop(clips);
    assert!(clip_weak.upgrade().is_none() && pcm_weak.upgrade().is_none()); cache.prune();
    let m = cache.metrics(); assert_eq!((m.source.entries, m.decoded.entries, m.prepared.entries), (0, 0, 0));
}

#[test]
fn concurrent_distinct_variants_share_original_but_not_prepared_samples() {
    let bytes = Arc::new(wave(8)); let key = identity(&bytes); let cache = Arc::new(AudioCache::new(limits()).unwrap());
    let start = Arc::new(Barrier::new(101)); let release = Arc::new(Barrier::new(2)); let (entered_tx, entered_rx) = mpsc::channel(); let mut threads = Vec::new();
    for i in 0..100 {
        let (cache, bytes, key, start, release, entered) = (cache.clone(), bytes.clone(), key.clone(), start.clone(), release.clone(), entered_tx.clone());
        let preparation = Preparation::new(if i % 2 == 0 { 50 } else { 200 }, PitchPolicy::RetainedHostLinear).unwrap();
        threads.push(thread::spawn(move || { start.wait(); cache.acquire_clip(&key, preparation, |_| { entered.send(()).unwrap(); release.wait(); Ok(bytes.as_ref().clone()) }).unwrap() }));
    }
    start.wait(); entered_rx.recv_timeout(Duration::from_secs(15)).unwrap(); await_joined(&cache, 99); release.wait();
    let clips: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    for (i, c) in clips.iter().enumerate() { assert!(Arc::ptr_eq(c, &clips[i % 2])); assert!(Arc::ptr_eq(c.source(), clips[0].source())); }
    assert!(!Arc::ptr_eq(&clips[0], &clips[1])); assert_ne!(clips[0].samples().as_ptr(), clips[1].samples().as_ptr());
    assert_eq!(clips[0].frames(), 16); assert_eq!(clips[1].frames(), 4);
    // Compare against the unchanged preparation implementation, not a new resampler.
    for c in &clips[..2] { let oracle = Clip::prepare(c.source().clone(), c.pitch_percent(), c.policy()).unwrap(); assert_eq!(c.samples(), oracle.samples()); }
    let m = cache.metrics(); assert_eq!((m.source_reads, m.decode_calls, m.prepare_calls), (1, 1, 2)); assert!(entered_rx.try_recv().is_err());
}

#[test]
fn same_pitch_different_explicit_policy_remains_a_distinct_variant() {
    let bytes = wave(8); let key = identity(&bytes); let cache = AudioCache::new(limits()).unwrap();
    let exact_clip = cache.acquire_clip(&key, exact(), |_| Ok(bytes.clone())).unwrap();
    let policy = Preparation::new(100, PitchPolicy::RetainedHostLinear).unwrap();
    let linear = cache.acquire_clip(&key, policy, |_| panic!("cached PCM must avoid source reread")).unwrap();
    let same = cache.acquire_clip(&key, policy, |_| panic!("cached variant must avoid preparation")).unwrap();
    assert!(Arc::ptr_eq(&same, &linear)); assert!(!Arc::ptr_eq(&linear, &exact_clip)); assert!(Arc::ptr_eq(linear.source(), exact_clip.source()));
    assert_eq!(linear.samples(), exact_clip.samples()); assert_ne!(linear.samples().as_ptr(), exact_clip.samples().as_ptr());
    let m = cache.metrics(); assert_eq!((m.source_reads, m.decode_calls, m.prepare_calls), (1, 1, 2));
}

#[test]
fn failure_is_shared_by_waiters_then_retry_is_not_poisoned() {
    let bytes = Arc::new(wave(8)); let key = identity(&bytes); let cache = Arc::new(AudioCache::new(limits()).unwrap());
    let start = Arc::new(Barrier::new(17)); let release = Arc::new(Barrier::new(2)); let (tx, rx) = mpsc::channel(); let mut threads = Vec::new();
    for _ in 0..16 {
        let (cache, key, start, release, tx) = (cache.clone(), key.clone(), start.clone(), release.clone(), tx.clone());
        threads.push(thread::spawn(move || { start.wait(); cache.acquire_clip(&key, exact(), |_| { tx.send(()).unwrap(); release.wait(); Ok(vec![1, 2, 3]) }).unwrap_err() }));
    }
    start.wait(); rx.recv_timeout(Duration::from_secs(15)).unwrap(); await_joined(&cache, 15); release.wait();
    let errors: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let CacheError::Source(first) = &errors[0] else { panic!("hash error expected") };
    assert!(matches!(first.as_ref(), Error::Hash));
    for error in &errors { let CacheError::Source(cause) = error else { panic!("same source failure expected") }; assert!(Arc::ptr_eq(cause, first)); }
    let failed = cache.metrics(); assert_eq!((failed.source_reads, failed.decode_calls, failed.prepare_calls), (1, 0, 0)); assert_eq!((failed.source.entries, failed.decoded.entries, failed.prepared.entries), (0, 0, 0));
    let clip = cache.acquire_clip(&key, exact(), |_| Ok(bytes.as_ref().clone())).unwrap(); assert_eq!(clip.frames(), 8);
    let m = cache.metrics(); assert_eq!((m.source_reads, m.decode_calls, m.prepare_calls), (2, 1, 1));
}

#[test]
fn failed_decode_and_loader_panic_remove_flights() {
    let cache = AudioCache::new(limits()).unwrap(); let bad = vec![0x7f; 20]; let invalid = identity(&bad);
    for _ in 0..2 { assert!(cache.acquire_pcm(&invalid, |_| Ok(bad.clone())).is_err()); }
    assert_eq!(cache.metrics().decode_calls, 2); assert_eq!(cache.metrics().decoded.entries, 0);
    let bytes = wave(8); let key = identity(&bytes);
    assert!(matches!(cache.acquire_clip(&key, exact(), |_| panic!("intentional caught loader failure")), Err(CacheError::LoaderPanicked)));
    assert_eq!(cache.metrics().prepared.entries, 0);
    let good = cache.acquire_clip(&key, exact(), |_| Ok(bytes)).unwrap(); assert_eq!(good.frames(), 8);
}

#[test]
fn recursive_same_thread_load_is_rejected_without_poisoning_outer_flight() {
    let bytes = wave(8); let key = identity(&bytes); let cache = AudioCache::new(limits()).unwrap();
    let pcm = cache.acquire_pcm(&key, |_| {
        assert!(matches!(cache.acquire_pcm(&key, |_| panic!("recursive reader must never run")), Err(CacheError::RecursiveLoad)));
        Ok(bytes)
    }).unwrap();
    assert_eq!(pcm.frames(), 8); assert_eq!(cache.metrics().decode_calls, 1);
}

#[test]
fn registered_delivery_survives_leader_and_early_waiter_drops() {
    let table = Arc::new(Table::<u32, Vec<u8>>::new(1, 128, "delivery-test")); let start = Arc::new(Barrier::new(101)); let release = Arc::new(Barrier::new(2)); let (tx, rx) = mpsc::channel(); let loads = Arc::new(AtomicU64::new(0)); let mut threads = Vec::new();
    for _ in 0..100 {
        let (table, start, release, tx, loads) = (table.clone(), start.clone(), release.clone(), tx.clone(), loads.clone());
        threads.push(thread::spawn(move || { start.wait(); let value = table.acquire(1, || { loads.fetch_add(1, Ordering::Relaxed); tx.send(()).unwrap(); release.wait(); Ok(Arc::new(vec![7; 128])) }).unwrap(); let pointer = Arc::as_ptr(&value) as usize; assert_eq!(value.len(), 128); drop(value); pointer }));
    }
    start.wait(); rx.recv_timeout(Duration::from_secs(15)).unwrap(); let end = Instant::now() + Duration::from_secs(15);
    while table.metrics().joined_flights < 99 { assert!(Instant::now() < end); thread::yield_now(); } release.wait();
    let pointers: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect(); assert!(pointers.iter().all(|p| *p == pointers[0])); assert_eq!(loads.load(Ordering::Relaxed), 1);
    table.prune(); assert_eq!(table.metrics().entries, 0);
}

#[test]
fn live_capacity_is_not_evicted_and_expired_metadata_is_reclaimable() {
    let cache = AudioCache::new(Limits { source_entries: 1, decoded_entries: 1, prepared_entries: 1, ..limits() }).unwrap();
    let a = wave(8); let key_a = identity(&a); let b = wave(4); let key_b = identity(&b);
    let clip = cache.acquire_clip(&key_a, exact(), |_| Ok(a.clone())).unwrap();
    assert!(matches!(cache.acquire_clip(&key_b, exact(), |_| panic!("capacity must reject before I/O")), Err(CacheError::Capacity("prepared"))));
    let same = cache.acquire_clip(&key_a, exact(), |_| panic!("live sample must remain interned")).unwrap(); assert!(Arc::ptr_eq(&clip, &same));
    let weak = Arc::downgrade(clip.source()); drop(clip); assert!(weak.upgrade().is_some()); drop(same); assert!(weak.upgrade().is_none());
    let next = cache.acquire_clip(&key_b, exact(), |_| Ok(b)).unwrap(); assert_eq!(next.frames(), 4); assert_eq!(cache.metrics().source_reads, 2);
}

#[test]
fn exact_identity_and_bounds_never_alias_changed_source_or_invent_policy() {
    let bytes = wave(8); let key = identity(&bytes); let cache = AudioCache::new(limits()).unwrap();
    let source = cache.acquire_source(&key, |_| Ok(bytes.clone())).unwrap(); let same = cache.acquire_source(&key, |_| panic!("same verified source must be shared")).unwrap(); assert!(Arc::ptr_eq(&source, &same));
    let other = SourceIdentity::new("another-exact-namespace", key.original_path(), key.sha256(), key.profile()).unwrap();
    let distinct = cache.acquire_source(&other, |_| Ok(bytes.clone())).unwrap(); assert!(!Arc::ptr_eq(&source, &distinct)); assert_eq!(source.bytes(), distinct.bytes());
    let pcm = cache.acquire_pcm(&key, |_| panic!("encoded source already held")).unwrap();
    let changed_bytes = wave(4); let changed_key = identity(&changed_bytes);
    let changed_pcm = cache.acquire_pcm(&changed_key, |_| Ok(changed_bytes)).unwrap();
    assert!(!Arc::ptr_eq(&pcm, &changed_pcm)); assert_eq!((pcm.frames(), changed_pcm.frames()), (8, 4));
    assert!(SourceIdentity::new("", "x", key.sha256(), key.profile()).is_err()); assert!(SourceIdentity::new("x", "x", "bogus", key.profile()).is_err());
    assert!(Preparation::new(99, PitchPolicy::ExactRateOnly).is_err()); assert!(Preparation::new(0, PitchPolicy::RetainedHostLinear).is_err());
    let small = AudioCache::new(Limits { encoded_bytes_per_source: 4, ..limits() }).unwrap(); assert!(matches!(small.acquire_source(&key, |_| Ok(bytes)), Err(CacheError::EncodedSize))); assert_eq!(small.metrics().source.entries, 0);
}

#[test]
fn shared_clip_keeps_independent_voice_cursor_and_spatial_state() {
    use crate::voice::*;
    let bytes = wave(8); let key = identity(&bytes); let cache = AudioCache::new(limits()).unwrap(); let clip = cache.acquire_clip(&key, exact(), |_| Ok(bytes)).unwrap();
    let mut mixer = Mixer::new(44100, 2, 1.0, "explicit cache CPU fixture").unwrap();
    let guard = Guard { authority: Arc::new(Authority::default()), generation: 1 };
    let binding = Binding { session: "cache-test".into(), emitter: "a".into(), actor: "fixture".into(), member_generation: 1, actor_generation: 1, tick: 1, publication: 1 };
    let position = Position { frame: "explicit-fixture".into(), relative: [0.0;3], listener: [0.0;3], matrix: [1.0,0.0,0.0,1.0] };
    let a = mixer.start_prepared(clip.clone(), 1.0, binding.clone(), guard.clone(), position.clone()).unwrap();
    mixer.render_offline(&mut [0.0;4]).unwrap(); assert_eq!(mixer.poll().unwrap().kind, Kind::Started);
    let b = mixer.start_prepared(clip.clone(), 1.0, Binding { emitter: "b".into(), ..binding }, guard, Position { matrix: [0.0,1.0,1.0,0.0], ..position }).unwrap();
    let mut out = [0.0;2]; mixer.render_offline(&mut out).unwrap(); assert_eq!(mixer.poll().unwrap().kind, Kind::Started);
    assert_eq!(out, [clip.samples()[4]+clip.samples()[1], clip.samples()[5]+clip.samples()[0]]);
    mixer.stop(a); mixer.stop(b); mixer.render_offline(&mut [0.0;2]).unwrap(); let first=mixer.poll().unwrap(); let second=mixer.poll().unwrap();
    assert_eq!((first.voice,first.cursor),(a,3)); assert_eq!((second.voice,second.cursor),(b,1));
    assert_eq!((cache.metrics().source_reads,cache.metrics().decode_calls,cache.metrics().prepare_calls),(1,1,1));
}

#[test]
#[ignore = "requires explicit original source/hash/metadata and fresh receipt path; CPU only"]
fn original_source_hundred_requests_share_one_full_decode() {
    use sha2::{Digest, Sha256};
    let required = |key: &str| std::env::var(key).expect("explicit original cache test environment required");
    let path = Arc::new(std::path::PathBuf::from(required("D2R_CACHE_SOURCE_FILE")));
    let output = std::path::PathBuf::from(required("D2R_CACHE_RECEIPT")); assert!(!output.exists());
    let key = SourceIdentity::new("explicit-original-cpu-test", &required("D2R_CACHE_SOURCE_NAME"), &required("D2R_CACHE_SOURCE_SHA256"), DecodeProfile::OriginalFloat32V1).unwrap();
    let expected_frames: usize = required("D2R_CACHE_EXPECTED_FRAMES").parse().unwrap();
    let expected_rate: u32 = required("D2R_CACHE_EXPECTED_RATE").parse().unwrap();
    let expected_channels: usize = required("D2R_CACHE_EXPECTED_CHANNELS").parse().unwrap();
    let cache = Arc::new(AudioCache::new(Limits { encoded_bytes_per_source: 64*1024*1024, ..limits() }).unwrap());
    let start = Arc::new(Barrier::new(101)); let release = Arc::new(Barrier::new(2)); let (tx, rx) = mpsc::channel(); let mut threads = Vec::new();
    for _ in 0..100 {
        let (cache, path, key, start, release, tx) = (cache.clone(), path.clone(), key.clone(), start.clone(), release.clone(), tx.clone());
        threads.push(thread::spawn(move || { start.wait(); cache.acquire_clip(&key, exact(), |_| { tx.send(()).unwrap(); release.wait(); std::fs::read(path.as_ref()).map_err(|e| Error::Codec(e.to_string())) }).unwrap() }));
    }
    start.wait(); rx.recv_timeout(Duration::from_secs(15)).unwrap(); await_joined(&cache, 99); release.wait();
    let clips: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(clips.iter().all(|c| Arc::ptr_eq(c, &clips[0]) && Arc::ptr_eq(c.source(), clips[0].source())));
    let c = &clips[0]; assert_eq!((c.frames(),c.rate(),c.channels()),(expected_frames,expected_rate,expected_channels));
    assert_eq!(c.samples().as_ptr(), c.source().samples().as_ptr());
    let mut hash=Sha256::new(); for x in c.samples(){hash.update(x.to_le_bytes());} let pcm_sha256=format!("{:x}",hash.finalize());
    let metrics=cache.metrics();assert_eq!((metrics.source_reads,metrics.decode_calls,metrics.prepare_calls),(1,1,1));assert_eq!(metrics.prepared.joined_flights,99);
    let weak=Arc::downgrade(c.source());drop(clips);assert!(weak.upgrade().is_none());cache.prune();
    let receipt=serde_json::json!({"status":"PASS_ORIGINAL_CACHE_CPU","concurrentRequests":100,"readCalls":metrics.source_reads,"decodeCalls":metrics.decode_calls,"prepareCalls":metrics.prepare_calls,"joinedPreparedFlight":metrics.prepared.joined_flights,"sameClipPointer":true,"samePcmPointer":true,"unityPreparedSamplesBorrowOriginal":true,"sourceSHA256":key.sha256(),"decodedFloat32SHA256":pcm_sha256,"frames":expected_frames,"channels":expected_channels,"rate":expected_rate,"pitch":100,"policy":"ExactRateOnly","finalPcmReleased":true,"deviceCalls":0,"SDKCalls":0,"scope":"shared original data, no source admission/event/world/DSP or playback claim"});
    use std::io::Write;let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(output).unwrap();file.write_all(serde_json::to_string_pretty(&receipt).unwrap().as_bytes()).unwrap();file.sync_all().unwrap();
}
