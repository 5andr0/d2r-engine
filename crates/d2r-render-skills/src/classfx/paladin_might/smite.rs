//! Player branch of SrvDo150. The equipped shield supplies the damage range.
use super::*;
use crate::classfx::transformed_melee::ManaCost;
use crate::map_player_hit::{can_afford_cast_mana, spend_player_mana};
use crate::map_units::{UnitHitResult, UnitClass};

pub const SMITE_HIT_CLASS: u8 = 0x65;

pub type SmiteStartSound = super::MeleeStartSound;

pub(super) struct Rules {
    pub(super) contact_s: f32,
    mana: ManaCost,
    damage: [i32; 2],
    strength_bonus: i32,
    dexterity_bonus: i32,
    enhance: [i32; 2],
    stun: [i32; 2],
    sound: Option<SmiteStartSound>,
}

impl Rules {
    pub(super) fn read(read: Read, row: &Row, weapons: &[Row]) -> Result<Self, String> {
        for (key, expected) in [
            ("skill", "Smite"),
            ("charclass", "pal"),
            ("anim", "S1"),
            ("srvdofunc", "150"),
            ("itypea1", "shld"),
            ("weapsel", "4"),
            ("AttackNoMana", "1"),
            ("lvlmana", "0"),
            ("ResultFlags", "8"),
            ("calc1", "ln34"),
            ("calc2", "min(ln12,250)"),
            ("stsound", "weapon_2hs_large_1"),
            ("stsounddelay", "1"),
        ] {
            if row.get(key).map(|v| v.trim_matches('"')) != Some(expected) {
                return Err(format!("unrecognized Smite {key}"));
            }
        }
        let armor = tsv_rows(&read("data/global/excel/armor.txt")?);
        // paladin_attack_weapon admits this exact drawn ssd/buc pair.
        let shield = armor
            .iter()
            .find(|r| {
                r.get("code").is_some_and(|s| s == "buc")
                    && r.get("type").is_some_and(|s| s == "shie")
            })
            .ok_or("buckler missing")?;
        let number = |r: &Row, k: &str| int(r, k).ok_or_else(|| format!("missing {k}"));
        let scale = |k: &str| {
            shield
                .get(k)
                .and_then(|s| {
                    if s.is_empty() {
                        Some(0)
                    } else {
                        s.parse().ok()
                    }
                })
                .ok_or_else(|| format!("invalid {k}"))
        };
        let sound = MeleeStartSound::read(row, weapons);
        let action = read_animdata(&read(ANIMDATA)?, "PAS11HS")?;
        let mut contact = action
            .events
            .iter()
            .filter(|&&(f, event)| f < action.frames && event == 1);
        let &(frame, _) = contact.next().ok_or("missing Smite shield contact")?;
        if contact.next().is_some() {
            return Err("ambiguous Smite contact".into());
        }
        Ok(Self {
            contact_s: event_tick(frame, action.speed).ok_or("invalid PAS11HS speed")? as f32
                / CLASSIC_HZ,
            mana: ManaCost::parse(row)?,
            damage: [number(shield, "mindam")?, number(shield, "maxdam")?],
            strength_bonus: scale("StrBonus")?,
            dexterity_bonus: scale("DexBonus")?,
            enhance: [number(row, "Param3")?, number(row, "Param4")?],
            stun: [number(row, "Param1")?, number(row, "Param2")?],
            sound,
        })
    }

    pub(super) fn affordable(&self) -> Option<bool> {
        can_afford_cast_mana(self.mana.cost256(1))
    }

    pub(super) fn sound(&self, mounted: &MountedWeaponStats) -> Option<SmiteStartSound> {
        self.sound
            .as_ref()
            .and_then(|cue| cue.mounted(mounted))
    }
}

pub(super) fn release(
    combat: &mut Combat,
    strike: &Strike,
    reg: &mut UnitRegistry,
    grid: &CollisionGrid,
    origin: [f32; 3],
) -> Option<()> {
    let target = strike.target(reg, grid, origin)?;
    let id = target.id;
    let rank = reg.damage_tables()?.level;
    let rules = combat.smite.as_ref()?;
    if !spend_player_mana(rules.mana.cost256(rank))?.2 {
        return None;
    }
    let linear = |[base, step]: [i32; 2]| base + (rank - 1) * step;
    let percent = combat.strength * rules.strength_bonus / 100
        + combat.dexterity * rules.dexterity_bonus / 100
        + linear(rules.enhance)
        + combat.aura_percent(selected_aura(), rank);
    let [min, max] = crate::classfx::holy_shield::smite_damage();
    let raw = roll_melee_pct256(
        &mut combat.seed,
        rules.damage[0] + min,
        rules.damage[1] + max,
        percent,
    );
    let resist = reg.effective_resist(target)[0];
    let unique = matches!(
        target.class,
        UnitClass::Unique | UnitClass::SuperUnique(_)
    );
    let stun = linear(rules.stun).min(250);
    let refresh = reg.is_stunned(id);
    if (!unique || combat.seed.roll_limited(100) >= 90) && reg.stun(id, stun) {
        super::stun_overlay::applied(strike.target, refresh);
    }
    let result = reg.melee_packet(id, "Smite", 0, raw, resist, 0, |_| Some(SMITE_HIT_CLASS));
    if matches!(result, UnitHitResult::Hit { hp_left } if hp_left > 0) {
        crate::map_knockback::request_knockback(id, origin);
    }
    Some(())
}
