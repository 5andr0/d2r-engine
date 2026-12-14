//! Test-only allocation probe; never linked into the production library.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};
thread_local! {
    static ENABLED:Cell<bool>=const {Cell::new(false)};
    static COUNTS:Cell<(usize,usize)>=const {Cell::new((0,0))};
}
struct Probe;
#[global_allocator]
static ALLOCATOR: Probe = Probe;
// Delegates unchanged pointers/layouts to System. The thread-local counter has
// const initialization and allocates nothing; only this test thread is counted.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ENABLED.with(|on| {
            if on.get() {
                COUNTS.with(|c| {
                    let (a, d) = c.get();
                    c.set((a + 1, d));
                })
            }
        });
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        ENABLED.with(|on| {
            if on.get() {
                COUNTS.with(|c| {
                    let (a, d) = c.get();
                    c.set((a, d + 1));
                })
            }
        });
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ENABLED.with(|on| {
            if on.get() {
                COUNTS.with(|c| {
                    let (a, d) = c.get();
                    c.set((a + 1, d + 1));
                })
            }
        });
        unsafe { System.realloc(p, l, n) }
    }
}
pub(crate) fn measure(f: impl FnOnce()) -> (usize, usize) {
    COUNTS.with(|c| c.set((0, 0)));
    ENABLED.with(|on| on.set(true));
    f();
    ENABLED.with(|on| on.set(false));
    COUNTS.with(Cell::get)
}
