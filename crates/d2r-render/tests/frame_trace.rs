//! perf trace check (CPU only, synthetic inputs): its own test binary, so the trace's
//! `D2R_FRAME_TRACE` is set before any setter call in the process.
//!
//! Run: cargo test -p d2r-render --profile iter --features map-traversal --test frame_trace -- --ignored --nocapture
#![cfg(feature = "map-traversal")]
use d2r_render::map_standard as sm;
use d2r_render::map_terrain as t;

const BANK: usize = 28 * 1536;

fn synthetic_source() -> Vec<u8> {
    let mut b = vec![0u8; BANK];
    for i in 0..4 {
        b[i * 20..i * 20 + 4].copy_from_slice(&1f32.to_le_bytes());
    }
    b
}

/// perf trace check (needs the setter hook P7 from S/perf1142/proposals applied): with
/// `D2R_FRAME_TRACE` set, one `end_frame` row counts exactly the setter builds of that frame.
#[test]
#[ignore = "needs the P7 setter hook; run with --ignored"]
fn trace_counts_bank_builds() {
    let dir = std::env::temp_dir().join(format!("perf-trace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("trace.csv");
    // SAFETY: set before the trace's first use, in this test process only.
    unsafe { std::env::set_var("D2R_FRAME_TRACE", &csv) };
    use d2r_render::frame_trace as tr;
    assert!(tr::enabled());
    let cam = t::OriginalCamera::gameplay([2300., 2., 220.]).unwrap();
    let rows = t::MapSetterRows { sh: [0; 144], day: [0; 80], exposure: [0; 1568] };
    let src = synthetic_source();
    tr::end_frame(0);
    for frame in 1..=3u64 {
        for i in 0..frame * 10 {
            let f = cam.frame([2300. + i as f32, 2., 220.], i as f32 / 60.);
            std::hint::black_box(sm::current_bank(&src, &f, &rows).unwrap());
        }
        tr::end_frame(frame);
    }
    let text = std::fs::read_to_string(&csv).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("frame,bank_builds,bank_ms"), "{}", lines[0]);
    for frame in 1..=3usize {
        let cols: Vec<&str> = lines[1 + frame].split(',').collect();
        assert_eq!(cols[0], frame.to_string());
        assert_eq!(cols[1], (frame * 10).to_string(), "builds of frame {frame}");
        assert!(cols[2].parse::<f64>().unwrap() > 0.);
    }
    println!("perf trace rows:\n{text}");
}
