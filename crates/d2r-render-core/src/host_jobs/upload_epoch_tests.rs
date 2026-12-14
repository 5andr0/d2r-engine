//! The retirement check against wgpu's poll order: a poll takes the finished submissions' closures while it holds
//! the device and runs them after it has released it, so a second poller can find nothing left to take while the
//! receipt it waits for has not run yet.
use super::*;
use std::sync::Barrier;

type Closure = Box<dyn FnOnce() + Send>;

/// The device side of the model: closures of finished submissions, taken by one poll and run by that poll.
#[derive(Default)]
struct Finished(Mutex<Vec<Closure>>);
impl Finished {
    fn register(&self, closure: Closure) {
        self.0.lock().unwrap().push(closure);
    }
    fn take(&self) -> Vec<Closure> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
    fn poll(&self) {
        for closure in self.take() { closure(); }
    }
}

fn owner() -> (Arc<Epoch>, Owner) {
    let epoch = Arc::new(Epoch::default());
    (epoch.clone(), Owner(Some(epoch)))
}

/// One submit with its work-done receipt, as the store's copy path registers it.
fn submit(owner: &Owner, device: &Finished) {
    let call = owner.enter().unwrap();
    let receipt = call.callback();
    device.register(Box::new(move || receipt.complete()));
}

#[test]
fn receipt_run_by_a_concurrent_poller_after_the_wait_is_confirmed() {
    let (epoch, owner) = owner();
    let device = Arc::new(Finished::default());
    submit(&owner, &device);
    epoch.seal();
    epoch.wait_for_calls();
    // The other poller takes the receipt first and runs it only after the retiring thread's poll has returned.
    let taken = Arc::new(Barrier::new(2));
    let checked = Arc::new(Barrier::new(2));
    let other = {
        let (device, taken, checked) = (device.clone(), taken.clone(), checked.clone());
        std::thread::spawn(move || {
            let closures = device.take();
            taken.wait();
            checked.wait();
            std::thread::sleep(Duration::from_millis(50));
            for closure in closures { closure(); }
        })
    };
    taken.wait();
    device.poll();
    assert_eq!(epoch.lock().callbacks, 1, "the model must reproduce the open receipt after the retiring poll");
    checked.wait();
    assert_eq!(epoch.after_poll_within(Duration::from_secs(5)), Ok(()));
    other.join().unwrap();
}

#[test]
fn the_former_immediate_check_reports_the_same_order_as_a_fault() {
    let (epoch, owner) = owner();
    let device = Finished::default();
    submit(&owner, &device);
    epoch.seal();
    epoch.wait_for_calls();
    let closures = device.take();
    device.poll();
    let error = epoch.after_poll_within(Duration::ZERO).unwrap_err();
    assert!(error.starts_with("1 outgoing upload callbacks unconfirmed"), "{error}");
    for closure in closures { closure(); }
}

#[test]
fn a_dropped_receipt_is_still_reported_after_the_bound() {
    let (epoch, owner) = owner();
    let device = Finished::default();
    submit(&owner, &device);
    epoch.seal();
    epoch.wait_for_calls();
    drop(device.take());
    let start = Instant::now();
    let error = epoch.after_poll_within(Duration::from_millis(100)).unwrap_err();
    assert!(start.elapsed() >= Duration::from_millis(100));
    assert!(error.starts_with("1 outgoing upload callbacks unconfirmed"), "{error}");
}

#[test]
fn receipts_run_by_the_retiring_poll_need_no_wait() {
    let (epoch, owner) = owner();
    let device = Finished::default();
    for _ in 0..3 { submit(&owner, &device); }
    epoch.seal();
    epoch.wait_for_calls();
    device.poll();
    let start = Instant::now();
    assert_eq!(epoch.after_poll_within(Duration::from_secs(5)), Ok(()));
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn an_unsealed_epoch_is_reported_without_waiting_for_its_receipts() {
    let (epoch, owner) = owner();
    let device = Finished::default();
    submit(&owner, &device);
    let start = Instant::now();
    let error = epoch.after_poll_within(Duration::from_secs(5)).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(error.contains("upload admission still active") && error.contains("1 outgoing upload callbacks"), "{error}");
    device.poll();
}

#[test]
fn a_failed_health_check_is_still_reported_after_settled_receipts() {
    let (epoch, owner) = owner();
    owner.watch(|| Err("store poll failed".into())).unwrap();
    let device = Finished::default();
    submit(&owner, &device);
    epoch.seal();
    epoch.wait_for_calls();
    device.poll();
    assert_eq!(epoch.after_poll_within(Duration::from_secs(5)), Err("store poll failed".into()));
}
