use std::cell::Cell;

/// Optional facts from the owner of the synchronous ground pick. Coordinates
/// tagged as confirmed must come from the same client snapshot as the press.
#[derive(Clone, Copy, serde::Serialize)]
pub struct Press {
    pub ground_edge: u64,
    pub original_pixel: [f32; 2],
    pub window_extent: [u32; 2],
    pub window_frame: u64,
    pub confirmed_room: Option<Room>,
    pub confirmed_origin_act: Option<[u16; 2]>,
    pub route_origin_act: Option<[u16; 2]>,
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct Room {
    pub level: u8,
    pub tile: [u16; 2],
}

thread_local! { static PRESS: Cell<Option<Press>> = const { Cell::new(None) }; }

/// Wrap exactly one existing walk-target call for a dequeued edge.
pub fn with_press<T>(press: Press, pick: impl FnOnce() -> T) -> T {
    struct Restore(Option<Press>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PRESS.set(self.0);
        }
    }
    let _restore = Restore(PRESS.replace(Some(press)));
    pick()
}

pub(super) fn current() -> Option<Press> {
    PRESS.get()
}
