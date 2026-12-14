//! Source form actors and mode restrictions for the Druid skill test.
use super::*;

const STATES: &str = "data/global/excel/states.txt";
const MONSTATS: &str = "data/global/excel/monstats.txt";
const MONMODE: &str = "data/global/excel/monmode.txt";
const TRANSFORM_HANDLER: &str = "116";
const CLASSIC_HZ: f64 = 25.0;

type Row = BTreeMap<String, String>;

fn text<'a>(row: &'a Row, column: &str) -> &'a str {
    row.get(column).map(|value| value.trim()).unwrap_or("")
}

pub struct FormChange {
    pub state: String,
    pub duration_s: Option<f64>,
    pub delay_frames: u32,
}

#[derive(Default)]
pub struct FormSet {
    pub changes: BTreeMap<u32, FormChange>,
    pub bodies: BTreeMap<String, HeroParts>,
    /// A source restriction of 2 requires one of these states even when the hero is human.
    pub required: BTreeMap<u32, Vec<String>>,
}

#[derive(Debug)]
struct FormSource {
    state: String,
    monster: String,
    group: u32,
}

fn form_source(state: &str, states: &[Row], monstats: &[Row]) -> Result<FormSource, String> {
    let state_row = row(states, "state", state).ok_or_else(|| format!("states.txt has no {state}"))?;
    if text(state_row, "transform") != "1" || text(state_row, "disguise") != "1" || text(state_row, "gfxtype") != "1" {
        return Err(format!("{state} is not a monster transform/disguise"));
    }
    let group = text(state_row, "group").parse::<u32>().ok().filter(|group| *group != 0)
        .ok_or_else(|| format!("{state} has no transform group"))?;
    let gfx_class = text(state_row, "gfxclass");
    let monster = row(monstats, "*hcIdx", gfx_class).map(|record| text(record, "Id"))
        .filter(|id| !id.is_empty()).ok_or_else(|| format!("{state} gfxclass {gfx_class} missing in monstats.txt"))?;
    if !monster.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!("{state} has an invalid source actor id"));
    }
    Ok(FormSource { state: state.into(), monster: monster.into(), group })
}

/// The classic skill formula callback evaluates ln12 at zero for an unlearned skill.
/// The viewer skill test has no invested passive points. Leave other cross-skill formulae unresolved.
fn duration_s(skill: &Row, skills: &[Row]) -> Option<f64> {
    let formula = text(skill, "auralencalc");
    let formula = match formula.split_once("+skill('") {
        Some((base, rest)) if rest.strip_suffix("'.ln12)").is_some_and(|name| {
            row(skills, "skill", name).is_some_and(|entry| text(entry, "passive") == "1")
        }) => base,
        _ => formula,
    };
    let params = std::array::from_fn(|n| text(skill, &format!("Param{}", n + 1)).parse().unwrap_or(0));
    let frames = d2r_game::missile_unit_hit::eval_skill_calc(formula, &params, 1, &|_| None).ok()?;
    (frames > 0).then(|| f64::from(frames) / CLASSIC_HZ)
}

fn required_states(skill: &Row) -> Vec<String> {
    ["State1", "State2", "State3"].into_iter().map(|column| text(skill, column))
        .filter(|state| !state.is_empty()).map(str::to_owned).collect()
}

fn monster_mode(skill: &Row) -> &str {
    match text(skill, "monanim") {
        "" | "xx" => text(skill, "anim"),
        mode => mode,
    }
}

fn form_clip(
    states: &Value,
    monmode: &[Row],
    mode: &str,
) -> Result<(String, String), String> {
    let (index, mode_row) = monmode.iter().enumerate()
        .find(|(_, record)| text(record, "code") == mode)
        .ok_or_else(|| format!("monmode.txt has no {mode}"))?;
    let binding = states["states"].as_array().into_iter().flatten().find(|state| {
        state["modeId"].as_u64() == Some(index as u64)
            && state["skillIndex"].as_i64().is_none_or(|id| id < 0)
            && state["stepIndex"].as_u64().is_none_or(|step| step == 0)
    });
    if let Some(state) = binding {
        let bindings = &state["animationBindings"];
        let clip = bindings["hth"].as_array()
            .or_else(|| bindings.as_object().filter(|families| families.len() == 1)?.values().next()?.as_array());
        if let Some(clip) = clip.filter(|clips| clips.len() == 1).and_then(|clips| clips[0].as_str()) {
            return Ok((state["_name"].as_str().unwrap_or_default().into(), clip.into()));
        }
    }
    // The same canonical clip names used by the Bestiary roster are checked against the archive below.
    let clip = text(mode_row, "name");
    if clip.is_empty() {
        return Err(format!("monmode.txt {mode} has no source clip name"));
    }
    Ok((String::new(), clip.into()))
}

fn load_body(
    source: &mut dyn AssetSource,
    hero: &HeroParts,
    form: &FormSource,
    skill_rows: &[Row],
    monmode: &[Row],
) -> Result<HeroParts, String> {
    let path = format!("data/hd/character/enemy/{}.json", form.monster);
    let bytes = source.read(&path).map_err(|error| error.to_string())?;
    let def = d2r_assets::actor::read_actor_definition(bytes.bytes(), "lit").map_err(|error| error.to_string())?;
    let state_bytes = source.read(&def.state_machine).map_err(|error| error.to_string())?;
    let states: Value = serde_json::from_slice(state_bytes.bytes()).map_err(|error| error.to_string())?;
    let (idle_state, idle) = form_clip(&states, monmode, "NU")?;
    let (run_state, run) = form_clip(&states, monmode, "RN")?;
    let mut skills = hero.skills.clone();
    for skill in skills.iter_mut().filter(|skill| !skill.passive) {
        let Some(record) = row(skill_rows, "*Id", &skill.id.to_string()) else { continue };
        skill.clip = None;
        skill.sequence = None;
        skill.fade_state = None;
        skill.cast = CastState::NotStarted;
        let allowed = match text(record, "restrict") {
            "1" => true,
            "2" => required_states(record).iter().any(|state| state == &form.state),
            _ => false,
        };
        if !allowed {
            skill.note.push(format!("form {} does not satisfy the installed skills.txt restriction", form.state));
            continue;
        }
        let mode = monster_mode(record);
        match form_clip(&states, monmode, mode) {
            Ok(clip) => {
                skill.note.retain(|note| !note.starts_with("clip UNRESOLVED"));
                skill.note.push(format!("form {} monstats {} mode {mode} clip {}", form.state, form.monster, clip.1));
                skill.clip = Some(clip);
                skill.cast = CastState::Partial;
            }
            Err(reason) => skill.note.push(format!("form {} clip UNRESOLVED ({reason})", form.state)),
        }
    }
    let mut clips: Vec<_> = skills.iter().filter_map(|skill| skill.clip.as_ref().map(|(_, clip)| clip.as_str()))
        .filter(|clip| *clip != idle && *clip != run).collect();
    // The form's skill1 clip poses the transform object effect (HYPOTHESIS trigger).
    if crate::map_actor::s1_objfx_on() && idle != "skill1" && run != "skill1" {
        clips.push("skill1");
    }
    clips.sort_unstable();
    clips.dedup();
    let (set, missing) = ActorSet::load_with_skill_clips(source, &path, "lit", &[&idle, &run], &clips, 0)
        .map_err(|error| error.to_string())?;
    let mut actor = PlayerActor::new(set, &idle, &run).map_err(|error| error.to_string())?;
    actor.set_class_graph(&states, &idle_state, &run_state);
    for skill in &mut skills {
        if let Some((_, clip)) = &skill.clip && let Some(reason) = missing.get(clip) {
            skill.note.push(format!("form {} clip UNRESOLVED ({clip}: {reason})", form.state));
            skill.clip = None;
            skill.cast = CastState::NotStarted;
        }
    }
    let chest_height = bone_height(&actor, "chest").ok().flatten();
    Ok(HeroParts {
        class: hero.class.clone(), actor, skills, chest_height,
        walk_velocity: hero.walk_velocity, run_velocity: hero.run_velocity,
        equipment: BTreeMap::new(),
        notes: vec![format!("{} from states.txt gfxclass and monstats {}", form.state, form.monster)],
    })
}

/// Build both form bodies on the existing class loader thread. A missing form leaves the human class usable.
pub fn load_forms(source: &mut dyn AssetSource, hero: &mut HeroParts) -> Result<FormSet, String> {
    let mut forms = FormSet::default();
    if hero.class.code != "dru" || !crate::classfx::on() {
        return Ok(forms);
    }
    let read_error = |error: crate::Error| error.to_string();
    let skills = excel_rows(source, SKILLS_TXT).map_err(read_error)?;
    let states = excel_rows(source, STATES).map_err(read_error)?;
    let monstats = excel_rows(source, MONSTATS).map_err(read_error)?;
    let monmode = excel_rows(source, MONMODE).map_err(read_error)?;
    let mut sources = BTreeMap::new();
    for record in skills.iter().filter(|record| text(record, "charclass") == hero.class.code) {
        let Ok(id) = text(record, "*Id").parse::<u32>() else { continue };
        if text(record, "restrict") == "2" {
            forms.required.insert(id, required_states(record));
        }
        if text(record, "srvdofunc") != TRANSFORM_HANDLER {
            continue;
        }
        let state = text(record, "aurastate");
        match form_source(state, &states, &monstats) {
            Ok(form) => {
                forms.changes.insert(id, FormChange {
                    state: state.into(),
                    duration_s: duration_s(record, &skills),
                    delay_frames: text(record, "globaldelay").parse().unwrap_or(0),
                });
                sources.insert(state.to_owned(), form);
            }
            Err(error) => hero.notes.push(format!("form {state} WITHHELD ({error})")),
        }
    }
    if let Some(first) = sources.values().next() && sources.values().any(|form| form.group != first.group) {
        return Err("forms have different source transform groups".into());
    }
    for (state, form) in sources {
        match load_body(source, hero, &form, &skills, &monmode) {
            Ok(body) => { forms.bodies.insert(state, body); }
            Err(error) => hero.notes.push(format!("form {state} WITHHELD ({error})")),
        }
    }
    for skill in &mut hero.skills {
        if let Some(required) = forms.required.get(&skill.id) {
            skill.clip = None;
            skill.sequence = None;
            skill.fade_state = None;
            skill.cast = CastState::NotStarted;
            skill.note.push(format!("requires form {}", required.join(" or ")));
        }
    }
    Ok(forms)
}
