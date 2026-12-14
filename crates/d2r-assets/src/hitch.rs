//! hitch (timing only, no rendering effect): names what a long frame spent its time on.
//!
//! Call sites wrap work that may stall a frame (first use of a monster kind, an effect program,
//! a storage open, a file read) in [`span`]; a span that takes at least [`SPAN_MIN_MS`] is kept
//! with its thread. The viewer host takes the list once per frame ([`take`]) and prints it in
//! its `906 HITCH` line, so the line names the calls behind the long frame and the thread that
//! ran them. Off: `D2R_HITCH_SPANS=0` (one relaxed atomic load per call site).
use std::borrow::Cow;
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::Instant;

/// Spans shorter than this are not kept (AUTHORED diagnostic threshold).
pub const SPAN_MIN_MS: f64 = 1.0;
/// At most this many spans are kept between two [`take`] calls (AUTHORED bound; the rest are counted).
pub const SPAN_CAP: usize = 256;

/// One kept span.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub what: Cow<'static, str>,
    pub ms: f64,
    /// Ran on the thread that called [`mark_frame_thread`] (the frame thread).
    pub frame_thread: bool,
    /// The thread's name (or its id when unnamed).
    pub thread: String,
    /// CPU cycles the thread spent inside the span (Windows `QueryThreadCycleTime`; 0 = not measured).
    /// Far fewer cycles than the wall time = the thread waited (lock, page fault, descheduled).
    pub cycles: u64,
}

/// Thread CPU cycles per millisecond, set by the host for the `(cpu X)` part of [`summary`] (f64 bits; 0 = unset).
static CYCLES_PER_MS: AtomicU64 = AtomicU64::new(0);

/// The host's thread cycle rate (cycles per ms), used to print each span's thread CPU time.
pub fn set_cycles_per_ms(c: f64) {
    CYCLES_PER_MS.store(c.to_bits(), Ordering::Relaxed);
}

#[cfg(windows)]
fn thread_cycles() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut c = 0u64;
    // SAFETY: the pseudo handle of the calling thread and a valid out pointer.
    if unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) } != 0 { c } else { 0 }
}
#[cfg(not(windows))]
fn thread_cycles() -> u64 {
    0
}

static RECS: Mutex<(Vec<Rec>, usize)> = Mutex::new((Vec::new(), 0));
static ON: AtomicU8 = AtomicU8::new(0); // 0 unknown, 1 on, 2 off

thread_local! {
    static FRAME_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Spans are kept unless `D2R_HITCH_SPANS=0`.
pub fn on() -> bool {
    match ON.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("D2R_HITCH_SPANS").map_or(true, |v| v != "0");
            ON.store(if on { 1 } else { 2 }, Ordering::Relaxed);
            on
        }
    }
}

/// The calling thread is the frame thread (the host calls this once before its frame loop).
pub fn mark_frame_thread() {
    FRAME_THREAD.with(|f| f.set(true));
}

/// Whether the calling thread is the frame thread.
pub fn is_frame_thread() -> bool {
    FRAME_THREAD.with(|f| f.get())
}

/// A running span; kept on drop when it took at least [`SPAN_MIN_MS`].
#[must_use = "a span measures until it is dropped"]
pub struct Span {
    what: Option<Cow<'static, str>>,
    t0: Instant,
    c0: u64,
}

/// Start a span named `what`.
pub fn span(what: impl Into<Cow<'static, str>>) -> Span {
    let what = on().then(|| what.into());
    let c0 = if what.is_some() { thread_cycles() } else { 0 };
    Span { what, t0: Instant::now(), c0 }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(what) = self.what.take() {
            let c = thread_cycles();
            record_cycles(what, self.t0.elapsed().as_secs_f64() * 1e3, if self.c0 > 0 && c >= self.c0 { c - self.c0 } else { 0 });
        }
    }
}

/// Keep a block measured by the caller (`ms` wall milliseconds on the calling thread).
pub fn record(what: impl Into<Cow<'static, str>>, ms: f64) {
    record_cycles(what, ms, 0)
}

fn record_cycles(what: impl Into<Cow<'static, str>>, ms: f64, cycles: u64) {
    if ms < SPAN_MIN_MS || !on() {
        return;
    }
    let t = std::thread::current();
    let thread = t.name().map_or_else(|| format!("{:?}", t.id()), str::to_owned);
    let rec = Rec { what: what.into(), ms, frame_thread: is_frame_thread(), thread, cycles };
    let mut g = RECS.lock().unwrap_or_else(|e| e.into_inner());
    if g.0.len() < SPAN_CAP {
        g.0.push(rec);
    } else {
        g.1 += 1;
    }
}

/// The spans kept since the previous call, and how many were dropped over the cap.
pub fn take() -> (Vec<Rec>, usize) {
    let mut g = RECS.lock().unwrap_or_else(|e| e.into_inner());
    (std::mem::take(&mut g.0), std::mem::take(&mut g.1))
}

/// `what ms` of the `n` longest spans, longest first; frame-thread spans and other threads apart.
pub fn summary(recs: &[Rec], n: usize) -> String {
    let mut f: Vec<&Rec> = recs.iter().filter(|r| r.frame_thread).collect();
    let mut o: Vec<&Rec> = recs.iter().filter(|r| !r.frame_thread).collect();
    f.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    o.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    let cpm = f64::from_bits(CYCLES_PER_MS.load(Ordering::Relaxed));
    let cpu = |r: &Rec| if cpm > 0.0 && r.cycles > 0 { format!(" (cpu {:.1})", r.cycles as f64 / cpm) } else { String::new() };
    // Many spans (a mass spawn): totals per kind of call, the tokens ending in a digit (lane tags, monster kinds
    // such as fallen2) left out, so `monster fallen2 unit bind` and `monster brute1 unit bind` add up.
    let groups = |v: &[&Rec]| -> String {
        let mut g: Vec<(String, usize, f64, u64)> = Vec::new();
        for r in v {
            let k = r.what.split_whitespace().filter(|t| !t.ends_with(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join(" ");
            match g.iter_mut().find(|e| e.0 == k) {
                Some(e) => { e.1 += 1; e.2 += r.ms; e.3 += r.cycles; }
                None => g.push((k, 1, r.ms, r.cycles)),
            }
        }
        g.retain(|e| e.1 >= 2);
        g.sort_by(|a, b| b.2.total_cmp(&a.2));
        if g.is_empty() {
            return String::new();
        }
        let t: Vec<String> = g.iter().take(6).map(|e| format!("{} {}x {:.1} ms{}", e.0, e.1, e.2, if cpm > 0.0 && e.3 > 0 { format!(" (cpu {:.1})", e.3 as f64 / cpm) } else { String::new() })).collect();
        format!(" (all spans over 1 ms by kind of call: {})", t.join(", "))
    };
    let list = |v: &[&Rec], thread: bool| -> String {
        let mut s: Vec<String> = v.iter().take(n).map(|r| if thread { format!("{} {:.1} ms{} [{}]", r.what, r.ms, cpu(r), r.thread) } else { format!("{} {:.1} ms{}", r.what, r.ms, cpu(r)) }).collect();
        if v.len() > n {
            s.push(format!("+{} more{}", v.len() - n, groups(v)));
        }
        s.join(", ")
    };
    match (f.is_empty(), o.is_empty()) {
        (true, true) => "none over 1 ms".into(),
        (false, true) => format!("frame thread: {}", list(&f, false)),
        (true, false) => format!("frame thread: none over 1 ms; other threads: {}", list(&o, true)),
        (false, false) => format!("frame thread: {}; other threads: {}", list(&f, false), list(&o, true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans over the threshold are kept with their thread; short ones are not; `take` empties the list.
    #[test]
    fn spans_kept_by_thread_and_threshold() {
        let _ = take();
        mark_frame_thread();
        record("long frame-thread call", 12.5);
        record("short call", 0.2);
        std::thread::Builder::new().name("worker".into()).spawn(|| record("background prepare", 30.0)).unwrap().join().unwrap();
        {
            let _s = span("measured span");
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let (recs, dropped) = take();
        assert_eq!(dropped, 0);
        let names: Vec<&str> = recs.iter().map(|r| r.what.as_ref()).collect();
        assert!(names.contains(&"long frame-thread call") && names.contains(&"background prepare") && names.contains(&"measured span"), "{names:?}");
        assert!(!names.contains(&"short call"));
        let bg = recs.iter().find(|r| r.what == "background prepare").unwrap();
        assert!(!bg.frame_thread && bg.thread == "worker");
        let s = summary(&recs, 4);
        assert!(s.starts_with("frame thread: long frame-thread call 12.5 ms"), "{s}");
        assert!(s.contains("other threads: background prepare 30.0 ms [worker]"), "{s}");
        assert!(take().0.is_empty());
    }

    /// With a cycle rate set, a span prints its thread CPU time next to its wall time.
    #[test]
    fn span_prints_its_thread_cpu() {
        let r = Rec { what: "orbs spawn".into(), ms: 28.6, frame_thread: true, thread: "main".into(), cycles: 3_000_000 };
        set_cycles_per_ms(3_000_000.0);
        let s = summary(&[r], 4);
        set_cycles_per_ms(0.0);
        assert_eq!(s, "frame thread: orbs spawn 28.6 ms (cpu 1.0)");
    }

    /// Past the listed spans, the line adds them up per kind of call (monster kinds and lane tags left out).
    #[test]
    fn many_spans_add_up_by_kind_of_call() {
        let r = |w: &str, ms: f64| Rec { what: w.to_owned().into(), ms, frame_thread: true, thread: "main".into(), cycles: 0 };
        let recs = vec![r("monster stage", 270.0), r("monster fallen2 unit bind", 9.0), r("monster brute1 unit bind", 5.0), r("monster fallen1 first pose", 1.5), r("monster zombie1 first pose", 1.7)];
        let s = summary(&recs, 2);
        assert_eq!(s, "frame thread: monster stage 270.0 ms, monster fallen2 unit bind 9.0 ms, +3 more (all spans over 1 ms by kind of call: unit bind 2x 14.0 ms, first pose 2x 3.2 ms)");
    }
}
