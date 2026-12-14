//! The stage list of the realm screens from the installed layouts (shared by the headless batch
//! `frontend-stage` and the packaged client's realm window).
//!
//! Stage 0 is character create (the installed `charactercreatepanelhd` heroes, CharSel_Unselected); then Acts I..V of
//! character select (`mainmenupanelhd`), each with the heroes of the classes it shows (class % 5 + 1). A select hero
//! is decoded from its statstring appearance components (`frontend_hero::gfx`) and dressed by the connected
//! world's rule (`equip::dress`: the helm in composit slot 0 at the head socket with its layer change). A live
//! character stands in the act of its statstring act byte (`stage3d::select_act`). Without live characters each
//! class gets its charstats.txt starting loadout (FIXTURE, the same D2MOO rule) in the act `select_act(class index)`
//! (FIXTURE spread, so the batch renders all five acts). A live row whose summary is
//! all 0xFF and that lists the imported save's worn items gets its components encoded from them (FIXTURE, printed).
//!
//! The lobby capture stage (`stage_specs_lobby` with `lobby`, after the acts): the biome `ui_lobby.json` alone
//! with the `lobbybackgroundpanelhd` MainCaptureCamera (`stage3d::lobby_stage`). Every live character (else each
//! class's starting loadout, FIXTURE) stands at the MainCharacterCapture loader (view 0), decoded and dressed as in
//! character select; the shot `lobby-<name or class>` shows one of them.
use std::path::Path;

use d2r_ui::frontend::stage3d::{self, CLASSES};
use d2r_ui::frontend::tree::Tree;

use super::{Camera, CaptureLoader, StageHero, StageSpec};
use crate::frontend_hero::gfx::Items;
use crate::frontend_hero::{FrontendHero, HeroSpec, Pose, resolve_heroes, spec_from_stage};
use d2r_assets::source::ExtractedFolder;

/// One live realm character: name, class name (`stage3d::CLASSES`), its 11 statstring appearance components, the
/// worn items (code, body location) of the imported save, if known, and the statstring act byte.
pub type Live = (String, String, [u8; 11], Vec<(String, String)>, u8);

/// [`Live`] with the statstring's 11 item color transform bytes (`0xFF` = none).
pub type LiveColored = (String, String, [u8; 11], [u8; 11], Vec<(String, String)>, u8);

/// One shot of the stage list: name (`create`, `select-<name or class>`), stage index and shown hero.
pub type Shot = (String, usize, Option<usize>);

#[derive(Clone, Copy)]
struct Roster<'a> {
    live: Option<&'a [LiveColored]>,
    worn: &'a [Vec<(String, String)>],
}

pub(super) type Row<'a> = (String, &'static str, [u8; 11], [u8; 11], &'a [(String, String)]);

/// (shot, class name, components, colors, confirmed equipment) of the live characters `keep` takes, else of each class `fixture` takes
/// (its starting loadout, FIXTURE).
fn rows<'a>(
    items: &Items,
    roster: Roster<'a>,
    keep: &dyn Fn(&LiveColored) -> bool,
    fixture: &dyn Fn(usize) -> bool,
    prefix: &str,
) -> Result<Vec<Row<'a>>, String> {
    match roster.live {
        Some(live) => live
            .iter()
            .enumerate()
            .filter(|(_, l)| keep(l))
            .map(|(index, l)| -> Result<_, String> {
                let shot = format!("{prefix}-{}", l.0.to_ascii_lowercase());
                let class = CLASSES[CLASSES.iter().position(|c| *c == l.1).ok_or_else(|| format!("{shot}: class {:?}", l.1))?];
                let mut gfx = l.2;
                let colors = l.3;
                if gfx == [0xFF; 11] && !l.4.is_empty() {
                    gfx = items.worn_components(&l.4).map_err(|e| format!("{shot}: {e}"))?;
                    println!("FRONTEND {shot}: live summary all 0xFF; FIXTURE components {gfx:02x?} from the imported save's worn items {:?}", l.4);
                }
                // Index before filtering by act. A fixture or a mismatched side list
                // cannot establish which equipped items belong to this header.
                let worn = if roster.worn.len() == live.len() && l.4.is_empty() && gfx != [0xff; 11] {
                    roster.worn[index].as_slice()
                } else {
                    &[]
                };
                Ok((shot, class, gfx, colors, worn))
            })
            .collect(),
        None => (0..CLASSES.len())
            .filter(|c| fixture(*c))
            .map(|c| -> Result<_, String> { Ok((format!("{prefix}-{}", CLASSES[c].to_ascii_lowercase()), CLASSES[c], items.starting_components(CLASSES[c])?, [0xFF; 11], &[][..])) })
            .collect(),
    }
}

/// The installed class name of `name` (any case).
pub(super) fn class(name: &str) -> Result<&'static str, String> {
    CLASSES.iter().copied().find(|c| c.eq_ignore_ascii_case(name)).ok_or_else(|| format!("class {name:?}"))
}

/// The heroes of `rows`: decoded from their components and dressed by the connected world's rule.
pub(super) fn heroes(source: &mut ExtractedFolder, items: &Items, rows: &[Row<'_>]) -> Result<Vec<FrontendHero>, String> {
    let classes = crate::classes::hero_classes(source)?;
    rows.iter().map(|row| super::confirmed_worn::resolve(source, &classes, items, row)).collect()
}

/// The stages and their shots. `skip_create` / `skip_select` leave the create stage / the select acts out.
pub fn stage_specs(root: &Path, skip_create: bool, skip_select: bool, live: Option<&[Live]>) -> Result<(Vec<StageSpec>, Vec<Shot>), String> {
    stage_specs_lobby(root, skip_create, skip_select, false, live)
}

/// [`stage_specs`], with the lobby capture stage last when `lobby`.
pub fn stage_specs_lobby(root: &Path, skip_create: bool, skip_select: bool, lobby: bool, live: Option<&[Live]>) -> Result<(Vec<StageSpec>, Vec<Shot>), String> {
    let colored: Option<Vec<LiveColored>> = live.map(|list| {
        list.iter()
            .map(|(n, c, a, w, act)| (n.clone(), c.clone(), *a, [0xFF; 11], w.clone(), *act))
            .collect()
    });
    stage_specs_lobby_colored(root, skip_create, skip_select, lobby, colored.as_deref())
}

/// [`stage_specs_lobby`] carrying each live character's 11 statstring item color bytes.
pub fn stage_specs_lobby_colored(root: &Path, skip_create: bool, skip_select: bool, lobby: bool, live: Option<&[LiveColored]>) -> Result<(Vec<StageSpec>, Vec<Shot>), String> {
    build(root, skip_create, skip_select, lobby, Roster { live, worn: &[] })
}

/// Local rosters only. Supply one list of validated (code, body location) pairs per
/// live row in input order. Leave unconfirmed rows empty and keep the fixture field
/// of LiveColored empty. The header alone determines slots, colors and pose.
pub fn stage_specs_lobby_confirmed(
    root: &Path, skip_create: bool, skip_select: bool, lobby: bool,
    live: &[LiveColored], worn: &[Vec<(String, String)>],
) -> Result<(Vec<StageSpec>, Vec<Shot>), String> {
    build(root, skip_create, skip_select, lobby, Roster { live: Some(live), worn })
}

fn build(root: &Path, skip_create: bool, skip_select: bool, lobby: bool, roster: Roster<'_>) -> Result<(Vec<StageSpec>, Vec<Shot>), String> {
    let reader = d2r_ui::assets::GameReader::new()?;
    let assets = d2r_ui::assets::Assets::load(Box::new(reader))?;
    let create = stage3d::create_stage(&Tree::load(&assets, d2r_ui::frontend::character_create::FILE)?)?;
    let select = stage3d::select_stage(&Tree::load(&assets, d2r_ui::frontend::character_select::MENU_FILE)?)?;
    let mut source = d2r_assets::source::ExtractedFolder::new(root.join(".local/extracted")).map_err(|e| e.to_string())?;
    let mut stages = vec![];
    let mut shots = vec![];
    if !skip_create {
        let create_specs: Vec<HeroSpec> = create.heroes.iter().map(|h| spec_from_stage(h, Pose::Create)).collect::<Result<_, _>>()?;
        let create_heroes = resolve_heroes(&mut source, &create_specs)?;
        stages.push(StageSpec {
            name: "create".into(),
            preset: create.preset.into(),
            act: None,
            act_eyes: vec![],
            camera: Camera::from_stage(&create.camera),
            heroes: create_heroes.into_iter().zip(&create.heroes).map(|(hero, h)| StageHero { hero, at: h.position, yaw_degrees: h.yaw_degrees }).collect(),
            biome: None,
            capture_offset: None,
            loaders: vec![],
        });
        shots.push(("create".to_string(), 0, None));
    }
    if skip_select && !lobby {
        return Ok((stages, shots));
    }
    let items = Items::load(&mut source)?;
    if !skip_select {
        select_specs(&mut source, &items, &select, roster, &mut stages, &mut shots)?;
    }
    if lobby {
        let l = stage3d::lobby_stage(&Tree::load(&assets, d2r_ui::frontend::lobby::FILE)?)?;
        let main = l.view(0).ok_or("lobby: no view 0")?;
        if main.animation != select.animation {
            println!("FRONTEND lobby: the capture loader's animation {:?} differs from the select loader's {:?}; the heroes take the select pose", main.animation, select.animation);
        }
        let rows = rows(&items, roster, &|_| true, &|_| true, "lobby")?;
        let heroes = heroes(&mut source, &items, &rows)?;
        for (i, (shot, ..)) in rows.iter().enumerate() {
            shots.push((shot.clone(), stages.len(), Some(i)));
        }
        stages.push(StageSpec {
            name: "lobby".into(),
            preset: l.biome.into(),
            act: None,
            act_eyes: vec![],
            camera: Camera::from_stage(&l.camera),
            heroes: heroes.into_iter().map(|hero| StageHero { hero, at: main.position, yaw_degrees: main.yaw_degrees }).collect(),
            biome: Some(l.biome.into()),
            capture_offset: Some(l.capture_offset),
            // The main portrait can also change after the stage opens.
            loaders: l.captures.iter().map(|c| CaptureLoader { view: c.view, at: c.position, yaw_degrees: c.yaw_degrees, class: c.class }).collect(),
        });
    }
    Ok((stages, shots))
}

/// The five character select acts.
fn select_specs(source: &mut ExtractedFolder, items: &Items, select: &stage3d::SelectStage, roster: Roster<'_>, stages: &mut Vec<StageSpec>, shots: &mut Vec<Shot>) -> Result<(), String> {
    let eyes: Vec<[f32; 3]> = (1..=5).map(|a| select.act(a).map(|s| s.camera.position).ok_or(format!("act {a}"))).collect::<Result<_, _>>()?;
    for act in 1..=5u8 {
        let stage = select.act(act).ok_or(format!("select act {act}"))?;
        // (shot, class, components, colors): the live characters of this act's classes, else each class's starting loadout.
        let rows = rows(items, roster, &|l| stage3d::select_act(l.5) == act, &|c| stage3d::select_act(c as u8) == act, "select")?;
        if rows.is_empty() {
            continue;
        }
        let heroes = heroes(source, items, &rows)?;
        for (i, (shot, ..)) in rows.iter().enumerate() {
            shots.push((shot.clone(), stages.len(), Some(i)));
        }
        stages.push(StageSpec {
            name: format!("act{act}"),
            preset: select.preset.into(),
            act: Some(act),
            act_eyes: eyes.clone(),
            camera: Camera::from_stage(&stage.camera),
            heroes: heroes.into_iter().map(|hero| StageHero { hero, at: stage.position, yaw_degrees: stage.yaw_degrees }).collect(),
            biome: None,
            capture_offset: None,
            loaders: vec![CaptureLoader { view: 0, at: stage.position, yaw_degrees: stage.yaw_degrees, class: None }],
        });
    }
    Ok(())
}
