//! Resist Cold and Resist Lightning use effective rank for resistance and invested rank for the cap.
use super::{int, selected_aura, transformed_melee::diminishing_stat};
use crate::map_player_hit::ElemPart;
use std::collections::BTreeMap;
use std::sync::{
    RwLock,
    atomic::{AtomicBool, Ordering},
};

const IDS: [u32; 2] = [105, 110];
type Row = BTreeMap<String, String>;

#[derive(Clone, Copy)]
pub(crate) struct Rule {
    slot: usize,
    resistance: [i32; 2],
    hard_limit: i32,
    pub(crate) radius: [i32; 2],
    pub(crate) period: u64,
}

impl Rule {
    fn read(id: u32, row: &Row) -> Option<Self> {
        let slot = IDS.iter().position(|&skill| skill == id)?;
        let (name, state, stat, passive) = [
            (
                "Resist Cold",
                "resistcold",
                "coldresist",
                "passive_resistcold",
            ),
            (
                "Resist Lightning",
                "resistlight",
                "lightresist",
                "passive_resistltng",
            ),
        ][slot];
        let hard = format!("skill('{name}'.blvl)");
        let half = format!("{hard}/2");
        let maximum = format!("max{stat}");
        if ![
            ("skill", name),
            ("charclass", "pal"),
            ("srvdofunc", "65"),
            ("aurafilter", "73731"),
            ("aurastate", state),
            ("auratargetstate", state),
            ("aurarangecalc", "ln12"),
            ("immediate", "1"),
            ("aurastat1", stat),
            ("aurastatcalc1", "dm34"),
            ("aurastat2", &maximum),
            ("aurastatcalc2", &hard),
            ("passivestate", passive),
            ("passivestat1", &maximum),
            ("passivecalc1", &half),
        ]
        .iter()
        .all(|&(key, expected)| row.get(key).is_some_and(|v| v == expected))
        {
            return None;
        }
        Some(Self {
            slot,
            resistance: [int(row, "Param3")?, int(row, "Param4")?],
            hard_limit: int(row, "maxlvl")?.max(0),
            radius: [int(row, "Param1")?, int(row, "Param2")?],
            period: int(row, "perdelay")?.max(5) as u64,
        })
    }

    fn bonus(self, rank: i32, invested: i32, active: bool) -> Bonus {
        let hard = invested.clamp(0, self.hard_limit);
        if active && rank > 0 {
            Bonus {
                resistance: diminishing_stat(rank, self.resistance),
                max_bonus: hard,
            }
        } else {
            Bonus {
                resistance: 0,
                max_bonus: hard / 2,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, PartialEq, Eq)]
struct Bonus {
    resistance: i32,
    max_bonus: i32,
}

impl Bonus {
    fn effective(self, base: i32) -> i32 {
        (base + self.resistance).clamp(-100, (75 + self.max_bonus).min(95))
    }
}

#[derive(Debug, Default, serde::Serialize)]
pub(crate) struct PlayerStats {
    cold: Bonus,
    lightning: Bonus,
}

impl PlayerStats {
    pub(crate) fn apply(&self, parts: &mut [ElemPart]) {
        for (element, bonus) in [("cold", self.cold), ("ltng", self.lightning)] {
            let resistance = bonus.effective(0); // No resistance equipment on the current player.
            if resistance == 0 {
                continue;
            }
            let mut matching = parts.iter_mut().filter(|p| p.etype == element);
            let Some(first) = matching.next() else {
                continue;
            };
            // D2DamageStrc has one damage field per element. Combine weapon and missile
            // contributions before percentage rounding, retaining all original RNG draws.
            for other in matching {
                first.dmg256 = first
                    .dmg256
                    .saturating_add(std::mem::take(&mut other.dmg256));
                first.len = first.len.saturating_add(std::mem::take(&mut other.len));
            }
            first.dmg256 = crate::map_units::apply_resist(first.dmg256, resistance);
            if element == "cold" {
                first.len =
                    d2r_game::missile_unit_hit::length_after_cold_resist(first.len, resistance);
            }
        }
    }
}

struct Book {
    rules: [Option<Rule>; 2],
    rank: i32,
}

impl Book {
    fn player(&self, selected: u32) -> PlayerStats {
        // The viewer supplies one skill rank and has no individual skill-point allocation.
        let [cold, lightning] = std::array::from_fn(|i| {
            self.rules[i].map_or(Bonus::default(), |r| {
                r.bonus(self.rank, self.rank, selected == IDS[i])
            })
        });
        PlayerStats { cold, lightning }
    }
}

static BOOK: RwLock<Book> = RwLock::new(Book {
    rules: [None; 2],
    rank: 0,
});
static PALADIN: AtomicBool = AtomicBool::new(false);

pub(super) fn install(skills: &[Row]) {
    let rules = IDS.map(|id| {
        let rule = skills
            .iter()
            .find(|r| int(r, "*Id") == Some(id as i32))
            .and_then(|r| Rule::read(id, r));
        if rule.is_none() {
            eprintln!("Paladin resistance {id}: unrecognized installed skill row");
        }
        rule
    });
    *BOOK.write().unwrap() = Book {
        rules,
        rank: crate::map_monsters::skill_level().0,
    };
}

pub fn set_paladin(active: bool) {
    PALADIN.store(active, Ordering::Relaxed);
}

/// The class-switch flag shared by the Paladin auras that change the player's own stats (CL1.skill-103 Thorns).
pub(crate) fn paladin() -> bool {
    PALADIN.load(Ordering::Relaxed)
}

pub(crate) fn rule(id: u32) -> Option<Rule> {
    let slot = IDS.iter().position(|&skill| skill == id)?;
    BOOK.read().unwrap().rules[slot]
}

pub(crate) fn player_stats() -> PlayerStats {
    if PALADIN.load(Ordering::Relaxed) {
        BOOK.read().unwrap().player(selected_aura())
    } else {
        PlayerStats::default()
    }
}

// Non-player recipients have separate timed stat lists for the two aura states.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Timed {
    generation: u64,
    frame: u64,
    until: u64,
    rank: i32,
    bonus: Bonus,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Recipient([Option<Timed>; 2]);

impl Recipient {
    pub(crate) fn refresh(
        &mut self,
        rule: Rule,
        rank: i32,
        generation: u64,
        frame: u64,
        until: u64,
    ) {
        let slot = &mut self.0[rule.slot];
        if slot.is_none_or(|s| {
            s.generation != generation || !(s.frame..s.until).contains(&frame) || s.rank <= rank
        }) {
            *slot = Some(Timed {
                generation,
                frame,
                until,
                rank,
                bonus: rule.bonus(rank, rank, true),
            });
        }
    }

    pub(crate) fn apply(&self, mut values: [i32; 6], generation: u64, frame: u64) -> [i32; 6] {
        for (channel, state) in [4, 3].into_iter().zip(self.0) {
            if let Some(s) =
                state.filter(|s| s.generation == generation && (s.frame..s.until).contains(&frame))
            {
                // The monster defender branch does not cap resistance at the player maximum.
                values[channel] = values[channel].saturating_add(s.bonus.resistance);
            }
        }
        values
    }
}

#[cfg(test)]
pub(crate) mod installed_tests;
