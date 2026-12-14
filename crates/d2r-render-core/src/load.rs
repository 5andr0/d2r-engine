//! load (pretrans): independent start-up loads at the same time.
//!
//! [`each_in_order`] runs one closure per item on up to half the logical processors (1 to 8) and returns the results
//! in item order, so a caller that used a `for` loop gets the same values in the same order. Each item runs once.
//! `D2R_LOAD_PARALLEL1177=0`: one after another on the calling thread (the former loop).

use std::sync::Mutex;

pub const ENV: &str = "D2R_LOAD_PARALLEL1177";

/// On unless `D2R_LOAD_PARALLEL1177=0`.
pub fn on() -> bool {
    std::env::var_os(ENV).is_none_or(|v| v != "0")
}

/// Half the logical processors, 1 to 8 (the same width as the translator prefetch).
pub fn width() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8)
}

/// `items.iter().map(f).collect()`, with the calls spread over up to [`width`] threads when [`on`].
pub fn each_in_order<I: Sync, R: Send>(items: &[I], f: impl Fn(&I) -> R + Sync) -> Vec<R> {
    each_in_order_with(on(), width(), items, f)
}

fn each_in_order_with<I: Sync, R: Send>(on: bool, width: usize, items: &[I], f: impl Fn(&I) -> R + Sync) -> Vec<R> {
    let width = width.min(items.len());
    if !on || width <= 1 {
        return items.iter().map(f).collect();
    }
    let next = Mutex::new(0usize);
    let out: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..width {
            s.spawn(|| loop {
                let i = {
                    let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                    let i = *n;
                    *n += 1;
                    i
                };
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                *out[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            });
        }
    });
    out.into_iter().map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()).expect("load1177: every item ran")).collect()
}

#[cfg(test)]
mod tests {
    use super::each_in_order_with;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn results_keep_the_item_order_and_items_run_at_once() {
        let items: Vec<u64> = (0..8).collect();
        let live = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let r = each_in_order_with(true, 4, &items, |&i| {
            let n = live.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30 + (7 - i) * 5));
            live.fetch_sub(1, Ordering::SeqCst);
            i * 10
        });
        assert_eq!(r, (0..8).map(|i| i * 10).collect::<Vec<_>>());
        let p = peak.load(Ordering::SeqCst);
        assert!((2..=4).contains(&p), "peak {p}");
    }

    #[test]
    fn off_runs_on_the_calling_thread_in_order() {
        let me = std::thread::current().id();
        let seen = std::sync::Mutex::new(vec![]);
        let r = each_in_order_with(false, 8, &[3, 1, 2], |&i| {
            assert_eq!(std::thread::current().id(), me);
            seen.lock().unwrap().push(i);
            i
        });
        assert_eq!(r, vec![3, 1, 2]);
        assert_eq!(*seen.lock().unwrap(), vec![3, 1, 2]);
    }

    #[test]
    fn each_item_runs_once() {
        let items: Vec<usize> = (0..50).collect();
        let count = AtomicUsize::new(0);
        let r = each_in_order_with(true, 8, &items, |&i| {
            count.fetch_add(1, Ordering::SeqCst);
            i
        });
        assert_eq!(count.load(Ordering::SeqCst), 50);
        assert_eq!(r, items);
    }
}
