use super::*;
use crate::classfx::teeth::ID;
use crate::map_avatar::CastOutcome;
use crate::map_particles::castapi::{self, MissileEventKind};
use crate::map_player_hit as player;
use crate::map_units::{
    D2Seed, UnitEventKind, UnitKind, UnitRegistry, with_units,
};
use crate::prepared::packaging;
use d2r_assets::prepared::{Cache, InstalledGame, Inputs, Mode, Outputs, Preparer};

struct TeethPack(MissilePlan);

impl Preparer for TeethPack {
    fn kind(&self) -> String { "teeth-test".into() }
    fn label(&self) -> String { "Teeth flight and impact".into() }
    fn version(&self) -> u32 { 2 }
    fn params(&self) -> Vec<u8> { self.0.program.as_bytes().to_vec() }

    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let mut files = Outputs::default();
        let session = packaging::Session::new(input, "teeth-test")?;
        for part in unique_programs(std::slice::from_ref(&self.0)) {
            let spec = missile_pack_spec(part);
            let options = packaging::PackOptions {
                soft_all_records: true,
                painted_meshes: true,
                axial_quads: true,
                default_mesh_adapter: true,
                variant_seeds: variant_seeds(),
                ..Default::default()
            };
            packaging::pack_with(&session, &spec, &missile_pack_options(&spec, part, options), &mut files)?;
        }
        // The isolated effect loader opens bundle paths directly, including small files.
        for (name, data) in files.into_files() {
            out.put_streamed(&name, data)?;
        }
        Ok(())
    }
}

pub(super) fn set_mana(amount256: i32, unlimited: bool) {
    player::set_unlimited_cast_mana(false);
    let old = player::current_player_mana().unwrap().current256;
    if old < amount256 {
        player::restore_player_mana(amount256 - old).unwrap();
    } else if old > amount256 {
        assert!(player::spend_player_mana(old - amount256).unwrap().2);
    }
    assert_eq!(player::current_player_mana().unwrap().current256, amount256);
    player::set_unlimited_cast_mana(unlimited);
}

#[test]
#[ignore = "requires installed skill assets and the offline shader translator"]
fn installed_teeth_ordinary_release_fan_hits_and_pays_once() {
    let root = PathBuf::from(std::env::var_os("D2R_ROOT").unwrap());
    let extracted = root.join(EXTRACTED);
    let files = d2r_assets::gamefiles::require();
    let read = |path: &str| files.read(path).map_err(|error| error.to_string());
    let plan = crate::classfx::class_plans(&read, true)
        .into_iter().find(|(id, _)| *id == ID).unwrap().1.unwrap();
    let cache = Cache::open(
        &std::env::temp_dir().join(format!("teeth-pack-{}", std::process::id())),
        Mode::On,
    ).unwrap();
    let entry = cache.ensure(&TeethPack(plan.clone()), &InstalledGame).unwrap();
    let mut effects = BTreeMap::new();
    let mut catalogue = Catalogue { effects: BTreeMap::new() };
    for part in unique_programs(std::slice::from_ref(&plan)) {
        let bundle = entry.path(&format!("bundles/fx-{}", part.bundle_key()));
        let effect = ParticleEffect::load(&part.program, &bundle, &entry.path("")).unwrap();
        catalogue.effects.insert(part.program.clone(), effect.clone());
        effects.insert(part.program.clone(), Arc::new(NativeEffect::load(&extracted, effect).unwrap()));
    }
    let (skills, missiles) = (read(SKILLS_TXT).unwrap(), read(MISSILES_TXT).unwrap());
    let damage = crate::map_monsters::damage_tables(
        &String::from_utf8_lossy(&skills), &String::from_utf8_lossy(&missiles), None, 4,
    ).unwrap();
    let program = plan.program.clone();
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
        .unwrap().into_iter().find(|class| class.code == "nec").unwrap();
    let mut hero = crate::classes::load_hero(&mut asset_source, &necro).unwrap();
    avatars.swap_hero(&mut hero);
    apply(&mut avatars);
    let timelines = crate::classfx::timelines(ID).unwrap();
    assert!((clip_release(&timelines, "hth_cast").unwrap().time - 0.3).abs() < 1e-6);
    player::note_tables_from(&read);
    player::select_player_mana_class("Necromancer");
    player::with_player(17, |_| ()).unwrap();

    let view = glam::Mat4::IDENTITY.to_cols_array();
    let projection = glam::Mat4::from_scale(glam::Vec3::splat(1. / 256.)).to_cols_array();
    let catalogue = Arc::new(catalogue);
    let old_grid = castapi::collision();
    let old_registry = with_units(|registry| std::mem::replace(registry, UnitRegistry::new()));
    // The scene advances this clock before attaching any ordinary casts.
    advance_clock(0.);
    let origin = [41., 0., 65.];
    let cost256 = 9 * 128;
    for (mana, unlimited, blocked, interrupted, launched) in [
        (25, false, false, false, true),
        (25, false, true, false, true),
        (4, false, false, false, false),
        (25, false, false, true, false),
        (0, true, false, false, true),
        (0, true, false, false, true),
    ] {
        let mut streamer = ParticleStreamer::new(catalogue.clone(), BTreeMap::new()).unwrap();
        let mut flags = vec![0; 128 * 128];
        if blocked {
            for row in flags.chunks_exact_mut(128) {
                row[26] = d2r_game::missile_collision::mask::MISSILE_BARRIER;
            }
        }
        castapi::set_collision(Some(Arc::new(CollisionGrid {
            width: 128, height: 128, flags, known: vec![1; 128 * 128], sha256: String::new(),
        })));
        let target = with_units(|registry| {
            *registry = UnitRegistry::new();
            registry.set_damage_tables(Some(damage.clone()), D2Seed::for_unit(27, 0));
            let mut kind = UnitKind::blank("quillrat1", "quillrat");
            kind.hp_range = [100, 100];
            let kind = registry.add_kind(kind);
            registry.spawn(kind, [69., 0., 65.], 0.)
        });
        assert_eq!(crate::classfx::teeth::release_cost256(), Ok(cost256));
        set_mana(mana * 256, unlimited);
        avatars.set_player(origin, false, 0.);
        let report = avatars.cast(ID, origin, [57., 0., 65.]);
        assert!(matches!(report, CastOutcome::Started { clip: Some(ref clip) } if clip == "hth_cast"), "{report:?}");
        let [cast]: [_; 1] = avatars.take_casts().try_into().ok().unwrap();
        let start = clock(0.);
        attach(&mut streamer, &root, &avatars, &cast);
        assert!(streamer.casts.is_empty());
        assert_eq!(player::current_player_mana().unwrap().current256, mana * 256);

        let mut headings = BTreeMap::new();
        let mut draws = 0;
        let mut release_s = Vec::new();
        let mut ended = 0;
        let mut impact_cues = 0;
        for frame in 0..180 {
            advance_clock(1. / 60.);
            avatars.set_player(origin, false, 1. / 60.);
            if interrupted && frame == 5 {
                avatars.active_actor_mut().play_action("hth_run").unwrap();
            }
            release_due(&mut streamer, &root, &avatars);
            for fx in streamer.casts.iter().filter(|fx| fx.key == program) {
                headings.entry(fx.serial).or_insert(fx.dir);
            }
            let now = clock(0.);
            draws += streamer.select(now, &view, &projection, &mut ParticleFrameStats::default())
                .into_iter().filter(|draw| headings.contains_key(&draw.instance)).count();
            for event in castapi::take_missile_events().into_iter().filter(|event| headings.contains_key(&event.id)) {
                match event.kind {
                    MissileEventKind::Spawn => release_s.push(now - start),
                    MissileEventKind::End => ended += 1,
                }
            }
            impact_cues += castapi::take_hit_events().into_iter().filter(|hit| hit.missile == "teeth" && !hit.wall).count();
            if frame < 17 {
                assert!(headings.is_empty());
                assert_eq!(player::current_player_mana().unwrap().current256, mana * 256);
            }
        }
        let expected = if launched { 5 } else { 0 };
        assert_eq!((headings.len(), release_s.len(), ended), (expected, expected, expected));
        assert!(release_s.iter().all(|time| (0.3..=0.35).contains(time)), "{release_s:?}");
        assert_eq!(draws > 0, launched);
        let fan = headings.values().map(|d| d[2]).collect::<Vec<_>>();
        if launched {
            assert_eq!(fan.iter().filter(|&&z| z < 0.).count(), 2);
            assert_eq!(fan.iter().filter(|&&z| z > 0.).count(), 2);
            assert_eq!(fan.iter().filter(|&&z| z == 0.).count(), 1);
        }
        let (hp, hit_events) = with_units(|registry| {
            let events = registry.events_since(&mut 0);
            let hits = events.iter().filter(|event| event.id == target && matches!(&event.kind,
                UnitEventKind::Hit { skill, missile: Some(name) } if skill == "Teeth" && name == "teeth",
            )).count();
            (registry.unit(target).unwrap().hp256, hits)
        });
        assert_eq!(hp < 100 * 256, launched && !blocked, "{hp}, {hit_events}");
        assert_eq!(impact_cues, hit_events);
        let remaining = player::current_player_mana().unwrap().current256;
        assert_eq!(remaining, mana * 256 - if launched && !unlimited { cost256 } else { 0 });
        assert!(streamer.casts.iter().all(|fx| !headings.contains_key(&fx.serial)));
        println!("Teeth rank 4: mana {mana} => {}, unlimited={unlimited}, blocked={blocked}, interrupted={interrupted}, fan={fan:?}, draws={draws}, target HP256={hp}, contacts={hit_events}", remaining as f32 / 256.);
    }
    castapi::set_collision(old_grid);
    with_units(|registry| *registry = old_registry);
    player::set_unlimited_cast_mana(false);
}
