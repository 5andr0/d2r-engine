use super::{decode, voice::*};
use std::sync::Arc;
fn setup() -> (Mixer, Guard, Binding, Position) {
    (
        Mixer::new(44100, 2, 1.0, "explicit host fixture").unwrap(),
        Guard {
            authority: Arc::new(Authority::default()),
            generation: 1,
        },
        Binding {
            session: "session".into(),
            emitter: "source-entity/component".into(),
            actor: "actor".into(),
            member_generation: 1,
            actor_generation: 1,
            tick: 0,
            publication: 1,
        },
        Position {
            frame: "explicit-test".into(),
            relative: [0.0; 3],
            listener: [0.0; 3],
            matrix: [1.0, 0.0, 0.0, 1.0],
        },
    )
}
#[test]
fn pending_load_does_not_start() {
    let (m, _, _, _) = setup();
    let _p = decode::Pcm::fixture(vec![1.0, 2.0]);
    assert_eq!(m.active_count(), 0);
}
#[test]
fn natural_exactly_once() {
    let (mut m, g, b, p) = setup();
    let pcm = decode::Pcm::fixture(vec![0.125, -0.5, 0.25, -0.25]);
    let id = m
        .start(pcm, 100, 0.5, b.clone(), g.clone(), p.clone())
        .unwrap();
    let mut out = [0.0; 4];
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.0625, -0.25, 0.125, -0.125]);
    assert_eq!(m.poll().unwrap().kind, Kind::Started);
    let e = m.poll().unwrap();
    assert_eq!(e.kind, Kind::Ended(Reason::Natural));
    assert_eq!(e.cursor, 2);
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.0; 4]);
    assert!(m.poll().is_none());
    assert_eq!(m.update_position(id, b, g, p), ResultCode::IgnoredRetired);
}
#[test]
fn cancel_before_start() {
    let (mut m, g, b, p) = setup();
    let id = m
        .start(decode::Pcm::fixture(vec![1.0, 1.0]), 100, 1.0, b, g, p)
        .unwrap();
    assert_eq!(m.stop(id), ResultCode::Accepted);
    let mut out = [0.0; 2];
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.0; 2]);
    assert_eq!(m.poll().unwrap().kind, Kind::Ended(Reason::Cancelled));
    assert!(m.poll().is_none());
    assert_eq!(m.stop(id), ResultCode::IgnoredRetired);
}
#[test]
fn stale_pending_never_starts() {
    let (mut m, g, b, p) = setup();
    m.start(
        decode::Pcm::fixture(vec![1.0, 1.0]),
        100,
        1.0,
        b,
        g.clone(),
        p,
    )
    .unwrap();
    g.authority.revoke();
    m.render_offline(&mut [0.0; 2]).unwrap();
    assert_eq!(m.poll().unwrap().kind, Kind::Ended(Reason::Revoked));
    assert!(m.poll().is_none());
}
#[test]
fn position_update_continues_cursor() {
    let (mut m, g, mut b, mut p) = setup();
    let pcm = decode::Pcm::fixture(vec![0.1, 0.2, 0.3, 0.4]);
    let id = m
        .start(pcm, 100, 1.0, b.clone(), g.clone(), p.clone())
        .unwrap();
    let mut out = [0.0; 2];
    m.render_offline(&mut out).unwrap();
    assert_eq!(m.poll().unwrap().kind, Kind::Started);
    assert!(g.authority.advance(1));
    let new_guard = Guard {
        authority: g.authority.clone(),
        generation: 2,
    };
    b.tick = 1;
    p.relative = [1.0, 2.0, 3.0];
    p.matrix = [0.0, 1.0, 1.0, 0.0];
    assert_eq!(m.update_position(id, b, new_guard, p), ResultCode::Accepted);
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.4, 0.3]);
    assert_eq!(m.poll().unwrap().cursor, 2);
    assert!(m.poll().is_none());
}
#[test]
fn reject_wrong_session_generation_tick_frame() {
    let (mut m, g, b, p) = setup();
    let id = m
        .start(
            decode::Pcm::fixture(vec![1.0; 8]),
            100,
            1.0,
            b.clone(),
            g.clone(),
            p.clone(),
        )
        .unwrap();
    let mut bad = b.clone();
    bad.session = "other".into();
    assert_eq!(
        m.update_position(id, bad, g.clone(), p.clone()),
        ResultCode::Stale
    );
    let mut bad = b.clone();
    bad.actor_generation = 2;
    assert_eq!(
        m.update_position(id, bad, g.clone(), p.clone()),
        ResultCode::Stale
    );
    let mut badp = p.clone();
    badp.frame = "other".into();
    assert_eq!(
        m.update_position(id, b.clone(), g.clone(), badp),
        ResultCode::Stale
    );
    let mut next = b.clone();
    next.tick = 2;
    assert_eq!(
        m.update_position(id, next, g.clone(), p.clone()),
        ResultCode::Accepted
    );
    assert_eq!(m.update_position(id, b, g, p), ResultCode::Stale);
}
#[test]
fn different_authority_not_accepted() {
    let (mut m, g, b, p) = setup();
    let id = m
        .start(
            decode::Pcm::fixture(vec![1.0; 2]),
            100,
            1.0,
            b.clone(),
            g,
            p.clone(),
        )
        .unwrap();
    assert_eq!(
        m.update_position(
            id,
            b,
            Guard {
                authority: Arc::new(Authority::default()),
                generation: 1
            },
            p
        ),
        ResultCode::Stale
    );
}
#[test]
fn missing_binding_and_pitch_fail() {
    let (mut m, g, mut b, p) = setup();
    let pcm = decode::Pcm::fixture(vec![1.0; 2]);
    assert_eq!(
        m.start(pcm.clone(), 102, 1.0, b.clone(), g.clone(), p.clone()),
        Err(ResultCode::UnsupportedRate)
    );
    b.emitter.clear();
    assert_eq!(m.start(pcm, 100, 1.0, b, g, p), Err(ResultCode::Invalid));
    assert_eq!(m.active_count(), 0);
}
#[test]
fn close_revokes_and_retains_pcm_until_terminal() {
    let (mut m, g, b, p) = setup();
    let pcm = decode::Pcm::fixture(vec![1.0; 2]);
    let weak = Arc::downgrade(&pcm);
    let id = m
        .start(pcm, 100, 1.0, b.clone(), g.clone(), p.clone())
        .unwrap();
    m.close();
    assert_eq!(m.update_position(id, b, g, p), ResultCode::Closed);
    let terminal = m.poll().unwrap();
    assert!(weak.upgrade().is_some());
    assert_eq!(terminal.kind, Kind::Ended(Reason::OwnerClosed));
    drop(terminal);
    assert!(weak.upgrade().is_none());
    m.close();
    assert!(m.poll().is_none());
}
#[test]
fn unknown_other_incarnation_not_retired() {
    let (mut a, g, b, p) = setup();
    let (mut z, _, _, _) = setup();
    let id = a
        .start(decode::Pcm::fixture(vec![1.0; 2]), 100, 1.0, b, g, p)
        .unwrap();
    assert_eq!(z.stop(id), ResultCode::UnknownVoice);
}
#[test]
fn unrelated_voice_continues() {
    let (mut m, g, b, p) = setup();
    let a = m
        .start(
            decode::Pcm::fixture(vec![0.1; 2]),
            100,
            1.0,
            b.clone(),
            g.clone(),
            p.clone(),
        )
        .unwrap();
    let z = m
        .start(decode::Pcm::fixture(vec![0.2; 4]), 100, 1.0, b, g, p)
        .unwrap();
    let mut out = [0.0; 2];
    m.render_offline(&mut out).unwrap();
    assert_eq!(m.stop(a), ResultCode::IgnoredRetired);
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.2; 2]);
    let events: Vec<_> = std::iter::from_fn(|| m.poll()).collect();
    assert_eq!(
        events
            .iter()
            .filter(|e| e.voice == a && e.kind == Kind::Ended(Reason::Natural))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e.voice == z && e.kind == Kind::Ended(Reason::Natural))
            .count(),
        1
    );
}
#[test]
fn malformed_decoders_fail() {
    let data = b"not source".to_vec();
    assert!(decode::decode(data.clone(), &decode::hash(&data)).is_err());
    assert!(matches!(
        decode::decode(data, &"0".repeat(64)),
        Err(super::Error::Hash)
    ));
}
#[test]
fn host_controls_mandatory() {
    assert!(Mixer::new(44100, 1, f32::NAN, "host").is_err());
    assert!(Mixer::new(44100, 1, 1.0, "").is_err());
}

#[test]
fn channel_matrix_uses_native_gain_then_channel_order() {
    let (mut m, g, b, mut p) = setup();
    p.matrix = [0.5, 0.25, -0.25, 0.75];
    m.start(
        decode::Pcm::fixture(vec![0.125, -0.5, 0.25, -0.25]),
        100,
        0.5,
        b,
        g,
        p,
    )
    .unwrap();
    let mut out = [0.0; 4];
    m.render_offline(&mut out).unwrap();
    assert_eq!(out, [0.09375, -0.171875, 0.09375, -0.0625]);
}

#[test]
fn unconsumed_terminal_keeps_capacity_and_pcm_owner() {
    let (mut m, g, b, p) = setup();
    let pcm = decode::Pcm::fixture(vec![0.25; 2]);
    m.start(pcm.clone(), 100, 1.0, b.clone(), g.clone(), p.clone())
        .unwrap();
    m.start(pcm.clone(), 100, 1.0, b.clone(), g.clone(), p.clone())
        .unwrap();
    m.render_offline(&mut [0.0; 2]).unwrap();
    assert_eq!(
        m.start(pcm.clone(), 100, 1.0, b.clone(), g.clone(), p.clone()),
        Err(ResultCode::Capacity)
    );
    assert_eq!(m.poll().unwrap().kind, Kind::Started);
    assert_eq!(m.poll().unwrap().kind, Kind::Ended(Reason::Natural));
    assert!(m.start(pcm, 100, 1.0, b, g, p).is_ok());
}
