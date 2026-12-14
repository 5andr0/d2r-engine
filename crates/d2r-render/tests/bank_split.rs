//! Where the time of one per-frame bank
//! build goes. Splits the canonical setter run (`map_standard::current_bank`) against its
//! memory traffic: the 43 KB copy, the 43 KB unchanged-outside-patch compare and the ring copy.
//!
//! Run: cargo test -p d2r-render --profile iter --features map-traversal --test bank_split -- --ignored --nocapture
#![cfg(feature = "map-traversal")]
use d2r_render::map_standard as sm;
use d2r_render::map_terrain as t;
use std::time::Instant;

const BANK: usize = 28 * 1536;

fn p50(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

#[test]
#[ignore = "bundles timing; run with --ignored --nocapture"]
fn bank_build_split() {
    let cam = t::OriginalCamera::gameplay([2300., 2., 220.]).unwrap();
    let rows = t::MapSetterRows { sh: [0; 144], day: [0; 80], exposure: [0; 1568] };
    let mut src = vec![0u8; BANK];
    for i in 0..4 {
        src[i * 20..i * 20 + 4].copy_from_slice(&1f32.to_le_bytes());
    }
    // 64 distinct sources (cache-cold-ish as on the frame thread: ~2.7 MB working set).
    let sources: Vec<Vec<u8>> = (0..64).map(|k| { let mut s = src.clone(); s[BANK - 4] = k as u8; s }).collect();
    let n = 6000;
    let (mut full, mut stamp, mut copy, mut cmp, mut ring_t) = (vec![], vec![], vec![], vec![], vec![]);
    let mut ring: Vec<u8> = Vec::with_capacity(96 * BANK);
    for i in 0..n {
        let s = &sources[i % 64];
        let f = cam.frame([2300. + (i % 97) as f32, 2., 220.], i as f32 / 60.);
        // Cut 9 off: the canonical setter run.
        d2r_render::standard_rock_component::bankstamp::set_bank_stamp_off(true);
        let t0 = Instant::now();
        let b = sm::current_bank(s, &f, &rows).unwrap();
        full.push(t0.elapsed().as_secs_f64() * 1e6);
        // Cut 9 on: 8 banks per frame (the first of each frame runs the setter and keeps the stamp).
        d2r_render::standard_rock_component::bankstamp::set_bank_stamp_off(false);
        let fs = cam.frame([2300. + (i / 8) as f32, 2., 220.], (i / 8) as f32 / 60.);
        let t0 = Instant::now();
        let bs = sm::current_bank(s, &fs, &rows).unwrap();
        stamp.push(t0.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box(&bs);
        let t0 = Instant::now();
        let c = std::hint::black_box(s.to_vec());
        copy.push(t0.elapsed().as_secs_f64() * 1e6);
        let t0 = Instant::now();
        std::hint::black_box(s[..] == c[..]);
        cmp.push(t0.elapsed().as_secs_f64() * 1e6);
        if ring.len() + BANK > ring.capacity() {
            ring.clear();
        }
        let t0 = Instant::now();
        ring.extend_from_slice(&b);
        ring_t.push(t0.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box(&ring);
    }
    println!(
        "bundles bank split p50 (us): setter run {:.2} | stamped (cut 9, 8 banks per frame) {:.2} | 43 KB copy {:.2} | 43 KB compare {:.2} | ring copy {:.2}",
        p50(full),
        p50(stamp),
        p50(copy),
        p50(cmp),
        p50(ring_t)
    );
}
