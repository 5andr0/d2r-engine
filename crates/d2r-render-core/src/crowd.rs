//! hitch crowd split (timing only, no rendering effect): where the monster stage spends its frame-thread time per
//! unit. Call sites in `map_cows` add the time of each part ([`add`]); the stage ends with [`end_stage`], which prints
//! one `906 CROWD` line per second: staged units per frame, then each part's ms per frame and µs per staged unit.
//! Off: `D2R_CROWD_SPLIT=0` (one relaxed atomic load per call site).
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::Instant;

/// The parts of the monster stage (`Cows::stage`), in stage order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Registry snapshot under the units lock (ids, positions, modes, component codes).
    Snapshot,
    /// Ring admission and the per-kind unit lists.
    Admission,
    /// Joining the preskin jobs posted to the workers.
    PreskinJoin,
    /// Donor window lookup and the unit world matrix.
    DonorWorld,
    /// Pose: palette / vertex writes (and pose matrices computed on the frame thread when the worker had none).
    Pose,
    /// Pose matrices computed on the frame thread for attachments / fur (worker result missing).
    PoseFallback,
    /// The unit's source bank (actor_source_bank) and the frame bank setter (environment rows, patches).
    Bank,
    /// Bank guards and the root16 write.
    BankWrite,
    /// Cold / poison look and the cold body stage.
    Cold,
    /// Fur stage (per-unit hair constants and palette).
    Fur,
    /// Velocity inputs (DLSS SR only).
    Velocity,
    /// The bank copied into the ring, attachment worlds and item effect worlds.
    RingStage,
    /// Attachment models (weapons, shields) staged.
    Attachments,
    /// The frame's banks copied into the frame upload belt (ring flush).
    RingFlush,
    /// The upload belt finish: its copy command buffer submitted, chunks recalled.
    Flush,
    /// Draw count, held units and the registry hold update.
    Bookkeeping,
}

pub const PARTS: [Part; N] = [
    Part::Snapshot,
    Part::Admission,
    Part::PreskinJoin,
    Part::DonorWorld,
    Part::Pose,
    Part::PoseFallback,
    Part::Bank,
    Part::BankWrite,
    Part::Cold,
    Part::Fur,
    Part::Velocity,
    Part::RingStage,
    Part::Attachments,
    Part::RingFlush,
    Part::Flush,
    Part::Bookkeeping,
];

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Snapshot => "snapshot",
            Part::Admission => "admission",
            Part::PreskinJoin => "preskin join",
            Part::DonorWorld => "donor + world",
            Part::Pose => "pose",
            Part::PoseFallback => "pose fallback",
            Part::Bank => "bank",
            Part::BankWrite => "bank write",
            Part::Cold => "cold",
            Part::Fur => "fur",
            Part::Velocity => "velocity",
            Part::RingStage => "ring stage",
            Part::Attachments => "attachments",
            Part::RingFlush => "ring flush",
            Part::Flush => "belt submit",
            Part::Bookkeeping => "bookkeeping",
        }
    }
}

/// Number of parts.
pub const N: usize = 16;

/// Upload belt writes (`upload::Write::write` calls), counted by a hook there; attributed to the part
/// that made them.
pub static WRITE_CALLS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Acc {
    ns: [u64; N],
    writes: [u64; N],
    last_writes: u64,
    stage_ns: u64,
    units: u64,
    stages: u64,
    since: Option<Instant>,
}

static ACC: Mutex<Option<Acc>> = Mutex::new(None);
static ON: AtomicU8 = AtomicU8::new(0); // 0 unknown, 1 on, 2 off

/// The split is kept unless `D2R_CROWD_SPLIT=0`.
pub fn on() -> bool {
    match ON.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let on = std::env::var("D2R_CROWD_SPLIT").map_or(true, |v| v.trim() != "0");
            ON.store(if on { 1 } else { 2 }, Ordering::Relaxed);
            on
        }
    }
}

/// Add the time since `t0` to `part`; returns now (the start of the next part).
pub fn add(part: Part, t0: Instant) -> Instant {
    let now = Instant::now();
    if on() {
        let w = WRITE_CALLS.load(Ordering::Relaxed);
        let mut g = ACC.lock().unwrap_or_else(|e| e.into_inner());
        let a = g.get_or_insert_with(Acc::default);
        a.ns[part as usize] += (now - t0).as_nanos() as u64;
        a.writes[part as usize] += w.saturating_sub(a.last_writes);
        a.last_writes = w;
    }
    now
}

/// End of one stage (`stage_t0` = its start, `units` = units staged in it). Returns the line once per second.
pub fn end_stage(stage_t0: Instant, units: usize) -> Option<String> {
    if !on() {
        return None;
    }
    let now = Instant::now();
    let mut g = ACC.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_with(Acc::default);
    a.stage_ns += (now - stage_t0).as_nanos() as u64;
    a.units += units as u64;
    a.stages += 1;
    let since = *a.since.get_or_insert(now);
    if now - since < std::time::Duration::from_secs(1) {
        return None;
    }
    let line = line(&a.ns, &a.writes, a.stage_ns, a.units, a.stages, (now - since).as_nanos() as u64);
    *a = Acc { since: Some(now), last_writes: a.last_writes, ..Default::default() };
    line
}

/// The CROWD line (pure; CPU-tested). None when no unit was staged. `wall_ns` is the window's wall time: the monster
/// stage runs once per frame, so wall / stages is the frame interval in that window.
pub fn line(ns: &[u64; N], writes: &[u64; N], stage_ns: u64, units: u64, stages: u64, wall_ns: u64) -> Option<String> {
    if units == 0 || stages == 0 {
        return None;
    }
    let per_frame = |n: u64| n as f64 / 1e6 / stages as f64;
    let per_unit = |n: u64| n as f64 / 1e3 / units as f64;
    let parts: u64 = ns.iter().sum();
    let interval = wall_ns as f64 / 1e6 / stages as f64;
    let mut s = format!(
        "906 CROWD frame interval {interval:.2} ms ({:.1} FPS) over {:.2} s; monster stage: {:.1} units staged per frame over {stages} frames, {:.2} ms per frame = {:.1} us per unit;",
        if interval > 0.0 { 1000.0 / interval } else { 0.0 },
        wall_ns as f64 / 1e9,
        units as f64 / stages as f64,
        per_frame(stage_ns),
        per_unit(stage_ns)
    );
    for p in PARTS {
        let n = ns[p as usize];
        if n > 0 {
            let w = writes[p as usize];
            let wr = if w > 0 { format!(", {:.1} writes/unit", w as f64 / units as f64) } else { String::new() };
            s += &format!(" {} {:.2} ms ({:.1} us/unit{wr}),", p.name(), per_frame(n), per_unit(n));
        }
    }
    s += &format!(" unsplit {:.2} ms (D2R_CROWD_SPLIT=0 off)", per_frame(stage_ns.saturating_sub(parts)));
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line gives the window's frame interval and FPS, ms per frame and µs per staged unit for each part, and the
    /// rest as unsplit.
    #[test]
    fn crowd_line_per_frame_and_per_unit() {
        let mut ns = [0u64; N];
        let mut writes = [0u64; N];
        ns[Part::Bank as usize] = 4_000_000; // 4 ms over 2 frames
        ns[Part::Pose as usize] = 2_000_000;
        writes[Part::Pose as usize] = 300;
        let s = line(&ns, &writes, 10_000_000, 100, 2, 40_000_000).unwrap();
        assert_eq!(
            s,
            "906 CROWD frame interval 20.00 ms (50.0 FPS) over 0.04 s; monster stage: 50.0 units staged per frame over 2 frames, 5.00 ms per frame = 100.0 us per unit; pose 1.00 ms (20.0 us/unit, 3.0 writes/unit), bank 2.00 ms (40.0 us/unit), unsplit 2.00 ms (D2R_CROWD_SPLIT=0 off)"
        );
        assert!(line(&ns, &writes, 1, 0, 2, 1).is_none());
    }
}
