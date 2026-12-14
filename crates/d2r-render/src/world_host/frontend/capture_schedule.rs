//! Lobby redraw policy. The UI presents independently of the capture cadence.

use std::time::{Duration, Instant};

pub(super) const VIEW_COUNT: usize = 9;
const MAIN_INTERVAL: Duration = Duration::from_millis(33);
const MEMBER_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub slot: usize,
    pub revision: u64,
    pub size: [u32; 2],
}

#[derive(Clone, Copy)]
struct Capture {
    request: Request,
    at: Instant,
}

#[derive(Default)]
pub(super) struct Schedule {
    captured: [Option<Capture>; VIEW_COUNT],
    next_member: usize,
    last_was_main: bool,
}

impl Schedule {
    /// Invalidate absent or replaced portraits before planning any work. Size changes can use the
    /// last image of the same actor at the new rect until the view gets another render.
    pub fn next(&mut self, now: Instant, requests: &[Option<Request>; VIEW_COUNT]) -> Option<usize> {
        for (cached, wanted) in self.captured.iter_mut().zip(requests) {
            if cached.is_some_and(|c| !wanted.is_some_and(|w| (w.slot, w.revision) == (c.request.slot, c.request.revision))) {
                *cached = None;
            }
        }
        let due = |view: usize, interval| {
            requests[view].is_some_and(|w| {
                self.captured[view].is_none_or(|c| w.size != c.request.size || now.duration_since(c.at) >= interval)
            })
        };
        let members = VIEW_COUNT - 1;
        let member = (0..members)
            .map(|offset| (self.next_member + offset) % members + 1)
            .find(|&view| due(view, MEMBER_INTERVAL));
        // A new main portrait has priority. Once shown, alternate with ready members even when
        // redraws are slow enough that the main is due every time.
        let view = if due(0, MAIN_INTERVAL) && (!self.last_was_main || member.is_none()) {
            0
        } else {
            member?
        };
        self.last_was_main = view == 0;
        if view != 0 {
            self.next_member = view % members;
        }
        Some(view)
    }

    pub fn visible(&self, view: usize) -> bool {
        self.captured[view].is_some()
    }

    pub fn invalidate(&mut self, view: usize) {
        if let Some(capture) = self.captured.get_mut(view) {
            *capture = None;
        }
    }

    pub fn complete(&mut self, view: usize, request: Request, at: Instant) {
        self.captured[view] = Some(Capture { request, at });
    }
}

/// The same actor can be rendered at any cadence. None means its first pose at the authored placement.
#[derive(Default)]
pub(super) struct CaptureClock(Option<Instant>);

impl CaptureClock {
    pub fn step(&mut self, now: Instant) -> Option<f32> {
        self.0.replace(now).map(|last| now.duration_since(last).as_secs_f32())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster(count: usize) -> [Option<Request>; VIEW_COUNT] {
        std::array::from_fn(|slot| (slot < count).then_some(Request { slot, revision: 0, size: [233, 263] }))
    }

    fn update(schedule: &mut Schedule, wanted: &[Option<Request>; VIEW_COUNT], now: Instant) -> Option<usize> {
        let view = schedule.next(now, wanted)?;
        schedule.complete(view, wanted[view].unwrap(), now);
        Some(view)
    }

    #[test]
    fn one_portrait_skips_redraws_between_capture_updates() {
        let mut schedule = Schedule::default();
        let wanted = roster(1);
        let start = Instant::now();
        assert_eq!(update(&mut schedule, &wanted, start), Some(0));
        assert_eq!(update(&mut schedule, &wanted, start + Duration::from_millis(16)), None);
        assert!(schedule.visible(0));
        assert_eq!(update(&mut schedule, &wanted, start + MAIN_INTERVAL), Some(0));
    }

    #[test]
    fn nine_portraits_share_redraws_even_when_the_main_is_always_due() {
        let mut schedule = Schedule::default();
        let wanted = roster(VIEW_COUNT);
        let start = Instant::now();
        let views: Vec<_> = (0..17)
            .map(|i| update(&mut schedule, &wanted, start + Duration::from_millis(50 * i)).unwrap())
            .collect();
        assert_eq!(views, [0, 1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0]);
        assert!((0..VIEW_COUNT).all(|view| schedule.visible(view)));
    }

    #[test]
    fn resize_keeps_current_actors_but_removal_and_replacement_hide_stale_images() {
        let mut schedule = Schedule::default();
        let mut wanted = roster(3);
        let now = Instant::now();
        for view in 0..3 {
            assert_eq!(update(&mut schedule, &wanted, now), Some(view));
        }
        wanted[0].as_mut().unwrap().size = [488, 550];
        wanted[1] = None;
        wanted[2].as_mut().unwrap().revision += 1;
        assert_eq!(schedule.next(now, &wanted), Some(0));
        assert!(schedule.visible(0), "the current main can scale during resize");
        assert!(!schedule.visible(1), "a departed member is hidden immediately");
        assert!(!schedule.visible(2), "a replaced actor reusing a slot is hidden immediately");
        schedule.complete(0, wanted[0].unwrap(), now);
        assert_eq!(update(&mut schedule, &wanted, now), Some(2));
        assert!(schedule.visible(2));
        assert_eq!(update(&mut schedule, &wanted, now), None);
    }

    #[test]
    fn a_failed_main_capture_leaves_room_for_members_and_retries() {
        let mut schedule = Schedule::default();
        let wanted = roster(2);
        let now = Instant::now();
        assert_eq!(schedule.next(now, &wanted), Some(0));
        assert!(!schedule.visible(0));
        assert_eq!(update(&mut schedule, &wanted, now), Some(1));
        assert_eq!(update(&mut schedule, &wanted, now), Some(0));
        assert!(schedule.visible(0));
    }

    #[test]
    fn same_look_can_step_two_independent_clocks_after_skipped_redraws() {
        let mut first = CaptureClock::default();
        let mut second = CaptureClock::default();
        let start = Instant::now();
        assert_eq!(first.step(start), None);
        assert_eq!(second.step(start + Duration::from_millis(40)), None);
        assert_eq!(first.step(start + Duration::from_millis(150)), Some(0.15));
        let now = start + Duration::from_millis(200);
        assert_eq!(second.step(now), Some(0.16));
        assert_eq!(first.step(now), Some(0.05));
    }
}
