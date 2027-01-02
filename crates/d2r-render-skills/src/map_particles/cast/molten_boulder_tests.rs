use super::*;
use crate::map_avatar::CastOutcome;
use crate::map_particles::castapi::{self, MissileEventKind};
use crate::map_player_hit as player;
use crate::map_units::{D2Seed, UnitEventKind, UnitKind, UnitRegistry, with_units};
use crate::prepared::packaging;
use d2r_assets::prepared::{Cache, InstalledGame, Inputs, Mode, Outputs, Preparer};

const ID: u32 = 229;
const ROLL: &str = "moltenboulder";
const FIRE: &str = "moltenboulderfirepath";
const FRAGMENT: &str = "moltenboulder-flyingrocks";

struct BoulderPack(MissilePlan);

impl Preparer for BoulderPack {
    fn kind(&self) -> String { "boulder-test".into() }
    fn label(&self) -> String { "Molten Boulder rolling and ground-fire source".into() }
    fn version(&self) -> u32 { 3 }
    fn params(&self) -> Vec<u8> { self.0.program.as_bytes().to_vec() }

    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let mut files = Outputs::default();
        let session = packaging::Session::new(input, "boulder-test")?;
        let options = packaging::PackOptions {
            soft_all_records: true, painted_meshes: true, axial_quads: true,
            default_mesh_adapter: true, variant_seeds: variant_seeds(), ..Default::default()
        };
        for part in unique_programs(std::slice::from_ref(&self.0)) {
            let spec = missile_pack_spec(part);
            packaging::pack_with(&session, &spec, &missile_pack_options(&spec, part, options.clone()), &mut files)?;
        }
        let caster = caster_spec(self.0.caster.as_ref().unwrap());
        let host = EffectOverlay { sim: caster.sim.clone() };
        let options = packaging::PackOptions { host: Some(packaging::SimulationHost(Arc::new(host))), ..options };
        packaging::pack_with(&session, &caster, &options, &mut files)?;
        // The isolated effect loader opens bundle paths directly, including small files.
        for (name, data) in files.into_files() {
            out.put_streamed(&name, data)?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires installed D2R and the offline shader translator"]
fn installed_molten_boulder_ordinary_release_moves_emits_and_hits() {
    let root = PathBuf::from(std::env::var_os("D2R_ROOT").unwrap());
    let extracted = root.join(EXTRACTED);
    let game = d2r_assets::gamefiles::require();
    let read = |path: &str| game.read(path).map_err(|error| error.to_string());
    let plan = crate::classfx::class_plans(&read, true)
        .into_iter().find(|(id, _)| *id == ID).unwrap().1.unwrap();
    assert_eq!((&*plan.missile, plan.range_frames), (ROLL, 50.));
    let fire = &plan.subs[0].plan;
    assert_eq!((&*fire.missile, fire.range_frames), (FIRE, 37.));
    let rock = &plan.subs[1].plan;
    assert_eq!((&*rock.missile, rock.vel, rock.range_frames), (FRAGMENT, 15, 42.));
    let cache = Cache::open(&std::env::temp_dir().join(format!("boulder-pack-{}", std::process::id())), Mode::On).unwrap();
    let entry = cache.ensure(&BoulderPack(plan.clone()), &InstalledGame).unwrap();
    let caster = plan.caster.as_ref().unwrap();
    let mut catalogue = Catalogue { effects: BTreeMap::new() };
    let mut effects = BTreeMap::new();
    for (name, key) in plan.all().into_iter().map(|part| (&part.program, part.bundle_key()))
        .chain(std::iter::once((&caster.program, caster.bundle_key())))
    {
        let bundle = entry.path(&format!("bundles/fx-{key}"));
        let effect = ParticleEffect::load(name, &bundle, &entry.path("")).unwrap();
        catalogue.effects.insert(name.clone(), effect.clone());
        effects.insert(name.clone(), Arc::new(NativeEffect::load(&extracted, effect).unwrap()));
    }
    let (skills, missiles) = (read(SKILLS_TXT).unwrap(), read(MISSILES_TXT).unwrap());
    let (monsters, sizes) = (read("data/global/excel/monstats.txt").unwrap(), read("data/global/excel/monstats2.txt").unwrap());
    let damage = crate::map_monsters::damage_tables(
        &String::from_utf8_lossy(&skills), &String::from_utf8_lossy(&missiles), None, 1,
    ).unwrap();
    install_cast_state(State {
        plans: BTreeMap::from([(ID, Ok(plan))]), timelines: Some(json_of(&read, SORC_TIMELINES).unwrap()),
        effects, announced: BTreeSet::new(), missiles: Some(Arc::new(d2r_game::skills::Tsv::parse(&missiles))), lazy: None,
    });
    let mut assets = d2r_assets::source::ExtractedFolder::new(extracted).unwrap();
    let mut avatars = Avatars::load(&mut assets).unwrap();
    let druid = crate::classes::hero_classes(&mut assets).unwrap().into_iter().find(|class| class.code == "dru").unwrap();
    let mut hero = crate::classes::load_hero(&mut assets, &druid).unwrap();
    avatars.swap_hero(&mut hero);
    player::note_tables_from(&read);
    player::select_player_mana_class("Druid");
    player::with_player(229, |_| ()).unwrap();
    let origin = [41., 0., 65.];
    let view = glam::Mat4::IDENTITY.to_cols_array();
    let projection = glam::Mat4::from_scale(glam::Vec3::splat(1. / 256.)).to_cols_array();
    let catalogue = Arc::new(catalogue);
    let old_grid = castapi::collision();
    let old_registry = with_units(|registry| std::mem::replace(registry, UnitRegistry::new()));
    advance_clock(0.);

    for (mana, unlimited, wall, interrupted, large) in [
        (20, false, false, false, false), (20, false, true, false, false),
        (0, false, false, false, false), (20, false, false, true, false),
        (0, true, false, false, true), (0, true, false, false, false),
    ] {
        let mut streamer = ParticleStreamer::new(catalogue.clone(), BTreeMap::new()).unwrap();
        let mut flags = vec![0; 96 * 96];
        if wall {
            for row in flags.chunks_exact_mut(96) {
                row[23] = d2r_game::missile_collision::mask::MISSILE_BARRIER;
            }
        }
        castapi::set_collision(Some(Arc::new(CollisionGrid {
            width: 96, height: 96, flags, known: vec![1; 96 * 96], sha256: String::new(),
        })));
        let (target, neighbour) = with_units(|registry| {
            *registry = UnitRegistry::new();
            registry.set_damage_tables(Some(damage.clone()), D2Seed::for_unit(229, 0));
            let name = if large { "brute1" } else { "zombie1" };
            let (mut kind, _) = crate::map_monsters::kind_from_tables(UnitKind::blank(name, name),
                &String::from_utf8_lossy(&monsters), &String::from_utf8_lossy(&sizes));
            kind.corpse.hostile = true;
            kind.hp_range = [1000, 1000];
            kind.damage_regen = 0;
            let kind = registry.add_kind(kind);
            (registry.spawn(kind, [71., 0., 65.], 0.),
             large.then(|| registry.spawn(kind, [71., 0., 73.], 0.)))
        });
        super::teeth_tests::set_mana(mana * 256, unlimited);
        avatars.set_player(origin, false, 0.);
        let report = avatars.cast(ID, origin, [105., 0., 65.]);
        assert!(matches!(report, CastOutcome::Started { clip: Some(ref clip) } if clip == "hth_cast"), "{report:?}");
        let [cast]: [_; 1] = avatars.take_casts().try_into().ok().unwrap();
        let start = clock(0.);
        attach(&mut streamer, &root, &avatars, &cast);
        assert_eq!(player::current_player_mana().unwrap().current256, mana * 256);
        assert!(streamer.casts.iter().all(|fx| fx.overlay));

        let mut cues = Vec::new();
        let mut roll_start = Vec::new();
        let mut roll_end = Vec::new();
        let mut ground_positions = BTreeSet::new();
        let mut draws = [0; 4];
        let mut chip_drawn = BTreeSet::new();
        let mut fragments = BTreeMap::new();
        let mut fragment_ends = BTreeMap::new();
        let mut fragment_movement = BTreeMap::<u64, BTreeSet<[u32; 2]>>::new();
        for frame in 0..540 {
            advance_clock(1. / 60.);
            avatars.set_player(origin, false, 1. / 60.);
            if interrupted && frame == 5 {
                avatars.active_actor_mut().play_action("hth_run").unwrap();
            }
            release_due(&mut streamer, &root, &avatars);
            let now = clock(0.);
            for draw in streamer.select(now, &view, &projection, &mut ParticleFrameStats::default()) {
                if let Some(fx) = streamer.casts.iter().find(|fx| fx.serial == draw.instance) {
                    if fx.report.missile_row == ROLL {
                        draws[0] += 1;
                        if fx.effect.configs.get(draw.record).is_some_and(|configuration| configuration.mesh || configuration.default_mesh) {
                            draws[2] += 1;
                        }
                    }
                    if fx.report.missile_row == FIRE { draws[1] += 1; }
                    if fx.report.missile_row == FRAGMENT
                        && fx.effect.configs.get(draw.record).is_some_and(|cfg| cfg.mesh || cfg.default_mesh)
                    {
                        draws[3] += 1;
                        chip_drawn.insert(fx.serial);
                    }
                }
            }
            // druid standard-body: the boulder's Standard mesh records are omitted from the pack and drawn as
            // the model with its own material; count those staged bodies as the boulder's mesh draws.
            #[cfg(feature = "map-viewer")]
            if crate::map_particles::standard_body::on() {
                draws[2] += streamer.casts.iter().filter(|fx| fx.report.missile_row == ROLL)
                    .map(|fx| fx.standard_bodies().len()).sum::<usize>();
            }
            for instance in castapi::live_missiles().into_iter().filter(|instance| instance.missile == FRAGMENT) {
                fragment_movement.entry(instance.id).or_default().insert([instance.world[0].to_bits(), instance.world[2].to_bits()]);
            }
            cues.extend(castapi::take_life_events().into_iter().filter(|event| event.skill == ID)
                .map(|event| (event.missile, now - start)));
            for event in castapi::take_missile_events() {
                match (&*event.missile, event.kind) {
                    (ROLL, MissileEventKind::Spawn) => roll_start.push((event.world, now - start)),
                    (ROLL, MissileEventKind::End) => roll_end.push(event.world),
                    (FIRE, MissileEventKind::Spawn) => { ground_positions.insert((event.world[0].to_bits(), event.world[2].to_bits())); }
                    (FRAGMENT, MissileEventKind::Spawn) => {
                        assert!(fragments.insert(event.id, (event.world, now - start)).is_none());
                    }
                    (FRAGMENT, MissileEventKind::End) => {
                        assert!(fragment_ends.insert(event.id, (event.world, now - start)).is_none());
                    }
                    _ => {}
                }
            }
        }
        let (hp, roll_hits, fire_hits, neighbours, fragment_hits) = with_units(|registry| {
            let count = |id, name| registry.events_since(&mut 0).into_iter().filter(|event| event.id == id
                && matches!(&event.kind, UnitEventKind::Hit { skill, missile: Some(missile) }
                    if skill == "Molten Boulder" && missile == name)).count();
            (registry.unit(target).unwrap().hp256, count(target, ROLL), count(target, FIRE),
             neighbour.map_or(0, |id| count(id, ROLL)),
             registry.events_since(&mut 0).iter().filter(|event| matches!(&event.kind,
                 UnitEventKind::Hit { missile: Some(missile), .. } if missile == FRAGMENT)).count())
        });
        let launched = !interrupted && (unlimited || mana >= 10);
        println!("Boulder paid={} wall={wall} interrupted={interrupted} large={large}: roll={roll_start:?}->{roll_end:?}, trail_cells={}, draw={draws:?}, HP256={hp}, roll_hits={roll_hits}, fire_hits={fire_hits}", launched && !unlimited, ground_positions.len());
        assert_eq!(cues.iter().filter(|(row, _)| row == "moltenboulderemerge").count(), usize::from(launched));
        assert_eq!(cues.iter().filter(|(row, _)| row == "moltenboulderexplode").count(), usize::from(launched));
        assert_eq!(roll_start.len(), usize::from(launched));
        assert_eq!(roll_start.len(), roll_end.len());
        assert_eq!(fragment_hits, 0, "client fragments may not damage any unit");
        assert_eq!(cues.iter().filter(|(row, _)| row == FRAGMENT).count(), fragments.len());
        assert!(fragments.keys().eq(fragment_ends.keys()));
        if launched {
            assert!(ground_positions.len() >= 18, "missing terminal fire pattern");
            let final_cell = cell_of(world_to_q16(roll_end[0][0], roll_end[0][2]));
            let tick = cues.iter().find(|(row, _)| row == "moltenboulderexplode").unwrap().1;
            let moving = fragment_movement.values().filter(|poses| poses.len() > 2).count();
            println!("Boulder fragments wall={wall} large={large}: {} spawn/end/audio routes, {} moving, {} admitted mesh owners, {} mesh records",
                fragments.len(), moving, chip_drawn.len(), draws[3]);
            assert!((1..=10).contains(&fragments.len()));
            assert!(moving > 0 && !chip_drawn.is_empty(), "missing moving original rock mesh");
            for (id, (world, begin)) in &fragments {
                let (end, stopped) = fragment_ends[id];
                assert_eq!(cell_of(world_to_q16(world[0], world[2])), final_cell);
                assert!((begin - tick).abs() <= 1. / 30., "fragment started independently of the terminal");
                assert!(stopped > *begin && stopped - begin < 1.8);
                if wall {
                    assert!(end[0] < 46., "fragment entered the wall: {world:?}->{end:?}");
                }
            }
        } else {
            assert!(fragments.is_empty() && draws[3] == 0);
        }
        assert_eq!(hp < 1000 * 256, launched && !wall);
        assert_eq!(roll_hits > 0, launched && !wall);
        if launched && !wall {
            assert!(roll_start[0].1 >= 0.58 && roll_start[0].1 <= 0.7, "{roll_start:?}");
            assert!(roll_end[0][0] > roll_start[0].0[0]);
            assert!(ground_positions.len() >= 3 && draws.iter().all(|&count| count > 0));
            if large {
                assert_eq!(neighbours, 1, "the off-axis target needs one copied area packet");
                assert!(roll_end[0][0] < 77., "large contact must stop early");
            } else {
                assert!(fire_hits > 0);
                assert!(roll_end[0][0] > 77., "ordinary targets must not stop the roll");
            }
        }
        assert_eq!(player::current_player_mana().unwrap().current256, (mana - if launched && !unlimited { 10 } else { 0 }) * 256);
        assert!(streamer.casts.iter().all(|fx| fx.report.class_skill != Some(ID)));
    }
    castapi::set_collision(old_grid);
    with_units(|registry| *registry = old_registry);
    player::set_unlimited_cast_mana(false);
}
