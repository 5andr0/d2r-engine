//! Handoff from a targeted, living hostile to a player-owned actor of its original kind.
use super::bind::chain::{ChainOwner, ChainSource};
use super::bind::{BindChannel, BindProgress, BindRanks, BindTarget, BindingBook};
use super::*;

pub(super) struct BindingState {
    book: BindingBook,
    chain: Option<ChainSource>,
    channel: Option<(BindTarget, BindChannel, Option<ChainOwner>)>,
    seed: D2Seed,
}

fn ranks() -> BindRanks {
    BindRanks {
        effective: rank(),
        learned: 0,
        death_mark_learned: 0,
    }
}

pub(super) fn visible(owner: [f32; 3], target: [f32; 3], grid: &impl PathGrid) -> bool {
    if !owner.into_iter().chain(target).all(f32::is_finite) {
        return false;
    }
    let from = nav::cell_of(xz(owner));
    let to = nav::cell_of(xz(target));
    // Native server skill LOS 4 selects door and missile-barrier cells. Unknown cells have no room.
    let mask = nav::mask::MISSILE_BARRIER | nav::mask::DOOR | nav::mask::BLANK;
    grid.mask(from) & mask == 0
        && grid.mask(to) & mask == 0
        && (from == to || nav::ray_trace(grid, from, to, UnitSize::None, mask).0)
}

impl Roster {
    pub fn load_binding(&mut self, read: &dyn Fn(&str) -> Result<Vec<u8>, String>) {
        self.binding = match BindingBook::read(read) {
            Ok(book) => Some(BindingState {
                book,
                chain: ChainSource::read(read)
                    .map_err(|e| println!("906 companion Bind Demon chain unavailable ({e})"))
                    .ok(),
                channel: None,
                seed: D2Seed::for_unit(self.seed, 0),
            }),
            Err(e) => {
                println!("906 companion Bind Demon unavailable ({e})");
                None
            }
        };
    }

    fn bound_spec(
        &self,
        k: &UnitKind,
        body: &units::Unit,
        book: &BindingBook,
        rank: i32,
    ) -> Result<(Spec, units::Unit), String> {
        let mut spec = self
            .revives
            .as_ref()
            .ok_or("original monster AI tables unavailable")?
            .spec(k, 382)?;
        if !body.elem_add.is_empty() || !body.umods.is_empty() {
            return Err("bound elite modifier transfer unavailable".into());
        }
        let mut bound = body.clone();
        book.apply_affixes(&mut bound, k, rank)?;
        let Attack::Original(ref mut ranges) = spec.attack else {
            return Err("bound melee source missing".into());
        };
        book.physical(ranges, rank, bound.damage_pct_add);
        spec.skill = 382;
        spec.name = "Bind Demon".into();
        spec.pet_type = "binddemon".into();
        spec.max = 1;
        // The opener and each held refresh paid separately before a capture can publish.
        spec.mana256 = 0;
        Self::check_actor(&spec, k)?;
        Ok((spec, bound))
    }

    pub fn bind_pick(
        &self,
        enemies: &UnitRegistry,
        point: [f32; 3],
        owner: [f32; 3],
        grid: &impl PathGrid,
    ) -> Result<BindTarget, String> {
        if !point.into_iter().all(f32::is_finite) {
            return Err("invalid Bind Demon target point".into());
        }
        let (id, _) = enemies
            .segment_hit(point, point, 0.)
            .ok_or("Bind Demon requires a living demon under the cursor")?;
        let u = enemies.unit(id).ok_or("Bind Demon target disappeared")?;
        let state = self
            .binding
            .as_ref()
            .ok_or("Bind Demon tables unavailable")?;
        let ranks = ranks();
        let h = state.book.target(u, ranks)?;
        self.bound_spec(enemies.kind(u.kind), u, &state.book, ranks.effective)?;
        if !visible(owner, u.pos, grid) {
            return Err("Bind Demon line of sight blocked".into());
        }
        state.book.admit(h, ranks, enemies)?;
        Ok(h)
    }

    pub fn bind_open(
        &mut self,
        enemies: &UnitRegistry,
        h: BindTarget,
        owner: [f32; 3],
        grid: &impl PathGrid,
    ) -> Result<(), String> {
        self.bind_open_at(enemies, h, owner, grid, ranks())
    }

    pub(super) fn bind_open_at(
        &mut self,
        enemies: &UnitRegistry,
        h: BindTarget,
        owner: [f32; 3],
        grid: &impl PathGrid,
        ranks: BindRanks,
    ) -> Result<(), String> {
        let existing = self.binding.as_mut().and_then(|s| s.channel.take());
        if existing.as_ref().is_some_and(|(old, _, _)| *old != h) {
            return Err("Bind Demon channel target changed".into());
        }
        let u = enemies.unit(h.id).ok_or("Bind Demon target disappeared")?;
        let state = self
            .binding
            .as_ref()
            .ok_or("Bind Demon tables unavailable")?;
        if state.book.target(u, ranks)? != h || !visible(owner, u.pos, grid) {
            return Err("Bind Demon target changed or moved out of sight".into());
        }
        self.bound_spec(enemies.kind(u.kind), u, &state.book, ranks.effective)?;
        let state = self.binding.as_mut().expect("validated binding state");
        if existing.is_some() {
            state.channel = existing;
            return Ok(());
        }
        let channel = BindChannel::open(&state.book, h, ranks, enemies)?;
        crate::classfx::bind_demon_opened(owner, u.pos);
        let link = state.chain.as_ref().map(|source| source.started(u.pos));
        state.channel = Some((h, channel, link));
        Ok(())
    }

    pub(super) fn publish_bound(
        &mut self,
        book: &BindingBook,
        u: &units::Unit,
        k: &UnitKind,
        cap: i32,
        rank: i32,
    ) -> Result<u64, String> {
        let (spec, bound) = self.bound_spec(k, u, book, rank)?;
        // Use the same species' render assets and AI without mutating a previously registered kind.
        let index = self
            .actors
            .kind_index(&k.monstats)
            .unwrap_or_else(|| self.actors.add_kind(k.clone()));
        let id = self.create(spec, index, u.pos, |cost| cost == 0)?;
        let friendly = self
            .actors
            .unit_mut(id & !FRIENDLY_BIT)
            .expect("new bound actor");
        friendly.components = u.components;
        friendly.class = bound.class;
        friendly.facing = u.facing;
        friendly.hp_max = cap;
        // The shared summon initializer writes the same value to maxhp and hitpoints.
        // The later monpet program applies the species maxhp cap.
        friendly.hp256 = cap.saturating_mul(256);
        friendly.hp = cap;
        for (resist, inherited) in friendly.resist_add.iter_mut().zip(u.resist_add) {
            *resist = resist.saturating_add(inherited);
        }
        friendly.level_add = u.level_add;
        friendly.umods = bound.umods;
        friendly.damage_pct_add = bound.damage_pct_add;
        friendly.tohit_pct_add = bound.tohit_pct_add;
        friendly.velocity_pct_add = bound.velocity_pct_add;
        friendly.no_regen = u.no_regen;
        friendly.no_xp = true;
        let pet = self.pets.last_mut().expect("new bound pet");
        pet.max_life256 = friendly.hp256;
        pet.movement_rate = 1. + bound.velocity_pct_add as f32 / 100.;
        Ok(id)
    }

    pub fn bind_step(
        &mut self,
        enemies: &mut UnitRegistry,
        held: bool,
        owner: [f32; 3],
        grid: &impl PathGrid,
        dt: f32,
    ) -> BindProgress {
        let Some(mut state) = self.binding.take() else {
            return BindProgress::Ended;
        };
        let progress = if let Some((h, channel, link)) = state.channel.as_mut() {
            let target = enemies.unit(h.id);
            let same = held && target.is_some_and(|u| visible(owner, u.pos, grid));
            if let (Some(link), Some(target)) = (link, target) {
                link.follow(target.pos);
            }
            let effective = channel.effective_rank();
            channel.advance(
                &state.book,
                enemies,
                same.then_some(*h),
                dt,
                &mut state.seed,
                |u, k, cap| {
                    self.publish_bound(&state.book, u, k, cap, effective)
                        .is_ok()
                },
            )
        } else {
            BindProgress::Ended
        };
        if progress != BindProgress::Holding {
            state.channel = None;
        }
        self.binding = Some(state);
        progress
    }

    pub fn bind_interrupt(&mut self) {
        if let Some(state) = &mut self.binding {
            state.channel = None;
        }
    }
}
