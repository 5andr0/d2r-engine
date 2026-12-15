use super::*;
use crate::classfx::bone_spear::{ID, PROGRAM};
use crate::map_avatar::CastOutcome;
use crate::map_particles::castapi::{self, MissileEventKind};
use crate::map_units::{
    D2Seed, UnitEventKind, UnitKind, UnitRegistry, with_units,
};
use crate::prepared::packaging;
use d2r_assets::prepared::{Cache, ExtractedRoots, Inputs, Mode, Outputs, Preparer};

struct SpearPack;

impl Preparer for SpearPack {
    fn kind(&self) -> String {
        "bone-spear-test".into()
    }
    fn label(&self) -> String {
        "Bone Spear flight and impacts".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn params(&self) -> Vec<u8> {
        PROGRAM.as_bytes().to_vec()
    }

    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let read = |path: &str| {
            input
                .game(path)
                .map(|bytes| bytes.to_vec())
                .map_err(|error| error.0)
        };
        let plan = crate::classfx::class_skill(ID)
            .unwrap()
            .plan(&read)
            .map_err(d2r_assets::Error)?;
        let session = packaging::Session::new(input, "bone-spear-test")?;
        for part in unique_programs(std::slice::from_ref(&plan)) {
            let spec = missile_pack_spec(part);
            let opt = packaging::PackOptions {
                soft_all_records: true,
                painted_meshes: true,
                axial_quads: true,
                default_mesh_adapter: true,
                variant_seeds: variant_seeds(),
                ..Default::default()
            };
            packaging::pack_with(
                &session,
                &spec,
                &missile_pack_options(&spec, part, opt),
                out,
            )?;
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires installed skill assets and the offline shader translator"]
fn installed_bone_spear_ordinary_cast_packs_moves_contacts_and_ends() {
    let root = PathBuf::from(std::env::var_os("D2R_ROOT").unwrap());
    let extracted = root.join(EXTRACTED);
    let files = d2r_assets::gamefiles::require();
    let read = |path: &str| files.read(path).map_err(|error| error.to_string());
    let plan = crate::classfx::class_plans(&read, true)
        .into_iter()
        .find(|(id, _)| *id == ID)
        .unwrap()
        .1
        .unwrap();
    assert_eq!(
        (plan.skill, plan.program.as_str(), plan.range_frames),
        (ID, PROGRAM, 40.)
    );
    let inputs = ExtractedRoots(vec![extracted.clone()]);
    let cache = Cache::open(
        &std::env::temp_dir().join(format!("bone-spear-pack-{}", std::process::id())),
        Mode::On,
    )
    .unwrap();
    let entry = cache.ensure(&SpearPack, &inputs).unwrap();
    let mut effects = BTreeMap::new();
    let mut catalogue = Catalogue {
        effects: BTreeMap::new(),
    };
    for part in unique_programs(std::slice::from_ref(&plan)) {
        let bundle = entry.path(&format!("bundles/fx-{}", part.bundle_key()));
        let effect = ParticleEffect::load(&part.program, &bundle, &entry.path("")).unwrap();
        catalogue
            .effects
            .insert(part.program.clone(), effect.clone());
        effects.insert(
            part.program.clone(),
            Arc::new(NativeEffect::load(&extracted, effect).unwrap()),
        );
    }
    let skills = read(SKILLS_TXT).unwrap();
    let missiles = read(MISSILES_TXT).unwrap();
    let damage = crate::map_monsters::damage_tables(
        &String::from_utf8_lossy(&skills),
        &String::from_utf8_lossy(&missiles),
        None,
        1,
    )
    .unwrap();
    install_cast_state(State {
        plans: BTreeMap::from([(ID, Ok(plan))]),
        timelines: Some(json_of(&read, SORC_TIMELINES).unwrap()),
        effects,
        announced: BTreeSet::new(),
        missiles: Some(Arc::new(d2r_game::skills::Tsv::parse(&missiles))),
        lazy: None,
    });
    let mut asset_source = d2r_assets::source::ExtractedFolder::new(extracted).unwrap();
    let mut avatars = Avatars::load(&mut asset_source).unwrap();
    let necro = crate::classes::hero_classes(&mut asset_source)
        .unwrap()
        .into_iter()
        .find(|class| class.code == "nec")
        .unwrap();
    let mut hero = crate::classes::load_hero(&mut asset_source, &necro).unwrap();
    avatars.swap_hero(&mut hero);
    apply(&mut avatars);
    let view = glam::Mat4::IDENTITY.to_cols_array();
    let projection =
        glam::Mat4::from_scale(glam::Vec3::splat(1. / 256.)).to_cols_array();
    let catalogue = Arc::new(catalogue);
    let old_grid = castapi::collision();
    let old_registry =
        with_units(|registry| std::mem::replace(registry, UnitRegistry::new()));

    let origin = [40., 0., 64.];
    for (dir, blocked) in [
        ([1., 0., 0.], false),
        ([0., 0., 1.], false),
        ([1., 0., 0.], true),
    ] {
        let mut streamer = ParticleStreamer::new(catalogue.clone(), BTreeMap::new()).unwrap();
        let mut flags = vec![0; 128 * 128];
        if blocked {
            for row in flags.chunks_exact_mut(128) {
                row[26] = d2r_game::missile_collision::mask::MISSILE_BARRIER;
            }
        }
        castapi::set_collision(Some(Arc::new(CollisionGrid {
            width: 128,
            height: 128,
            flags,
            known: vec![1; 128 * 128],
            sha256: String::new(),
        })));
        let target =
            |distance: f32| std::array::from_fn(|axis| origin[axis] + distance * dir[axis]);
        let targets = with_units(|registry| {
            *registry = UnitRegistry::new();
            registry.set_damage_tables(Some(damage.clone()), D2Seed::for_unit(27, 0));
            let mut kind = UnitKind::blank("quillrat1", "quillrat");
            kind.hp_range = [100, 100];
            let kind = registry.add_kind(kind);
            [24., 36.].map(|d| registry.spawn(kind, target(d), 0.))
        });
        avatars.set_player(origin, false, 0.);
        let report = avatars.cast(ID, origin, target(52.));
        assert!(
            matches!(report, CastOutcome::Started { clip: Some(ref clip) } if clip == "hth_cast"),
            "{report:?}"
        );
        let [cast]: [_; 1] = avatars.take_casts().try_into().ok().unwrap();
        let start = clock(0.);
        attach(&mut streamer, &root, &avatars, &cast);
        let fx = streamer
            .casts
            .iter()
            .find(|fx| fx.key == PROGRAM)
            .expect("ordinary installed Bone Spear flight");
        assert!((fx.report.release.as_ref().unwrap().time - 0.3).abs() < 1e-6);
        let serial = fx.serial;
        let expected_range = fx.range_s;
        assert_eq!(expected_range < 1.6, blocked);
        let mut releases = Vec::new();
        let mut hit_cues = Vec::new();
        let mut packets = Vec::new();
        let mut visible = 0;
        let mut impact_draws = 0;
        for _ in 0..220 {
            advance_clock(1. / 60.);
            avatars.set_player(origin, false, 1. / 60.);
            let now = clock(0.);
            let draws = streamer.select(now, &view, &projection, &mut ParticleFrameStats::default());
            visible += draws.iter().filter(|draw| draw.instance == serial).count();
            let impacts: BTreeSet<_> = streamer
                .casts
                .iter()
                .filter(|fx| fx.report.missile_row == "bonespearexplode")
                .map(|fx| fx.serial)
                .collect();
            impact_draws += draws
                .iter()
                .filter(|draw| impacts.contains(&draw.instance))
                .count();
            if let Some(flight) = streamer
                .casts
                .iter()
                .find(|fx| fx.serial == serial && fx.report.live_ticks > 0)
            {
                if flight.report.live_ticks == 1 {
                    assert_eq!(flight.inst.cfg.missile_frames, Some((40., CLASSIC_HZ)));
                }
                if let Some((_, frame)) = flight.frames.iter().find(|(_, f)| f.sample[304..308] != [0; 4]) {
                    packets.push((
                        flight.report.live_ticks,
                        flight.position,
                        frame.sample[..12].to_vec(),
                    ));
                }
            }
            releases.extend(
                castapi::take_missile_events()
                    .into_iter()
                    .filter(|event| event.id == serial)
                    .map(|event| (now - start, event.kind)),
            );
            hit_cues.extend(
                castapi::take_hit_events()
                    .into_iter()
                    .filter(|hit| hit.missile == "bonespear"),
            );
        }
        assert_eq!(
            releases.iter().map(|(_, kind)| *kind).collect::<Vec<_>>(),
            [MissileEventKind::Spawn, MissileEventKind::End]
        );
        assert!((0.3..=0.35).contains(&releases[0].0), "{releases:?}");
        assert!(
            (releases[1].0 - releases[0].0 - f64::from(expected_range)).abs() <= 0.06,
            "{releases:?}"
        );
        assert!(
            visible > 0 && packets.len() >= 3,
            "{visible} from {} packets",
            packets.len()
        );
        assert!(
            packets
                .windows(2)
                .any(|pair| pair[0].1 != pair[1].1 && pair[0].2 != pair[1].2)
        );
        if !blocked {
            assert!(packets.last().is_some_and(|sample| sample.0 >= 90));
        }
        assert!(streamer.casts.iter().all(|fx| fx.serial != serial));
        let (hp, contacts) =
            with_units(|registry| {
                let hp = targets.map(|id| registry.unit(id).unwrap().hp256);
                let mut cursor = 0;
                let contacts = registry.events_since(&mut cursor).into_iter().filter_map(|event| {
                matches!(event.kind, UnitEventKind::Hit { skill, missile: Some(missile) }
                    if skill == "Bone Spear" && missile == "bonespear").then_some(event.id)
            }).collect::<Vec<_>>();
                (hp, contacts)
            });
        assert_eq!(contacts, if blocked { vec![] } else { targets.to_vec() });
        assert!(hp.into_iter().all(|hp| if blocked {
            hp == 100 * 256
        } else {
            hp < 100 * 256
        }));
        assert_eq!(
            hit_cues.iter().filter(|hit| !hit.wall).count(),
            if blocked { 0 } else { 2 }
        );
        assert_eq!(
            hit_cues.iter().filter(|hit| hit.wall).count(),
            usize::from(blocked)
        );
        assert!(impact_draws > 0);
        println!(
            "stock Bone Spear {dir:?} blocked={blocked} visible={visible} impact_draws={impact_draws} packets={} HP={hp:?} lifecycle={releases:?}",
            packets.len()
        );
    }
    castapi::set_collision(old_grid);
    with_units(|registry| *registry = old_registry);
    *STATE.lock().unwrap() = None;
}
