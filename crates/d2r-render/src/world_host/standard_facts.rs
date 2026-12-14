//! The Standard facts of prepared windows (source check and caster bounds) run on a small pool of
//! threads instead of one (AUTHORED host scheduling; the checks and their results are unchanged).
//!
//! Measured (live, release, recorder scene `arcane-reveal`): one `906 standard facts` job costs about 1 ms per window
//! model, of which `map_standard::check_standard_source` is only about 0.05 ms (25 to 115 ms for 500 to 1100
//! models); the rest is inferred to be `map_shadows::caster_bounds`, which reads and decodes every model's vertices
//! (HYPOTHESIS, not timed on its own). Arcane Sanctuary (level 74) opens with six windows of 230 to 1130 models; on
//! the one thread their facts arrived 0.4 to 1.0 s apart, so the first reveal (`reveal`, which waits for the
//! Standard models of every on-screen window) came about 2 s after the spawn gate opened, on every visit (Lut Gholein
//! about 1 s). Each window's job is independent: [`threads`] workers take the windows from the one queue, and each
//! result is delivered as it finishes (the frame thread matches it to its window as before).
//!
//! `D2R_STANDARD_FACTS=N`: N threads (1 = the former single thread).

/// The switch (module note).
pub const ENV: &str = "D2R_STANDARD_FACTS";
/// AUTHORED: at most this many facts threads (Arcane opens with six windows on screen).
pub const MAX_THREADS: usize = 4;

/// The facts threads for `cores` logical processors and the switch value `env`.
pub fn threads_for(cores: usize, env: Option<&str>) -> usize {
    match env.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) => n.clamp(1, 16),
        // A quarter of the processors: the open also runs the producer, the extra facts, the binder and the cast stream.
        None => (cores / 4).clamp(1, MAX_THREADS),
    }
}

/// The facts threads of this process (module note).
pub fn threads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let n = threads_for(cores, std::env::var(ENV).ok().as_deref());
        println!("906 standard facts: {n} thread(s) check the Standard source of prepared windows ({cores} processors; {ENV}=1: one thread)");
        n
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_pool_size_follows_the_processors_and_the_switch() {
        assert_eq!(threads_for(16, None), 4);
        assert_eq!(threads_for(32, None), MAX_THREADS);
        assert_eq!(threads_for(8, None), 2);
        assert_eq!(threads_for(2, None), 1);
        assert_eq!(threads_for(16, Some("1")), 1, "the former single thread");
        assert_eq!(threads_for(16, Some(" 6 ")), 6);
        assert_eq!(threads_for(16, Some("0")), 1);
        assert_eq!(threads_for(16, Some("x")), 4);
    }

    /// The pool's queue discipline (as in `scene.rs`): workers share one receiver; every item is taken exactly once and
    /// every worker ends when the sender closes.
    #[test]
    fn the_pool_takes_every_window_once_and_ends_with_the_queue() {
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (rx, done_tx) = (rx.clone(), done_tx.clone());
                std::thread::spawn(move || loop {
                    let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(n) = job else { break };
                    std::thread::sleep(std::time::Duration::from_millis(u64::from(n % 3)));
                    if done_tx.send(n).is_err() {
                        break;
                    }
                })
            })
            .collect();
        drop(done_tx);
        for n in 0..64 {
            tx.send(n).unwrap();
        }
        drop(tx);
        for w in workers {
            w.join().unwrap();
        }
        let mut got: Vec<u32> = done_rx.iter().collect();
        got.sort();
        assert_eq!(got, (0..64).collect::<Vec<_>>());
    }
}
