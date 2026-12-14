//! PeerOverheads lifecycle and projection (ingame-chat peer body stage donor, ported with worldscene-peer-body-integration).
use super::peer_overhead::PeerOverheads;
use crate::map_viewer::M4;

const I: M4 = [1.,0.,0.,0., 0.,1.,0.,0., 0.,0.,1.,0., 0.,0.,0.,1.];
const ROOT: [f32; 3] = [0.25, 0.5, 0.5];
const EXTENT: [u32; 2] = [800, 600];
const LOCAL: u32 = 17;

#[test]
fn body_success_uses_stage_view_and_output_extent() {
    let mut rows = PeerOverheads::default();
    rows.arm(10, LOCAL, EXTENT);
    let mut view = I;
    view[12] = -0.25;
    let mut projection = I;
    projection[0] = 2.;
    let camera = rows.begin_stage(&view, &projection).unwrap();
    rows.capture(&camera, (23, 3), None, true, ROOT, || 0.25);
    let body = rows.get(10, 23, 3).unwrap();
    assert_eq!(body.root_px, [400., 150.]);
    assert_eq!(body.bounds_px, [200., 75., 400., 150.]);
    assert!(rows.get(11, 23, 3).is_none());
    assert!(rows.get(10, 24, 3).is_none());
    assert!(rows.get(10, 23, 4).is_none());
}

#[test]
fn pose_without_body_or_failed_stage_cannot_borrow_a_peer_success() {
    let mut rows = PeerOverheads::default();
    rows.arm(8, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &I).unwrap();
    // Unit 1 has a pose but no donor. Unit 2 errored and never reaches capture.
    rows.capture(&camera, (1, 1), None, false, ROOT, || panic!("no bound body"));
    rows.capture(&camera, (3, 1), None, true, ROOT, || 0.25);
    assert!(rows.get(8, 1, 1).is_none());
    assert!(rows.get(8, 2, 1).is_none());
    assert!(rows.get(8, 3, 1).is_some());
}

#[test]
fn unload_reassignment_empty_stage_and_skipped_stage_retire_previous_receipts() {
    let mut rows = PeerOverheads::default();
    rows.arm(10, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &I).unwrap();
    rows.capture(&camera, (2, 1), None, true, ROOT, || 0.25);
    assert!(rows.get(10, 2, 1).is_some());
    rows.reset(); // sample, even with no units
    assert!(rows.get(10, 2, 1).is_none());
    rows.arm(11, LOCAL, EXTENT); // stage skipped
    assert!(rows.get(11, 2, 1).is_none());
    rows.arm(12, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &I).unwrap();
    rows.capture(&camera, (2, 2), None, true, ROOT, || 0.25);
    assert!(rows.get(12, 2, 1).is_none());
    assert!(rows.get(12, 2, 2).is_some());
    assert!(rows.begin_stage(&I, &I).is_none()); // second stage cannot inherit the arm
    assert!(rows.get(12, 2, 2).is_none());
    rows.arm(13, LOCAL, EXTENT);
    let _empty = rows.begin_stage(&I, &I).unwrap();
    assert!(rows.get(13, 2, 2).is_none());
    rows.arm(14, LOCAL, EXTENT);
    rows.reset(); // act/session change before stage
    assert!(rows.begin_stage(&I, &I).is_none());
}

#[test]
fn worn_local_corpse_and_missing_generation_do_not_supply_peer_bounds() {
    let mut rows = PeerOverheads::default();
    rows.arm(1, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &I).unwrap();
    for (id, generation, corpse) in [(LOCAL, 9, None), (6, 9, Some(5)), (5, 0, None)] {
        rows.capture(&camera, (id, generation), corpse, true, ROOT, || panic!("ineligible owner"));
        assert!(rows.get(1, id, generation).is_none());
    }
}

#[test]
fn projection_rejects_bad_depth_corners_extents_and_offscreen_boxes() {
    let mut rows = PeerOverheads::default();
    for (at, half) in [([1.25, 0., 0.5], 0.25), ([-1.25, 0., 0.5], 0.25),
        ([0., -1.25, 0.5], 0.25), ([0., 1.25, 0.5], 0.25),
        ([0., 0., -0.5], 0.25), ([0., 0., 1.5], 0.25), ([f32::NAN,0.,0.5],0.25),
        (ROOT, f32::NAN), (ROOT, f32::INFINITY), (ROOT, 0.), (ROOT, -0.25)] {
        rows.arm(2, LOCAL, EXTENT);
        let camera = rows.begin_stage(&I, &I).unwrap();
        rows.capture(&camera, (4, 1), None, true, at, || half);
        assert!(rows.get(2, 4, 1).is_none());
    }
    let mut perspective = I;
    perspective[11] = 1.;
    perspective[15] = 0.;
    rows.arm(2, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &perspective).unwrap();
    rows.capture(&camera, (4, 1), None, true, [0., 0., 0.125], || 0.25);
    assert!(rows.get(2, 4, 1).is_none());
    rows.arm(3, LOCAL, [0, 100]);
    assert!(rows.begin_stage(&I, &I).is_none());
    rows.arm(3, LOCAL, EXTENT);
    assert!(rows.begin_stage(&[f32::INFINITY;16], &I).is_none());
}

#[test]
fn partial_intersection_preserves_original_box_and_root() {
    let mut rows = PeerOverheads::default();
    rows.arm(1, LOCAL, EXTENT);
    let camera = rows.begin_stage(&I, &I).unwrap();
    rows.capture(&camera, (4, 1), None, true, [1., 0., 0.5], || 0.25);
    let body = rows.get(1, 4, 1).unwrap();
    assert_eq!(body.bounds_px, [700., 225., 200., 150.]);
    assert_eq!(body.root_px, [800., 300.]);
}
