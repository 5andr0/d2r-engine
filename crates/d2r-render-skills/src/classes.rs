//! classes: any hero class of the install as the player avatar of the skill test (user order 2026-11-22 17:15:
//! "integrate all hero classes and all their skills ... a test binary so I can test the skills which are rendered
//! dynamically").
//!
//! [`hero_classes`] lists the classes of `playerclass.txt` (rows with a `Code`; DATA). [`load_hero`] builds one
//! class's actor and skill list with the same rules diablo uses for the Sorceress (PORT, no class typed in):
//! - entity `data/hd/character/player/<class name lower case>.json` and timelines
//!   `.../<class name lower case>/animation/combined.timelines` (HYPOTHESIS: the folder is the lower-case class name,
//!   the Sorceress pattern; a missing file is an error line, not a guess);
//! - skills: the `skills.txt` rows with `charclass` = the class code, in table order; the cast clip from
//!   [`skill_clip`] (the skill's own state, else the generic state of SC / S1..S4), else the generic state of the
//!   `anim` mode through `plrmode.txt` (row index = state `modeId`; the classes listing rule); SQ skills with their
//!   step sequence ([`skill_sequence`]); crossfades from [`skill_fade_state`];
//! - walk and run velocity from `charstats.txt` (`class` = the class name), chest height from the bone `chest`;
//! - menu icon: frame `IconCel` (skilldesc) of `data/hd/global/ui/spells/<class lower>/<first two letters>skillicon.sprite`
//!   (HYPOTHESIS from the four installed sheets so-, dr-, ne-, pa-; checked by a read, else a note and no icon).
//!
//! Cast state of the skill test: every active skill with a resolved clip is castable ([`CastState::Partial`]):
//! the clip plays, the skill sounds play (sound resolves any skills.txt row), and cast attaches the effect
//! where it has a plan (otherwise its WITHHELD line names the missing item). The Sorceress keeps diablo's list
//! and the approved engine ports (the viewer swaps her parts back, nothing is rebuilt).
use crate::map_actor::{ActionStep, ActorSet, PlayerActor, StepLength};
use crate::map_avatar::{bone_height, excel_rows, sequence_name, skill_clip, skill_fade_state, skill_sequence, CastState, SkillEntry, SkillIcon, CHARSTATS_TXT, SKILLDESC_TXT, SKILLS_TXT};
use d2r_assets::source::AssetSource;
use serde_json::Value;
use std::collections::BTreeMap;

mod weapons;
mod forms;

pub use forms::{FormSet, load_forms};
pub use crate::weaponcast::HeroEquipment;

pub const PLAYERCLASS_TXT: &str = "data/global/excel/playerclass.txt";
pub const PLRMODE_TXT: &str = "data/global/excel/plrmode.txt";
pub const BIND_DEMON: u32 = 382;
pub const UNSUMMON: u32 = 3;
pub const COMMON_SKILL_SHEET: &str = "data/hd/global/ui/spells/submenu/skillicon.sprite";
/// Off switch of the class switch (key U) and of `D2R_SKILLTEST`.
pub const OFF_ENV: &str = "D2R_CLASSES";
/// Start class of the skill test (a playerclass.txt name, any case), e.g. `D2R_SKILLTEST=Necromancer`.
pub const START_ENV: &str = "D2R_SKILLTEST";

pub fn on() -> bool {
    std::env::var(OFF_ENV).map_or(true, |v| v.trim() != "0")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroClass {
    /// playerclass.txt `Player Class` (also the charstats.txt `class`).
    pub name: String,
    /// playerclass.txt `Code` (skills.txt `charclass`).
    pub code: String,
}

impl HeroClass {
    pub fn folder(&self) -> String {
        self.name.to_lowercase()
    }
    pub fn entity(&self) -> String {
        format!("data/hd/character/player/{}.json", self.folder())
    }
    pub fn timelines(&self) -> String {
        format!("data/hd/character/player/{}/animation/combined.timelines", self.folder())
    }
    pub fn icon_sheet(&self) -> String {
        let f = self.folder();
        format!("data/hd/global/ui/spells/{f}/{}skillicon.sprite", f.chars().take(2).collect::<String>())
    }
}

/// The hero slot's parts (`Avatars::swap_hero` exchanges them with the slot).
pub struct HeroParts {
    pub class: HeroClass,
    pub actor: PlayerActor,
    pub skills: Vec<SkillEntry>,
    pub chest_height: Option<f32>,
    pub walk_velocity: f32,
    pub run_velocity: f32,
    pub equipment: BTreeMap<u32, EquippedSkill>,
    /// Class-level notes (missing timelines, icon sheet, ...).
    pub notes: Vec<String>,
}

pub struct EquippedSkill {
    pub items: HeroEquipment,
    pub idle: String,
    pub run: String,
    /// Installed BL clip for the Paladin starter shield when the asset is available.
    pub block: Option<String>,
}

/// The installed block-mode state of the class state machines (plrmode.txt BL, `_name` Block).
pub const BLOCK_STATE: &str = "State_Block";

pub const PALADIN_ATTACK_CLIP: &str = "1hs_attack1";

fn paladin_starter_items(items: &HeroEquipment) -> bool {
    items.main_hand.as_deref() == Some("ssd")
        && items.off_hand.as_deref() == Some("buc")
        && items.family == "1hs"
}

/// Reuse the installed starter pair already resolved for Smite or Holy Shield.
pub fn paladin_starter(equipment: &BTreeMap<u32, EquippedSkill>) -> Option<&EquippedSkill> {
    [97, 117].into_iter().filter_map(|id| equipment.get(&id))
        .find(|gear| paladin_starter_items(&gear.items))
}

/// The classes of the install: playerclass.txt rows with a code, in table order.
pub fn hero_classes(source: &mut dyn AssetSource) -> Result<Vec<HeroClass>, String> {
    let rows = excel_rows(source, PLAYERCLASS_TXT).map_err(|e| e.to_string())?;
    let list: Vec<HeroClass> = rows
        .iter()
        .filter_map(|r| {
            let name = r.get("Player Class")?.trim();
            let code = r.get("Code")?.trim();
            (!name.is_empty() && !code.is_empty()).then(|| HeroClass { name: name.into(), code: code.into() })
        })
        .collect();
    if list.is_empty() {
        return Err(format!("{PLAYERCLASS_TXT}: no class row with a Code"));
    }
    Ok(list)
}


pub use crate::locomotion::mode_clip;

fn row<'a>(rows: &'a [BTreeMap<String, String>], key: &str, value: &str) -> Option<&'a BTreeMap<String, String>> {
    rows.iter().find(|r| r.get(key).map(|v| v.trim()) == Some(value))
}

fn number(r: &BTreeMap<String, String>, key: &str) -> Result<f32, String> {
    r.get(key).and_then(|v| v.trim().parse().ok()).ok_or(format!("number column {key}"))
}

/// The skill entries of `class` (no actor yet): clip, sequence, fade state, icon, cast state of the skill test.
fn hold_bind_demon(states: &Value, steps: &mut [ActionStep]) -> Result<(), String> {
    let [start, loop_step] = steps else {
        return Err("Bind Demon requires its installed start and loop".into());
    };
    let loop_state = states["states"].as_array().into_iter().flatten().any(|state| {
        state["_name"] == "SKILL_BIND_DEMON_LOOP" && state["stateId"] == 58
            && state["skillIndex"] == BIND_DEMON && state["stepIndex"] == 1
            && state["loopCount"] == 0
    });
    if start.state.as_deref() != Some("SKILL_BIND_DEMON_START")
        || loop_step.state.as_deref() != Some("SKILL_BIND_DEMON_LOOP")
        || !matches!(start.length, StepLength::Seconds(seconds) if seconds > 0.)
        || !loop_state
    {
        return Err("Bind Demon start event or indefinite loop state is unresolved".into());
    }
    loop_step.length = StepLength::Held;
    Ok(())
}

fn hero_skills(class: &HeroClass, skills: &[BTreeMap<String, String>], desc: &[BTreeMap<String, String>], plrmode: &[BTreeMap<String, String>], states: &Value, timelines: Option<&Value>, icon_sheet: Option<&str>, preview_weapons: Option<&weapons::WeaponPreviews>, unsummon: bool) -> Vec<SkillEntry> {
    let mut list = Vec::new();
    let mut state_views = BTreeMap::<String, Value>::new();
    let shared = unsummon.then(|| skills.iter().find(|r| {
        let val = |key| r.get(key).map(|value| value.trim()).unwrap_or("");
        val("*Id") == "3" && val("skill") == "Unsummon" && val("charclass").is_empty()
            && val("anim") == "SC" && val("TargetPet") == "1"
            && val("srvstfunc") == "3" && val("srvdofunc") == "4" && val("InGame") == "1"
    })).flatten();
    let own = skills.iter().filter(|r| r.get("charclass").map(|v| v.trim()) == Some(class.code.as_str()));
    for (r, is_shared) in own.map(|row| (row, false)).chain(shared.map(|row| (row, true))) {
        let Ok(id) = number(r, "*Id").map(|v| v as u32) else { continue };
        let mode = r.get("anim").map(|v| v.trim().to_string()).unwrap_or_default();
        let passive = r.get("passive").is_some_and(|v| v.trim() == "1");
        let mut note = Vec::new();
        let equipped_type = crate::classfx::on().then(|| weapons::equipped_type(r)).flatten();
        let equipped = preview_weapons.and_then(|previews| previews.equipped.get(&id));
        let required = preview_weapons.and_then(|_| weapons::required_type(r)).filter(|_| !passive);
        let weapon = preview_weapons.and_then(|previews| {
            previews.sequences.get(&id).or_else(|| required.and_then(|kind| previews.by_type.get(kind)))
        });
        let family = if let Some(items) = equipped {
            note.push(format!("equipment {:?} + {:?} ({})", items.main_hand, items.off_hand, items.family));
            Some(&items.family)
        } else if let Some(weapon) = weapon {
            let equipment = match &weapon.offhand {
                Some((name, code)) => format!("{} + {name} ({} + {code}, {})", weapon.name, weapon.code, weapon.family),
                None => format!("{} ({}, {})", weapon.name, weapon.code, weapon.family),
            };
            note.push(format!("weapon preview {equipment}; item model unbound"));
            Some(&weapon.family)
        } else {
            None
        };
        let bindings = family.map_or(states, |family| {
            state_views.entry(family.clone()).or_insert_with(|| weapons::state_view(states, family))
        });
        let icon = (|| -> Result<SkillIcon, String> {
            let sheet = if is_shared {
                Some(COMMON_SKILL_SHEET)
            } else {
                icon_sheet
            };
            let sheet = sheet.ok_or("icon sheet of the class not installed")?;
            let key = r.get("skilldesc").map(|v| v.trim()).filter(|v| !v.is_empty()).ok_or("no skilldesc")?;
            let d = row(desc, "skilldesc", key).ok_or(format!("skilldesc row {key}"))?;
            let frame = d.get("IconCel").and_then(|v| v.trim().parse().ok()).ok_or("skilldesc IconCel")?;
            Ok(SkillIcon { sprite: sheet.into(), frame, from_skill: id })
        })()
        .map_err(|e| note.push(format!("icon: {e}")))
        .ok();
        let clip = if passive || mode.is_empty() {
            if !passive {
                note.push("anim empty: the skill plays no clip (skills.txt names none)".into());
            }
            None
        } else if let Some(kind) = equipped_type.filter(|_| equipped.is_none()) {
            note.push(format!("clip UNRESOLVED (no installed eligible equipment for {kind})"));
            None
        } else if let Some(kind) = required.filter(|_| weapon.is_none() && equipped.is_none()) {
            note.push(format!("clip UNRESOLVED (no eligible level-one preview weapon for type {kind})"));
            None
        } else {
            match skill_clip(bindings, id, &mode) {
                Ok(c) => Some(c),
                Err(e) => match mode_clip(bindings, plrmode, &mode) {
                    Ok(c) => {
                        note.push(format!("clip from the generic state of mode {mode} through plrmode.txt ({e})"));
                        Some(c)
                    }
                    Err(e2) => {
                        note.push(format!("clip UNRESOLVED ({e}; {e2})"));
                        None
                    }
                },
            }
        };
        let sequence = match (clip.as_ref().filter(|_| mode == "SQ"), timelines) {
            (Some((_, c)), Some(t)) => match skill_sequence(bindings, t, r, id, c).and_then(|mut sequence| {
                if id == BIND_DEMON && class.code == "war" {
                    let (steps, notes) = sequence.as_mut().ok_or("Bind Demon has no installed sequence")?;
                    hold_bind_demon(bindings, steps)?;
                    notes.retain(|note| !note.contains("host plays one loop"));
                    notes.push("Bind Demon loop is held until release or interruption (installed State 58), exit timing unverified".into());
                }
                Ok(sequence)
            }) {
                Ok(Some((steps, notes))) => {
                    note.extend(notes);
                    Some(steps)
                }
                Ok(None) => {
                    if family.is_some() {
                        note.push("sequence: one installed skill state and no custom animation transition in the selected timeline".into());
                    } else {
                        note.push("sequence: step 0 clip only; later steps UNRESOLVED".into());
                    }
                    None
                }
                Err(e) => {
                    note.push(format!("sequence UNRESOLVED ({e}): step 0 clip only"));
                    None
                }
            },
            (Some(_), None) => {
                note.push("sequence UNRESOLVED (no class timelines): step 0 clip only".into());
                None
            }
            _ => None,
        };
        let fade_state = clip.as_ref().map(|(st, _)| skill_fade_state(states, id, st));
        let cast = if !passive && (clip.is_some() || mode.is_empty()) { CastState::Partial } else { CastState::NotStarted };
        if cast == CastState::Partial {
            note.push("classes skill test: generic path (clip, skill sounds); effect where cast has a plan".into());
        }
        list.push(SkillEntry { id, name: r.get("skill").cloned().unwrap_or_default(), class: class.code.clone(), icon, passive, mode, clip, fade_state, sequence, cast, note });
    }
    list
}

/// Build `class`'s actor and skills from the install (off the frame thread: seconds of reads and parsing).
pub fn load_hero(source: &mut dyn AssetSource, class: &HeroClass) -> Result<HeroParts, String> {
    let e = |x: crate::Error| x.to_string();
    let skills = excel_rows(source, SKILLS_TXT).map_err(e)?;
    let desc = excel_rows(source, SKILLDESC_TXT).map_err(e)?;
    let charstats = excel_rows(source, CHARSTATS_TXT).map_err(e)?;
    let plrmode = excel_rows(source, PLRMODE_TXT).map_err(e)?;
    let entity = class.entity();
    let bytes = source.read(&entity).map_err(|x| format!("{entity}: {x}"))?;
    let def = d2r_assets::actor::read_actor_definition(bytes.bytes(), "lit").map_err(|x| format!("{entity}: {x}"))?;
    let states: Value = serde_json::from_slice(source.read(&def.state_machine).map_err(|x| format!("{}: {x}", def.state_machine))?.bytes()).map_err(|x| format!("{}: {x}", def.state_machine))?;
    let (idle_state, idle) = mode_clip(&states, &plrmode, "NU").map_err(|e| format!("{entity}: {e}"))?;
    let (run_state, run) = mode_clip(&states, &plrmode, "RN").map_err(|e| format!("{entity}: {e}"))?;
    let mut notes = Vec::new();
    let timelines: Option<Value> = match source.read(&class.timelines()) {
        Ok(b) => serde_json::from_slice(b.bytes()).map_err(|x| notes.push(format!("{}: {x}", class.timelines()))).ok(),
        Err(x) => {
            notes.push(format!("{}: {x} (sequences step 0 only)", class.timelines()));
            None
        }
    };
    let sheet = class.icon_sheet();
    let icon_sheet = match source.read(&sheet) {
        Ok(_) => Some(sheet),
        Err(x) => {
            notes.push(format!("icon sheet {sheet}: {x} (name tiles)"));
            None
        }
    };
    let c = row(&charstats, "class", &class.name).ok_or(format!("charstats.txt has no class {}", class.name))?;
    let preview = crate::classfx::on().then(|| match weapons::preview_weapons(source, &skills, class, c, &states) {
        Ok(preview) => preview,
        Err(error) => {
            notes.push(format!("preview weapon lookup: {error}"));
            weapons::WeaponPreviews::default()
        }
    });
    let unsummon = matches!(class.code.as_str(), "ama" | "nec" | "dru" | "war")
        && crate::classfx::on()
        && c.iter().any(|(name, value)| {
            name.strip_prefix("Skill ").is_some_and(|slot| slot.parse::<u32>().is_ok())
                && value == "Unsummon"
        });
    let mut list = hero_skills(class, &skills, &desc, &plrmode, &states, timelines.as_ref(), icon_sheet.as_deref(), preview.as_ref(), unsummon);
    if list.is_empty() {
        return Err(format!("skills.txt has no charclass '{}' row", class.code));
    }
    let mut clips: Vec<String> = list.iter().filter_map(|s| s.clip.as_ref().map(|c| c.1.clone())).collect();
    clips.extend(list.iter().flat_map(|s| s.sequence.iter().flatten().map(|st: &ActionStep| st.clip.clone())));
    let shield_layer = preview.as_ref().filter(|preview| preview.equipped.values().any(|items| items.off_hand.is_some()))
        .and_then(|_| {
            let entity_json: Value = serde_json::from_slice(bytes.bytes()).map_err(|error| notes.push(format!("equipment entity: {error}"))).ok()?;
            let timelines = timelines.as_ref()?;
            crate::weaponcast::ShieldLayer::from_source(&entity_json, &states, timelines)
                .map_err(|error| notes.push(format!("equipment shield layer: {error}"))).ok()
        });
    let mut equipment = BTreeMap::new();
    let mut motion_by_family = BTreeMap::new();
    for (id, items) in preview.into_iter().flat_map(|preview| preview.equipped) {
        let motion = motion_by_family.entry(items.family.clone()).or_insert_with(|| {
            let view = weapons::state_view(&states, &items.family);
            let (_, idle) = mode_clip(&view, &plrmode, "NU")?;
            let (_, run) = mode_clip(&view, &plrmode, "RN")?;
            Ok::<_, String>((idle, run))
        });
        let skill = list.iter_mut().find(|skill| skill.id == id).expect("class equipment matches the skill list");
        let shield_clip = shield_layer.as_ref().and_then(|layer| layer.clips.get(&items.family));
        let block = if class.code == "pal" && paladin_starter_items(&items) {
            match mode_clip(&weapons::state_view(&states, &items.family), &plrmode, "BL") {
                Ok((state, clip)) if state == "Block" => Some(clip),
                Ok((state, clip)) => {
                    notes.push(format!("{} block binding unexpected ({state}: {clip})", items.family));
                    None
                }
                Err(error) => {
                    notes.push(format!("{} block mode UNRESOLVED ({error})", items.family));
                    None
                }
            }
        } else {
            None
        };
        match motion {
            Ok((idle, run)) if items.off_hand.is_none() || shield_clip.is_some() => {
                clips.extend([idle.clone(), run.clone()]);
                clips.extend(shield_clip.cloned());
                clips.extend(block.clone());
                equipment.insert(id, (EquippedSkill { items, idle: idle.clone(), run: run.clone(), block }, shield_clip));
            }
            Err(error) => {
                skill.cast = CastState::NotStarted;
                skill.note.push(format!("equipment locomotion UNRESOLVED ({error})"));
            }
            Ok(_) => {
                skill.cast = CastState::NotStarted;
                skill.note.push("equipment shield layer UNRESOLVED (no binding for its family)".into());
            }
        }
    }
    if class.code == "pal" && equipment.values().any(|(gear, _)| paladin_starter_items(&gear.items)) {
        let one_hand = weapons::state_view(&states, "1hs");
        match mode_clip(&one_hand, &plrmode, "A1") {
            Ok((state, clip)) if state == "Attack1" && clip == PALADIN_ATTACK_CLIP => clips.push(clip),
            Ok((state, clip)) => notes.push(format!("Paladin starter Attack1 binding unexpected ({state}: {clip})")),
            Err(error) => notes.push(format!("Paladin starter Attack1 unavailable ({error})")),
        }
    }
    // The run-stop clips of every loaded run (optional clips: a missing one is dropped).
    let stops = crate::locomotion::stops(&states, &plrmode);
    if let Ok(s) = &stops {
        let mut runs: Vec<&str> = clips.iter().map(String::as_str).collect();
        runs.push(&run);
        let w = s.clips_for(&runs);
        clips.extend(w);
    }
    clips.sort();
    clips.dedup();
    let refs: Vec<&str> = clips.iter().map(String::as_str).filter(|clip| *clip != idle && *clip != run).collect();
    let (set, missing) = ActorSet::load_with_skill_clips(source, &entity, "lit", &[&idle, &run], &refs, 0)
        .map_err(|x| format!("{entity}: {x}"))?;
    let mut actor = PlayerActor::new(set, &idle, &run).map_err(|x| format!("{entity}: {x}"))?;
    actor.set_class_graph(&states, &idle_state, &run_state);
    match &stops {
        Ok(s) => notes.extend(actor.enable_stops(s)),
        Err(e) => notes.push(format!("run stop withheld ({e})")),
    }
    for s in list.iter_mut() {
        if let Some((loadout, shield)) = equipment.get(&s.id) {
            if let Some((clip, error)) = [&loadout.idle, &loadout.run].into_iter().chain(*shield)
                .find_map(|clip| missing.get(clip).map(|error| (clip, error))) {
                s.cast = CastState::NotStarted;
                s.note.push(format!("equipment clip UNRESOLVED ({clip}: {error})"));
            }
        }
        if let Some((_, clip)) = &s.clip && let Some(error) = missing.get(clip) {
            s.note.push(format!("clip UNRESOLVED ({clip}: {error})"));
            s.cast = CastState::NotStarted;
            s.fade_state = None;
            s.sequence = None;
            continue;
        }
        if let Some(steps) = &s.sequence {
            if let Err(x) = actor.define_sequence(&sequence_name(s.id), steps) {
                s.note.push(format!("sequence UNRESOLVED ({x}): step 0 clip only"));
                s.sequence = None;
            }
        }
    }
    for (loadout, _) in equipment.values_mut() {
        if let Some(error) = loadout.block.as_ref().and_then(|clip| missing.get(clip)) {
            notes.push(format!("block clip UNRESOLVED ({}: {error})", loadout.block.as_deref().unwrap_or_default()));
            loadout.block = None;
        }
    }
    let equipment = equipment.into_iter().filter_map(|(id, (loadout, _))| {
        list.iter().any(|skill| skill.id == id && skill.cast == CastState::Partial).then_some((id, loadout))
    }).collect();
    let chest_height = bone_height(&actor, "chest").map_err(|x| notes.push(format!("chest bone: {x}"))).ok().flatten();
    Ok(HeroParts { class: class.clone(), actor, skills: list, chest_height, walk_velocity: number(c, "WalkVelocity")?, run_velocity: number(c, "RunVelocity")?, equipment, notes })
}

/// One console line of a loaded class (skills castable / without clip / passive).
pub fn summary(p: &HeroParts) -> String {
    let castable = p.skills.iter().filter(|s| s.cast == CastState::Partial).count();
    let passive = p.skills.iter().filter(|s| s.passive).count();
    let noclip: Vec<&str> = p.skills.iter().filter(|s| !s.passive && s.cast == CastState::NotStarted).map(|s| s.name.as_str()).collect();
    format!(
        "{} ({}): {} skills, {castable} castable, {passive} passive, without clip {}{}",
        p.class.name,
        p.class.code,
        p.skills.len(),
        if noclip.is_empty() { "none".to_string() } else { noclip.join(", ") },
        if p.notes.is_empty() { String::new() } else { format!("; {}", p.notes.join("; ")) }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(t: &str) -> Vec<BTreeMap<String, String>> {
        let mut l = t.lines();
        let head: Vec<&str> = l.next().unwrap().split('\t').collect();
        l.map(|x| head.iter().zip(x.split('\t').chain(std::iter::repeat(""))).map(|(h, v)| (h.to_string(), v.to_string())).collect()).collect()
    }

    #[test]
    fn class_paths_follow_the_name() {
        let c = HeroClass { name: "Zed".into(), code: "zz".into() };
        assert_eq!(c.entity(), "data/hd/character/player/zed.json");
        assert_eq!(c.icon_sheet(), "data/hd/global/ui/spells/zed/zeskillicon.sprite");
    }

    #[test]
    fn installed_bind_demon_uses_the_opening_action_and_held_loop() {
        let installed = d2r_assets::gamefiles::require();
        let person = "data/hd/character/player/warlock";
        let states: Value = serde_json::from_slice(&installed.read(&format!("{person}/warlock_state_machine.json")).unwrap()).unwrap();
        let timelines: Value = serde_json::from_slice(&installed.read(&format!("{person}/animation/combined.timelines")).unwrap()).unwrap();
        let mut source = d2r_assets::source::ExtractedFolder::new(installed.mirror()).unwrap();
        let skills = excel_rows(&mut source, SKILLS_TXT).unwrap();
        let skill = row(&skills, "*Id", "382").unwrap();
        assert_eq!(skill["charclass"], "war");
        assert_eq!(skill["anim"], "SQ");
        for (family, expected_cut) in [
            ("hth", 0.366666734), ("bow", 0.366666734), ("1hs", 0.366666734),
            ("1ht", 0.366666734), ("stf", 0.34), ("2hs", 0.34),
            ("2ht", 0.366666734), ("xbw", 0.366666734),
        ] {
            let view = weapons::state_view(&states, family);
            let (_, opening) = skill_clip(&view, BIND_DEMON, "SQ").unwrap();
            let (mut steps, _) = skill_sequence(&view, &timelines, skill, BIND_DEMON, &opening)
                .unwrap().unwrap();
            hold_bind_demon(&view, &mut steps).unwrap();
            assert_eq!(steps[0].clip, format!("{family}_bind_demon_start"));
            assert!(matches!(steps[0].length, StepLength::Seconds(cut) if (cut - expected_cut).abs() < 1e-6));
            assert_eq!(steps[1].clip, format!("{family}_bind_demon_loop"));
            assert_eq!(steps[1].length, StepLength::Held);
            let release = crate::map_particles::cast::clip_release(&timelines, &opening).unwrap();
            assert!((release.time - 0.200000033).abs() < 1e-6);
        }
        let parts = load_hero(&mut source, &HeroClass { code: "war".into(), name: "Warlock".into() }).unwrap();
        let action = sequence_name(BIND_DEMON);
        assert_eq!(parts.actor.held_step(&action), Some(1));
        assert_eq!(parts.actor.sequence(&action).unwrap().len(), 2);
    }

    #[test]
    fn installed_hero_classes_load() {
        let installed = d2r_assets::gamefiles::require();
        let mut source = d2r_assets::source::ExtractedFolder::new(installed.mirror()).expect("open original game storage source");
        let classes = hero_classes(&mut source).expect("read the installed hero class list");
        assert!(!classes.is_empty());
        let mut errors = Vec::new();
        for class in &classes {
            match load_hero(&mut source, class) {
                Ok(mut parts) => {
                    let equipment_cases: &[(u32, &str, Option<&str>, &str, &str, u32)] = match class.code.as_str() {
                        "ama" => &[(21, "sbw", None, "bow", "bow_attack1", 30), (35, "jav", None, "1ht", "1ht_throw", 58), (10, "spr", None, "2ht", "2ht_jab", 8)],
                        "nec" => &[(73, "dgr", None, "1ht", "1ht_attack1", 14)],
                        "pal" => &[(97, "ssd", Some("buc"), "1hs", "1hs_skill1", 2), (117, "ssd", Some("buc"), "1hs", "1hs_cast", 42)],
                        _ => &[],
                    };
                    for &(id, main, off, family, clip, frame) in equipment_cases {
                        let skill = parts.skills.iter().find(|skill| skill.id == id).unwrap();
                        let loadout = parts.equipment.get(&id).unwrap_or_else(|| panic!("missing equipment for {}: {:?}", skill.name, skill.note));
                        assert_eq!(loadout.items.main_hand.as_deref(), Some(main));
                        assert_eq!(loadout.items.off_hand.as_deref(), off);
                        assert_eq!(loadout.items.family, family);
                        assert_eq!(skill.clip.as_ref().map(|(_, name)| name.as_str()), Some(clip));
                        assert_eq!(skill.icon.as_ref().map(|icon| icon.frame), Some(frame));
                        assert!(parts.actor.set().duration(&loadout.idle).is_ok());
                        assert!(parts.actor.set().duration(&loadout.run).is_ok());
                        // The off-hand loadout carries the installed block-mode binding (State_Block, plrmode BL).
                        assert_eq!(loadout.block.as_deref(), (class.code == "pal" && off == Some("buc")).then_some("1hs_block"));
                        if let Some(block) = &loadout.block {
                            let seconds = parts.actor.set().duration(block).unwrap();
                            assert!((seconds - 0.3).abs() < 1e-3, "installed 1hs_block timeline 0.3 s, got {seconds}");
                        }
                        println!("classes installed {} / {} ({id}): {main} + {off:?}, {family} {clip}, {}:{}",
                            class.name, skill.name, class.icon_sheet(), frame);
                    }
                    if class.code == "pal" && crate::classfx::on() {
                        assert!(paladin_starter(&parts.equipment).is_some());
                        assert!(parts.actor.set().duration(PALADIN_ATTACK_CLIP).is_ok());
                    }
                    let unsummon = parts.skills.iter().find(|skill| skill.id == UNSUMMON);
                    if matches!(class.code.as_str(), "ama" | "nec" | "dru" | "war") && crate::classfx::on() {
                        let unsummon = unsummon.expect("installed charstats grants the owning class Unsummon");
                        let icon = unsummon.icon.as_ref().unwrap();
                        assert_eq!((icon.sprite.as_str(), icon.frame), (COMMON_SKILL_SHEET, 4));
                        assert_eq!(unsummon.clip.as_ref().map(|(_, clip)| clip.as_str()), Some("hth_cast"));
                        assert_eq!(unsummon.cast, CastState::Partial);
                        assert_eq!(parts.skills.last().unwrap().id, UNSUMMON);
                    } else {
                        assert!(unsummon.is_none());
                    }
                    if class.code == "dru" && crate::classfx::on() {
                        let forms = load_forms(&mut source, &mut parts).expect("resolve installed Druid forms");
                        for (form, required) in [("wolf", &[232, 238, 239, 242, 248][..]), ("bear", &[233, 239, 242, 243][..])] {
                            let body = forms.bodies.get(form).unwrap_or_else(|| panic!("missing {form} body: {:?}", parts.notes));
                            for &id in required {
                                let entry = body.skills.iter().find(|skill| skill.id == id).unwrap();
                                assert_eq!(entry.cast, CastState::Partial, "{form} skill {id}: {:?}", entry.note);
                                let (_, clip) = entry.clip.as_ref().unwrap();
                                assert!(body.actor.set().duration(clip).is_ok(), "{form} skill {id} clip {clip}");
                                assert_eq!(parts.skills.iter().find(|skill| skill.id == id).unwrap().cast, CastState::NotStarted);
                                println!("classes installed form {form} skill {id} {} clip {clip}", entry.name);
                            }
                        }
                        for id in [223, 228] {
                            let change = &forms.changes[&id];
                            assert_eq!(change.duration_s, Some(40.0));
                            assert_eq!(change.delay_frames, 25);
                        }
                    }
                    println!("classes installed load: {}", summary(&parts));
                    for skill in parts.skills.iter().filter(|skill| !skill.passive) {
                        if let Some(weapon) = skill.note.iter().find(|note| note.starts_with("weapon preview ")) {
                            println!("classes installed skill {} / {}: {weapon}; clip {:?}", class.name, skill.name, skill.clip);
                            if skill.mode == "SQ" {
                                let (_, clip) = skill.clip.as_ref().expect("installed weapon sequence step 0");
                                let duration = parts.actor.set().duration(clip).expect("installed weapon sequence clip");
                                let later = skill.sequence.as_ref().map(|steps| {
                                    steps.iter().map(|step| {
                                        let duration = parts.actor.set().duration(&step.clip).expect("installed weapon sequence step");
                                        (&step.clip, duration, &step.length)
                                    }).collect::<Vec<_>>()
                                });
                                println!("classes installed sequence {} {}: step 0 {clip} {duration:?} s; sequence {later:?}", skill.id, skill.name);
                            }
                        }
                        if let Some((_, clip)) = &skill.clip && parts.actor.set().duration(clip).is_err() {
                            assert_eq!(skill.cast, CastState::NotStarted, "{} / {}", class.name, skill.name);
                            assert!(skill.note.iter().any(|note| note.contains(clip)), "{} / {}: missing clip diagnostic", class.name, skill.name);
                        }
                    }
                }
                Err(error) => errors.push(format!("{}: {error}", class.name)),
            }
        }
        assert!(errors.is_empty(), "Installed heroes failed to load:\n{}", errors.join("\n"));
    }

    #[test]
    fn installed_target_state_plans() {
        if !crate::classfx::on() {
            return;
        }
        use crate::map_particles::cast::{int, tsv_rows};
        let installed = d2r_assets::gamefiles::require();
        let read = |path: &str| installed.read(path).map(|bytes| bytes.to_vec()).map_err(|error| error.to_string());
        let plans: BTreeMap<_, _> = crate::classfx::class_plans(&read, false).into_iter().collect();
        let rows = tsv_rows(&read(SKILLS_TXT).expect("read the installed skill table"));
        let mut errors = Vec::new();
        let mut targeted = 0;
        for row in rows.iter().filter(|row| matches!(int(row, "srvdofunc"), Some(6 | 30))) {
            let Some(id) = int(row, "*Id").filter(|id| *id >= 0).map(|id| id as u32) else { continue };
            let class = row.get("charclass").map(String::as_str).unwrap_or("");
            if class.is_empty() || class == "sor" {
                continue;
            }
            targeted += 1;
            if !plans.get(&id).is_some_and(|plan| plan.is_ok()) {
                errors.push(format!("{} ({id}): {:?}", row["skill"], plans.get(&id).and_then(|plan| plan.as_ref().err())));
            }
        }
        assert!(targeted > 0);
        println!("classes installed target-state plans checked: {targeted}");
        assert!(errors.is_empty(), "Installed target states failed to load:\n{}", errors.join("\n"));
    }

    /// Authored shape only (no game values): own state first, then SC's generic state, then the plrmode fallback.
    #[test]
    fn skills_take_own_generic_and_mode_clips() {
        let c = HeroClass { name: "Zed".into(), code: "zz".into() };
        let skills = rows("skill\t*Id\tcharclass\tanim\tpassive\tskilldesc\nA\t1\tzz\tSC\t\ta\nB\t2\tzz\tA1\t\t\nC\t3\tzz\t\t1\t\nD\t4\tzz\tKK\t\t\nE\t5\tyy\tSC\t\t\n");
        let desc = rows("skilldesc\tIconCel\na\t7\n");
        let plrmode = rows("Name\tCode\nDeath\tDT\nAttack1\tA1\n");
        let states = json!({"states": [
            {"_name": "Cast", "modeId": 0, "skillIndex": -1, "stepIndex": 0, "animationBindings": {"hth": ["hth_cast"]}},
            {"_name": "Attack1", "modeId": 1, "skillIndex": -1, "stepIndex": 0, "animationBindings": {"hth": ["hth_attack1"]}}
        ]});
        let l = hero_skills(&c, &skills, &desc, &plrmode, &states, None, Some("sheet"), None, false);
        assert_eq!(l.iter().map(|s| s.id).collect::<Vec<_>>(), vec![1, 2, 3, 4], "class rows only, table order");
        assert_eq!(l[0].clip.as_ref().map(|c| c.1.as_str()), Some("hth_cast"));
        assert_eq!(l[0].icon.as_ref().map(|i| i.frame), Some(7));
        assert_eq!(l[1].clip.as_ref().map(|c| c.1.as_str()), Some("hth_attack1"), "A1 through plrmode row 1");
        assert_eq!((l[2].passive, l[2].cast), (true, CastState::NotStarted));
        assert_eq!((l[3].clip.is_none(), l[3].cast), (true, CastState::NotStarted), "KK has no plrmode row here");
        assert_eq!(l[1].cast, CastState::Partial);
        let aura = hero_skills(&c, &rows("skill	*Id	charclass	anim
F	6	zz	
"), &desc, &plrmode, &states, None, None, None, false);
        assert_eq!((aura[0].clip.is_none(), aura[0].cast), (true, CastState::Partial), "an empty anim casts without a clip");
    }
}
