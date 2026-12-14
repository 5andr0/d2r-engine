//! The per-frame CPU skin + pose of many monster units
//! off the frame thread, for any monster kind (each job names its own `ActorSet`).
//!
//! Every job runs the same calls as the sequential staging would: `ActorSet::skin_into` (the same
//! `skin_mesh` bytes as `skin`, CPU test `skin_into_equals_skin`) and `ActorSet::pose_matrices` of
//! that (clip, t). Only where and when they run changes (AUTHORED host scheduling, no source value
//! changes). A failed job is left out; the caller's sequential path then runs and reports it.
//!
//! Threads: the persistent workers pool, claim-based with revocation (`steal`; no thread spawn per
//! frame and no wait for a thread to be scheduled; hold on34 measured a 30-35 ms p99 for scoped threads
//! spawned every frame on a host at 100 % CPU). `D2R_PRESKIN_POOL=0` spawns scoped
//! threads per call instead (the draws a52d4f19 path).

use crate::map_actor::ActorSet;
use std::sync::{Arc, Mutex, OnceLock};

/// One unit's skin job: caller key, the unit's kind set, clip and time inside the clip.
pub type Job<'a, K> = (K, &'a ActorSet, &'static str, f32);
/// One finished job: clip, time bits, raw20 arrays (mesh order; empty for a key-4 GPU-skinned kind), pose matrices.
pub type Done = (&'static str, u32, Vec<Vec<u8>>, d2r_animation::Pose);

/// True unless `D2R_PRESKIN_POOL=0`.
pub fn pool_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_PRESKIN_POOL").map_or(true, |v| v.trim() != "0"))
}

fn one<K>(job: &Job<'_, K>) -> Option<Done> {
    let (_, set, clip, t) = job;
    let mut raw = Vec::new();
    // item 3c: a kind drawn by the original key-4 GPU skin needs only the pose (empty raw arrays).
    if !crate::map_actor::gpuskin::skips_cpu_skin(set) {
        set.skin_into(clip, *t, &mut raw).ok()?;
    }
    let pose = set.pose_matrices(clip, *t).ok()?;
    Some((clip, t.to_bits(), raw, pose))
}

/// True unless `D2R_PRESKIN_POST=0` (draws cut 10: the jobs are posted to the pool before the frame's
/// other staging and joined where the units stage; `=0` runs them at the units' stage as before).
pub fn post_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_PRESKIN_POST").map_or(true, |v| v.trim() != "0"))
}

/// One posted job: caller key, the unit's kind set (shared), clip and time inside the clip.
pub type OwnedJob<K> = (K, Arc<ActorSet>, &'static str, f32);

struct Posted<K> {
    jobs: Vec<OwnedJob<K>>,
    next: std::sync::atomic::AtomicUsize,
    done: Mutex<Vec<(K, Done)>>,
}

/// draws cut 10: preskin jobs posted to the workers pool ([`post`]); [`PostedSkin::join`] returns
/// the finished ones by key, exactly as [`preskin`] would for the same jobs (same calls, same bytes).
pub struct PostedSkin<K> {
    shared: Arc<Posted<K>>,
    ticket: Option<crate::workers::Posted>,
}

/// Posts the jobs and returns at once. Fewer than two jobs: nothing is posted and the join returns nothing
/// (the caller's sequential path runs, as with [`preskin`]).
pub fn post<K: Copy + Send + Sync + Eq + std::hash::Hash + 'static>(jobs: Vec<OwnedJob<K>>) -> PostedSkin<K> {
    let n = jobs.len();
    let shared = Arc::new(Posted { jobs, next: std::sync::atomic::AtomicUsize::new(0), done: Mutex::new(Vec::with_capacity(n)) });
    if n < 2 {
        return PostedSkin { shared, ticket: None };
    }
    let s = shared.clone();
    let work: Arc<dyn Fn() + Send + Sync> = Arc::new(move || loop {
        let i = s.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(j) = s.jobs.get(i) else { break };
        if let Some(d) = one(&(j.0, &*j.1, j.2, j.3)) {
            s.done.lock().unwrap_or_else(|p| p.into_inner()).push((j.0, d));
        }
    });
    PostedSkin { shared, ticket: Some(crate::workers::post(n, work)) }
}

impl<K: Copy + Send + Sync + Eq + std::hash::Hash> PostedSkin<K> {
    /// Finishes the unclaimed jobs on the caller, waits for the started ones, returns the finished jobs by key.
    pub fn join(mut self) -> std::collections::HashMap<K, Done> {
        let mut out = std::collections::HashMap::new();
        let Some(t) = self.ticket.take() else { return out };
        let r = t.join();
        crate::frame_trace::add(crate::frame_trace::Slot::PreskinRevoked, r.revoked as u64);
        out.extend(std::mem::take(&mut *self.shared.done.lock().unwrap_or_else(|p| p.into_inner())));
        out
    }
}

/// Runs every job and returns the finished ones by key. Fewer than two jobs: nothing is returned (the
/// caller's sequential path is as fast). Shares are interleaved (job i to share i % n).
pub fn preskin<K: Copy + Send + Sync + Eq + std::hash::Hash>(jobs: &[Job<'_, K>]) -> std::collections::HashMap<K, Done> {
    let mut out = std::collections::HashMap::new();
    if jobs.len() < 2 {
        return out;
    }
    if pool_on() {
        // Claim-based on the workers pool: the frame thread skins units itself, pool threads
        // scheduled in time take the next ones, unstarted pool jobs are taken back.
        let n = jobs.len().min(crate::workers::capacity() + 1).max(1);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done: Mutex<Vec<(K, Done)>> = Mutex::new(Vec::with_capacity(jobs.len()));
        let r = crate::workers::steal(n, &|| loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(j) = jobs.get(i) else { break };
            if let Some(d) = one(j) {
                done.lock().unwrap_or_else(|p| p.into_inner()).push((j.0, d));
            }
        });
        crate::frame_trace::add(crate::frame_trace::Slot::PreskinRevoked, r.revoked as u64);
        out.extend(done.into_inner().unwrap_or_else(|p| p.into_inner()));
        return out;
    }
    let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8).min(jobs.len());
    let run = |i: usize| jobs.iter().skip(i).step_by(n).filter_map(|j| one(j).map(|d| (j.0, d))).collect::<Vec<_>>();
    std::thread::scope(|s| {
        let handles: Vec<_> = (1..n).map(|i| s.spawn(move || run(i))).collect();
        out.extend(run(0));
        for h in handles {
            if let Ok(v) = h.join() {
                out.extend(v);
            }
        }
    });
    out
}
