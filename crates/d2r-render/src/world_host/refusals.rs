//! B10b: per-item refusals of the play session.
//!
//! A frame input that fails for one item (one window's bind, one effect draw, the player actor, the
//! PPR pass, the hair pass) refuses that item for the frame instead of ending the session (root
//! decision B10b, agent; human visual approval: none). Never silent: one console line per episode
//! and a counter in the play report (PLAY.json "refusals_b10b"). An episode of a (site, item)
//! starts at a refused frame whose previous frame did not refuse it; `refuse` returns whether it
//! printed. Device errors, handle checks, producer death, allocation failures and invariants are NOT
//! routed here: they stay FATAL.
//!
//! The source game's behaviour for these inputs is UNRESOLVED; this is AUTHORED host handling.

use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
struct Site {
    frames: u64,
    episodes: u64,
    first_frame: Option<u64>,
    last_frame: u64,
    last_reason: String,
    /// Items refused in `last_frame` (episode bookkeeping).
    items_last: BTreeMap<String, u64>,
}

#[derive(Debug, Default)]
pub struct Refusals {
    sites: BTreeMap<&'static str, Site>,
}

impl Refusals {
    /// Refuses `item` at `site` for `frame` (counted). Prints one line when this starts an episode.
    pub fn refuse(&mut self, site: &'static str, item: &str, frame: u64, reason: &dyn std::fmt::Display) -> bool {
        let s = self.sites.entry(site).or_default();
        let reason = reason.to_string();
        s.frames += 1;
        s.first_frame.get_or_insert(frame);
        s.last_frame = frame;
        let continued = s.items_last.get(item).is_some_and(|f| *f + 1 >= frame);
        s.items_last.insert(item.to_owned(), frame);
        s.last_reason = reason.clone();
        if continued {
            return false;
        }
        s.episodes += 1;
        println!("906 REFUSED {site} {item} from frame {frame} (B10b per-item refusal, episode {}; AUTHORED host handling, source behaviour UNRESOLVED): {reason}", s.episodes);
        true
    }
    /// Adds `n` refusals counted elsewhere (e.g. the particle renderer's own per-draw episodes).
    pub fn count(&mut self, site: &'static str, n: u64, episodes_total: u64, frame: u64) {
        if n == 0 && episodes_total == 0 {
            return;
        }
        let s = self.sites.entry(site).or_default();
        s.frames += n;
        s.episodes = episodes_total;
        if n > 0 {
            s.first_frame.get_or_insert(frame);
            s.last_frame = frame;
        }
    }
    pub fn total(&self) -> u64 {
        self.sites.values().map(|s| s.frames).sum()
    }
    pub fn receipt(&self) -> Value {
        let sites: serde_json::Map<String, Value> = self
            .sites
            .iter()
            .map(|(k, s)| ((*k).to_owned(), json!({"refused":s.frames,"episodes":s.episodes,"first_frame":s.first_frame,"last_frame":s.last_frame,"last_reason":s.last_reason,"items":s.items_last.len()})))
            .collect();
        json!({"rule":"B10b per-item refusal (AUTHORED host handling; source behaviour UNRESOLVED); FATAL kept for device errors, handle checks, producer death, allocation and invariants","total":self.total(),"sites":sites})
    }
}

#[cfg(test)]
mod tests {
    use super::Refusals;
    #[test]
    fn one_line_per_episode() {
        let mut r = Refusals::default();
        assert!(r.refuse("bind", "w1", 10, &"x"));
        assert!(!r.refuse("bind", "w1", 11, &"x"));
        assert!(r.refuse("bind", "w2", 11, &"y"));
        assert!(!r.refuse("bind", "w1", 12, &"x"));
        assert!(r.refuse("bind", "w1", 20, &"x"), "gap = new episode");
        let v = r.receipt();
        assert_eq!(v["sites"]["bind"]["refused"], 5);
        assert_eq!(v["sites"]["bind"]["episodes"], 3);
        assert_eq!(r.total(), 5);
    }
}
