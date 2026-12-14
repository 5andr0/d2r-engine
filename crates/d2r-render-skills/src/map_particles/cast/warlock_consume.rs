//! The confirmed player owns this layer independently of the sacrificed monster.
//! The usual caster overlay and other players' holds survive removal.

use super::{CastFx, MissilePlan, Release, State, druid_context};
use crate::classfx::bind_oath;
use crate::map_particles::castapi::EffectUnit;

pub(super) fn retire(player: u32, effects: &mut [CastFx]) {
    for fx in effects {
        if bind_oath::retire(player, fx.other, &mut fx.report) {
            fx.overlay = false;
        }
    }
}

// Release the borrow of the shared plan before binding the instance.
pub(super) struct Prepared {
    unit: EffectUnit,
    release: Release,
}

pub(super) fn prepare(plan: &MissilePlan, origin: [f32; 3]) -> Result<Prepared, String> {
    let cast = druid_context(origin);
    Ok(Prepared {
        unit: bind_oath::consume_unit(plan, &cast)?,
        release: cast.release,
    })
}

impl Prepared {
    pub(super) fn effect(self, state: &mut State) -> Result<CastFx, String> {
        let mut fx = CastFx::fx_of_unit(state, self.unit, &self.release, None, 0, 1)
            .map_err(|error| error.to_string())?;
        // The common confirmed-event tail assigns other for caster_follow.
        fx.overlay = true;
        fx.motion = None;
        Ok(fx)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SKILLS_TXT, WarlockEvent, int, tsv_rows};
    use super::*;
    use crate::classfx::{class_buff_plan, class_caster};
    use crate::map_particles::castapi::{
        castoverlay::OVERLAY_TXT,
        state::{STATES_TXT, plan_of_buff},
    };

    #[test]
    fn native_warlock_consume_dispatch_rejects_the_timed_viewer_plan() {
        use WarlockEvent::*;
        assert_eq!(ConsumeApplied.start_skill().unwrap(), Some(381));
        assert_eq!(ConsumeRemoved.start_skill().unwrap(), None);

        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(SKILLS_TXT).unwrap());
        let states = tsv_rows(&read(STATES_TXT).unwrap());
        let overlays = tsv_rows(&read(OVERLAY_TXT).unwrap());
        let row = skills.iter().find(|r| int(r, "*Id") == Some(381)).unwrap();
        let caster = class_caster(&read, row, &overlays);
        let buff = class_buff_plan(&read, 381, row, &states, &overlays, &caster).unwrap();
        let plan = plan_of_buff(&buff);
        assert_eq!(plan.missile, "consume_overlay");
        assert_eq!(plan.range_frames, 1000.);
        assert!(prepare(&plan, [1., 2., 3.]).is_err());
    }
}
