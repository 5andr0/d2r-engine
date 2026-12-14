//! Defiler Health Link. The absorb event sees the direct attack packet before monster resistance.
use super::*;

#[derive(Debug)]
pub(super) struct HealthLink {
    caster: UnitId,
    pub(super) until: u64,
    percent: i32,
    radius: i32,
    processed_frame: Option<u64>,
    processed_attackers: Vec<Option<UnitId>>,
}

#[cfg(all(test, feature = "map-particles"))]
mod tests {
    use super::*;

    fn setup() -> UnitRegistry {
        let mut reg = UnitRegistry::new();
        reg.set_damage_tables(
            Some(DamageTables {
                level: 1,
                ..Default::default()
            }),
            D2Seed::for_unit(1, 1),
        );
        let mut kind = UnitKind::blank("enemy", "");
        kind.hp_range = [100, 100];
        kind.corpse.hostile = true;
        reg.add_kind(kind);
        reg
    }

    #[test]
    fn poison_dagger_and_curse_use_one_initial_packet_and_separate_continuing_rates() {
        let mut r = setup();
        let a = r.spawn(0, [10.; 3], 0.);
        let b = r.spawn(0, [11.; 3], 0.);
        r.unit_mut(a).unwrap().resist_add[0] = 100;
        r.unit_mut(b).unwrap().resist_add[5] = 50;
        let state = MonsterCurse {
            kind: MonsterCurseKind::AmplifyDamage,
            rank: 1,
            began: 0,
            expire: 50,
            armor_pct: 0,
            damage_pct: 0,
        };
        let payload = CurseStats {
            resist_delta: [-100, 0, 0, 0, 0, 0],
            ..Default::default()
        };
        assert_eq!(
            r.apply_monster_curse_stats(a, state, payload),
            Some(true)
        );
        assert_eq!(r.effective_resist(r.unit(a).unwrap())[0], 80);
        r.install_health_links(20, a, 50, 2, 2, 25, 100);
        let hits = r.get_hits + r.soft_hits;
        r.damage_poison_strike(a, "Poison Dagger", [2560; 2], [512; 2], 20);
        // The original marked victim also receives one 50% copy. Its direct 4 HP
        // packet then replaces that copy's poison with the stronger 2 HP/frame rate.
        assert_eq!(r.unit(a).unwrap().hp, 94);
        assert_eq!(r.unit(b).unwrap().hp256, 100 * 256 - 1280 - 128);
        assert_eq!(r.poisoned[&a].rate256, 512);
        assert_eq!(r.poisoned[&b].rate256, 128);
        assert_eq!(r.get_hits + r.soft_hits - hits, 3);
        assert!(
            r.apply_monster_curse(
                a,
                MonsterCurse {
                    kind: MonsterCurseKind::Weaken,
                    ..state
                }
            )
            .is_some()
        );
        assert_eq!(r.effective_resist(r.unit(a).unwrap())[0], 100);
        r.unit_mut(a).unwrap().hp = 1;
        assert_eq!(
            r.damage_poison_strike(a, "Poison Dagger", [2560; 2], [512; 2], 20),
            UnitHitResult::Killed
        );
        assert!(!r.poisoned.contains_key(&a));
    }

    fn strike(reg: &mut UnitRegistry, target: u64) -> UnitHitResult {
        reg.damage_fire_strike(target, "Fire Claws", [8 * 256; 2], [16 * 256; 2])
    }

    #[test]
    fn health_link_uses_pre_resist_packet_and_survives_lethal_source_and_full_event_ring() {
        let mut r = setup();
        let source = r.spawn(0, [10.; 3], 0.);
        let ally = r.spawn(0, [11.; 3], 0.);
        let far = r.spawn(0, [200.; 3], 0.);
        r.unit_mut(source).unwrap().resist_add[0] = 100;
        r.unit_mut(source).unwrap().resist_add[2] = 50;
        r.unit_mut(source).unwrap().hp = 2;
        r.unit_mut(ally).unwrap().resist_add[2] = 75;
        assert_eq!(
            r.install_health_links(90, source, 50, 2, 2, 25, 500),
            [source, ally]
        );
        for _ in 0..EVENT_RING {
            r.push_event(far, String::new(), UnitEventKind::Spawned, [0.; 3]);
        }
        assert_eq!(strike(&mut r, source), UnitHitResult::Killed);
        assert_eq!(r.unit(ally).unwrap().hp256, (100 - 4 - 2) * 256);
        assert_eq!(r.unit(far).unwrap().hp256, 100 * 256);
        assert_eq!(strike(&mut r, source), UnitHitResult::NoUnit);
        assert_eq!(r.killed, 1);
    }

    #[test]
    fn health_link_deduplicates_per_attacker_per_frame_and_checks_active_state_at_hit() {
        let mut r = setup();
        let a = r.spawn(0, [10.; 3], 0.);
        let b = r.spawn(0, [12.; 3], 0.);
        let c = r.spawn(0, [14.; 3], 0.);
        let d = r.spawn(0, [100.; 3], 0.);
        assert_eq!(r.install_health_links(20, a, 25, 2, 2, 25, 2), [a, b]);
        assert!(!r.can_health_link(20, c, 2));
        assert_eq!(r.install_health_links(21, c, 50, 1, 1, 25, 2), [c]);
        assert_eq!(r.install_health_links(22, d, 50, 1, 1, 25, 2), [d]);
        // A shared packet can reach any nearby marked enemy, including a second caster's mark.
        assert_eq!(strike(&mut r, a), UnitHitResult::Hit { hp_left: 70 });
        assert_eq!(
            (
                r.unit(b).unwrap().hp,
                r.unit(c).unwrap().hp,
                r.unit(d).unwrap().hp
            ),
            (94, 94, 100)
        );
        assert_eq!(strike(&mut r, b), UnitHitResult::Hit { hp_left: 70 });
        assert_eq!(r.unit(a).unwrap().hp, 70);
        r.with_companion_attacker(10, |r| strike(r, b));
        assert_eq!(
            (
                r.unit(a).unwrap().hp,
                r.unit(b).unwrap().hp,
                r.unit(c).unwrap().hp
            ),
            (64, 40, 88)
        );
        r.revoke_health_links(21);
        r.step_frames(0.05);
        strike(&mut r, a);
        assert_eq!((r.unit(b).unwrap().hp, r.unit(c).unwrap().hp), (34, 88));
        r.step_frames(0.05);
        assert!(r.can_health_link(20, a, 2));
        strike(&mut r, a);
        assert_eq!(r.unit(b).unwrap().hp, 34);
    }

    #[test]
    fn health_link_poison_uses_original_length_and_ticks_do_not_share() {
        let mut r = setup();
        let a = r.spawn(0, [10.; 3], 0.);
        let b = r.spawn(0, [11.; 3], 0.);
        r.install_health_links(20, a, 50, 2, 2, 25, 100);
        assert_eq!(
            r.damage_poison_range(a, "Poison Creeper", "plague poppy", [512; 2], 3),
            UnitHitResult::Hit { hp_left: 97 }
        );
        assert_eq!(r.poison_of(b).map(|p| (p.rate256, p.until)), Some((256, 3)));
        assert_eq!(r.poison_of(a).map(|p| (p.rate256, p.until)), Some((512, 3)));
        assert_eq!(r.unit(b).unwrap().hp, 99);
        r.step_frames(0.05);
        assert_eq!(r.unit(b).unwrap().hp, 98);
        assert_eq!(r.unit(a).unwrap().hp, 95);
    }

    #[test]
    fn health_link_excludes_town_allies_removed_and_expired_bodies() {
        let mut r = setup();
        let mut nonhostile = UnitKind::blank("npc", "");
        nonhostile.hp_range = [100, 100];
        let npc_kind = r.add_kind(nonhostile);
        let a = r.spawn(0, [10.; 3], 0.);
        let b = r.spawn(0, [11.; 3], 0.);
        let npc = r.spawn(npc_kind, [12.; 3], 0.);
        let town = r.spawn(0, [13.; 3], 0.);
        r.corpse_towns.push([13., 13., 14., 14.]);
        assert_eq!(r.install_health_links(20, a, 25, 6, 5, 25, 1), [a, b]);
        assert!(!r.can_health_link(21, npc, 6));
        assert!(!r.can_health_link(21, town, 6));
        r.remove(a);
        assert!(!r.can_health_link(20, a, 6));
        r.step_frames(0.05);
        assert!(r.can_health_link(20, b, 1));
    }
}

impl HealthLink {
    fn processed(&self, frame: u64, attacker: Option<UnitId>) -> bool {
        self.processed_frame == Some(frame) && self.processed_attackers.contains(&attacker)
    }

    fn mark(&mut self, frame: u64, attacker: Option<UnitId>) {
        if self.processed_frame != Some(frame) {
            self.processed_attackers.clear();
            self.processed_frame = Some(frame);
        }
        self.processed_attackers.push(attacker);
    }
}

fn in_range(origin: [f32; 3], point: [f32; 3], radius: i32) -> bool {
    let cell = |x: f32| (x / HD_PER_SUBTILE).floor();
    let dx = cell(point[0]) - cell(origin[0]);
    let dz = cell(point[2]) - cell(origin[2]);
    dx * dx + dz * dz <= (radius as f32).powi(2)
}

impl UnitRegistry {
    pub(crate) fn companion_enemy(&self, u: &Unit) -> bool {
        u.targetable()
            && !u.converted()
            && self.kind(u.kind).corpse.hostile
            && !crate::corpse::in_town(self, u.pos)
    }

    pub fn can_health_link(&self, caster: u64, primary: u64, active_cap: usize) -> bool {
        self.unit(primary).is_some_and(|u| self.companion_enemy(u))
            && self
                .health_links
                .values()
                .filter(|link| link.caster == caster && link.until > self.frame)
                .count()
                < active_cap
    }

    /// Apply the installed cast to the pet's current enemy, then sweep around that enemy.
    /// The caster belongs to the separate companion registry. Its owner revokes links on despawn.
    pub fn install_health_links(
        &mut self,
        caster: u64,
        primary: u64,
        percent: i32,
        active_cap: usize,
        per_cast: usize,
        radius_subtiles: i32,
        duration_frames: u64,
    ) -> Vec<u64> {
        let frame = self.frame;
        self.health_links.retain(|_, link| link.until > frame);
        if !self.can_health_link(caster, primary, active_cap)
            || !(1..=100).contains(&percent)
            || duration_frames == 0
            || radius_subtiles <= 0
            || per_cast == 0
        {
            return vec![];
        }
        let origin = self.unit(primary).unwrap().pos;
        let existing = self
            .health_links
            .values()
            .filter(|link| link.caster == caster)
            .count();
        let refresh = usize::from(
            self.health_links
                .get(&primary)
                .is_some_and(|link| link.caster == caster),
        );
        let limit = per_cast.min(active_cap - existing + refresh);
        let candidates = std::iter::once(primary)
            .chain(
                self.units
                    .iter()
                    .filter(|u| {
                        u.id != primary
                            && self.companion_enemy(u)
                            && !self.health_links.contains_key(&u.id)
                            && in_range(origin, u.pos, radius_subtiles)
                    })
                    .map(|u| u.id),
            )
            .take(limit)
            .collect::<Vec<_>>();
        for &id in &candidates {
            self.health_links.insert(
                id,
                HealthLink {
                    caster,
                    until: frame.saturating_add(duration_frames),
                    percent,
                    radius: radius_subtiles,
                    processed_frame: None,
                    processed_attackers: Vec::new(),
                },
            );
        }
        candidates
    }

    pub fn revoke_health_links(&mut self, caster: u64) {
        self.health_links.retain(|_, link| link.caster != caster);
    }

    /// Give direct pet attacks their own attacker identity during this dispatch.
    pub fn with_companion_attacker<T>(
        &mut self,
        pet: u64,
        dispatch: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let previous = self.companion_attacker.replace(pet);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(self)));
        self.companion_attacker = previous;
        match result {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    pub(super) fn share_health_link_damage(
        &mut self,
        struck: u64,
        skill: &str,
        missile: Option<&str>,
        raw: [i32; 6],
        poison_frames: Option<i32>,
        attacker: Option<UnitId>,
    ) {
        let frame = self.frame;
        let Some(source) = self.health_links.get(&struck) else {
            return;
        };
        if source.until <= frame || source.processed(frame, attacker) {
            return;
        }
        let Some(source_unit) = self.unit(struck).filter(|u| self.companion_enemy(u)) else {
            return;
        };
        let origin = source_unit.pos;
        let radius = source.radius;
        let factor = source.percent as f32 / 100.0;
        let scaled = raw.map(|value| (value as f32 * factor) as i32);
        // The original visits marked enemies around the struck enemy, including the struck enemy
        // when eligible. Every recipient receives one copy per attacker per frame.
        let recipients: Vec<usize> = self
            .units
            .iter()
            .enumerate()
            .filter(|(_, u)| {
                self.health_links
                    .get(&u.id)
                    .is_some_and(|link| link.until > frame && !link.processed(frame, attacker))
                    && self.companion_enemy(u)
                    && in_range(origin, u.pos, radius)
            })
            .map(|(index, _)| index)
            .collect();
        for i in recipients {
            let u = &self.units[i];
            self.health_links
                .get_mut(&u.id)
                .unwrap()
                .mark(frame, attacker);
            let resist = self.effective_resist(u);
            let poison_rate = apply_resist(scaled[5], resist[5]);
            let damage = scaled
                .iter()
                .enumerate()
                .map(|(channel, amount)| apply_resist(*amount, resist[channel]))
                .fold(0i32, i32::saturating_add);
            if u.hp256 >> 8 != u.hp {
                self.units[i].hp256 = u.hp.saturating_mul(256);
            }
            // Enter the resolved HP path directly. It cannot redispatch the absorb callback.
            self.units[i].last_hit_class = None;
            self.apply_packet_damage(
                i,
                damage,
                skill,
                missile,
                poison_frames.map(|len| (poison_rate, len)),
                "health_link",
                true,
            );
        }
    }

    /// An installed poison missile's rolled rate is also the first damage frame.
    #[cfg(feature = "map-particles")]
    pub(crate) fn damage_poison_range(
        &mut self,
        id: u64,
        skill: &str,
        missile: &str,
        range256: [i32; 2],
        frames: i32,
    ) -> UnitHitResult {
        if self.damage_tables.is_none()
            || frames <= 0
            || range256[0] < 0
            || range256[1] < range256[0]
        {
            return UnitHitResult::NoUnit;
        }
        self.damage_with_range(
            id,
            SKILL_DAMAGE,
            skill,
            Some(missile),
            Some(StrikeRanges::PoisonRange { range256, frames }),
        )
    }
}
