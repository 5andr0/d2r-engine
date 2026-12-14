//! bestiary: the Bestiary page of the pause menu (user order 2026-11-22 15:14), drawn in the options window.
//!
//! - Data: crate `d2r-bestiary` reads every value from the installed game at run time (monstats, monstats2,
//!   monlvl, levels, superuniques, monsounds, sounds, skills, desecratedzones, the enUS string tables). The tables
//!   load once, off the frame thread, the first time the page opens ([`Bestiary::open`]).
//! - Layout: `layouts/bestiarypanelhd.json` (AUTHORED, the game's layout syntax; read by [`crate::jsonc`] like the
//!   options window), parts taken from the game's own widgets of the same kind (see the layout's header).
//! - Left: search field (letters, digits, space, Backspace; Delete clears), filter drop-down, scrollable list (Up /
//!   Down move the selection). Right: name, render view ([`Bestiary::view`] tells the viewer what to draw there),
//!   animation drop-down (dividers: animations / attacks and skills), weapon drop-down, difficulty carousel, terror
//!   zone toggle + level slider (desecratedzones.json bounds), and the info text ([`d2r_bestiary::page::lines`]).
//! - Closing the page (close button, Esc) returns to the pause menu and drops the per-monster state; the render view
//!   request ends with it, so the viewer releases what only the preview holds.
use crate::assets::{Assets, SheetRef};
use crate::draw::Rect;
use crate::jsonc::{self, num, rect_of};
use crate::style;
use crate::text::{HAlign, Style, VAlign};
use crate::ui::{id, DropdownParts, Frames, ScrollParts, SelectorParts, Ui, LAYOUT_HEIGHT};
use d2r_bestiary as data;
use data::page::{Line, Pick, Tone};
use data::support::SupportLevel;
use serde_json::Value;
use std::{collections::BTreeMap, sync::{mpsc, Arc}};

#[path = "bestiary_cinematic.rs"]
mod cinematic;
/// Opt-in fullscreen layout trials (human design trial 2026-11-25).
#[path = "bestiary_trial.rs"]
pub mod trial;
#[path = "bestiary_modifiers.rs"]
mod modifiers;
#[path = "bestiary_swatches.rs"]
mod swatches;
pub use cinematic::{CINEMATIC_DOLLY_STEP_HD, CinematicCameraMode, CinematicLensSettings, CinematicZoomSettings};
pub use data::modifiers::{ModifierId, Rank};

pub const LAYOUT: &str = "bestiarypanel_hd.json";
const LAYOUT_TEXT: &str = include_str!("../layouts/bestiarypanelhd.json");

/// The sheets the Bestiary's first frame draws that nothing earlier loads (the pause menu's and the
/// cinematic chrome's own sheets are already cached when it opens). [`crate::overlay::Overlay`] prefetches them on
/// a helper thread at start ([`Assets::prefetch_sheets`]); a test keeps this list complete.
pub const PREFETCH_SHEETS: &[&str] = &[
    "frontend/hd/final/frontend_charnameentry",
    "frontend/hd/final/frontend_cog",
    "frontend/hd/final/frontend_convert",
    "frontend/hd/final/frontend_buttonmed",
    "panel/dropdowntile_left",
    "panel/dropdowntile_center",
    "panel/dropdowntile_right",
    "lobby/creategame/creategame_advancedcheckbox",
    "pausemenu/horizontalscroll",
    "pausemenu/leftarrow",
    "pausemenu/rightarrow",
    "pausemenu/horizontalindicator",
];
/// The pause menu row's message (AUTHORED, [`crate::pause`]).
pub const OPEN_MESSAGE: &str = "bestiary:Open";

pub const VK_BACK: usize = 0x08;
pub const VK_DELETE: usize = 0x2E;
pub const VK_UP: usize = 0x26;
pub const VK_DOWN: usize = 0x28;
pub const VK_PRIOR: usize = 0x21;
pub const VK_NEXT: usize = 0x22;

/// Reader over original `data/...` paths (sendable: the tables load on a worker thread).
pub type Reader = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;
/// Engine probe for the supported flag (the viewer's d2r-render answers; None = storage checks only).
pub type SharedProbe = Arc<dyn data::Probe + Send + Sync>;

/// The default source choice for each part of a compound HD actor.
pub fn default_part_variants(
    read: data::Read<'_>,
    hd_dir: &str,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let table = data::tsv::Tsv::parse(&read("data/global/excel/monstats2.txt")?);
    let row = table.find("Id", hd_dir).ok_or_else(|| format!("no monstats2 row for {hd_dir}"))?;
    let mut variants = std::collections::BTreeMap::new();
    for (part, column) in [
        ("head", "HDv"), ("torso", "TRv"), ("legs", "LGv"),
        ("rarm", "Rav"), ("larm", "Lav"), ("rhand", "RHv"),
        ("lhand", "LHv"), ("shield", "SHv"), ("special1", "S1v"),
    ] {
        let first = table.get(row, column).trim_matches('"').split(',').next().unwrap_or("").trim();
        if !first.is_empty() && first.len() <= 4 {
            variants.insert(part.to_owned(), first.to_owned());
        }
    }
    Ok(variants)
}

/// The loaded catalogue.
pub struct Catalogue {
    pub tables: data::Tables,
    pub entries: Vec<data::Entry>,
    /// Support level per entry (same index), from the probe given at load time.
    pub support: Vec<SupportLevel>,
    pub load_ms: f64,
    /// Installed game build (`.build.info` Version of the game folder: `D2R_GAME`, else the default folder).
    pub build: Option<String>,
}

enum Load {
    Idle,
    Loading(mpsc::Receiver<Result<Catalogue, String>>),
    Ready(Box<Catalogue>),
    Failed(String),
}

/// Elevation about the head anchor, relative to the neutral 12-degree camera.
pub const PREVIEW_TILT_DEG: [f32; 2] = [-5., 72.];
pub const PREVIEW_ZOOM_MIN: f32 = 0.72;
pub const PREVIEW_ZOOM_MAX: f32 = 16.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewStage {
    #[default]
    Chaos,
    Stone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CinematicAct {
    #[default]
    I,
    II,
    III,
    IV,
    V,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CinematicBackdrop {
    Stone,
    Chaos,
    Act(CinematicAct),
}

impl CinematicBackdrop {
    pub fn act(self) -> Option<CinematicAct> {
        match self {
            Self::Act(act) => Some(act),
            _ => None,
        }
    }

    pub fn local_stage(self) -> Option<PreviewStage> {
        match self {
            Self::Stone => Some(PreviewStage::Stone),
            Self::Chaos => Some(PreviewStage::Chaos),
            Self::Act(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CinematicViewport {
    pub backdrop: CinematicBackdrop,
    pub rect: Rect,
    /// Stable framing area between the side panels, even while the chrome is hidden.
    pub safe_scene: Rect,
    pub quads_from: usize,
    pub camera: Option<CinematicCameraMode>,
    pub camera_safe_x: f32,
    /// An explicit Auto Fit request can re-solve the camera without restarting the animation.
    pub fit_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedSkill {
    pub skill_id: u16,
    /// One-based monstats Skill1..Skill8 index.
    pub monstats_slot: u8,
}

/// One distinct, source-backed appearance published by the preview renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EliteAppearanceChoice {
    /// Representative sRGB colors in diagonal order.
    pub colors: [[u8; 3]; 3],
    /// Number of raw 9..=38 rolls producing this appearance.
    pub roll_weight: u8,
    pub selector: u8,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub rect: Rect,
    /// The part of `rect` inside the scrolling content column (empty when scrolled out of view): the viewer
    /// draws only there.
    pub visible: Rect,
    pub monstats_id: String,
    pub hd_dir: String,
    /// Positive non-NPC MonStats class referenced by the normal Levels monster list.
    pub level_enemy: bool,
    /// Difficulty of the selected encounter, from Normal (0) to Hell (2).
    pub difficulty: usize,
    /// Exact installed SuperUniques row for a named catalogue entry.
    pub superunique_row: Option<usize>,
    /// Rank and, for a Champion, the resolved monumod subtype selected in Monster Overview.
    pub rank: Rank,
    pub champion_subtype: Option<ModifierId>,
    /// Explicit authored selector. None leaves the encounter's source-backed default in use.
    pub elite_appearance: Option<u8>,
    /// Mode token or installed monster sequence, and its HD clip key when available.
    pub mode: String,
    pub clip: String,
    /// Installed activity identity. A raw mode may share its animation.
    pub selected_skill: Option<SelectedSkill>,
    /// Equipment to draw. During Block this is the regular weapon beside the shield. Kept for compatibility:
    /// every weapon change also carries an explicit per-slot entry in `part_overrides`.
    pub weapon: Option<(String, String)>,
    /// The user's model part choices, keyed by HD part name (`head`, `torso`, `legs`, `rarm`, `larm`, `rhand`,
    /// `lhand`, `shield`, `special1`, ...): the option code to draw, or [`PART_HIDDEN`] (`""`) for an explicit None.
    /// A missing key keeps the renderer's default. `"nil"` is an authored option (zealot1 `head_nil.model`), not None.
    /// During Block the `shield` entry is left to [`BlockPreview`].
    pub part_overrides: std::collections::BTreeMap<String, String>,
    pub block: Option<BlockPreview>,
    /// Counts selection / animation / weapon changes (the viewer restarts the loop when it changes).
    pub serial: u64,
    pub yaw: f32,
    pub tilt_deg: f32,
    pub zoom: f32,
    pub stage: PreviewStage,
    pub cinematic_scene: Option<CinematicAct>,
    pub lighting: PreviewLighting,
    /// Index of the first quad of the frame's draw list after the render view box: the viewer draws the unit
    /// over the box and these quads (open lists, tooltips, the page) again over the unit, clipped to the box.
    pub quads_from: usize,
}

/// [`View::part_overrides`] value for an explicitly hidden part (the selector's None).
pub const PART_HIDDEN: &str = "";

/// HD part names of the monstats2 weapon component slots.
fn hd_part_of_slot(slot: &str) -> Option<&'static str> {
    match slot {
        "RH" => Some("rhand"),
        "LH" => Some("lhand"),
        "SH" => Some("shield"),
        _ => None,
    }
}

fn slot_of_hd_part(part: &str) -> Option<&'static str> {
    match part {
        "rhand" => Some("RH"),
        "lhand" => Some("LH"),
        "shield" => Some("SH"),
        _ => None,
    }
}

/// Selector order of the HD part categories: hands first (the weapon workflow), then the body, then specials.
const PART_ORDER: [&str; 16] = [
    "rhand", "lhand", "shield", "head", "torso", "legs", "rarm", "larm",
    "special1", "special2", "special3", "special4", "special5", "special6", "special7", "special8",
];

fn part_title(part: &str) -> String {
    match part {
        "rhand" => "Right hand".into(),
        "lhand" => "Left hand".into(),
        "shield" => "Shield".into(),
        "head" => "Head".into(),
        "torso" => "Torso".into(),
        "legs" => "Legs".into(),
        "rarm" => "Right arm".into(),
        "larm" => "Left arm".into(),
        _ => match part.strip_prefix("special") {
            Some(n) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => format!("Special {n}"),
            _ => part.to_owned(),
        },
    }
}

/// The renderer's published parts as the selector keeps them: named categories with at least one option, options
/// de-duplicated in published order (an empty code is not an option: the selector offers None itself), sorted by
/// [`PART_ORDER`] with unknown names after it in published order.
fn normalize_model_parts(parts: &[(String, Vec<String>)]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (name, options) in parts {
        if name.is_empty() {
            continue;
        }
        let mut kept: Vec<String> = Vec::new();
        for code in options {
            if !code.is_empty() && !kept.contains(code) {
                kept.push(code.clone());
            }
        }
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, existing)) => {
                for code in kept {
                    if !existing.contains(&code) {
                        existing.push(code);
                    }
                }
            }
            None if !kept.is_empty() => out.push((name.clone(), kept)),
            None => {}
        }
    }
    out.sort_by_key(|(name, _)| PART_ORDER.iter().position(|p| *p == name.as_str()).unwrap_or(PART_ORDER.len()));
    out
}

/// One category of the model part selector.
#[derive(Clone, Debug, PartialEq)]
struct PartGroup {
    name: String,
    /// (option code, label).
    options: Vec<(String, String)>,
}

const PART_RESET_KEY: &str = "parts:reset";
const PART_DEFAULT_PREFIX: &str = "parts:default:";
const PART_CHOICE_PREFIX: &str = "parts:choice:";
const HIDE_PART_LABEL: &str = "× Hide part";

/// What a model part selector entry does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PartPick {
    /// Every part back to the renderer default (the actor stays recoverable when all parts are None).
    Reset,
    Default(String),
    /// (part, code); the code is [`PART_HIDDEN`] for None.
    Choice(String, String),
}

impl PartPick {
    fn parse(key: &str) -> Option<Self> {
        if key == PART_RESET_KEY {
            return Some(Self::Reset);
        }
        if let Some(part) = key.strip_prefix(PART_DEFAULT_PREFIX) {
            return Some(Self::Default(part.to_owned()));
        }
        // HD part names carry no ':'; the code (possibly empty) is the rest.
        let (part, code) = key.strip_prefix(PART_CHOICE_PREFIX)?.split_once(':')?;
        Some(Self::Choice(part.to_owned(), code.to_owned()))
    }

    fn key(&self) -> String {
        match self {
            Self::Reset => PART_RESET_KEY.to_owned(),
            Self::Default(part) => format!("{PART_DEFAULT_PREFIX}{part}"),
            Self::Choice(part, code) => format!("{PART_CHOICE_PREFIX}{part}:{code}"),
        }
    }
}

/// The model part selector of one frame: entries, which entries are the current choice of their category, and the
/// closed control's label.
struct PartMenu {
    picks: Vec<Pick>,
    marks: Vec<bool>,
    label: String,
}

/// Which title the weapon slot shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActorTitle {
    Hidden,
    Weapon,
    /// Block preview: the offhand shield picker.
    Shield,
    /// Renderer-published model parts: the grouped part selector.
    Parts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroShowcase {
    SorceressInferno,
}

impl HeroShowcase {
    fn label(self) -> &'static str {
        match self {
            Self::SorceressInferno => "Sorceress — Inferno",
        }
    }
}

/// Shared camera, clip and compositing data supplied to either preview renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewViewport {
    pub rect: Rect,
    pub visible: Rect,
    pub serial: u64,
    pub yaw: f32,
    pub tilt_deg: f32,
    pub zoom: f32,
    pub stage: PreviewStage,
    pub lighting: PreviewLighting,
    pub quads_from: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PreviewRequest {
    Monster(View),
    Hero { showcase: HeroShowcase, viewport: PreviewViewport },
}

impl PreviewRequest {
    pub fn viewport(&self) -> PreviewViewport {
        match self {
            Self::Monster(view) => PreviewViewport {
                rect: view.rect,
                visible: view.visible,
                serial: view.serial,
                yaw: view.yaw,
                tilt_deg: view.tilt_deg,
                zoom: view.zoom,
                stage: view.stage,
                lighting: view.lighting,
                quads_from: view.quads_from,
            },
            Self::Hero { viewport, .. } => *viewport,
        }
    }

    fn set_camera(&mut self, yaw: f32, tilt_deg: f32, zoom: f32) {
        let (y, t, z) = match self {
            Self::Monster(view) => (&mut view.yaw, &mut view.tilt_deg, &mut view.zoom),
            Self::Hero { viewport, .. } => (&mut viewport.yaw, &mut viewport.tilt_deg, &mut viewport.zoom),
        };
        (*y, *t, *z) = (yaw, tilt_deg, zoom);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewLighting {
    pub monster_brightness_pct: i32,
    pub monster_distance_hd: i32,
    pub map_brightness_pct: i32,
    pub map_reflections_pct: i32,
}

impl Default for PreviewLighting {
    fn default() -> Self {
        Self { monster_brightness_pct: 100, monster_distance_hd: 16, map_brightness_pct: 100, map_reflections_pct: 100 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BestiaryVolumes {
    pub effects_pct: u8,
    pub ambience_pct: u8,
}

impl Default for BestiaryVolumes {
    fn default() -> Self {
        Self { effects_pct: 100, ambience_pct: 35 }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockPreview {
    /// Shield-slot codes in monstats2 order. The loader validates the installed mounts.
    pub candidates: Vec<String>,
    pub preferred: Option<String>,
}

type PreviewSkillFilter = fn(&str, SelectedSkill) -> bool;

fn append_preview_skills(
    picks: &mut Vec<Pick>,
    monster: &str,
    skills: &[data::catalog::SkillSlot],
    table: &data::tsv::Tsv,
    supports: PreviewSkillFilter,
) -> Vec<SelectedSkill> {
    let id_column = if table.has("*Id") { "*Id" } else { "Id" };
    let choices = skills.iter().filter(|skill| skill.found && !skill.mode.is_empty()).filter_map(|skill| {
        let row = table.find("skill", &skill.skill)?;
        let skill_id = table.get(row, id_column).parse().ok()?;
        let selected = SelectedSkill { skill_id, monstats_slot: skill.slot };
        supports(monster, selected).then_some((skill, selected))
    });
    let mut supported = Vec::new();
    for (skill, selected) in choices {
        if supported.is_empty() {
            picks.push(Pick::divider("Skill previews"));
        }
        let label = skill.name.as_deref().unwrap_or(&skill.skill);
        picks.push(Pick::item(label.to_owned(), format!("skill:{}", selected.monstats_slot)));
        supported.push(selected);
    }
    supported
}

fn preview_skill(key: &str, supported: &[SelectedSkill]) -> Option<SelectedSkill> {
    let slot = key.strip_prefix("skill:")?.parse::<u8>().ok()?;
    supported.iter().copied().find(|skill| skill.monstats_slot == slot)
}

struct Selected {
    entry: usize,
    info: data::Info,
    anims: Vec<Pick>,
    preview_skills: Vec<SelectedSkill>,
    weapons: Vec<Pick>,
    source_weapons_known: bool,
    default_weapon: usize,
    /// The weapon pick the loaded model actually mounted for the current request, when it is another
    /// entry (a bare hand without an HD attachment leaves the weapon to the other hand's monstats2
    /// default). The picker shows it; the request (`Bestiary::weapon`) stays unchanged.
    mounted_weapon: Option<usize>,
    block_shields: Option<Vec<String>>,
    mounted_block_shield: Option<String>,
    /// The renderer's model parts for this subject in the order published by the renderer.
    model_parts: Vec<(String, Vec<String>)>,
    model_parts_received: bool,
    /// `model_parts` with labels; non-empty = the weapon slot shows the grouped part selector.
    part_groups: Vec<PartGroup>,
    /// The user's part choices for this subject ([`View::part_overrides`]); a new subject starts empty.
    part_overrides: BTreeMap<String, String>,
    /// Sounds drop-down (sounds outside animations); empty = the drop-down is hidden.
    sounds: Vec<Pick>,
    /// Tooltip per `sounds` entry (trigger, link, rule with its class).
    sound_tips: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NrEdit {
    Enabled(bool),
    Stabilization(bool),
    Profile(i32),
    Style(u32),
}

#[derive(Default)]
struct NrControls {
    enabled: bool,
    profile: i32,
    style: u32,
    available: bool,
    choices_enabled: bool,
    stabilization: bool,
    stabilization_override: Option<&'static str>,
}

impl NrControls {
    fn stabilization_disabled_reason(&self) -> Option<&'static str> {
        if !self.available {
            Some("DLSS 5.0 is unavailable on this renderer.")
        } else if !self.enabled {
            Some("Enable DLSS 5.0 in Bestiary to change this setting.")
        } else {
            self.stabilization_override
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StatsKey {
    entry: usize,
    difficulty: usize,
    terror: Option<i32>,
    players: usize,
    herald: usize,
    modifiers: modifiers::Options,
}

pub struct Bestiary {
    load: Load,
    /// Reader for the tables; None = a [`crate::assets::GameReader`] made on the worker thread.
    pub reader: Option<Reader>,
    pub probe: Option<SharedProbe>,
    pub search: String,
    search_focused: bool,
    search_focused_before_press: bool,
    search_selected_all: bool,
    search_press_routed: bool,
    search_caret_elapsed: f32,
    pub filter: usize,
    pub difficulty: usize,
    pub terror: bool,
    pub terror_level: i32,
    /// Player count choice: index 0..7 = 1..8 players.
    pub players: usize,
    /// Herald tier choice: 0 = not a herald, else the tier (shown only when the file has tiers).
    pub herald: usize,
    modifiers: modifiers::Controls,
    pub anim: usize,
    pub weapon: usize,
    preferred_block_shield: Option<String>,
    /// Last played entry of the Sounds drop-down (`usize::MAX` = none yet: the field shows "-").
    pub sound: usize,
    /// BE.sounds-search: the query above the Sounds drop-down (entry label or full subtitle).
    pub sound_search: String,
    sound_search_focused: bool,
    sound_search_focused_before_press: bool,
    sound_search_caret_elapsed: f32,
    /// The Sounds search box as drawn on the last frame (output px); None when it was not drawn or a list covered it.
    sound_search_rect: Option<Rect>,
    /// The query changed since the list was drawn: the open list returns to its top.
    sound_search_changed: bool,
    /// (catalogue entry, query) -> the shown Sounds rows (indices into `Selected::sounds`).
    sound_search_rows: Option<(usize, String, Vec<usize>)>,
    pending_audition: Option<String>,
    preview_skill_filter: Option<PreviewSkillFilter>,
    yaw: f32,
    tilt_deg: f32,
    zoom: f32,
    /// None until the renderer enables the qualified stone stage.
    preview_stage: Option<PreviewStage>,
    cinematic_available: bool,
    cinematic: Option<cinematic::State>,
    /// Fullscreen header / search layout ([`trial::Trial::from_env`]; the default is A2255 with the results header).
    pub trial: trial::Trial,
    crystal_pink: bool,
    cinematic_zoom_min: f32,
    cinematic_viewport: Option<CinematicViewport>,
    cinematic_lens: Option<(CinematicAct, u64, CinematicLensSettings)>,
    nr: NrControls,
    lighting: PreviewLighting,
    preview_volumes: BestiaryVolumes,
    preview_volume_edit: Option<BestiaryVolumes>,
    nr_edit: Option<NrEdit>,
    /// Whether the viewer has enabled Bestiary preview rendering.
    pub view_attached: bool,
    /// Whether the viewer drew the current preview on its last frame.
    pub view_drawn: bool,
    /// Loading, fallback or failure status from the viewer.
    pub view_error: Option<String>,
    /// The widest list label of the loaded catalogue at the list font, in layout px, and its text
    /// (measured once per load; the layout's list width is authored from it).
    pub widest_label: Option<(f32, String)>,
    sel: Option<Selected>,
    shown: Vec<usize>,
    shown_key: Option<(String, usize, usize)>,
    model_checks: BTreeMap<usize, data::support::Support>,
    lines: Option<(StatsKey, Vec<Line>)>,
    scroll_to_sel: bool,
    hero_showcase_opt_in: bool,
    hero_showcase_available: bool,
    hero_showcase: Option<HeroShowcase>,
    preview: Option<PreviewRequest>,
    serial: u64,
    layout_in: bool,
}

impl Default for Bestiary {
    fn default() -> Self {
        Bestiary {
            load: Load::Idle,
            reader: None,
            probe: None,
            search: String::new(),
            search_focused: false,
            search_focused_before_press: false,
            search_selected_all: false,
            search_press_routed: false,
            search_caret_elapsed: 0.,
            filter: 0,
            difficulty: 0,
            terror: false,
            terror_level: 0,
            players: 0,
            herald: 0,
            modifiers: modifiers::Controls::default(),
            anim: 0,
            weapon: 0,
            preferred_block_shield: None,
            sound: usize::MAX,
            sound_search: String::new(),
            sound_search_focused: false,
            sound_search_focused_before_press: false,
            sound_search_caret_elapsed: 0.,
            sound_search_rect: None,
            sound_search_changed: false,
            sound_search_rows: None,
            pending_audition: None,
            preview_skill_filter: None,
            yaw: 0.,
            tilt_deg: 0.,
            zoom: 1.,
            preview_stage: None,
            cinematic_available: false,
            cinematic: None,
            trial: trial::Trial::from_env(),
            crystal_pink: false,
            cinematic_zoom_min: 1.,
            cinematic_viewport: None,
            cinematic_lens: None,
            nr: NrControls::default(),
            lighting: PreviewLighting::default(),
            preview_volumes: BestiaryVolumes::default(),
            preview_volume_edit: None,
            nr_edit: None,
            view_attached: false,
            view_drawn: false,
            view_error: None,
            widest_label: None,
            sel: None,
            shown: Vec::new(),
            shown_key: None,
            model_checks: BTreeMap::new(),
            lines: None,
            scroll_to_sel: false,
            hero_showcase_opt_in: std::env::var("D2R_BESTIARY_INFERNO_BUTTON").as_deref() == Ok("1"),
            hero_showcase_available: false,
            hero_showcase: None,
            preview: None,
            serial: 0,
            layout_in: false,
        }
    }
}

/// Closing the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
}

/// Loads the catalogue (worker thread body; also used by tools and tests).
pub fn load_catalogue(read: data::Read, probe: Option<&(dyn data::Probe + Send + Sync)>) -> Result<Catalogue, String> {
    let t0 = std::time::Instant::now();
    let tables = data::Tables::load(read)?;
    let entries = tables.entries();
    let storage;
    let probe: &dyn data::Probe = match probe {
        Some(p) => p,
        None => match d2r_assets::gamefiles::active() {
            Some(g) => {
                storage = data::support::StorageProbe(move |p: &str| g.contains(p));
                &storage
            }
            None => &data::support::NoEngine,
        },
    };
    let support = entries.iter().map(|e| tables.support_of(e, probe).level).collect();
    let game = std::env::var_os("D2R_GAME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(d2r_assets::casc::DEFAULT_GAME));
    let build = std::fs::read_to_string(game.join(".build.info")).ok().and_then(|t| data::page::parse_build_info(&t));
    Ok(Catalogue { tables, entries, support, load_ms: t0.elapsed().as_secs_f64() * 1000., build })
}

impl Bestiary {
    /// Refresh the controls from the preview renderer, including changes made through hotkeys.
    pub fn set_nr_controls(&mut self, enabled: bool, profile: i32, style: u32, available: bool, choices_enabled: bool) {
        self.nr = NrControls { enabled, profile, style, available, choices_enabled, ..self.nr };
    }

    pub fn set_nr_stabilization(&mut self, enabled: bool, override_note: Option<&'static str>) {
        self.nr.stabilization = enabled;
        self.nr.stabilization_override = override_note;
    }

    pub fn take_nr_edit(&mut self) -> Option<NrEdit> {
        self.nr_edit.take()
    }

    /// Apply the saved Bestiary audio preferences without replacing a pending UI edit.
    pub fn set_preview_volumes(&mut self, volumes: BestiaryVolumes) {
        if self.preview_volume_edit.is_none() {
            self.preview_volumes = BestiaryVolumes {
                effects_pct: volumes.effects_pct.min(100),
                ambience_pct: volumes.ambience_pct.min(100),
            };
        }
    }

    pub fn take_preview_volume_edit(&mut self) -> Option<BestiaryVolumes> {
        self.preview_volume_edit.take()
    }

    /// Publish the distinct appearances of the current encounter. A reply for a previous
    /// encounter cannot replace the controls, even when both entries share the same model.
    pub fn set_elite_appearances(&mut self, view: &View, choices: &[EliteAppearanceChoice], default_selector: Option<u8>) {
        if self.is_current_appearance(view) {
            self.modifiers.set_appearances(choices, default_selector);
        }
    }

    /// Palette applied by the current draw, including fixed class and named selectors.
    pub fn set_resolved_palette(&mut self, view: &View, selector: Option<u8>) {
        if self.is_current_appearance(view) {
            self.modifiers.set_resolved_palette(selector);
        }
    }

    fn is_current_appearance(&self, view: &View) -> bool {
        view.serial == self.preview_serial() && self.view().is_some_and(|active| {
            active.monstats_id == view.monstats_id && active.superunique_row == view.superunique_row
                && active.difficulty == view.difficulty && active.rank == view.rank
                && active.champion_subtype == view.champion_subtype && active.elite_appearance == view.elite_appearance
        })
    }

    pub fn set_block_shields(&mut self, hd_dir: &str, choices: &[String], mounted: Option<&str>) {
        if let Some(selection) = self.sel.as_mut().filter(|s| s.info.hd_dir.as_deref() == Some(hd_dir)) {
            if selection.block_shields.as_deref() != Some(choices) {
                selection.block_shields = Some(choices.to_vec());
            }
            if selection.mounted_block_shield.as_deref() != mounted {
                selection.mounted_block_shield = mounted.map(str::to_owned);
            }
        }
    }

    /// The scripted preview uses the same choice as the shield dropdown.
    pub fn pick_block_shield(&mut self, code: &str) -> bool {
        let Some(s) = self.sel.as_ref().filter(|s| s.anims.get(self.anim).and_then(|p| p.key.as_deref()) == Some("BL")) else { return false };
        let eligible = s.block_shields.as_ref().map_or_else(
            || block_shield_codes(&s.info).any(|candidate| candidate == code),
            |choices| choices.iter().any(|candidate| candidate == code),
        );
        if eligible && self.preferred_block_shield.as_deref() != Some(code) {
            self.preferred_block_shield = Some(code.to_owned());
        }
        eligible
    }

    fn restart_animation(&mut self) {
        self.view_drawn = false;
        self.serial += 1;
    }

    /// Add weapon choices from attachments resolved by the off-thread model loader.
    pub fn add_source_weapons(
        &mut self,
        hd_dir: &str,
        variants: &[(String, String)],
        equipped: Option<&(String, String)>,
    ) {
        let Some(selection) = self.sel.as_ref().filter(|s| {
            !s.source_weapons_known && s.info.hd_dir.as_deref() == Some(hd_dir)
        }) else { return };
        let Some(catalogue) = self.catalogue() else { return };
        let mut extra = Vec::new();
        let mut equipped_key = None;
        for component in &selection.info.components {
            let choices = component.choices.iter().enumerate().filter(|(_, (code, _))| {
                variants.iter().any(|(slot, variant)| component.slot == slot.as_str() && code == variant)
            });
            let group: Vec<_> = choices.map(|(index, (code, _))| {
                let label = catalogue.tables.item_name(code).unwrap_or_else(|| code.clone());
                let key = format!("{}:{index}", component.slot);
                if equipped.is_some_and(|(slot, variant)| component.slot == slot.as_str() && code == variant) {
                    equipped_key = Some(key.clone());
                }
                Pick::item(label, key)
            }).collect();
            if !group.is_empty() {
                extra.push(Pick::divider("Special weapon"));
                extra.extend(group);
            }
        }
        let selection = self.sel.as_mut().unwrap();
        selection.source_weapons_known = true;
        let previously_empty = selection.weapons.is_empty();
        selection.weapons.extend(extra);
        if previously_empty && !selection.weapons.is_empty() {
            self.weapon = equipped_key.and_then(|key| selection.weapons.iter().position(|p| p.key.as_deref() == Some(&key)))
                .unwrap_or(usize::MAX);
            selection.default_weapon = self.weapon;
        }
    }

    /// The loaded model's equipment for the current request: `requested` is the loader's request key and
    /// `mounted` the monstats2 component choice (slot, code) its weapon was mounted from. A different,
    /// listed choice is shown by the weapon picker; the request, its cache key and the default-model check
    /// keep `self.weapon`. Stale loads (another serial, actor or request) and Block previews are ignored.
    pub fn set_mounted_weapon(&mut self, view: &View, requested: Option<&(String, String)>, mounted: Option<&(String, String)>) {
        if view.serial != self.serial || view.block.is_some() {
            return;
        }
        let weapon = self.weapon;
        let Some(selection) = self.sel.as_mut().filter(|s| s.info.monstats_id == view.monstats_id) else { return };
        let current = selection.weapon_choice(weapon);
        if requested.is_none() || requested != current.as_ref() {
            return;
        }
        selection.mounted_weapon = mounted.filter(|m| Some(*m) != requested)
            .and_then(|m| (0..selection.weapons.len()).find(|&i| selection.weapon_choice(i).as_ref() == Some(m)));
    }

    /// The weapon picker entry: the mounted choice when the loader drew another entry, else the request.
    fn displayed_weapon(&self) -> usize {
        self.sel.as_ref().and_then(|s| s.mounted_weapon).unwrap_or(self.weapon)
    }

    /// The renderer's model parts of the current actor: (HD part name, option codes: model or attachment codes such
    /// as `lit`, `hd1`, `nil`, `fhm`, `axe`). Shown as the grouped part selector in the weapon slot. Republishing the
    /// same options keeps every user choice; changed options keep the choices they still offer. Use
    /// [`Self::set_model_parts_for`] when a reply may belong to a previous subject.
    pub fn set_model_parts(&mut self, parts: &[(String, Vec<String>)]) {
        if self.sel.as_ref().is_none_or(|s| s.model_parts_received && s.model_parts == parts) {
            return;
        }
        let published = normalize_model_parts(parts);
        let catalogue = self.catalogue();
        let townswoman = self.sel.as_ref().is_some_and(|s| s.info.hd_dir.as_deref() == Some("act3female"));
        let groups: Vec<PartGroup> = published.iter().map(|(name, options)| PartGroup {
            name: name.clone(),
            options: options.iter().map(|code| {
                // These are the NPC's own meshes. Some appearance codes also name unrelated inventory items.
                let item = if townswoman {
                    match (name.as_str(), code.as_str()) {
                        ("rhand" | "lhand", "bsk") => Some("Basket".to_owned()),
                        ("rhand" | "lhand", "buk") => Some("Bucket".to_owned()),
                        ("head", "blk") => Some("Black hair".to_owned()),
                        ("head", "brn") => Some("Brown hair".to_owned()),
                        _ => None,
                    }
                } else {
                    catalogue.and_then(|c| c.tables.item_name(code))
                };
                let label = match item {
                    _ if code.eq_ignore_ascii_case("nil") || code.eq_ignore_ascii_case("null") => format!("{code} (game variant)"),
                    Some(item) => format!("{item} ({code})"),
                    None => code.clone(),
                };
                (code.clone(), label)
            }).collect(),
        }).collect();
        let selection = self.sel.as_mut().unwrap();
        // A choice for a category the renderer does not publish (a weapon picked before the parts arrived) stays.
        selection.part_overrides.retain(|name, code| published.iter().find(|(n, _)| n == name)
            .is_none_or(|(_, options)| code.is_empty() || options.contains(code)));
        selection.model_parts = parts.to_vec();
        selection.model_parts_received = true;
        selection.part_groups = groups;
    }

    /// [`Self::set_model_parts`] for the subject `view` was requested for; replies for another subject are ignored.
    pub fn set_model_parts_for(&mut self, view: &View, parts: &[(String, Vec<String>)]) {
        if self.sel.as_ref().is_some_and(|s| s.info.monstats_id == view.monstats_id && s.info.hd_dir.as_deref() == Some(view.hd_dir.as_str())) {
            self.set_model_parts(parts);
        }
    }

    /// The user's current part choices ([`View::part_overrides`] before the Block filter).
    pub fn part_overrides(&self) -> Option<&BTreeMap<String, String>> {
        self.sel.as_ref().map(|s| &s.part_overrides)
    }

    /// The grouped part selector for this frame (None: no published parts, the weapon picker is shown).
    fn part_menu(&self) -> Option<PartMenu> {
        let s = self.sel.as_ref().filter(|s| !s.part_groups.is_empty())?;
        let shown = self.displayed_weapon();
        let mounted = s.weapon_choice(shown);
        let mounted_label = s.weapons.get(shown).filter(|p| p.key.is_some()).map(|p| p.label.clone());
        let mut picks = vec![Pick::item("Default model".into(), PartPick::Reset.key())];
        let mut marks = vec![s.part_overrides.is_empty()];
        let mut summary = Vec::new();
        for group in &s.part_groups {
            let title = part_title(&group.name);
            let chosen = s.part_overrides.get(&group.name);
            picks.push(Pick::divider(&title));
            marks.push(false);
            // The hand category the loaded model mounted its weapon in names that weapon (actual mounted choice).
            let default = match (&mounted, &mounted_label) {
                (Some((slot, _)), Some(label)) if chosen.is_none() && hd_part_of_slot(slot) == Some(group.name.as_str()) => {
                    format!("Default: {label}")
                }
                _ => "Default".to_owned(),
            };
            picks.push(Pick::item(default, PartPick::Default(group.name.clone()).key()));
            marks.push(chosen.is_none());
            picks.push(Pick::item(HIDE_PART_LABEL.into(), PartPick::Choice(group.name.clone(), PART_HIDDEN.into()).key()));
            marks.push(chosen.is_some_and(|c| c.is_empty()));
            for (code, label) in &group.options {
                picks.push(Pick::item(label.clone(), PartPick::Choice(group.name.clone(), code.clone()).key()));
                marks.push(chosen == Some(code));
            }
            if let Some(code) = chosen {
                let value = if code.is_empty() {
                    "Hidden".to_owned()
                } else {
                    group.options.iter().find(|(c, _)| c == code).map_or_else(|| code.clone(), |(_, l)| l.clone())
                };
                summary.push(format!("{title}: {value}"));
            }
        }
        let label = match summary.len() {
            0 => "Default".into(),
            1 => summary.pop().unwrap_or_default(),
            count => format!("{count} slots changed"),
        };
        Some(PartMenu { picks, marks, label })
    }

    /// Apply a part selector entry. Other categories keep their choices. A hand choice that is also a monstats2 weapon
    /// pick moves the weapon request (`View::weapon`) with it.
    fn apply_part_pick(&mut self, pick: PartPick) {
        let Some(selection) = self.sel.as_mut() else { return };
        match pick {
            PartPick::Reset => {
                selection.part_overrides.clear();
                self.preferred_block_shield = None;
                selection.mounted_weapon = None;
                self.weapon = selection.default_weapon;
            }
            PartPick::Default(part) => {
                selection.part_overrides.remove(&part);
                if part == "shield" {
                    self.preferred_block_shield = None;
                }
                let requested_here = selection.weapon_choice(self.weapon)
                    .is_some_and(|(slot, _)| hd_part_of_slot(&slot) == Some(part.as_str()));
                if requested_here {
                    selection.mounted_weapon = None;
                    self.weapon = selection.default_weapon;
                }
            }
            PartPick::Choice(part, code) => {
                let weapon = slot_of_hd_part(&part).filter(|_| !code.is_empty()).and_then(|slot| {
                    (0..selection.weapons.len()).find(|&i| selection.weapon_choice(i).is_some_and(|(s, c)| s == slot && c == code))
                });
                selection.part_overrides.insert(part.clone(), code.clone());
                if let Some(index) = weapon {
                    selection.mounted_weapon = None;
                    self.weapon = index;
                    if part == "shield" && self.catalogue().is_some_and(|c| c.tables.armor.find("code", &code).is_some()) {
                        self.preferred_block_shield = Some(code);
                    }
                }
            }
        }
    }

    /// The page opens: start the table load once (worker thread).
    pub fn open(&mut self) {
        if !matches!(self.load, Load::Idle) {
            return;
        }
        let reader = self.reader.clone();
        let probe = self.probe.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("bestiary-load".into()).spawn(move || {
            let r = match reader {
                Some(r) => load_catalogue(&*r, probe.as_deref()),
                None => match crate::assets::GameReader::new() {
                    Ok(g) => {
                        use crate::assets::Files;
                        load_catalogue(&|p: &str| g.read(p), probe.as_deref())
                    }
                    Err(e) => Err(format!("game files: {e}")),
                },
            };
            let _ = tx.send(r);
        });
        self.load = match spawned {
            Ok(_) => Load::Loading(rx),
            Err(e) => Load::Failed(format!("load thread: {e}")),
        };
    }

    /// A host that prepares the catalogue itself (d2r-client: its `bestiary` module, started
    /// through the d2r-modules init graph at client start) hands the pending result over; [`Self::open`] then waits for
    /// it instead of starting its own load. Ignored once a load started or finished.
    pub fn adopt_pending(&mut self, rx: mpsc::Receiver<Result<Catalogue, String>>) {
        if matches!(self.load, Load::Idle) {
            self.load = Load::Loading(rx);
        }
    }

    /// Whether the catalogue is ready (tests, the client's module report).
    pub fn loaded(&self) -> bool {
        matches!(self.load, Load::Ready(_))
    }

    /// Blocks until the catalogue is loaded (tools, previews, tests).
    pub fn wait_loaded(&mut self) -> Result<(), String> {
        self.open();
        if let Load::Loading(rx) = &self.load {
            let r = rx.recv().map_err(|e| e.to_string()).and_then(|r| r);
            self.load = match r {
                Ok(c) => Load::Ready(Box::new(c)),
                Err(e) => Load::Failed(e),
            };
            self.select_opening_actor();
        }
        match &self.load {
            Load::Failed(e) => Err(e.clone()),
            _ => Ok(()),
        }
    }

    /// The page closes: drop the per-monster state and the render view request.
    pub fn close(&mut self) {
        self.cinematic = None;
        self.cinematic_viewport = None;
        self.nr_edit = None;
        self.search_focused = false;
        self.search_selected_all = false;
        self.search_press_routed = false;
        self.search_focused_before_press = false;
        if self.hero_showcase.take().is_some() {
            self.serial += 1;
        }
        self.preview = None;
        self.view_drawn = false;
        self.view_error = None;
        self.pending_audition = None;
        self.sound = usize::MAX;
        self.blur_sound_search();
        self.reset_preview_camera();
    }

    pub fn search_focused(&self) -> bool {
        self.search_focused
    }

    /// Win32 batches keys and clicks separately. Keep this batch's keys in search
    /// if it had focus at any point before the batch is drawn.
    pub fn search_owns_keys(&self) -> bool {
        self.search_focused || self.search_focused_before_press || self.sound_search_owns_keys()
    }

    /// BE.sounds-search: the Sounds search box takes this batch's keys (focused, and drawn on the last frame).
    pub fn sound_search_owns_keys(&self) -> bool {
        self.sound_search_rect.is_some() && (self.sound_search_focused || self.sound_search_focused_before_press)
    }

    pub fn sound_search_focused(&self) -> bool {
        self.sound_search_focused
    }

    fn blur_sound_search(&mut self) {
        self.sound_search_focused = false;
        self.sound_search_focused_before_press = false;
    }

    /// Clear both monster and sound search focus cleanly on Esc or 3D preview press.
    pub fn clear_search_focus(&mut self) {
        self.search_focused = false;
        self.search_selected_all = false;
        self.search_press_routed = false;
        self.search_focused_before_press = false;
        self.blur_sound_search();
    }

    /// `Esc` while the Bestiary search box is focused clears active search text and blurs focus.
    pub fn escape_focused_search(&mut self) -> bool {
        if self.search_focused || self.sound_search_focused() {
            if self.search_focused && !self.search.is_empty() {
                self.search.clear();
            }
            self.clear_search_focus();
            return true;
        }
        false
    }

    /// Focus the monster search box explicitly (used by tests and scripted UX verification).
    pub fn set_search_focused(&mut self, focused: bool) {
        self.search_focused = focused;
        if !focused {
            self.clear_search_focus();
        }
    }

    pub fn route_native_search_press(&mut self, assets: &Assets, size: [f32; 2], press: [f32; 2], double: bool) {
        let was_focused = self.search_focused;
        self.route_search_press(assets, size, press);
        self.search_selected_all = double && was_focused && self.search_focused && !self.search.is_empty();
        self.search_press_routed = true;
    }

    /// Apply a primary press in output pixels before routing the frame's keyboard input.
    pub fn route_search_press(&mut self, assets: &Assets, size: [f32; 2], press: [f32; 2]) {
        ensure_layout(assets, self);
        let scale = size[1] / LAYOUT_HEIGHT;
        let field = assets.fields(LAYOUT, "SearchInput");
        let visible = match self.cinematic {
            Some(state) if state.hidden => Rect::new(0., 0., 0., 0.),
            Some(state) => cinematic::Layout::with(size, if state.unified { self.trial } else { trial::Trial::LEGACY }, assets).search(),
            None => scaled_rect(origin(assets, size, scale), &field, scale).intersect(&Rect::new(0., 0., size[0], size[1])),
        };
        self.search_focused_before_press |= self.search_focused;
        self.search_selected_all = false;
        self.search_focused = visible.contains(press);
        self.search_caret_elapsed = 0.;
        // BE.sounds-search: the same press focuses or blurs the Sounds search box (text kept), by its last drawn rect.
        self.sound_search_focused_before_press |= self.sound_search_focused;
        self.sound_search_focused = self.sound_search_rect.is_some_and(|r| r.contains(press));
        self.sound_search_caret_elapsed = 0.;
    }

    /// Reserve an exposed scene press for dismissing Monster Stats before starting a camera drag.
    pub fn stats_background_press(&self, size: [f32; 2], point: [f32; 2]) -> bool {
        self.cinematic.is_some_and(|s| s.stats && !s.hidden && self.hero_showcase.is_none()
            && cinematic::Layout::new(size).stats_background(point, s.unified))
    }

    /// A cinematic preview is drawn under both side panels, where pointer gestures belong to UI.
    pub fn preview_pointer_rect(&self, size: [f32; 2], regular: Rect) -> Rect {
        match self.cinematic {
            Some(state) if !state.hidden => cinematic::Layout::new(size).pointer_area(state.stats, state.unified),
            Some(_) => Rect::new(0., 0., size[0], size[1]),
            None => regular,
        }
    }

    /// Only this widget may claim a fresh pointer press over the hidden preview.
    pub fn hidden_preview_button_at(&self, size: [f32; 2], point: [f32; 2]) -> bool {
        self.cinematic.is_some_and(|state| state.unified && state.hidden)
            && cinematic::Layout::new(size).fullscreen_hide().contains(point)
    }

    pub fn cinematic_gesture(&self) -> Option<(CinematicBackdrop, bool, bool)> {
        self.cinematic.map(|state| (state.backdrop, state.hidden, state.stats))
    }

    pub fn cinematic_viewport(&self) -> Option<CinematicViewport> {
        self.cinematic_viewport
    }

    /// Shifts recorded `quads_from` indices when the overlay's draw list is appended onto an
    /// existing draw list starting at `base` (e.g. connected `d2r-client` HUD quads before menu).
    pub fn offset_quads_from(&mut self, base: usize) {
        if base == 0 {
            return;
        }
        if let Some(preview) = self.preview.as_mut() {
            match preview {
                PreviewRequest::Monster(view) => view.quads_from = view.quads_from.saturating_add(base),
                PreviewRequest::Hero { viewport, .. } => viewport.quads_from = viewport.quads_from.saturating_add(base),
            }
        }
        if let Some(viewport) = self.cinematic_viewport.as_mut() {
            viewport.quads_from = viewport.quads_from.saturating_add(base);
        }
    }

    /// Shows or hides the Cinematic Bestiary Monster Stats drawer (difficulty / Terror Zone panel).
    pub fn set_cinematic_stats(&mut self, open: bool) {
        if let Some(state) = &mut self.cinematic {
            state.stats = open;
        }
    }

    pub(crate) fn escape_cinematic(&mut self) -> bool {
        let Some(state) = &mut self.cinematic else { return false };
        if state.hidden {
            state.hidden = false;
        } else if state.stats {
            state.stats = false;
        } else if state.unified {
            return false;
        } else {
            self.cinematic = None;
        }
        self.search_focused = false;
        self.search_selected_all = false;
        self.search_press_routed = false;
        self.search_focused_before_press = false;
        self.blur_sound_search();
        true
    }

    /// Move a sound selected on the open page to the preview audio channel.
    pub fn take_audition(&mut self) -> Option<String> {
        self.pending_audition.take()
    }

    pub fn catalogue(&self) -> Option<&Catalogue> {
        match &self.load {
            Load::Ready(c) => Some(c),
            _ => None,
        }
    }

    /// The monster view of the last frame, for consumers of monster metadata.
    pub fn view(&self) -> Option<&View> {
        match self.preview_request()? {
            PreviewRequest::Monster(view) => Some(view),
            PreviewRequest::Hero { .. } => None,
        }
    }

    pub fn preview_request(&self) -> Option<&PreviewRequest> {
        self.preview.as_ref()
    }

    /// Show the optional Inferno selector only with an attached renderer.
    pub fn set_hero_showcase_available(&mut self, renderer_available: bool) {
        self.hero_showcase_available = renderer_available && self.hero_showcase_opt_in;
        if !self.hero_showcase_available {
            self.choose_hero_showcase(None);
        }
    }

    fn choose_hero_showcase(&mut self, showcase: Option<HeroShowcase>) {
        if self.hero_showcase == showcase {
            return;
        }
        self.hero_showcase = showcase;
        if showcase.is_some() && let Some(state) = &mut self.cinematic {
            state.stats = false;
        }
        self.preview = None;
        self.view_error = None;
        self.pending_audition = None;
        self.reset_preview_camera();
        self.restart_animation();
    }

    /// Selection may change before the next UI draw publishes its view request.
    pub fn preview_serial(&self) -> u64 {
        self.serial
    }

    pub fn can_drag_preview(&self) -> bool {
        self.view_attached && self.view_drawn && self.preview_request().is_some_and(|preview| {
            let visible = preview.viewport().visible;
            visible.w >= 1. && visible.h >= 1.
        })
    }

    pub fn drag_preview(&mut self, delta_x: f32, delta_y: f32) -> bool {
        if !delta_x.is_finite() || !delta_y.is_finite() {
            return false;
        }
        let Some(preview) = self.preview.as_mut() else { return false };
        let viewport = preview.viewport();
        if viewport.visible.w < 1. || viewport.visible.h < 1. {
            return false;
        }
        if let Some(cinematic) = &mut self.cinematic {
            cinematic.yaw = (cinematic.yaw + delta_x / viewport.rect.w * std::f32::consts::TAU)
                .rem_euclid(std::f32::consts::TAU);
            if cinematic.backdrop.local_stage().is_some() {
                let [low, high] = PREVIEW_TILT_DEG;
                cinematic.tilt_deg = (cinematic.tilt_deg + delta_y / viewport.rect.h * 108.).clamp(low, high);
            }
            preview.set_camera(cinematic.yaw, cinematic.tilt_deg, cinematic.zoom);
            return true;
        }
        // Scrolling leaves the logical preview size and drag sensitivity intact.
        self.yaw = (self.yaw + delta_x / viewport.rect.w * std::f32::consts::TAU).rem_euclid(std::f32::consts::TAU);
        let [low, high] = PREVIEW_TILT_DEG;
        self.tilt_deg = (self.tilt_deg + delta_y / viewport.rect.h * 108.).clamp(low, high);
        preview.set_camera(self.yaw, self.tilt_deg, self.zoom);
        true
    }

    pub fn zoom_preview(&mut self, log_delta: f32) {
        let serial = self.serial;
        let Some(preview) = &mut self.preview else { return };
        if !log_delta.is_finite() || log_delta == 0. { return; }
        if let Some(cinematic) = &mut self.cinematic {
            if cinematic.capture {
                cinematic.zoom = (cinematic.zoom * log_delta.exp()).clamp(self.cinematic_zoom_min, PREVIEW_ZOOM_MAX);
            } else if cinematic.backdrop.local_stage().is_some() {
                cinematic.zoom = (cinematic.zoom * log_delta.exp()).clamp(PREVIEW_ZOOM_MIN, PREVIEW_ZOOM_MAX);
            } else if let Some((act, _, lens)) = self.cinematic_lens.filter(|&(act, selected, _)| Some(act) == cinematic.backdrop.act() && selected == serial) {
                let mode = &mut cinematic.camera[act as usize];
                let ticks = mode.distance(lens.dolly_ticks, lens.maximum_ticks);
                if cinematic.zoom <= 1. && (ticks > 0 || log_delta < 0.) {
                    let step = (log_delta.abs() * 14. / CINEMATIC_DOLLY_STEP_HD).round().max(1.) as i32;
                    let next = ticks.saturating_add(step * if log_delta > 0. { -1 } else { 1 }).clamp(0, lens.maximum_ticks);
                    if next != ticks { *mode = CinematicCameraMode::Manual(next); }
                } else {
                    cinematic.zoom = (cinematic.zoom * log_delta.exp()).clamp(1., PREVIEW_ZOOM_MAX);
                }
            }
            preview.set_camera(cinematic.yaw, cinematic.tilt_deg, cinematic.zoom);
        } else {
            self.zoom = (self.zoom * log_delta.exp()).clamp(PREVIEW_ZOOM_MIN, PREVIEW_ZOOM_MAX);
            preview.set_camera(self.yaw, self.tilt_deg, self.zoom);
        }
    }

    /// The scripted camera comparison uses the same orbit yaw as a drag.
    pub fn set_preview_yaw(&mut self, yaw: f32) {
        let yaw = if yaw.is_finite() { yaw.rem_euclid(std::f32::consts::TAU) } else { 0. };
        let (tilt, zoom) = if let Some(state) = &mut self.cinematic {
            state.yaw = yaw;
            (state.tilt_deg, state.zoom)
        } else {
            self.yaw = yaw;
            (self.tilt_deg, self.zoom)
        };
        if let Some(preview) = &mut self.preview {
            preview.set_camera(yaw, tilt, zoom);
        }
    }

    /// Enable the stage selector once the renderer supports Stone. Keeps an existing choice.
    pub fn enable_stone_preview(&mut self) {
        self.preview_stage.get_or_insert(PreviewStage::Stone);
    }

    /// The viewer enables this once it can draw the installed front-end scenes.
    pub fn enable_cinematic_preview(&mut self) {
        self.cinematic_available = true;
    }

    pub(crate) fn open_fullscreen(&mut self) {
        self.cinematic = Some(cinematic::State { backdrop: CinematicBackdrop::Stone, unified: true, ..Default::default() });
        self.cinematic_lens = None;
        self.set_cinematic_zoom_min(1.);
        self.select_opening_actor();
    }

    /// Resolve the default by its stable MonStats ID even though the monster filter excludes NPCs.
    fn select_opening_actor(&mut self) {
        if self.cinematic.is_some_and(|state| state.unified) && self.catalogue().is_some()
            && self.select_by_name("tyrael1")
        {
            self.pick_anim("NU");
        }
    }

    pub fn cinematic_zoom(&self) -> Option<f32> {
        self.cinematic.map(|state| state.zoom)
    }

    pub fn set_cinematic_zoom_min(&mut self, min: f32) {
        self.cinematic_zoom_min = if min.is_finite() && min > 0. { min.min(1.) } else { 1. };
    }

    pub fn set_cinematic_lens(&mut self, act: CinematicAct, serial: u64, lens: CinematicLensSettings) {
        self.cinematic_lens = Some((act, serial, lens));
    }

    /// Select the cinematic scene in explicit headless capture fixtures.
    pub fn set_cinematic_capture(&mut self, act: CinematicAct, hidden: bool, ordinary: Option<(CinematicCameraMode, f32)>) {
        let state = self.cinematic.get_or_insert_with(cinematic::State::default);
        let backdrop = CinematicBackdrop::Act(act);
        if state.unified || state.backdrop != backdrop {
            *state = cinematic::State { backdrop, ..Default::default() };
            self.cinematic_zoom_min = 1.;
        }
        state.hidden = hidden;
        state.capture = ordinary.is_none();
        if let Some((mode, zoom)) = ordinary {
            state.camera[act as usize] = mode;
            state.zoom = zoom.max(1.);
        }
    }

    /// Set the preview monster point-light brightness (0..=300 %) and distance (4..=48 HD)
    /// for deterministic headless lighting-isolation verification (`BE12.scene-light`).
    pub fn set_monster_lighting(&mut self, brightness_pct: i32, distance_hd: i32) {
        self.lighting.monster_brightness_pct = brightness_pct.clamp(0, 300);
        self.lighting.monster_distance_hd = distance_hd.clamp(4, 48);
    }

    /// Register the installed skill slots that the active renderer can preview. Set before selecting an entry.
    pub fn set_preview_skill_filter(&mut self, supports: PreviewSkillFilter) {
        self.preview_skill_filter = Some(supports);
    }

    /// Pick a raw mode token or an explicit skill activity key ("skill:<slot>").
    pub fn pick_anim(&mut self, token: &str) -> bool {
        let Some(s) = self.sel.as_ref() else { return false };
        match s.anims.iter().position(|p| p.key.as_deref() == Some(token)) {
            Some(i) => {
                self.set_animation(i);
                true
            }
            None => false,
        }
    }

    pub fn pick_skill(&mut self, slot: u8) -> bool {
        self.pick_anim(&format!("skill:{slot}"))
    }

    fn reset_preview_camera(&mut self) {
        self.yaw = 0.;
        self.tilt_deg = 0.;
        self.zoom = 1.;
        self.cinematic_lens = None;
        if let Some(state) = &mut self.cinematic {
            state.zoom = 1.;
            state.tilt_deg = 0.;
            // The remembered dolly mode for each scene belonged to the previous framing target.
            state.camera = Default::default();
        }
    }

    fn set_animation(&mut self, index: usize) {
        if self.anim != index {
            self.anim = index;
            self.reset_preview_camera();
            self.restart_animation();
        } else if self.sel.as_ref().is_some_and(|s| data::page::supports_suicide_detonation(&s.info)
            && s.anims.get(index).and_then(|pick| pick.key.as_deref()) == Some("DT"))
        {
            self.restart_animation();
        }
    }

    /// Select the first shown entry whose label or id equals `name` (ignoring case); previews and scripts.
    pub fn select_by_name(&mut self, name: &str) -> bool {
        self.refresh_shown();
        let Some(c) = self.catalogue() else { return false };
        let n = name.to_lowercase();
        let hit = c.entries.iter().position(|e| e.label().to_lowercase() == n || e.id.to_lowercase() == n);
        match hit {
            Some(i) => {
                self.select(i);
                self.scroll_to_sel = true;
                true
            }
            None => false,
        }
    }

    fn poll(&mut self) {
        if let Load::Loading(rx) = &self.load {
            match rx.try_recv() {
                Ok(Ok(c)) => self.load = Load::Ready(Box::new(c)),
                Ok(Err(e)) => self.load = Load::Failed(e),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.load = Load::Failed("load thread ended without a result".into()),
            }
            if let Load::Ready(c) = &self.load {
                eprintln!("906 bestiary catalogue: {} entries ({} ms){}", c.entries.len(), c.load_ms as u64, if c.tables.missing.is_empty() { String::new() } else { format!(", missing: {}", c.tables.missing.join("; ")) });
                if let Some([lo, _]) = c.tables.terror.as_ref().and_then(|t| t.slider_range()) {
                    if self.terror_level == 0 {
                        self.terror_level = lo;
                    }
                }
                self.select_opening_actor();
            }
        }
    }

    fn filter_kind(&self) -> data::catalog::FilterKind {
        data::Filter::choices().get(self.filter).map(|c| c.0.clone()).unwrap_or_default()
    }

    /// Keep evidence tied to the selected row and its ordinary model request.
    pub fn needs_default_model_check(&self, view: &View) -> bool {
        self.hero_showcase.is_none() && view.serial == self.serial && view.block.is_none()
            && view.selected_skill.is_none() && self.sel.as_ref().is_some_and(|selected| {
                selected.info.monstats_id == view.monstats_id && self.weapon == selected.default_weapon
                    && selected.part_overrides.is_empty()
                    && self.anim == data::page::pick_index(&selected.anims, "NU").unwrap_or(0)
                    && !self.model_checks.contains_key(&selected.entry)
            })
    }

    /// Publish the preview loader's result on both the entry and its list filter.
    pub fn record_default_model_check(&mut self, view: &View, result: Result<&[String], &str>) {
        if !self.needs_default_model_check(view) { return; }
        let Some(selected) = self.sel.as_mut() else { return; };
        selected.info.support.record_preview_model(&selected.info.modes, result);
        let support = selected.info.support.clone();
        if let Load::Ready(catalogue) = &mut self.load {
            catalogue.support[selected.entry] = support.level;
        }
        self.model_checks.insert(selected.entry, support);
        self.lines = None;
        self.shown_key = None;
    }

    fn refresh_shown(&mut self) {
        let key = (self.search.clone(), self.filter, self.catalogue().map_or(0, |c| c.entries.len()));
        if self.shown_key.as_ref() == Some(&key) {
            return;
        }
        let f = data::Filter { kind: self.filter_kind(), search: self.search.clone() };
        self.shown = match self.catalogue() {
            Some(c) => (0..c.entries.len()).filter(|&i| f.matches(&c.entries[i], c.support.get(i).copied())).collect(),
            None => Vec::new(),
        };
        self.shown_key = Some(key);
    }

    fn select(&mut self, i: usize) {
        if self.sel.as_ref().is_some_and(|s| s.entry == i) {
            self.choose_hero_showcase(None);
            return;
        }
        let Some(c) = self.catalogue() else { return };
        let storage;
        let probe: &dyn data::Probe = match &self.probe {
            Some(p) => p.as_ref(),
            None => match d2r_assets::gamefiles::active() {
                Some(g) => {
                    storage = data::support::StorageProbe(move |p: &str| g.contains(p));
                    &storage
                }
                None => &data::support::NoEngine,
            },
        };
        let mut info = c.tables.info(&c.entries[i], probe);
        if let Some(checked) = self.model_checks.get(&i) {
            info.support = checked.clone();
        }
        let mut anims = data::page::anim_picks(&info, &c.tables);
        let preview_skills = self.preview_skill_filter.map_or_else(Vec::new, |supports| {
            append_preview_skills(&mut anims, &info.monstats_id, &info.skills, &c.tables.skills, supports)
        });
        let weapons = data::page::weapon_picks(&info);
        let sounds = data::page::sound_picks(&info);
        let sound_tips = data::page::sound_tips(&info);
        let was_blocking = self.sel.as_ref().and_then(|s| s.anims.get(self.anim)).and_then(|p| p.key.as_deref()) == Some("BL");
        let mode = if was_blocking && block_shield_codes(&info).next().is_some() && anims.iter().any(|p| p.key.as_deref() == Some("BL")) { "BL" } else { "NU" };
        self.anim = data::page::pick_index(&anims, mode).unwrap_or(0);
        self.weapon = data::page::pick_index(&weapons, "").unwrap_or(0);
        self.sound = usize::MAX;
        self.modifiers.visual_difficulty = 0; // Each new monster starts with its Normal palette.
        self.reset_preview_camera();
        if self.hero_showcase.take().is_some() {
            self.preview = None;
        }
        self.sel = Some(Selected { entry: i, info, anims, preview_skills, weapons, source_weapons_known: false, default_weapon: self.weapon, mounted_weapon: None, block_shields: None, mounted_block_shield: None, model_parts: Vec::new(), model_parts_received: false, part_groups: Vec::new(), part_overrides: BTreeMap::new(), sounds, sound_tips });
        self.lines = None;
        self.view_drawn = false;
        self.view_error = None;
        self.serial += 1;
    }

    fn step_selection(&mut self, d: i64) {
        self.refresh_shown();
        if self.shown.is_empty() {
            return;
        }
        let cur = self.sel.as_ref().and_then(|s| self.shown.iter().position(|&x| x == s.entry));
        let next = match cur {
            Some(p) => (p as i64 + d).clamp(0, self.shown.len() as i64 - 1) as usize,
            None => 0,
        };
        let e = self.shown[next];
        self.select(e);
        self.scroll_to_sel = true;
    }

    fn type_keys(&mut self, keys: &[usize]) {
        // BE.sounds-search: a focused Sounds search box takes the typed keys; a box not drawn last frame loses focus.
        let sound_owns_keys = self.sound_search_owns_keys();
        if self.sound_search_rect.is_none() {
            self.sound_search_focused = false;
        }
        self.sound_search_focused_before_press = false;
        let sound_before = self.sound_search.clone();
        let search_owns_keys = self.search_focused || self.search_focused_before_press;
        self.search_focused_before_press = false;
        let before = self.search.len();
        for &k in keys {
            let ch = match k {
                0x41..=0x5A => Some((b'a' + (k - 0x41) as u8) as char),
                0x30..=0x39 => Some((b'0' + (k - 0x30) as u8) as char),
                0x60..=0x69 => Some((b'0' + (k - 0x60) as u8) as char),
                0x20 => Some(' '),
                0xBD | 0x6D => Some('-'),
                0xDE => Some('\''),
                _ => None,
            };
            if sound_owns_keys {
                match (ch, k) {
                    (Some(c), _) if self.sound_search.chars().count() < SOUND_SEARCH_MAX_CHARS => self.sound_search.push(c),
                    (_, VK_BACK) => {
                        self.sound_search.pop();
                    }
                    (_, VK_DELETE) => self.sound_search.clear(),
                    _ => {}
                }
                continue;
            }
            if search_owns_keys && self.search_selected_all && (ch.is_some() || k == VK_BACK || k == VK_DELETE) {
                self.search.clear();
                self.search_selected_all = false;
            }
            match (ch, k) {
                (Some(c), _) if search_owns_keys && self.search.chars().count() < 30 => self.search.push(c),
                (_, VK_BACK) if search_owns_keys => {
                    self.search.pop();
                }
                (_, VK_DELETE) if search_owns_keys => self.search.clear(),
                (_, VK_UP) => self.step_selection(-1),
                (_, VK_DOWN) => self.step_selection(1),
                (_, VK_PRIOR) => self.step_selection(-10),
                (_, VK_NEXT) => self.step_selection(10),
                _ => {}
            }
        }
        if self.search.len() != before {
            self.search_caret_elapsed = 0.;
        }
        if self.sound_search != sound_before {
            self.sound_search_caret_elapsed = 0.;
            self.sound_search_changed = true;
        }
    }
}

fn block_shield_codes(info: &data::Info) -> impl Iterator<Item = &str> {
    info.components.iter().filter(|c| c.slot == "SH").flat_map(|c| &c.choices)
        .map(|(code, _)| code.as_str()).filter(|code| !code.is_empty() && *code != "nil")
}

impl Selected {
    fn weapon_choice(&self, index: usize) -> Option<(String, String)> {
        let key = self.weapons.get(index)?.key.as_deref()?;
        let (slot, index) = key.split_once(':')?;
        let code = &self.info.components.iter().find(|c| c.slot == slot)?.choices.get(index.parse::<usize>().ok()?)?.0;
        Some((slot.to_owned(), code.clone()))
    }

    fn block_picks(&self) -> Vec<Pick> {
        let Some(available) = &self.block_shields else { return Vec::new() };
        self.info.components.iter().filter(|c| c.slot == "SH").flat_map(|c| &c.choices)
            .filter(|(code, _)| available.contains(code))
            .map(|(code, name)| Pick::item(name.as_ref().map_or_else(|| code.clone(), |n| format!("{n} ({code})")), code.clone()))
            .collect()
    }
}

// ---------------------------------------------------------------- drawing helpers

fn ensure_layout(assets: &Assets, b: &mut Bestiary) {
    if !b.layout_in {
        match jsonc::parse(LAYOUT_TEXT) {
            Ok(v) => assets.insert_layout(LAYOUT, v),
            Err(e) => assets.missing.borrow_mut().push(format!("layout {LAYOUT}: {e}")),
        }
        b.layout_in = true;
    }
}

/// Window origin (pixels): `$SettingsPanelAnchorRect` from the screen centre.
fn origin(assets: &Assets, [w, h]: [f32; 2], scale: f32) -> [f32; 2] {
    let a = rect_of(Some(&assets.var("SettingsPanelAnchorRect")));
    [w * 0.5 + a.x * scale, h * 0.5 + a.y * scale]
}

fn f(ui: &Ui, name: &str) -> Value {
    ui.assets.fields(LAYOUT, name)
}

/// A widget's rect in pixels (layout rect relative to the window origin).
fn rect(ui: &Ui, o: [f32; 2], fields: &Value) -> Rect {
    scaled_rect(o, fields, ui.scale)
}

fn scaled_rect(o: [f32; 2], fields: &Value, scale: f32) -> Rect {
    let r = rect_of(fields.get("rect"));
    Rect::new(o[0] + r.x * scale, o[1] + r.y * scale, r.w * scale, r.h * scale)
}

fn color(v: Option<&Value>, d: [f32; 4]) -> [f32; 4] {
    jsonc::color_of(v).unwrap_or(d)
}

fn st(v: &Value, key: &str) -> Style {
    style::style_of(v.get(key).unwrap_or(&Value::Null))
}

fn border(ui: &mut Ui, r: Rect, c: [f32; 4]) {
    let t = ui.px(3.).max(1.);
    ui.fill(Rect::new(r.x, r.y, r.w, t), c);
    ui.fill(Rect::new(r.x, r.bottom() - t, r.w, t), c);
    ui.fill(Rect::new(r.x, r.y, t, r.h), c);
    ui.fill(Rect::new(r.right() - t, r.y, t, r.h), c);
}

fn scroll_parts(fl: &Value) -> ScrollParts {
    let s = |k: &str, d: &str| fl.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    ScrollParts {
        background: String::new(),
        up: s("upArrowFilepath", "FrontEnd\\HD\\Final\\FrontEnd_ScrollUpBtn"),
        down: s("downArrowFilepath", "FrontEnd\\HD\\Final\\FrontEnd_ScrollDownBtn"),
        thumb: s("barFilepath", "FrontEnd\\HD\\Final\\FrontEnd_ScrollIndicator"),
        wheel_amount: num(fl.get("wheelScrollAmount")).unwrap_or(108.),
        button_amount: num(fl.get("buttonScrollAmount")).unwrap_or(54.),
        button_delay_s: num(fl.get("buttonScrollDelayMS")).unwrap_or(100.) / 1000.,
        wheel_sound: fl.get("wheelScrollSound").and_then(Value::as_str).map(str::to_string),
        button_sound: fl.get("buttonScrollSound").and_then(Value::as_str).map(str::to_string),
    }
}

struct DropLook {
    parts: DropdownParts,
    divider: [f32; 4],
}

fn drop_look(ui: &Ui, base: &Value) -> DropLook {
    let s = |k: &str, d: &str| base.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    let fr = |k: &str, d: u32| num(base.get(k)).map(|x| x as u32).unwrap_or(d);
    let gold = style::color(ui.assets, "FontColorLightGold");
    DropLook {
        parts: DropdownParts {
            left: s("left", "PANEL/DropdownTile_Left"),
            center: s("center", "PANEL/DropdownTile_Center"),
            right: s("right", "PANEL/DropdownTile_Right"),
            frames: Frames { normal: 0, pressed: fr("pressedFrame", 1), disabled: fr("disabledFrame", 2), hovered: fr("hoveredFrame", 3) },
            style: st(base, "text/style").color(color(base.get("textColor"), gold)),
            item_h: num(base.get("itemHeight")).unwrap_or(43.),
            base_color: color(base.get("textColor"), gold),
            hovered_color: color(base.get("hoveredTextColor"), style::WHITE),
        },
        divider: color(base.get("dividerColor"), style::color(ui.assets, "FontColorGoldYellow")),
    }
}

/// Drop-down whose list may hold dividers (`Pick::key` None: drawn in the divider colour, not hoverable or
/// clickable). Built on [`Ui::dropdown`]'s rules: list on the top layer below the field; a press outside closes it.
fn pick_dropdown(ui: &mut Ui, wid: &str, look: &DropLook, r: Rect, index: &mut usize, picks: &[Pick], enabled: bool) -> bool {
    let old = *index;
    pick_dropdown_at(ui, wid, look, r, index, picks, enabled);
    *index != old
}

/// What [`pick_dropdown_at`] saw this frame.
struct DropOut {
    /// Entry clicked this frame (also the current one).
    picked: Option<usize>,
    control_hovered: bool,
}

/// [`pick_dropdown`] that reports the entry clicked this frame, also when it is the current one (the Sounds
/// drop-down replays on a second pick), and hover over the closed control.
fn pick_dropdown_at(ui: &mut Ui, wid: &str, look: &DropLook, r: Rect, index: &mut usize, picks: &[Pick], enabled: bool) -> DropOut {
    pick_dropdown_impl(ui, wid, look, r, index, picks, enabled, PickMenu::Plain)
}

fn pick_dropdown_details(ui: &mut Ui, wid: &str, look: &DropLook, r: Rect, index: &mut usize, picks: &[Pick], tips: &[String]) -> DropOut {
    pick_dropdown_impl(ui, wid, look, r, index, picks, true, PickMenu::Details(tips))
}

enum PickMenu<'a> {
    Plain,
    Cog(&'a SheetRef),
    Details(&'a [String]),
    /// The Sounds list: per-entry tooltips; `label` = the closed control's text when the current entry is filtered
    /// out of `picks`; `search` = the search box above the control (BE.sounds-search): pressing it keeps the list
    /// open, and a list that opens upwards leaves it uncovered.
    Sounds { tips: &'a [String], label: Option<&'a str>, search: Option<Rect> },
    /// The grouped model part selector: the closed control shows `label`, the open list highlights every entry
    /// marked as the current choice of its category, and a long list scrolls like the Sounds list.
    Parts { label: &'a str, marks: &'a [bool] },
}

const SOUNDS_MENU: &str = "bestiary/sounds";
const SOUND_SCROLL: &str = "bestiary/sounds/scroll";
/// BE.sounds-search: the longest query.
const SOUND_SEARCH_MAX_CHARS: usize = 40;
/// BE.sounds-search: the empty box's hint (new UI text, English).
const SOUND_SEARCH_HINT: &str = "Name or subtitle";
/// page.rs `sound_list`: a looped entry is listed as an unplayable row with this suffix (an entry, not a trigger).
const SOUND_LOOP_SUFFIX: &str = " (loops: not played here)";
const EQUIPMENT_MENU: &str = "bestiary/parts";
const PARTS_SCROLL: &str = "bestiary/parts/scroll";

#[allow(clippy::too_many_arguments)]
fn pick_dropdown_impl(ui: &mut Ui, wid: &str, look: &DropLook, r: Rect, index: &mut usize, picks: &[Pick], enabled: bool, menu: PickMenu<'_>) -> DropOut {
    let sounds = matches!(menu, PickMenu::Sounds { .. });
    let (closed_label, marks) = match menu {
        PickMenu::Parts { label, marks } => (Some(label), marks),
        PickMenu::Sounds { label, .. } => (label, &[][..]),
        _ => (None, &[][..]),
    };
    let search = match menu { PickMenu::Sounds { search, .. } => search, _ => None };
    let equipment = wid == EQUIPMENT_MENU;
    let keep_open_on_pick = sounds || equipment;
    let scroll_key = if sounds { SOUND_SCROLL } else { PARTS_SCROLL };
    let tips = match menu { PickMenu::Sounds { tips: t, .. } | PickMenu::Details(t) => Some(t), _ => None };
    let cog = match menu { PickMenu::Cog(sheet) => Some(sheet), _ => None };
    let p = &look.parts;
    let mut out = DropOut { picked: None, control_hovered: false };
    let did = id(&[wid]);
    let enabled = enabled && picks.iter().any(|x| x.key.is_some());
    let open = ui.st.open_dropdown == Some(did);
    // Both scrollable popups can cover fields drawn earlier.
    let picker_open = [EQUIPMENT_MENU, SOUNDS_MENU].iter().any(|wid| ui.st.open_dropdown == Some(id(&[*wid])));
    let field_enabled = open || ui.st.open_dropdown.is_none() || (!picker_open && tips.is_none());
    let resp = ui.interact(did, r, enabled && field_enabled);
    out.control_hovered = resp.hovered && ui.st.open_dropdown.is_none();
    let frames = if cog.is_some() { trial::COG_FRAMES } else { p.frames };
    let frame = if open {
        frames.pressed
    } else if !enabled {
        frames.disabled
    } else if resp.held {
        frames.pressed
    } else if resp.hovered {
        frames.hovered
    } else {
        frames.normal
    };
    let tst = p.style.align(HAlign::Center, VAlign::Center);
    if let Some(cog) = cog {
        ui.image_in(cog, frame, r, [1.; 4]);
    } else {
        ui.growable(&p.left, &p.center, &p.right, frame, r, false);
        let label = match closed_label {
            Some(label) => label.to_owned(),
            None => picks.get(*index).filter(|x| x.key.is_some()).map_or("-".to_string(), |x| x.label.clone()),
        };
        let clipped = fit(ui, &label, &tst, r.w - ui.px(60.));
        ui.text(&clipped, &tst, r);
    }
    if resp.clicked {
        ui.st.open_dropdown = if open { None } else { Some(did) };
        if keep_open_on_pick && !open {
            let row = if *index < picks.len() { *index } else { 0 };
            ui.st.scroll.insert(id(&[scroll_key]), row as f32 * ui.px(p.item_h));
        }
    }
    if out.control_hovered && !ui.input.down && let Some(tip) = tips.and_then(|tips| tips.get(*index)).filter(|t| !t.is_empty()) {
        pick_tooltip(ui, r, tip, sounds);
    }
    if open {
        let ih = ui.px(p.item_h);
        // the open list grows to its longest label (up to 900 layout px), towards the left
        let widest = if keep_open_on_pick && ih * picks.len() as f32 > ui.h {
            ui.px(900.)
        } else {
            picks.iter().map(|x| ui.text_width(&x.label, &tst)).fold(0f32, f32::max) + ui.px(60.)
        };
        let lw = widest.clamp(r.w, ui.px(900.).max(r.w));
        let list_h = ih * picks.len() as f32;
        let mut first = 0;
        let mut visible = picks.len();
        let mut row_width = lw;
        let list_r = if keep_open_on_pick {
            let bounds = Rect::new(0., 0., ui.w, ui.h);
            let below = (bounds.bottom() - r.bottom()).max(0.);
            // an upward list starts above the Sounds search box
            let top = search.map_or(r.y, |s| s.y.min(r.y));
            let above = (top - bounds.y).max(0.);
            let upwards = list_h > below && above > below;
            let room = if upwards { above } else { below };
            visible = visible.min(((room / ih).floor() as usize).max(1));
            let h = ih * visible as f32;
            let w = lw.min(bounds.w);
            let x = (r.right() - w).clamp(0., (bounds.w - w).max(0.));
            let y = if upwards { top - h } else { r.bottom() };
            let popup = Rect::new(x, y.clamp(0., (bounds.h - h).max(0.)), w, h);
            row_width = w;
            if visible < picks.len() {
                let mut parts = scroll_parts(&f(ui, "ContentScrollBar"));
                parts.button_amount = p.item_h;
                parts.wheel_amount = p.item_h * 3.;
                let bar_w = ui.sheet_px(&parts.up)[0].max(ui.sheet_px(&parts.thumb)[0]).max(ui.px(32.)).min(w);
                row_width -= bar_w;
                let bar = Rect::new(popup.right() - bar_w, popup.y, bar_w, h);
                std::mem::swap(&mut ui.list, &mut ui.top);
                let offset = ui.scroll(scroll_key, &parts, popup, list_h, bar);
                std::mem::swap(&mut ui.list, &mut ui.top);
                first = ((offset / ih).round() as usize).min(picks.len() - visible);
            }
            popup
        } else if tips.is_some() {
            let bounds = ui.list.clip().unwrap_or(Rect::new(0., 0., ui.w, ui.h));
            let x = r.x.clamp(bounds.x, (bounds.right() - lw).max(bounds.x));
            let y = if r.bottom() + list_h <= bounds.bottom() { r.bottom() } else { r.y - list_h };
            Rect::new(x, y.clamp(bounds.y, (bounds.bottom() - list_h).max(bounds.y)), lw, list_h)
        } else {
            Rect::new(r.right() - lw, r.bottom(), lw, list_h)
        };
        let mut chosen = None;
        let mut hovered = None;
        for (slot, it) in picks[first..first + visible].iter().enumerate() {
            let i = first + slot;
            let ir = Rect::new(list_r.x, list_r.y + ih * slot as f32, row_width, ih);
            let inside = ir.contains(ui.input.cursor);
            let hov = it.key.is_some() && inside;
            let unavailable = it.key.is_none() && tips.is_some() && !sounds;
            std::mem::swap(&mut ui.list, &mut ui.top);
            let frame = if unavailable { p.frames.disabled } else if hov { p.frames.hovered } else { p.frames.normal };
            ui.growable(&p.left, &p.center, &p.right, frame, ir, false);
            let c = if unavailable {
                style::color(ui.assets, "FontColorLightGray")
            } else if it.key.is_none() {
                look.divider
            } else if hov || i == *index || marks.get(i).copied().unwrap_or(false) {
                p.hovered_color
            } else {
                p.base_color
            };
            let t = fit(ui, &it.label, &tst, ir.w - ui.px(40.));
            ui.text(&t, &tst.color(c), ir);
            std::mem::swap(&mut ui.list, &mut ui.top);
            if hov && ui.input.pressed {
                chosen = Some(i);
            }
            if inside {
                hovered = Some((i, ir));
            }
        }
        if !ui.input.down && let Some((i, r)) = hovered && let Some(tip) = tips.and_then(|tips| tips.get(i)).filter(|t| !t.is_empty()) {
            pick_tooltip(ui, r, tip, sounds);
        }
        if ui.input.pressed {
            ui.consumed = true;
            if let Some(i) = chosen {
                *index = i;
                out.picked = Some(i);
                if !keep_open_on_pick {
                    ui.st.open_dropdown = None;
                }
            } else if !r.contains(ui.input.cursor) && !list_r.contains(ui.input.cursor)
                && !search.is_some_and(|s| s.contains(ui.input.cursor))
            {
                ui.st.open_dropdown = None;
                ui.blocked |= keep_open_on_pick;
            }
        }
        if list_r.contains(ui.input.cursor) {
            ui.blocked = true;
        }
    }
    out
}

fn pick_tooltip(ui: &mut Ui, anchor: Rect, text: &str, full_text: bool) {
    draw_tooltip(ui, anchor, text, &f(ui, "InfoText"), 1000., full_text);
}

/// BE.sounds-search: lower case, `_` and white space runs as one space, typographic apostrophes as `'` (the
/// characters a query can be typed with).
fn sound_search_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        let c = match c {
            '_' => ' ',
            '\u{2018}' | '\u{2019}' => '\'',
            c => c,
        };
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// BE.sounds-search: the whole subtitle in a Sounds tooltip (npc_speech `pick_tip`:
/// `{trigger}\n\n"{caption}"\n(text: ...)`); None for an entry without a subtitle.
fn sound_subtitle(tip: &str) -> Option<&str> {
    let start = tip.find("\n\n\"")? + 3;
    let end = tip.rfind("\"\n(text:")?;
    (end >= start).then(|| &tip[start..end])
}

/// BE.sounds-search: the Sounds rows shown for `query` (indices into `picks`): every entry whose label or full
/// subtitle contains the query, each after its trigger divider. An empty query shows every row.
fn sound_search_rows(picks: &[Pick], tips: &[String], query: &str) -> Vec<usize> {
    let q = sound_search_text(query);
    if q.is_empty() {
        return (0..picks.len()).collect();
    }
    let mut rows = Vec::new();
    let mut trigger = None;
    for (i, p) in picks.iter().enumerate() {
        if p.key.is_none() && !p.label.ends_with(SOUND_LOOP_SUFFIX) {
            trigger = Some(i);
            continue;
        }
        let subtitle = tips.get(i).and_then(|t| sound_subtitle(t));
        if sound_search_text(&p.label).contains(&q) || subtitle.is_some_and(|s| sound_search_text(s).contains(&q)) {
            rows.extend(trigger.take());
            rows.push(i);
        }
    }
    rows
}

/// BE.sounds-search: the search box in the Sounds title row: the installed search field frame, the typed query (or
/// the hint), a focus border and a blinking caret like the monster search (caret timing HYPOTHESIS there too).
fn draw_sound_search(ui: &mut Ui, r: Rect, title: Style, query: &str, focused: bool, caret: &mut f32) {
    let inf = f(ui, "SearchInput");
    if let Some(s) = inf.get("filename").and_then(Value::as_str).and_then(|n| ui.sheet(n)) {
        ui.image_in(&s, 0, r, [1.; 4]);
    }
    if focused {
        border(ui, r, color(inf.get("focusBorderColor"), [0.84, 0.73, 0.48, 1.]));
    }
    let inset = ui.px(10.);
    let tir = Rect::new(r.x + inset, r.y, (r.w - 2. * inset).max(0.), r.h);
    let ist = title.color(st(&inf, "style").color);
    let width = ui.text_width(query, &ist);
    let caret_width = ui.px(3.).max(1.);
    let caret_x = (tir.x + width + ui.px(3.)).min(tir.right() - caret_width);
    ui.push_clip(tir);
    if query.is_empty() {
        let hs = ist.color(color(inf.get("hintColor"), style::color(ui.assets, "FontColorLightGray")));
        ui.text(&fit_with(ui, SOUND_SEARCH_HINT, &hs, tir.w, ".."), &hs, tir);
    } else {
        let overflow = (tir.x + width + ui.px(3.) - caret_x).max(0.);
        ui.text(query, &ist, Rect::new(tir.x - overflow, tir.y, tir.w, tir.h));
    }
    if focused {
        if *caret < 0.5 {
            let ch = tir.h * 0.6;
            ui.fill(Rect::new(caret_x, tir.y + (tir.h - ch) * 0.5, caret_width, ch), ist.color);
        }
        *caret = (*caret + ui.input.dt).rem_euclid(1.);
    }
    ui.pop_clip();
}

/// Top-layer tooltip kept within the output, even for targets near a screen edge.
fn tooltip(ui: &mut Ui, anchor: Rect, text: &str, field: &Value, max_width: f32) {
    draw_tooltip(ui, anchor, text, field, max_width, false);
}

fn draw_tooltip(ui: &mut Ui, anchor: Rect, text: &str, field: &Value, max_width: f32, full_text: bool) {
    let pad = ui.px(22.);
    let gap = ui.px(12.);
    let mut style = st(field, "style").align(HAlign::Left, VAlign::Center);
    let mut lh = ui.px(40.);
    let natural = text.lines().map(|l| ui.text_width(l, &style)).fold(0., f32::max) + 2. * pad;
    let mut w = natural.min(ui.px(max_width)).min(ui.w - 2. * gap);
    let capacity = ((ui.h - 2. * (gap + pad)) / lh).floor() as usize;
    let mut lines: Vec<String> = text.lines().flat_map(|l| wrap(ui, l, &style, w - 2. * pad)).collect();
    if full_text && lines.len() > capacity {
        w = (ui.w - 2. * gap).max(1.);
        lines = text.lines().flat_map(|l| wrap(ui, l, &style, w - 2. * pad)).collect();
        while lh * lines.len() as f32 > (ui.h - 2. * (gap + pad)).max(1.) && lh > 1. {
            style.size *= 0.9;
            lh *= 0.9;
            lines = text.lines().flat_map(|l| wrap(ui, l, &style, w - 2. * pad)).collect();
        }
    } else if lines.len() > capacity {
        lines.truncate(capacity.saturating_sub(1));
        lines.push("...".into());
    }
    let h = lh * lines.len() as f32 + 2. * pad;
    let right = anchor.right() + gap;
    let left = anchor.x - gap - w;
    let centered = (ui.input.cursor[1] - h * 0.5).clamp(gap, (ui.h - h - gap).max(gap));
    let (x, y) = if right + w <= ui.w - gap {
        (right, centered)
    } else if left >= gap {
        (left, centered)
    } else {
        let below = anchor.bottom() + gap;
        let above = anchor.y - gap - h;
        let y = if below + h <= ui.h - gap { below } else if above >= gap { above } else { centered };
        (anchor.x.clamp(gap, (ui.w - w - gap).max(gap)), y)
    };
    let r = Rect::new(x, y, w, h);
    let bg = color(field.get("tooltipColor"), [0.024, 0.020, 0.015, 0.98]);
    let edge = color(field.get("tooltipBorderColor"), [0.84, 0.73, 0.48, 1.]);
    std::mem::swap(&mut ui.list, &mut ui.top);
    ui.fill(r, bg);
    border(ui, r, edge);
    for (i, l) in lines.iter().enumerate() {
        ui.text(l, &style, Rect::new(r.x + pad, r.y + pad + lh * i as f32, w - 2. * pad, lh));
    }
    std::mem::swap(&mut ui.list, &mut ui.top);
}

/// The text cut to `w` pixels with "..." (one line).
fn fit(ui: &Ui, text: &str, s: &Style, w: f32) -> String {
    fit_with(ui, text, s, w, "...")
}

/// The text cut to `w` pixels with the cut mark `mark` (one line).
fn fit_with(ui: &Ui, text: &str, s: &Style, w: f32, mark: &str) -> String {
    if ui.text_width(text, s) <= w {
        return text.to_string();
    }
    let mut out: String = text.to_string();
    while !out.is_empty() && ui.text_width(&format!("{out}{mark}"), s) > w {
        out.pop();
    }
    format!("{}{mark}", out.trim_end())
}

/// Greedy word wrap into lines no wider than `w`.
fn wrap(ui: &Ui, text: &str, s: &Style, w: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(line) = lines.last_mut().filter(|line| ui.text_width(&format!("{line} {word}"), s) <= w) {
            line.push(' ');
            line.push_str(word);
            continue;
        }
        if ui.text_width(word, s) <= w {
            lines.push(word.to_owned());
            continue;
        }
        let mut fragment = String::new();
        for ch in word.chars() {
            fragment.push(ch);
            if ui.text_width(&fragment, s) > w && fragment.len() > ch.len_utf8() {
                fragment.pop();
                lines.push(std::mem::take(&mut fragment));
                fragment.push(ch);
            }
        }
        lines.push(fragment);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn tone_color(info_f: &Value, ui: &Ui, t: Tone) -> [f32; 4] {
    let c = |k: &str, d: &str| color(info_f.get(k), style::color(ui.assets, d));
    match t {
        Tone::Normal => color(info_f.get("style").and_then(|s| s.get("fontColor")), style::WHITE),
        Tone::Dim => c("dimColor", "FontColorLightGray"),
        Tone::Good => c("goodColor", "FontColorGreen"),
        Tone::Bad => c("badColor", "FontColorRed"),
        Tone::Unknown => c("unknownColor", "FontColorOrange"),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SliderLabels {
    Inline,
    AboveAndBelow,
}

impl SliderLabels {
    fn bands(self, row: Rect) -> (Rect, Rect, Rect) {
        let band = |start, height| Rect::new(row.x, row.y + row.h * start, row.w, row.h * height);
        match self {
            Self::Inline => (band(0., 0.5), band(0.5, 0.5), band(0., 0.5)),
            Self::AboveAndBelow => (band(0., 0.30), band(0.30, 0.40), band(0.70, 0.30)),
        }
    }
}

fn rail_text_style(ui: &Ui, label: &str, mut style: Style, width: f32) -> Style {
    let available = (width - ui.px(4.)).max(0.);
    if ui.text_width(label, &style) > available {
        if let Some(small) = num(Some(&ui.assets.var("SmallFontSize"))) {
            style.size = style.size.min(small);
        }
        style.size *= (available / ui.text_width(label, &style).max(1.)).min(1.);
    }
    style
}

const CHECKBOX_SCALE: f32 = 0.85;
const CHECKBOX_HEIGHT: f32 = 66. * CHECKBOX_SCALE;

fn draw_nr_controls(ui: &mut Ui, b: &mut Bestiary, parts: &crate::ui::SliderParts, area: &impl Fn(&str) -> Rect, labels: SliderLabels) {
    const PROFILES: [&str; 8] = ["Default", "A", "B", "C", "D", "E", "F", "G"];
    const STYLES: [&str; 3] = ["A", "B", "C"];
    let toggle = f(ui, "NrToggle");
    let sheet = toggle["filename"].as_str().unwrap_or_default();
    let title = f(ui, "NrTitle");
    let title_rect = area("NrTitle");
    let toggle_rect = area("NrToggle");
    let label = title["text"].as_str().unwrap_or_default();
    let mut style = rail_text_style(ui, label, st(&title, "style"), title_rect.w);
    if !b.nr.available { style.color = style::color(ui.assets, "FontColorLightGray"); }
    ui.text(label, &style, title_rect);
    let mut on = b.nr.enabled;
    let toggled = ui.scaled_checkbox("bestiary/nr", sheet, toggle_rect, &mut on, b.nr.available, None, CHECKBOX_SCALE);
    let label_clicked = ui.interact(id(&["bestiary/nr-label"]), title_rect, b.nr.available).clicked;
    if toggled || label_clicked {
        b.nr_edit = Some(NrEdit::Enabled(!b.nr.enabled));
    }

    let stabilization = f(ui, "NrStabilizationTitle");
    let label = stabilization["text"].as_str().unwrap_or_default();
    let title_rect = area("NrStabilizationTitle");
    let toggle_rect = area("NrStabilizationToggle");
    let disabled_reason = b.nr.stabilization_disabled_reason();
    let enabled = disabled_reason.is_none();
    let mut style = st(&stabilization, "style");
    if !enabled {
        style.color = style::color(ui.assets, "FontColorLightGray");
    }
    ui.text(label, &rail_text_style(ui, label, style, title_rect.w), title_rect);
    let mut on = b.nr.stabilization;
    let toggled = ui.scaled_checkbox("bestiary/nr-stabilization", sheet, toggle_rect, &mut on, enabled, None, CHECKBOX_SCALE);
    let label_clicked = ui.interact(id(&["bestiary/nr-stabilization-label"]), title_rect, enabled).clicked;
    if toggled || label_clicked {
        b.nr_edit = Some(NrEdit::Stabilization(!b.nr.stabilization));
    }
    let anchor = Rect::new(toggle_rect.x, toggle_rect.y, title_rect.right() - toggle_rect.x, toggle_rect.h);
    if !ui.blocked && !ui.input.down && ui.st.open_dropdown.is_none()
        && anchor.contains(ui.input.cursor) && ui.list.clip().is_none_or(|r| r.contains(ui.input.cursor))
    {
        let tip = disabled_reason.map_or_else(
            || "Stabilizes supported preview animations. Shared with Video Options.\nShortcut Shift+N".to_owned(),
            |reason| format!("{reason}\nSaved Video preference is {}.", if b.nr.stabilization { "On" } else { "Off" }),
        );
        tooltip(ui, anchor, &tip, &f(ui, "InfoText"), 760.);
    }

    let selectable = b.nr.available && b.nr.choices_enabled;
    let mut set_choice = |name, current: i32, choices: &[&str]| {
        let range = [0, choices.len() as i32 - 1];
        let mut value = current.clamp(range[0], range[1]);
        let changed = sidebar_slider(ui, parts, area(name), name, &mut value, range, selectable, labels, choices[0], |v| choices[v as usize].to_owned());
        (selectable && changed).then_some(value)
    };
    if let Some(value) = set_choice("NrProfileSlider", b.nr.profile, &PROFILES) {
        b.nr_edit = Some(NrEdit::Profile(value));
    }
    if let Some(value) = set_choice("NrStyleSlider", b.nr.style as i32, &STYLES) {
        b.nr_edit = Some(NrEdit::Style(value as u32));
    }
}

/// The settings slider's arrow offsets and background are authored for its full-size slot.
/// Scale the whole assembly, including its hitboxes, into the narrower Bestiary column.
fn sidebar_slider_track(ui: &Ui, parts: &crate::ui::SliderParts, body: Rect) -> (f32, Rect) {
    let slot = rect_of(Some(&ui.assets.var("OptionsSliderRect")));
    let slot_w = slot.w.max(1.);
    let slot_h = slot.h.max(1.);
    let mut left = 0f32;
    let mut right = slot_w;
    let mut top = 0f32;
    let mut bottom = slot_h;
    for (sheet, offset) in [
        (&parts.background, [slot_w * 0.5 + parts.background_off[0], slot_h * 0.5 + parts.background_off[1]]),
        (&parts.left, parts.left_off),
        (&parts.right, parts.right_off),
    ] {
        if let Some(s) = ui.sheet(sheet) {
            left = left.min(offset[0]);
            right = right.max(offset[0] + s.frame_w as f32);
            top = top.min(offset[1]);
            bottom = bottom.max(offset[1] + s.h as f32);
        }
    }
    let scale = (body.w / (right - left)).min(body.h / (bottom - top));
    let x = body.center()[0] - (left + right) * 0.5 * scale;
    let y = body.center()[1] - (top + bottom) * 0.5 * scale;
    (scale, Rect::new(x, y, slot_w * scale, slot_h * scale))
}

fn sidebar_slider(
    ui: &mut Ui, parts: &crate::ui::SliderParts, row: Rect, name: &str, value: &mut i32,
    range: [i32; 2], enabled: bool, labels: SliderLabels, max_label: &str, display: impl Fn(i32) -> String,
) -> bool {
    let field = f(ui, name);
    let (title, body, readout) = labels.bands(row);
    let (scale, track) = sidebar_slider_track(ui, parts, body);
    let previous_scale = std::mem::replace(&mut ui.scale, scale);
    let changed = if parts.height_scale == 1. {
        ui.slider(name, parts, track, value, range, 1, enabled)
    } else if let Some(bg) = ui.sheet(&parts.background) {
        let c = track.center();
        let w = ui.px(bg.frame_w as f32);
        let h = ui.px(bg.h as f32) * parts.height_scale;
        let row = Rect::new(c[0] + ui.px(parts.background_off[0]),
            c[1] + ui.px(parts.background_off[1]) * parts.height_scale, w, h);
        ui.slider_in_row(name, parts, row, value, range, enabled, false)
    } else {
        false
    };
    ui.scale = previous_scale;

    let label = field["text"].as_str().unwrap_or_default();
    let mut text = st(&field, "style");
    match labels {
        SliderLabels::Inline => {
            let widest = ui.text_width(label, &text) + ui.text_width(max_label, &text);
            text.size *= ((row.w - ui.px(12.)) / widest.max(1.)).clamp(0., 1.);
        }
        SliderLabels::AboveAndBelow => {
            text = rail_text_style(ui, label, text, row.w);
            if !enabled { text.color = style::color(ui.assets, "FontColorLightGray"); }
        }
    }
    ui.text(label, &text.align(HAlign::Left, VAlign::Center), title);
    ui.text(&display(*value), &text.align(HAlign::Right, VAlign::Center), readout);
    changed
}

fn draw_light_controls(ui: &mut Ui, light: &mut PreviewLighting, parts: &crate::ui::SliderParts, area: &impl Fn(&str) -> Rect, map: Option<bool>, labels: SliderLabels) {
    for (index, (name, value, range, unit)) in [
        ("MonsterLightBrightness", &mut light.monster_brightness_pct, [0, 300], "%"),
        ("MonsterLightDistance", &mut light.monster_distance_hd, [4, 48], " HD"),
        ("MapLightBrightness", &mut light.map_brightness_pct, [0, 200], "%"),
        ("MapLightReflections", &mut light.map_reflections_pct, [0, 200], "%"),
    ].into_iter().enumerate() {
        let enabled = if index < 2 { true } else if let Some(enabled) = map { enabled } else { break };
        let mut displayed = *value;
        let first_quad = ui.list.quads.len();
        if sidebar_slider(ui, parts, area(name), name, &mut displayed, range, enabled, labels, &format!("{}{unit}", range[1]), |v| format!("{v}{unit}")) && enabled {
            *value = displayed;
        }
        if !enabled {
            for quad in &mut ui.list.quads[first_quad..] {
                quad.tint[3] *= 0.55;
            }
        }
    }
}

fn draw_hero_selector(ui: &mut Ui, b: &mut Bestiary, row: Rect) {
    if !b.hero_showcase_available {
        return;
    }
    let showcase = HeroShowcase::SorceressInferno;
    let field = f(ui, "HeroShowcase");
    let resp = ui.interact(id(&["bestiary/hero"]), row, ui.st.open_dropdown.is_none());
    if resp.clicked {
        b.choose_hero_showcase((b.hero_showcase != Some(showcase)).then_some(showcase));
    }
    if let Some(sheet) = field.get("filename").and_then(Value::as_str).and_then(|n| ui.sheet(n)) {
        let tint = if resp.hovered { [1.25, 1.2, 1.1, 1.] } else { [1.; 4] };
        ui.image_in(&sheet, 0, row, tint);
    }
    if b.hero_showcase == Some(showcase) {
        border(ui, row, [0.84, 0.73, 0.48, 1.]);
    }
    let label = showcase.label();
    let mut text = st(&field, "style").align(HAlign::Center, VAlign::Center);
    text.size *= ((row.w - ui.px(16.)) / ui.text_width(label, &text).max(1.)).clamp(0., 1.);
    ui.text(label, &text, row);
}

// ---------------------------------------------------------------- the page

/// Draws the page; `keys` = the key presses of this frame (virtual-key codes).
pub fn draw(ui: &mut Ui, b: &mut Bestiary, keys: &[usize]) -> Action {
    ensure_layout(ui.assets, b);
    let native_press = std::mem::take(&mut b.search_press_routed);
    if ui.input.pressed && !native_press && !modifiers::dropdown_open(ui) {
        b.route_search_press(ui.assets, [ui.w, ui.h], ui.input.cursor);
    }
    b.open();
    b.poll();
    b.type_keys(keys);
    // BE.sounds-search: the Sounds section sets the box again when it draws it uncovered.
    b.sound_search_rect = None;
    b.refresh_shown();
    if b.cinematic.is_some() {
        return cinematic::draw(ui, b, keys);
    }
    b.cinematic_viewport = None;
    let mut action = Action::None;
    let (w, h) = (ui.w, ui.h);
    let bg = color(f(ui, "Background").get("color"), [0., 0., 0., 0.7]);
    ui.fill(Rect::new(0., 0., w, h), bg);
    let o = origin(ui.assets, [w, h], ui.scale);
    let wf = f(ui, "Window");
    if let Some(n) = wf.get("filename").and_then(Value::as_str).map(str::to_string) {
        ui.image(&n, 0, o, [1.; 4]);
    }
    let tf = f(ui, "Title");
    let title = ui.assets.text(tf.get("text").and_then(Value::as_str).unwrap_or("Bestiary"));
    let tr = rect(ui, o, &tf);
    ui.text(&title, &st(&tf, "style"), tr);
    let cf = f(ui, "CloseButton");
    let cr = rect(ui, o, &cf);
    let cn = cf.get("filename").and_then(Value::as_str).unwrap_or("PANEL\\closebtn_4x").to_string();
    let snd = cf.get("sound").and_then(Value::as_str).map(str::to_string);
    let frames = Frames { hovered: num(cf.get("hoveredFrame")).map(|x| x as u32).unwrap_or(3), ..Default::default() };
    if ui.button("bestiary/close", &cn, frames, [cr.x, cr.y], "", &Style::new(crate::assets::Face::Exocet, 1., style::WHITE), true, false, snd.as_deref()).clicked {
        action = Action::Close;
    }
    let hero = rect(ui, o, &f(ui, "HeroShowcase"));
    draw_hero_selector(ui, b, hero);
    cinematic::enter_button(ui, b, o);

    // ---- the page is laid out first: the stat inputs sit beside its stats block, and the whole content column
    // (name, render view, drop-downs, page) scrolls as one; the sidebar stays
    let (range, tiers, selection) = refresh_stats_lines(ui, b);
    let info_f = f(ui, "InfoText");
    let cv = rect(ui, o, &f(ui, "ContentView"));
    let infr = rect(ui, o, &info_f);
    let sir = rect(ui, o, &f(ui, "StatsInputs"));
    let modifier_height = b.modifiers.height(ui);
    let page = match (b.hero_showcase, &b.lines) {
        (None, Some((_, l))) => layout_page(ui, &info_f, infr.w, sir.h + modifier_height, l),
        _ => PageLayout::default(),
    };
    let content_h = if b.hero_showcase.is_some() { cv.h } else { infr.y - cv.y + page.height + ui.px(40.) };
    let cbar_f = f(ui, "ContentScrollBar");
    let cbar = rect(ui, o, &cbar_f);
    let csp = scroll_parts(&cbar_f);
    let sid = id(&["bestiary/content"]);
    // a new selection starts at the top
    let mark = id(&["bestiary/content-sel"]);
    let content_selection = if b.hero_showcase.is_some() { -1. } else { selection as f32 };
    if ui.st.scroll.get(&mark).copied() != Some(content_selection) {
        ui.st.scroll.insert(mark, content_selection);
        ui.st.scroll.insert(sid, 0.);
    }
    // an open drop-down list keeps the wheel (the content would move under it)
    let was_blocked = ui.blocked;
    ui.blocked |= ui.st.open_dropdown.is_some();
    let coff = ui.scroll("bestiary/content", &csp, cv, content_h, cbar);
    ui.blocked = was_blocked;
    let sh = |r: Rect| Rect::new(r.x, r.y - coff, r.w, r.h);
    let stats_top = infr.y + page.stats_y.unwrap_or(0.) - coff;
    let at_stats = |r: Rect| Rect::new(r.x, r.y - o[1] + stats_top, r.w, r.h);

    // ---- drop-downs first: an open list takes the cursor before the widgets beneath it
    let assets = ui.assets;
    let scale = ui.scale;
    let regular = |name: &str| scaled_rect(o, &assets.fields(LAYOUT, name), scale);
    let scrolled = |name: &str| sh(regular(name));
    let look = drop_look(ui, &f(ui, "FilterDropdown"));
    draw_filter(ui, b, &look, regular("FilterDropdown"));
    ui.push_clip(cv);
    let actor_title = draw_actor_controls(ui, b, &look, &scrolled, None);
    if let Some(stage) = b.preview_stage {
        let field = f(ui, "StageTitle");
        let title = st(&field, "style");
        let label = field.get("text").and_then(Value::as_str).unwrap_or("");
        ui.text(label, &title, sh(rect(ui, o, &field)));
        let rect = sh(rect(ui, o, &f(ui, "StageDropdown")));
        let picks = [Pick::item("Stone".into(), "stone".into()), Pick::item("Chaos Sanctuary".into(), "chaos".into())];
        let mut choice = usize::from(stage == PreviewStage::Chaos);
        if pick_dropdown(ui, "bestiary/stage", &look, rect, &mut choice, &picks, true) {
            let stage = if choice == 0 { PreviewStage::Stone } else { PreviewStage::Chaos };
            b.preview_stage = Some(stage);
        }
    }
    let mut slider_parts = crate::options::slider_parts(ui);
    slider_parts.value_style.color[3] = 0.; // sidebar sliders show their readout beside the label
    draw_nr_controls(ui, b, &slider_parts, &scrolled, SliderLabels::Inline);
    draw_light_controls(ui, &mut b.lighting, &slider_parts, &scrolled, Some(true), SliderLabels::Inline);
    ui.pop_clip();

    draw_catalogue(ui, b, &regular);

    // ---- content column (scrolls as one, clipped to the content view)
    ui.push_clip(cv);
    let nf = f(ui, "NameText");
    let nr = sh(rect(ui, o, &nf));
    let subf = f(ui, "SubText");
    let subr = sh(rect(ui, o, &subf));
    let view_f = f(ui, "RenderView");
    let vr = sh(rect(ui, o, &view_f));
    ui.fill(vr, color(view_f.get("color"), [0., 0., 0., 0.85]));
    border(ui, vr, color(view_f.get("borderColor"), [0.84, 0.73, 0.48, 1.]));
    let quads_from = ui.list.quads.len();
    if b.hero_showcase.is_none() {
        draw_actor_titles(ui, actor_title, &scrolled, None);
        let blocked = ui.blocked;
        ui.blocked |= ui.st.open_dropdown.is_some();
        draw_stat_controls(ui, b, range, tiers, &|name| at_stats(regular(name)));
        ui.blocked = blocked;
        b.modifiers.draw(ui, Rect::new(infr.x, stats_top + sir.h, infr.w, modifier_height));
    }
    let (sel_name, sub, view_req) = current_preview(ui, b, vr, vr.intersect(&cv), quads_from, None);
    ui.text(&sel_name, &st(&nf, "style"), nr);
    let subst = st(&subf, "style");
    let sub = fit(ui, &sub, &subst, subr.w);
    ui.text(&sub, &subst, subr);
    draw_preview_status(ui, b, &view_req, vr);
    b.preview = view_req;
    paint_page(ui, &info_f, infr.x, infr.y - coff, cv, &page);
    ui.pop_clip();
    action
}

fn refresh_modifier_controls(ui: &mut Ui, b: &mut Bestiary) {
    if let (Load::Ready(c), Some(s)) = (&b.load, &b.sel)
        && b.modifiers.refresh(&c.tables, &s.info, s.entry, b.difficulty)
        && modifiers::dropdown_open(ui)
    {
        ui.st.open_dropdown = None;
    }
}

fn refresh_stats_lines(ui: &mut Ui, b: &mut Bestiary) -> (Option<[i32; 2]>, usize, usize) {
    refresh_modifier_controls(ui, b);
    let range = b.catalogue().and_then(|c| c.tables.terror.as_ref()).and_then(|t| t.slider_range());
    let tiers = b.catalogue().and_then(|c| c.tables.terror.as_ref()).and_then(|t| t.herald_set(b.difficulty)).map_or(0, |h| h.tiers.len());
    let herald = if tiers > 0 { b.herald.min(tiers) } else { 0 };
    let terror = (b.terror && range.is_some()).then_some(b.terror_level);
    let key = StatsKey {
        entry: b.sel.as_ref().map_or(usize::MAX, |s| s.entry), difficulty: b.difficulty, terror,
        players: b.players, herald, modifiers: b.modifiers.options,
    };
    if b.lines.as_ref().map(|(k, _)| *k) != Some(key) {
        let lines = match (b.catalogue(), &b.sel) {
            (Some(c), Some(s)) => {
                let inp = data::page::Inputs {
                    difficulty: key.difficulty, terror, players: key.players as i32 + 1, herald,
                    rank: Some(key.modifiers.rank), modifiers: key.modifiers.slots.into_iter().flatten().collect(),
                    l_columns: true, build: c.build.clone(),
                };
                data::page::lines(&c.tables, &s.info, &inp)
            }
            _ => vec![Line::Text("Pick a monster in the list. Click Search to enter a name. Use the drop-down to filter by act, bosses, super uniques or support.".into(), Tone::Dim)],
        };
        b.lines = Some((key, lines));
    }
    (range, tiers, key.entry)
}

/// Trial: the installed cog button opens the same filter chooser, right-aligned under the cog.
fn draw_filter_cog(ui: &mut Ui, b: &mut Bestiary, look: &DropLook, cog_r: Rect) {
    let filter_picks: Vec<Pick> = data::Filter::choices().iter().enumerate().map(|(i, (_, l))| Pick::item(l.to_string(), i.to_string())).collect();
    let Some(cog) = ui.sheet(trial::COG) else { return draw_filter(ui, b, look, cog_r) };
    let mut fi = b.filter;
    let out = pick_dropdown_impl(ui, "bestiary/filter", look, cog_r, &mut fi, &filter_picks, true, PickMenu::Cog(&cog));
    if out.control_hovered && !ui.input.down && let Some(pick) = filter_picks.get(b.filter) {
        tooltip(ui, cog_r, &pick.label, &f(ui, "InfoText"), 600.);
    }
    if fi != b.filter {
        b.filter = fi;
        b.refresh_shown();
        b.scroll_to_sel = true;
    }
}

fn draw_filter(ui: &mut Ui, b: &mut Bestiary, look: &DropLook, filter_r: Rect) {
    let filter_picks: Vec<Pick> = data::Filter::choices().iter().enumerate().map(|(i, (_, l))| Pick::item(l.to_string(), i.to_string())).collect();
    let mut fi = b.filter;
    if pick_dropdown(ui, "bestiary/filter", look, filter_r, &mut fi, &filter_picks, true) {
        b.filter = fi;
        b.refresh_shown();
        b.scroll_to_sel = true;
    }
}

// Installed inventory art is keyed by encounter ID because several distinct
// encounters share the same localized name and actor.
type EncounterIcon = (&'static str, u32);

const SUPER_UNIQUE_FLAG: EncounterIcon = ("FrontEnd/HD/Final/FrontEnd_HardcoreIconLarge", 0);
const CLONE_FLAG: EncounterIcon = (SUPER_UNIQUE_FLAG.0, 2);
const INVULNERABLE_BAAL: EncounterIcon = ("FrontEnd/HD/Final/FrontEnd_ExpansionIconSmall", 0);
const TOWN_NPC: EncounterIcon = (crate::town_portal_badge::NAME, 0);
const BOSS_FLAG: EncounterIcon = ("FrontEnd/HD/Final/FrontEnd_HardcoreIconSmall", 0);
const PERFECT_SKULL: EncounterIcon = ("Items/Misc/Gem/Perfect_Skull", 0);
const TROPHY: EncounterIcon = ("Items/Misc/Body_Part/Flag", 0);
const ANNIHILUS: EncounterIcon = ("Items/Misc/Quest/Mephisto_Soul_Stone", 0);
const DIABLO_HORN: EncounterIcon = ("Items/Misc/Body_Part/Fang", 0);
const BAAL_EYE: EncounterIcon = ("Items/Misc/Body_Part/Eye", 0);
const MEPHISTO_BRAIN: EncounterIcon = ("Items/Misc/Body_Part/Brain", 0);

fn encounter_icons(entry: &data::Entry) -> &'static [EncounterIcon] {
    if entry.kind == data::EntryKind::SuperUnique { return &[SUPER_UNIQUE_FLAG]; }
    match entry.id.as_str() {
        "baalthrone" | "baalcrabstairs" => &[INVULNERABLE_BAAL],
        "baalclone" => &[CLONE_FLAG],
        "diabloclone" => &[ANNIHILUS, BOSS_FLAG],
        "ubermephisto" | "uberdiablo" | "uberbaal" => &[TROPHY, BOSS_FLAG],
        "uberandariel" => &[DIABLO_HORN, BOSS_FLAG],
        "uberduriel" => &[BAAL_EYE, BOSS_FLAG],
        "uberizual" => &[MEPHISTO_BRAIN, BOSS_FLAG],
        _ if entry.human_invulnerable_npc => &[TOWN_NPC],
        _ if entry.prime_evil => &[PERFECT_SKULL, BOSS_FLAG],
        _ if entry.boss => &[BOSS_FLAG],
        _ => &[],
    }
}

fn draw_catalogue(ui: &mut Ui, b: &mut Bestiary, area: &impl Fn(&str) -> Rect) {
    // ---- search
    let name_entry = b.cinematic.is_some_and(|state| state.unified) && b.trial.search == trial::Search::Results;
    if !name_entry {
        let sf = f(ui, "SearchTitle");
        let sr = area("SearchTitle");
        ui.text(&ui.assets.text(sf.get("text").and_then(Value::as_str).unwrap_or("Search")), &st(&sf, "style"), sr);
    }
    let inf = f(ui, "SearchInput");
    let ir = area("SearchInput");
    let tir = if name_entry {
        // the installed character-name entry is the search input; hint, text and caret in its source text box
        if let Some(s) = ui.sheet(trial::NAME_ENTRY) {
            ui.image_in(&s, 0, ir, [1.; 4]);
        }
        trial::name_text(ir)
    } else {
        if let Some(s) = inf.get("filename").and_then(Value::as_str).and_then(|n| ui.sheet(n)) {
            ui.image_in(&s, 0, ir, [1.; 4]);
        }
        if b.search_focused() {
            border(ui, ir, color(inf.get("focusBorderColor"), [0.84, 0.73, 0.48, 1.]));
        }
        let inset = ui.px(num(inf.get("textInset")).unwrap_or(14.));
        Rect::new(ir.x + inset, ir.y, ir.w - 2. * inset, ir.h)
    };
    let mut ist = st(&inf, "style");
    if name_entry {
        ist = ist.size(trial::SEARCH_TEXT_EM / crate::text::PX_PER_POINT).align(HAlign::Left, VAlign::Center);
    }
    let width = ui.text_width(&b.search, &ist);
    let caret_width = ui.px(3.).max(1.);
    let caret_x = (tir.x + width + ui.px(3.)).min(tir.right() - caret_width);
    ui.push_clip(tir);
    if b.search.is_empty() {
        let hint = inf.get("hintText").and_then(Value::as_str).unwrap_or("");
        let hs = ist.color(color(inf.get("hintColor"), style::color(ui.assets, "FontColorLightGray")));
        ui.text(&fit_with(ui, hint, &hs, tir.w, ".."), &hs, tir);
    } else {
        let overflow = (tir.x + width + ui.px(3.) - caret_x).max(0.);
        if b.search_focused() && b.search_selected_all {
            let height = tir.h.min(ir.h * 0.55);
            let mut highlight = color(inf.get("focusBorderColor"), [0.84, 0.73, 0.48, 1.]);
            highlight[3] *= 0.45;
            ui.fill(Rect::new(tir.x - overflow, tir.y + (tir.h - height) * 0.5, width, height), highlight);
        }
        ui.text(&b.search, &ist, Rect::new(tir.x - overflow, tir.y, tir.w, tir.h));
    }
    // caret (HYPOTHESIS: a blinking bar after the text, 0.5 s on / off)
    if b.search_focused() {
        if !b.search_selected_all && b.search_caret_elapsed < 0.5 {
            let ch = tir.h.min(ir.h * 0.55);
            ui.fill(Rect::new(caret_x, tir.y + (tir.h - ch) * 0.5, caret_width, ch), ist.color);
        }
        b.search_caret_elapsed = (b.search_caret_elapsed + ui.input.dt).rem_euclid(1.);
    }
    ui.pop_clip();

    // ---- count line
    let cnf = f(ui, "CountText");
    let cnr = area("CountText");
    let count = match &b.load {
        Load::Idle | Load::Loading(_) => "Loading the monster tables...".to_string(),
        Load::Failed(e) => format!("Tables not loaded: {e}"),
        Load::Ready(c) => format!("{} of {} shown", b.shown.len(), c.entries.len()),
    };
    let mut cnst = st(&cnf, "style");
    if name_entry {
        cnst = cnst.size(trial::COUNT_TEXT_EM / crate::text::PX_PER_POINT).align(HAlign::Left, VAlign::Center);
    }
    let count = fit(ui, &count, &cnst, cnr.w);
    ui.text(&count, &cnst, cnr);

    // ---- list
    let lf = f(ui, "MonsterList");
    let mut lr = area("MonsterList");
    let row_h = ui.px(num(lf.get("rowHeight")).unwrap_or(54.));
    let visible_rows = ((lr.h / row_h).floor() as usize).min(b.shown.len());
    let sid = id(&["bestiary/list"]);
    if visible_rows == 0 {
        ui.st.scroll.remove(&sid);
        return;
    }
    lr.h = visible_rows as f32 * row_h;
    let bar_f = f(ui, "MonsterListScrollBar");
    let mut bar = area("MonsterListScrollBar");
    bar.h = (lr.bottom() - bar.y).max(0.);
    let sp = scroll_parts(&bar_f);
    let content_h = row_h * b.shown.len() as f32;
    if std::mem::take(&mut b.scroll_to_sel) {
        let pos = b.sel.as_ref().and_then(|s| b.shown.iter().position(|&x| x == s.entry));
        let cur = *ui.st.scroll.get(&sid).unwrap_or(&0.);
        let target = match pos {
            Some(p) => {
                let y = row_h * p as f32;
                if y < cur {
                    y
                } else if y + row_h > cur + lr.h {
                    y + row_h - lr.h
                } else {
                    cur
                }
            }
            None => 0.,
        };
        ui.st.scroll.insert(sid, target.clamp(0., (content_h - lr.h).max(0.)));
    }
    let first = if visible_rows < b.shown.len() {
        let off = ui.scroll("bestiary/list", &sp, lr, content_h, bar);
        ((off / row_h).round() as usize).min(b.shown.len() - visible_rows)
    } else {
        ui.st.scroll.remove(&sid);
        0
    };
    let row_sheet = lf.get("rowFilename").and_then(Value::as_str).and_then(|n| ui.sheet(n));
    let sel_c = color(lf.get("selectorBorderColor"), [0.84, 0.73, 0.48, 1.]);
    let lst = st(&lf, "style");
    let tinset = ui.px(num(lf.get("textInset")).unwrap_or(8.));
    let flag_h = ui.px(num(lf.get("bossFlagHeight")).unwrap_or(36.)).min(row_h);
    let flag_gap = ui.px(4.);
    if b.widest_label.is_none() {
        let widest = b.catalogue().map(|c| {
            let mut best = (0f32, String::new());
            for e in &c.entries {
                let l = e.label();
                let w = ui.text_width(&l, &lst) / ui.px(1.);
                if w > best.0 {
                    best = (w, l);
                }
            }
            best
        });
        b.widest_label = widest;
    }
    let mut clicked = None;
    ui.push_clip(lr);
    if let Some(c) = b.catalogue() {
        for (row, &ei) in b.shown[first..first + visible_rows].iter().enumerate() {
            let y = lr.y + row_h * row as f32;
            let rr = Rect::new(lr.x, y, lr.w, row_h);
            let resp = ui.interact(id(&["bestiary/row", &ei.to_string()]), rr, true);
            if let Some(s) = &row_sheet {
                ui.image_in(s, 0, rr, if resp.hovered { [1.25, 1.2, 1.1, 1.] } else { [1.; 4] });
            }
            let e = &c.entries[ei];
            let mut right = rr.right() - tinset;
            for &(name, frame_index) in encounter_icons(e).iter().rev() {
                let Some(icon) = ui.sheet(name) else { continue };
                let width = flag_h * icon.frame_w as f32 / icon.h as f32;
                right -= width;
                let dst = Rect::new(right, rr.y + (rr.h - flag_h) * 0.5, width, flag_h);
                ui.image_in(&icon, frame_index, dst, [1.; 4]);
                right -= flag_gap;
            }
            let x = rr.x + tinset;
            let tr = Rect::new(x, rr.y, (right - x).max(0.), rr.h);
            let label = fit_with(ui, &e.label(), &lst, tr.w, "..");
            ui.text(&label, &lst, tr);
            if b.hero_showcase.is_none() && b.sel.as_ref().is_some_and(|s| s.entry == ei) {
                border(ui, rr, sel_c);
            }
            if resp.clicked {
                clicked = Some(ei);
            }
        }
    }
    ui.pop_clip();
    if let Some(ei) = clicked {
        b.select(ei);
    }
}

/// Limit a title style to `cap` output pixels per em (None: unchanged).
fn cap_style(ui: &Ui, mut style: Style, cap: Option<f32>) -> Style {
    let em = crate::text::em_px(style.size, ui.scale);
    if let Some(cap) = cap.filter(|&cap| em > cap && em > 0.) {
        let k = (cap / em).max(0.);
        style.size *= k;
        style.kerning *= k;
    }
    style
}

fn draw_actor_controls(ui: &mut Ui, b: &mut Bestiary, look: &DropLook, area: &impl Fn(&str) -> Rect, title_cap: Option<f32>) -> ActorTitle {
    if b.hero_showcase.is_none() {
        let anim_r = area("AnimDropdown");
        let weapon_r = area("WeaponDropdown");
        let mut ai = b.anim;
        let anims = b.sel.as_ref().map_or_else(Vec::new, |s| s.anims.clone());
        // the fields are stacked and a list opens downwards over the fields below it: the top one first
        if let Some(index) = pick_dropdown_at(ui, "bestiary/anim", look, anim_r, &mut ai, &anims, b.sel.is_some()).picked {
            b.set_animation(index);
        }
        let blocking = b.sel.as_ref().is_some_and(|s| {
            anims.get(b.anim).and_then(|p| p.key.as_deref()) == Some("BL") && block_shield_codes(&s.info).next().is_some()
        });
        let parts = b.part_menu();
        let empty_inventory = b.sel.as_ref().is_some_and(|s| s.model_parts_received && s.part_groups.is_empty());
        let title = if empty_inventory {
            ActorTitle::Hidden
        } else if blocking && parts.is_none() {
            let choices = b.sel.as_ref().map_or_else(Vec::new, Selected::block_picks);
            let selected = b.preferred_block_shield.as_deref().filter(|code| choices.iter().any(|p| p.key.as_deref() == Some(*code)))
                .or_else(|| b.sel.as_ref()?.mounted_block_shield.as_deref());
            let mut wi = choices.iter().position(|p| p.key.as_deref() == selected).unwrap_or(usize::MAX);
            if pick_dropdown(ui, EQUIPMENT_MENU, look, weapon_r, &mut wi, &choices, !choices.is_empty())
                && let Some(code) = choices.get(wi).and_then(|p| p.key.as_deref())
            {
                b.pick_block_shield(code);
            }
            ActorTitle::Shield
        } else if let Some(menu) = parts {
            let mut index = usize::MAX;
            let kind = PickMenu::Parts { label: &menu.label, marks: &menu.marks };
            let out = pick_dropdown_impl(ui, EQUIPMENT_MENU, look, weapon_r, &mut index, &menu.picks, true, kind);
            if let Some(pick) = out.picked.and_then(|i| menu.picks.get(i)?.key.as_deref()).and_then(PartPick::parse) {
                b.apply_part_pick(pick);
            }
            ActorTitle::Parts
        } else if b.sel.as_ref().is_none_or(|s| !s.weapons.iter().any(|pick| pick.key.is_some())) {
            ActorTitle::Hidden
        } else {
            let mut wi = b.displayed_weapon();
            let weapons = b.sel.as_ref().map_or(&[][..], |s| s.weapons.as_slice());
            if pick_dropdown(ui, EQUIPMENT_MENU, look, weapon_r, &mut wi, weapons, b.sel.is_some()) {
                b.weapon = wi;
                if let Some(selection) = b.sel.as_mut() {
                    selection.mounted_weapon = None;
                }
                if let Some((slot, code)) = b.sel.as_ref().and_then(|s| s.weapon_choice(wi)) {
                    // The renderer reads part_overrides: the weapon change carries its slot explicitly.
                    if let Some(part) = hd_part_of_slot(&slot)
                        && let Some(selection) = b.sel.as_mut()
                    {
                        selection.part_overrides.insert(part.to_owned(), code.clone());
                    }
                    if slot == "SH" && b.catalogue().is_some_and(|c| c.tables.armor.find("code", &code).is_some()) {
                        b.preferred_block_shield = Some(code);
                    }
                }
            }
            ActorTitle::Weapon
        };
        if matches!(title, ActorTitle::Hidden) && ui.st.open_dropdown == Some(id(&[EQUIPMENT_MENU])) {
            ui.st.open_dropdown = None;
        }
        // Sounds: only when the monster has special sounds; a second pick replays the audition.
        if let Some(selected) = b.sel.as_ref().filter(|s| !s.sounds.is_empty()) {
            let sf = f(ui, "SoundsTitle");
            let str_ = area("SoundsTitle");
            let mut sounds_style = cap_style(ui, st(&sf, "style"), title_cap);
            sounds_style.h = HAlign::Left;
            let heading = ui.assets.text(sf.get("text").and_then(Value::as_str).unwrap_or("Sounds"));
            ui.text(&heading, &sounds_style, str_);
            let sound_r = area("SoundsDropdown");
            // BE.sounds-search: the search box fills the title row after the title, directly above the drop-down.
            // It filters by the entry label and the full subtitle; picks keep their original indices.
            let gap = ui.px(12.);
            let heading_w = ui.text_width(&heading, &sounds_style);
            let search_r = Rect::new(str_.x + heading_w + gap, str_.y, (str_.w - heading_w - gap).max(0.), str_.h);
            let search = (search_r.w >= ui.px(60.)).then_some(search_r);
            // focusable where it is visible in the scrolled page and no other open list may cover it
            let visible = ui.list.clip().map_or(search_r, |c| c.intersect(&search_r));
            let covered = ui.st.open_dropdown.is_some_and(|open| open != id(&[SOUNDS_MENU]));
            b.sound_search_rect = search.filter(|_| !covered && visible.w > 0. && visible.h > 0.).map(|_| visible);
            if let Some(r) = search {
                let focused = b.sound_search_focused && b.sound_search_rect.is_some();
                draw_sound_search(ui, r, sounds_style, &b.sound_search, focused, &mut b.sound_search_caret_elapsed);
            }
            if std::mem::take(&mut b.sound_search_changed) {
                ui.st.scroll.insert(id(&[SOUND_SCROLL]), 0.);
            }
            let filtered = !sound_search_text(&b.sound_search).is_empty();
            let rows: Vec<usize> = if filtered {
                let fresh = b.sound_search_rows.as_ref().is_some_and(|(e, q, _)| *e == selected.entry && *q == b.sound_search);
                if !fresh {
                    let rows = sound_search_rows(&selected.sounds, &selected.sound_tips, &b.sound_search);
                    b.sound_search_rows = Some((selected.entry, b.sound_search.clone(), rows));
                }
                b.sound_search_rows.as_ref().map_or_else(Vec::new, |(_, _, rows)| rows.clone())
            } else {
                Vec::new()
            };
            let (shown_picks, shown_tips): (Vec<Pick>, Vec<String>);
            let (picks, tips): (&[Pick], &[String]) = if filtered {
                let mut p: Vec<Pick> = rows.iter().map(|&i| selected.sounds[i].clone()).collect();
                let mut t: Vec<String> = rows.iter().map(|&i| selected.sound_tips.get(i).cloned().unwrap_or_default()).collect();
                if p.is_empty() {
                    p.push(Pick::divider("No matching sounds"));
                    t.push(String::new());
                }
                shown_picks = p;
                shown_tips = t;
                (&shown_picks, &shown_tips)
            } else {
                (&selected.sounds, &selected.sound_tips)
            };
            let mut si = if filtered { rows.iter().position(|&i| i == b.sound).unwrap_or(usize::MAX) } else { b.sound };
            let label = (filtered && si == usize::MAX)
                .then(|| selected.sounds.get(b.sound).filter(|p| p.key.is_some()).map(|p| p.label.as_str()))
                .flatten();
            let menu = PickMenu::Sounds { tips, label, search };
            let d = pick_dropdown_impl(ui, SOUNDS_MENU, look, sound_r, &mut si, picks, true, menu);
            if let Some(i) = d.picked.and_then(|i| if filtered { rows.get(i).copied() } else { Some(i) }) {
                b.sound = i;
                b.pending_audition = selected.sounds[i].key.clone();
            }
        } else if ui.st.open_dropdown == Some(id(&[SOUNDS_MENU])) {
            ui.st.open_dropdown = None;
        }
        title
    } else {
        ActorTitle::Weapon
    }
}

fn draw_actor_titles(ui: &mut Ui, title: ActorTitle, area: &impl Fn(&str) -> Rect, cap: Option<f32>) {
    for name in ["AnimTitle", "WeaponTitle"] {
        let tf = f(ui, name);
        let r = area(name);
        let t = match (name, title) {
            ("WeaponTitle", ActorTitle::Hidden) => continue,
            ("WeaponTitle", _) => "Equipment".into(),
            _ => ui.assets.text(tf.get("text").and_then(Value::as_str).unwrap_or("")),
        };
        let style = cap_style(ui, st(&tf, "style"), cap);
        ui.text(&t, &style, r);
    }
}

const PLAYER_COUNTS: [&str; 8] = [
    "1 player", "2 players", "3 players", "4 players", "5 players", "6 players", "7 players", "8 players",
];

fn difficulty_labels(ui: &Ui) -> Vec<String> {
    ["@strCreateGameNormalText", "@strCreateGameNightmareText", "@strCreateGameHellText"]
        .into_iter().map(|key| ui.assets.text(key)).collect()
}

fn stat_selectors(ui: &Ui, field: &Value) -> SelectorParts {
    let arrow = |k: &str, d: &str| ui.assets.var(k).get("filename").and_then(Value::as_str).unwrap_or(d).to_string();
    SelectorParts {
        left: arrow("SettingsSliderLeftButtonFields", "PauseMenu\\LeftArrow"),
        right: arrow("SettingsSliderRightButtonFields", "PauseMenu\\RightArrow"),
        style: st(field, "style"),
        enabled_color: color(field.get("enabledColor"), style::color(ui.assets, "FontColorLightGold")),
        disabled_color: style::color(ui.assets, "FontColorGray"),
    }
}

fn difficulty_players_rects(ui: &Ui, row: Rect, selector: &SelectorParts, labels: &[String]) -> (Rect, Rect, Rect) {
    let text_width = |label: &str| ui.text_width(label, &selector.style);
    let difficulty_w = labels.iter().map(|label| text_width(label)).fold(0., f32::max).ceil();
    let arrows_w = ui.sheet_px(&selector.left)[0] + ui.sheet_px(&selector.right)[0];
    let difficulty = Rect::new(row.x, row.y, difficulty_w + arrows_w + ui.px(16.), row.h);
    let player_w = PLAYER_COUNTS.into_iter().map(text_width).fold(0., f32::max).ceil();
    let players = Rect::new(difficulty.right() + ui.px(40.), row.y, player_w, row.h);
    let track_x = players.right() + ui.px(18.);
    let track = Rect::new(track_x, row.y, (row.right() - track_x).clamp(0., ui.px(512.)), row.h);
    (difficulty, players, track)
}

fn draw_stat_controls(ui: &mut Ui, b: &mut Bestiary, range: Option<[i32; 2]>, tiers: usize, area: &impl Fn(&str) -> Rect) {
    let field = f(ui, "DifficultyPlayers");
    let sparts = stat_selectors(ui, &field);
    let mut labels = difficulty_labels(ui);
    if b.cinematic.is_some_and(|state| state.unified) {
        for label in &mut labels {
            label.push_str(" Difficulty");
        }
    }
    let (difficulty, player_label, player_track) = difficulty_players_rects(ui, area("DifficultyPlayers"), &sparts, &labels);
    ui.selector("bestiary/difficulty", &sparts, difficulty, &mut b.difficulty, &labels, false, true);
    let slider = crate::options::slider_parts(ui);
    let mut players = b.players.min(PLAYER_COUNTS.len() - 1) as i32 + 1;
    if ui.slider_in_row("bestiary/players", &slider, player_track, &mut players, [1, PLAYER_COUNTS.len() as i32], true, true) {
        b.players = players as usize - 1;
    }
    let label_style = sparts.style.color(sparts.enabled_color).align(HAlign::Left, VAlign::Center);
    ui.text(PLAYER_COUNTS[players as usize - 1], &label_style, player_label);
    // terror zone toggle + slider (bounds of desecratedzones.json; disabled when the file is not read)
    let tgf = f(ui, "TerrorToggle");
    let tgr = area("TerrorToggle");
    let tg_sheet = tgf.get("filename").and_then(Value::as_str).unwrap_or("Lobby\\CreateGame\\CreateGame_AdvancedCheckbox").to_string();
    let mut on = b.terror;
    if ui.checkbox("bestiary/terror", &tg_sheet, tgr, &mut on, range.is_some(), None) {
        b.terror = on;
    }
    let slr = area("TerrorSlider");
    let mut lvl = b.terror_level;
    let [lo, hi] = range.unwrap_or([1, 99]);
    if ui.slider_in_row("bestiary/terror_level", &slider, slr, &mut lvl, [lo, hi], range.is_some() && b.terror, true) {
        b.terror_level = lvl;
    }
    let title = f(ui, "TerrorTitle");
    let title_r = area("TerrorTitle");
    let label = ui.assets.text(title.get("text").and_then(Value::as_str).unwrap_or("Terror Zone level"));
    let text = if range.is_some() { format!("{label}: {}", b.terror_level) } else { format!("{label}: unavailable") };
    let ts = st(&title, "style");
    ui.text(&fit_with(ui, &text, &ts, title_r.w, ".."), &ts, title_r);
    if !ui.blocked && !ui.input.down && ui.st.open_dropdown.is_none()
        && ui.list.clip().is_none_or(|clip| clip.contains(ui.input.cursor))
        && let Some(anchor) = [tgr, title_r, slr].into_iter().find(|r| r.contains(ui.input.cursor))
        && let (Some(catalogue), Some(selected)) = (b.catalogue(), &b.sel)
    {
        let tip = data::page::terror_tip(&catalogue.tables, &selected.info, b.difficulty, b.terror_level, b.terror);
        tooltip(ui, anchor, &tip, &f(ui, "InfoText"), 1200.);
    }
    // The Herald selector appears only when the selected difficulty has tiers.
    if tiers > 0 {
        let hr = area("HeraldSelector");
        let hlabels: Vec<String> = (0..=tiers).map(|i| if i == 0 { "No herald".to_string() } else { format!("Herald tier {i}") }).collect();
        let mut hi = b.herald.min(tiers);
        if ui.selector("bestiary/herald", &sparts, hr, &mut hi, &hlabels, false, b.terror && range.is_some()) {
            b.herald = hi;
        }
    }
}

fn current_preview(ui: &mut Ui, b: &mut Bestiary, vr: Rect, visible: Rect, quads_from: usize, cinematic_scene: Option<CinematicAct>) -> (String, String, Option<PreviewRequest>) {
    // The catalogue and difficulty can change after page layout, and the Cinematic overview can be closed.
    refresh_modifier_controls(ui, b);
    let stage = b.cinematic.and_then(|state| state.backdrop.local_stage()).or(b.preview_stage).unwrap_or_default();
    if let Some(showcase) = b.hero_showcase {
        let viewport = PreviewViewport {
            rect: vr,
            visible,
            serial: b.serial,
            yaw: b.yaw,
            tilt_deg: b.tilt_deg,
            zoom: b.zoom,
            stage,
            lighting: b.lighting,
            quads_from,
        };
        (
            showcase.label().to_owned(),
            String::new(),
            Some(PreviewRequest::Hero { showcase, viewport }),
        )
    } else {
        match (b.catalogue(), &b.sel) {
            (Some(c), Some(s)) => {
                let e = &c.entries[s.entry];
                let acts: Vec<String> = e.acts.iter().map(|a| a.to_string()).collect();
                let kind = if e.kind == data::EntryKind::SuperUnique { "super unique" } else { "monster" };
                let sub = format!(
                    "{kind}{} \u{b7} {}",
                    if acts.is_empty() { String::new() } else { format!(" \u{b7} act {}", acts.join(", ")) },
                    s.info.support.level.label()
                );
                let key = s.anims.get(b.anim).and_then(|p| p.key.as_deref()).unwrap_or("NU");
                let selected_skill = preview_skill(key, &s.preview_skills);
                let mode = selected_skill
                    .and_then(|activity| s.info.skills.iter().find(|skill| skill.slot == activity.monstats_slot))
                    .map_or(key, |skill| &skill.mode);
                let clip = s.info.modes.iter().find(|m| m.token.eq_ignore_ascii_case(mode)).map(|m| m.clip.clone()).unwrap_or_default();
                let shield_hidden = s.part_overrides.get("shield").is_some_and(String::is_empty);
                let block = (key == "BL" && !shield_hidden).then(|| BlockPreview {
                    candidates: block_shield_codes(&s.info).map(str::to_owned).collect(),
                    preferred: s.part_overrides.get("shield").cloned().or_else(|| b.preferred_block_shield.clone()),
                }).filter(|request| !request.candidates.is_empty());
                let mut weapon = s.weapon_choice(b.weapon);
                if block.is_some() && weapon.as_ref().is_some_and(|(slot, _)| slot == "SH") {
                    weapon = (0..s.weapons.len()).find_map(|i| s.weapon_choice(i).filter(|(slot, _)| slot != "SH"));
                }
                let mut part_overrides = s.part_overrides.clone();
                // A table-authored empty shield is still an explicit equipment choice during Block.
                if block.is_some() && !part_overrides.get("shield")
                    .is_some_and(|code| code.eq_ignore_ascii_case("nil") || code.eq_ignore_ascii_case("null")) {
                    part_overrides.remove("shield");
                }
                let view = s.info.hd_dir.as_ref().map(|d| View {
                    rect: vr,
                    visible,
                    monstats_id: s.info.monstats_id.clone(),
                    hd_dir: d.clone(),
                    level_enemy: s.info.entry.row > 0 && !s.info.entry.npc && s.info.spawns.iter().any(|spawn| spawn.lists.contains(&"mon")),
                    difficulty: b.modifiers.visual_difficulty,
                    superunique_row: e.su_row,
                    rank: b.modifiers.visual_rank,
                    champion_subtype: b.modifiers.ghostly.then_some(ModifierId::GHOSTLY),
                    elite_appearance: b.modifiers.selected_appearance(),
                    mode: mode.to_owned(),
                    clip,
                    selected_skill,
                    weapon,
                    part_overrides,
                    block,
                    serial: b.serial,
                    yaw: b.yaw,
                    tilt_deg: b.tilt_deg,
                    zoom: b.zoom,
                    stage,
                    cinematic_scene,
                    lighting: b.lighting,
                    quads_from,
                });
                (e.label(), sub, view.map(PreviewRequest::Monster))
            }
            _ => ("Select a monster".to_string(), String::new(), None),
        }
    }
}

fn draw_preview_status(ui: &mut Ui, b: &Bestiary, view_req: &Option<PreviewRequest>, vr: Rect) {
    let info_f = f(ui, "InfoText");
    // A rendered actor can coexist with a stage or animation status.
    let vst = st(&info_f, "style").color(tone_color(&info_f, ui, Tone::Dim)).align(HAlign::Center, VAlign::Center);
    let msg = match (&view_req, &b.sel) {
        (None, None) => None,
        (None, Some(_)) => Some("No HD model for this monster".to_string()),
        (Some(_), _) if !b.view_attached => Some("Render view: not drawn by this build".to_string()),
        (Some(_), _) => b.view_error.clone(),
    };
    if let Some(m) = msg {
        if let Some(view) = view_req.as_ref().filter(|_| b.view_drawn).map(PreviewRequest::viewport) {
            let visible = view.visible.intersect(&vr);
            let pad = ui.px(10.);
            let line_h = ui.px(36.).min(visible.h - 2. * pad);
            let width = visible.w - 2. * pad;
            if line_h > 0. && width > 2. * pad {
                let r = Rect::new(visible.x + pad, visible.bottom() - pad - line_h, width, line_h);
                let text = fit(ui, &m, &vst, width - 2. * pad);
                ui.fill(r, [0., 0., 0., 0.75]);
                ui.text(&text, &vst, r);
            }
        } else {
            for (k, l) in wrap(ui, &m, &vst, vr.w - ui.px(40.)).iter().enumerate() {
                let lh = ui.px(36.);
                ui.text(l, &vst, Rect::new(vr.x, vr.y + vr.h * 0.5 - lh + lh * k as f32, vr.w, lh));
            }
        }
    }
}

/// One laid-out piece of the info page (pixels, relative to the page's top left).
enum Piece {
    Text { x: f32, y: f32, w: f32, text: String, style: Style },
    Table { y: f32, cols: Vec<f32>, rows: Vec<TableRow>, tip: Option<String> },
}

struct TableRow {
    cells: Vec<Vec<String>>,
    height: f32,
    tone: Tone,
    tip: Option<String>,
}

/// The info page laid out: its pieces, height and where the stats block starts (pixels from the page top).
#[derive(Default)]
struct PageLayout {
    pieces: Vec<Piece>,
    height: f32,
    stats_y: Option<f32>,
}

/// Lays the lines out: wrapped text, a label column for key / value lines, tables with their column widths;
/// the stats block starts with a `strip_h` tall gap for the stat inputs that change it.
fn layout_page(ui: &Ui, fl: &Value, width: f32, strip_h: f32, lines: &[Line]) -> PageLayout {
    let body = st(fl, "style");
    let head = st(fl, "headStyle");
    let lh = ui.px(num(fl.get("lineHeight")).unwrap_or(36.));
    let label_w = ui.px(num(fl.get("labelWidth")).unwrap_or(300.)).min(width * 0.48);
    let label_c = color(fl.get("labelColor"), style::color(ui.assets, "FontColorBeige"));
    let pad = ui.px(num(fl.get("cellPadding")).unwrap_or(14.));
    let mut out = PageLayout::default();
    let mut y = 0f32;
    let w = width;
    for l in lines {
        match l {
            Line::Head(t) => {
                out.pieces.push(Piece::Text { x: 0., y, w, text: t.clone(), style: head });
                y += lh;
            }
            Line::Kv(k, v, tone) => {
                out.pieces.push(Piece::Text { x: 0., y, w: label_w, text: k.clone(), style: body.color(label_c) });
                let vs = body.color(tone_color(fl, ui, *tone));
                let parts = wrap(ui, v, &vs, w - label_w);
                let n = parts.len();
                for (i, part) in parts.into_iter().enumerate() {
                    out.pieces.push(Piece::Text { x: label_w, y: y + lh * i as f32, w: w - label_w, text: part, style: vs });
                }
                y += lh * n as f32;
            }
            Line::Text(t, tone) => {
                let vs = body.color(tone_color(fl, ui, *tone));
                let parts = wrap(ui, t, &vs, w);
                let n = parts.len();
                for (i, part) in parts.into_iter().enumerate() {
                    out.pieces.push(Piece::Text { x: 0., y: y + lh * i as f32, w, text: part, style: vs });
                }
                y += lh * n as f32;
            }
            Line::Gap => y += lh,
            Line::StatsBegin => {
                out.stats_y = Some(y);
                y += strip_h;
            }
            Line::StatsEnd => {}
            Line::Table(t) => {
                let mut minimum = vec![2. * pad; t.header.len()];
                let mut preferred = minimum.clone();
                let slack = 2. * pad + ui.px(4.);
                for cells in std::iter::once(&t.header).chain(t.rows.iter().map(|(cells, _)| cells)) {
                    for (c, text) in cells.iter().enumerate().take(preferred.len()) {
                        preferred[c] = preferred[c].max(ui.text_width(text, &body) + slack);
                        for word in text.split_whitespace() {
                            minimum[c] = minimum[c].max(ui.text_width(word, &body) + slack);
                        }
                    }
                }
                let cols = table_columns(minimum, preferred, w);
                if !t.title.is_empty() {
                    out.pieces.push(Piece::Text { x: 0., y, w, text: t.title.clone(), style: head });
                    y += lh + ui.px(6.);
                }
                let rows: Vec<_> = std::iter::once((&t.header, Tone::Normal))
                    .chain(t.rows.iter().map(|(cells, tone)| (cells, *tone)))
                    .enumerate()
                    .map(|(i, (cells, tone))| {
                        let cells: Vec<_> = cells.iter().zip(&cols)
                            .map(|(text, col)| wrap(ui, text, &body, (col - 2. * pad).max(1.)))
                            .collect();
                        let height = cells.iter().map(Vec::len).max().unwrap_or(1) as f32 * lh + ui.px(8.);
                        let tip = i.checked_sub(1).and_then(|i| t.row_tips.get(&i)).cloned();
                        TableRow { cells, height, tone, tip }
                    }).collect();
                let height: f32 = rows.iter().map(|row| row.height).sum();
                out.pieces.push(Piece::Table { y, cols, rows, tip: t.tip.clone() });
                y += height + lh * 0.7;
            }
        }
    }
    out.height = y;
    out
}

/// Reserve room for each column's widest word (including complete numeric values), then
/// share the remaining width according to how much each column needs to avoid wrapping.
fn table_columns(mut minimum: Vec<f32>, preferred: Vec<f32>, width: f32) -> Vec<f32> {
    let min_total: f32 = minimum.iter().sum();
    let preferred_total: f32 = preferred.iter().sum();
    if preferred_total <= width {
        return preferred;
    }
    if min_total >= width {
        fit_columns(&mut minimum, width);
        return minimum;
    }
    let fraction = (width - min_total) / (preferred_total - min_total);
    for (col, want) in minimum.iter_mut().zip(preferred) {
        *col += (want - *col) * fraction;
    }
    minimum
}

/// Narrows the columns to `w` in total when they are wider: columns at or under the fair share keep their
/// width, and the wider ones share the rest before text wraps.
fn fit_columns(cols: &mut [f32], w: f32) {
    if cols.iter().sum::<f32>() <= w {
        return;
    }
    let mut fixed = vec![false; cols.len()];
    loop {
        let free: Vec<usize> = (0..cols.len()).filter(|&i| !fixed[i]).collect();
        if free.is_empty() {
            break;
        }
        let used: f32 = (0..cols.len()).filter(|&i| fixed[i]).map(|i| cols[i]).sum();
        let share = ((w - used) / free.len() as f32).max(0.);
        let mut changed = false;
        for &i in &free {
            if cols[i] <= share {
                fixed[i] = true;
                changed = true;
            }
        }
        if !changed {
            for &i in &free {
                cols[i] = share;
            }
            break;
        }
    }
}

/// Paint the visible page at its scroll offset and show hover details for visible table rows.
fn paint_page(ui: &mut Ui, fl: &Value, x0: f32, y0: f32, view: Rect, page: &PageLayout) {
    let body = st(fl, "style");
    let lh = ui.px(num(fl.get("lineHeight")).unwrap_or(36.));
    let pad = ui.px(num(fl.get("cellPadding")).unwrap_or(14.));
    let label_c = color(fl.get("labelColor"), style::color(ui.assets, "FontColorBeige"));
    let edge = color(fl.get("tableBorderColor"), [0.55, 0.47, 0.32, 1.]);
    let head_bg = color(fl.get("tableHeadColor"), [0.17, 0.14, 0.09, 0.95]);
    let row_bg = color(fl.get("tableRowColor"), [0.03, 0.03, 0.03, 0.7]);
    let t1 = ui.px(2.).max(1.);
    for p in &page.pieces {
        match p {
            Piece::Text { x, y, w, text, style } => {
                let r = Rect::new(x0 + x, y0 + y, *w, lh);
                if r.bottom() < view.y || r.y > view.bottom() {
                    continue;
                }
                ui.text(text, &style.align(HAlign::Left, VAlign::Center), r);
            }
            Piece::Table { y, cols, rows, tip } => {
                let tw: f32 = cols.iter().sum();
                let height: f32 = rows.iter().map(|row| row.height).sum();
                let tr = Rect::new(x0, y0 + y, tw, height);
                if tr.bottom() < view.y || tr.y > view.bottom() {
                    continue;
                }
                let mut ry = tr.y;
                let mut hovered = None;
                for (ri, row) in rows.iter().enumerate() {
                    let rr = Rect::new(tr.x, ry, tw, row.height);
                    ry = rr.bottom();
                    if rr.bottom() < view.y || rr.y > view.bottom() {
                        continue;
                    }
                    ui.fill(rr, if ri == 0 { head_bg } else { row_bg });
                    ui.fill(Rect::new(rr.x, rr.y, tw, t1), edge);
                    let s = if ri == 0 { body.color(label_c) } else { body.color(tone_color(fl, ui, row.tone)) };
                    let mut cx = tr.x;
                    for (ci, (cw, cell)) in cols.iter().zip(&row.cells).enumerate() {
                        let align = if ci == 0 { HAlign::Left } else { HAlign::Center };
                        let s = s.align(align, VAlign::Center);
                        let top = rr.y + (rr.h - lh * cell.len() as f32) * 0.5;
                        for (li, text) in cell.iter().enumerate() {
                            let cr = Rect::new(cx + pad, top + lh * li as f32, (*cw - 2. * pad).max(1.), lh);
                            ui.text(text, &s, cr);
                        }
                        cx += cw;
                    }
                    if !ui.blocked && ui.st.open_dropdown.is_none() && rr.intersect(&view).contains(ui.input.cursor) {
                        hovered = row.tip.as_ref().or(tip.as_ref()).map(|tip| (rr.intersect(&view), tip));
                    }
                }
                ui.fill(Rect::new(tr.x, tr.bottom() - t1, tw, t1), edge);
                let mut cx = tr.x;
                ui.fill(Rect::new(cx, tr.y, t1, tr.h), edge);
                for cw in cols {
                    cx += cw;
                    ui.fill(Rect::new(cx - t1, tr.y, t1, tr.h), edge);
                }
                if let Some((anchor, tip)) = hovered {
                    tooltip(ui, anchor, tip, fl, 1060.);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_assets() -> Assets {
        let profile = jsonc::Profile::from_value(serde_json::json!({
            "SettingsPanelAnchorRect": { "x": -960, "y": -800 }
        }));
        Assets::synthetic(profile, Vec::new(), Default::default())
    }

    #[test]
    fn nr_controls_fit_beside_the_preview_in_the_scrollable_options_column() {
        let assets = search_assets();
        ensure_layout(&assets, &mut Bestiary::default());
        let bounds = |name| scaled_rect([0., 0.], &assets.fields(LAYOUT, name), 1.);
        let render = bounds("RenderView");
        let content = bounds("ContentView");
        for field in ["NrTitle", "NrToggle", "NrStabilizationTitle", "NrStabilizationToggle", "NrProfileSlider", "NrStyleSlider"] {
            let r = bounds(field);
            assert!(r.x > render.right() && r.right() <= content.right(), "{field}");
            assert!(r.y > bounds("StageDropdown").bottom() && r.bottom() <= render.bottom(), "{field}");
        }
        assert!(bounds("NrToggle").bottom() < bounds("NrStabilizationToggle").y);
        assert!(bounds("NrStabilizationToggle").bottom() < bounds("NrProfileSlider").y);
        assert!(bounds("NrProfileSlider").bottom() < bounds("NrStyleSlider").y);
        assert!(bounds("NrStyleSlider").bottom() < bounds("MonsterLightBrightness").y);
        assert!(bounds("MapLightReflections").bottom() < content.bottom());
    }

    #[test]
    fn installed_hero_picker_publishes_a_typed_preview_and_retires_it() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary {
            load: Load::Failed("test catalogue unavailable".into()),
            view_attached: true,
            ..Default::default()
        };
        ensure_layout(&assets, &mut b);
        let o = origin(&assets, [1920., 1080.], 0.5);
        let bounds = |field| scaled_rect(o, &assets.fields(LAYOUT, field), 0.5);
        let picker = bounds("HeroShowcase");
        assert!(picker.y >= bounds("MonsterList").bottom());
        let cursor = picker.center();
        let mut frame = |b: &mut Bestiary, input: Input| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
            draw(&mut ui, b, &[]);
        };
        let press = || Input { cursor, down: true, pressed: true, ..Default::default() };
        let release = || Input { cursor, released: true, ..Default::default() };

        b.hero_showcase_opt_in = false;
        b.set_hero_showcase_available(true);
        frame(&mut b, press());
        frame(&mut b, release());
        assert!(b.preview_request().is_none());
        b.hero_showcase_opt_in = true;
        b.set_hero_showcase_available(true);
        frame(&mut b, press());
        frame(&mut b, release());
        let Some(PreviewRequest::Hero { showcase, viewport }) = b.preview_request() else {
            panic!("expected a hero request with no monster catalogue");
        };
        assert_eq!(*showcase, HeroShowcase::SorceressInferno);
        assert_eq!(viewport.rect, bounds("RenderView"));
        assert_eq!(viewport.visible, viewport.rect.intersect(&bounds("ContentView")));
        assert!(viewport.quads_from > 0);
        assert_eq!(viewport.serial, b.preview_serial());
        assert_eq!(viewport.lighting, PreviewLighting::default());
        assert!(b.view().is_none());
        assert!(!b.can_drag_preview());
        b.view_drawn = true;
        assert!(b.can_drag_preview());
        assert!(b.drag_preview(40., 50.));
        b.zoom_preview(0.3);
        let viewport = b.preview_request().unwrap().viewport();
        assert!(viewport.yaw > 0. && viewport.tilt_deg > 0. && viewport.zoom > 1.);

        b.close();
        assert!(b.preview_request().is_none());
        assert_ne!(b.preview_serial(), viewport.serial);
        b.load = Load::Idle;
        b.wait_loaded().unwrap();
        assert!(b.select_by_name("fallen1"));
        frame(&mut b, Input::default());
        assert_eq!(b.view().unwrap().monstats_id, "fallen1");
        frame(&mut b, press());
        frame(&mut b, release());
        let hero_serial = b.preview_serial();
        assert!(matches!(b.preview_request(), Some(PreviewRequest::Hero { .. })));
        assert!(b.select_by_name("fallen1"));
        assert!(b.preview_request().is_none());
        assert_ne!(b.preview_serial(), hero_serial);
        frame(&mut b, Input::default());
        assert_eq!(b.view().unwrap().monstats_id, "fallen1");
    }

    #[test]
    fn installed_support_filter_uses_the_default_preview_result() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        use data::{catalog::FilterKind, support::SupportLevel};

        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary::default();
        b.wait_loaded().unwrap();
        assert!(b.select_by_name("diablo"));
        ensure_layout(&assets, &mut b);
        let mut frame = |b: &mut Bestiary, state: &mut UiState, input: Input| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, state, 1920, 1080);
            draw(&mut ui, b, &[]);
            ui.finish().0
        };
        frame(&mut b, &mut state, Input::default());
        let stock = b.view().unwrap().clone();
        let index = b.sel.as_ref().unwrap().entry;
        assert!(b.needs_default_model_check(&stock));
        assert_eq!(b.catalogue().unwrap().support[index], SupportLevel::Unknown);
        let choices = data::Filter::choices();
        let partial = choices.iter().position(|(kind, _)| *kind == FilterKind::Support(SupportLevel::Partial)).unwrap();
        let o = origin(&assets, [1920., 1080.], 0.5);
        let field = assets.fields(LAYOUT, "FilterDropdown");
        let filter = scaled_rect(o, &field, 0.5);
        let row_h = num(field.get("itemHeight")).unwrap_or(43.) * 0.5;
        let press = |cursor| Input { cursor, down: true, pressed: true, ..Default::default() };
        let release = |cursor| Input { cursor, released: true, ..Default::default() };
        frame(&mut b, &mut state, press(filter.center()));
        frame(&mut b, &mut state, release(filter.center()));
        frame(&mut b, &mut state, press([filter.center()[0], filter.bottom() + row_h * (partial as f32 + 0.5)]));
        assert_eq!(b.filter, partial);
        assert!(b.shown.is_empty());

        let ready = [String::from("neutral")];
        b.record_default_model_check(&stock, Ok(&ready));
        frame(&mut b, &mut state, Input::default());
        assert_eq!(b.shown, [index]);
        assert!(b.lines.as_ref().unwrap().1.iter().any(|line| matches!(line, Line::Head(text) if text == "Support: Partial support")));
        assert!(!b.needs_default_model_check(&stock));

        assert!(b.select_by_name("diabloclone"));
        frame(&mut b, &mut state, Input::default());
        let other = b.view().unwrap().clone();
        let alias = b.sel.as_ref().unwrap().entry;
        assert_ne!(alias, index);
        assert_eq!(other.hd_dir, stock.hd_dir);
        b.record_default_model_check(&stock, Err("stale load"));
        assert_eq!(b.catalogue().unwrap().support[alias], SupportLevel::Unknown);
        b.record_default_model_check(&other, Err("test model failure"));
        frame(&mut b, &mut state, Input::default());
        assert_eq!(b.catalogue().unwrap().support[alias], SupportLevel::None);
        assert_eq!(b.shown, [index]);

        assert!(b.select_by_name("diablo"));
        let list = frame(&mut b, &mut state, Input::default());
        assert_eq!(b.sel.as_ref().unwrap().info.support.level, SupportLevel::Partial);
        if let Some(path) = std::env::var_os("D2R_BESTIARY_SUPPORT_FRAME") {
            let mut rgba = vec![255; 1920 * 1080 * 4];
            for pixel in rgba.chunks_exact_mut(4) { pixel[..3].fill(64); }
            crate::draw::raster(&list, &fonts.atlas, &mut rgba, 1920, 1080);
            let mut png = png::Encoder::new(std::fs::File::create(path).unwrap(), 1920, 1080);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
    }

    /// The corrupt rogue archers' first weapon pick is the bare right hand RHv "lit" (no HD attachment):
    /// the loader mounts the left hand's monstats2 default instead and reports it. The picker shows that
    /// listed choice with its existing label while the request key, the default-model check and the
    /// picks stay unchanged; stale or matching reports and a second actor keep the request shown.
    #[test]
    fn installed_bare_hand_pick_shows_the_mounted_other_hand_choice() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};

        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary::default();
        b.wait_loaded().unwrap();
        ensure_layout(&assets, &mut b);
        let mut frame = |b: &mut Bestiary, state: &mut UiState| {
            let input = Input::default();
            let mut ui = Ui::new(&assets, &mut fonts, &input, state, 1920, 1080);
            draw(&mut ui, b, &[]);
            ui.finish();
        };
        assert!(b.select_by_name("cr_archer1"));
        frame(&mut b, &mut state);
        let view = b.view().unwrap().clone();
        let bare = (String::from("RH"), String::from("lit"));
        let bow = (String::from("LH"), String::from("lbb"));
        assert_eq!(view.weapon.as_ref(), Some(&bare), "monstats2 RHv first");
        let (request, picks) = (b.weapon, b.sel.as_ref().unwrap().weapons.clone());
        let lh = (0..picks.len()).find(|&i| b.sel.as_ref().unwrap().weapon_choice(i).as_ref() == Some(&bow)).expect("LHv lbb listed");
        assert_eq!(b.displayed_weapon(), request);

        // stale reports change nothing: another request, another serial, another actor
        b.set_mounted_weapon(&view, Some(&bow), Some(&bow));
        b.set_mounted_weapon(&View { serial: view.serial + 1, ..view.clone() }, Some(&bare), Some(&bow));
        b.set_mounted_weapon(&View { monstats_id: "sk_archer1".into(), ..view.clone() }, Some(&bare), Some(&bow));
        assert_eq!(b.displayed_weapon(), request);

        b.set_mounted_weapon(&view, Some(&bare), Some(&bow));
        assert_eq!(b.displayed_weapon(), lh, "the picker shows the mounted left-hand bow");
        assert_eq!(picks[lh].label, b.sel.as_ref().unwrap().weapons[lh].label, "existing label");
        frame(&mut b, &mut state);
        let after = b.view().unwrap().clone();
        assert_eq!((b.weapon, after.weapon.as_ref(), after.serial), (request, Some(&bare), view.serial), "request key unchanged");
        assert_eq!(b.sel.as_ref().unwrap().weapons, picks, "alternatives unchanged");

        // a report equal to the request (a hand that declares its own attachment) shows the request
        b.set_mounted_weapon(&view, Some(&bare), Some(&bare));
        assert_eq!(b.displayed_weapon(), request);
        b.set_mounted_weapon(&view, Some(&bare), Some(&bow));
        assert_eq!(b.displayed_weapon(), lh);

        // another actor starts from its own request
        assert!(b.select_by_name("sk_archer1"));
        frame(&mut b, &mut state);
        assert_eq!(b.displayed_weapon(), b.weapon);
    }

    /// Published parts: named categories with options only, duplicates and empty codes dropped, hands first; the
    /// authored `nil` option stays distinct from the selector's None (`""`).
    #[test]
    fn model_parts_normalize_and_selector_keys_round_trip() {
        let parts = vec![
            ("torso".to_owned(), vec!["zz1".to_owned(), "zz1".to_owned(), "zz2".to_owned()]),
            ("special9".to_owned(), vec!["x".to_owned()]),
            ("head".to_owned(), vec!["hd1".to_owned(), String::new(), "nil".to_owned()]),
            ("legs".to_owned(), Vec::new()),
            ("rhand".to_owned(), vec!["axe".to_owned()]),
            (String::new(), vec!["lit".to_owned()]),
        ];
        let kept = normalize_model_parts(&parts);
        let names: Vec<_> = kept.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["rhand", "head", "torso", "special9"]);
        assert_eq!(kept[1].1, ["hd1", "nil"]);
        assert_eq!(kept[2].1, ["zz1", "zz2"]);
        assert_eq!(part_title("special3"), "Special 3");
        for pick in [
            PartPick::Reset,
            PartPick::Default("head".into()),
            PartPick::Choice("head".into(), "nil".into()),
            PartPick::Choice("head".into(), PART_HIDDEN.into()),
        ] {
            assert_eq!(PartPick::parse(&pick.key()), Some(pick));
        }
        assert_ne!(PartPick::Choice("head".into(), "nil".into()).key(), PartPick::Choice("head".into(), PART_HIDDEN.into()).key());
    }

    /// Several categories hold choices at once, a republish of the same options keeps them, every part can be None
    /// and the actor is recovered with Default model, and a new subject starts from the renderer defaults.
    #[test]
    fn installed_model_part_choices_persist_and_reset_per_subject() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};

        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary::default();
        b.wait_loaded().unwrap();
        ensure_layout(&assets, &mut b);
        let mut frame = |b: &mut Bestiary, state: &mut UiState| {
            let input = Input::default();
            let mut ui = Ui::new(&assets, &mut fonts, &input, state, 1920, 1080);
            draw(&mut ui, b, &[]);
            ui.finish();
        };
        assert!(b.select_by_name("zealot1"));
        frame(&mut b, &mut state);
        let view = b.view().unwrap().clone();
        assert!(view.part_overrides.is_empty() && b.part_menu().is_none(), "no selector before the renderer publishes");
        // census S/integrator/model-parts132/parts.json: zealot1 head hd1..hd4 + authored nil, torso zz1..zz7
        let parts = vec![
            ("torso".to_owned(), vec!["zz1".to_owned(), "zz2".to_owned()]),
            ("head".to_owned(), vec!["hd1".to_owned(), "nil".to_owned()]),
        ];
        b.set_model_parts_for(&View { monstats_id: "act5barb1".into(), ..view.clone() }, &parts);
        assert!(b.part_menu().is_none(), "a reply for another subject is ignored");
        b.set_model_parts_for(&view, &parts);
        let menu = b.part_menu().expect("published parts show the selector");
        let labels: Vec<_> = menu.picks.iter().map(|p| p.label.as_str()).collect();
        assert_eq!(labels, ["Default model", "Head", "Default", "× Hide part", "hd1", "nil (game variant)", "Torso", "Default", "× Hide part", "zz1", "zz2"]);
        assert_eq!(menu.marks, [true, false, true, false, false, false, false, true, false, false, false]);

        b.view_drawn = true;
        let animation_serial = b.preview_serial();
        b.apply_part_pick(PartPick::Choice("head".into(), "nil".into()));
        b.apply_part_pick(PartPick::Choice("torso".into(), "zz2".into()));
        frame(&mut b, &mut state);
        let expected: BTreeMap<String, String> = [("head".to_owned(), "nil".to_owned()), ("torso".to_owned(), "zz2".to_owned())].into();
        assert_eq!(b.view().unwrap().part_overrides, expected, "both categories keep their choices");
        b.set_model_parts(&parts);
        let current = b.view().unwrap().clone();
        b.set_model_parts_for(&current, &parts);
        assert_eq!(b.part_overrides(), Some(&expected), "the same options republished keep the choices");

        b.apply_part_pick(PartPick::Choice("head".into(), PART_HIDDEN.into()));
        b.apply_part_pick(PartPick::Choice("torso".into(), PART_HIDDEN.into()));
        frame(&mut b, &mut state);
        let hidden = &b.view().unwrap().part_overrides;
        assert!(hidden.len() == 2 && hidden.values().all(|code| code == PART_HIDDEN), "explicit None for every part");
        let menu = b.part_menu().unwrap();
        assert_eq!(menu.label, "2 slots changed");
        assert!(!b.needs_default_model_check(b.view().unwrap()), "an edited model is not the default-model evidence");
        b.apply_part_pick(PartPick::Reset);
        frame(&mut b, &mut state);
        assert!(b.view().unwrap().part_overrides.is_empty(), "Default model recovers the actor");
        assert_eq!(b.preview_serial(), animation_serial, "equipment picks, NIL and reset keep the current animation");
        assert!(b.view_drawn, "equipment changes keep the active preview visible");

        b.apply_part_pick(PartPick::Choice("head".into(), "hd1".into()));
        b.set_model_parts(&[("torso".to_owned(), vec!["zz1".to_owned()]), ("head".to_owned(), vec!["hd2".to_owned()])]);
        assert_eq!(b.part_overrides().map(BTreeMap::len), Some(0), "a choice the new options no longer offer is dropped");

        b.apply_part_pick(PartPick::Choice("torso".into(), "zz1".into()));
        assert!(b.select_by_name("act5barb1"));
        frame(&mut b, &mut state);
        assert!(b.view().unwrap().part_overrides.is_empty() && b.part_menu().is_none(), "a new subject starts from defaults");
    }

    #[test]
    fn installed_light_sliders_drag_live_and_survive_actor_changes() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary::default();
        b.wait_loaded().unwrap();
        assert!(b.select_by_name("fallen1"));
        b.set_nr_controls(true, 1, 0, true, true);
        ensure_layout(&assets, &mut b);
        let o = origin(&assets, [1920., 1080.], 0.5);
        let bounds = |field| scaled_rect(o, &assets.fields(LAYOUT, field), 0.5);
        let render = bounds("RenderView");
        let view = bounds("ContentView");
        let values = |b: &Bestiary| {
            let light = b.view().unwrap().lighting;
            [light.monster_brightness_pct, light.monster_distance_hd, light.map_brightness_pct, light.map_reflections_pct]
        };
        let mut frame = |b: &mut Bestiary, state: &mut UiState, input: Input| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, state, 1920, 1080);
            draw(&mut ui, b, &[]);
            assert_eq!(b.view().unwrap().rect.w, render.w);
            assert_eq!(b.view().unwrap().rect.h, render.h);
        };
        frame(&mut b, &mut state, Input::default());
        let mut expected = [100, 16, 100, 100];
        assert_eq!(values(&b), expected);
        let press = |cursor| Input { cursor, down: true, pressed: true, ..Default::default() };
        let release = |cursor| Input { cursor, released: true, ..Default::default() };
        let style = bounds("NrStyleSlider");
        let y = style.y + style.h * 0.75;
        frame(&mut b, &mut state, press([style.center()[0], y]));
        frame(&mut b, &mut state, release([style.right(), y]));
        assert_eq!(b.take_nr_edit(), Some(NrEdit::Style(2)));
        assert_eq!(values(&b), expected);

        // Scroll a real page before dragging. All following coordinates use the current scroll offset.
        frame(&mut b, &mut state, Input { cursor: view.center(), wheel: -2, ..Default::default() });
        let scroll = state.scroll[&id(&["bestiary/content"])];
        assert!(scroll > 0.);
        let mut previous_bottom = style.bottom();
        for (index, (field, lo, hi)) in [
            ("MonsterLightBrightness", 0, 300), ("MonsterLightDistance", 4, 48),
            ("MapLightBrightness", 0, 200), ("MapLightReflections", 0, 200),
        ].into_iter().enumerate() {
            let row = bounds(field);
            assert!(row.x > render.right() && row.right() <= view.right());
            assert!(row.y >= previous_bottom && row.bottom() <= render.bottom());
            previous_bottom = row.bottom();
            let y = row.y - scroll + row.h * 0.75;
            let down = |x| Input { cursor: [x, y], down: true, ..Default::default() };
            let x = row.center()[0];
            frame(&mut b, &mut state, press([x, y]));
            assert_eq!(state.active, Some(id(&[field, "track"])));
            frame(&mut b, &mut state, down(row.x - 10.));
            expected[index] = lo;
            assert_eq!(values(&b), expected);
            frame(&mut b, &mut state, down(row.right() + 10.));
            expected[index] = hi;
            assert_eq!(values(&b), expected);
            frame(&mut b, &mut state, down(x));
            expected[index] = (lo + hi) / 2;
            assert_eq!(values(&b), expected);
            frame(&mut b, &mut state, release([x, y]));
            assert_eq!(state.active, None);
        }
        assert!(b.select_by_name("summoner"));
        frame(&mut b, &mut state, Input::default());
        assert_eq!(values(&b), expected);
    }

    #[test]
    fn installed_nr_widgets_send_single_edits_and_read_back_the_preview_settings() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let mut b = Bestiary::default();
        ensure_layout(&assets, &mut b);
        let bounds = |name| scaled_rect([0., 0.], &assets.fields(LAYOUT, name), 0.5);
        let view = bounds("ContentView");
        let checkbox = bounds("NrToggle").center();
        let stabilization = bounds("NrStabilizationToggle").center();
        let stabilization_label = bounds("NrStabilizationTitle").center();
        let profile = bounds("NrProfileSlider");
        let style = bounds("NrStyleSlider");
        let ([middle_profile, middle_style], [style_left, style_right]) = {
            let idle = Input::default();
            let ui = Ui::new(&assets, &mut fonts, &idle, &mut state, 1920, 1080);
            let parts = crate::options::slider_parts(&ui);
            let position = |row, value: f32, maximum| {
                let (scale, track) = sidebar_slider_track(&ui, &parts, SliderLabels::Inline.bands(row).1);
                let thumb = ui.sheet(&parts.thumb).unwrap().frame_w as f32 * scale;
                [track.x + thumb * 0.5 + (track.w - thumb) * value / maximum, track.center()[1]]
            };
            let (scale, track) = sidebar_slider_track(&ui, &parts, SliderLabels::Inline.bands(style).1);
            let arrows = [(&parts.left, parts.left_off), (&parts.right, parts.right_off)].map(|(name, offset)| {
                let sprite = ui.sheet(name).unwrap();
                [track.x + (offset[0] + sprite.frame_w as f32 * 0.5) * scale,
                 track.y + (offset[1] + sprite.h as f32 * 0.5) * scale]
            });
            ([position(profile, 4., 7.), position(style, 1., 2.)], arrows)
        };
        let mut frame = |b: &mut Bestiary, input: Input, labels: [&str; 2]| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
            ui.push_clip(view);
            let mut parts = crate::options::slider_parts(&ui);
            parts.value_style.color[3] = 0.;
            let assets = ui.assets;
            let scale = ui.scale;
            draw_nr_controls(&mut ui, b, &parts, &|name| scaled_rect([0., 0.], &assets.fields(LAYOUT, name), scale), SliderLabels::Inline);
            let thumb = ui.sheet(&parts.thumb).unwrap();
            let mut thumbs = ui.list.quads.iter().filter_map(|q| match &q.tex {
                crate::draw::Tex::Sheet(s) if Arc::ptr_eq(s, &thumb) => Some(q.dst[0]),
                _ => None,
            });
            let positions = [thumbs.next().unwrap(), thumbs.next().unwrap()];
            assert!(thumbs.next().is_none());

            // Compare the visible glyphs at the right end of the title line with the requested letters.
            for (name, row, expected, widest) in [
                ("NrProfileSlider", profile, labels[0], "Default"),
                ("NrStyleSlider", style, labels[1], "A"),
            ] {
                let f = f(&ui, name);
                let mut text = st(&f, "style");
                let width = ui.text_width(f["text"].as_str().unwrap(), &text) + ui.text_width(widest, &text);
                text.size *= ((row.w - ui.px(12.)) / width.max(1.)).clamp(0., 1.);
                let title = Rect::new(row.x, row.y, row.w, row.h * 0.5);
                let start = ui.mark();
                ui.text(f["text"].as_str().unwrap(), &text.align(HAlign::Left, VAlign::Center), title);
                ui.text(expected, &text.align(HAlign::Right, VAlign::Center), title);
                let reference = ui.list.quads.split_off(start);
                assert!(!reference.is_empty());
                for wanted in &reference {
                    assert!(ui.list.quads.iter().any(|q| matches!(q.tex, crate::draw::Tex::Glyphs) &&
                        q.src == wanted.src && q.dst == wanted.dst && q.tint == wanted.tint), "{name} should show {expected}");
                }
            }
            (b.take_nr_edit(), positions)
        };
        let press = |cursor| Input { cursor, pressed: true, down: true, ..Default::default() };
        let held = |cursor| Input { cursor, down: true, ..Default::default() };
        let release = |cursor| Input { cursor, released: true, ..Default::default() };
        b.set_nr_controls(false, 0, 0, true, true);
        let (event, first) = frame(&mut b, press(checkbox), ["Default", "A"]);
        assert_eq!(event, None);
        assert_eq!(frame(&mut b, release(checkbox), ["Default", "A"]).0, Some(NrEdit::Enabled(true)));
        b.set_nr_stabilization(true, None);
        frame(&mut b, press(stabilization), ["Default", "A"]);
        assert_eq!(frame(&mut b, release(stabilization), ["Default", "A"]).0, None);
        b.set_nr_controls(true, 0, 0, true, true);
        frame(&mut b, press(stabilization), ["Default", "A"]);
        assert_eq!(frame(&mut b, release(stabilization), ["Default", "A"]).0, Some(NrEdit::Stabilization(false)));
        b.set_nr_stabilization(false, None);
        frame(&mut b, press(stabilization_label), ["Default", "A"]);
        assert_eq!(frame(&mut b, release(stabilization_label), ["Default", "A"]).0, Some(NrEdit::Stabilization(true)));
        b.set_nr_stabilization(false, Some("This run overrides temporal stabilization."));
        frame(&mut b, press(stabilization_label), ["Default", "A"]);
        assert_eq!(frame(&mut b, release(stabilization_label), ["Default", "A"]).0, None);
        b.set_nr_stabilization(false, None);

        let point = |row: Rect, fraction| [row.x + row.w * fraction, row.y + row.h * 0.75];
        b.set_nr_controls(true, 3, 0, true, true);
        let (event, moved) = frame(&mut b, Input::default(), ["C", "A"]);
        assert!(event.is_none() && moved[0] > first[0] && moved[1] == first[1]);
        assert_eq!(frame(&mut b, press(middle_profile), ["D", "A"]).0, Some(NrEdit::Profile(4)));
        b.set_nr_controls(true, 4, 0, true, true);
        let (event, last_profile) = frame(&mut b, held(point(profile, 1.05)), ["G", "A"]);
        assert_eq!(event, Some(NrEdit::Profile(7)));
        b.set_nr_controls(true, 7, 0, true, true);
        assert_eq!(frame(&mut b, held(point(profile, 1.05)), ["G", "A"]).0, None);

        // A hotkey or refused model may change the live value during a stationary hold.
        b.set_nr_controls(true, 0, 1, true, true);
        let (event, hotkeys) = frame(&mut b, held(point(profile, 1.05)), ["Default", "B"]);
        assert!(event.is_none() && hotkeys[0] == first[0] && hotkeys[1] > first[1]);
        frame(&mut b, release(point(profile, 1.05)), ["Default", "B"]);
        frame(&mut b, press(middle_style), ["Default", "B"]);
        let (event, last_style) = frame(&mut b, release(point(style, 1.05)), ["Default", "C"]);
        assert_eq!(event, Some(NrEdit::Style(2)));
        assert!(last_style[1] > hotkeys[1]);
        b.set_nr_controls(true, 7, 2, true, true);
        let (event, synced) = frame(&mut b, Input::default(), ["G", "C"]);
        assert!(event.is_none() && synced == [last_profile[0], last_style[1]]);

        assert_eq!(frame(&mut b, press(style_left), ["G", "B"]).0, Some(NrEdit::Style(1)));
        b.set_nr_controls(true, 7, 1, true, true);
        frame(&mut b, release(style_left), ["G", "B"]);
        assert_eq!(frame(&mut b, press(style_right), ["G", "C"]).0, Some(NrEdit::Style(2)));
        b.set_nr_controls(true, 7, 2, true, true);
        frame(&mut b, release(style_right), ["G", "C"]);
        b.set_nr_controls(false, 0, 0, false, false);
        assert_eq!(frame(&mut b, press(point(style, 0.5)), ["Default", "A"]).0, None);
        assert_eq!(frame(&mut b, release(point(style, 0.5)), ["Default", "A"]).0, None);
        assert_eq!(frame(&mut b, press(checkbox), ["Default", "A"]).0, None);
        assert_eq!(frame(&mut b, release(checkbox), ["Default", "A"]).0, None);
    }

    /// BE.sounds-search: the label and the whole subtitle (the real npc_speech label and tooltip format) match;
    /// a trigger divider stays with its matching entries; a looped row is an entry.
    #[test]
    fn sounds_search_filters_by_label_and_full_subtitle() {
        let entry = |play: &str, caption: Option<&str>| data::sounds::SoundEntry {
            play: play.into(),
            row: data::sounds::SoundRow { name: play.into(), ..Default::default() },
            caption: caption.map(str::to_owned),
        };
        let speech = entry("akara_act1_intro_hd", Some("I am Akara, high priestess of the Sisterhood. You\u{2019}ll find refuge here."));
        let label = data::npc_speech::pick_label(&speech);
        let tip = data::npc_speech::pick_tip("Trigger: speech".into(), &speech);
        assert_eq!(sound_subtitle(&tip), speech.caption.as_deref());
        assert_eq!(sound_subtitle("Trigger: unknown"), None);
        let picks = vec![
            Pick::divider("Speech"),
            Pick::item(label.clone(), speech.play.clone()),
            Pick::divider("Taunt"),
            Pick::item("andariel_taunt".into(), "andariel_taunt".into()),
            Pick::divider("Neutral"),
            Pick::divider(&format!("andariel_neutral{SOUND_LOOP_SUFFIX}")),
        ];
        let tips = vec![String::new(), tip, String::new(), "Trigger: taunt".into(), String::new(), String::new()];
        assert!(!sound_search_text(&label).contains("refuge"), "the label holds only the start of the subtitle: {label}");
        assert_eq!(sound_search_rows(&picks, &tips, ""), [0, 1, 2, 3, 4, 5]);
        assert_eq!(sound_search_rows(&picks, &tips, "  "), [0, 1, 2, 3, 4, 5]);
        assert_eq!(sound_search_rows(&picks, &tips, "refuge"), [0, 1], "full subtitle");
        assert_eq!(sound_search_rows(&picks, &tips, "you'll find"), [0, 1], "typographic apostrophe");
        assert_eq!(sound_search_rows(&picks, &tips, "ACT 1 INTRO"), [0, 1], "label, any case");
        assert_eq!(sound_search_rows(&picks, &tips, "andariel taunt"), [2, 3], "underscore typed as a space");
        assert_eq!(sound_search_rows(&picks, &tips, "andariel"), [2, 3, 4, 5]);
        assert_eq!(sound_search_rows(&picks, &tips, "neutral"), [4, 5], "a looped entry with its trigger");
        assert_eq!(sound_search_rows(&picks, &tips, "speech"), Vec::<usize>::new(), "triggers and tooltip text are not searched");
        assert_eq!(sound_search_rows(&picks, &tips, "json"), Vec::<usize>::new());
    }

    /// BE.sounds-search: a press in the drawn box focuses it (the monster search loses focus), its keys edit only the
    /// sound query and do not move the monster selection, an outside press blurs it with the text kept, and a box
    /// that was not drawn gives up focus.
    #[test]
    fn sounds_search_takes_keys_only_while_focused_and_drawn() {
        let assets = search_assets();
        let output = [1920., 1080.];
        let mut b = Bestiary::default();
        let field = [600., 265.];
        let sound_box = Rect::new(1500., 520., 220., 40.);
        b.route_search_press(&assets, output, field);
        b.type_keys(&[0x4e]);
        assert_eq!(b.search, "n");
        b.sound_search_rect = Some(sound_box);
        b.route_search_press(&assets, output, sound_box.center());
        assert!(b.sound_search_focused() && !b.search_focused());
        assert!(b.search_owns_keys());
        b.type_keys(&[0x41, 0x4b, 0x41, 0x20, 0xDE, VK_BACK, VK_BACK, VK_DOWN]);
        assert_eq!(b.sound_search, "aka");
        assert_eq!(b.search, "n", "the monster search keeps its text");
        assert!(std::mem::take(&mut b.sound_search_changed));
        b.type_keys(&[VK_DELETE]);
        assert_eq!(b.sound_search, "");
        b.type_keys(&[0x41; SOUND_SEARCH_MAX_CHARS + 5]);
        assert_eq!(b.sound_search.len(), SOUND_SEARCH_MAX_CHARS);
        b.sound_search = "aka".into();
        b.route_search_press(&assets, output, [1340., 900.]);
        assert!(!b.sound_search_focused());
        b.type_keys(&[]); // finish the blur batch
        assert!(!b.search_owns_keys());
        b.type_keys(&[0x42]);
        assert_eq!(b.sound_search, "aka", "an outside press keeps the query");
        b.route_search_press(&assets, output, sound_box.center());
        b.sound_search_rect = None; // the box was not drawn on the last frame
        assert!(!b.search_owns_keys());
        b.type_keys(&[0x42]);
        assert!(!b.sound_search_focused());
        assert_eq!(b.sound_search, "aka");
        b.sound_search_rect = Some(sound_box);
        b.route_search_press(&assets, output, sound_box.center());
        b.close();
        assert!(!b.sound_search_focused());
        assert_eq!(b.sound_search, "aka");
    }

    /// BE.sounds-search: a press in the box keeps the open Sounds list open, a filtered pick reports its row in the
    /// filtered list (mapped to the original row by the caller), a second pick replays, an outside press closes.
    #[test]
    fn installed_sounds_search_keeps_the_list_open_and_replays_filtered_picks() {
        use crate::{assets::GameReader, text::Fonts, ui::{Input, UiState}};
        let reader = GameReader::new().expect("the installed game files");
        let assets = Assets::load(Box::new(reader)).unwrap();
        ensure_layout(&assets, &mut Bestiary::default());
        let mut fonts = Fonts::new(&assets).unwrap();
        let mut state = UiState::default();
        let all = vec![
            Pick::divider("Taunt"),
            Pick::item("a_taunt".into(), "a_taunt".into()),
            Pick::item("b_taunt".into(), "b_taunt".into()),
            Pick::divider("Neutral"),
            Pick::item("c_idle".into(), "c_idle".into()),
        ];
        let all_tips = vec![String::new(), "Trigger: t".into(), "Trigger: t".into(), String::new(), "Trigger: n".into()];
        let rows = sound_search_rows(&all, &all_tips, "b_t");
        assert_eq!(rows, [0, 2]);
        let picks: Vec<Pick> = rows.iter().map(|&i| all[i].clone()).collect();
        let tips: Vec<String> = rows.iter().map(|&i| all_tips[i].clone()).collect();
        let control = Rect::new(1000., 400., 350., 54.);
        let search = Rect::new(1100., 350., 250., 40.);
        let mut index = usize::MAX;
        let mut item_h = 0.;
        let mut frame = |input: Input, index: &mut usize, item_h: &mut f32| {
            let mut ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
            let look = drop_look(&ui, &f(&ui, "FilterDropdown"));
            *item_h = ui.px(look.parts.item_h);
            let menu = PickMenu::Sounds { tips: &tips, label: Some("a_taunt"), search: Some(search) };
            let picked = pick_dropdown_impl(&mut ui, SOUNDS_MENU, &look, control, index, &picks, true, menu).picked;
            (picked, ui.st.open_dropdown == Some(id(&[SOUNDS_MENU])))
        };
        let press = |cursor| Input { cursor, down: true, pressed: true, ..Default::default() };
        let release = |cursor| Input { cursor, released: true, ..Default::default() };
        frame(press(control.center()), &mut index, &mut item_h);
        assert_eq!(frame(release(control.center()), &mut index, &mut item_h), (None, true));
        assert_eq!(frame(press(search.center()), &mut index, &mut item_h), (None, true), "the search box keeps the list open");
        frame(release(search.center()), &mut index, &mut item_h);
        let row = [control.center()[0], control.bottom() + item_h * 1.5];
        assert_eq!(frame(press(row), &mut index, &mut item_h), (Some(1), true), "stays open on a pick");
        assert_eq!(rows[index], 2, "the filtered row maps to the original entry");
        frame(release(row), &mut index, &mut item_h);
        assert_eq!(frame(press(row), &mut index, &mut item_h), (Some(1), true), "a second pick replays");
        frame(release(row), &mut index, &mut item_h);
        assert_eq!(frame(press([200., 1000.]), &mut index, &mut item_h), (None, false), "an outside press closes");
    }

    #[test]
    fn typing_edits_the_search_and_arrows_move_the_selection() {
        let mut b = Bestiary::default();
        let assets = search_assets();
        let output = [1920., 1080.];
        b.type_keys(&[0x4e, 0x50, 0x4c]);
        assert!(b.search.is_empty());
        b.search_caret_elapsed = 0.8;
        b.route_search_press(&assets, output, [600., 265.]);
        assert!(b.search_focused());
        assert_eq!(b.search_caret_elapsed, 0.);
        b.type_keys(&[0x42, 0x49, 0x53, 0x20, 0x31, VK_BACK, VK_BACK]);
        assert_eq!(b.search, "bis");
        b.route_search_press(&assets, output, [1340., 480.]); // blank options area
        assert!(!b.search_focused());
        b.type_keys(&[]); // finish the blur batch
        b.type_keys(&[0x4e, VK_BACK, VK_DELETE]);
        assert_eq!(b.search, "bis");
        b.route_search_press(&assets, output, [600., 265.]);
        b.type_keys(&[0x4e, 0x50, 0x4c]);
        assert_eq!(b.search, "bisnpl");
        b.type_keys(&[VK_DELETE]);
        assert_eq!(b.search, "");
        // no catalogue: arrows do nothing
        b.type_keys(&[VK_DOWN, VK_UP]);
        assert!(b.sel.is_none());
    }

    #[test]
    fn search_double_click_selects_for_deletion_or_replacement() {
        let assets = search_assets();
        let mut b = Bestiary::default();
        let size = [1920., 1080.];
        let field = [600., 265.];
        b.route_native_search_press(&assets, size, field, false);
        b.type_keys(&[0x43, 0x41, 0x49, 0x4E]);
        b.route_native_search_press(&assets, size, field, true);
        assert!(b.search_selected_all);
        b.type_keys(&[VK_BACK]);
        assert!(b.search.is_empty());
        b.search = "a".repeat(30);
        b.route_native_search_press(&assets, size, field, true);
        b.type_keys(&[0x5A]);
        assert_eq!(b.search, "z");
        b.search = "cain".into();
        b.route_native_search_press(&assets, size, field, true);
        b.route_native_search_press(&assets, size, field, false);
        b.type_keys(&[VK_BACK]);
        assert_eq!(b.search, "cai");
    }

    #[test]
    fn queued_search_keys_survive_the_blur_batch_only() {
        let assets = search_assets();
        let output = [1920., 1080.];
        let search = [600., 265.];
        let row = [600., 355.];
        let mut b = Bestiary::default();

        b.route_search_press(&assets, output, search);
        b.type_keys(&[0x46, 0x41, 0x4c, 0x4c, 0x45, 0x4e, 0x53, 0x48, 0x41, 0x4d]);
        assert_eq!(b.search, "fallensham");
        b.route_search_press(&assets, output, row);
        assert!(!b.search_focused());
        assert!(b.search_owns_keys());
        b.type_keys(&[0x41, 0x4e, 0x31]);
        assert_eq!(b.search, "fallenshaman1");
        assert!(!b.search_owns_keys());
        b.type_keys(&[0x4e, 0x50, 0x4c]);
        assert_eq!(b.search, "fallenshaman1");

        // A focus press and a blur press may both arrive after the same stall.
        b.route_search_press(&assets, output, search);
        b.route_search_press(&assets, output, row);
        assert!(!b.search_focused());
        assert!(b.search_owns_keys());
        b.type_keys(&[VK_DELETE, 0x4e, 0x50, 0x4c]);
        assert_eq!(b.search, "npl");
        assert!(!b.search_owns_keys());
    }

    #[test]
    fn clipped_search_hitbox_and_cached_reopen() {
        let assets = search_assets();
        let output = [830., 1080.]; // the search rect is x=-10..139 in this narrow output
        let mut b = Bestiary::default();
        for press in [[-1., 260.], [139., 260.], [50., 281.]] {
            b.route_search_press(&assets, output, press);
            assert!(!b.search_focused(), "{press:?}");
        }
        b.route_search_press(&assets, output, [0., 254.]);
        assert!(b.search_focused());
        b.type_keys(&[0x57, 0x53]);
        assert_eq!(b.search, "ws");
        b.route_search_press(&assets, output, [300., 388.]); // preview
        assert!(!b.search_focused());
        b.route_search_press(&assets, output, [20., 260.]);
        assert!(b.search_focused());
        b.load = Load::Ready(Box::new(Catalogue {
            tables: Default::default(),
            entries: Vec::new(),
            support: Vec::new(),
            load_ms: 0.,
            build: None,
        }));
        b.open(); // draws can keep calling open without disturbing focus
        assert!(b.search_focused());
        b.close();
        b.open();
        assert!(b.catalogue().is_some());
        assert!(!b.search_focused());
        assert_eq!(b.search, "ws");
    }

    #[test]
    fn a_drawn_preview_accepts_drag_while_stage_status_is_present() {
        let area = Rect::new(0., 0., 400., 300.);
        let view = View {
            rect: area,
            visible: area,
            monstats_id: "fallen1".into(),
            hd_dir: "fallen1".into(),
            level_enemy: true,
            difficulty: 0,
            superunique_row: None,
            rank: Rank::Normal,
            champion_subtype: None,
            elite_appearance: None,
            mode: "A1".into(),
            clip: "attack1".into(),
            selected_skill: None,
            weapon: None,
            part_overrides: BTreeMap::new(),
            block: None,
            serial: 1,
            yaw: 0.,
            tilt_deg: 0.,
            zoom: 1.,
            stage: PreviewStage::Chaos,
            cinematic_scene: None,
            lighting: PreviewLighting::default(),
            quads_from: 0,
        };
        let mut b = Bestiary { preview: Some(PreviewRequest::Monster(view)), view_attached: true, ..Default::default() };
        b.view_error = Some("Loading the stage...".into());
        assert!(!b.can_drag_preview());
        b.view_drawn = true;
        assert!(b.can_drag_preview());
        assert!(b.drag_preview(100., 100.));
        assert!((b.view().unwrap().yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(b.view().unwrap().tilt_deg > 0.);
        assert!(b.drag_preview(0., 1000.));
        assert_eq!(b.view().unwrap().tilt_deg, PREVIEW_TILT_DEG[1]);
        assert!(b.drag_preview(0., -2000.));
        assert_eq!(b.view().unwrap().tilt_deg, PREVIEW_TILT_DEG[0]);
        b.tilt_deg = 0.;
        let Some(PreviewRequest::Monster(view)) = b.preview.as_mut() else { panic!("expected monster preview") };
        view.stage = PreviewStage::Stone;
        view.visible.h = 150.;
        assert!(b.drag_preview(0., 100.));
        assert_eq!(b.view().unwrap().yaw, std::f32::consts::FRAC_PI_2);
        assert_eq!(b.view().unwrap().tilt_deg, 36.);
        assert!(b.drag_preview(0., 1000.));
        assert_eq!(b.view().unwrap().tilt_deg, PREVIEW_TILT_DEG[1]);
        assert!(b.drag_preview(0., -2000.));
        assert_eq!(b.view().unwrap().tilt_deg, PREVIEW_TILT_DEG[0]);
        b.zoom_preview(10.);
        assert_eq!(b.view().unwrap().zoom, PREVIEW_ZOOM_MAX);
        assert_eq!(PREVIEW_ZOOM_MAX, 16.);
        b.zoom_preview(-10.);
        assert_eq!(b.view().unwrap().zoom, PREVIEW_ZOOM_MIN);
        let Some(PreviewRequest::Monster(view)) = b.preview.as_mut() else { panic!("expected monster preview") };
        view.visible.w = 0.;
        assert!(!b.can_drag_preview());
        b.close();
        assert!(!b.view_drawn);
    }

    #[test]
    fn changing_animation_restores_default_view_while_replay_preserves_orbit() {
        let mut page = Bestiary { anim: 1, yaw: 2.5, tilt_deg: 21., zoom: 4., ..Default::default() };
        page.set_animation(1);
        page.restart_animation();
        assert_eq!((page.yaw, page.tilt_deg, page.zoom), (2.5, 21., 4.));
        let previous_serial = page.preview_serial();
        page.set_animation(2);
        assert_eq!((page.yaw, page.tilt_deg, page.zoom), (0., 0., 1.));
        assert_ne!(page.preview_serial(), previous_serial);
    }

    #[test]
    fn skills_sharing_a_mode_keep_distinct_source_slots() {
        let slot = |slot, skill: &str, found| data::catalog::SkillSlot {
            slot,
            skill: skill.into(),
            name: None,
            mode: "S1".into(),
            level: 1,
            srvdofunc: None,
            etype: String::new(),
            missiles: Vec::new(),
            missile_etypes: Vec::new(),
            states: Vec::new(),
            summon: String::new(),
            found,
        };
        let skills = [
            slot(1, "DoomKnightMissile", true),
            slot(2, "MonBoneArmor", true),
            slot(3, "MonBoneSpirit", false),
            slot(4, "UnqualifiedSkill", true),
        ];
        let mut picks = vec![Pick::item("Animation S1".into(), "S1".into())];
        let table = data::tsv::Tsv::parse(b"skill\t*Id\nDoomKnightMissile\t335\nMonBoneArmor\t210\nUnqualifiedSkill\t999");
        let supported = append_preview_skills(&mut picks, "doomknight2", &skills, &table, |monster, skill| {
            monster == "doomknight2" && skill.skill_id != 999
        });
        let keys: Vec<_> = picks.iter().filter_map(|pick| pick.key.as_deref()).collect();
        assert_eq!(keys, ["S1", "skill:1", "skill:2"]);
        assert!(preview_skill("S1", &supported).is_none());
        assert!(preview_skill("skill:3", &supported).is_none());
        assert_eq!(preview_skill("skill:1", &supported), Some(SelectedSkill { skill_id: 335, monstats_slot: 1 }));
        assert_eq!(preview_skill("skill:2", &supported), Some(SelectedSkill { skill_id: 210, monstats_slot: 2 }));
    }

    #[test]
    fn stone_is_preferred_only_after_enabling_and_a_chaos_choice_survives_close() {
        let mut b = Bestiary::default();
        assert_eq!(b.preview_stage, None);
        assert_eq!(b.preview_stage.unwrap_or_default(), PreviewStage::Chaos);
        b.enable_stone_preview();
        assert_eq!(b.preview_stage, Some(PreviewStage::Stone));
        b.preview_stage = Some(PreviewStage::Chaos);
        b.close();
        b.enable_stone_preview();
        assert_eq!(b.preview_stage, Some(PreviewStage::Chaos));
    }

    #[test]
    fn wide_columns_share_the_room_and_narrow_ones_keep_theirs() {
        let mut c = [50., 400., 100., 600.];
        fit_columns(&mut c, 800.);
        assert_eq!(c, [50., 325., 100., 325.]);
        let mut d = [10., 20.];
        fit_columns(&mut d, 100.);
        assert_eq!(d, [10., 20.]);
    }

    #[test]
    fn the_layout_parses_and_names_every_part() {
        let v = jsonc::parse(LAYOUT_TEXT).expect("layout parses");
        for n in [
            "Background", "Window", "Title", "CloseButton", "SearchTitle", "SearchInput", "FilterDropdown", "CountText", "MonsterList", "MonsterListScrollBar", "NameText", "SubText", "RenderView", "AnimTitle", "AnimDropdown", "WeaponTitle",
            "WeaponDropdown", "SoundsTitle", "SoundsDropdown", "StageTitle", "StageDropdown", "DifficultyPlayers", "TerrorToggle", "TerrorTitle", "TerrorSlider", "HeraldSelector", "InfoText", "ContentView", "ContentScrollBar", "StatsInputs",
        ] {
            assert!(jsonc::find(&v, n).is_some(), "{n}");
        }
    }
}
