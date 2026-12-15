//! The timeline of each window's Standard props (the window models: walls, stairs,
//! arches, braziers) during the first [`FRAMES`] frames of an opened world, and which on-screen windows still lack
//! them. The client's first reveal (`reveal`) waits for the Standard models of every on-screen window
//! (`ViewPending::parts[0]`); in Arcane Sanctuary (level 74) it waited about 2 s on every visit with the terrain
//! complete. These lines name the window and the stage it waits in:
//!
//! - `906 standard frame F: on-screen windows with Standard props pending [K: stage, ...]` when the set or a
//!   stage changes. Stages: `facts` (the window is prepared, its Standard facts are still on the `906 standard
//!   facts` thread), `caster` (its caster rules wait for the caster warm worker, `caster_wait`), `binder` (its
//!   Standard bind job is queued or running on the one `900 binder` thread), `unsubmitted` (none of these).
//! - `906 standard t T frame F: window K Standard bound (D draws)`: when its facts arrived, when its bind was
//!   submitted, the binder job time and how long it queued behind other binder jobs.
//!
//! Times are `t_ms` (the process clock of the other loadperf lines). No behaviour change.
use std::collections::HashMap;
use std::sync::Mutex;

/// The frames of an opened world that are logged (about 15 s at 60 fps).
pub const FRAMES: u64 = 900;

#[derive(Default)]
struct Entry {
    facts: Option<f64>,
    /// The facts thread's check (ms) and the window's models.
    check: Option<(f64, usize)>,
    submitted: Option<(f64, usize)>,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
    pending: Vec<(String, &'static str)>,
    last_frame: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Clears per-world Standard reveal timing entries at a session boundary. Idempotent.
pub fn reset() {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

fn with<R>(frame: u64, f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(State::default);
    // A new world's scene counts its frames from 1 again.
    if frame < s.last_frame {
        *s = State::default();
    }
    s.last_frame = frame;
    f(s)
}

fn now_ms() -> f64 {
    crate::world_limits::t_ms()
}

/// The Standard facts of `key` arrived on the frame thread (`check`: its source check in ms and its models).
pub fn facts(key: &str, frame: u64, check: Option<(f64, usize)>) {
    if frame <= FRAMES {
        with(frame, |s| {
            let e = s.entries.entry(key.to_owned()).or_default();
            (e.facts, e.check) = (Some(now_ms()), check);
        });
    }
}

/// The Standard bind job of `key` was submitted; `inflight`: binder jobs already queued or running.
pub fn submitted(key: &str, frame: u64, inflight: usize) {
    if frame <= FRAMES {
        with(frame, |s| s.entries.entry(key.to_owned()).or_default().submitted = Some((now_ms(), inflight)));
    }
}

/// The Standard bind of `key` returned and was kept (`draws` model draws; `job_ms` on the binder thread).
pub fn bound(key: &str, frame: u64, draws: usize, job_ms: f64) {
    if frame > FRAMES {
        return;
    }
    let t = now_ms();
    let e = with(frame, |s| s.entries.remove(key)).unwrap_or_default();
    println!("{}", bound_line(key, frame, draws, job_ms, t, e.facts, e.check, e.submitted));
}

#[allow(clippy::too_many_arguments)]
fn bound_line(key: &str, frame: u64, draws: usize, job_ms: f64, t: f64, facts: Option<f64>, check: Option<(f64, usize)>, submitted: Option<(f64, usize)>) -> String {
    let check = check.map_or(String::new(), |(ms, n)| format!(" (source check {ms:.0} ms for {n} models on a facts thread)"));
    let facts = facts.map_or("facts before this world's frame log".to_owned(), |f| format!("facts arrived {:.0} ms before{check}", t - f));
    let sub = submitted.map_or("submit not logged".to_owned(), |(s, n)| {
        format!("submitted {:.0} ms before behind {n} binder job(s), queued {:.0} ms", t - s, (t - s - job_ms).max(0.0))
    });
    format!("906 standard t {t:.0} frame {frame}: window {key} Standard bound ({draws} draws): {facts}, {sub}, binder job {job_ms:.0} ms")
}

/// The on-screen windows whose terrain is bound and whose Standard props are pending, with their stage. Prints when
/// the list changes.
pub fn pending(frame: u64, mut list: Vec<(String, &'static str)>) {
    if frame > FRAMES {
        return;
    }
    list.sort();
    let changed = with(frame, |s| {
        if s.pending == list {
            return false;
        }
        s.pending = list.clone();
        true
    });
    if changed {
        let names: Vec<String> = list.iter().map(|(k, st)| format!("{k}: {st}")).collect();
        println!("906 standard t {:.0} frame {frame}: on-screen windows with Standard props pending {names:?}", now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_line_names_the_wait_stages() {
        assert_eq!(
            bound_line("96-128", 120, 42, 300.0, 5000.0, Some(3000.0), Some((41.6, 42)), Some((4000.0, 2))),
            "906 standard t 5000 frame 120: window 96-128 Standard bound (42 draws): facts arrived 2000 ms before (source check 42 ms for 42 models on a facts thread), submitted 1000 ms before behind 2 binder job(s), queued 700 ms, binder job 300 ms"
        );
        assert!(bound_line("80-80", 3, 1, 5.0, 10.0, None, None, None).contains("facts before this world's frame log, submit not logged"));
    }

    #[test]
    fn reset_clears_pending_and_entries_idempotently() {
        facts("48-32", 1, Some((10.0, 5)));
        pending(1, vec![("48-32".into(), "binder")]);
        reset();
        reset();
        assert!(STATE.lock().unwrap_or_else(|e| e.into_inner()).is_none());
    }
}
