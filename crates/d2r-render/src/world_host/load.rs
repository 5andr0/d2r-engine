//! load (pretrans): the player avatar load and the monster load of `Scene::new` start on
//! their own threads when `Scene::new` begins, beside the program, environment, pipeline and particle setup, and are
//! joined where `Scene::new` used to run them, in the same order (avatars first, then monsters).
//!
//! On the cold first start (GPU run, zip profile) the two loads ran one after the other at the end of `Scene::new`:
//! 15.8 s + 15.8 s with the shader translator idle, after a 10.7 s wait on the particle catalogue. Both read installed
//! files only (no device, no queue, no frame thread); their results are the same values as before, built by the same
//! calls. Everything that needs the scene (cast marks, the avatar switch, the program prewarm) still runs on the
//! `Scene::new` thread after the join.
//!
//! `D2R_LOAD_PARALLEL1177=0`: off (both loads run at their old place, one after the other).
//!
//! avatart0 (pretrans, ranked list row 2): the avatar load starts even earlier, at the start of the map path in
//! `main` (`start_early`), so it runs beside the map path instead of only beside the scene setup. On the fastest start
//! (hold 3) `Scene::new` waited 7.7 s for it. `Loads::start` takes the early thread when there is one. The monster
//! load stays at `Scene::new` (it reads the monster rules that `monsters::start` sets up on the map path).
//! `D2R_LOAD_EARLY1177=0`: the avatar load starts with `Scene::new`, as before (also off with `D2R_LOAD_PARALLEL1177=0`).

use std::path::Path;
use std::thread::JoinHandle;

use crate::map_avatar::Avatars;
use crate::map_cows::Cows;

use crate::load::{on, ENV};

type AvatarJob = JoinHandle<(Result<Avatars, String>, f64)>;
type CowJob = JoinHandle<(Option<Cows>, f64)>;

pub const EARLY_ENV: &str = "D2R_LOAD_EARLY1177";

fn early_on(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim() != "0")
}

/// The avatar thread started by `start_early`, and when (taken once by `Loads::start`).
static EARLY: std::sync::Mutex<Option<(AvatarJob, std::time::Instant)>> = std::sync::Mutex::new(None);

fn spawn_avatars(root: &Path) -> std::io::Result<AvatarJob> {
    let root = root.to_path_buf();
    std::thread::Builder::new().name("906 avatar load (load1177)".into()).spawn(move || {
        let t = std::time::Instant::now();
        (avatars_now(&root), t.elapsed().as_secs_f64())
    })
}

/// avatart0: starts the avatar load at the start of the map path (see the module text). Returns at once.
pub fn start_early(root: &Path, player_actor: bool) {
    if !player_actor || !on() || !early_on(std::env::var(EARLY_ENV).ok().as_deref()) {
        return;
    }
    match spawn_avatars(root) {
        Ok(job) => {
            *EARLY.lock().unwrap_or_else(|p| p.into_inner()) = Some((job, std::time::Instant::now()));
            println!("906 load: avatar load started with the map path ({EARLY_ENV}=0: with Scene::new)");
        }
        Err(e) => println!("906 load: early avatar thread refused ({e}); it starts with Scene::new"),
    }
}

fn avatars_now(root: &Path) -> Result<Avatars, String> {
    let mut src = d2r_assets::source::ExtractedFolder::new(root.join(".local/extracted")).map_err(|e| e.to_string())?;
    Avatars::load(&mut src).map_err(|e| e.to_string())
}

/// The two loads, started early (on) or not at all (off: `avatars` / `cows` load in place).
pub struct Loads {
    avatars: Option<AvatarJob>,
    cows: Option<CowJob>,
    t0: std::time::Instant,
}

impl Loads {
    /// Starts the loads that `Scene::new` will ask for (`player_actor` = the avatar and monster loads run at all).
    pub fn start(root: &Path, player_actor: bool) -> Self {
        let t0 = std::time::Instant::now();
        if !player_actor || !on() {
            if player_actor {
                println!("906 load: avatar and monster loads one after the other in Scene::new ({ENV}=0)");
            }
            return Self { avatars: None, cows: None, t0 };
        }
        // avatart0: the thread from `start_early` when the map path started one.
        let early = EARLY.lock().unwrap_or_else(|p| p.into_inner()).take();
        let early_s = early.as_ref().map(|(_, at)| at.elapsed().as_secs_f64());
        let spawn_avatars = match early {
            Some((job, _)) => Ok(job),
            None => spawn_avatars(root),
        };
        let spawn_cows = {
            let root = root.to_path_buf();
            std::thread::Builder::new().name("906 monster load (load1177)".into()).spawn(move || {
                let t = std::time::Instant::now();
                (super::scene_hooks::load_cows(&root), t.elapsed().as_secs_f64())
            })
        };
        // A refused thread start loads in place (named), as with the switch off.
        let avatars = spawn_avatars.map_err(|e| println!("906 load: avatar thread refused ({e}); loads in Scene::new")).ok();
        let cows = spawn_cows.map_err(|e| println!("906 load: monster thread refused ({e}); loads in Scene::new")).ok();
        match early_s {
            Some(e) => println!("906 load: avatar load running since the map path ({e:.1} s before Scene::new), monster load started beside the scene setup ({ENV}=0: one after the other; {EARLY_ENV}=0: avatars with Scene::new)"),
            None => println!("906 load1177: avatar and monster loads started beside the scene setup ({ENV}=0: one after the other)"),
        }
        Self { avatars, cows, t0 }
    }

    /// The avatar load's result: the thread's (joined here) or loaded now.
    pub fn avatars(&mut self, root: &Path) -> Result<Avatars, String> {
        match self.avatars.take() {
            Some(job) => {
                let waited = std::time::Instant::now();
                // A panic in the load is raised here, on the Scene::new thread, as before.
                let (r, own) = job.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
                println!("906 load: avatar load {own:.1} s on its thread, joined {:.1} s after Scene::new began (waited {:.1} s)", self.t0.elapsed().as_secs_f64(), waited.elapsed().as_secs_f64());
                r
            }
            None => avatars_now(root),
        }
    }

    /// The monster load's result: the thread's (joined here) or loaded now.
    pub fn cows(&mut self, root: &Path) -> Option<Cows> {
        match self.cows.take() {
            Some(job) => {
                let waited = std::time::Instant::now();
                let (c, own) = job.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
                println!("906 load: monster load {own:.1} s on its thread, joined {:.1} s after Scene::new began (waited {:.1} s)", self.t0.elapsed().as_secs_f64(), waited.elapsed().as_secs_f64());
                c
            }
            None => super::scene_hooks::load_cows(root),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn early_avatar_load_on_unless_zero() {
        assert!(super::early_on(None));
        assert!(super::early_on(Some("1")));
        assert!(!super::early_on(Some(" 0")));
    }
}
