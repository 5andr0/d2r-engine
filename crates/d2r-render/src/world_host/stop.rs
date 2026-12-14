//! Graceful stop request for capped runners.
//!
//! A forced kill of a viewer with live D3D12 devices left a process that never exited (one thread
//! in a kernel wait, device memory held) and later device creations hung. Runners therefore ask the
//! viewer to stop: `--stop-file <path>` (or env `D2R_STOP_FILE`; the option wins). A watcher thread
//! checks for the file every [`POLL_MS`]; the frame loops and the start-up stage boundaries act on
//! it and leave through the normal teardown (reports, scene drain, producer threads joined, devices
//! dropped), with exit code [`STOP_EXIT`]. A stage blocked inside a driver call sees the request
//! only when that call returns. AUTHORED host behaviour.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// Exit code of a viewer that stopped on request.
pub const STOP_EXIT: i32 = 75;
/// Watcher poll interval.
pub const POLL_MS: u64 = 250;

static REQUESTED: AtomicBool = AtomicBool::new(false);
static NOTED: AtomicBool = AtomicBool::new(false);
static PATH: OnceLock<PathBuf> = OnceLock::new();
/// start: a request made inside the process ([`request`]), with its reason.
static REASON: OnceLock<String> = OnceLock::new();

/// The stop file: the `--stop-file` option, else `D2R_STOP_FILE`, else none.
pub fn resolve(option: Option<&str>, env: Option<&str>) -> Option<PathBuf> {
    option.or(env).map(str::trim).filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// Starts the watcher (once). A file already present at start is a request too.
pub fn watch(path: PathBuf) {
    if PATH.set(path.clone()).is_err() {
        return;
    }
    println!("906 stop file {} (graceful stop request, polled every {POLL_MS} ms, exit code {STOP_EXIT})", path.display());
    let _ = std::thread::Builder::new().name("906-stop-watch".into()).spawn(move || loop {
        if path.exists() {
            REQUESTED.store(true, Ordering::SeqCst);
            d2r_assets::stop::request(); // start: library loops (catalogue, pairs, seed) see it too
            break;
        }
        std::thread::sleep(Duration::from_millis(POLL_MS));
    });
}

/// start: a stop request from inside the process (the window closed during the start-up):
/// the same path as the stop file.
pub fn request(reason: &str) {
    let _ = REASON.set(reason.to_string());
    REQUESTED.store(true, Ordering::SeqCst);
    d2r_assets::stop::request();
    println!("906 STOP request (start): {reason}");
}

/// A stop was requested.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// [`requested`]; the first time it is acted on, one console line names where.
pub fn at(place: &str) -> bool {
    if !requested() {
        return false;
    }
    if !NOTED.swap(true, Ordering::SeqCst) {
        let p = match (REASON.get(), PATH.get()) {
            (Some(r), _) => r.clone(),
            (None, Some(p)) => format!("stop file {}", p.display()),
            (None, None) => "stop file ?".to_string(),
        };
        println!("906 STOP requested ({p}) at {place}; exiting cleanly");
    }
    true
}

/// start (root 02:43): the error a start-up stage returns when it acted on a stop request
/// (`Scene::new` between and inside its items). `main` maps it to the normal stop exit.
#[derive(Debug)]
pub struct Stopped(pub String);
impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "stop requested at {}", self.0)
    }
}
impl std::error::Error for Stopped {}

/// start: `Err(Stopped)` once a stop was requested ([`at`] prints the one line).
pub fn check(place: &str) -> Result<(), Stopped> {
    if at(place) { Err(Stopped(place.to_string())) } else { Ok(()) }
}

/// start: the error is a [`Stopped`] (a stage acted on a stop request).
pub fn is_stopped(e: &(dyn std::error::Error + 'static)) -> bool {
    e.downcast_ref::<Stopped>().is_some()
}

/// `code`, or [`STOP_EXIT`] after a stop request.
pub fn exit_code(code: i32) -> i32 {
    if requested() { STOP_EXIT } else { code }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_wins_over_env_and_blank_is_none() {
        assert_eq!(resolve(Some("a.stop"), Some("b.stop")), Some(PathBuf::from("a.stop")));
        assert_eq!(resolve(None, Some("b.stop")), Some(PathBuf::from("b.stop")));
        assert_eq!(resolve(None, Some("  ")), None);
        assert_eq!(resolve(None, None), None);
    }

    #[test]
    fn stopped_is_recognised_through_any() {
        let e: Box<dyn std::error::Error> = Box::new(Stopped("Scene::new: particles".into()));
        assert!(is_stopped(e.as_ref()));
        let other: Box<dyn std::error::Error> = "plain".into();
        assert!(!is_stopped(other.as_ref()));
        assert_eq!(e.to_string(), "stop requested at Scene::new: particles");
    }
}
