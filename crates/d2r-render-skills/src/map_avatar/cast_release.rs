//! Additional cases for the installed Fire Ball test, sharing its bound catalogue and clock.

use super::{Avatars, CastOutcome};
use crate::attack::ModeTables;
use crate::classfx::{chain_lightning, fire_ball, teleport};
use crate::map_particles::castapi::chainlightning::CHAIN_PROGRAM;
use crate::map_particles::{ParticleFrameStats, ParticleStreamer, cast, castapi};
use crate::runcast::waits;
use d2r_game::teleport_rules;
use std::path::Path;

pub(super) fn check_releases(
    avatars: &mut Avatars,
    tables: &ModeTables,
    streamer: &mut ParticleStreamer,
    root: &Path,
    marker: &cast::Release,
) {
    const DT: f32 = 1.0 / 60.0;
    let view = glam::Mat4::IDENTITY.to_cols_array();
    let projection = glam::Mat4::from_scale(glam::Vec3::splat(1.0 / 256.0)).to_cols_array();
    let (at, target) = ([129., 0., 129.], [129., 0., 159.]);
    assert_eq!(marker.time, 1.0 / 3.0);
    assert!(teleport_rules::enabled());
    for skill in [chain_lightning::ID, teleport::ID] {
        cast::status(skill).expect("bound Sorceress effect");
        assert_eq!(
            crate::classfx::action_projectile_class(skill),
            Some("sor")
        );
    }

    // Both actions are at point 7. Sequence 12 runs 19 points, SC runs 14 frames
    // and ends a tick early. At 60 Hz the first frames due are 17, 12 and 10.
    // None exercises the installed hth_cast marker without a classic schedule.
    for (skill, fcr, step, action, cycle, due) in [
        (chain_lightning::ID, Some(0), 256, 7, 19, 17),
        (chain_lightning::ID, Some(70), 368, 5, 14, 12),
        (chain_lightning::ID, Some(200), 448, 4, 11, 10),
        (chain_lightning::ID, None, 0, 0, 0, 20),
        (teleport::ID, Some(70), 368, 5, 9, 12),
        (fire_ball::ID, Some(70), 368, 5, 9, 12),
    ] {
        assert!(avatars.active_actor().action().is_none());
        let timing = fcr.map(|fcr| {
            let t = tables.spell_timing(1, skill, "hth", Some(fcr)).unwrap();
            assert_eq!(
                (t.action_ticks, t.cycle_ticks),
                (action, cycle),
                "{}",
                t.source
            );
            assert_eq!(t.hd_rate, Some(step as f32 / 256.0));
            t
        });
        let result = avatars.cast_with_timing(skill, at, target, timing, false);
        assert!(
            matches!(&result, CastOutcome::Started { clip: Some(c) } if c == "hth_cast"),
            "{result:?}"
        );
        let [(cast, stamp)]: [_; 1] = avatars.take_casts_with_actions().try_into().unwrap();
        assert_eq!(
            (cast.skill, cast.release_delay_s),
            (skill, action as f32 / 25.0)
        );
        assert_eq!(
            stamp.unwrap(),
            avatars.active_actor().action_stamp().unwrap()
        );
        cast::attach_actor_cast(streamer, root, avatars, &cast, stamp);
        assert_eq!(waits(), 1);
        assert_eq!(cast::tickers(), 0);

        let mut bolts = Vec::new();
        let mut jumps = Vec::new();
        for frame in 1..=60 {
            cast::advance_clock(DT);
            avatars.set_player(at, false, DT);
            // Only Fire Ball opts into action stamps. Restart the very same installed
            // clip before release so the clip name alone cannot identify the old cast.
            if skill == fire_ball::ID && frame == 1 {
                avatars.active_actor_mut().play_action("hth_cast").unwrap();
                assert_ne!(avatars.active_actor().action_stamp(), stamp);
            }
            cast::release_due(streamer, root, avatars);
            let now = cast::clock(f64::NAN);
            let waiting = skill != fire_ball::ID && frame < due;
            assert_eq!(
                waits(),
                usize::from(waiting),
                "skill {skill} {fcr:?} frame {frame}"
            );
            if frame <= due {
                let starting = skill == chain_lightning::ID && frame == due;
                assert_eq!(
                    cast::tickers(),
                    usize::from(starting),
                    "skill {skill} frame {frame}"
                );
            }
            for jump in teleport_rules::take_due(now) {
                assert_eq!((jump.origin, jump.target, jump.at), (at, target, now));
                teleport::jump(false).expect("drop held cost without placing the player");
                jumps.push(frame);
            }
            streamer.select(now, &view, &projection, &mut ParticleFrameStats::default());
            for event in castapi::take_missile_events() {
                if event.kind != castapi::MissileEventKind::Spawn {
                    continue;
                }
                assert_ne!(
                    event.missile,
                    fire_ball::MISSILE,
                    "superseded Fire Ball released"
                );
                if event.missile != chain_lightning::MISSILE {
                    continue;
                }
                let fx = streamer
                    .casts
                    .iter()
                    .find(|f| f.serial() == event.id)
                    .unwrap();
                assert!(fx.report.program.eq_ignore_ascii_case(CHAIN_PROGRAM));
                assert_eq!(fx.report.live_ticks, 1);
                let release = fx.report.release.as_ref().unwrap();
                assert_eq!(release.bone, marker.bone);
                assert!(
                    release.time <= 0.0,
                    "second delay of {} s after release",
                    release.time
                );
                bolts.push(frame);
            }
        }
        // Frame zero starts the ticker. Its first leg is created on game tick 1,
        // ceil(60 / 25) redraws later, with no remaining HD marker delay.
        let expected_bolt = (skill == chain_lightning::ID).then_some(due + 3);
        let expected_jump = (skill == teleport::ID).then_some(due);
        assert_eq!(bolts, expected_bolt.as_slice(), "skill {skill} {fcr:?}");
        assert_eq!(jumps, expected_jump.as_slice(), "skill {skill} {fcr:?}");
        println!(
            "cast-rate skill {skill} FCR {fcr:?} due {due} bolts {bolts:?} jumps {jumps:?}"
        );
        cast::clear_class_casts(streamer);
        streamer.select(
            cast::clock(f64::NAN),
            &view,
            &projection,
            &mut ParticleFrameStats::default(),
        );
        castapi::take_missile_events();
    }
}
