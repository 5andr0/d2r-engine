//! Installed Battle Cry contact and target-state formulas.
use super::{cast, int, tsv_rows, BTreeMap, Mutex, Read};
use super::transformed_melee::ManaCost;
use crate::map_units::{MonsterCurse, MonsterCurseKind, Unit};
use d2r_game::{missile_collision::MissileRow, skills::Tsv};
use std::{collections::BTreeSet, sync::Arc};

pub(super) const ID: u32 = 146;
pub(super) const SKILL: &str = "Battle Cry";
pub(super) const MISSILE: &str = "battlecry";
pub(super) const MISSILE_ID: i32 = 219;
pub(super) const HIT_FUNC: u16 = 21;
const STATE_ID: i32 = 89;
pub(super) const START_SOUND: &str = "barbarian_battlecry_1";
pub(super) const TRAVEL_SOUND: &str = "barbarian_circle_1";
pub(super) const STATE_SOUND: &str = "barbarian_battlecry_state";

type Row = BTreeMap<String, String>;
static SOURCE: Mutex<Option<Arc<Source>>> = Mutex::new(None);

pub(super) struct Source {
    pub(super) missile: Arc<MissileRow>,
    pub(super) mana: ManaCost,
    params: [[i32; 2]; 3],
    targets: BTreeSet<String>,
}

pub(super) fn text<'a>(row: &'a Row, field: &str) -> &'a str {
    row.get(field).map_or("", |value| value.trim())
}

impl Source {
    fn read(read: Read, skill: &Row, state: &Row) -> Result<Self, String> {
        let fields = [
            ("skill", SKILL), ("charclass", "bar"), ("anim", "SC"), ("srvdofunc", "68"),
            ("srvmissilea", MISSILE), ("aurafilter", "98304"), ("auratargetstate", MISSILE),
            ("auralencalc", "ln12"), ("aurastat1", "skill_armor_percent"),
            ("aurastatcalc1", "ln34"), ("aurastat2", "damagepercent"), ("aurastatcalc2", "ln56"),
        ];
        if int(skill, "*Id") != Some(ID as i32)
            || fields.into_iter().any(|(field, expected)| text(skill, field) != expected)
            || ["srvmissile", "srvmissileb", "srvmissilec", "aurastate", "aurastat3",
                "aurastat4", "aurastat5", "aurastat6", "EType"]
                .into_iter().any(|field| !text(skill, field).is_empty())
            || int(skill, "SrcDam").unwrap_or(0) != 0
            || int(state, "*ID") != Some(STATE_ID) || text(state, "state") != MISSILE
            || text(state, "curse") != "1" || !matches!(text(state, "monstaydeath"), "" | "0")
        {
            return Err("Battle Cry differs from the supported BasicShout curse".into());
        }
        let bytes = read(cast::MISSILES_TXT)?;
        let table = Tsv::parse(&bytes);
        let missile = MissileRow::find(&table, MISSILE).ok_or("Battle Cry missile missing")?;
        if missile.id != MISSILE_ID || missile.srv_do_func != 1 || missile.srv_hit_func != HIT_FUNC
            || missile.srv_dmg_func != 0 || missile.src_damage != 0 || !missile.skill.is_empty()
            || missile.to_hit || missile.collide_type != 3 || missile.collide_friend
            || missile.collide_kill || missile.always_explode || missile.explosion || missile.pierce
            || !missile.last_collide || !missile.next_hit || missile.next_delay <= 0
            || missile.vel <= 0 || missile.range <= 0
        {
            return Err("Battle Cry differs from the supported non-damaging contact".into());
        }
        let raw = table.rows.iter().find(|row| table.get(row, "Missile") == MISSILE)
            .ok_or("Battle Cry missile row missing")?;
        if !matches!(table.get(raw, "VelLev"), "" | "0") {
            return Err("Battle Cry missile requires level-dependent velocity".into());
        }
        let mut params = [[0; 2]; 3];
        for (i, param) in params.iter_mut().flatten().enumerate() {
            let field = format!("Param{}", i + 1);
            *param = int(skill, &field).ok_or_else(|| format!("Battle Cry missing {field}"))?;
        }
        // An empty level increment in the installed row means no mana scaling.
        let mut mana_row = skill.clone();
        if text(skill, "lvlmana").is_empty() {
            mana_row.insert("lvlmana".into(), "0".into());
        }
        let sizes = tsv_rows(&read("data/global/excel/monstats2.txt")?);
        let attackable: BTreeSet<_> = sizes.iter().filter(|row| text(row, "isAtt") == "1")
            .map(|row| text(row, "Id")).collect();
        let monsters = tsv_rows(&read("data/global/excel/monstats.txt")?);
        let targets = monsters.iter().filter(|row| {
            matches!(text(row, "Align"), "" | "0") && !text(row, "Id").is_empty()
                && matches!(text(row, "npc"), "" | "0") && attackable.contains(text(row, "MonStatsEx"))
        }).map(|row| text(row, "Id").to_owned()).collect();
        let source = Self { missile: Arc::new(missile), mana: ManaCost::parse(&mana_row)?, params, targets };
        source.state(1, 0).ok_or("Battle Cry has invalid curse formulas")?;
        Ok(source)
    }

    pub(super) fn state(&self, rank: i32, frame: u64) -> Option<MonsterCurse> {
        let steps = rank.checked_sub(1).filter(|steps| *steps >= 0)?;
        let eval = |[base, increment]: [i32; 2]| base.checked_add(increment.checked_mul(steps)?);
        let ticks = u64::try_from(eval(self.params[0])?).ok().filter(|&ticks| ticks > 0)?;
        Some(MonsterCurse { kind: MonsterCurseKind::BattleCry,
            rank, began: frame, expire: frame.checked_add(ticks)?,
            armor_pct: eval(self.params[1])?, damage_pct: eval(self.params[2])?,
        })
    }

    pub(super) fn can_affect(&self, target: &Unit) -> bool {
        target.targetable() && self.targets.contains(&target.monstats)
    }
}

pub(super) fn load(read: Read, skill: &Row, state: &Row) -> Result<(), String> {
    let installed = Source::read(read, skill, state);
    let mut source = SOURCE.lock().map_err(|_| "Battle Cry source lock poisoned")?;
    *source = None;
    *source = Some(Arc::new(installed?));
    Ok(())
}

pub(super) fn source() -> Option<Arc<Source>> {
    SOURCE.lock().ok()?.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_battle_cry_is_a_mana_paid_curse_with_no_damage_row() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(cast::SKILLS_TXT).unwrap());
        let states = tsv_rows(&read("data/global/excel/states.txt").unwrap());
        let row = skills.iter().find(|row| text(row, "skill") == SKILL).unwrap();
        let state = states.iter().find(|row| text(row, "state") == MISSILE).unwrap();
        let source = Source::read(&read, row, state).unwrap();
        assert_eq!(source.state(1, 41), Some(MonsterCurse { kind: MonsterCurseKind::BattleCry, rank: 1, began: 41, expire: 341, armor_pct: -50, damage_pct: -25 }));
        assert_eq!(source.state(20, 41), Some(MonsterCurse { kind: MonsterCurseKind::BattleCry, rank: 20, began: 41, expire: 1481, armor_pct: -88, damage_pct: -44 }));
        assert_eq!(source.mana.cost256(20), 5 << 8);
        assert_eq!((source.missile.vel, source.missile.accel, source.missile.range), (12, -1000, 12));
        assert_eq!(source.missile.next_delay, 4);
        assert!(source.targets.contains("hellbovine"));
        assert!(!source.targets.contains("akara"));
    }
}
