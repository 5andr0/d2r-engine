//! The CPU cost of one per-frame bank
//! build (`map_standard::current_bank` = the canonical SourceBank setter
//! `patch_map_bank45`, the work behind `MapEnvironment::bank` / `bank_unit` / `stage`).
//! The viewer frame thread runs it once per drawn terrain window, once per Standard frame
//! root group, ROOT0_AUDIT_PER_FRAME times per Standard window (audit), and for the player,
//! skull cores and camp models. Synthetic bank (identity world, zero setter rows): the setter
//! does the same work for any finite input, so the timing does not depend on game data.
//!
//! Run: cargo test -p d2r-render --profile iter --features map-traversal --test frame_bank_cost -- --ignored --nocapture
#![cfg(feature = "map-traversal")]
use d2r_render::map_standard as sm;
use d2r_render::map_terrain as t;
use std::time::Instant;

const BANK: usize = 28 * 1536;

fn synthetic_source() -> Vec<u8> {
    let mut b = vec![0u8; BANK];
    // Root 0 world matrix = identity (invertible), as read by the setter at byte 0.
    for i in 0..4 {
        b[i * 20..i * 20 + 4].copy_from_slice(&1f32.to_le_bytes());
    }
    b
}

#[test]
#[ignore = "perf timing; run with --ignored --nocapture"]
fn per_frame_bank_build_cost() {
    let cam = t::OriginalCamera::gameplay([2300., 2., 220.]).unwrap();
    let rows = t::MapSetterRows { sh: [0; 144], day: [0; 80], exposure: [0; 1568] };
    let src = synthetic_source();
    let mut ring: Vec<u8> = Vec::with_capacity(32 * BANK);
    // Warm-up.
    for i in 0..200 {
        let f = cam.frame([2300. + i as f32, 2., 220.], i as f32 / 60.);
        std::hint::black_box(sm::current_bank(&src, &f, &rows).unwrap());
    }
    let n = 5000;
    let mut samples = Vec::with_capacity(n);
    for i in 0..n {
        let f = cam.frame([2300. + (i % 97) as f32, 2., 220.], i as f32 / 60.);
        let t0 = Instant::now();
        let b = sm::current_bank(&src, &f, &rows).unwrap();
        // The ring stage copy that follows every bank (BankRing::stage).
        if ring.len() + BANK > ring.capacity() {
            ring.clear();
        }
        ring.extend_from_slice(&b);
        samples.push(t0.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box(&ring);
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| samples[((samples.len() - 1) as f64 * p) as usize];
    println!(
        "perf bank build + ring copy (us): p50 {:.1} p90 {:.1} p99 {:.1} max {:.1}; per frame at 100 / 150 / 200 banks: {:.2} / {:.2} / {:.2} ms (p50)",
        q(0.5),
        q(0.9),
        q(0.99),
        samples[samples.len() - 1],
        q(0.5) * 100. / 1e3,
        q(0.5) * 150. / 1e3,
        q(0.5) * 200. / 1e3
    );
}
