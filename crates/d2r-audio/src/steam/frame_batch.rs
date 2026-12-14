//! One worker-owned control transaction, independent of output generation.
//! No SDK calls, PCM reads, world locks or callbacks are performed here.
use super::{Error, Frame, NoticeKind, SourceRoute, Voice, VoiceKey};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub enum FrameAction {
    /// Keeps the same source/member/PCM/cursor; changes only explicit route and priority.
    Refresh { route: SourceRoute, priority: i32 },
    /// Explicitly removes new-read permission; previously committed output is unchanged.
    Revoke,
}
#[derive(Clone, Copy, Debug)]
pub struct FrameUpdate { pub voice: VoiceKey, pub action: FrameAction }

/// Sealed, bounded complete frame command. Construction grants no source authority.
/// Acceptance occurs on the worker, not when enqueued. Every nonterminal voice
/// must appear once. Known terminal entries may appear but are never revived;
/// already retired/unknown keys reject the entire transaction.
#[derive(Debug)]
pub struct FrameBatch {
    expected: Frame,
    next: Frame,
    updates: Box<[FrameUpdate]>,
}
impl FrameBatch {
    pub fn new(expected: Frame, next: Frame, updates: Vec<FrameUpdate>) -> Result<Self, Error> {
        if !expected.valid() || !next.valid() || next.publication <= expected.publication
            || next.tick < expected.tick || updates.len() > 256 {
            return Err(Error::Input("bounded increasing frame transaction"));
        }
        for (i, update) in updates.iter().enumerate() {
            if update.voice.incarnation == 0 || update.voice.serial == 0
                || updates[..i].iter().any(|x| x.voice == update.voice) {
                return Err(Error::Input("duplicate/invalid frame voice key"));
            }
        }
        Ok(Self { expected, next, updates: updates.into_boxed_slice() })
    }
    pub fn expected(&self) -> Frame { self.expected }
    pub fn next(&self) -> Frame { self.next }
    pub fn updates(&self) -> &[FrameUpdate] { &self.updates }
}

pub(super) fn publish_idle(current: &mut Frame, closed: bool, slots: &[Option<Voice>], next: Frame) -> Result<(), Error> {
    if closed || !next.valid() || next.publication <= current.publication || next.tick < current.tick
        || slots.iter().flatten().any(|v| v.terminal.is_none()) {
        return Err(Error::Input("active worker publication requires complete FrameBatch"));
    }
    *current = next;
    Ok(())
}

pub(super) fn apply(current: &mut Frame, closed: bool, slots: &mut [Option<Voice>], batch: &FrameBatch) -> Result<(), Error> {
    apply_checked(current, closed, slots, batch, || {})
}

// Private empty production hook lets source-free tests stop exactly after all
// source gates/validation and before mutation. Never an application callback.
fn apply_checked(current: &mut Frame, closed: bool, slots: &mut [Option<Voice>], batch: &FrameBatch, checked: impl FnOnce()) -> Result<(), Error> {
    if closed || *current != batch.expected || slots.len() > 256 {
        return Err(Error::Input("stale/closed frame transaction"));
    }
    let compatible = current.session == batch.next.session
        && current.actor_generation == batch.next.actor_generation
        && current.frame_hash == batch.next.frame_hash;
    // Same dedicated gates/order as block commit. This is NOT a world lock.
    let mut authorities = Vec::with_capacity(slots.len());
    for voice in slots.iter().flatten().filter(|v| v.terminal.is_none()) {
        authorities.push(voice.request.member.guard.authority.clone());
    }
    authorities.sort_unstable_by_key(Arc::as_ptr);
    authorities.dedup_by(|a, b| Arc::ptr_eq(a, b));
    let mut gates: [Option<std::sync::RwLockReadGuard<'_, ()>>; 256] = std::array::from_fn(|_| None);
    for (i, authority) in authorities.iter().enumerate() {
        gates[i] = Some(authority.lock_commit().map_err(|_| Error::Input("source commit gate poisoned"))?);
    }
    // Staged validated values only. Nothing below validation can fail/allocate.
    let mut staged: [Option<FrameAction>; 256] = [None; 256];
    for update in batch.updates.iter() {
        let (index, voice) = slots.iter().enumerate().filter_map(|(i,v)| v.as_ref().map(|v|(i,v)))
            .find(|(_,v)| v.key == update.voice).ok_or(Error::Input("unknown/retired frame voice"))?;
        if voice.terminal.is_some() { continue; } // Cannot revive or relabel a terminal.
        staged[index] = Some(match update.action {
            FrameAction::Revoke => FrameAction::Revoke,
            FrameAction::Refresh { route, priority } => {
                if !compatible || !voice.request.member.live() || voice.request.frame != *current {
                    return Err(Error::Input("frame refresh authority or namespace changed"));
                }
                let route = route.validate(voice.request.clip.channels())?;
                match (voice.request.route, route) {
                    (SourceRoute::Points { .. }, SourceRoute::Points { .. }) => {},
                    (SourceRoute::Bed { channels:a }, SourceRoute::Bed { channels:b }) if a == b => {},
                    _ => return Err(Error::Input("frame cannot change source routing semantics")),
                }
                FrameAction::Refresh { route, priority }
            }
        });
    }
    if slots.iter().enumerate().any(|(i,v)| v.as_ref().is_some_and(|v| v.terminal.is_none() && staged[i].is_none())) {
        return Err(Error::Input("incomplete frame voice set"));
    }
    checked();
    // Linearization is this indivisible worker operation while gates remain held.
    // Render cannot run until it returns. No source/clip/cursor/filter mutation.
    for (i, voice) in slots.iter_mut().enumerate() {
        let Some(voice) = voice else { continue; };
        match staged[i] {
            Some(FrameAction::Refresh { route, priority }) => {
                voice.request.frame = batch.next;
                voice.request.route = route;
                voice.request.priority = priority;
            }
            Some(FrameAction::Revoke) => { voice.terminal = Some(NoticeKind::Revoked); voice.retire_at = None; }
            None => {},
        }
    }
    *current = batch.next;
    drop(gates);
    Ok(())
}

#[cfg(test)]
#[path = "frame_batch_tests.rs"]
mod tests;
