//! Thunder Storm strikes from the game server's skill events (connected client).
//!
//! SOURCE (D2MOO 2eef3a65, public legacy code reconstruction of 1.14d; D2R parity is a HYPOTHESIS):
//! `SKILLS_SrvDo029_ThunderStorm` (`D2Game/src/SKILLS/SkillSor.cpp` 944-1001): while the aura state is up, each
//! periodic call picks the next aura target (`SKILLS_FindNextAuraTarget`, Param7 radius), creates `srvmissilea` at the
//! target, hits it at once (`MISSMODE_SrvDmgHitHandler`), removes the missile and queues a skill event on the caster
//! (`SUNITMSG_QueueSkillEvent(pUnit, pTarget, nSkillId, nSkillLevel, 0, 0, 0)`, `UNIT/SUnitMsg.cpp` 586-622), which
//! the clients get as `0xA3` (caster, target, skill, level). The server picks the target and applies the damage.
//!
//! Host (server mode, [`set_server`]): the running Thunder Storm ticker (`casteronly::StormTicker`)
//! keeps its state clock (state set, refresh and end lines) but does not pick targets or strike on its own clock;
//! each `0xA3` of the local player's Thunder Storm queues one strike at the server target's position
//! ([`push`]), and the ticker draws it with the same strike missile, fall and target overlay on its next frame.
//! No local damage. Not drawn (UNRESOLVED): a strike with no running ticker (the state was up at the join), and
//! another player's strikes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The strike skill (skills.txt Thunder Storm).
pub const STORM_SKILL: u32 = 57;
/// AUTHORED: strikes kept for the ticker at most (a strike older than the ticker's next frame is still drawn; more
/// than this many between two frames only when no ticker runs, then the oldest are dropped).
const QUEUE_CAPACITY: usize = 8;

static ON: AtomicBool = AtomicBool::new(false);
static QUEUE: Mutex<Vec<(u32, [f32; 3])>> = Mutex::new(Vec::new());

pub fn set_server(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// One server strike on unit `target` at plan HD `at` (y unused; the ticker uses the caster's floor).
pub fn push(target: u32, at: [f32; 3]) {
    let mut q = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
    q.push((target, at));
    let n = q.len();
    if n > QUEUE_CAPACITY {
        q.drain(..n - QUEUE_CAPACITY);
    }
}

/// Ticker side: the strikes since the last call, oldest first.
pub fn take() -> Vec<(u32, [f32; 3])> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|p| p.into_inner()))
}

/// Forgets the queued strikes (cast reset, world close).
pub fn reset() {
    QUEUE.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strikes_queue_in_order_and_stay_bounded() {
        reset();
        push(1, [1.0, 0.0, 2.0]);
        push(2, [3.0, 0.0, 4.0]);
        assert_eq!(take(), vec![(1, [1.0, 0.0, 2.0]), (2, [3.0, 0.0, 4.0])]);
        assert!(take().is_empty());
        for i in 0..20 {
            push(i, [0.0; 3]);
        }
        let q = take();
        assert_eq!(q.len(), QUEUE_CAPACITY);
        assert_eq!(q[0].0, 20 - QUEUE_CAPACITY as u32);
        reset();
    }
}
