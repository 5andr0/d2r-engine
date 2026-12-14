use super::*;
use super::super::{Member, Request};
use crate::{decode::Pcm, prepare::{Clip, PitchPolicy}, voice::{Authority, Guard}};
use crate::steam::transport::{Command, CommandPort};
use std::{sync::{Barrier, mpsc}, thread, time::Duration};

fn frame() -> Frame { Frame { session:1, publication:1, tick:4, actor_generation:1, frame_hash:[7;32] } }
fn next() -> Frame { Frame { publication:2, tick:5, ..frame() } }
fn route() -> SourceRoute { SourceRoute::Points { directions:[[0.0,0.0,-1.0];2] } }
fn fixture(count: usize) -> (Frame, Vec<Option<Voice>>, Arc<Authority>) {
    let authority = Arc::new(Authority::default());
    let clip = Clip::prepare(Pcm::fixture(vec![0.25;4096]),100,PitchPolicy::ExactRateOnly).unwrap();
    let slots = (0..count).map(|i|Some(Voice {
        key:VoiceKey { incarnation:8, serial:i as u64+1 },
        request:Request { clip:clip.clone(), member:Member { id:i as u64+1,generation:1,
            guard:Guard { authority:authority.clone(), generation:1 } }, frame:frame(),
            source_gain:0.125, gain_provenance:"authored control fixture".into(), spatial_gain:0.5,
            spatial_provenance:"authored control fixture".into(), priority:0, route:route() },
        cursor:i, started_pending:false, started:true, started_at:128,
        terminal:None, retire_at:None, precise:[None;2],physical:true,
    })).collect();
    (frame(),slots,authority)
}
fn updates(slots:&[Option<Voice>]) -> Vec<FrameUpdate> {
    slots.iter().flatten().map(|v|FrameUpdate { voice:v.key, action:FrameAction::Refresh {
        route:SourceRoute::Points { directions:[[1.0,0.0,0.0];2] },priority:11 } }).collect()
}
fn snapshot(slots:&[Option<Voice>]) -> Vec<String> {
    slots.iter().flatten().map(|v|format!("{:?}/{:?}/{}/{}/{:?}/{:?}/{:?}/{}/{}/{}/{:?}",
        v.key,v.request.frame,v.cursor,v.request.priority,v.request.route,v.terminal,v.retire_at,
        Arc::as_ptr(&v.request.clip) as usize,v.started,v.started_pending,v.precise)).collect()
}

#[test]
fn one_command_refreshes_256_actual_voice_controls_at_old_batch_boundary() {
    let (mut current,mut slots,_a)=fixture(256);
    let pointers:Vec<_>=slots.iter().flatten().map(|v|Arc::as_ptr(&v.request.clip)).collect();
    let port=CommandPort::new();
    for ticket in 0..255 { assert!(port.submit(Command::Run {ticket}).is_ok()); }
    let batch=FrameBatch::new(current,next(),updates(&slots)).unwrap();
    assert!(port.submit(Command::PublishFrame { ticket:255,batch }).is_ok());
    assert!(port.submit(Command::Run {ticket:256}).is_ok());
    // Exact production command boundary: one payload, not Publish +256 positions.
    for index in 0..256 {
        match port.take_for_test().unwrap() {
            Command::Run {..} => assert!(index<255),
            Command::PublishFrame {batch,..} => { assert_eq!(index,255);apply(&mut current,false,&mut slots,&batch).unwrap(); },
            _ => panic!("unexpected command"),
        }
    }
    assert_eq!(current,next());
    for (i,v) in slots.iter().flatten().enumerate() {
        assert_eq!(v.request.frame,current);assert_eq!(v.cursor,i);assert_eq!(v.request.priority,11);
        assert_eq!(v.terminal,None);assert!(v.started);assert!(!v.started_pending);
        assert_eq!(Arc::as_ptr(&v.request.clip),pointers[i]);
    }
    assert!(matches!(port.take_for_test(),Some(Command::Run {ticket:256})));
    assert!(port.take_for_test().is_none());
}

#[test]
fn incomplete_or_late_invalid_route_rolls_back_entire_transaction() {
    let (mut current,mut slots,_a)=fixture(256);let before=snapshot(&slots);
    let mut u=updates(&slots);u.pop();
    assert!(apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).is_err());
    assert_eq!(current,frame());assert_eq!(snapshot(&slots),before);
    let mut u=updates(&slots);u[255].action=FrameAction::Refresh {route:SourceRoute::Points {directions:[[f32::NAN,0.0,1.0];2]},priority:3};
    assert!(apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).is_err());
    assert_eq!(current,frame());assert_eq!(snapshot(&slots),before);
}

#[test]
fn duplicate_unknown_retired_and_overbound_keys_fail_without_partial_publish() {
    let (mut current,mut slots,_a)=fixture(2);let before=snapshot(&slots);let u=updates(&slots);
    assert!(FrameBatch::new(frame(),next(),vec![u[0],u[0]]).is_err());
    assert!(FrameBatch::new(frame(),next(),(0..257).map(|i|FrameUpdate {voice:VoiceKey {incarnation:8,serial:i+1},action:FrameAction::Revoke}).collect()).is_err());
    let mut unknown=u.clone();unknown[1].voice.incarnation=9;
    assert!(apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),unknown).unwrap()).is_err());
    assert_eq!(snapshot(&slots),before);assert_eq!(current,frame());
    slots[1]=None;let before=snapshot(&slots);
    assert!(apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).is_err());
    assert_eq!(snapshot(&slots),before);assert_eq!(current,frame());
}

#[test]
fn stale_duplicate_closed_and_out_of_order_frame_rejected_atomically() {
    let (mut current,mut slots,_a)=fixture(2);let batch=FrameBatch::new(frame(),next(),updates(&slots)).unwrap();
    let before=snapshot(&slots);assert!(apply(&mut current,true,&mut slots,&batch).is_err());assert_eq!(snapshot(&slots),before);
    apply(&mut current,false,&mut slots,&batch).unwrap();let after=snapshot(&slots);
    assert!(apply(&mut current,false,&mut slots,&batch).is_err());assert_eq!(snapshot(&slots),after);assert_eq!(current,next());
    assert!(FrameBatch::new(next(),frame(),Vec::new()).is_err());
    assert!(FrameBatch::new(frame(),Frame {tick:3,..next()},Vec::new()).is_err());
}

#[test]
fn changed_context_requires_explicit_revoke_and_never_transfers_authority() {
    for changed in [Frame {session:2,..next()},Frame {actor_generation:2,..next()},Frame {frame_hash:[9;32],..next()}] {
        let (mut current,mut slots,_a)=fixture(2);let before=snapshot(&slots);
        let rejected=FrameBatch::new(frame(),changed,updates(&slots)).unwrap();
        assert!(apply(&mut current,false,&mut slots,&rejected).is_err());
        assert_eq!(snapshot(&slots),before);assert_eq!(current,frame());
        let u=slots.iter().flatten().map(|v|FrameUpdate {voice:v.key,action:FrameAction::Revoke}).collect();
        apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),changed,u).unwrap()).unwrap();
        assert_eq!(current,changed);
        for (i,v) in slots.iter().flatten().enumerate() {assert_eq!(v.terminal,Some(NoticeKind::Revoked));assert_eq!(v.cursor,i);assert_eq!(v.request.frame,frame());}
    }
}

#[test]
fn source_revoke_or_generation_change_before_accept_rejects_refresh() {
    for advance in [false,true] {
        let (mut current,mut slots,a)=fixture(2);let batch=FrameBatch::new(frame(),next(),updates(&slots)).unwrap();
        if advance {assert!(a.advance(1));} else {a.revoke();}
        let before=snapshot(&slots);assert!(apply(&mut current,false,&mut slots,&batch).is_err());
        assert_eq!(current,frame());assert_eq!(snapshot(&slots),before);
        let u=slots.iter().flatten().map(|v|FrameUpdate {voice:v.key,action:FrameAction::Revoke}).collect();
        apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).unwrap();
        assert!(slots.iter().flatten().all(|v|v.terminal==Some(NoticeKind::Revoked)));
    }
}

#[test]
fn revoke_racing_accept_waits_for_complete_control_commit() {
    let (current,slots,a)=fixture(256);let batch=FrameBatch::new(frame(),next(),updates(&slots)).unwrap();
    let checked=Arc::new(Barrier::new(2));let permit=Arc::new(Barrier::new(2));
    let c=checked.clone();let p=permit.clone();
    let worker=thread::spawn(move|| {let mut current=current;let mut slots=slots;
        apply_checked(&mut current,false,&mut slots,&batch,||{c.wait();p.wait();}).unwrap();(current,slots)});
    checked.wait();let (attempt_tx,attempt_rx)=mpsc::channel();let (done_tx,done_rx)=mpsc::channel();let other=a.clone();
    let revoker=thread::spawn(move||{attempt_tx.send(()).unwrap();other.revoke();done_tx.send(()).unwrap();});
    attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();assert!(done_rx.try_recv().is_err());assert!(a.current(1));
    permit.wait();let (current,slots)=worker.join().unwrap();done_rx.recv_timeout(Duration::from_secs(5)).unwrap();revoker.join().unwrap();
    assert_eq!(current,next());assert!(slots.iter().flatten().all(|v|v.request.frame==next()));assert!(!a.current(1));
    // The later render's existing authority check rejects new reads; this control
    // transaction does not mint a BlockCommit or a permanent permission.
}

#[test]
fn terminal_race_preserves_natural_and_stop_and_does_not_revive() {
    let (mut current,mut slots,_a)=fixture(3);let u=updates(&slots);
    slots[1].as_mut().unwrap().terminal=Some(NoticeKind::Natural);slots[1].as_mut().unwrap().retire_at=Some(512);
    slots[2].as_mut().unwrap().terminal=Some(NoticeKind::Stopped);slots[2].as_mut().unwrap().retire_at=Some(640);
    let before=snapshot(&slots);apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).unwrap();
    let after=snapshot(&slots);assert_eq!(&after[1..],&before[1..]);assert_eq!(slots[0].as_ref().unwrap().request.frame,next());
}

#[test]
fn mixed_refresh_revoke_preserves_source_cursor_filter_and_pcm() {
    let (mut current,mut slots,_a)=fixture(2);slots[0].as_mut().unwrap().precise=[Some(3),Some(4)];
    let weak=Arc::downgrade(&slots[0].as_ref().unwrap().request.clip);let mut u=updates(&slots);u[1].action=FrameAction::Revoke;
    apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).unwrap();
    assert_eq!(slots[0].as_ref().unwrap().precise,[Some(3),Some(4)]);assert_eq!(slots[0].as_ref().unwrap().cursor,0);
    assert_eq!(slots[1].as_ref().unwrap().cursor,1);assert_eq!(slots[1].as_ref().unwrap().terminal,Some(NoticeKind::Revoked));
    assert!(weak.upgrade().is_some());drop(slots);assert!(weak.upgrade().is_none());
}

#[test]
fn legacy_worker_publish_rejects_active_but_allows_terminal_only_owner() {
    let (mut current,mut slots,_a)=fixture(1);let before=snapshot(&slots);
    assert!(publish_idle(&mut current,false,&slots,next()).is_err());assert_eq!(current,frame());assert_eq!(snapshot(&slots),before);
    slots[0].as_mut().unwrap().terminal=Some(NoticeKind::Natural);let before=snapshot(&slots);
    publish_idle(&mut current,false,&slots,next()).unwrap();assert_eq!(current,next());assert_eq!(snapshot(&slots),before);
}

#[test]
fn bed_labels_cannot_be_changed_by_frame_refresh() {
    use crate::steam::Channel::*;
    let (mut current,mut slots,_a)=fixture(1);let channels=[Some(FrontLeft),Some(FrontRight)];
    slots[0].as_mut().unwrap().request.route=SourceRoute::Bed {channels};let before=snapshot(&slots);
    let mut u=updates(&slots);u[0].action=FrameAction::Refresh {route:SourceRoute::Bed {channels:[Some(FrontRight),Some(FrontLeft)]},priority:1};
    assert!(apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).is_err());assert_eq!(snapshot(&slots),before);
    let mut u=updates(&slots);u[0].action=FrameAction::Refresh {route:SourceRoute::Bed {channels},priority:1};
    apply(&mut current,false,&mut slots,&FrameBatch::new(frame(),next(),u).unwrap()).unwrap();assert_eq!(slots[0].as_ref().unwrap().request.route,SourceRoute::Bed {channels});
}
