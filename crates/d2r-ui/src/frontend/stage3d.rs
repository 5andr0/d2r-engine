//! The 3D stages behind the realm screens: the Camera3DWidget, HDCharacterSelectorWidget,
//! PlayerLoaderWidget and PlayerMoverWidget fields of the installed layouts, as data the renderer reads.
//!
//! SOURCE (installed layouts, 3.3.93847 frozen host):
//! - `charactercreatepanelhd.json`: one Camera3DWidget (position, yaw, pitch, fov, frustum and player bounds, outdoor
//!   shadow, `visDataPath`, `iblDataPath`) and one HDCharacterSelectorWidget per class with `player/playerClass`,
//!   `player/position`, `player/yawDegrees`, the held item models `player/rightHand`, `player/leftHand`,
//!   `player/shield` (installed item model paths) and the armor level of `player/torso`, `legs`, `rightArm`, `leftArm`,
//!   `spec1`, `spec2` ("Light" / "Heavy").
//! - `mainmenupanelhd.json`: five act Camera3DWidgets and PlayerMoverWidgets, chosen by `activateOnMessage`
//!   `CharacterSelect:SelectAct:ActN`, and the Player PlayerLoaderWidget's `animation` (`FrontendNeutral`).
//! - The entity part variants are `lit`, `med` and `hvy` (`UnitPartComponent` of the class entities).
//! - The character create scene is the env preset `data/hd/env/preset/ui/charactercreate.json`: its entities lie at
//!   x 1000 to 1079, inside the create camera's frustum bounds (x 1015 to 1080); the five act scenes share
//!   `data/hd/env/preset/ui/frontendact2.json` (the Bestiary Cinematic reads the same pair).
//!
//! The Warlock (class 7, `playerclass.txt` row `war`, `warlock.json`) is installed and shown like the other classes;
//! whether a realm accepts class 7 is the server's answer.
//!
//! HYPOTHESIS: an armor part the selector leaves out is `lit`; "Medium" (not used by any installed selector) is `med`.
//!
//! The lobby captures (`lobbybackgroundpanelhd.json`, SOURCE): the Camera3DWidget `MainCaptureCamera`
//! (`isCaptureCamera`, `captureOffset`, no player bounds) and the PlayerLoaderWidgets `MainCharacterCapture`
//! (`captureInView` 0, no class: the own character) and `CharacterCapture1..8` (`captureInView` 1..8, a default
//! `playerClass` each). The scene is the biome `ui_lobby.json` alone: no env preset names it, and its visual data
//! is the camera's `ui_frontend_lobby.json` (the biome's `visualDataFilenames`). View n is seen from the camera moved
//! by n x `captureOffset` (the loaders stand 20 units apart in y, the offset is [0, 20, 0]).

use super::tree::{Node, Tree};
use crate::jsonc;
use serde_json::Value;

/// The character create scene (see the module notes).
pub const CREATE_PRESET: &str = "data/hd/env/preset/ui/charactercreate.json";
/// The character create pose state (see [`CreateStage::animation`]).
pub const CREATE_POSE: &str = "CharSel_Unselected";
/// The five act scenes of the character select.
pub const ACT_PRESET: &str = "data/hd/env/preset/ui/frontendact2.json";

/// The lobby capture scene (see the module notes).
pub const LOBBY_BIOME: &str = "data/hd/env/biome/ui_lobby.json";

/// `playerclass.txt` order, which is the MCP class order (Amazon = 0).
pub const CLASSES: [&str; 8] = ["Amazon", "Sorceress", "Necromancer", "Paladin", "Barbarian", "Druid", "Assassin", "Warlock"];

/// A Camera3DWidget.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera3d {
    pub position: [f32; 3],
    pub yaw_degrees: f32,
    pub pitch_degrees: f32,
    pub fov_degrees: f32,
    /// min and max per axis (the layouts give some endpoints in descending order)
    pub frustum_bounds: [[f32; 3]; 2],
    pub player_bounds: [[f32; 3]; 2],
    pub outdoor_shadow: bool,
    pub vis: String,
    pub ibl: String,
}

/// An entity part variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Armor {
    Light,
    Medium,
    Heavy,
}

impl Armor {
    /// The `UnitPartComponent` variant.
    pub fn variant(self) -> &'static str {
        match self {
            Armor::Light => "lit",
            Armor::Medium => "med",
            Armor::Heavy => "hvy",
        }
    }

    fn from_field(s: &str) -> Option<Self> {
        match s {
            "Light" => Some(Armor::Light),
            "Medium" => Some(Armor::Medium),
            "Heavy" => Some(Armor::Heavy),
            _ => None,
        }
    }
}

/// The armored entity parts and their selector field names.
pub const PARTS: [(&str, &str); 6] = [("torso", "torso"), ("legs", "legs"), ("rarm", "rightArm"), ("larm", "leftArm"), ("special1", "spec1"), ("special2", "spec2")];

/// One hero of a stage.
#[derive(Clone, Debug, PartialEq)]
pub struct Hero {
    /// MCP class (index into [`CLASSES`])
    pub class: u8,
    pub position: [f32; 3],
    pub yaw_degrees: f32,
    /// installed item model paths
    pub right_hand: Option<String>,
    pub left_hand: Option<String>,
    pub shield: Option<String>,
    /// variant per entity part, in [`PARTS`] order
    pub parts: [Armor; 6],
    /// the selector's screen rect (layout units, relative to the screen centre) for picking; zero for character select
    pub rect: [f32; 4],
}

impl Hero {
    /// The part selection the actor definition reads (`part` -> `variant`).
    pub fn part_variants(&self) -> Vec<(&'static str, &'static str)> {
        PARTS.iter().zip(self.parts).map(|((part, _), a)| (*part, a.variant())).collect()
    }
}

/// The character create stage: the scene, the camera and one hero per realm class.
#[derive(Clone, Debug, PartialEq)]
pub struct CreateStage {
    pub preset: &'static str,
    pub camera: Camera3d,
    pub heroes: Vec<Hero>,
    /// the heroes' pose state. The selector names none; HYPOTHESIS: every class state machine's `CharSel_Unselected`
    /// (modeId 100, one `hth` binding; the Druid spells it `CHARSEL_UNSELECTED`), whose `CharSel_Selected`,
    /// `_ToSelected` and `_FromSelected` siblings match the class selection's hover.
    pub animation: &'static str,
}

/// The character select stage of one act (1 to 5).
#[derive(Clone, Debug, PartialEq)]
pub struct ActStage {
    pub act: u8,
    pub camera: Camera3d,
    pub position: [f32; 3],
    pub yaw_degrees: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectStage {
    pub preset: &'static str,
    pub acts: Vec<ActStage>,
    pub animation: String,
}

impl SelectStage {
    pub fn act(&self, act: u8) -> Option<&ActStage> {
        self.acts.iter().find(|a| a.act == act)
    }
}

/// One capture view of the lobby: a PlayerLoaderWidget.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// `captureInView`: 0 is the main portrait, 1..8 the member figurines
    pub view: u32,
    /// the loader's default class (index into [`CLASSES`]); None for the main capture (the own character)
    pub class: Option<u8>,
    pub position: [f32; 3],
    pub yaw_degrees: f32,
    pub animation: String,
}

/// The lobby capture stage: the capture camera and its views.
#[derive(Clone, Debug, PartialEq)]
pub struct LobbyStage {
    pub biome: &'static str,
    /// the capture camera; its `player_bounds` are its frustum bounds (a capture camera has none)
    pub camera: Camera3d,
    /// `captureOffset`: view n's eye is the camera position + n x this
    pub capture_offset: [f32; 3],
    /// by view (0 first)
    pub captures: Vec<Capture>,
}

impl LobbyStage {
    pub fn view(&self, view: u32) -> Option<&Capture> {
        self.captures.iter().find(|c| c.view == view)
    }

    /// View `view`'s camera eye.
    pub fn eye(&self, view: u32) -> [f32; 3] {
        std::array::from_fn(|i| self.camera.position[i] + view as f32 * self.capture_offset[i])
    }
}

fn num(v: Option<&Value>, what: &str) -> Result<f32, String> {
    jsonc::num(v).filter(|n| n.is_finite()).ok_or_else(|| format!("{what}: not a number"))
}

fn vec3(v: Option<&Value>, what: &str) -> Result<[f32; 3], String> {
    let a = v.and_then(Value::as_array).filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: not a 3-vector"))?;
    Ok([num(a.first(), what)?, num(a.get(1), what)?, num(a.get(2), what)?])
}

fn bounds(n: &Node, min: &str, max: &str) -> Result<[[f32; 3]; 2], String> {
    let a = vec3(n.fields.get(min), &format!("{}.{min}", n.name))?;
    let b = vec3(n.fields.get(max), &format!("{}.{max}", n.name))?;
    Ok([std::array::from_fn(|i| a[i].min(b[i])), std::array::from_fn(|i| a[i].max(b[i]))])
}

fn camera(n: &Node) -> Result<Camera3d, String> {
    let f = |k: &str| num(n.fields.get(k), &format!("{}.{k}", n.name));
    let frustum_bounds = bounds(n, "frustumBoundsMin", "frustumBoundsMax")?;
    // a capture camera (`isCaptureCamera`) has no player bounds: its frustum bounds stand in
    let capture = n.fields.get("isCaptureCamera").and_then(Value::as_bool).unwrap_or(false);
    let player_bounds = if capture && n.fields.get("playerBoundsMin").is_none() { frustum_bounds } else { bounds(n, "playerBoundsMin", "playerBoundsMax")? };
    Ok(Camera3d {
        position: vec3(n.fields.get("position"), &format!("{}.position", n.name))?,
        yaw_degrees: f("yawDegrees")?,
        pitch_degrees: f("pitchDegrees")?,
        fov_degrees: f("fovDegrees")?,
        frustum_bounds,
        player_bounds,
        outdoor_shadow: n.fields.get("enableOutdoorShadow").and_then(Value::as_bool).unwrap_or(false),
        vis: n.str("visDataPath").ok_or_else(|| format!("{}: no visDataPath", n.name))?.into(),
        ibl: n.str("iblDataPath").ok_or_else(|| format!("{}: no iblDataPath", n.name))?.into(),
    })
}

fn item(n: &Node, key: &str) -> Option<String> {
    n.str(key).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn hero(n: &Node) -> Result<Option<Hero>, String> {
    let Some(class) = n.str("player/playerClass") else { return Err(format!("{}: no player/playerClass", n.name)) };
    let Some(class) = CLASSES.iter().position(|c| *c == class) else { return Ok(None) };
    let mut parts = [Armor::Light; 6];
    for (slot, (_, field)) in parts.iter_mut().zip(PARTS) {
        if let Some(v) = n.str(&format!("player/{field}")) {
            *slot = Armor::from_field(v).ok_or_else(|| format!("{}: player/{field} {v:?}", n.name))?;
        }
    }
    Ok(Some(Hero {
        class: class as u8,
        position: vec3(n.fields.get("player/position"), &format!("{}.player/position", n.name))?,
        yaw_degrees: num(n.fields.get("player/yawDegrees"), &format!("{}.player/yawDegrees", n.name))?,
        right_hand: item(n, "player/rightHand"),
        left_hand: item(n, "player/leftHand"),
        shield: item(n, "player/shield"),
        parts,
        rect: [n.at[0], n.at[1], n.size[0], n.size[1]],
    }))
}

/// The main menu Player loader's animation state.
fn animation(menu: &Tree) -> Result<String, String> {
    menu.nodes
        .iter()
        .find(|n| n.kind == "PlayerLoaderWidget" && n.name == "Player")
        .and_then(|n| n.str("animation"))
        .map(str::to_owned)
        .ok_or_else(|| format!("{}: no Player loader animation", menu.file))
}

/// `create`: `charactercreatepanelhd`.
pub fn create_stage(create: &Tree) -> Result<CreateStage, String> {
    let cam = create.nodes.iter().find(|n| n.kind == "Camera3DWidget").ok_or_else(|| format!("{}: no camera", create.file))?;
    let mut heroes = Vec::new();
    for n in create.nodes.iter().filter(|n| n.kind == "HDCharacterSelectorWidget") {
        if let Some(h) = hero(n)? {
            heroes.push(h);
        }
    }
    heroes.sort_by_key(|h| h.class);
    if heroes.len() != CLASSES.len() || heroes.windows(2).any(|w| w[0].class == w[1].class) {
        return Err(format!("{}: {} realm class selectors", create.file, heroes.len()));
    }
    Ok(CreateStage { preset: CREATE_PRESET, camera: camera(cam)?, heroes, animation: CREATE_POSE })
}

/// `menu`: `mainmenupanelhd`.
pub fn select_stage(menu: &Tree) -> Result<SelectStage, String> {
    let mut acts = Vec::new();
    for act in 1..=5u8 {
        let message = format!("CharacterSelect:SelectAct:Act{act}");
        let find = |kind: &str| {
            menu.nodes.iter().find(|n| n.kind == kind && n.str("activateOnMessage") == Some(message.as_str())).ok_or_else(|| format!("{}: act {act} has no {kind}", menu.file))
        };
        let mover = find("PlayerMoverWidget")?;
        acts.push(ActStage {
            act,
            camera: camera(find("Camera3DWidget")?)?,
            position: vec3(mover.fields.get("position"), &format!("{}.position", mover.name))?,
            yaw_degrees: num(mover.fields.get("yawDegrees"), &format!("{}.yawDegrees", mover.name))?,
        });
    }
    Ok(SelectStage { preset: ACT_PRESET, acts, animation: animation(menu)? })
}

/// `lobby`: `lobbybackgroundpanelhd`.
pub fn lobby_stage(lobby: &Tree) -> Result<LobbyStage, String> {
    let cam = lobby
        .nodes
        .iter()
        .find(|n| n.kind == "Camera3DWidget" && n.fields.get("isCaptureCamera").and_then(Value::as_bool) == Some(true))
        .ok_or_else(|| format!("{}: no capture camera", lobby.file))?;
    let capture_offset = vec3(cam.fields.get("captureOffset"), &format!("{}.captureOffset", cam.name))?;
    let mut captures = vec![];
    for n in lobby.nodes.iter().filter(|n| n.kind == "PlayerLoaderWidget" && n.fields.get("captureInView").is_some()) {
        let view = jsonc::num(n.fields.get("captureInView")).filter(|v| *v >= 0. && v.fract() == 0.).ok_or_else(|| format!("{}: captureInView", n.name))? as u32;
        let class = match n.str("playerClass") {
            Some(c) => Some(CLASSES.iter().position(|k| *k == c).ok_or_else(|| format!("{}: playerClass {c:?}", n.name))? as u8),
            None => None,
        };
        captures.push(Capture {
            view,
            class,
            position: vec3(n.fields.get("position"), &format!("{}.position", n.name))?,
            yaw_degrees: num(n.fields.get("yawDegrees"), &format!("{}.yawDegrees", n.name))?,
            animation: n.str("animation").ok_or_else(|| format!("{}: no animation", n.name))?.into(),
        });
    }
    captures.sort_by_key(|c| c.view);
    if captures.first().is_none_or(|c| c.view != 0) || captures.windows(2).any(|w| w[0].view == w[1].view) {
        return Err(format!("{}: capture views {:?}", lobby.file, captures.iter().map(|c| c.view).collect::<Vec<_>>()));
    }
    Ok(LobbyStage { biome: LOBBY_BIOME, camera: camera(cam)?, capture_offset, captures })
}

/// The act a character select shows for a character: the statstring's act byte. HYPOTHESIS: the byte counts acts
/// across difficulties (difficulty x 5 + act, BNETDocs statstring notes); realmd sends 0xFF (read as 0), which shows
/// Act I.
pub fn select_act(statstring_act: u8) -> u8 {
    statstring_act % 5 + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing::installed;

    #[test]
    fn select_act_wraps_difficulties() {
        assert_eq!(select_act(0), 1);
        assert_eq!(select_act(4), 5);
        assert_eq!(select_act(7), 3);
    }

    #[test]
    fn installed_stages() {
        let (assets, _) = installed();
        let create = Tree::load(&assets, super::super::character_create::FILE).unwrap();
        let menu = Tree::load(&assets, super::super::character_select::MENU_FILE).unwrap();
        let c = create_stage(&create).unwrap();
        assert_eq!(c.camera.position, [1070., 3.5, 133.]);
        assert_eq!((c.camera.yaw_degrees, c.camera.fov_degrees), (-134., 47.));
        assert_eq!(c.camera.vis, "data/hd/env/vis/ui_frontend_charactercreate.json");
        assert_eq!(c.animation, CREATE_POSE);
        let classes: Vec<u8> = c.heroes.iter().map(|h| h.class).collect();
        assert_eq!(classes, [0, 1, 2, 3, 4, 5, 6, 7]);
        // the Warlock (class 7 `war`, installed RotW data) holds the front-end grimoire
        assert_eq!(c.heroes[7].right_hand.as_deref(), Some("data/hd/items/armor/grimoires/fe_grimoire.json"));
        let amazon = &c.heroes[0];
        assert_eq!(amazon.right_hand.as_deref(), Some("data/hd/items/weapon/javelin/javelin.json"));
        assert_eq!(amazon.shield.as_deref(), Some("data/hd/items/armor/shield/large_shield.json"));
        assert_eq!(amazon.part_variants()[..3], [("torso", "lit"), ("legs", "lit"), ("rarm", "hvy")]);
        let necro = &c.heroes[2];
        assert!(necro.parts.iter().all(|&a| a == Armor::Heavy));
        assert_eq!(c.heroes[1].right_hand.as_deref(), Some("data/hd/items/weapon/staff/_monsters/fe_sorceress_staff.json"));
        let s = select_stage(&menu).unwrap();
        assert_eq!(s.acts.len(), 5);
        let a3 = s.act(3).unwrap();
        assert_eq!(a3.camera.position, [23., 4., -313.5]);
        assert_eq!(a3.camera.frustum_bounds, [[-200., 0., -350.], [60., 20., -250.]]);
        assert_eq!((a3.position, a3.yaw_degrees), ([9., 0.5, -313.5], 75.));
        let l = lobby_stage(&Tree::load(&assets, super::super::lobby::FILE).unwrap()).unwrap();
        assert_eq!(l.biome, LOBBY_BIOME);
        assert_eq!(l.camera.position, [65.14, 5.28, 108.8]);
        assert_eq!((l.camera.yaw_degrees, l.camera.pitch_degrees, l.camera.fov_degrees), (91., 0., 42.));
        assert_eq!(l.camera.vis, "data/hd/env/vis/ui_frontend_lobby.json");
        assert_eq!(l.camera.ibl, "data/hd/env/ibl/act3_IW_over29_CUBEMAP.ibls");
        assert_eq!(l.camera.player_bounds, l.camera.frustum_bounds);
        assert_eq!(l.capture_offset, [0., 20., 0.]);
        assert_eq!(l.captures.iter().map(|c| c.view).collect::<Vec<_>>(), (0..=8).collect::<Vec<_>>());
        let main = l.view(0).unwrap();
        assert_eq!((main.class, main.position, main.yaw_degrees, main.animation.as_str()), (None, [78., 1.1, 108.7], -105., "FrontendNeutral"));
        // the figurine loaders' default classes: Assassin, Sorceress, Amazon, Warlock, Druid, Paladin, Barbarian, Necromancer
        assert_eq!(l.captures[1..].iter().map(|c| c.class.unwrap()).collect::<Vec<_>>(), [6, 1, 0, 7, 5, 3, 4, 2]);
        // each view's loader stands in front of its moved eye
        for c in &l.captures {
            let eye = l.eye(c.view);
            assert!((eye[1] - c.position[1] - 4.18).abs() < 1e-3, "view {}", c.view);
        }
    }
}
