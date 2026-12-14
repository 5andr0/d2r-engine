//! Connected 0x73 view entry. The server owns gameplay and supplies the remaining missile countdown.
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use d2r_game::missile_collision::{UnknownPolicy, maker_walk, move_test_mask};
use d2r_game::units::HD_UNITS_PER_SUBTILE;
use d2r_game::walkability::CollisionGrid;

use crate::map_particles::cast::CastFx;
use crate::map_particles::castapi::chargedbolt::{PATH_HIGH_SEED, Seed};
use crate::map_particles::castapi::firewall::{CHILD_RANGE, dir_q12, firewall_velocity};
use crate::world_frame::RevealedMissile;
use crate::world_host::generated;

const TICK_MS: u64 = 40;
const CHILD_LIFE: Duration = Duration::from_millis(CHILD_RANGE as u64 * TICK_MS);

#[derive(Default)]
pub(super) struct MissileViews {
    makers: Vec<RevealedMissile>,
    effects: Vec<MissileEffect>,
}

struct MissileEffect {
    missile: u16,
    owner: (u8, u32),
    ground: [f32; 2],
    begins: Instant,
    expires: Instant,
    light: bool,
}

impl MissileViews {
    pub(super) fn push(&mut self, wall: RevealedMissile, collision: &OnceLock<Option<std::sync::Arc<CollisionGrid>>>) {
        if wall.first_point_xz.is_none() {
            self.effects.push(MissileEffect {
                missile: wall.missile, owner: wall.owner, ground: wall.ground_xz,
                begins: wall.received, expires: wall.expires, light: true,
            });
            return;
        }
        if collision.get().is_none() {
            if let Err(err) = generated::start_collision_job() {
                eprintln!("world: Fire Wall collision worker: {err}");
                return;
            }
        }
        self.makers.push(wall);
    }

    pub(super) fn clear(&mut self) {
        self.makers.clear();
        self.effects.clear();
    }

    pub(super) fn frame(
        &mut self, collision: &OnceLock<Option<std::sync::Arc<CollisionGrid>>>, floor: &impl Fn(f32, f32) -> Option<f32>,
        evidence_cache: &OnceLock<crate::world_host::walk_grid_observation::GridEvidence>,
        now: Instant, casts: &mut Vec<CastFx>,
    ) {
        self.makers.retain(|maker| now < maker.expires + CHILD_LIFE);
        if !self.makers.is_empty() {
            if collision.get().is_none()
                && let Some(result) = generated::try_plan_collision()
            {
                match result {
                    Ok((grid, _, evidence)) => {
                        if let Some(evidence) = evidence {
                            let _ = evidence_cache.set(evidence);
                        }
                        let _ = collision.set(Some(std::sync::Arc::new(grid)));
                    }
                    Err(err) => {
                        eprintln!("world: Fire Wall collision: {err}");
                        self.makers.clear();
                    }
                }
            }
            if let Some(result) = collision.get() {
                for maker in self.makers.drain(..) {
                    if let Some(grid) = result {
                        self.effects.extend(maker_flames(grid, maker));
                    }
                }
            }
        }
        self.effects.retain(|flame| {
            let remaining = flame.expires.saturating_duration_since(now);
            if remaining.is_zero() {
                return false;
            }
            if now < flame.begins {
                return true;
            }
            let [x, z] = flame.ground;
            let Some(y) = floor(x, z) else { return true };
            match CastFx::revealed_missile(flame.missile, crate::unit_ray::feet([x, z], y), remaining.as_secs_f32(), flame.owner, flame.light) {
                Ok(Some(fx)) => casts.push(fx),
                Ok(None) => return true,
                Err(err) => eprintln!("world: revealed missile {} owner {}/{}: {err}", flame.missile, flame.owner.0, flame.owner.1),
            }
            false
        });
    }
}

fn maker_flames(grid: &CollisionGrid, maker: RevealedMissile) -> impl Iterator<Item = MissileEffect> {
    let cell = |xz: [f32; 2]| xz.map(|x| (x / HD_UNITS_PER_SUBTILE).floor() as i32);
    let start = cell(maker.ground_xz);
    let aim = maker.first_point_xz.map(cell).unwrap_or(start);
    let ticks = (maker.expires.duration_since(maker.received).as_millis() / u128::from(TICK_MS)) as i32;
    // Installed firewallmaker 68: Vel 12, VelLev and Accel zero, Size 1, CollideType 8.
    let velocity = i64::from(firewall_velocity(12));
    let step = dir_q12(start, aim).map(|d| i64::from(d) * velocity / 256);
    let start_q16 = start.map(|c| i64::from(c) * 65536 + 32768);
    let walk = maker_walk(grid, start_q16, step, ticks, 1, move_test_mask(8), UnknownPolicy::Block);
    let mut rng = view_rng(maker.owner, start, aim);
    walk.births.into_iter().map(move |(tick, pos)| {
        let missile = [104, 105, 69][(rng.roll() % 3) as usize];
        let light = rng.roll() % 4 == 0; // Installed CltParam1; Classic sets NO_LIGHT on nonzero rolls.
        let begins = maker.received + Duration::from_millis((tick as u64 + 1) * TICK_MS);
        MissileEffect {
            missile, owner: maker.owner, ground: pos.map(|p| p as f32 * (HD_UNITS_PER_SUBTILE / 65536.0)),
            begins, expires: begins + CHILD_LIFE, light,
        }
    })
}

fn view_rng(owner: (u8, u32), start: [i32; 2], aim: [i32; 2]) -> Seed {
    // Recreated missiles get a client-local seed. The wire has no original seed.
    // Use this view entry's owner and cells to initialize the same Classic roll sequence.
    let low = owner.1 ^ (start[0] as u32).rotate_left(7) ^ (start[1] as u32).rotate_left(19)
        ^ (aim[0] as u32).rotate_left(13) ^ aim[1] as u32;
    let mut rng = Seed { low, high: PATH_HIGH_SEED };
    rng.roll(); // View entry initializes the graphic animation frame before the first do function.
    rng
}
