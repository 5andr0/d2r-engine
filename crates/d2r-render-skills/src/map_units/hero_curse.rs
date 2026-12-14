//! Necromancer curse state owned by the live registry. Expiry uses the game frame clock.
use super::*;
use crate::corpse::LivingHandle;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeroCurseEvents {
    pub reflect_pct: [i32; 3],
    pub life_tap_pct: i32,
}

#[cfg(all(test, feature = "map-viewer"))]
mod tests {
    use super::*;

    fn state(kind: MonsterCurseKind, end: u64) -> MonsterCurse {
        MonsterCurse {
            kind,
            rank: 1,
            began: 0,
            expire: end,
            armor_pct: 0,
            damage_pct: 0,
        }
    }

    fn world() -> (UnitRegistry, usize) {
        let mut reg = UnitRegistry::new();
        let mut k = UnitKind::blank("zombie1", "");
        k.hp_range = [100; 2];
        k.corpse.hostile = true;
        k.corpse.switch_ai = true;
        k.resist[0] = 50;
        let k = reg.add_kind(k);
        reg.set_damage_tables(
            Some(DamageTables {
                level: 1,
                missiles: vec![
                    MissileDamageRow {
                        missile: "flagged".into(),
                        hit_flags: 32,
                        ..Default::default()
                    },
                    MissileDamageRow {
                        missile: "unflagged".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            D2Seed::for_unit(1, 1),
        );
        (reg, k)
    }

    #[test]
    fn hero_curse_contact_keeps_recipient_mitigation_and_pre_cap_amount() {
        use HeroCurseRecipient::*;
        let (mut r, k) = world();
        let target = r.spawn(k, [0.; 3], 0.);
        let attacker = r.spawn(k, [1.; 3], 0.);
        let tap = HeroCurseEvents {
            life_tap_pct: 50,
            ..Default::default()
        };
        assert_eq!(
            r.apply_hero_curse(target, state(MonsterCurseKind::LifeTap, 60), tap),
            Some(true)
        );
        r.damage_physical_table(target, "Attack", Some("unflagged"), [2048; 2]);
        r.damage_physical_table(target, "Attack", Some("flagged"), [2048; 2]);
        r.damage_physical_table(target, "Attack", None, [0; 2]);
        assert_eq!(r.take_life_tap_recoveries(), vec![(Player, 512)]);
        r.with_hostile_attacker(attacker, |r| {
            r.damage_physical_table(target, "Attack", None, [2048; 2])
        });
        assert_eq!(r.unit(attacker).unwrap().hp, 100);
        assert_eq!(
            r.take_life_tap_recoveries(),
            vec![(Monster(attacker), 0)],
            "a living capped attacker still cues"
        );
        let u = r.unit_mut(target).unwrap();
        u.hp = 1;
        u.hp256 = 256;
        r.with_companion_attacker(1 << 63, |r| {
            r.damage_poison_strike(target, "Poison Dagger", [2048; 2], [256; 2], 20)
        });
        assert_eq!(r.unit(target).unwrap().hp, 0);
        assert_eq!(
            r.take_life_tap_recoveries(),
            vec![(Companion(1 << 63), 512)]
        );
        let iron = HeroCurseEvents {
            reflect_pct: [200, 50, 50],
            ..Default::default()
        };
        assert_eq!(
            r.apply_hero_curse(attacker, state(MonsterCurseKind::IronMaiden, 20), iron),
            Some(true)
        );
        r.iron_maiden_melee(attacker, 4 * 256);
        assert_eq!(r.unit(attacker).unwrap().hp, 96);
        assert!(r.take_life_tap_recoveries().is_empty());
        r.frame = 20;
        r.iron_maiden_melee(attacker, 4 * 256);
        assert_eq!(r.unit(attacker).unwrap().hp, 96);
    }

    #[test]
    fn hero_curse_missile_uses_the_weapon_source_or_explicit_event_flag() {
        let mut tables = DamageTables {
            skills: vec![SkillDamageRow {
                skill: "weapon".into(),
                src_damage: 128,
                ..Default::default()
            }],
            ..Default::default()
        };
        for (name, src_damage, hit_flags, skill, missile_skill, expected) in [
            ("arrow", 128, 0, "", false, true),
            ("spell", 0, 0, "", false, false),
            ("skill-weapon", 0, 0, "weapon", false, true),
            ("suppress", -1, 0, "weapon", false, false),
            ("current", 0, 0, "", true, true),
            ("explicit", 0, 32, "", false, true),
        ] {
            tables.missiles.push(MissileDamageRow {
                missile: name.into(),
                src_damage,
                hit_flags,
                skill: skill.into(),
                missile_skill,
                ..Default::default()
            });
            assert_eq!(
                tables.missile_damage_event(name, "weapon"),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn hero_curse_hostile_packet_separates_mitigation_and_event_components() {
        let (mut r, k) = world();
        let a = r.spawn(k, [0.; 3], 0.);
        let b = r.spawn(k, [2.; 3], 0.);
        let h = |r: &UnitRegistry, id| LivingHandle {
            id,
            life_generation: r.unit(id).unwrap().life_generation,
        };
        let (owner, target) = (h(&r, a), h(&r, b));
        let iron = HeroCurseEvents {
            reflect_pct: [200, 50, 50],
            ..Default::default()
        };
        let tap = HeroCurseEvents {
            life_tap_pct: 50,
            ..Default::default()
        };
        r.apply_hero_curse(a, state(MonsterCurseKind::IronMaiden, 60), iron)
            .unwrap();
        r.apply_hero_curse(b, state(MonsterCurseKind::LifeTap, 60), tap)
            .unwrap();
        r.unit_mut(b).unwrap().resist_add[2] = 100;
        let ability = [2048, 0, 2048, 0, 0, 256];
        r.hostile_contact_packet(owner, target, None, ability, 12, Some(0), false)
            .unwrap();
        // Target takes 4 physical and the first poison frame, source reflects 4 then heals 2.
        assert_eq!((r.unit(a).unwrap().hp, r.unit(b).unwrap().hp), (98, 95));
        assert_eq!(r.poison_of(b).unwrap().rate256, 256);
        r.hostile_contact_packet(owner, target, Some("unflagged"), ability, 12, None, false)
            .unwrap();
        assert_eq!((r.unit(a).unwrap().hp, r.unit(b).unwrap().hp), (98, 90));
        r.hostile_contact_packet(owner, target, Some("flagged"), ability, 12, None, false)
            .unwrap();
        assert_eq!((r.unit(a).unwrap().hp, r.unit(b).unwrap().hp), (100, 85));
    }

    #[test]
    fn hero_curse_link_keeps_each_shooter_and_original_poison_duration() {
        let (mut reg, kind) = world();
        let mut spawn = |x| {
            let id = reg.spawn(kind, [x, 0., 12.], 0.);
            LivingHandle {
                id,
                life_generation: reg.unit(id).unwrap().life_generation,
            }
        };
        let victim = spawn(12.);
        let linked = spawn(13.);
        let first = spawn(60.);
        let second = spawn(70.);
        reg.unit_mut(victim.id).unwrap().resist_add[5] = 100;
        assert_eq!(
            reg.install_health_links(20, victim.id, 50, 2, 2, 25, 100),
            [victim.id, linked.id]
        );
        let raw = [0, 0, 0, 0, 0, 512];
        for (shooter, hp) in [(first, 99), (first, 99), (second, 98)] {
            reg.hostile_contact_packet(shooter, victim, Some("unflagged"), raw, 12, None, false)
                .unwrap();
            assert_eq!(reg.unit(linked.id).unwrap().hp, hp);
            assert_eq!(
                reg.poison_of(linked.id).map(|p| (p.rate256, p.until)),
                Some((256, 12))
            );
        }
        assert_eq!(reg.unit(victim.id).unwrap().hp, 100);
        assert!(reg.poison_of(victim.id).is_none());
    }

    #[test]
    fn hero_curse_attract_restores_targets_on_clear_or_death() {
        let (mut r, k) = world();
        let victim = r.spawn(k, [2.; 3], 0.);
        let neighbor = r.spawn(k, [0.; 3], 0.);
        let other = r.spawn(k, [3.; 3], 0.);
        let attract = state(MonsterCurseKind::Attract, 20);
        assert_eq!(
            r.apply_attract(victim, attract, &[neighbor, neighbor]),
            Some(true)
        );
        assert_eq!(r.attracted_target(neighbor).unwrap().id, victim);
        assert!(r.attracted_target(other).is_none() && r.curse_neutral(victim));
        assert!(!r.can_apply_hero_curse(victim, MonsterCurseKind::Weaken));
        r.clear_monster_curse(MonsterCurseKind::Terror);
        assert!(r.attracted_target(neighbor).is_some());
        r.clear_monster_curse(MonsterCurseKind::Attract);
        assert!(r.attracted_target(neighbor).is_none() && !r.curse_neutral(victim));
        assert_eq!(
            r.apply_attract(victim, attract, &[neighbor]),
            Some(true)
        );
        r.kill(victim, "Attack", None);
        assert!(r.attracted_target(neighbor).is_none());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeroCurseRecipient {
    Player,
    Monster(UnitId),
    Companion(UnitId),
}

#[derive(Debug, Default)]
pub(super) struct HeroCurses {
    pub(super) events: BTreeMap<UnitId, (u64, HeroCurseEvents)>,
    attracted_to: BTreeMap<UnitId, (LivingHandle, u64)>,
    recovery: Vec<(HeroCurseRecipient, i32)>,
    attacker: Option<UnitId>,
}

impl HeroCurses {
    pub(super) const fn new() -> Self {
        Self {
            events: BTreeMap::new(),
            attracted_to: BTreeMap::new(),
            recovery: Vec::new(),
            attacker: None,
        }
    }
    pub(super) fn forget(&mut self, id: UnitId) {
        self.events.remove(&id);
        self.attracted_to
            .retain(|actor, (target, _)| *actor != id && target.id != id);
    }
    pub(super) fn expire(&mut self, frame: u64) {
        self.events.retain(|_, (end, _)| *end > frame);
        self.attracted_to.retain(|_, (_, end)| *end > frame);
    }
    pub(super) fn clear_state(&mut self, id: UnitId, kind: MonsterCurseKind) {
        self.events.remove(&id);
        if kind == MonsterCurseKind::Attract {
            self.attracted_to.retain(|_, (victim, _)| victim.id != id);
        }
    }
}

impl UnitRegistry {
    pub(crate) fn hostile_contact_packet(
        &mut self,
        owner: LivingHandle,
        target: LivingHandle,
        missile: Option<&str>,
        raw: [i32; 6],
        poison_len: i32,
        hit_class: Option<u8>,
        critical: bool,
    ) -> Option<UnitHitResult> {
        crate::corpse::resolve_actor(self, target)?;
        let i = self.units.iter().position(|u| u.id == target.id)?;
        let resist = self.effective_resist(&self.units[i]);
        let channels: [i32; 6] = std::array::from_fn(|n| apply_resist(raw[n], resist[n]));
        let skill = missile
            .and_then(|m| self.damage_tables.as_ref()?.missile(m))
            .map(|m| m.skill.clone())
            .unwrap_or_else(|| "Attack".into());
        let event = missile.is_none_or(|name| {
            self.damage_tables
                .as_ref()
                .is_some_and(|t| t.missile_damage_event(name, &skill))
        });
        let poison = (poison_len > 0 && channels[5] > 0).then_some((channels[5], poison_len));
        self.share_health_link_damage(
            target.id,
            &skill,
            missile,
            raw,
            (raw[5] > 0 && poison_len > 0).then_some(poison_len),
            Some(owner.id),
        );
        if !self.units[i].live() {
            return Some(UnitHitResult::Killed);
        }
        if missile.is_none() {
            self.iron_maiden_melee(owner.id, channels[0]);
        }
        if event && crate::corpse::resolve_living(self, owner).is_some() {
            self.with_hostile_attacker(owner.id, |r| r.life_tap_contact(target.id, channels[0]));
        }
        let base_class = hit_class.or_else(|| self.hit_classes.resolve(&skill, missile, channels));
        self.units[i].last_hit_class = base_class.map(|b| if critical { (b & 15) | 16 } else { b });
        Some(self.apply_packet_damage(
            i,
            channels.into_iter().fold(0i32, i32::saturating_add),
            &skill,
            missile,
            poison,
            "monster contact",
            true,
        ))
    }

    fn curse_event(
        &self,
        id: UnitId,
        kind: MonsterCurseKind,
    ) -> Option<HeroCurseEvents> {
        if self.monster_curse(id)?.kind != kind {
            return None;
        }
        let &(end, events) = self.hero_curses.events.get(&id)?;
        (self.frame < end).then_some(events)
    }

    /// Event 5 uses the accepted physical component before the defender's remaining-life cap.
    pub(crate) fn life_tap_contact(&mut self, target: UnitId, physical: i32) {
        if physical <= 0 {
            return;
        }
        let Some(e) = self.curse_event(target, MonsterCurseKind::LifeTap) else {
            return;
        };
        let owner = if let Some(id) = self.hero_curses.attacker {
            let Some(u) = self
                .unit_mut(id)
                .filter(|u| u.live() && u.hp256 > 0 && u.hp_max > 0)
            else {
                return;
            };
            u.hp256 = u
                .hp256
                .saturating_add(apply_ratio(physical, e.life_tap_pct, 100))
                .min(u.hp_max.saturating_mul(256));
            u.hp = u.hp256 >> 8;
            // Healing is already applied in order, including on an overkilling strike.
            self.hero_curses
                .recovery
                .push((HeroCurseRecipient::Monster(id), 0));
            return;
        } else {
            self.companion_attacker.map_or(
                HeroCurseRecipient::Player,
                HeroCurseRecipient::Companion,
            )
        };
        self.hero_curses
            .recovery
            .push((owner, apply_ratio(physical, e.life_tap_pct, 100)));
    }

    pub(crate) fn take_life_tap_recoveries(&mut self) -> Vec<(HeroCurseRecipient, i32)> {
        std::mem::take(&mut self.hero_curses.recovery)
    }

    pub(crate) fn with_hostile_attacker<T>(
        &mut self,
        id: UnitId,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.hero_curses.attacker.replace(id);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        self.hero_curses.attacker = previous;
        result.unwrap_or_else(|p| std::panic::resume_unwind(p))
    }

    /// Event 4, ordinary monster attacker. A reflected packet cannot dispatch another contact event.
    pub(crate) fn iron_maiden_melee(&mut self, attacker: UnitId, physical: i32) {
        if physical <= 0 {
            return;
        }
        let Some(e) = self.curse_event(attacker, MonsterCurseKind::IronMaiden) else {
            return;
        };
        let Some(i) = self.units.iter().position(|u| u.id == attacker && u.live()) else {
            return;
        };
        let raw = apply_ratio(physical, e.reflect_pct[0], 100);
        let damage = apply_resist(raw, self.effective_resist(&self.units[i])[0]);
        self.units[i].last_hit_class = None;
        self.apply_packet_damage(
            i,
            damage,
            "Iron Maiden",
            None,
            None,
            "reflected physical",
            false,
        );
    }

    pub(crate) fn curse_neutral(&self, id: UnitId) -> bool {
        self.monster_curse(id).is_some_and(|s| {
            matches!(
                s.kind,
                MonsterCurseKind::Confuse | MonsterCurseKind::Attract
            )
        })
    }

    pub(crate) fn can_apply_hero_curse(
        &self,
        id: UnitId,
        kind: MonsterCurseKind,
    ) -> bool {
        use MonsterCurseKind::*;
        let Some(u) = self.unit(id).filter(|u| u.targetable()) else {
            return false;
        };
        let k = self.kind(u.kind);
        if u.converted() || !k.corpse.hostile
            || crate::corpse::in_town(self, u.pos)
            || self
                .monster_curse(id)
                .is_some_and(|s| s.kind == Attract)
        {
            return false;
        }
        match kind {
            Attract | Confuse | DimVision | Terror => {
                !self.curse_neutral(id)
                    && k.corpse.switch_ai
                    && !matches!(
                        u.class,
                        UnitClass::Unique | UnitClass::SuperUnique(_)
                    )
            }
            _ => true,
        }
    }

    pub(crate) fn apply_hero_curse(
        &mut self,
        id: UnitId,
        state: MonsterCurse,
        events: HeroCurseEvents,
    ) -> Option<bool> {
        if state.kind == MonsterCurseKind::Attract
            || !self.can_apply_hero_curse(id, state.kind)
        {
            return None;
        }
        let changed = self.apply_monster_curse(id, state)?;
        if events != HeroCurseEvents::default() {
            self.hero_curses.events.insert(id, (state.expire, events));
        }
        Some(changed)
    }

    pub(crate) fn apply_attract(
        &mut self,
        victim: UnitId,
        state: MonsterCurse,
        neighbors: &[UnitId],
    ) -> Option<bool> {
        if state.kind != MonsterCurseKind::Attract
            || !self.can_apply_hero_curse(victim, state.kind)
        {
            return None;
        }
        let life_generation = self.unit(victim)?.life_generation;
        let changed = self.apply_monster_curse(victim, state)?;
        let target = LivingHandle {
            id: victim,
            life_generation,
        };
        for &id in neighbors {
            if id != victim && self.can_apply_hero_curse(id, state.kind) {
                self.hero_curses
                    .attracted_to
                    .insert(id, (target, state.expire));
            }
        }
        Some(changed)
    }

    pub(crate) fn attracted_target(&self, actor: UnitId) -> Option<LivingHandle> {
        let &(target, expire) = self.hero_curses.attracted_to.get(&actor)?;
        if expire <= self.frame
            || self.monster_curse(target.id)?.kind != MonsterCurseKind::Attract
        {
            return None;
        }
        crate::corpse::resolve_living(self, target).map(|_| target)
    }

    pub(crate) fn curse_ai_target(
        &self,
        actor: &Unit,
        seed: &mut D2Seed,
        grid: &(impl d2r_game::path::PathGrid + ?Sized),
    ) -> Option<LivingHandle> {
        use d2r_game::path::{cell_of, mask};
        let own = cell_of([actor.pos[0], actor.pos[2]]);
        let visible = |u: &Unit| {
            !crate::map_monsters::units_test_collision(
                grid,
                own,
                actor.size[0],
                cell_of([u.pos[0], u.pos[2]]),
                u.size[0],
                mask::MISSILE_BARRIER,
            )
        };
        if let Some(h) = self.attracted_target(actor.id) {
            return visible(self.unit(h.id)?).then_some(h);
        }
        if self.monster_curse(actor.id)?.kind != MonsterCurseKind::Confuse
            || seed.roll() & 1 == 0
        {
            return None;
        }
        self.units()
            .iter()
            .filter(|u| {
                u.id != actor.id && self.companion_enemy(u) && !self.curse_neutral(u.id)
            })
            .filter_map(|u| {
                let d = crate::map_monster_ai::ai_distance_sized(
                    own,
                    cell_of([u.pos[0], u.pos[2]]),
                    u.size[0] as i32,
                );
                (d <= 35 && visible(u)).then_some((d, u.id, u))
            })
            .min_by_key(|(d, id, _)| (*d, *id))
            .map(|(_, id, u)| LivingHandle {
                id,
                life_generation: u.life_generation,
            })
    }
}
