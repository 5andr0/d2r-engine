//! One offline batch using the installed class plans, real cast admission and the player's Attack1 clock.
use super::*;
use crate::classes::{hero_classes, load_hero, paladin_starter};
use crate::classfx::holy_shield::visual::PACK_KEY as HSH_KEY;
use crate::classfx::paladin_might::stun_overlay::PACK_KEY;
use crate::classfx::paladin_might::stun_overlay::CONVERSION_KEY;
use crate::classfx::{self as class, paladin_might::NormalAttack};
use crate::corpse::LivingHandle;
use crate::map_particles::{buff, castapi as api};
use crate::map_units::{D2Seed, UnitKind, UnitRegistry, with_units};
use crate::map_viewer::{DepthConvention, FlyCamera, ORIGINAL_VFOV_DEG, perspective};
use crate::weaponcast::MountedWeaponStats;
use std::path::PathBuf;

struct PaladinPartPack(MissilePlan);
impl d2r_assets::prepared::Preparer for PaladinPartPack {
    fn kind(&self) -> String {
        format!("paladin-part-{}", self.0.skill)
    }
    fn version(&self) -> u32 {
        3
    }
    fn label(&self) -> String {
        self.0.skill_name.clone()
    }
    fn params(&self) -> Vec<u8> {
        self.0.program.as_bytes().to_vec()
    }
    fn prepare(
        &self,
        input: &d2r_assets::prepared::Inputs,
        out: &mut d2r_assets::prepared::Outputs,
    ) -> d2r_assets::Result<()> {
        use crate::prepared::packaging;
        let session = packaging::Session::new(input, "smite97")?;
        let spec = missile_pack_spec(&self.0);
        let options = missile_pack_options(
            &spec,
            &self.0,
            packaging::PackOptions {
                soft_all_records: true,
                painted_meshes: true,
                axial_quads: true,
                default_mesh_adapter: true,
                ..Default::default()
            },
        );
        packaging::pack_with(&session, &spec, &options, out).map(|_| ())
    }
}

#[test]
#[ignore = "requires the original game-file mirror and prepared player aura bundles"]
fn paladin_might_installed_attack_and_aura() {
    let game = PathBuf::from(std::env::var_os("D2R_PALADIN_GAME_FILES").unwrap());
    let bundles = PathBuf::from(std::env::var_os("D2R_PALADIN_BUNDLES").unwrap());
    let installed = d2r_assets::gamefiles::init(game.parent().unwrap()).unwrap();
    let read = |path: &str| installed.read(path).or_else(|e| {
        if path == "data/hd/overlays/monster/conversionaura.json" {
            let root = PathBuf::from(std::env::var_os("D2R_ROOT").unwrap()).join(".local/extracted");
            if let Ok(bytes) = std::fs::read(root.join(path)) { return Ok(bytes); }
        }
        Err(e)
    }).map_err(|e| format!("{path}: {e}"));
    let mut source = d2r_assets::source::ExtractedFolder::new(&game).unwrap();
    let paladin = hero_classes(&mut source)
        .unwrap()
        .into_iter()
        .find(|c| c.code == "pal")
        .unwrap();
    let mut hero = load_hero(&mut source, &paladin).unwrap();
    let sacrifice = hero.skills.iter().find(|e| e.id == 96).unwrap();
    assert_eq!(sacrifice.class, "pal");
    assert!(
        !sacrifice.passive && sacrifice.cast != crate::map_avatar::CastState::NotStarted
    );
    assert!(sacrifice.icon.is_some());
    let smite = hero.skills.iter().find(|s| s.id == 97).unwrap();
    assert_eq!(smite.clip.as_ref().unwrap().1, "1hs_skill1");
    assert!(
        smite.icon.is_some()
            && !smite.passive
            && smite.cast != crate::map_avatar::CastState::NotStarted
    );
    let gear = paladin_starter(&hero.equipment).unwrap();
    assert_eq!(gear.items, hero.equipment[&117].items);
    let shield_skill = hero.skills.iter().find(|s| s.id == 117).unwrap();
    assert_eq!(shield_skill.clip.as_ref().unwrap().1, "1hs_cast");
    assert!(shield_skill.icon.is_some() && !shield_skill.passive);
    assert_eq!(gear.items.off_hand.as_deref(), Some("buc"));
    let weapons = tsv_rows(&read("data/global/excel/weapons.txt").unwrap());
    let sword = weapons
        .iter()
        .find(|r| r.get("code") == gear.items.main_hand.as_ref())
        .unwrap();
    let weapon = MountedWeaponStats::from_row(sword, &gear.items.family).unwrap();
    assert_eq!(weapon.code, "ssd");
    assert_eq!(weapon.damage, [2, 7]);
    let mut actor = hero.actor;
    actor.set_locomotion_clips(&gear.idle, &gear.run).unwrap();
    let all_plans: BTreeMap<_, _> = class::class_plans(&read, true).into_iter().collect();
    let plans: BTreeMap<_, _> = all_plans.clone().into_iter()
        .filter(|(id, _)| matches!(*id, PACK_KEY | HSH_KEY | CONVERSION_KEY | 98 | 99 | 100 | 105 | 110 | 124))
        .collect();
    assert_eq!(plans.len(), 9);
    let cache = d2r_assets::prepared::Cache::open(
        &std::env::temp_dir().join("d2rvs-paladin-smite97-test"),
        d2r_assets::prepared::Mode::On,
    )
    .unwrap();
    let mut catalogue = Catalogue {
        effects: BTreeMap::new(),
    };
    let mut effects = BTreeMap::new();
    for plan in plans.values() {
        let plan = plan.as_ref().unwrap();
        let key = &plan.program;
        let clip = key
            .rsplit('/')
            .next()
            .unwrap()
            .strip_suffix(".particles")
            .unwrap()
            .to_ascii_lowercase();
        let bundles = if matches!(plan.skill, PACK_KEY | HSH_KEY | CONVERSION_KEY) {
            cache
                .ensure(
                    &PaladinPartPack(plan.clone()),
                    &d2r_assets::prepared::InstalledGame,
                )
                .unwrap()
                .dir
                .join("bundles")
        } else {
            bundles.clone()
        };
        let effect = super::super::ParticleEffect::load(
            key,
            &bundles.join(format!("fx-1137clip-{clip}")),
            bundles.parent().unwrap(),
        )
        .unwrap();
        effects.insert(
            key.clone(),
            Arc::new(NativeEffect::load(&game, effect.clone()).unwrap()),
        );
        catalogue.effects.insert(key.clone(), effect);
    }
    let old_state = STATE.lock().unwrap().replace(State {
        plans: all_plans,
        timelines: None,
        effects,
        announced: BTreeSet::new(),
        missiles: None,
        lazy: None,
    });
    let catalogue = Arc::new(catalogue);
    let origin = [49., 0., 51.];
    let view = FlyCamera::original_pose(origin).view();
    let proj = perspective(ORIGINAL_VFOV_DEG, DepthConvention::ReversedInfinite);
    class::select_aura(None);
    let avatar = AvatarId::Sorceress;
    let mut cues = BTreeSet::new();
    for id in [98, 99, 100, 102, 103, 104, 105, 108, 109, 110, 113, 114, 115, 118, 119, 120, 122, 123, 124, 125] {
        assert_eq!(class::select_aura(Some(id)), Some(id));
        assert!(cues.insert(class::paladin_aura_sound(id).unwrap()));
        for _ in 0..120 {
            assert_eq!(class::select_aura(Some(id)), None);
        }
        assert_eq!(class::select_aura(None), None);
        assert_eq!(class::select_aura(Some(id)), Some(id));
    }
    assert_eq!(class::select_aura(Some(97)), None);
    assert_eq!(class::paladin_aura_sound(97), None);
    class::paladin_resistance::installed_tests::player(&read);
    for id in [98, 99, 100, 105, 110, 124] {
        assert_eq!(class::select_aura(Some(id)), Some(id));
        assert_eq!(class::select_aura(Some(id)), None);
        assert_eq!(class::selected_aura(), id);
        buff::set_root_at(avatar, origin, 0., 0.);
        let cast = api::CastInput {
            origin,
            target: origin,
            facing: [0., 0., 1.],
            release: Release {
                time: 0.,
                bone: String::new(),
                offset: [0.; 3],
            },
            release_rel: None,
            clip: String::new(),
            clip_s: 0.,
            caster: None,
            grid: None,
        };
        let plan = plans[&id].as_ref().unwrap();
        if id == 98 {
            assert!(
                plan.program
                    .ends_with("/aura_might_back/FX_Might_Overlay.particles")
            );
        }
        let units = api::lookup_skill(id)
            .unwrap()
            .spawn(plan, &cast)
            .unwrap()
            .unwrap();
        assert_eq!(units.len(), 1);
        let mut unit = units.into_iter().next().unwrap();
        assert!(unit.life_s.is_infinite() && unit.hide_at_end && unit.running_for_life);
        assert_eq!((unit.anchor, unit.offset), (origin, [0.; 3]));
        unit.seed = Some(7);
        let pending = PendingCast {
            avatar,
            skill: id,
            origin,
            target: origin,
            release_delay_s: 0.,
        };
        let mut fx = CastFx::skill_unit(
            STATE.lock().unwrap().as_mut().unwrap(),
            &pending,
            plan,
            &cast,
            unit,
            0,
            1,
        )
        .unwrap();
        track_class_fx(std::slice::from_mut(&mut fx), id);
        let mut layers = BTreeSet::new();
        let mut bands = BTreeMap::<usize, ([f32; 3], [f32; 3])>::new();
        let mut drawn = 0;
        for i in 0..241 {
            let t = i as f64 / 60.;
            let x = ((t - 1.).clamp(0., 1.) * 4.) as f32;
            buff::set_root_at(avatar, [origin[0] + x, origin[1], origin[2]], 0., t);
            fx.step_at(&view, t).unwrap();
            if i == 240 {
                assert!((fx.path(4.).0[0] - 4.).abs() < 0.0001);
            }
            for (inst, records) in fx.draw(&catalogue).unwrap() {
                assert!(super::super::visible(&inst.world_bounds, &view, &proj));
                for (n, r) in records {
                    let effect = &catalogue.effects[&plan.program];
                    let cfg = &fx.effect.configs[n];
                    if super::super::export_frame_at(
                        &effect.records[n],
                        &r,
                        &inst.world,
                        &view,
                        &proj,
                        [1920, 1080],
                    )
                    .is_ok()
                    {
                        drawn += 1;
                        layers.insert(cfg.layer);
                        if id == 98 && i < 60 {
                            let b = bands
                                .entry(cfg.layer)
                                .or_insert(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
                            for axis in 0..3 {
                                let start = axis * 4;
                                let v = f32::from_le_bytes(
                                    r.sample[start..start + 4].try_into().unwrap(),
                                );
                                b.0[axis] = b.0[axis].min(v);
                                b.1[axis] = b.1[axis].max(v);
                            }
                        }
                    }
                }
            }
        }
        assert!(drawn > 0);
        if id == 105 || id == 110 {
            let (suffix, disks) = if id == 105 {
                ("/aura_resistcold/FX_resistcold_overlay.particles", [1, 8])
            } else {
                ("/aura_resistlight/FX_resistlight.particles", [1, 6])
            };
            assert!(plan.program.ends_with(suffix));
            assert!(disks.iter().all(|l| layers.contains(l)), "resistance aura {id} layers {layers:?}");
        }
        if id == 99 {
            assert!(plan.program.ends_with("/aura_prayer_back/FX_Prayer.particles"));
            assert_eq!(class::paladin_aura_sound(id).as_deref(), Some("paladin_aura_prayer"));
        }
        if id == 98 {
            assert_eq!(layers, BTreeSet::from([5, 9]));
            let eye_offset = FlyCamera::original_pose(origin)
                .forward()
                .map(|v| -4.75 * v);
            for layer in [5, 9] {
                let (lo, hi) = bands[&layer];
                for axis in 0..3 {
                    assert!(
                        ((lo[axis] + hi[axis]) * 0.5 - eye_offset[axis]).abs() < 0.0001,
                        "Might layer {layer} axis {axis} bounds {lo:?}..{hi:?}"
                    );
                }
                assert!((hi[1] - lo[1]).abs() < 0.0001);
            }
        }
        let mut streams = ParticleStreamer::new(catalogue.clone(), BTreeMap::new()).unwrap();
        streams.casts.push(fx);
        class::select_aura(None);
        assert!(
            streams
                .select(4.1, &view, &proj, &mut Default::default())
                .is_empty()
                && streams.casts.is_empty()
        );
        println!(
            "Paladin {id} root followed 4 HD, {drawn} exported records, layers {layers:?}, initial centers {bands:?}, retired"
        );
    }
    let skills = String::from_utf8(read(SKILLS_TXT).unwrap()).unwrap();
    let missiles = String::from_utf8(read(MISSILES_TXT).unwrap()).unwrap();
    let mut data = b"BMCOL151".to_vec();
    data.extend(64u32.to_le_bytes());
    data.extend(64u32.to_le_bytes());
    data.extend([0; 4096]);
    data.extend([1; 4096]);
    let grid = Arc::new(CollisionGrid::from_bmcol(&data).unwrap());
    let old_grid = api::collision();
    api::set_collision(Some(grid));
    let (old_units, target) = with_units(|r| {
        let old = std::mem::replace(r, UnitRegistry::new());
        let mut k = UnitKind::blank("zombie1", "zombie");
        k.corpse.hostile = true;
        k.hp_range = [10000; 2];
        let k = r.add_kind(k);
        let id = r.spawn(k, [51., 0., 51.], 0.);
        (old, LivingHandle::from(r.unit(id).unwrap()))
    });
    let hp = || with_units(|r| r.unit(target.id).unwrap().hp256);
    let mut attack = NormalAttack::default();
    actor.set_player(origin, false, 0.);
    for (start, release, rank, pct) in [
        (None, None, 1, 25),
        (Some(98), Some(98), 1, 65),
        (Some(98), Some(100), 5, 25),
        (Some(100), Some(98), 5, 105),
        (Some(98), Some(98), 20, 255),
        (Some(124), Some(124), 20, 25),
        (Some(98), None, 20, 25),
        (Some(113), Some(113), 4, 130),
        (Some(113), Some(98), 4, 95),
        (Some(113), None, 4, 25),
    ] {
        let tables =
            crate::map_monsters::damage_tables(&skills, &missiles, None, rank).unwrap();
        with_units(|r| r.set_damage_tables(Some(tables), D2Seed::for_unit(7, 0)));
        let range = weapon.damage.map(|d| {
            let d = d * 256;
            d + d * pct / 100
        });
        let mut hits = Vec::new();
        for _ in 0..24 {
            class::select_aura(start);
            let before = hp();
            assert!(attack.start(&mut actor, target, weapon.clone()));
            assert!(!attack.start(&mut actor, target, weapon.clone()));
            actor.set_player(origin, false, 6. / 25.);
            attack.tick(Some(&actor), Some(&weapon));
            assert!(attack.pending() && hp() == before);
            class::select_aura(release);
            actor.set_player(origin, false, 1. / 25. + 0.0001);
            attack.tick(Some(&actor), Some(&weapon));
            assert!(!attack.pending());
            let dealt = before - hp();
            if dealt != 0 {
                assert!(
                    (range[0]..range[1]).contains(&dealt),
                    "{dealt} vs {range:?}"
                );
                hits.push(dealt);
            }
            attack.tick(Some(&actor), Some(&weapon));
            assert_eq!(hp(), before - dealt);
            actor.set_player(origin, false, 1.);
        }
        assert!(!hits.is_empty());
        println!(
            "Paladin Attack selected {start:?} -> {release:?}, rank {rank}, total {pct}%, interval {range:?}, {} hits, HP loss {}..{}",
            hits.len(),
            hits.iter().min().unwrap(),
            hits.iter().max().unwrap()
        );
    }
    let before = hp();
    assert!(attack.start(&mut actor, target, weapon.clone()));
    actor.set_player(origin, false, 7. / 25. + 0.0001);
    attack.tick(Some(&actor), None);
    assert!(!attack.pending() && before == hp());
    actor.set_player(origin, false, 1.);
    assert!(!attack.start(
        &mut actor,
        LivingHandle {
            life_generation: target.life_generation.wrapping_add(1),
            ..target
        },
        weapon.clone()
    ));
    crate::classfx::paladin_might::tests::stock_sacrifice(
        &mut actor, &weapon, target, origin, &skills, &missiles, &read,
    );
    // The paid Smite cases share this actor. A previous skill suite may have spent its mana.
    crate::map_player_hit::select_player_mana_class("Paladin");
    let entry_mana = crate::map_player_hit::current_player_mana().unwrap();
    super::teeth_tests::set_mana(entry_mana.max256, false);
    println!("Smite paid fixture: {} -> {} Q8 mana", entry_mana.current256, entry_mana.max256);
    let mut stunned_fx = None;
    crate::classfx::paladin_might::tests::stock_smite(
        &mut actor,
        &weapon,
        origin,
        &skills,
        &missiles,
        |units| {
            assert_eq!(units.len(), 1);
            let unit = units.into_iter().next().unwrap();
            assert_eq!(unit.program, plans[&PACK_KEY].as_ref().unwrap().program);
            assert!(!unit.hide_at_end);
            let motion = unit.motion.clone();
            let mut fx = CastFx::equipment_fx(&game, &catalogue, unit).unwrap();
            let mut draws = 0;
            for frame in 0..61 {
                fx.step_at(&view, frame as f64 / 60.).unwrap();
                for (instance, records) in fx.draw(&catalogue).unwrap() {
                    let effect = &catalogue.effects[&instance.key];
                    for (n, record) in records {
                        if super::super::export_frame_at(
                            &effect.records[n],
                            &record,
                            &instance.world,
                            &view,
                            &proj,
                            [1920, 1080],
                        )
                        .is_ok()
                        {
                            draws += 1;
                        }
                    }
                }
            }
            assert!(
                draws > 0,
                "stunned owner produced no installed draw records"
            );
            println!("Smite stun: {draws} original CPU records exported at 1920x1080");
            stunned_fx = Some(fx);
            motion
        },
    );
    super::teeth_tests::set_mana(entry_mana.current256, false);
    let mut stunned_fx = stunned_fx.unwrap();
    for frame in 61..=661 {
        stunned_fx.step_at(&view, frame as f64 / 60.).unwrap();
        if stunned_fx.report.finished {
            break;
        }
    }
    assert!(stunned_fx.report.finished);
    let mut streams = ParticleStreamer::new(catalogue.clone(), BTreeMap::new()).unwrap();
    streams.casts.push(stunned_fx);
    assert!(
        streams
            .select(12., &view, &proj, &mut Default::default())
            .is_empty()
    );
    assert!(streams.casts.is_empty());
    hero.actor = actor;
    let mut avatars = Avatars::load(&mut source).unwrap();
    avatars.switch(AvatarId::Sorceress);
    avatars.swap_hero(&mut hero);
    class::paladin_might::tests::stock_holy_shield(
        &mut avatars,
        &weapon,
        origin,
        &skills,
        &missiles,
    );
    stock_holy_shield_visual(&mut avatars, &mut streams, origin, &view, &proj);
    crate::map_cows::companions::might_test::installed(&read);
    avatars.switch(AvatarId::Sorceress);
    let (motion, unit) = class::paladin_might::tests::stock_conversion(avatars.active_actor_mut(), &weapon, origin, &read);
    let mut fx = CastFx::equipment_fx(&game, &catalogue, unit).unwrap();
    let mut records = 0;
    for i in 0..120 {
        fx.step_at(&view, f64::from(i) / 60.).unwrap();
        for (instance, draw) in fx.draw(&catalogue).unwrap() {
            for (index, packet) in draw {
                if super::super::export_frame_at(&catalogue.effects[&instance.key].records[index], &packet,
                    &instance.world, &view, &proj, [1920,1080]).is_ok() { records += 1; }
            }
        }
    }
    assert!(records > 0, "original Conversion overhead effect emitted no records");
    with_units(|r| r.step_frames(400. / 25.));
    motion.advance_to(16.);
    assert_eq!(motion.end_s(), Some(16.));
    println!("Conversion 116 original overlay {records} records over two seconds, retired on state expiry");
    class::select_aura(None);
    with_units(|r| *r = old_units);
    api::set_collision(old_grid);
    *STATE.lock().unwrap() = old_state;
}

fn stock_holy_shield_visual(
    av: &mut Avatars,
    stream: &mut ParticleStreamer,
    origin: [f32; 3],
    view: &M4,
    proj: &M4,
) {
    use crate::classfx::holy_shield as shield;
    use crate::weaponcast::{Held, HeroEquipment, request_hero_equipment};
    let root = PathBuf::from(std::env::var_os("D2R_ROOT").unwrap());
    let mut held = Held::load(&root).unwrap();
    let equipment = HeroEquipment {
        main_hand: Some("ssd".into()),
        off_hand: Some("buc".into()),
        family: "1hs".into(),
    };
    request_hero_equipment("pal", Some(&equipment));
    held.tick(av, 0.);
    assert_eq!(
        av.active_actor().equipment_layer.as_ref().unwrap().clip,
        "1hs_shield_additive"
    );
    crate::map_player_hit::set_unlimited_cast_mana(true);
    let cast = |av: &mut Avatars| {
        let actor = av.active_actor();
        let prepared =
            shield::prepare(true, "1hs_cast", actor.set().duration("1hs_cast").unwrap()).unwrap();
        assert!(matches!(
            av.cast(117, origin, origin),
            crate::map_avatar::CastOutcome::Started { clip: Some(_) }
        ));
        shield::begin(prepared);
    };
    let tick = |av: &mut Avatars, dt, at, moving| {
        advance_clock(dt);
        av.set_player(at, moving, dt);
        let actor = av.active_actor();
        shield::tick(
            true,
            || true,
            actor.action(),
            actor.action_time().unwrap_or_default(),
        );
    };
    av.set_player(origin, false, 1.);
    cast(av);
    tick(av, 0.361, origin, false);
    held.holy_shield_frame(av, stream);
    assert_eq!(stream.casts.len(), 1);
    let serial = stream.casts[0].serial();
    let mut count = 0;
    let mut light_frames = 0;
    let mut core_positions = Vec::new();
    let mut lights = crate::map_lights::MapLightSources::default();
    let mut poses = Vec::new();
    let mut layers = std::collections::BTreeSet::new();
    let effect =
        bound_effect("data/hd/vfx/particles/items/paladin/holyshield/fx_holyshield.particles")
            .unwrap();
    for frame in 0..120 {
        let at = [
            origin[0] + (frame as f32 / 20.).max(0.),
            origin[1],
            origin[2],
        ];
        tick(av, 1. / 60., at, frame >= 30);
        held.holy_shield_frame(av, stream);
        assert_eq!(stream.casts.len(), 1);
        assert_eq!(stream.casts[0].serial(), serial);
        let pose = held
            .holy_shield_render_test()
            .expect("hsh replaces buckler color/shadow staging only");
        poses.push(pose);
        held.holy_shield_core(stream, view, clock(0.));
        if let Some(world) = held.holy_shield_core_world() {
            assert!(world.iter().all(|v| v.is_finite()));
            core_positions.push(world[12]);
        }
        for d in stream.select(clock(0.), view, proj, &mut Default::default()) {
            let instance = &stream.instances[&d.instance];
            let record = &stream.catalogue.effects[&instance.key].records[d.record];
            super::super::export_frame_at(
                record,
                d.data.as_ref().unwrap(),
                &instance.world,
                view,
                proj,
                [1920, 1080],
            )
            .unwrap();
            layers.insert(effect.configs[d.record].layer);
            count += 1;
        }
        let (admitted, _, _) = crate::map_particle_lights::cast_lights(
            stream
                .casts
                .iter()
                .filter_map(CastFx::light_input),
            &mut lights,
            frame,
        );
        light_frames += usize::from(admitted > 0);
    }
    assert_eq!(
        effect.configs.len(),
        4,
        "the four source Uber records are particle draws"
    );
    assert!(
        count > 0 && light_frames > 0,
        "{count} particle records, {light_frames} light frames"
    );
    assert!(
        core_positions.len() > 1,
        "original Standard shield face absent"
    );
    assert!((core_positions.last().unwrap() - core_positions.first().unwrap()).abs() > 3.);
    assert!((poses.last().unwrap().0[0] - poses[0].0[0]).abs() > 3.);
    assert!(poses.windows(2).any(|w| w[0].1 != w[1].1));
    cast(av);
    tick(av, 0.361, origin, false);
    held.holy_shield_frame(av, stream);
    assert_eq!(stream.casts[0].serial(), serial);
    request_hero_equipment("pal", None);
    held.tick(av, 0.);
    held.holy_shield_frame(av, stream);
    assert!(stream.casts[0].report.finished && held.holy_shield_render_test().is_none());
    assert!(
        stream
            .select(clock(0.), view, proj, &mut Default::default())
            .is_empty()
    );
    request_hero_equipment("pal", Some(&equipment));
    held.tick(av, 0.);
    held.holy_shield_frame(av, stream);
    assert!(held.holy_shield_render_test().is_some());
    tick(av, 31., origin, false);
    held.holy_shield_frame(av, stream);
    assert!(stream.casts[0].report.finished && held.holy_shield_render_test().is_none());
    assert!(
        stream
            .select(clock(0.), view, proj, &mut Default::default())
            .is_empty()
    );
    assert_eq!(held.presented_codes_test(), ["buc", "ssd"]);
    assert!(held.holy_shield_core_world().is_none());
    crate::map_particle_lights::cast_lights(
        stream
            .casts
            .iter()
            .filter_map(CastFx::light_input),
        &mut lights,
        121,
    );
    assert!(lights.points.is_empty());
    request_hero_equipment("pal", Some(&equipment));
    held.tick(av, 0.);
    cast(av);
    tick(av, 0.361, origin, false);
    held.holy_shield_frame(av, stream);
    assert!(held.holy_shield_render_test().is_some());
    av.switch(AvatarId::Diablo);
    held.holy_shield_frame(av, stream);
    assert!(stream.casts[0].report.finished && held.holy_shield_render_test().is_none());
    request_hero_equipment("sor", None);
    crate::map_player_hit::set_unlimited_cast_mana(false);
    println!(
        "Holy Shield hsh: {count} original Uber draws across layers {layers:?}, {} original Standard core poses, {light_frames} frames with the original light, posed shield follows movement, recast shares serial, stow and expiry hard kill, sword retained",
        core_positions.len()
    );
}
