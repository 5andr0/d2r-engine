//! Live classic Diablo II 2D legacy world view for `d2r-render`.
//!
//! Bridges the active `d2r-map` placement plan (`MapPlan`), installed classic CASC
//! assets (`pal.pl2`, `.dt1`, `.ds1`, `.cof`, `.dcc`, `.dc6`, `palshift.dat`,
//! `randtransforms.dat`, `animdata.d2`, Excel tables), `d2r-legacy`'s table-driven
//! overlay/missile/equipment/tint/animation modules, spatially-chunked software
//! compositor (`render_tile_map`), and `LegacyBlitPass` GPU presentation so switching
//! between 3D HD and classic 2D happens instantaneously without dropping the warm 3D
//! `WorldScene`.

mod action;

use std::collections::HashMap;
use std::sync::Arc;

use d2r_assets::gamefiles::{self, GameFiles};
use d2r_assets::source::{AssetBytes, AssetSource};
use d2r_legacy::anim_data::AnimDataTable;
use d2r_legacy::blit::{LegacyAspectMode, LegacyBlitPass, LegacyEmulation};
use d2r_legacy::cache::LegacyAssetCache;
use d2r_legacy::cof::{classic_dir_to_dcc, Cof, Component, CompositeActor};
use d2r_legacy::dc6::Dc6;
use d2r_legacy::dcc::Dcc;
use d2r_legacy::dt1::{
    parse_lvlprest_table, parse_lvltypes_table, select_lvltype_dt1s, Dt1Library, LvlPrestEntry,
    DT1_ANIM_FPS,
};
use d2r_legacy::missiles::{
    LegacyMissileSim, LegacyMissileSpriteCache, LegacyMissileTable, LegacySkillCastTable,
    SkillCastRequest,
};
use d2r_legacy::overlays::{
    LegacyOverlayResolver, LegacyPortalKind, LegacyPortalPhase, OverlayDrawCall,
};
use d2r_legacy::palette::{PalShift, Pl2};
use d2r_legacy::renderer::{
    iso_unproject, LegacyActor, LegacyActorSprite, LegacyBlendMode, LegacyLight, LegacyMissile,
    LegacyMissileSprite, LegacyOverlaySprite, LegacyRenderConfig, LegacyRenderer, LegacyTileMap,
    LegacyTileMapFrameParams, LegacyVideoOptions, LegacyViewport,
};
use d2r_legacy::tints::{
    dc6_to_dcc, resolve_corpse_animation, ClassicHeroClass, EquippedItem, HeroEquipmentResolver,
    LegacyColorTable, MonsterRank, ResolvedActorPlan, StateColorTable, UnitVisualState,
    UnitVisualTint,
};
use d2r_map::environment::{GameClock, TimeOfDay};
use d2r_map::generation::outdoor_official::out_room_dt1_mask;
use d2r_map::placement::MapPlan;

pub use action::LegacyAction;

use crate::attack::ModeTables;
use crate::equip::colour::{ColourItem, ColourTables};
use crate::world_frame::CastRates;
use crate::world_host::campfire::{self, EnvObjects};

mod overlays;
pub use overlays::{LegacyOverlayInput, LegacyOverlayTracker};

/// Classic hero animation mode mapped from client locomotion / cast / life state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LegacyHeroMode {
    TownNeutral,
    Neutral,
    Walk,
    Run,
    /// A1.
    Attack,
    /// A2.
    Attack2,
    Throw,
    Kick,
    Special1,
    Special2,
    Special3,
    Special4,
    Cast,
    Death,
    Dead,
}

impl LegacyHeroMode {
    pub const fn code(self) -> &'static str {
        match self {
            Self::TownNeutral => "tn",
            Self::Neutral => "nu",
            Self::Walk => "wl",
            Self::Run => "rn",
            Self::Attack => "a1",
            Self::Attack2 => "a2",
            Self::Throw => "th",
            Self::Kick => "kk",
            Self::Special1 => "s1",
            Self::Special2 => "s2",
            Self::Special3 => "s3",
            Self::Special4 => "s4",
            Self::Cast => "sc",
            Self::Death => "dt",
            Self::Dead => "dd",
        }
    }

    pub const fn is_alive(self) -> bool {
        !matches!(self, Self::Death | Self::Dead)
    }

    pub const fn is_looping(self) -> bool {
        matches!(
            self,
            Self::TownNeutral | Self::Neutral | Self::Walk | Self::Run
        )
    }
}

/// Live skill cast event driving classic 2D missile simulation and one-shot cast overlays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegacySkillCastEvent {
    /// `skills.txt` `*Id`.
    pub skill_id: u16,
    /// Caster world position in act subtiles.
    pub caster_subtile: [f32; 2],
    /// Target world position in act subtiles.
    pub target_subtile: [f32; 2],
    /// 1-based skill rank.
    pub skill_level: u16,
    /// Optional explicit 64-step facing direction (derived from target delta when `None`).
    pub dir64: Option<u8>,
    /// Deterministic seed for `1ofN` overlay variant selection.
    pub seed: u64,
}

/// Live local hero state supplied per frame by the client.
#[derive(Clone, Debug)]
pub struct LegacyHeroInput {
    /// Character class index (`0=am, 1=so, 2=ne, 3=pa, 4=ba, 5=dz, 6=ai, 7+=fallback`).
    pub class: u8,
    /// Server player unit ID (used for deterministic overlay seeds).
    pub player_id: u32,
    /// Hero world position in act subtiles.
    pub subtile: [f32; 2],
    /// Classic 64-step facing direction (`0 = South`, clockwise).
    pub dir64: u8,
    pub mode: LegacyHeroMode,
    /// Live equipped items with base codes, item color transforms, and ethereal flags.
    pub equipped: Vec<EquippedItem>,
    /// Optional explicit classic 3-char weapon class fallback when `equipped` is empty.
    pub weapon_class: String,
    /// Optional explicit component overrides fallback when `equipped` is empty.
    pub equipment: Vec<(Component, String)>,
    /// Confirmed active `states.txt` state IDs (auras, buffs, curses, shrines, tints).
    pub active_states: Vec<u32>,
    /// Animation speed modifier percent (`100` = base classic `AnimData.d2` rate).
    pub anim_rate_pct: u32,
    /// Elapsed animation time in seconds for the current mode.
    pub anim_time_s: f32,
    /// The COF frame of a running [`LegacyAction`] ([`LegacyAction::sample`]); None: `mode` plays by time.
    pub action_frame: Option<u16>,
}

/// Live monster, hireling, summon, boss, or town NPC state supplied per frame.
#[derive(Clone, Debug)]
pub struct LegacyMonsterInput {
    pub supplier_key: u64,
    /// `monstats.txt` `*hcIdx`.
    pub class_id: u32,
    /// Optional `monstats.txt` `Id` (e.g. `"fallen1"`, `"diablo"`, `"act2hire"`).
    pub monstats_id: Option<String>,
    /// World position in act subtiles.
    pub subtile: [f32; 2],
    /// Classic 64-step facing direction (`0 = South`, clockwise).
    pub dir64: u8,
    /// `monmode.txt` row (`0..=15`).
    pub mode: u8,
    /// Elapsed animation time in seconds for the current mode.
    pub anim_time_s: f32,
    /// Server-confirmed monster rank (`Normal`, `Champion`, `Unique`, `SuperUnique`, `Minion`).
    pub rank: MonsterRank,
    /// Optional `superuniques.txt` key (e.g. `"Bishibosh"`, `"Bonebreaker"`).
    pub superunique_key: Option<String>,
    /// Server unit ID (for elite color roll and deterministic seeds).
    pub unit_id: u32,
    /// Spawn name seed from `0xAC` (for elite color roll).
    pub name_seed: u16,
    /// True for Ghostly Champions (`Alpha50` translucency).
    pub ghostly: bool,
    /// Optional component DCC overrides from `0xAC` spawn selection (`""` hides a component).
    pub component_overrides: Vec<(Component, String)>,
    /// Confirmed active `states.txt` state IDs (auras, curses, cold, poison, fade).
    pub active_states: Vec<u32>,
    /// Server-confirmed frozen state (`monstaydeath` blue tint).
    pub frozen: bool,
    /// Server-confirmed fade/translucent state (`Alpha50`).
    pub faded: bool,
    /// Optional explicit `states.txt` `colorshift` or legacy `palshift.dat` fallback.
    pub color_shift: Option<u32>,
    /// True when hovered/targeted so classic `selected_unit_shift` highlights the sprite.
    pub selected: bool,
    pub is_npc: bool,
}

/// Live world object state supplied per frame.
#[derive(Clone, Debug)]
pub struct LegacyObjectInput {
    pub supplier_key: u64,
    /// `objects.txt` record index (`59` = Town Portal, `60` = Red Portal).
    pub objects_record: i32,
    /// World position in act subtiles.
    pub subtile: [f32; 2],
    /// Object mode (`0 = NU`, `1 = OP`, `2 = ON`, `3 = S1`).
    pub mode: u8,
    pub anim_time_s: f32,
    pub selected: bool,
}

/// Live ground item supplied per frame.
#[derive(Clone, Debug)]
pub struct LegacyGroundItemInput {
    pub supplier_key: u64,
    /// 3-character item type code (`weapons.txt` / `armor.txt` / `misc.txt`).
    pub code: String,
    pub subtile: [f32; 2],
    pub is_gold: bool,
    /// Optional wire item quality (`5 = Set`, `7 = Unique`).
    pub quality: Option<u8>,
    /// Optional table row index into `uniqueitems.txt` / `setitems.txt`.
    pub quality_row: Option<u32>,
    /// Optional explicit `colors.txt` transform color index (`0..=20`).
    pub transform_color: Option<u8>,
}

/// Live other-player unit supplied per frame.
#[derive(Clone, Debug)]
pub struct LegacyOtherPlayerInput {
    pub player_id: u32,
    pub class: u8,
    pub subtile: [f32; 2],
    pub dir64: u8,
    pub mode: LegacyHeroMode,
    /// Live equipped items with base codes, item color transforms, and ethereal flags.
    pub equipped: Vec<EquippedItem>,
    /// Confirmed active `states.txt` state IDs.
    pub active_states: Vec<u32>,
    /// Animation speed modifier percent (`100` = base classic `AnimData.d2` rate).
    pub anim_rate_pct: u32,
    pub anim_time_s: f32,
    /// The COF frame of a running [`LegacyAction`] ([`LegacyAction::sample`]); None: `mode` plays by time.
    pub action_frame: Option<u16>,
}

/// Server-revealed classic 2D missile or spell projectile supplied per frame.
#[derive(Clone, Debug)]
pub struct LegacyMissileInput {
    pub missile_id: u16,
    pub subtile: [f32; 2],
    pub dir64: u8,
    pub anim_time_s: f32,
    pub z_px: i32,
}

/// Complete per-frame live input to [`LegacyWorldView::render_and_present`].
#[derive(Clone, Debug)]
pub struct LegacyFrameInput {
    /// Active act index (`0..=4` for Acts I–V).
    pub act: u8,
    /// Game difficulty (`0 = Normal`, `1 = Nightmare`, `2 = Hell`).
    pub difficulty: u8,
    /// Confirmed current `levels.txt` Id (used for indoor/outdoor ambient darkness).
    pub level_id: Option<u16>,
    /// Camera center in act subtiles (includes any side-panel viewport shift).
    pub camera_subtile: [f32; 2],
    /// Global animation clock in seconds (drives DT1 lava/water, smooth roof fade, missiles, overlays).
    pub time_s: f32,
    pub hero: Option<LegacyHeroInput>,
    pub monsters: Vec<LegacyMonsterInput>,
    pub objects: Vec<LegacyObjectInput>,
    pub ground_items: Vec<LegacyGroundItemInput>,
    pub other_players: Vec<LegacyOtherPlayerInput>,
    /// Server-revealed projectiles (in addition to internally simulated skill casts).
    pub missiles: Vec<LegacyMissileInput>,
    /// Newly triggered skill cast events to inject into `LegacyMissileSim` and cast overlays.
    pub skill_casts: Vec<LegacySkillCastEvent>,
    /// Active unit overlays routed from the client's `OverlaySlots` tracker.
    pub overlays: Vec<LegacyOverlayInput>,
}

/// Screen-space interactive picking bounds and anchors produced by one Legacy frame.
#[derive(Clone, Debug)]
pub struct LegacyFrameOutput {
    pub viewport: LegacyViewport,
    pub unit_bounds: Vec<(u64, [f32; 4])>,
    pub unit_name_anchors: Vec<(u64, [f32; 2])>,
    pub object_bounds: Vec<(u64, [f32; 4])>,
    pub object_roots: Vec<(u64, [f32; 2])>,
    pub stash_root: Option<(u64, [f32; 2])>,
    pub item_bounds: Vec<(u64, [f32; 4])>,
    pub player_bounds: Vec<(u32, [f32; 4])>,
}

#[derive(Clone, Debug)]
struct ClassicLevelInfo {
    level_type: u32,
    #[allow(dead_code)]
    act: u8,
    #[allow(dead_code)]
    is_indoor: bool,
    ambient_light: u8,
}

/// Maps an `objects.txt` mode index (`0..=7`) to its 2-character classic COF/DCC mode code.
pub fn object_mode_code(mode: u8) -> &'static str {
    match mode {
        0 => "nu",
        1 => "op",
        2 => "on",
        3 => "s1",
        4 => "s2",
        5 => "s3",
        6 => "s4",
        7 => "s5",
        _ => "nu",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ClassicObjectMode {
    frame_delta: Option<u32>,
    cycle_anim: bool,
    start: usize,
    order_flag: u8,
    lit: Option<f32>,
}

impl Default for ClassicObjectMode {
    fn default() -> Self {
        Self {
            frame_delta: None,
            cycle_anim: true,
            start: 0,
            order_flag: 0,
            lit: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ClassicObjectDef {
    token: String,
    light_diameter: f32,
    light_rgb: [f32; 3],
    additive: bool,
    draw_under: u8,
    x_offset: i32,
    y_offset: i32,
    modes: [ClassicObjectMode; 8],
}

impl ClassicObjectDef {
    fn mode_def(&self, mode: u8) -> ClassicObjectMode {
        self.modes
            .get(usize::from(mode))
            .copied()
            .unwrap_or_default()
    }

    fn light_diameter_for_mode(&self, mode: u8) -> f32 {
        let m = self.mode_def(mode);
        let any_mode_lit = self.modes.iter().any(|md| md.lit.is_some_and(|v| v > 0.0));
        if any_mode_lit {
            m.lit.unwrap_or(0.0)
        } else {
            m.lit.filter(|&v| v > 0.0).unwrap_or(self.light_diameter)
        }
    }

    fn draw_under_for_mode(&self, mode: u8) -> bool {
        self.draw_under >= 2
            || (self.draw_under == 1 && mode >= 2)
            || self.mode_def(mode).order_flag == 1
    }
}

#[derive(Clone, Debug)]
enum CachedSprite {
    Dcc(Arc<Dcc>),
    Dc6(Arc<Dc6>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CompositeGeomKey {
    category: &'static str,
    token: String,
    mode: String,
    weapon_class: String,
    equip_sig: String,
    exact_only: bool,
}

#[derive(Clone, Debug)]
struct CachedComposite {
    actor: CompositeActor,
    loaded_mode: String,
    loaded_wc: String,
}

#[derive(Clone, Debug)]
struct PresetAmbientObject {
    subtile: [f32; 2],
    objects_record: i32,
    env_class: Option<&'static str>,
    base_mode: u8,
    token: String,
    additive: bool,
    x_offset: i32,
    y_offset: i32,
}

#[derive(Clone, Debug)]
struct ActiveCastOverlay {
    skill_id: u32,
    subtile: [f32; 2],
    dir64: u8,
    started_s: f32,
    seed: u64,
}

/// Adapter letting `ColourTables::load` read directly from active CASC [`GameFiles`].
struct GameFilesSource(&'static GameFiles);

impl AssetSource for GameFilesSource {
    fn read(&mut self, original_path: &str) -> d2r_assets::Result<AssetBytes> {
        let bytes = self.0.read(original_path)?;
        Ok(AssetBytes::new(original_path, bytes))
    }

    fn game_files_session(&self) -> Option<&'static GameFiles> {
        Some(self.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ClassicQualityItemDef {
    flippyfile: Option<String>,
    inv_transform: Option<u8>,
    chr_transform: Option<u8>,
}

struct ClassicTables {
    levels: HashMap<u16, ClassicLevelInfo>,
    levels_by_name: HashMap<String, u16>,
    lvltypes: HashMap<u32, [Option<String>; 32]>,
    lvlprest: HashMap<u32, LvlPrestEntry>,
    objects: HashMap<i32, ClassicObjectDef>,
    item_flippies: HashMap<String, String>,
    unique_items: HashMap<u32, ClassicQualityItemDef>,
    set_items: HashMap<u32, ClassicQualityItemDef>,
}

impl ClassicTables {
    fn load(gf: &GameFiles, colors: &LegacyColorTable) -> Self {
        let mut levels = HashMap::new();
        let mut levels_by_name = HashMap::new();
        if let Ok(bytes) = gf.read("data/global/excel/levels.txt") {
            let text = String::from_utf8_lossy(&bytes);
            let mut lines = text.lines();
            if let Some(hdr) = lines.next() {
                let cols: Vec<&str> = hdr.split('\t').collect();
                let find = |name: &str| cols.iter().position(|h| h.eq_ignore_ascii_case(name));
                let id_c = find("Id");
                let name_c = find("LevelName");
                let ltype_c = find("LevelType");
                let act_c = find("Act");
                let drlg_c = find("DrlgType");
                let rain_c = find("Rain");
                let intensity_c = find("Intensity");
                for line in lines {
                    let row: Vec<&str> = line.split('\t').collect();
                    let Some(id) = id_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u16>().ok())
                    else {
                        continue;
                    };
                    let level_type = ltype_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .unwrap_or(1);
                    let act = act_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u8>().ok())
                        .unwrap_or(0);
                    let drlg_type = drlg_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u8>().ok())
                        .unwrap_or(1);
                    let rain = rain_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u8>().ok())
                        .unwrap_or(0);
                    let intensity = intensity_c
                        .and_then(|c| row.get(c))
                        .and_then(|s| s.trim().parse::<u8>().ok())
                        .unwrap_or(0);
                    let is_town = matches!(id, 1 | 40 | 75 | 103 | 109);
                    let is_indoor = !is_town && (drlg_type == 1 || (rain == 0 && intensity < 120));
                    let ambient_light = if is_town {
                        27
                    } else if is_indoor {
                        12
                    } else {
                        28
                    };
                    if let Some(name) = name_c.and_then(|c| row.get(c)).map(|s| s.trim()) {
                        if !name.is_empty() {
                            levels_by_name.insert(name.to_owned(), id);
                        }
                    }
                    levels.insert(
                        id,
                        ClassicLevelInfo {
                            level_type,
                            act,
                            is_indoor,
                            ambient_light,
                        },
                    );
                }
            }
        }

        let lvltypes = gf
            .read("data/global/excel/lvltypes.txt")
            .map(|b| parse_lvltypes_table(&b))
            .unwrap_or_default();
        let lvlprest = gf
            .read("data/global/excel/lvlprest.txt")
            .map(|b| parse_lvlprest_table(&b))
            .unwrap_or_default();

        // Parse objects.txt (compiled record index -> Token, per-mode animation/lighting/draw-order).
        let objects = gf
            .read("data/global/excel/objects.txt")
            .map(|b| parse_objects_table(&String::from_utf8_lossy(&b)))
            .unwrap_or_default();

        // Parse weapons.txt, armor.txt, misc.txt (code -> flippyfile) for ground item DC6 sprites.
        let mut item_flippies = HashMap::new();
        for table_path in [
            "data/global/excel/weapons.txt",
            "data/global/excel/armor.txt",
            "data/global/excel/misc.txt",
        ] {
            if let Ok(bytes) = gf.read(table_path) {
                let text = String::from_utf8_lossy(&bytes);
                let mut lines = text.lines();
                if let Some(hdr) = lines.next() {
                    let cols: Vec<&str> = hdr.split('\t').collect();
                    let find = |name: &str| cols.iter().position(|h| h.eq_ignore_ascii_case(name));
                    let code_c = find("code");
                    let flip_c = find("flippyfile");
                    for line in lines {
                        let row: Vec<&str> = line.split('\t').collect();
                        let Some(code) = code_c
                            .and_then(|c| row.get(c))
                            .map(|s| s.trim().to_ascii_lowercase())
                        else {
                            continue;
                        };
                        let Some(flip) = flip_c
                            .and_then(|c| row.get(c))
                            .map(|s| s.trim().to_ascii_lowercase())
                        else {
                            continue;
                        };
                        if !code.is_empty() && !flip.is_empty() && flip != "0" {
                            item_flippies.insert(code, flip);
                        }
                    }
                }
            }
        }

        let unique_items = gf
            .read("data/global/excel/uniqueitems.txt")
            .map(|b| parse_quality_items_table(&String::from_utf8_lossy(&b), colors))
            .unwrap_or_default();
        let set_items = gf
            .read("data/global/excel/setitems.txt")
            .map(|b| parse_quality_items_table(&String::from_utf8_lossy(&b), colors))
            .unwrap_or_default();

        Self {
            levels,
            levels_by_name,
            lvltypes,
            lvlprest,
            objects,
            item_flippies,
            unique_items,
            set_items,
        }
    }
}

fn parse_quality_items_table(
    text: &str,
    colors: &LegacyColorTable,
) -> HashMap<u32, ClassicQualityItemDef> {
    let mut out = HashMap::new();
    let mut lines = text.lines();
    let Some(hdr) = lines.next() else {
        return out;
    };
    let cols: Vec<&str> = hdr.split('\t').collect();
    let find = |name: &str| cols.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let id_c = find("*ID").or_else(|| find("Id"));
    let index_c = find("index");
    let flip_c = find("flippyfile");
    let inv_c = find("invtransform");
    let chr_c = find("chrtransform");

    let mut seq_id = 0u32;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let row: Vec<&str> = line.split('\t').collect();
        let is_expansion = index_c
            .and_then(|c| row.get(c))
            .or_else(|| row.first())
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("Expansion"));
        if is_expansion {
            continue;
        }
        let id = id_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(seq_id);

        let flippyfile = flip_c
            .and_then(|c| row.get(c))
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "0");
        let inv_transform = inv_c
            .and_then(|c| row.get(c))
            .and_then(|s| colors.color_index(s));
        let chr_transform = chr_c
            .and_then(|c| row.get(c))
            .and_then(|s| colors.color_index(s));

        if flippyfile.is_some() || inv_transform.is_some() || chr_transform.is_some() {
            out.insert(
                id,
                ClassicQualityItemDef {
                    flippyfile,
                    inv_transform,
                    chr_transform,
                },
            );
        }
        seq_id += 1;
    }

    out
}

fn parse_objects_table(text: &str) -> HashMap<i32, ClassicObjectDef> {
    let mut objects = HashMap::new();
    let mut lines = text.lines();
    let Some(hdr) = lines.next() else {
        return objects;
    };
    let cols: Vec<&str> = hdr.split('\t').collect();
    let find = |name: &str| cols.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let id_c = find("*ID").or_else(|| find("Id"));
    let class_c = find("Class");
    let name_c = find("Name");
    let token_c = find("Token");
    let light_d_c = find("LightDiameter");
    let light_r_c = find("Red").or_else(|| find("LightR"));
    let light_g_c = find("Green").or_else(|| find("LightG"));
    let light_b_c = find("Blue").or_else(|| find("LightB"));
    let trans_c = find("Trans");
    let draw_under_c = find("DrawUnder");
    let xoff_c = find("Xoffset");
    let yoff_c = find("Yoffset");

    let frame_delta_c: [Option<usize>; 8] =
        std::array::from_fn(|m| find(&format!("FrameDelta{m}")));
    let cycle_anim_c: [Option<usize>; 8] =
        std::array::from_fn(|m| find(&format!("CycleAnim{m}")));
    let start_c: [Option<usize>; 8] = std::array::from_fn(|m| find(&format!("Start{m}")));
    let order_flag_c: [Option<usize>; 8] =
        std::array::from_fn(|m| find(&format!("OrderFlag{m}")));
    let lit_c: [Option<usize>; 8] = std::array::from_fn(|m| find(&format!("Lit{m}")));

    let mut seq_idx = 0i32;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let row: Vec<&str> = line.split('\t').collect();
        let is_expansion_sep = class_c
            .and_then(|c| row.get(c))
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("Expansion"))
            || name_c
                .and_then(|c| row.get(c))
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("Expansion"));
        if is_expansion_sep {
            continue;
        }
        let record_idx = id_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(seq_idx);

        let token = token_c
            .and_then(|c| row.get(c))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let light_diameter = light_d_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let lr = light_r_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let lg = light_g_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let lb = light_b_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let light_rgb = if lr > 0.0 || lg > 0.0 || lb > 0.0 {
            [
                (lr / 255.0).clamp(0.0, 1.0),
                (lg / 255.0).clamp(0.0, 1.0),
                (lb / 255.0).clamp(0.0, 1.0),
            ]
        } else if matches!(
            token.as_str(),
            "fl" | "fc" | "bf" | "br" | "to" | "rb" | "t1" | "t2" | "fx" | "fy" | "fz" | "fb" | "jt"
        ) {
            [1.0, 0.78, 0.45]
        } else {
            [1.0, 1.0, 1.0]
        };
        let trans = trans_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0);
        let additive = trans == 1 || matches!(token.as_str(), "fl" | "fc" | "bf" | "tp" | "pp");
        let draw_under = draw_under_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0);
        let x_offset = xoff_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(0);
        let y_offset = yoff_c
            .and_then(|c| row.get(c))
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(0);

        let modes = std::array::from_fn(|m| {
            let frame_delta = frame_delta_c[m]
                .and_then(|c| row.get(c))
                .and_then(|s| s.trim().parse::<u32>().ok());
            let cycle_anim = cycle_anim_c[m]
                .and_then(|c| row.get(c))
                .and_then(|s| s.trim().parse::<u8>().ok())
                .map_or(true, |v| v != 0);
            let start = start_c[m]
                .and_then(|c| row.get(c))
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let order_flag = order_flag_c[m]
                .and_then(|c| row.get(c))
                .and_then(|s| s.trim().parse::<u8>().ok())
                .unwrap_or(0);
            let lit = lit_c[m]
                .and_then(|c| row.get(c))
                .and_then(|s| s.trim().parse::<f32>().ok());
            ClassicObjectMode {
                frame_delta,
                cycle_anim,
                start,
                order_flag,
                lit,
            }
        });

        objects.insert(
            record_idx,
            ClassicObjectDef {
                token,
                light_diameter,
                light_rgb,
                additive,
                draw_under,
                x_offset,
                y_offset,
                modes,
            },
        );
        seq_idx += 1;
    }

    objects
}

fn advance_object_frame(
    mode_def: ClassicObjectMode,
    anim_time_s: f32,
    fallback_fps: f32,
    fpd: usize,
) -> usize {
    let fpd = fpd.max(1);
    let start = mode_def.start.min(fpd - 1);
    let fps = match mode_def.frame_delta {
        Some(0) => 0.0,
        Some(delta) => 25.0 * (delta as f32) / 256.0,
        None => fallback_fps,
    };
    if fps <= 0.0 {
        return start;
    }
    let step = (anim_time_s.max(0.0) * fps) as usize;
    if mode_def.cycle_anim {
        (start + step) % fpd
    } else {
        (start + step).min(fpd - 1)
    }
}

fn apply_pixel_offset(subtile: [f32; 2], x_offset: i32, y_offset: i32) -> (f32, f32) {
    if x_offset == 0 && y_offset == 0 {
        return (subtile[0], subtile[1]);
    }
    let (dx, dy) = iso_unproject(x_offset as f32, y_offset as f32);
    (subtile[0] + dx, subtile[1] + dy)
}

fn resolve_anim_timing_from(anim_data: &AnimDataTable, cof_key: &str, cof: &Cof) -> (f32, usize) {
    let cof_fpd = cof.frames_per_direction.max(1);
    if let Some(rec) = anim_data.get(cof_key) {
        let fps = rec.fps();
        if fps > 0.0 {
            let fpd = if rec.frames_per_dir > 0 {
                (rec.frames_per_dir as usize).min(cof_fpd)
            } else {
                cof_fpd
            };
            return (fps, fpd);
        }
    }
    (cof.fps(), cof_fpd)
}

fn parse_clock_start(raw: Option<&str>) -> Option<(TimeOfDay, f64)> {
    let v = raw?;
    let (t, f) = v.trim().split_once(',')?;
    Some((
        TimeOfDay::parse(t.trim()).ok()?,
        f.trim().parse::<f64>().ok().filter(|x| x.is_finite())?,
    ))
}

fn clock_start_from_env() -> Option<(TimeOfDay, f64)> {
    parse_clock_start(std::env::var("D2R_CLOCK_START").ok().as_deref())
}

fn env_effect_class(class: Option<&str>, token: &str) -> Option<&'static str> {
    if let Some(c) = class {
        if let Some(&(env_cls, _, _)) = campfire::ENV_EFFECT_OBJECTS
            .iter()
            .find(|&&(env_cls, _, _)| env_cls.eq_ignore_ascii_case(c))
        {
            return Some(env_cls);
        }
    }
    if token == "rb" {
        return Some("RogueBonfire");
    }
    None
}

fn is_preset_ambient_token(token: &str) -> bool {
    matches!(
        token,
        "rb" | "fl" | "fc" | "bf" | "br" | "to" | "t1" | "t2" | "fx" | "fy" | "fz" | "fb" | "jt"
    )
}

fn preset_ambient_base_mode(token: &str, obj_def: &ClassicObjectDef) -> u8 {
    // InitFn 8 torches/braziers and InitFn 22 fires spawn Opened (mode 2) when Lit0 is zero.
    if matches!(token, "to" | "br" | "fb" | "jt" | "fx" | "fy" | "fz")
        && obj_def.light_diameter_for_mode(0) <= 0.0
        && obj_def.light_diameter_for_mode(2) > 0.0
    {
        2
    } else {
        0
    }
}

fn resolve_ambient_object_mode(
    env_class: Option<&str>,
    base_mode: u8,
    env_objects: &EnvObjects,
) -> u8 {
    if let Some(cls) = env_class {
        if let Some(m) = env_objects.mode(cls) {
            return m as u8;
        }
    }
    base_mode
}

fn advance_env_clock(clock: &mut GameClock, env_objects: &mut EnvObjects, dt: f64) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }
    let mut rem = dt.min(86_400.0);
    while rem > 0.0 {
        let step = rem.min(1.0);
        clock.advance(step);
        let _ = env_objects.step(clock, step);
        rem -= step;
    }
}

/// Resolves the classic 2-character hero class token (`am`, `so`, `ne`, `pa`, `ba`, `dz`, `ai`).
/// Classes without classic COF assets (such as Warlock) gracefully map to `ne`.
pub fn hero_class_token(class: u8) -> &'static str {
    ClassicHeroClass::from_class_id(class)
        .unwrap_or(ClassicHeroClass::Necromancer)
        .token()
}

/// Resolves default classic weapon class and starting equipment codes for a hero class.
pub fn hero_default_weapon(class: u8) -> (&'static str, &'static [(Component, &'static str)]) {
    match class {
        1 => ("stf", &[(Component::Rh, "sst")]),
        3 => ("1hs", &[(Component::Rh, "ssd"), (Component::Sh, "buc")]),
        4 => ("1hs", &[(Component::Rh, "hax")]),
        _ => ("hth", &[]),
    }
}

/// Maps `monmode.txt` row (`0..=15`) to its 2-character classic COF mode code.
pub fn monmode_code(mode: u8) -> &'static str {
    match mode {
        0 => "dt",
        1 => "nu",
        2 => "wl",
        3 => "gh",
        4 => "a1",
        5 => "a2",
        6 => "bl",
        7 => "sc",
        8 => "s1",
        9 => "s2",
        10 => "s3",
        11 => "s4",
        12 => "dd",
        13 => "kb",
        14 => "sq",
        15 => "rn",
        _ => "nu",
    }
}

/// Resolves a classic portal kind from `objects.txt` record index or object token.
pub fn portal_kind_for_object(objects_record: i32, token: &str) -> Option<LegacyPortalKind> {
    match objects_record {
        59 => Some(LegacyPortalKind::TownPortal),
        60 => Some(LegacyPortalKind::RedPortal),
        _ if token.eq_ignore_ascii_case("tp") => Some(LegacyPortalKind::TownPortal),
        _ if token.eq_ignore_ascii_case("pp") => Some(LegacyPortalKind::RedPortal),
        _ => None,
    }
}

/// Maps a live server object mode (`0 = NU`, `1 = OP`, `2 = ON`, `3 = S1`) to a [`LegacyPortalPhase`].
pub fn portal_phase_for_mode(mode: u8) -> LegacyPortalPhase {
    match mode {
        1 => LegacyPortalPhase::Opening,
        3 => LegacyPortalPhase::Closing,
        _ => LegacyPortalPhase::Open,
    }
}

/// Builds combined monster [`UnitVisualState`] flags from live `states.txt` IDs and explicit
/// server-confirmed unit flags (`frozen`, `faded`, `color_shift`).
pub fn monster_visual_states(
    state_colors: &StateColorTable,
    active_states: &[u32],
    frozen: bool,
    faded: bool,
    color_shift: Option<u32>,
    alive: bool,
) -> Vec<UnitVisualState> {
    let mut out = Vec::new();
    if frozen {
        out.push(UnitVisualState::Frozen);
    }
    if faded && alive {
        out.push(UnitVisualState::Fade);
    }
    if alive && active_states.iter().any(|&id| matches!(id, 119 | 159)) && !faded {
        out.push(UnitVisualState::Fade);
    }
    if let Some(entry) = state_colors.winning_body_state(active_states, alive) {
        if entry.color_shift > 0 {
            out.push(UnitVisualState::CustomShift {
                colorshift: entry.color_shift,
                blend: None,
            });
        }
    } else if let Some(shift) = color_shift {
        if (1..=128).contains(&shift) && (alive || shift == u32::from(d2r_legacy::tints::PL2_SHIFT_COLD)) {
            out.push(UnitVisualState::CustomShift {
                colorshift: shift as u8,
                blend: None,
            });
        }
    }
    out
}

/// Live classic Diablo II 2D world renderer and GPU presentation owner.
pub struct LegacyWorldView {
    gamefiles: &'static GameFiles,
    cache: Arc<LegacyAssetCache>,
    tables: ClassicTables,
    anim_data: AnimDataTable,
    color_table: LegacyColorTable,
    state_colors: StateColorTable,
    equip_resolver: HeroEquipmentResolver,
    colour_tables: Option<ColourTables>,
    overlay_resolver: Option<LegacyOverlayResolver>,
    missile_table: LegacyMissileTable,
    skill_cast_table: LegacySkillCastTable,
    missile_sim: LegacyMissileSim,
    missile_sprites: LegacyMissileSpriteCache,
    active_cast_overlays: Vec<ActiveCastOverlay>,
    /// The skills.txt modes and AnimData rates of player actions. The HD host shares its copy only once it draws a
    /// frame, which it never does when the client starts in Legacy mode, so this view reads its own.
    mode_tables: Option<Arc<ModeTables>>,
    last_sim_time_s: Option<f32>,
    warlock_notice_logged: bool,
    dt1_libraries: HashMap<(u32, u32), Arc<Dt1Library>>,
    composites: HashMap<CompositeGeomKey, Option<CachedComposite>>,
    palshifts: HashMap<String, Option<Arc<PalShift>>>,
    sprites: HashMap<String, Option<CachedSprite>>,
    tile_map: LegacyTileMap,
    preset_lights: Vec<LegacyLight>,
    preset_ambient_objects: Vec<PresetAmbientObject>,
    env_clock: GameClock,
    env_objects: EnvObjects,
    loaded_plan_id: usize,
    loaded_act: Option<u8>,
    pl2: Option<Arc<Pl2>>,
    pl2_generation: u64,
    renderer: LegacyRenderer,
    emulation: LegacyEmulation,
    aspect: LegacyAspectMode,
    blit: Option<(wgpu::TextureFormat, LegacyBlitPass)>,
    last_viewport: Option<LegacyViewport>,
}

impl LegacyWorldView {
    /// Initializes a live legacy world view backed by the active installed D2R `GameFiles`.
    pub fn open(options: &LegacyVideoOptions) -> Result<Self, String> {
        let gf = gamefiles::active()
            .or_else(|| gamefiles::init_from_env().ok().flatten())
            .ok_or_else(|| "D2R game files are not initialized for legacy 2D rendering".to_owned())?;
        let cache = Arc::new(LegacyAssetCache::new());
        let color_table = LegacyColorTable::load_from_gamefiles(&cache, gf)
            .unwrap_or_else(|_| LegacyColorTable::synthetic());
        let tables = ClassicTables::load(gf, &color_table);
        let anim_data = AnimDataTable::load_from_gamefiles(gf).unwrap_or_default();
        let state_colors = StateColorTable::load_from_gamefiles(gf).unwrap_or_default();
        let equip_resolver = HeroEquipmentResolver::load_from_gamefiles(gf).unwrap_or_default();
        let mut gf_src = GameFilesSource(gf);
        let colour_tables = ColourTables::load(&mut gf_src).ok();
        let overlay_resolver =
            LegacyOverlayResolver::from_game_files_with_cache(gf, Arc::clone(&cache)).ok();
        let missile_table = LegacyMissileTable::from_game_files(gf).unwrap_or_default();
        let skill_cast_table = LegacySkillCastTable::from_game_files(gf).unwrap_or_default();
        let missile_sprites = LegacyMissileSpriteCache::with_asset_cache(Arc::clone(&cache));
        let mode_tables = crate::attack::shared_mode_tables().or_else(|| {
            ModeTables::read(|path| {
                gf_src.read(path).map(|b| b.bytes().to_vec()).map_err(|e| format!("{path}: {e}"))
            })
            .map(Arc::new)
            .inspect_err(|e| eprintln!("d2r-legacy: no player action tables ({e}); player actions are not posed"))
            .ok()
        });

        let config = LegacyRenderConfig::from_options(options);
        let clamped = options.clone().clamped();
        let emulation = LegacyEmulation::from_option_str(&clamped.emulation);
        let aspect = aspect_from_env();
        let clock_start = clock_start_from_env();
        let env_clock = campfire::start_clock(clock_start);
        let env_objects = EnvObjects::new(clock_start);
        Ok(Self {
            gamefiles: gf,
            cache,
            tables,
            anim_data,
            color_table,
            state_colors,
            equip_resolver,
            colour_tables,
            overlay_resolver,
            missile_table,
            skill_cast_table,
            missile_sim: LegacyMissileSim::default(),
            missile_sprites,
            active_cast_overlays: Vec::new(),
            mode_tables,
            last_sim_time_s: None,
            warlock_notice_logged: false,
            dt1_libraries: HashMap::new(),
            composites: HashMap::new(),
            palshifts: HashMap::new(),
            sprites: HashMap::new(),
            tile_map: LegacyTileMap::new(),
            preset_lights: Vec::new(),
            preset_ambient_objects: Vec::new(),
            env_clock,
            env_objects,
            loaded_plan_id: 0,
            loaded_act: None,
            pl2: None,
            pl2_generation: 0,
            renderer: LegacyRenderer::new(config),
            emulation,
            aspect,
            blit: None,
            last_viewport: None,
        })
    }

    /// Applies updated `LegacyVideoOptions` live on the next frame with zero reload.
    pub fn apply_options(&mut self, options: &LegacyVideoOptions) {
        let clamped = options.clone().clamped();
        let cfg = LegacyRenderConfig::from_options(&clamped);
        self.renderer.set_config(cfg);
        self.emulation = LegacyEmulation::from_option_str(&clamped.emulation);
        self.aspect = aspect_from_env();
    }

    /// Resets transient simulation state (active missiles, cast overlays, roof fade) on world reset.
    pub fn reset_simulation(&mut self) {
        self.missile_sim.clear();
        self.active_cast_overlays.clear();
        self.last_sim_time_s = None;
        self.renderer.reset_roof_fade();
    }

    /// Resolves a worn [`ColourItem`] into its classic `colors.txt` code (e.g. `"cblu"`, `"cred"`),
    /// matching unique, set, magic/rare affix, socketed gem, and state color rules.
    pub fn resolve_worn_color_code(&self, item: &ColourItem) -> Option<String> {
        let tables = self.colour_tables.as_ref()?;
        let (_class, color_idx, _step) = tables.selector(item)?;
        self.color_table
            .color_code(color_idx as u8)
            .map(str::to_owned)
            .or_else(|| Some(color_idx.to_string()))
    }

    /// Returns the most recently presented [`LegacyViewport`] for interactive 2D cursor picking.
    pub fn last_viewport(&self) -> Option<LegacyViewport> {
        self.last_viewport
    }

    /// Computes a [`LegacyViewport`] for the active classic resolution and given swapchain extent.
    pub fn viewport_for(&self, dst_size: (u32, u32), camera_subtile: [f32; 2]) -> LegacyViewport {
        let src_size = self.renderer.config().resolution.dimensions();
        LegacyViewport::new(
            src_size,
            dst_size,
            self.aspect,
            (camera_subtile[0], camera_subtile[1]),
        )
    }

    /// Resolves a skill id to its primary classic missile id from `skills.txt` / `missiles.txt`.
    pub fn missile_for_skill(&self, skill_id: u16) -> Option<u16> {
        let skill = self.skill_cast_table.get_by_id(skill_id)?;
        let name = skill.primary_missile_name()?;
        self.missile_table.id_by_name(name)
    }

    /// Injects a live skill cast into `LegacyMissileSim` and queues its one-shot cast overlay.
    pub fn cast_skill(&mut self, event: LegacySkillCastEvent, now_s: f32) {
        self.missile_sim.cast_skill(
            &self.skill_cast_table,
            &self.missile_table,
            SkillCastRequest {
                skill_id: event.skill_id,
                caster_subtile: event.caster_subtile,
                target_subtile: event.target_subtile,
                skill_level: event.skill_level.max(1),
                dir64: event.dir64,
            },
        );
        let dir64 = event.dir64.unwrap_or_else(|| {
            d2r_legacy::cof::delta_to_dir64(
                event.target_subtile[0] - event.caster_subtile[0],
                event.target_subtile[1] - event.caster_subtile[1],
            )
        });
        self.active_cast_overlays.push(ActiveCastOverlay {
            skill_id: u32::from(event.skill_id),
            subtile: event.caster_subtile,
            dir64,
            started_s: now_s,
            seed: event.seed,
        });
        if self.active_cast_overlays.len() > 64 {
            self.active_cast_overlays.remove(0);
        }
    }

    /// Number of tiles currently indexed in the spatially-chunked tile map.
    pub fn loaded_tile_count(&self) -> usize {
        self.tile_map.tile_count()
    }

    /// Number of active simulated missiles currently alive in `LegacyMissileSim`.
    pub fn active_missile_count(&self) -> usize {
        self.missile_sim.active_count()
    }

    /// Computes the playback duration in seconds for a classic `overlay.txt` id, if its sprite exists.
    pub fn overlay_duration_s(&mut self, overlay_id: u32) -> Option<f32> {
        let resolver = self.overlay_resolver.as_ref()?;
        let def = resolver.overlays().by_id(overlay_id)?;
        let sprite = resolver.load_overlay_sprite(self.gamefiles, def).ok()??;
        let fpd = sprite.frames_per_direction().max(1);
        let fps = def.fps();
        (fps > 0.0).then_some(fpd as f32 / fps)
    }

    /// Current indoor roof cluster opacity (`0.0` = hidden, `1.0` = opaque).
    pub fn roof_fade_alpha(&self) -> f32 {
        self.renderer.roof_fade_alpha()
    }

    /// Ensures the active act palette (`act1..act5/pal.pl2`) is loaded and cached.
    fn ensure_act_palette(&mut self, act: u8) -> Result<Arc<Pl2>, String> {
        let act_clamped = act.min(4);
        if self.loaded_act == Some(act_clamped) {
            if let Some(pl2) = &self.pl2 {
                return Ok(Arc::clone(pl2));
            }
        }
        let path = format!("data/global/palette/act{}/pal.pl2", act_clamped + 1);
        let pl2 = self
            .cache
            .load_pl2(self.gamefiles, &path)
            .map_err(|e| format!("legacy palette {path}: {e}"))?;
        self.loaded_act = Some(act_clamped);
        self.pl2 = Some(Arc::clone(&pl2));
        self.pl2_generation = self.pl2_generation.wrapping_add(1).max(1);
        Ok(pl2)
    }

    fn load_palshift_cached(&mut self, path: &str) -> Option<Arc<PalShift>> {
        let key = path.to_ascii_lowercase();
        if let Some(existing) = self.palshifts.get(&key) {
            return existing.clone();
        }
        let loaded = if self.cache.is_known_missing(&key) {
            None
        } else if !self.gamefiles.contains(&key) {
            self.cache.mark_missing(&key);
            None
        } else {
            self.cache.load_palshift(self.gamefiles, &key).ok()
        };
        self.palshifts.insert(key, loaded.clone());
        loaded
    }

    fn dt1_library(&mut self, level_type: u32, dt1_mask: u32) -> Arc<Dt1Library> {
        let key = (level_type, dt1_mask);
        if let Some(lib) = self.dt1_libraries.get(&key) {
            return Arc::clone(lib);
        }
        let mut lib = Dt1Library::new();
        let mut paths = select_lvltype_dt1s(&self.tables.lvltypes, level_type, dt1_mask);
        if paths.is_empty() && dt1_mask != 0 {
            paths = select_lvltype_dt1s(&self.tables.lvltypes, level_type, 0);
        }
        for path in paths {
            if self.cache.is_known_missing(&path) {
                continue;
            }
            if !self.gamefiles.contains(&path) {
                self.cache.mark_missing(&path);
                continue;
            }
            if let Ok(dt1) = self.cache.load_dt1(self.gamefiles, &path) {
                lib.add_dt1(dt1);
            }
        }
        let arc = Arc::new(lib);
        self.dt1_libraries.insert(key, Arc::clone(&arc));
        arc
    }

    /// Syncs the spatially-chunked tile map against the engine's currently open `MapPlan`.
    pub fn sync_active_plan(&mut self) {
        let pid = crate::world_host::generated::plan_id();
        if pid == 0 || pid == self.loaded_plan_id {
            return;
        }
        let plan_opt = crate::world_host::generated::with_plan(|plan| plan.clone());
        let plan_levels = crate::world_host::generated::plan_levels();
        if let Some(plan) = plan_opt {
            self.load_map_plan(&plan, plan_levels);
            self.loaded_plan_id = pid;
        }
    }

    /// Loads every preset DS1 room and wilderness outdoor room of `plan` into the spatial chunk
    /// store at exact act tile coordinates, indexing animated DT1 tile sequences automatically.
    pub fn load_map_plan(&mut self, plan: &MapPlan, plan_levels: &[(String, [i64; 4])]) {
        let t0 = std::time::Instant::now();
        self.tile_map.clear();
        self.preset_lights.clear();
        self.preset_ambient_objects.clear();
        self.renderer.reset_roof_fade();

        let origin = plan.origin_tiles;
        let default_ltype = plan
            .level_type
            .map(|v| v.max(1) as u32)
            .or_else(|| self.tables.levels.get(&plan.level).map(|l| l.level_type))
            .unwrap_or(1);
        let base_seed = u64::from(plan.map_seed.unwrap_or(plan.seed));

        let level_rects: Vec<([i64; 4], u32)> = plan_levels
            .iter()
            .filter_map(|(name, r)| {
                let lid = *self.tables.levels_by_name.get(name)?;
                let info = self.tables.levels.get(&lid)?;
                Some((*r, info.level_type))
            })
            .collect();
        let level_type_at = |plan_tx: i32, plan_ty: i32| -> u32 {
            for &(r, lt) in &level_rects {
                if (plan_tx as i64) >= r[0]
                    && (plan_tx as i64) < r[0] + r[2]
                    && (plan_ty as i64) >= r[1]
                    && (plan_ty as i64) < r[1] + r[3]
                {
                    return lt;
                }
            }
            default_ltype
        };

        // 1. Preset DS1 pieces (towns, shrines, waypoints, quest areas, mazes).
        for (piece_idx, piece) in plan.pieces.iter().enumerate() {
            let def = u32::from(piece.def);
            let Some(entry) = self.tables.lvlprest.get(&def).cloned() else {
                continue;
            };
            let Some(ds1_path) = entry
                .files
                .get(usize::from(piece.file))
                .and_then(|o| o.clone())
            else {
                continue;
            };
            if self.cache.is_known_missing(&ds1_path) {
                continue;
            }
            if !self.gamefiles.contains(&ds1_path) {
                self.cache.mark_missing(&ds1_path);
                continue;
            }
            let Ok(room) = self.cache.load_ds1(self.gamefiles, &ds1_path) else {
                continue;
            };
            let [px, py] = piece.tile_origin();
            let ltype = piece
                .level_type
                .map(|v| v.max(1) as u32)
                .or_else(|| {
                    piece
                        .level_id
                        .and_then(|id| self.tables.levels.get(&id))
                        .map(|info| info.level_type)
                })
                .unwrap_or_else(|| level_type_at(px, py));
            let lib = self.dt1_library(ltype, entry.dt1_mask);
            let seed = base_seed ^ (piece_idx as u64).wrapping_mul(0x9E37_79B9);
            self.tile_map.add_ds1_room_with_kill_edge(
                &room,
                &lib,
                origin[0] + px,
                origin[1] + py,
                seed,
                entry.kill_edge,
            );
        }

        // 2. Wilderness / outdoor rooms (8x8 owned tiles inside 9x9 grids).
        for (ri, room) in plan.wild.rooms.iter().enumerate() {
            if room.floor.len() != 81 || room.wall.len() != 81 || room.tile_type.len() != 81 {
                continue;
            }
            let plan_ox = room.x * 8;
            let plan_oy = room.y * 8;
            let ltype = level_type_at(plan_ox, plan_oy);
            let dt1_mask = room
                .dt1_mask
                .unwrap_or_else(|| out_room_dt1_mask(ltype as i32));
            let lib = self.dt1_library(ltype, dt1_mask);
            let seed = base_seed
                ^ u64::from(room.init_seed)
                ^ (ri as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);

            for z in 0..8usize {
                for x in 0..8usize {
                    let idx = z * 9 + x;
                    let act_tx = origin[0] + plan_ox + x as i32;
                    let act_ty = origin[1] + plan_oy + z as i32;
                    let floor_word = room.floor[idx];
                    if (floor_word & 2) != 0 {
                        self.tile_map
                            .add_packed_tile(act_tx, act_ty, 0, floor_word, &lib, seed);
                    }
                    let wall_word = room.wall[idx];
                    if (wall_word & 0xFF) != 0 {
                        let ori = room.tile_type[idx] as i32;
                        if ori != 0 {
                            self.tile_map
                                .add_packed_tile(act_tx, act_ty, ori, wall_word, &lib, seed);
                        }
                    }
                }
            }
        }

        // 3. Static preset colored lights & ambient town flames/braziers from DS1 preset units.
        for unit in &plan.preset_units {
            if unit.unit_type != 2 {
                continue;
            }
            let Some(rec) = unit.objects_record else {
                continue;
            };
            let Some(obj_def) = self.tables.objects.get(&rec) else {
                continue;
            };
            let act_sx = (origin[0] * 5 + unit.subtile[0]) as f32;
            let act_sy = (origin[1] * 5 + unit.subtile[1]) as f32;
            let env_class = env_effect_class(unit.class.as_deref(), &obj_def.token);
            if env_class.is_some() || is_preset_ambient_token(&obj_def.token) {
                let base_mode = preset_ambient_base_mode(&obj_def.token, obj_def);
                self.preset_ambient_objects.push(PresetAmbientObject {
                    subtile: [act_sx, act_sy],
                    objects_record: rec,
                    env_class,
                    base_mode,
                    token: obj_def.token.clone(),
                    additive: obj_def.additive,
                    x_offset: obj_def.x_offset,
                    y_offset: obj_def.y_offset,
                });
                continue;
            }
            let light_d = obj_def.light_diameter_for_mode(0);
            if light_d > 0.0 {
                self.preset_lights.push(LegacyLight::colored(
                    act_sx,
                    act_sy,
                    (light_d * 0.9).clamp(6.0, 24.0),
                    0.95,
                    obj_def.light_rgb,
                ));
            }
        }

        eprintln!(
            "d2r-legacy: loaded plan level={} act={} ({} pieces, {} wild rooms -> {} tiles in {} chunks, {} preset lights) in {:.1} ms",
            plan.level,
            plan.act + 1,
            plan.pieces.len(),
            plan.wild.rooms.len(),
            self.tile_map.tile_count(),
            self.tile_map.chunk_count(),
            self.preset_lights.len(),
            t0.elapsed().as_secs_f64() * 1e3,
        );
    }

    /// Loads (or retrieves cached) untinted geometry for `(category, token, mode, weapon_class,
    /// component_codes)`, with `.dcc` -> `.dc6` fallback (`dc6_to_dcc`) and classic COF fallback chain.
    fn load_composite_geom_cached(
        &mut self,
        category: &'static str,
        token: &str,
        mode: &str,
        weapon_class: &str,
        equipment: &[(Component, String)],
        exact_only: bool,
    ) -> Option<CachedComposite> {
        let mut equip_sig = String::new();
        for (c, code) in equipment {
            equip_sig.push_str(c.code());
            equip_sig.push(':');
            equip_sig.push_str(code);
            equip_sig.push(';');
        }
        let key = CompositeGeomKey {
            category,
            token: token.to_ascii_lowercase(),
            mode: mode.to_ascii_lowercase(),
            weapon_class: weapon_class.to_ascii_lowercase(),
            equip_sig,
            exact_only,
        };
        if let Some(cached) = self.composites.get(&key) {
            return cached.clone();
        }
        let loaded = self.load_composite_geom_uncached(
            category,
            &key.token,
            &key.mode,
            &key.weapon_class,
            equipment,
            exact_only,
        );
        self.composites.insert(key, loaded.clone());
        loaded
    }

    fn load_composite_geom_uncached(
        &self,
        category: &str,
        token: &str,
        mode: &str,
        weapon_class: &str,
        equipment: &[(Component, String)],
        exact_only: bool,
    ) -> Option<CachedComposite> {
        // Fallback chain of (mode, weapon class) pairs so missing animation variants still render cleanly. A hero action
        // without a COF draws another action before the standing pose.
        let hero_action = category == "chars"
            && matches!(mode, "a1" | "a2" | "th" | "kk" | "s1" | "s2" | "s3" | "s4" | "sc");
        let modes: &[&str] = if exact_only { &[mode] } else if hero_action { &[mode, "a1", "sc", "nu", "tn"] } else { &[mode, "nu", "tn"] };
        let mut resolved = None;
        for (md, wc) in modes.iter().flat_map(|&md| [(md, weapon_class), (md, "hth")]).take(if exact_only { 1 } else { usize::MAX }) {
            let cof_path = format!("data/global/{category}/{token}/cof/{token}{md}{wc}.cof");
            if self.cache.is_known_missing(&cof_path) {
                continue;
            }
            if !self.gamefiles.contains(&cof_path) {
                self.cache.mark_missing(&cof_path);
                continue;
            }
            if let Ok(cof) = self.cache.load_cof(self.gamefiles, &cof_path) {
                resolved = Some((cof, md, wc));
                break;
            }
        }
        let (cof, md, wc) = resolved?;
        let mut actor = CompositeActor::new(Arc::clone(&cof));

        for layer in &cof.layers {
            let requested = equipment
                .iter()
                .find(|(c, _)| *c == layer.component)
                .map(|(_, code)| code.as_str());
            // Explicit empty string means hidden ("nil") component from monstats2 / 0xAC.
            if matches!(requested, Some("")) {
                continue;
            }
            let req_code = requested.unwrap_or("lit");
            let comp_code = layer.component.code();
            let layer_wc = if layer.weapon_class.is_empty() {
                wc
            } else {
                layer.weapon_class.as_str()
            };
            let try_codes: [&str; 2] = if req_code.eq_ignore_ascii_case("lit") {
                ["lit", ""]
            } else {
                [req_code, "lit"]
            };
            for equip_code in try_codes {
                if equip_code.is_empty() {
                    continue;
                }
                let stem = format!(
                    "data/global/{category}/{token}/{comp_code}/{token}{comp_code}{equip_code}{md}{layer_wc}"
                );
                let dcc_path = format!("{stem}.dcc");
                if !self.cache.is_known_missing(&dcc_path) {
                    if self.gamefiles.contains(&dcc_path) {
                        if let Ok(dcc) = self.cache.load_dcc(self.gamefiles, &dcc_path) {
                            actor.set_component(layer.component, dcc);
                            break;
                        }
                    } else {
                        self.cache.mark_missing(&dcc_path);
                    }
                }
                // Classic bosses/monsters (e.g. Mephisto `mp`, Diablo `di` death `dt`) author layers as `.dc6`.
                let dc6_path = format!("{stem}.dc6");
                if !self.cache.is_known_missing(&dc6_path) {
                    if let Some(cached_dcc) = self.cache.get_dcc(&dc6_path) {
                        actor.set_component(layer.component, cached_dcc);
                        break;
                    }
                    if self.gamefiles.contains(&dc6_path) {
                        if let Ok(dc6) = self.cache.load_dc6(self.gamefiles, &dc6_path) {
                            let converted = self.cache.insert_dcc(&dc6_path, dc6_to_dcc(&dc6));
                            actor.set_component(layer.component, converted);
                            break;
                        }
                    } else {
                        self.cache.mark_missing(&dc6_path);
                    }
                }
            }
        }

        if actor.attached_layer_count() == 0 {
            return None;
        }

        Some(CachedComposite {
            actor,
            loaded_mode: md.to_owned(),
            loaded_wc: wc.to_owned(),
        })
    }

    /// Instantiates a [`CompositeActor`] from a [`ResolvedActorPlan`] for `mode`, applying
    /// default and per-layer palette shifts onto the cached untinted geometry.
    fn build_actor_from_plan(
        &mut self,
        plan: &ResolvedActorPlan,
        mode: &str,
    ) -> Option<(CompositeActor, String, String)> {
        let equip_pairs: Vec<(Component, String)> = plan
            .components
            .iter()
            .map(|c| (c.component, c.code.clone()))
            .collect();
        let cached = self.load_composite_geom_cached(
            plan.category,
            &plan.token,
            mode,
            &plan.weapon_class,
            &equip_pairs,
            false,
        )?;
        let mut actor = cached.actor;
        if let Some(ps) = &plan.default_palshift {
            actor.set_default_palshift(Arc::clone(&ps.palshift), ps.table_index);
        }
        for comp in &plan.components {
            if let Some(ps) = &comp.palshift {
                actor.set_layer_palshift(comp.component, Arc::clone(&ps.palshift), ps.table_index);
            }
        }
        Some((actor, cached.loaded_mode, cached.loaded_wc))
    }

    fn load_sprite_cached(&mut self, path: &str) -> Option<CachedSprite> {
        let key = path.to_ascii_lowercase();
        if let Some(existing) = self.sprites.get(&key) {
            return existing.clone();
        }
        let result = if self.cache.is_known_missing(&key) {
            None
        } else if !self.gamefiles.contains(&key) {
            self.cache.mark_missing(&key);
            None
        } else if key.ends_with(".dcc") {
            self.cache
                .load_dcc(self.gamefiles, &key)
                .ok()
                .map(CachedSprite::Dcc)
        } else {
            self.cache
                .load_dc6(self.gamefiles, &key)
                .ok()
                .map(CachedSprite::Dc6)
        };
        self.sprites.insert(key, result.clone());
        result
    }

    fn resolve_anim_timing(&self, cof_key: &str, cof: &Cof) -> (f32, usize) {
        resolve_anim_timing_from(&self.anim_data, cof_key, cof)
    }

    fn try_object_single_layer(
        &mut self,
        token: &str,
        md: &str,
        additive: bool,
    ) -> Option<LegacyActorSprite> {
        let blend = if additive {
            LegacyBlendMode::Additive
        } else {
            LegacyBlendMode::Opaque
        };
        for comp in ["tr", "s1", "s2", "s3", "s4", "s5"] {
            let dcc_path =
                format!("data/global/objects/{token}/{comp}/{token}{comp}lit{md}hth.dcc");
            if let Some(CachedSprite::Dcc(dcc)) = self.load_sprite_cached(&dcc_path) {
                return Some(LegacyActorSprite::Dcc {
                    sprite: dcc,
                    direction: 0,
                    frame: 0,
                    palshift: None,
                    blend,
                });
            }
            let dc6_path =
                format!("data/global/objects/{token}/{comp}/{token}{comp}lit{md}hth.dc6");
            if let Some(CachedSprite::Dc6(dc6)) = self.load_sprite_cached(&dc6_path) {
                return Some(LegacyActorSprite::Dc6 {
                    sprite: dc6,
                    direction: 0,
                    frame: 0,
                    palshift: None,
                    blend,
                });
            }
        }
        None
    }

    fn resolve_object_sprite(
        &mut self,
        token: &str,
        mode: u8,
        additive: bool,
    ) -> Option<(LegacyActorSprite, Option<String>)> {
        if token.is_empty() {
            return None;
        }
        let md = object_mode_code(mode);
        if let Some(cached) =
            self.load_composite_geom_cached("objects", token, md, "hth", &[], true)
        {
            let cof_key = format!("{token}{}{}", cached.loaded_mode, cached.loaded_wc);
            return Some((
                LegacyActorSprite::Composite {
                    actor: cached.actor,
                    direction: 0,
                    frame: 0,
                },
                Some(cof_key),
            ));
        }
        if let Some(sprite) = self.try_object_single_layer(token, md, additive) {
            return Some((sprite, None));
        }
        for fallback_md in ["nu", "on"] {
            if fallback_md == md {
                continue;
            }
            if let Some(cached) =
                self.load_composite_geom_cached("objects", token, fallback_md, "hth", &[], true)
            {
                let cof_key = format!("{token}{}{}", cached.loaded_mode, cached.loaded_wc);
                return Some((
                    LegacyActorSprite::Composite {
                        actor: cached.actor,
                        direction: 0,
                        frame: 0,
                    },
                    Some(cof_key),
                ));
            }
        }
        for fallback_md in ["nu", "on"] {
            if fallback_md == md {
                continue;
            }
            if let Some(sprite) = self.try_object_single_layer(token, fallback_md, additive) {
                return Some((sprite, None));
            }
        }
        None
    }

    fn resolve_item_color_map(
        &self,
        pl2: &Pl2,
        item_code: Option<&str>,
        color_idx: u8,
    ) -> Option<[u8; 256]> {
        let lookup_tc = |tc: u8| -> Option<[u8; 256]> {
            if tc == 0 {
                return None;
            }
            let ps = self.color_table.item_palshift_by_index(tc, color_idx)?;
            ps.palshift.tables.get(ps.table_index).copied()
        };
        if let Some(code) = item_code {
            if let Some(row) = self.equip_resolver.item(code) {
                if let Some(tbl) = lookup_tc(row.inv_trans).or_else(|| lookup_tc(row.transform)) {
                    return Some(tbl);
                }
            }
        }
        lookup_tc(2)
            .or_else(|| lookup_tc(7))
            .or_else(|| pl2.item_transform_map(usize::from(color_idx)).copied())
    }

    fn resolve_ground_item_sprite(
        &mut self,
        item: &LegacyGroundItemInput,
    ) -> (Option<Arc<Dc6>>, Option<u8>) {
        let quality_def = match (item.quality, item.quality_row) {
            (Some(5), Some(row)) => self.tables.set_items.get(&row).cloned(),
            (Some(7), Some(row)) => self.tables.unique_items.get(&row).cloned(),
            _ => None,
        };
        let color_idx = item.transform_color.or_else(|| {
            quality_def
                .as_ref()
                .and_then(|d| d.inv_transform.or(d.chr_transform))
        });

        if let Some(flip) = quality_def.as_ref().and_then(|d| d.flippyfile.as_deref()) {
            let path = format!("data/global/items/{flip}.dc6");
            if let Some(CachedSprite::Dc6(dc6)) = self.load_sprite_cached(&path) {
                return (Some(dc6), color_idx);
            }
        }

        let code_lc = item.code.to_ascii_lowercase();
        let flip = self
            .tables
            .item_flippies
            .get(&code_lc)
            .cloned()
            .unwrap_or_else(|| {
                if item.is_gold {
                    "flpgld".into()
                } else {
                    "flpbox".into()
                }
            });
        let path = format!("data/global/items/{flip}.dc6");
        if let Some(CachedSprite::Dc6(dc6)) = self.load_sprite_cached(&path) {
            return (Some(dc6), color_idx);
        }
        let fallback = if item.is_gold {
            "data/global/items/flpgld.dc6"
        } else {
            "data/global/items/flpbox.dc6"
        };
        let dc6 = match self.load_sprite_cached(fallback) {
            Some(CachedSprite::Dc6(dc6)) => Some(dc6),
            _ => None,
        };
        (dc6, color_idx)
    }

    /// Computes a classic animation frame index from `AnimData.d2`, falling back to `cof.fps()`.
    fn advance_unit_frame(
        &self,
        token: &str,
        loaded_md: &str,
        loaded_wc: &str,
        cof_fps: f32,
        fpd: usize,
        elapsed_s: f32,
        rate_pct: u32,
        looping: bool,
    ) -> usize {
        if fpd <= 1 {
            return 0;
        }
        if let Some(rec) = self.anim_data.get_unit(token, loaded_md, loaded_wc) {
            let raw = if rate_pct != 100 && rate_pct > 0 {
                rec.advance_frame_with_rate(elapsed_s, rate_pct, looping)
            } else {
                rec.advance_frame(elapsed_s, looping)
            };
            return if looping {
                raw % fpd
            } else {
                raw.min(fpd - 1)
            };
        }
        let scale = if rate_pct > 0 {
            (rate_pct as f32) / 100.0
        } else {
            1.0
        };
        let step = (elapsed_s.max(0.0) * cof_fps * scale).floor() as usize;
        if looping {
            step % fpd
        } else {
            step.min(fpd - 1)
        }
    }

    /// Emits active state overlays (auras, curses, shrines, buffs) and their colored lights for a unit.
    fn push_state_overlays(
        &self,
        active_states: &[u32],
        subtile: [f32; 2],
        dir64: u8,
        seed: u64,
        time_s: f32,
        overlays: &mut Vec<LegacyOverlaySprite>,
        lights: &mut Vec<LegacyLight>,
    ) {
        if active_states.is_empty() {
            return;
        }
        let Some(resolver) = self.overlay_resolver.as_ref() else {
            return;
        };
        let Ok(calls) = resolver.resolve_active_states(
            self.gamefiles,
            active_states,
            time_s,
            dir64,
            seed,
        ) else {
            return;
        };
        push_overlay_draw_calls(calls, subtile, overlays, lights);
    }

    /// The action pose of `skill` for a player of `class` wearing `equipped`, at the unit's cast and attack `rates`
    /// (module [`action`]). None: the skill has no action pose, or the tables are missing.
    pub fn player_action(
        &self,
        class: u8,
        equipped: &[EquippedItem],
        skill: u32,
        rates: CastRates,
    ) -> Option<LegacyAction> {
        let hero_class =
            ClassicHeroClass::from_class_id(class).unwrap_or(ClassicHeroClass::Necromancer);
        let token = hero_class.token();
        let family = if equipped.is_empty() {
            hero_default_weapon(class).0.to_owned()
        } else {
            self.equip_resolver
                .resolve_hero_plan(hero_class, equipped, &self.color_table, None, None)
                .weapon_class
                .to_ascii_lowercase()
        };
        LegacyAction::resolve(self.mode_tables.as_ref()?, token, &family, skill, rates, &|mode, wc| {
            self.gamefiles
                .contains(&format!("data/global/chars/{token}/cof/{token}{mode}{wc}.cof"))
        })
    }

    /// Resolves a classic playable hero or peer (`chars/<token>`) plan with live equipment,
    /// item tints, state tints, and Warlock fallback handling.
    fn resolve_player_plan(
        &mut self,
        class: u8,
        equipped: &[EquippedItem],
        manual_wc: &str,
        manual_equip: &[(Component, String)],
        active_states: &[u32],
        alive: bool,
        pl2: &Pl2,
    ) -> ResolvedActorPlan {
        let hero_class = match ClassicHeroClass::from_class_id(class) {
            Some(c) => c,
            None => {
                if !self.warlock_notice_logged {
                    eprintln!(
                        "d2r-legacy: class id {class} has no classic 2D assets; rendering with classic Necromancer fallback"
                    );
                    self.warlock_notice_logged = true;
                }
                ClassicHeroClass::Necromancer
            }
        };
        let unit_tint = UnitVisualTint::from_state_ids(
            pl2,
            &self.state_colors,
            &self.color_table,
            active_states,
            alive,
        );
        if !equipped.is_empty() {
            return self.equip_resolver.resolve_hero_plan(
                hero_class,
                equipped,
                &self.color_table,
                Some(pl2),
                Some(&unit_tint),
            );
        }
        // Fallback when live 0x9C/0x9D equipment has not arrived yet or caller supplied manual overrides.
        let mut plan = self.equip_resolver.resolve_hero_plan(
            hero_class,
            &[],
            &self.color_table,
            Some(pl2),
            Some(&unit_tint),
        );
        if !manual_wc.is_empty() {
            plan.weapon_class = manual_wc.to_ascii_lowercase();
        } else if manual_equip.is_empty() {
            let (def_wc, def_eq) = hero_default_weapon(class);
            plan.weapon_class = def_wc.to_owned();
            for &(comp, code) in def_eq {
                if let Some(existing) = plan.components.iter_mut().find(|c| c.component == comp) {
                    existing.code = code.to_owned();
                } else {
                    plan.components.push(d2r_legacy::tints::ResolvedComponent {
                        component: comp,
                        code: code.to_owned(),
                        palshift: unit_tint.palshift.clone(),
                        ethereal: false,
                    });
                }
            }
        }
        for (comp, code) in manual_equip {
            if let Some(existing) = plan.components.iter_mut().find(|c| c.component == *comp) {
                existing.code = code.to_ascii_lowercase();
            } else {
                plan.components.push(d2r_legacy::tints::ResolvedComponent {
                    component: *comp,
                    code: code.to_ascii_lowercase(),
                    palshift: unit_tint.palshift.clone(),
                    ethereal: false,
                });
            }
        }
        plan
    }

    /// Renders one complete classic 2D frame on CPU via `LegacyRenderer::render_tile_map` and
    /// presents it onto `swap` via [`LegacyBlitPass`].
    pub fn render_and_present(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        swap: &wgpu::Texture,
        input: &LegacyFrameInput,
    ) -> Result<LegacyFrameOutput, String> {
        // Refresh the process frame watchdog heartbeat on every Legacy 2D frame since the 3D
        // `Scene::frame` path is intentionally bypassed while classic 2D mode is active.
        crate::world_limits::heartbeat_beat();
        self.sync_active_plan();
        let pl2 = self.ensure_act_palette(input.act)?;

        // Advance deterministic 25 Hz missile simulation and inject new live skill casts.
        let dt_s = self
            .last_sim_time_s
            .map_or(0.0, |prev| (input.time_s - prev).clamp(0.0, 0.25));
        self.last_sim_time_s = Some(input.time_s);
        for &cast in &input.skill_casts {
            self.cast_skill(cast, input.time_s);
        }
        if dt_s > 0.0 {
            self.missile_sim.update(&self.missile_table, dt_s);
            advance_env_clock(&mut self.env_clock, &mut self.env_objects, f64::from(dt_s));
        }

        let swap_size = (swap.width(), swap.height());
        let viewport = self.viewport_for(swap_size, input.camera_subtile);
        self.last_viewport = Some(viewport);

        let ambient_light = input
            .level_id
            .and_then(|id| self.tables.levels.get(&id))
            .map_or(22, |info| info.ambient_light);

        let mut actors: Vec<LegacyActor> = Vec::with_capacity(
            1 + input.monsters.len()
                + input.objects.len()
                + input.ground_items.len()
                + input.other_players.len(),
        );
        let mut overlays: Vec<LegacyOverlaySprite> = Vec::with_capacity(32);
        let mut missiles: Vec<LegacyMissile> =
            Vec::with_capacity(input.missiles.len() + self.missile_sim.active_count() + 8);
        let mut lights: Vec<LegacyLight> = Vec::with_capacity(self.preset_lights.len() + 24);
        push_deduped_preset_lights(&self.preset_lights, &input.objects, &self.tables.objects, &mut lights);

        let mut unit_bounds = Vec::with_capacity(input.monsters.len());
        let mut unit_name_anchors = Vec::with_capacity(input.monsters.len());
        let mut object_bounds = Vec::with_capacity(input.objects.len());
        let mut object_roots = Vec::with_capacity(input.objects.len());
        let mut stash_root = None;
        let mut item_bounds = Vec::with_capacity(input.ground_items.len());
        let mut player_bounds = Vec::with_capacity(input.other_players.len());

        // 1. Local hero + player light radius + live equipment/tints + state overlays.
        let mut hero_pos = None;
        if let Some(hero) = &input.hero {
            hero_pos = Some((hero.subtile[0], hero.subtile[1]));
            lights.push(LegacyLight::colored(
                hero.subtile[0],
                hero.subtile[1],
                15.0,
                0.85,
                [1.0, 0.99, 0.96],
            ));
            let alive = hero.mode.is_alive();
            let plan = self.resolve_player_plan(
                hero.class,
                &hero.equipped,
                &hero.weapon_class,
                &hero.equipment,
                &hero.active_states,
                alive,
                &pl2,
            );
            let (mode_code, forced_frame) = match hero.mode {
                LegacyHeroMode::Death => {
                    let c = resolve_corpse_animation(
                        &self.anim_data,
                        &plan.token,
                        &plan.weapon_class,
                        plan.has_dead_mode,
                        hero.anim_time_s,
                    );
                    (c.mode(), Some(c.frame()))
                }
                LegacyHeroMode::Dead => (plan.corpse_mode(), Some(0)),
                other => (other.code(), hero.action_frame.map(usize::from)),
            };
            if let Some((comp, loaded_md, loaded_wc)) = self.build_actor_from_plan(&plan, mode_code)
            {
                let dir = classic_dir_to_dcc(hero.dir64, comp.cof.directions);
                let fpd = comp.cof.frames_per_direction.max(1);
                let frame = match forced_frame {
                    Some(f) => f.min(fpd - 1),
                    None => self.advance_unit_frame(
                        &plan.token,
                        &loaded_md,
                        &loaded_wc,
                        comp.cof.fps(),
                        fpd,
                        hero.anim_time_s,
                        hero.anim_rate_pct,
                        hero.mode.is_looping(),
                    ),
                };
                let sprite = LegacyActorSprite::Composite {
                    actor: comp,
                    direction: dir,
                    frame,
                };
                if let Some(blend) = plan.blend_override {
                    overlays.push(LegacyOverlaySprite {
                        pre_draw: false,
                        subtile: hero.subtile,
                        pixel_offset: [0, 0],
                        sprite,
                        blend,
                    });
                } else {
                    actors.push(LegacyActor {
                        world_x: hero.subtile[0],
                        world_y: hero.subtile[1],
                        sprite,
                        cast_shadow: plan.cast_shadow && alive,
                        selected: false,
                        color_map: None,
                        draw_under: false,
                    });
                }
            }
            self.push_state_overlays(
                &hero.active_states,
                hero.subtile,
                hero.dir64,
                u64::from(hero.player_id),
                input.time_s,
                &mut overlays,
                &mut lights,
            );
        }

        // 2. Other players (equipped gear, item colors, state tints, overlays).
        for peer in &input.other_players {
            let alive = peer.mode.is_alive();
            let plan = self.resolve_player_plan(
                peer.class,
                &peer.equipped,
                "",
                &[],
                &peer.active_states,
                alive,
                &pl2,
            );
            let (mode_code, forced_frame) = match peer.mode {
                LegacyHeroMode::Death => {
                    let c = resolve_corpse_animation(
                        &self.anim_data,
                        &plan.token,
                        &plan.weapon_class,
                        plan.has_dead_mode,
                        peer.anim_time_s,
                    );
                    (c.mode(), Some(c.frame()))
                }
                LegacyHeroMode::Dead => (plan.corpse_mode(), Some(0)),
                other => (other.code(), peer.action_frame.map(usize::from)),
            };
            if let Some((comp, loaded_md, loaded_wc)) = self.build_actor_from_plan(&plan, mode_code)
            {
                let dir = classic_dir_to_dcc(peer.dir64, comp.cof.directions);
                let fpd = comp.cof.frames_per_direction.max(1);
                let frame = match forced_frame {
                    Some(f) => f.min(fpd - 1),
                    None => self.advance_unit_frame(
                        &plan.token,
                        &loaded_md,
                        &loaded_wc,
                        comp.cof.fps(),
                        fpd,
                        peer.anim_time_s,
                        peer.anim_rate_pct,
                        peer.mode.is_looping(),
                    ),
                };
                let sprite = LegacyActorSprite::Composite {
                    actor: comp,
                    direction: dir,
                    frame,
                };
                if let Some(rel) = sprite.sprite_bounds() {
                    player_bounds.push((
                        peer.player_id,
                        viewport.world_box_to_screen(peer.subtile[0], peer.subtile[1], rel),
                    ));
                }
                if let Some(blend) = plan.blend_override {
                    overlays.push(LegacyOverlaySprite {
                        pre_draw: false,
                        subtile: peer.subtile,
                        pixel_offset: [0, 0],
                        sprite,
                        blend,
                    });
                } else {
                    actors.push(LegacyActor {
                        world_x: peer.subtile[0],
                        world_y: peer.subtile[1],
                        sprite,
                        cast_shadow: plan.cast_shadow && alive,
                        selected: false,
                        color_map: None,
                        draw_under: false,
                    });
                }
            }
            self.push_state_overlays(
                &peer.active_states,
                peer.subtile,
                peer.dir64,
                u64::from(peer.player_id),
                input.time_s,
                &mut overlays,
                &mut lights,
            );
        }

        // 3. Monsters, Town NPCs, Hirelings, Summons & Multi-part Bosses.
        for mob in &input.monsters {
            let Some(entry) = mob
                .monstats_id
                .as_deref()
                .and_then(|id| self.equip_resolver.monster_by_id(id))
                .or_else(|| self.equip_resolver.monster_by_class_id(mob.class_id))
                .cloned()
            else {
                continue;
            };
            let alive = !matches!(mob.mode, 0 | 12);
            let visual_states = monster_visual_states(
                &self.state_colors,
                &mob.active_states,
                mob.frozen,
                mob.faded,
                mob.color_shift,
                alive,
            );
            let ps_path = format!("data/global/monsters/{}/cof/palshift.dat", entry.token);
            let palshift_dat = self.load_palshift_cached(&ps_path);
            let Some(mut plan) = self.equip_resolver.resolve_monster(
                &entry.id,
                mob.rank,
                input.difficulty,
                mob.superunique_key.as_deref(),
                mob.unit_id,
                mob.name_seed,
                mob.ghostly,
                None,
                palshift_dat.as_ref(),
                &self.color_table,
                &pl2,
                &visual_states,
            ) else {
                continue;
            };
            // Apply exact `0xAC` server component variant choices when supplied.
            for (comp, code) in &mob.component_overrides {
                if let Some(slot) = plan.components.iter_mut().find(|c| c.component == *comp) {
                    slot.code = code.to_ascii_lowercase();
                } else {
                    plan.components.push(d2r_legacy::tints::ResolvedComponent {
                        component: *comp,
                        code: code.to_ascii_lowercase(),
                        palshift: None,
                        ethereal: plan.blend_override.is_some(),
                    });
                }
            }

            let (mode_code, forced_frame, looping) = match mob.mode {
                0 => {
                    let c = resolve_corpse_animation(
                        &self.anim_data,
                        &plan.token,
                        &plan.weapon_class,
                        plan.has_dead_mode,
                        mob.anim_time_s,
                    );
                    (c.mode(), Some(c.frame()), false)
                }
                12 => {
                    if plan.has_dead_mode {
                        (d2r_legacy::tints::MODE_DEAD, Some(0), false)
                    } else {
                        (d2r_legacy::tints::MODE_DEATH, Some(usize::MAX), false)
                    }
                }
                other => {
                    let is_loop = matches!(other, 1 | 2 | 15);
                    (monmode_code(other), None, is_loop)
                }
            };

            if let Some((comp, loaded_md, loaded_wc)) = self.build_actor_from_plan(&plan, mode_code)
            {
                let dir = classic_dir_to_dcc(mob.dir64, comp.cof.directions);
                let fpd = comp.cof.frames_per_direction.max(1);
                let frame = match forced_frame {
                    Some(usize::MAX) => fpd - 1,
                    Some(f) => f.min(fpd - 1),
                    None => self.advance_unit_frame(
                        &plan.token,
                        &loaded_md,
                        &loaded_wc,
                        comp.cof.fps(),
                        fpd,
                        mob.anim_time_s,
                        100,
                        looping,
                    ),
                };
                let sprite = LegacyActorSprite::Composite {
                    actor: comp,
                    direction: dir,
                    frame,
                };
                let rel = sprite.sprite_bounds().unwrap_or([-18, -56, 18, 4]);
                let rect = viewport.world_box_to_screen(mob.subtile[0], mob.subtile[1], rel);
                unit_bounds.push((mob.supplier_key, rect));
                unit_name_anchors.push((
                    mob.supplier_key,
                    [rect[0] + rect[2] * 0.5, rect[1]],
                ));
                if let Some(blend) = plan.blend_override {
                    overlays.push(LegacyOverlaySprite {
                        pre_draw: false,
                        subtile: mob.subtile,
                        pixel_offset: [0, 0],
                        sprite,
                        blend,
                    });
                } else {
                    actors.push(LegacyActor {
                        world_x: mob.subtile[0],
                        world_y: mob.subtile[1],
                        sprite,
                        cast_shadow: plan.cast_shadow && alive,
                        selected: mob.selected,
                        color_map: None,
                        draw_under: false,
                    });
                }
            }
            self.push_state_overlays(
                &mob.active_states,
                mob.subtile,
                mob.dir64,
                mob.supplier_key,
                input.time_s,
                &mut overlays,
                &mut lights,
            );
        }

        // 4. Server Objects (stash, waypoint, chests, shrines, doors, portals, campfires).
        for obj in &input.objects {
            let Some(def) = self.tables.objects.get(&obj.objects_record).cloned() else {
                continue;
            };
            let (root_x, root_y) = viewport.world_to_screen(obj.subtile[0], obj.subtile[1]);
            object_roots.push((obj.supplier_key, [root_x, root_y]));
            if obj.objects_record == 267 {
                stash_root = Some((obj.supplier_key, [root_x, root_y]));
            }

            // Town Portal (59 / "tp") & Red Portal (60 / "pp") via `LegacyOverlayResolver::resolve_portal`.
            if let Some(portal_kind) = portal_kind_for_object(obj.objects_record, &def.token) {
                let phase = portal_phase_for_mode(obj.mode);
                let resolved_calls = self
                    .overlay_resolver
                    .as_ref()
                    .and_then(|r| {
                        r.resolve_portal(self.gamefiles, portal_kind, phase, obj.anim_time_s)
                            .ok()
                    })
                    .unwrap_or_default();
                if !resolved_calls.is_empty() {
                    let mut combined_bounds: Option<[i32; 4]> = None;
                    for call in &resolved_calls {
                        if let Some(b) = call.sprite.sprite_bounds() {
                            combined_bounds = Some(match combined_bounds {
                                Some(acc) => [
                                    acc[0].min(b[0]),
                                    acc[1].min(b[1]),
                                    acc[2].max(b[2]),
                                    acc[3].max(b[3]),
                                ],
                                None => b,
                            });
                        }
                    }
                    let rel = combined_bounds.unwrap_or([-32, -88, 32, 8]);
                    object_bounds.push((
                        obj.supplier_key,
                        viewport.world_box_to_screen(obj.subtile[0], obj.subtile[1], rel),
                    ));
                    lights.push(LegacyLight::colored(
                        obj.subtile[0],
                        obj.subtile[1],
                        portal_kind.light_radius(),
                        0.95,
                        portal_kind.light_rgb(),
                    ));
                    for call in resolved_calls {
                        overlays.push(LegacyOverlaySprite {
                            pre_draw: call.pre_draw,
                            subtile: obj.subtile,
                            pixel_offset: call.offset,
                            sprite: call.sprite,
                            blend: call.blend,
                        });
                    }
                    continue;
                }
            }

            let mode = resolve_ambient_object_mode(
                env_effect_class(None, &def.token),
                obj.mode,
                &self.env_objects,
            );
            let light_d = def.light_diameter_for_mode(mode);
            if light_d > 0.0 {
                lights.push(LegacyLight::colored(
                    obj.subtile[0],
                    obj.subtile[1],
                    (light_d * 0.9).clamp(6.0, 24.0),
                    0.95,
                    def.light_rgb,
                ));
            }
            let mode_def = def.mode_def(mode);
            let draw_under = def.draw_under_for_mode(mode);
            let (wx, wy) = apply_pixel_offset(obj.subtile, def.x_offset, def.y_offset);
            if let Some((mut sprite, cof_key)) =
                self.resolve_object_sprite(&def.token, mode, def.additive)
            {
                match &mut sprite {
                    LegacyActorSprite::Composite { actor, frame, .. } => {
                        let (fallback_fps, fpd) = cof_key.as_deref().map_or_else(
                            || (actor.cof.fps(), actor.cof.frames_per_direction.max(1)),
                            |k| self.resolve_anim_timing(k, &actor.cof),
                        );
                        *frame = advance_object_frame(mode_def, obj.anim_time_s, fallback_fps, fpd);
                    }
                    LegacyActorSprite::Dcc {
                        sprite: dcc, frame, ..
                    } => {
                        let fpd = (dcc.frames_per_direction as usize).max(1);
                        *frame = advance_object_frame(mode_def, obj.anim_time_s, 16.0, fpd);
                    }
                    LegacyActorSprite::Dc6 {
                        sprite: dc6, frame, ..
                    } => {
                        let fpd = (dc6.frames_per_direction as usize).max(1);
                        *frame = advance_object_frame(mode_def, obj.anim_time_s, 16.0, fpd);
                    }
                }
                let rel = sprite.sprite_bounds().unwrap_or([-24, -48, 24, 12]);
                object_bounds.push((obj.supplier_key, viewport.world_box_to_screen(wx, wy, rel)));
                if def.additive {
                    match sprite {
                        LegacyActorSprite::Dcc {
                            sprite: dcc,
                            direction,
                            frame,
                            ..
                        } => {
                            missiles.push(LegacyMissile {
                                world_x: wx,
                                world_y: wy,
                                z_px: 0,
                                sprite: LegacyMissileSprite::Dcc {
                                    sprite: dcc,
                                    direction,
                                    frame,
                                },
                                blend: LegacyBlendMode::Additive,
                                full_bright: true,
                            });
                            continue;
                        }
                        LegacyActorSprite::Dc6 {
                            sprite: dc6,
                            direction,
                            frame,
                            ..
                        } => {
                            missiles.push(LegacyMissile {
                                world_x: wx,
                                world_y: wy,
                                z_px: 0,
                                sprite: LegacyMissileSprite::Dc6 {
                                    sprite: dc6,
                                    direction,
                                    frame,
                                },
                                blend: LegacyBlendMode::Additive,
                                full_bright: true,
                            });
                            continue;
                        }
                        LegacyActorSprite::Composite { .. } => {}
                    }
                }
                let mut actor = LegacyActor::new(wx, wy, sprite);
                actor.cast_shadow = !def.additive && !draw_under;
                actor.selected = obj.selected;
                actor.draw_under = draw_under;
                actors.push(actor);
            } else {
                // Still publish pickable object bounds even for light-only / tile-baked objects (e.g. waypoint pad).
                object_bounds.push((
                    obj.supplier_key,
                    viewport.world_box_to_screen(obj.subtile[0], obj.subtile[1], [-24, -36, 24, 12]),
                ));
            }
        }

        // 4b. Static ambient preset flames (campfires/braziers) not already provided as live server objects.
        let preset_ambients = std::mem::take(&mut self.preset_ambient_objects);
        for amb in &preset_ambients {
            let duplicated = input.objects.iter().any(|o| {
                (o.subtile[0] - amb.subtile[0]).abs() <= 2.5
                    && (o.subtile[1] - amb.subtile[1]).abs() <= 2.5
                    && o.objects_record == amb.objects_record
            });
            if duplicated {
                continue;
            }
            let mode =
                resolve_ambient_object_mode(amb.env_class, amb.base_mode, &self.env_objects);
            let (mode_def, draw_under) =
                if let Some(def) = self.tables.objects.get(&amb.objects_record) {
                    let light_d = def.light_diameter_for_mode(mode);
                    if light_d > 0.0 {
                        lights.push(LegacyLight::colored(
                            amb.subtile[0],
                            amb.subtile[1],
                            (light_d * 0.9).clamp(6.0, 24.0),
                            0.95,
                            def.light_rgb,
                        ));
                    }
                    (def.mode_def(mode), def.draw_under_for_mode(mode))
                } else {
                    (ClassicObjectMode::default(), false)
                };
            let (wx, wy) = apply_pixel_offset(amb.subtile, amb.x_offset, amb.y_offset);
            if let Some((mut sprite, cof_key)) =
                self.resolve_object_sprite(&amb.token, mode, amb.additive)
            {
                match &mut sprite {
                    LegacyActorSprite::Dcc {
                        sprite: dcc, frame, ..
                    } => {
                        let fpd = (dcc.frames_per_direction as usize).max(1);
                        *frame = advance_object_frame(mode_def, input.time_s, 16.0, fpd);
                        if amb.additive {
                            missiles.push(LegacyMissile {
                                world_x: wx,
                                world_y: wy,
                                z_px: 0,
                                sprite: LegacyMissileSprite::Dcc {
                                    sprite: Arc::clone(dcc),
                                    direction: 0,
                                    frame: *frame,
                                },
                                blend: LegacyBlendMode::Additive,
                                full_bright: true,
                            });
                            continue;
                        }
                    }
                    LegacyActorSprite::Dc6 {
                        sprite: dc6, frame, ..
                    } => {
                        let fpd = (dc6.frames_per_direction as usize).max(1);
                        *frame = advance_object_frame(mode_def, input.time_s, 16.0, fpd);
                        if amb.additive {
                            missiles.push(LegacyMissile {
                                world_x: wx,
                                world_y: wy,
                                z_px: 0,
                                sprite: LegacyMissileSprite::Dc6 {
                                    sprite: Arc::clone(dc6),
                                    direction: 0,
                                    frame: *frame,
                                },
                                blend: LegacyBlendMode::Additive,
                                full_bright: true,
                            });
                            continue;
                        }
                    }
                    LegacyActorSprite::Composite { actor, frame, .. } => {
                        let (fallback_fps, fpd) = cof_key.as_deref().map_or_else(
                            || (actor.cof.fps(), actor.cof.frames_per_direction.max(1)),
                            |k| self.resolve_anim_timing(k, &actor.cof),
                        );
                        *frame = advance_object_frame(mode_def, input.time_s, fallback_fps, fpd);
                    }
                }
                let mut actor = LegacyActor::new(wx, wy, sprite);
                actor.cast_shadow = false;
                actor.draw_under = draw_under;
                actors.push(actor);
            }
        }
        self.preset_ambient_objects = preset_ambients;

        // 5. Ground items.
        for item in &input.ground_items {
            let (dc6_opt, color_idx) = self.resolve_ground_item_sprite(item);
            if let Some(dc6) = dc6_opt {
                let frame = (dc6.frames_per_direction as usize).saturating_sub(1);
                let sprite = LegacyActorSprite::Dc6 {
                    sprite: dc6,
                    direction: 0,
                    frame,
                    palshift: None,
                    blend: LegacyBlendMode::Opaque,
                };
                let rel = sprite.sprite_bounds().unwrap_or([-12, -16, 12, 4]);
                item_bounds.push((
                    item.supplier_key,
                    viewport.world_box_to_screen(item.subtile[0], item.subtile[1], rel),
                ));
                let mut actor = LegacyActor::new(item.subtile[0], item.subtile[1], sprite);
                actor.cast_shadow = false;
                actor.color_map = color_idx
                    .and_then(|idx| self.resolve_item_color_map(&pl2, Some(&item.code), idx));
                actors.push(actor);
            } else {
                item_bounds.push((
                    item.supplier_key,
                    viewport.world_box_to_screen(item.subtile[0], item.subtile[1], [-12, -16, 12, 4]),
                ));
            }
        }

        // 5b. Active unit overlays and one-shot skill cast overlays (`castoverlay`, `srvoverlay`, state `castoverlay`).
        if let Some(resolver) = self.overlay_resolver.as_ref() {
            for ov in &input.overlays {
                let Some(def) = resolver.overlays().by_id(ov.overlay_id) else {
                    continue;
                };
                let Ok(Some(sprite)) = resolver.load_overlay_sprite(self.gamefiles, def) else {
                    continue;
                };
                let fpd = sprite.frames_per_direction();
                if fpd == 0 {
                    continue;
                }
                if ov.looping && def.is_in_loop_wait(ov.elapsed_secs, fpd) {
                    continue;
                }
                if !ov.looping && def.is_one_shot_finished(ov.elapsed_secs, fpd) {
                    continue;
                }
                let call =
                    resolver.build_draw_call(def, &sprite, ov.elapsed_secs, ov.dir64, ov.looping);
                push_overlay_draw_calls(
                    vec![call],
                    [ov.world_x, ov.world_y],
                    &mut overlays,
                    &mut lights,
                );
            }

            let mut keep_overlays = Vec::with_capacity(self.active_cast_overlays.len());
            for cast_ov in self.active_cast_overlays.drain(..) {
                let elapsed = (input.time_s - cast_ov.started_s).max(0.0);
                if elapsed > 1.75 {
                    continue;
                }
                let mut any_running = false;
                if let Some(binding) = resolver.skills().by_id(cast_ov.skill_id) {
                    let names = resolver
                        .skills()
                        .cast_overlay_names(&binding.skill, resolver.states());
                    let mut calls = Vec::new();
                    for name in names {
                        let Some(def) = resolver.overlays().resolve_one_of_n(name, cast_ov.seed)
                        else {
                            continue;
                        };
                        let Ok(Some(sprite)) = resolver.load_overlay_sprite(self.gamefiles, def)
                        else {
                            continue;
                        };
                        let fpd = sprite.frames_per_direction();
                        if fpd == 0 || def.is_one_shot_finished(elapsed, fpd) {
                            continue;
                        }
                        any_running = true;
                        calls.push(resolver.build_draw_call(
                            def,
                            &sprite,
                            elapsed,
                            cast_ov.dir64,
                            false,
                        ));
                    }
                    push_overlay_draw_calls(calls, cast_ov.subtile, &mut overlays, &mut lights);
                }
                if any_running {
                    keep_overlays.push(cast_ov);
                }
            }
            self.active_cast_overlays = keep_overlays;
        } else {
            self.active_cast_overlays.clear();
        }

        // 6a. Table-driven simulated skill missiles (`LegacyMissileSim` + `LegacyMissileSpriteCache`).
        let sim_calls = self.missile_sprites.collect_draw_calls(
            &self.missile_sim,
            &self.missile_table,
            self.gamefiles,
        );
        for call in &sim_calls {
            let full_bright = call.blend == LegacyBlendMode::Additive || call.light_radius > 0.0;
            if let Some(m) = call.to_legacy_missile(full_bright) {
                missiles.push(m);
            }
            if call.light_radius > 0.0 {
                lights.push(LegacyLight::colored(
                    call.subtile[0],
                    call.subtile[1],
                    call.light_radius,
                    0.9,
                    call.light_rgb,
                ));
            }
        }

        // 6b. Server-revealed `MissileView` projectiles rendered via `LegacyMissileTable` & sprite cache.
        for mis in &input.missiles {
            let Some(def) = self.missile_table.get_by_id(mis.missile_id).cloned() else {
                continue;
            };
            let light_radius = def.light_radius_subtiles();
            if light_radius > 0.0 {
                lights.push(LegacyLight::colored(
                    mis.subtile[0],
                    mis.subtile[1],
                    light_radius,
                    0.9,
                    def.light_rgb_norm(),
                ));
            }
            if def.cel_file.is_empty() {
                continue;
            }
            if let Some(cached) = self.missile_sprites.load_sprite(self.gamefiles, &def.cel_file) {
                let sprite_dirs = cached.direction_count();
                let sprite_frames = cached.frames_per_direction();
                if sprite_dirs == 0 || sprite_frames == 0 {
                    continue;
                }
                let table_dirs = def.normalized_dir_count();
                let effective_dirs = if table_dirs <= 1 {
                    1
                } else {
                    sprite_dirs.min(table_dirs).max(1)
                };
                let dir_idx = classic_dir_to_dcc(mis.dir64, effective_dirs) % sprite_dirs;
                let age_ticks = mis.anim_time_s.max(0.0) * d2r_legacy::missiles::LEGACY_TICK_HZ;
                let frame_idx = def.frame_for_tick(age_ticks, 100, 0, sprite_frames) % sprite_frames;
                let sprite = match cached {
                    d2r_legacy::missiles::CachedMissileSprite::Dcc(dcc) => {
                        LegacyMissileSprite::Dcc {
                            sprite: dcc,
                            direction: dir_idx,
                            frame: frame_idx,
                        }
                    }
                    d2r_legacy::missiles::CachedMissileSprite::Dc6(dc6) => {
                        LegacyMissileSprite::Dc6 {
                            sprite: dc6,
                            direction: dir_idx,
                            frame: frame_idx,
                        }
                    }
                };
                missiles.push(LegacyMissile {
                    world_x: mis.subtile[0],
                    world_y: mis.subtile[1],
                    z_px: mis.z_px,
                    sprite,
                    blend: def.blend_mode(),
                    full_bright: def.full_bright(),
                });
            }
        }

        // 7. Render classic 2D indexed frame on CPU; defer lighting + palette resolve to GPU.
        let resolution = self.renderer.config().resolution;
        let params = LegacyTileMapFrameParams {
            actors: &actors,
            overlays: &overlays,
            missiles: &missiles,
            lights: &lights,
            ambient_light,
            hero_pos,
            roof_cutaway_radius_tiles: 3,
            roof_fade_alpha: None,
            anim_time_s: input.time_s,
            dt1_anim_fps: DT1_ANIM_FPS,
        };
        let frame = render_legacy_indexed_frame(
            &mut self.renderer,
            &self.tile_map,
            &params,
            &pl2,
            input.camera_subtile[0],
            input.camera_subtile[1],
        );

        // 8. Upload R8Uint indexed framebuffer + cached 256x32 PL2 LUT + visible lights to GPU.
        let swap_format = swap.format();
        if self
            .blit
            .as_ref()
            .is_none_or(|(fmt, _)| *fmt != swap_format)
        {
            let pass = LegacyBlitPass::new(device, swap_format, resolution);
            self.blit = Some((swap_format, pass));
        }
        let (_, blit) = self.blit.as_mut().expect("blit initialized");
        let lut_key = (self.pl2_generation, frame.gamma, frame.contrast);
        blit.upload_palette_lut(queue, lut_key, &pl2, frame.gamma_lut);
        blit.upload_indexed_frame(device, queue, &frame);

        let view = swap.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("d2r-legacy-present-encoder"),
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("d2r-legacy-present-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            blit.draw(queue, &mut rpass, swap_size, self.emulation, self.aspect);
        }
        queue.submit(Some(encoder.finish()));

        Ok(LegacyFrameOutput {
            viewport,
            unit_bounds,
            unit_name_anchors,
            object_bounds,
            object_roots,
            stash_root,
            item_bounds,
            player_bounds,
        })
    }
}

/// Renders a classic 2D indexed frame for GPU lighting + palette resolve and feeds the frame watchdog.
fn render_legacy_indexed_frame<'a>(
    renderer: &'a mut LegacyRenderer,
    tile_map: &LegacyTileMap,
    params: &LegacyTileMapFrameParams<'_>,
    pl2: &Pl2,
    camera_subtile_x: f32,
    camera_subtile_y: f32,
) -> d2r_legacy::blit::LegacyIndexedFrame<'a> {
    crate::world_limits::heartbeat_beat();
    renderer.render_tile_map_indexed(tile_map, params, pl2, camera_subtile_x, camera_subtile_y)
}

/// Renders a classic 2D software frame via `LegacyRenderer::render_tile_map` and refreshes the
/// shared frame watchdog heartbeat so Legacy 2D frames never trigger a frame-hang timeout.
#[allow(dead_code)]
fn render_legacy_software_frame<'a>(
    renderer: &'a mut LegacyRenderer,
    tile_map: &LegacyTileMap,
    params: &LegacyTileMapFrameParams<'_>,
    pl2: &Pl2,
    camera_subtile_x: f32,
    camera_subtile_y: f32,
) -> &'a d2r_legacy::renderer::LegacyFrame {
    crate::world_limits::heartbeat_beat();
    renderer.render_tile_map(tile_map, params, pl2, camera_subtile_x, camera_subtile_y)
}

/// Appends static DS1 preset lights that are not already covered by a live server object light
/// within 2.5 subtiles, preventing duplicate full-radius software light rasterization in towns.
fn push_deduped_preset_lights(
    preset_lights: &[LegacyLight],
    live_objects: &[LegacyObjectInput],
    object_defs: &HashMap<i32, ClassicObjectDef>,
    out: &mut Vec<LegacyLight>,
) {
    for &light in preset_lights {
        let duplicated = live_objects.iter().any(|o| {
            (o.subtile[0] - light.world_x).abs() <= 2.5
                && (o.subtile[1] - light.world_y).abs() <= 2.5
                && object_defs
                    .get(&o.objects_record)
                    .is_some_and(|def| def.light_diameter_for_mode(o.mode) > 0.0)
        });
        if !duplicated {
            out.push(light);
        }
    }
}

fn push_overlay_draw_calls(
    calls: Vec<OverlayDrawCall>,
    subtile: [f32; 2],
    overlays: &mut Vec<LegacyOverlaySprite>,
    lights: &mut Vec<LegacyLight>,
) {
    for call in calls {
        if call.light_radius > 0.0 {
            lights.push(LegacyLight::colored(
                subtile[0],
                subtile[1],
                call.light_radius,
                0.85,
                call.light_rgb,
            ));
        }
        overlays.push(LegacyOverlaySprite {
            pre_draw: call.pre_draw,
            subtile,
            pixel_offset: call.offset,
            sprite: call.sprite,
            blend: call.blend,
        });
    }
}

fn aspect_from_env() -> LegacyAspectMode {
    match std::env::var("D2R_LEGACY_ASPECT").ok().as_deref() {
        Some("widescreen" | "stretch" | "fit") => LegacyAspectMode::WidescreenFit,
        _ => LegacyAspectMode::Pillarbox4x3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use d2r_legacy::anim_data::{AnimDataRecord, AnimDataTable};
    use d2r_legacy::cof::{classic_dir_to_dcc, delta_to_dir64};
    use d2r_legacy::dt1::{Dt1, Dt1Library, Dt1Tile, Dt1TileKey};
    use d2r_legacy::missiles::{LegacyMissileSim, LegacyMissileTable, LegacySkillCastTable};
    use d2r_legacy::overlays::{
        LegacyOverlayTable, LegacyPortalKind, LegacyPortalPhase, LegacyShrineKind,
        LegacySkillOverlayMap, LegacyStateTable,
    };
    use d2r_legacy::palette::{Palette, Pl2};
    use d2r_legacy::renderer::LegacyScene;
    use d2r_legacy::tints::{
        resolve_corpse_animation, CorpseAnimation, EquipSlot, EquippedItem, HeroEquipmentResolver,
        LegacyColorTable, StateColorTable, UnitVisualTint, PL2_SHIFT_COLD, PL2_SHIFT_POISON,
    };

    #[test]
    fn hero_tokens_monmode_and_portal_mapping_cover_all_classes() {
        assert_eq!(hero_class_token(0), "am");
        assert_eq!(hero_class_token(1), "so");
        assert_eq!(hero_class_token(2), "ne");
        assert_eq!(hero_class_token(3), "pa");
        assert_eq!(hero_class_token(4), "ba");
        assert_eq!(hero_class_token(5), "dz");
        assert_eq!(hero_class_token(6), "ai");
        // Warlock falls back cleanly to classic Necromancer token.
        assert_eq!(hero_class_token(7), "ne");

        assert_eq!(monmode_code(0), "dt");
        assert_eq!(monmode_code(1), "nu");
        assert_eq!(monmode_code(2), "wl");
        assert_eq!(monmode_code(4), "a1");
        assert_eq!(monmode_code(12), "dd");
        assert_eq!(monmode_code(15), "rn");

        assert_eq!(portal_kind_for_object(59, "tp"), Some(LegacyPortalKind::TownPortal));
        assert_eq!(portal_kind_for_object(60, "pp"), Some(LegacyPortalKind::RedPortal));
        assert_eq!(portal_kind_for_object(267, "sh"), None);
        assert_eq!(portal_phase_for_mode(1), LegacyPortalPhase::Opening);
        assert_eq!(portal_phase_for_mode(2), LegacyPortalPhase::Open);
        assert_eq!(portal_phase_for_mode(3), LegacyPortalPhase::Closing);
        assert_eq!(LegacyShrineKind::from_state_id(128), Some(LegacyShrineKind::Armor));
    }

    #[test]
    fn viewport_roundtrip_and_direction_mapping_in_render_host() {
        for src in [(640, 480), (800, 600)] {
            for aspect in [
                LegacyAspectMode::Pillarbox4x3,
                LegacyAspectMode::WidescreenFit,
            ] {
                let vp = LegacyViewport::new(src, (1920, 1080), aspect, (157.0, 82.0));
                let (sx, sy) = vp.world_to_screen(160.5, 79.5);
                let (wx, wy) = vp.screen_to_world(sx, sy).expect("in viewport");
                assert!((wx - 160.5).abs() < 1e-3 && (wy - 79.5).abs() < 1e-3);
            }
        }
        assert_eq!(classic_dir_to_dcc(delta_to_dir64(1.0, 1.0), 8), 4);
        assert_eq!(classic_dir_to_dcc(delta_to_dir64(0.0, -1.0), 8), 2);
    }

    #[test]
    fn tile_map_render_advances_roof_fade_and_dt1_animations() {
        let pl2 = Pl2::synthetic_from_palette(Palette::grayscale());
        let mut renderer = LegacyRenderer::new(LegacyRenderConfig::default());

        // Build a synthetic roof tile at (31, 16) -> subtiles [155..160, 80..85] plus animated floor.
        let make_tile = |ori: i32, dir: i32, rarity: i32, fill: u8| {
            let pixels = vec![fill; 16 * 16];
            let opaque_mask = vec![1; 16 * 16];
            let opaque_spans = Dt1Tile::opaque_spans_from_mask(16, 16, &pixels, &opaque_mask);
            Dt1Tile {
                direction: dir,
                roof_height: if ori == 15 { 64 } else { 0 },
                sound: 0,
                animated: ori == 0 && dir == 0,
                height: 80,
                width: 160,
                orientation: ori,
                main_index: 1,
                sub_index: 1,
                rarity,
                subtile_flags: [0; 25],
                blocks: Vec::new(),
                origin_x: 0,
                origin_y: 0,
                pixel_width: 16,
                pixel_height: 16,
                pixels,
                opaque_mask,
                opaque_spans,
            }
        };
        let dt1 = Arc::new(Dt1 {
            version: (7, 6),
            tiles: vec![
                make_tile(0, 0, 0, 40),
                make_tile(0, 0, 1, 180),
                make_tile(15, 3, 1, 220),
            ],
        });
        let mut lib = Dt1Library::new();
        lib.add_dt1(dt1);
        assert_eq!(lib.animation_frame_count(0, 1, 1), 2);

        let mut scene = LegacyScene::default();
        scene.register_dt1_animations(&lib);
        assert!(scene.animated_sequences.contains_key(&Dt1TileKey {
            orientation: 0,
            main_index: 1,
            sub_index: 1,
        }));

        let mut map = LegacyTileMap::new();
        let packed_floor = (1u32 << 20) | (1u32 << 8) | 0x02;
        let packed_roof = (1u32 << 20) | (1u32 << 8) | 0x02;
        map.add_packed_tile(31, 16, 0, packed_floor, &lib, 1);
        map.add_packed_tile(31, 16, 15, packed_roof, &lib, 1);
        assert!(map.has_roof_at(31, 16));

        // Outdoors at t=0.0 -> roof fully opaque (1.0).
        let light = LegacyLight::colored(157.0, 82.0, 12.0, 0.9, [1.0, 0.4, 0.2]);
        let p0 = LegacyTileMapFrameParams {
            lights: std::slice::from_ref(&light),
            ambient_light: 20,
            hero_pos: Some((140.0, 70.0)),
            anim_time_s: 0.0,
            ..Default::default()
        };
        let f0 = renderer.render_tile_map(&map, &p0, &pl2, 157.0, 82.0).clone();
        assert!((renderer.roof_fade_alpha() - 1.0).abs() < 1e-3);

        // Hero walks under the roof -> smooth fade drops opacity smoothly over time.
        let p1 = LegacyTileMapFrameParams {
            lights: std::slice::from_ref(&light),
            ambient_light: 20,
            hero_pos: Some((157.0, 82.0)),
            anim_time_s: 0.12,
            ..Default::default()
        };
        let f1 = renderer.render_tile_map(&map, &p1, &pl2, 157.0, 82.0).clone();
        assert!(renderer.roof_fade_alpha() < 0.7 && renderer.roof_fade_alpha() > 0.2);

        let p2 = LegacyTileMapFrameParams {
            lights: std::slice::from_ref(&light),
            ambient_light: 20,
            hero_pos: Some((157.0, 82.0)),
            anim_time_s: 0.40,
            ..Default::default()
        };
        let _ = renderer.render_tile_map(&map, &p2, &pl2, 157.0, 82.0);
        assert!(renderer.roof_fade_alpha() < 0.05);
        assert_ne!(f0.indexed, f1.indexed);
    }

    #[test]
    fn anim_data_equipment_tints_and_corpse_progression_work_deterministically() {
        let mut anim = AnimDataTable::new();
        anim.insert(AnimDataRecord {
            cof_name: "FADTHTH".into(),
            frames_per_dir: 10,
            anim_speed: 256,
            frame_flags: [0; 144],
        });
        anim.insert(AnimDataRecord {
            cof_name: "FADDHTH".into(),
            frames_per_dir: 1,
            anim_speed: 256,
            frame_flags: [0; 144],
        });
        let mid = resolve_corpse_animation(&anim, "fa", "hth", true, 0.20);
        assert!(matches!(mid, CorpseAnimation::Dying { mode: "dt", .. }));
        let resting = resolve_corpse_animation(&anim, "fa", "hth", true, 1.0);
        assert_eq!(
            resting,
            CorpseAnimation::RestingCorpse {
                mode: "dd",
                frame: 0
            }
        );

        // Equipment + state tint resolution.
        let weapons = b"code\tAlternategfx\ttype\ttype2\twclass\t2handedwclass\t2handed\t1or2handed\tcomponent\tTransform\tInvTrans\nssd\tssd\tswor\t\t1hs\t\t0\t0\t5\t1\t1\n";
        let armor = b"code\tAlternategfx\ttype\ttype2\tcomponent\trArm\tlArm\tTorso\tLegs\trSPad\tlSPad\tTransform\tInvTrans\nqui\tqui\ttors\t\t1\t1\t1\t2\t1\t1\t1\t2\t2\nbuc\tbuc\tshie\t\t7\t0\t0\t0\t0\t0\t0\t1\t1\n";
        let misc = b"code\tAlternategfx\ttype\ttype2\tcomponent\tTransform\tInvTrans\n";
        let states_tsv = b"state\t*ID\tcolorpri\tcolorshift\titemtype\titemtrans\tmonstaydeath\nfreeze\t1\t100\t108\t\t\t1\npoison\t2\t95\t104\t\t\t0\nfade\t159\t80\t73\t\t\t0\n";
        let resolver = HeroEquipmentResolver::parse(weapons, armor, misc, None, None, None, None)
            .expect("parse equip tables");
        let colors = LegacyColorTable::synthetic();
        let state_colors = StateColorTable::parse(states_tsv).expect("parse states");
        let pl2 = Pl2::synthetic_from_palette(Palette::grayscale());

        let tint = UnitVisualTint::from_state_ids(&pl2, &state_colors, &colors, &[2, 159], true);
        assert_eq!(tint.pl2_colorshift, Some(PL2_SHIFT_POISON));
        assert!(tint.translucent);
        assert_eq!(tint.blend_override, Some(LegacyBlendMode::Alpha50));

        let dead_cold = UnitVisualTint::from_state_ids(&pl2, &state_colors, &colors, &[1, 2], false);
        assert_eq!(dead_cold.pl2_colorshift, Some(PL2_SHIFT_COLD));

        let equipped = vec![
            EquippedItem::new(EquipSlot::Torso, "qui").with_color("cblu"),
            EquippedItem::new(EquipSlot::RightArm, "ssd"),
            EquippedItem::new(EquipSlot::LeftArm, "buc"),
        ];
        let plan = resolver.resolve_hero_plan(
            ClassicHeroClass::Paladin,
            &equipped,
            &colors,
            Some(&pl2),
            Some(&tint),
        );
        assert_eq!(plan.weapon_class, "1hs");
        assert_eq!(plan.component(Component::Tr).unwrap().code, "hvy");
        assert_eq!(plan.component(Component::Rh).unwrap().code, "ssd");
        assert_eq!(plan.component(Component::Sh).unwrap().code, "buc");
        assert_eq!(plan.blend_override, Some(LegacyBlendMode::Alpha50));

        let mob_states = monster_visual_states(&state_colors, &[2], false, true, None, true);
        assert!(mob_states.iter().any(|s| matches!(s, UnitVisualState::Fade)));
    }

    #[test]
    fn missile_sim_and_overlay_tables_handle_blessed_hammer_and_auras() {
        let missiles_tsv = "*ID\tMissile\tCelFile\tAnimLen\tAnimSpeed\tDir\tVel\tMaxVel\tRange\tLight\tRed\tGreen\tBlue\tTrans\tpCltDoFunc\n\
            100\tblessedhammer\tBlessedHammer\t8\t16\t1\t12\t12\t40\t6\t255\t230\t120\t1\t0\n";
        let skills_tsv = "*Id\tskill\tcharclass\tcltmissile\tcltdofunc\n\
            112\tBlessed Hammer\tpal\tblessedhammer\t35\n";
        let m_table = LegacyMissileTable::from_tsv(missiles_tsv);
        let s_table = LegacySkillCastTable::from_tsv(skills_tsv);
        let mut sim = LegacyMissileSim::new(42);
        let ids = sim.cast_skill(
            &s_table,
            &m_table,
            SkillCastRequest {
                skill_id: 112,
                caster_subtile: [100.0, 100.0],
                target_subtile: [105.0, 100.0],
                skill_level: 5,
                dir64: None,
            },
        );
        assert_eq!(ids.len(), 1);
        sim.update(&m_table, 0.4);
        let pos = sim.get(ids[0]).expect("hammer alive").subtile;
        assert!((pos[0] - 100.0).hypot(pos[1] - 100.0) > 1.0);

        let ov_tsv = "overlay\t*ID\tFilename\tPreDraw\tTrans\tRadius\tRed\tGreen\tBlue\n\
            aura_might_back\t1\tAuraMightBack\t1\t3\t6\t255\t180\t80\n\
            aura_might_front\t2\tAuraMightFront\t0\t3\t6\t255\t180\t80\n";
        let st_tsv = "state\t*ID\toverlay1\toverlay2\taura\n\
            might\t33\taura_might_back\taura_might_front\t1\n";
        let sk_tsv = "skill\t*Id\taurastate\nMight\t98\tmight\n";
        let ov_tbl = LegacyOverlayTable::from_tsv(ov_tsv).unwrap();
        let st_tbl = LegacyStateTable::from_tsv(st_tsv).unwrap();
        let sk_tbl = LegacySkillOverlayMap::from_tsv(sk_tsv).unwrap();
        assert_eq!(sk_tbl.caster_overlay_names("Might", &st_tbl).len(), 2);
        assert!(ov_tbl.by_name("aura_might_back").unwrap().pre_draw);
        assert!(!ov_tbl.by_name("aura_might_front").unwrap().pre_draw);
    }

    #[test]
    fn legacy_software_frame_advances_frame_watchdog_heartbeat() {
        let pl2 = Pl2::synthetic_from_palette(Palette::grayscale());
        let mut renderer = LegacyRenderer::new(LegacyRenderConfig::default());
        let tile_map = LegacyTileMap::new();
        let params = LegacyTileMapFrameParams {
            ambient_light: 24,
            ..Default::default()
        };

        let _ = render_legacy_software_frame(&mut renderer, &tile_map, &params, &pl2, 100.0, 100.0);
        let first_hb = crate::world_limits::heartbeat_ms();
        assert!(first_hb > 0, "Legacy 2D frame must arm and feed the frame watchdog heartbeat");
        assert!(crate::world_limits::heartbeat_waiting());

        std::thread::sleep(std::time::Duration::from_millis(5));
        let _ = render_legacy_software_frame(&mut renderer, &tile_map, &params, &pl2, 100.0, 100.0);
        let second_hb = crate::world_limits::heartbeat_ms();
        assert!(
            second_hb > first_hb,
            "subsequent Legacy 2D frame must advance frame watchdog heartbeat ({first_hb} -> {second_hb})"
        );
    }

    #[test]
    fn deduped_preset_lights_skips_live_object_duplicates() {
        let mut defs = HashMap::new();
        defs.insert(
            39,
            ClassicObjectDef {
                token: "fl".into(),
                light_diameter: 14.0,
                light_rgb: [1.0, 0.78, 0.45],
                additive: true,
                draw_under: 0,
                x_offset: 0,
                y_offset: 0,
                modes: [ClassicObjectMode::default(); 8],
            },
        );
        defs.insert(
            267,
            ClassicObjectDef {
                token: "sh".into(),
                light_diameter: 0.0,
                light_rgb: [1.0, 1.0, 1.0],
                additive: false,
                draw_under: 0,
                x_offset: 0,
                y_offset: 0,
                modes: [ClassicObjectMode::default(); 8],
            },
        );
        let presets = vec![
            LegacyLight::colored(100.0, 100.0, 12.6, 0.95, [1.0, 0.78, 0.45]),
            LegacyLight::colored(140.0, 140.0, 12.6, 0.95, [1.0, 0.78, 0.45]),
            LegacyLight::colored(180.0, 180.0, 12.6, 0.95, [1.0, 0.78, 0.45]),
        ];
        let live_objects = vec![
            // Overlaps first preset light with a lit object -> preset skipped.
            LegacyObjectInput {
                supplier_key: 1,
                objects_record: 39,
                subtile: [101.0, 99.5],
                mode: 0,
                anim_time_s: 0.0,
                selected: false,
            },
            // Overlaps second preset light with an unlit object (stash) -> preset kept.
            LegacyObjectInput {
                supplier_key: 2,
                objects_record: 267,
                subtile: [140.0, 140.0],
                mode: 0,
                anim_time_s: 0.0,
                selected: false,
            },
        ];
        let mut out = Vec::new();
        push_deduped_preset_lights(&presets, &live_objects, &defs, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].world_x, out[0].world_y), (140.0, 140.0));
        assert_eq!((out[1].world_x, out[1].world_y), (180.0, 180.0));
    }

    fn gear(codes: &[(EquipSlot, &str)]) -> Vec<EquippedItem> {
        codes.iter().map(|&(slot, code)| EquippedItem::new(slot, code)).collect()
    }

    /// Every skill with an action mode, on every classic class and weapon class: the skills.txt mode where the class has its
    /// COF, a length equal to the shared (HD) timing, and frames inside the drawn COF.
    #[test]
    #[ignore = "requires installed D2R game files"]
    fn casc_skills_play_their_mode_at_the_shared_timing() {
        use EquipSlot::{LeftArm as L, RightArm as R};
        let _ = gamefiles::require();
        let view = LegacyWorldView::open(&LegacyVideoOptions::default()).expect("open LegacyWorldView");
        let tables = view.mode_tables.clone().expect("a view opened without the HD host has its own tables");
        let weapons: &[&[(EquipSlot, &str)]] = &[
            &[], &[(R, "ssd")], &[(R, "jav")], &[(R, "spr")], &[(R, "gsd")], &[(R, "sst")], &[(R, "lbw")], &[(R, "lxb")],
            &[(R, "ssd"), (L, "ssd")], &[(R, "tax"), (L, "tax")], &[(R, "ktr")], &[(R, "ktr"), (L, "ktr")],
        ];
        let rates = CastRates { fcr: 30, attack: crate::attack::AttackRates { attack: 120, ..Default::default() } };
        let (mut own, mut substituted, mut timed) = (0, 0, 0);
        for class in 0..7u8 {
            let token = hero_class_token(class);
            for worn in weapons {
                let worn = gear(worn);
                let family = if worn.is_empty() {
                    hero_default_weapon(class).0.to_owned()
                } else {
                    let c = ClassicHeroClass::from_class_id(class).unwrap();
                    view.equip_resolver.resolve_hero_plan(c, &worn, &view.color_table, None, None).weapon_class.to_ascii_lowercase()
                };
                for (&skill, anim) in tables.anim.iter().filter(|(_, a)| matches!(a.as_str(), "A1" | "A2" | "TH" | "KK" | "S1" | "S2" | "S3" | "S4" | "SC" | "SQ")) {
                    let action = view.player_action(class, &worn, skill, rates).unwrap_or_else(|| panic!("{token} {family} {skill}"));
                    // A sequence of another class may name frames this class lacks; the renderer then holds the last one.
                    let own_class = matches!((skill, class), (10 | 19, 0) | (41 | 49, 1) | (107, 3) | (133 | 140 | 143, 4) | (230, 5) | (260 | 266, 6));
                    for &(mode, frame) in action.rows().iter().filter(|_| anim != "SQ" || own_class) {
                        let path = |wc: &str| format!("data/global/chars/{token}/cof/{token}{}{wc}.cof", mode.code());
                        let cof = view.cache.load_cof(view.gamefiles, &path(&family))
                            .or_else(|_| view.cache.load_cof(view.gamefiles, &path("hth"))).unwrap();
                        assert!(usize::from(frame) < cof.frames_per_direction, "{token} {family} {skill} {mode:?} {frame}");
                    }
                    if anim != "SQ" {
                        if action.mode().code().eq_ignore_ascii_case(anim) { own += 1 } else { substituted += 1 }
                    }
                    let same = action.mode().code().eq_ignore_ascii_case(anim);
                    if let Some(t) = crate::attack::other_timing(&tables, class, skill, &family, rates) {
                        if same {
                            assert_eq!((action.duration_s() * 25.).round() as u32, t.cycle_ticks + 1, "{token} {family} {skill} {}", t.source);
                            timed += 1;
                        }
                    }
                }
            }
        }
        println!("own mode {own}, substituted {substituted}, timed like HD {timed}");
        assert!(own > 10 * substituted && timed > 0);
    }

    #[test]
    fn legacy_blit_wgsl_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(d2r_legacy::blit::LEGACY_BLIT_WGSL)
            .expect("LEGACY_BLIT_WGSL must parse cleanly");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        );
        let _info = validator
            .validate(&module)
            .expect("LEGACY_BLIT_WGSL must pass full naga validation");
        assert_eq!(std::mem::size_of::<d2r_legacy::blit::LegacyBlitUniforms>(), 64);
        assert_eq!(std::mem::size_of::<d2r_legacy::blit::GpuLegacyLight>(), 32);
    }

    #[test]
    fn unique_set_flippy_and_colors_transform_resolve_cleanly() {
        let colors = LegacyColorTable::parse(
            b"Transform Color\tCode\nWhite\twhit\nLight Grey\tlgry\nCrystal Red\tcred\nDark Purple\tdpur\n",
            &[0u8; 256],
        )
        .expect("parse colors");
        assert_eq!(colors.color_index("whit"), Some(0));
        assert_eq!(colors.color_index("lgry"), Some(1));
        assert_eq!(colors.color_index("cred"), Some(2));
        assert_eq!(colors.color_index("dpur"), Some(3));
        assert_eq!(colors.color_index("0"), Some(0));
        assert_eq!(colors.color_index(""), None);

        let uniques = parse_quality_items_table(
            "index\t*ID\tflippyfile\tinvtransform\tchrtransform\n\
             The Gnasher\t0\tflphax\tcred\tcred\n\
             Expansion\t\t\t\t\n\
             Harlequin Crest\t250\tflpcap\t\tdpur\n",
            &colors,
        );
        assert_eq!(uniques[&0].flippyfile.as_deref(), Some("flphax"));
        assert_eq!(uniques[&0].inv_transform, Some(2));
        assert_eq!(uniques[&250].flippyfile.as_deref(), Some("flpcap"));
        assert_eq!(uniques[&250].inv_transform, None);
        assert_eq!(uniques[&250].chr_transform, Some(3));

        let sets = parse_quality_items_table(
            "index\t*ID\tflippyfile\tinvtransform\tchrtransform\n\
             Set Armor\t79\tflpplt\tdpur\tdpur\n\
             White Gem Item\t80\tflprng\t0\t0\n",
            &colors,
        );
        assert_eq!(sets[&79].flippyfile.as_deref(), Some("flpplt"));
        assert_eq!(sets[&79].inv_transform, Some(3));
        assert_eq!(sets[&80].inv_transform, Some(0));
        assert_eq!(sets[&80].chr_transform, Some(0));

        let pl2 = Pl2::synthetic_from_palette(Palette::grayscale());
        assert!(pl2
            .item_transform_map(usize::from(sets[&79].inv_transform.unwrap()))
            .is_some());
    }

    #[test]
    fn objects_table_parses_all_modes_and_dual_schema_lighting() {
        let classic_tsv = "\
Name\tToken\tFrameDelta0\tFrameDelta1\tFrameDelta2\tFrameDelta3\tCycleAnim0\tCycleAnim1\tCycleAnim2\tStart0\tStart1\tOrderFlag0\tOrderFlag1\tLit0\tLit1\tLit2\tRed\tGreen\tBlue\tDrawUnder\tXoffset\tYoffset\tTrans
Campfire\tFL\t128\t256\t0\t192\t1\t0\t1\t0\t2\t0\t1\t18\t12\t0\t255\t160\t60\t0\t-4\t6\t1
Expansion\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t
Barrel\tBR\t0\t256\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t255\t255\t255\t1\t0\t0\t0
GroundPad\tWP\t0\t256\t128\t0\t0\t0\t1\t0\t0\t0\t0\t0\t0\t14\t100\t180\t255\t2\t0\t0\t0
RedPortal\tPP\t0\t0\t200\t0\t0\t0\t1\t0\t0\t0\t0\t0\t0\t19\t0\t0\t0\t0\t0\t0\t0
";
        let objs = parse_objects_table(classic_tsv);
        let fire = &objs[&0];
        assert_eq!(fire.token, "fl");
        assert!(fire.additive);
        assert_eq!((fire.x_offset, fire.y_offset), (-4, 6));
        assert_eq!(fire.light_diameter_for_mode(0), 18.0);
        assert_eq!(fire.light_diameter_for_mode(1), 12.0);
        assert_eq!(fire.light_diameter_for_mode(2), 0.0);
        assert!(!fire.draw_under_for_mode(0));
        assert!(fire.draw_under_for_mode(1));
        assert_eq!(advance_object_frame(fire.mode_def(0), 1.0, 16.0, 10), 2);
        assert_eq!(advance_object_frame(fire.mode_def(1), 5.0, 16.0, 8), 7);
        assert_eq!(advance_object_frame(fire.mode_def(2), 5.0, 16.0, 8), 0);

        let barrel = &objs[&1];
        assert!(!barrel.draw_under_for_mode(0));
        assert!(!barrel.draw_under_for_mode(1));
        assert!(barrel.draw_under_for_mode(2));

        let wp = &objs[&2];
        assert!(wp.draw_under_for_mode(0));
        assert!(wp.draw_under_for_mode(1));
        assert!(wp.draw_under_for_mode(2));
        assert_eq!(wp.light_diameter_for_mode(0), 0.0);
        assert_eq!(wp.light_diameter_for_mode(2), 14.0);

        let pp = &objs[&3];
        assert!(pp.additive);
        assert_eq!(pp.light_rgb, [1.0, 1.0, 1.0]);

        let modern_tsv = "\
Class\tToken\tLightDiameter\tLightR\tLightG\tLightB\tTrans
Torch\tTO\t16\t255\t200\t100\t0
FallbackFire\tRB\t19\t0\t0\t0\t0
";
        let modern = parse_objects_table(modern_tsv);
        assert!(!modern[&0].draw_under_for_mode(0));
        assert_eq!(modern[&0].light_diameter_for_mode(0), 16.0);
        assert!(modern[&0].light_rgb[0] > modern[&0].light_rgb[2]);
        assert_eq!(modern[&1].light_rgb, [1.0, 0.78, 0.45]);
    }

    #[test]
    fn rogue_bonfire_and_ambient_fires_follow_campfire_and_init_modes() {
        let tsv = "\
*ID\tClass\tToken\tFrameDelta0\tFrameDelta1\tFrameDelta2\tCycleAnim0\tCycleAnim1\tCycleAnim2\tStart0\tStart1\tStart2\tLit0\tLit1\tLit2\tRed\tGreen\tBlue\tTrans
29\tBrazier\tBR\t200\t200\t200\t0\t0\t1\t0\t0\t0\t0\t19\t18\t255\t236\t176\t0
37\tTikiTorch1\tTO\t200\t200\t200\t0\t0\t1\t0\t0\t0\t0\t19\t19\t255\t236\t176\t0
39\tRogueBonfire\tRB\t128\t256\t256\t1\t1\t1\t0\t0\t0\t0\t19\t19\t255\t236\t176\t0
48\tRogueTorch1\tT1\t256\t256\t256\t1\t1\t1\t0\t0\t0\t19\t19\t19\t255\t236\t176\t0
162\tFireLarge\tFZ\t0\t256\t256\t0\t0\t1\t0\t0\t10\t0\t18\t19\t255\t255\t255\t0
";
        let objs = parse_objects_table(tsv);
        let bonfire = &objs[&39];
        assert_eq!(bonfire.token, "rb");
        assert!(is_preset_ambient_token(&bonfire.token));
        assert_eq!(
            env_effect_class(Some("RogueBonfire"), "rb"),
            Some("RogueBonfire")
        );
        assert_eq!(env_effect_class(None, "rb"), Some("RogueBonfire"));
        assert_eq!(env_effect_class(Some("TikiTorch1"), "to"), None);

        assert_eq!(preset_ambient_base_mode("to", &objs[&37]), 2);
        assert_eq!(preset_ambient_base_mode("br", &objs[&29]), 2);
        assert_eq!(preset_ambient_base_mode("fz", &objs[&162]), 2);
        assert_eq!(preset_ambient_base_mode("t1", &objs[&48]), 0);
        assert_eq!(objs[&37].light_diameter_for_mode(2), 19.0);
        assert_eq!(objs[&29].light_diameter_for_mode(2), 18.0);

        assert_eq!(
            parse_clock_start(Some("night,0.5")),
            Some((TimeOfDay::Night, 0.5))
        );
        assert_eq!(
            parse_clock_start(Some("dusk1,0.25")),
            Some((TimeOfDay::Dusk1, 0.25))
        );
        assert_eq!(parse_clock_start(None), None);

        let force = campfire::Force::from_env();
        for (slot, expected_rule_mode) in [
            (TimeOfDay::Dawn1, 1u8),
            (TimeOfDay::Dawn2, 1),
            (TimeOfDay::Day, 0),
            (TimeOfDay::Dusk1, 1),
            (TimeOfDay::Dusk2, 1),
            (TimeOfDay::Night, 1),
        ] {
            let clock = GameClock::at(slot, 0.5);
            assert_eq!(
                campfire::mode(campfire::Force::Rule, &clock) as u8,
                expected_rule_mode
            );
            assert_eq!(campfire::mode(campfire::Force::On, &clock), 1);
            assert_eq!(campfire::mode(campfire::Force::Off, &clock), 0);

            let env = EnvObjects::new(Some((slot, 0.5)));
            let expected = campfire::mode(force, &clock) as u8;
            let resolved = resolve_ambient_object_mode(Some("RogueBonfire"), 0, &env);
            assert_eq!(resolved, expected);
            assert_eq!(
                bonfire.light_diameter_for_mode(resolved),
                if resolved == 1 { 19.0 } else { 0.0 }
            );
        }

        assert_eq!(parse_clock_start(Some("day,NaN")), None);
        assert_eq!(parse_clock_start(Some("day,inf")), None);
        assert_eq!(parse_clock_start(Some("day,-inf")), None);
        assert_eq!(
            parse_clock_start(Some("day,0.25")),
            Some((TimeOfDay::Day, 0.25))
        );

        assert_eq!(object_mode_code(1), "op");
        assert_eq!(advance_object_frame(bonfire.mode_def(1), 0.0, 16.0, 20), 0);
        assert_eq!(advance_object_frame(bonfire.mode_def(1), 0.4, 16.0, 20), 10);
        assert_eq!(advance_object_frame(bonfire.mode_def(1), 1.0, 16.0, 20), 5);

        if force == campfire::Force::Rule {
            let mut clock = GameClock::at(TimeOfDay::Day, 0.99);
            let mut env = EnvObjects::new(Some((TimeOfDay::Day, 0.99)));
            assert_eq!(resolve_ambient_object_mode(Some("RogueBonfire"), 0, &env), 0);
            advance_env_clock(&mut clock, &mut env, 20.0);
            assert_eq!(resolve_ambient_object_mode(Some("RogueBonfire"), 0, &env), 1);
            assert_eq!(bonfire.light_diameter_for_mode(1), 19.0);

            let mut dawn_clock = GameClock::at(TimeOfDay::Dawn2, 0.99);
            let mut dawn_env = EnvObjects::new(Some((TimeOfDay::Dawn2, 0.99)));
            assert_eq!(
                resolve_ambient_object_mode(Some("RogueBonfire"), 0, &dawn_env),
                1
            );
            advance_env_clock(&mut dawn_clock, &mut dawn_env, 20.0);
            assert_eq!(
                resolve_ambient_object_mode(Some("RogueBonfire"), 0, &dawn_env),
                0
            );
        }
    }

    #[test]
    fn overlay_tracker_handles_oneshots_holds_following_and_cutting() {
        use std::time::{Duration, Instant};

        use crate::world_frame::unit_overlay::{StagedOverlayOwner, StagedOverlays};

        let t0 = Instant::now();
        let mut tracker = LegacyOverlayTracker::new();
        tracker.set_now(t0);
        tracker.set_overlay_duration(26, 0.5);

        let hero = StagedOverlayOwner::Local(42);
        tracker.set_owner_pose(hero, [120.5, 84.25], 16);
        let pose = tracker.overlay_pose(hero).expect("registered hero pose");
        assert!(tracker.overlay_ready(26));

        let oneshot = tracker
            .start_overlay(26, pose)
            .expect("start healing oneshot");
        let hold = tracker
            .start_aura_overlay(3, pose, Some((hero, 100)))
            .expect("start aura hold");
        assert!(tracker.overlay_playing(oneshot));
        assert!(tracker.overlay_playing(hold));

        let moved = {
            tracker.set_owner_pose(hero, [125.0, 90.0], 48);
            tracker.overlay_pose(hero).unwrap()
        };
        tracker.follow_overlay(hold, moved);

        let t1 = t0 + Duration::from_millis(250);
        let active_mid = tracker.collect_inputs(t1);
        assert_eq!(active_mid.len(), 2);
        assert!(!active_mid[0].looping);
        assert_eq!(active_mid[0].overlay_id, 26);
        assert_eq!(active_mid[0].dir64, 16);
        assert!(active_mid[1].looping);
        assert_eq!(active_mid[1].overlay_id, 3);
        assert_eq!((active_mid[1].world_x, active_mid[1].world_y), (125.0, 90.0));
        assert_eq!(active_mid[1].dir64, 48);

        let t2 = t0 + Duration::from_millis(600);
        let active_late = tracker.collect_inputs(t2);
        assert_eq!(active_late.len(), 1);
        assert_eq!(active_late[0].overlay_id, 3);
        assert!(!tracker.overlay_playing(oneshot));
        assert!(tracker.overlay_playing(hold));

        tracker.cut_overlay(hold);
        assert!(!tracker.overlay_playing(hold));
        assert!(tracker.collect_inputs(t2).is_empty());
    }

    #[test]
    #[ignore = "requires installed D2R game files"]
    fn casc_legacy_world_view_tables_and_palettes_load() {
        let _ = gamefiles::require();
        let opts = LegacyVideoOptions::default();
        let mut view = LegacyWorldView::open(&opts).expect("open LegacyWorldView");
        for act in 0..5u8 {
            let pl2 = view.ensure_act_palette(act).expect("load act pal.pl2");
            assert_eq!(pl2.apply_light(128, 31), 128);
        }
        for tok in ["am", "so", "ne", "pa", "ba", "dz", "ai"] {
            let cached = view
                .load_composite_geom_cached("chars", tok, "tn", "hth", &[], false)
                .unwrap_or_else(|| panic!("expected hero {tok} composite"));
            assert!(cached.actor.attached_layer_count() >= 4);
        }
        assert!(view.equip_resolver.monster_by_class_id(19).is_some(), "Fallen row 19");
        assert!(view.equip_resolver.monster_by_class_id(148).is_some(), "Akara row 148");
        assert!(view.equip_resolver.monster_casts_shadow("fallen1"));
        assert!(!view.anim_data.is_empty(), "AnimData.d2 loaded");
        assert!(view.overlay_resolver.is_some(), "Overlay resolver loaded");
        assert!(view.resolve_object_sprite("fl", 0, true).is_some(), "campfire flame");
        assert!(view.missile_for_skill(36).is_some(), "Fire Bolt missile");
        assert!(view.missile_for_skill(47).is_some(), "Fire Ball missile");
        assert!(view.missile_for_skill(112).is_some(), "Blessed Hammer missile");
    }
}
