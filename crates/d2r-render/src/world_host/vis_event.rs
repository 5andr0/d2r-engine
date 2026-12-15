//! Host side of the visual event layer (`crate::map_vis_event`).
//!
//! HOST POLICY (the game-side triggers are not ported):
//! - `--vis-event <DenOfEvil|DiabloAppeared|TaintedSun|Desecrated>` starts that event at the
//!   first frame, already faded in. Default: no event (a normal level with its day/night cycle).
//! - Key T starts / stops `Desecrated` (the Terror Zone look) with the original 3.5 s fade.
//! - `D2R_NIGHT=0` turns the layer off.
//! - `D2R_NIGHT_PLAN` (test input): `frame:action;...` with actions `clock=<slot>,<frac>`,
//!   `event=<name>[,instant]` and `stop=<name>[,instant]`, applied before the environment update
//!   of that scene clock frame (script frame; nothing is applied while the scene clock is held
//!   during the headless load). Example: `60:clock=night,0.5;120:event=desecrated,instant;180:clock=day,0.5`.
use d2r_map::environment::{GameClock, TimeOfDay};
use d2r_map::vis_event::VisEvent;
use crate::map_environment::MapEnvironment;
use crate::map_vis_event::VisEventLayer;
use std::sync::{Mutex, OnceLock};

pub const VK_TOGGLE: usize = 0x54; // T
pub const PLAN: &str = "D2R_NIGHT_PLAN";

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Clock(TimeOfDay, f64),
    Start(VisEvent, bool),
    Stop(VisEvent, bool),
}
struct Host {
    start: Option<VisEvent>,
    plan: Vec<(u64, Action)>,
    /// Plan steps already applied (the plan is sorted by frame).
    next: usize,
    started: bool,
    /// Live gameplay requests (`(start, event, instant)`) queued from connected quest/environment updates.
    live: Vec<(bool, VisEvent, bool)>,
}
fn host() -> &'static Mutex<Host> {
    static H: OnceLock<Mutex<Host>> = OnceLock::new();
    H.get_or_init(|| {
        let mut plan = match std::env::var(PLAN) {
            Ok(s) if !s.is_empty() => parse_plan(&s).unwrap_or_else(|e| {
                eprintln!("night: {PLAN} ignored: {e}");
                vec![]
            }),
            _ => vec![],
        };
        plan.sort_by_key(|(f, _)| *f);
        Mutex::new(Host { start: None, plan, next: 0, started: false, live: Vec::new() })
    })
}

/// Queue a live gameplay visual event start (`DenOfEvil`, `TaintedSun`, `DiabloAppeared`, `Desecrated`).
pub fn request_start(event: VisEvent, instant: bool) {
    if let Ok(mut h) = host().lock() {
        h.live.push((true, event, instant));
    }
}

/// Queue a live gameplay visual event stop (smooth fade out unless `instant`).
pub fn request_stop(event: VisEvent, instant: bool) {
    if let Ok(mut h) = host().lock() {
        h.live.push((false, event, instant));
    }
}

/// Discard queued live visual event requests (e.g. on act reload).
pub fn clear_live() {
    if let Ok(mut h) = host().lock() {
        h.live.clear();
    }
}
fn event(s: &str) -> Result<VisEvent, String> {
    VisEvent::parse(s).ok_or_else(|| format!("visual event {s}: one of DenOfEvil, DiabloAppeared, TaintedSun, Desecrated"))
}
pub fn parse_plan(s: &str) -> Result<Vec<(u64, Action)>, String> {
    let mut out = vec![];
    for step in s.split(';').filter(|p| !p.trim().is_empty()) {
        let (frame, action) = step.trim().split_once(':').ok_or_else(|| format!("plan step {step}: frame:action"))?;
        let frame: u64 = frame.parse().map_err(|_| format!("plan step {step}: frame number"))?;
        let (kind, value) = action.split_once('=').ok_or_else(|| format!("plan step {step}: action=value"))?;
        let (head, tail) = value.split_once(',').unwrap_or((value, ""));
        out.push((frame, match kind {
            "clock" => {
                let frac: f64 = tail.parse().map_err(|_| format!("plan step {step}: clock=slot,frac"))?;
                Action::Clock(TimeOfDay::parse(head).map_err(|e| format!("plan step {step}: {e:?}"))?, frac)
            }
            "event" | "stop" if tail.is_empty() || tail == "instant" => {
                if kind == "event" { Action::Start(event(head)?, tail == "instant") } else { Action::Stop(event(head)?, tail == "instant") }
            }
            _ => return Err(format!("plan step {step}: clock=slot,frac | event=name[,instant] | stop=name[,instant]")),
        }));
    }
    Ok(out)
}

/// `--vis-event <name>`.
pub fn arg(value: &str) -> Result<(), String> {
    host().lock().unwrap().start = Some(event(value)?);
    Ok(())
}

/// Scene hook, before each environment update: the `--vis-event` start at the first call and
/// the test plan steps due at `clock` (the scene clock frame; None while the scene clock is held
/// during the headless load, where the day clock is reset every frame).
pub fn before_update(env: &mut MapEnvironment, clock: Option<u64>) {
    let mut h = host().lock().unwrap();
    if !h.started {
        h.started = true;
        if env.vis_event.disabled() {
            println!("906 night: visual event layer OFF (D2R_NIGHT=0)");
        } else if let Some(e) = h.start {
            let ok = env.vis_event.start(e, true);
            println!("906 night: --vis-event {}: {} (HOST POLICY trigger; the profile replaces the day/night blend)", e.key(), if ok { "started, faded in" } else { "NOT started (event map or profile missing)" });
        }
    }
    if !h.live.is_empty() {
        let requests = std::mem::take(&mut h.live);
        if !env.vis_event.disabled() {
            for (start, e, instant) in requests {
                if start {
                    env.vis_event.start(e, instant);
                } else {
                    env.vis_event.stop(e, instant);
                }
            }
        }
    }
    let Some(clock) = clock else { return };
    while h.next < h.plan.len() && h.plan[h.next].0 <= clock {
        let action = h.plan[h.next].1.clone();
        h.next += 1;
        match &action {
            Action::Clock(t, frac) => env.clock = GameClock::at(*t, *frac),
            Action::Start(e, instant) => {
                env.vis_event.start(*e, *instant);
            }
            Action::Stop(e, instant) => {
                env.vis_event.stop(*e, *instant);
            }
        }
        println!("906 night plan scene frame {clock}: {action:?}");
    }
}

/// Key T: Terror Zone look on / off with the original fade.
pub fn key(layer: &mut VisEventLayer, frame: u64) {
    if layer.disabled() {
        println!("906 night: key T ignored, visual event layer OFF (D2R_NIGHT=0)");
        return;
    }
    let on = layer.toggle(VisEvent::Desecrated);
    let fade = layer.map.as_ref().and_then(|m| m.events.get(&VisEvent::Desecrated)).map(|d| if on { d.in_seconds } else { d.out_seconds });
    match (on, layer.state.slot, fade) {
        (true, Some(_), Some(s)) => println!("906 night: key T at frame {frame}: Terror Zone look (Desecrated) ON, fade {s} s; the day/night cycle is replaced while it is on"),
        (false, _, Some(s)) => println!("906 night: key T at frame {frame}: Terror Zone look (Desecrated) OFF, fade {s} s; back to the day/night cycle"),
        _ => println!("906 night: key T at frame {frame}: Desecrated is unavailable (event map or profile not loaded)"),
    }
}

/// HUD: the event while it is in the blend (appended to the TIME line by the host).
pub fn hud(layer: &VisEventLayer) -> Option<String> {
    layer.hud_line().map(|l| format!("  {}", l.to_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plan_parses_clock_and_event_steps() {
        let p = parse_plan("60:clock=night,0.5; 120:event=desecrated,instant;180:stop=Desecrated;").unwrap();
        assert_eq!(p, vec![(60, Action::Clock(TimeOfDay::Night, 0.5)), (120, Action::Start(VisEvent::Desecrated, true)), (180, Action::Stop(VisEvent::Desecrated, false))]);
        assert!(parse_plan("x:clock=day,0").is_err());
        assert!(parse_plan("1:event=rain").is_err());
        assert!(parse_plan("1:clock=day").is_err());
        assert!(parse_plan("1:event=desecrated,now").is_err());
    }
}
