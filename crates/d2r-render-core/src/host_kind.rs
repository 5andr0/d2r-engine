//! Which renderer host this process runs, and the client host's cast catalogue flag.
//! Moved unchanged from `stage_policy` (`HOST`, [`Host`], [`world_active`]) and `world_host::client`
//! ([`cast_catalogue`], `cast::CATALOGUE`) so that renderer modules below the world host read them
//! without depending on it. `stage_policy::HostScope` still owns the writes.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub static HOST: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Host { Stage = 1, World, Prepare }

pub fn world_active() -> bool {
    HOST.load(Ordering::Acquire) == Host::World as u8
}

/// Set by the client host before its scene opens: the particle catalogue also loads the cast and buff programs
/// (`scene::generated_particle_catalogue`, the same extension the viewer's player path loads).
pub static CATALOGUE: AtomicBool = AtomicBool::new(false);

/// Read by `scene::generated_particle_catalogue`.
pub(crate) fn catalogue() -> bool {
    CATALOGUE.load(Ordering::Relaxed)
}

thread_local! {
    static WORLD_CAST_PRELOAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Character select may still own the stage while its worker prepares the next world.
/// Only the cast planner on this thread sees the destination. Never change host ownership.
pub fn with_world_cast_preload<R>(load: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WORLD_CAST_PRELOAD.set(self.0);
        }
    }
    let _restore = Restore(WORLD_CAST_PRELOAD.replace(true));
    load()
}

/// Read by `scene::generated_particle_catalogue` (the cast and buff programs of the client host).
pub fn cast_catalogue() -> bool {
    WORLD_CAST_PRELOAD.get() || (world_active() && catalogue())
}
