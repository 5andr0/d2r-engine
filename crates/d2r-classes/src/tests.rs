//! CPU tests. `installed_*` read the user's install through GameFiles (D2R_GAME_FILES) and fail without it; the
//! synthetic tests use tiny authored tables (shape only, no game values).
use crate::chain::{listing, Kind};
use crate::*;
use std::collections::HashMap;

fn installed() -> (Tables, impl Fn(&str) -> Result<Vec<u8>, String>, impl Fn(&str) -> bool) {
    d2r_assets::gamefiles::require();
    let read = game_reader(std::path::PathBuf::new());
    let exists = game_exists(std::path::PathBuf::new());
    let t = Tables::load(&read).unwrap_or_else(|e| panic!("installed tables: {e}"));
    (t, read, exists)
}

const SKILLS: &str = "skill\t*Id\tcharclass\tskilldesc\tsrvdofunc\tcltdofunc\tsrvmissile\tpassive\tanim\tcastoverlay\tstsound\taurastate\n\
Bolt\t1\tzz\tbolt\t\t\tbolt\t\tSC\tglow\tsnd_a\t\n\
Ring\t2\tzz\tring\t22\t\t\t\tSC\t\t\t\n\
Aura\t3\tzz\t\t65\t\t\t\tSC\t\t\tst1\n\
Odd\t4\tzz\t\t999\t\t\t\tSC\t\t\t\n\
Pass\t5\tzz\t\t\t\t\t1\t\t\t\t\n\
MonRing\t6\t\t\t22\t\t\t\tA1\t\t\t\n\
Aura2\t7\tzz\t\t65\t\t\t\tA1\t\t\t\n";

fn synthetic() -> (Tables, HashMap<&'static str, &'static str>) {
    let files: HashMap<&str, &str> = [
        (tables::PLAYERCLASS, "Player Class\tCode\nZed\tzz\nExpansion\t\n"),
        (tables::CHARSTATS, "class\tstr\nZed\t10\n"),
        (tables::PLRMODE, "Name\tToken\tCode\nDeath\tDT\tDT\nCast\tSC\tSC\nAttack1\tA1\tA1\n"),
        (tables::SKILLS, SKILLS),
        (tables::SKILLDESC, "skilldesc\tstr name\nbolt\tBoltKey\n"),
        (tables::MISSILES, "Missile\tpSrvDoFunc\tpCltDoFunc\tTravelSound\tExplosionMissile\nbolt\t1\t1\t\tboom\nboom\t\t\t\t\n"),
        (tables::OVERLAY, "overlay\tCharacter\nglow\tcommon\n"),
        (tables::STATES, "state\toverlay1\nst1\tglow\n"),
        (tables::MISSILES_JSON, "{\"bolt\":\"bolt_ent\"}"),
        (tables::STR_SKILLS, "[{\"Key\":\"BoltKey\",\"enUS\":\"Shiny Bolt\"}]"),
        ("data/hd/missiles/bolt_ent.json", "{\"entities\":[{\"name\":\"e1\",\"components\":[{\"type\":\"VfxDefinitionComponent\",\"filename\":\"data/hd/vfx/particles/b.particles\"}]},{\"name\":\"e2\",\"components\":[{\"type\":\"VfxDefinitionComponent\",\"filename\":\"data/hd/vfx/particles/other.particles\"},{\"type\":\"UnitSourceSkillFilterComponent\",\"sourceSkill\":\"Ring\"}]}]}"),
        ("data/hd/overlays/common/glow.json", "{\"entities\":[{\"name\":\"r\",\"components\":[{\"type\":\"VfxDefinitionComponent\",\"filename\":\"data/hd/vfx/particles/glow.particles\"}]}]}"),
        ("data/hd/character/player/zed.json", "{\"entities\":[{\"name\":\"entity_root\",\"components\":[{\"type\":\"UnitRootComponent\",\"state_machine_filename\":\"data/hd/character/player/zed/zed_state_machine.json\"}]},{\"name\":\"entity_head\",\"components\":[{\"type\":\"ModelDefinitionComponent\",\"filename\":\"data/hd/character/player/zed/head.model\"}]}]}"),
        ("data/hd/character/player/zed/zed_state_machine.json", "{\"animations\":[{\"name\":\"hth_cast\",\"filename\":\"data/hd/character/player/zed/animation/hth_cast.animation\"}],\"states\":[{\"_name\":\"Cast\",\"modeId\":1,\"skillIndex\":-1,\"stepIndex\":0,\"animationBindings\":{\"hth\":[\"hth_cast\"],\"bow\":[null]}},{\"_name\":\"Attack1\",\"modeId\":2,\"skillIndex\":-1,\"stepIndex\":0,\"animationBindings\":{\"hth\":[\"hth_attack1\"]}},{\"_name\":\"AuraTwo\",\"modeId\":2,\"skillIndex\":7,\"stepIndex\":0,\"animationBindings\":{\"hth\":[\"hth_s7a\"]}},{\"_name\":\"AuraTwoB\",\"modeId\":2,\"skillIndex\":7,\"stepIndex\":1,\"animationBindings\":{\"hth\":[\"hth_s7b\"]}}]}"),
        ("data/hd/character/player/zed/animation/combined.timelines", "{\"timelines\":{\"hth_cast\":{\"animationEvents\":[{\"type\":\"AnimationReleasePoint\",\"eventTimestamp\":0.25,\"eventParams\":[{\"parameterName\":\"boneName\",\"value\":\"R_hand\"}]}]}}}"),
    ]
    .into_iter()
    .collect();
    (Tables::from_parts(&files).expect("synthetic tables"), files)
}

#[test]
fn synthetic_chain_links_and_kinds() {
    let (t, files) = synthetic();
    assert!(t.sounds.is_none(), "no sounds.txt in the synthetic set: sound links are unknown");
    let read = |p: &str| files.get(p).map(|s| s.as_bytes().to_vec()).ok_or(format!("{p}: missing"));
    let present = ["data/hd/vfx/particles/b.particles", "data/hd/character/player/zed/head_lod0.model", "data/hd/character/player/zed/animation/combined.animations"];
    let exists = |p: &str| files.contains_key(p) || present.contains(&p);
    let l = listing(&t, &read, &exists);
    assert_eq!(l.classes.len(), 1, "the Expansion row (no code) is not a class");
    let c = &l.classes[0];
    assert_eq!((c.name.as_str(), c.code.as_str()), ("Zed", "zz"));
    assert_eq!(c.models, (1, 1), "a part model is found through its _lod0 file");
    assert_eq!(c.families, vec!["hth".to_owned()], "a null binding is no family");
    assert_eq!(c.animations, (1, 0), "no skeleton path: the clip bundle is unknown");
    assert_eq!(c.skills.len(), 6, "MonRing has no charclass");
    let s = |name: &str| c.skills.iter().find(|s| s.skill == name).unwrap();

    let bolt = s("Bolt");
    assert_eq!(bolt.kind, Kind::DataOnly);
    assert_eq!(bolt.display.as_deref(), Some("Shiny Bolt"));
    let a = bolt.anim.as_ref().unwrap();
    assert_eq!((a.state.as_deref(), a.own_state, a.test_clip.as_deref()), (Some("Cast"), false, Some("hth_cast")));
    let r = a.release.as_ref().unwrap();
    assert_eq!((r.seconds, r.bone.as_str()), (0.25, "R_hand"));
    assert!(a.clips[0].file.is_none() && !bolt.missing.iter().any(|m| m.starts_with("animation")), "unknown bundle: not listed missing");
    assert!(!s("Aura2").missing.iter().any(|m| m.contains("hth_s7a")), "a clip without an animations entry has no file to check (unknown, not missing)");
    assert_eq!(bolt.missiles.len(), 2, "the explosion missile is walked");
    assert_eq!(bolt.missiles[1].named_by, vec!["bolt.ExplosionMissile".to_owned()]);
    assert_eq!(bolt.missiles[0].programs.len(), 1, "the entity filtered to another skill is skipped");
    assert_eq!(bolt.missiles[0].skipped_programs, 1);
    assert!(bolt.missing.iter().any(|m| m.contains("boom: no missiles.json entry")));
    assert_eq!(bolt.overlays[0].programs.len(), 1);
    assert!(bolt.overlays[0].definition.as_ref().unwrap().present);
    assert_eq!(bolt.sounds[0].row_found, None, "unknown without the bank");

    assert_eq!(s("Ring").kind, Kind::SingleSkillFunction, "MonRing is not a class skill: 22 has one class user");
    assert_eq!(s("Aura").kind, Kind::SharedFunctions, "65 is named by Aura and Aura2");
    assert_eq!(s("Aura").functions[0].rows_sharing, 2);
    assert_eq!(s("Aura").states[0].overlays.len(), 1);
    assert_eq!(s("Odd").functions[0].name, None, "999 is past the public table");
    assert_eq!(s("Pass").kind, Kind::Passive);
    let a2 = s("Aura2").anim.as_ref().unwrap();
    assert_eq!((a2.state.as_deref(), a2.own_state, a2.steps), (Some("AuraTwo"), true, 2), "the skill's own state, step 0, wins over the mode state");
    assert!(report::markdown(&l, "test").contains("| Zed | zz |"));
    assert!(report::status_line(bolt).starts_with("anim Cast hth_cast, missiles 2"));
}

#[test]
fn public_function_names() {
    assert_eq!(names::function_name("srvdofunc", 22).as_deref(), Some("SKILLS_SrvDo022_NovaAttack"));
    assert_eq!(names::function_name("srvstfunc", 14).as_deref(), Some("SKILLS_SrvSt14_Hydra"));
    assert_eq!(names::function_name("pSrvDoFunc", 15).as_deref(), Some("MISSMODE_SrvDo15_FrozenOrb"));
    assert_eq!(names::function_name("pSrvHitFunc", 29).as_deref(), Some("MISSMODE_SrvHit29_FrozenOrb"));
    assert_eq!(names::function_name("srvdofunc", 152).as_deref(), Some("SKILLS_SrvDo152_DiabLight"));
    assert_eq!(names::function_name("cltdofunc", 1), None);
    assert_eq!(names::function_name("srvstfunc", 30), None);
}

#[test]
fn installed_every_class_and_skill_listed() {
    let (t, read, exists) = installed();
    let l = listing(&t, &read, &exists);
    assert!(l.classes.len() >= 7, "classes from playerclass.txt: {}", l.classes.len());
    for c in &l.classes {
        assert!(!c.skills.is_empty(), "{} has skills", c.name);
        assert!(c.entity.present, "{}: class entity {}", c.name, c.entity.path);
        assert!(c.state_machine.as_ref().is_some_and(|f| f.present), "{}: state machine", c.name);
        assert!(c.animations.1 > 0, "{}: clips found in combined.animations bundles: {:?}", c.name, c.animations);
    }
    let sorc = l.classes.iter().find(|c| c.code == "sor").expect("sorceress");
    let ported = sorc.skills.iter().filter(|s| s.engine_port).count();
    assert_eq!(ported, chain::ENGINE_PORTS.len(), "every ENGINE_PORTS name is a Sorceress skills.txt row");
    let nova = sorc.skills.iter().find(|s| s.skill == "Nova").unwrap();
    assert!(nova.functions.iter().any(|f| f.column == "srvdofunc" && f.number == 22));
    let fb = sorc.skills.iter().find(|s| s.skill == "Fire Bolt").unwrap();
    assert_eq!(fb.kind, Kind::DataOnly);
    assert_eq!(fb.anim.as_ref().and_then(|a| a.test_clip.as_deref()), Some("hth_cast"));
    assert!(fb.missiles[0].programs.iter().any(|p| p.file.path.ends_with("vfx_firebolt_trail.particles")), "cast source: firebolt -> vfx_firebolt_trail");
    eprintln!("{:?}", l.kinds());
}
