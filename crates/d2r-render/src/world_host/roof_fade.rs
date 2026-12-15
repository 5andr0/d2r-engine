//! The roofs (and other FadeTarget parts) of a house fade out while
//! the focus is inside its visual box, and come back when it leaves.
//!
//! # Fade targets and pass selection
//!
//! - HD presets: the roof entity carries `FadeTargetComponent.targetId`; the house's visual box
//!   (`VisualDataBoxDefinitionComponent`) carries the same targetId and the interior profile.
//! - The box writer (STATIC): target 0 while an INSIDE box has the entity's targetId, else 1; linear 0.5 s ramp
//!   from the current value; settle ramp after arriving at 1 ([`crate::map_roof_fade::FadeRecord`], CPU
//!   tests against the reference vectors).
//! - The item builder's pass rewrite (STATIC, [`crate::map_roof_fade::pass_mask`]): a Standard part whose
//!   instance fade is below 1 loses its opaque colour pass, its depth prepass and pass 2, and joins the layer depth,
//!   the weighted colour and the ghost depth dither passes. Without keep-shadow its shadow passes go too.
//!
//! # Port
//!
//! - The producer tags each bank draw of a fading entity with `fadeTarget` / `ghostShadows` (window provenance,
//!   `bankDraws`).
//! - One record per fading entity per window (`(window, entity, world)` in the provenance), stepped once per frame
//!   from the environment's INSIDE boxes (`MapEnvironment::inside_target_ids`).
//! - While an entity's instance fade is below 1 its draws leave the opaque colour and the depth prepass
//!   ([`crate::map_standard::StandardWindow::set_hidden`]), and the alpha-tested ones (thatch) their prepass
//!   and colour passes ([`crate::map_alpha_threshold::AlphaThresholdWindow::set_hidden`]). Their
//!   directional shadow casters follow the original caster selection ([`directional_caster`]): a
//!   FadeTarget part keeps a whole key-light caster through the fade; only a regular-query part without keep-shadow
//!   leaves the casters ([`crate::map_shadows::CasterWindow::set_hidden`]).
//!
//! - Directional shadow casters (STATIC) come from two entity queries.
//!   The regular query excludes every entity with a `FadeTargetComponent`. The special query
//!   requires it and issues only the key-light state (S0, slice 0) at opacity 1.0, from the shadow proxy. So roofs
//!   and other FadeTarget parts cast a whole slice-0 shadow while faded, whatever their `ghostShadows`; they never
//!   draw the dithered second state (S270).
//!
//! - roof-ghost: while the fade is below 1 the Standard parts draw the original fade rows
//!   ([`crate::map_standard::GhostRows`]): the layer depth, the weighted colour (`ps_models_p` with
//!   ALPHA_BLEND = 1, CB2[19].z = the fade) resolved by the original transparent resolve, and the ghost depth dither
//!   into the ASSAO linear depth. After the fade-in the parts are opaque with CB2[21].z = the settle ramp (AO
//!   weight). Windows without the rows (Vulkan passthrough, a refused translation) keep the constant-alpha stand-in
//!   (`D2R_ROOF_GHOST=0` forces it, the A/B switch).
//!
//! # UNRESOLVED
//!
//! - The consumer of the dithered linear depth (ASSAO extra list node 17) beyond the host ASSAO.
//! - One sort-word group per fading entity (HYPOTHESIS).
//! - The alpha-tested parts (thatch) have no fade rows: hidden while fading.
//! - keep-shadow = `ghostShadows` is a HYPOTHESIS. It matters only for regular-query parts (no FadeTarget) that
//!   fade below 1 without a wall-transparency fade; none is known in the installed presets.
//!
//! Off: `D2R_ROOF_FADE=0`.
use crate::map_alpha_threshold::AlphaThresholdWindow;
use crate::map_roof_fade::FadeSet;
use crate::map_shadows::CasterWindow;
use crate::map_standard::StandardWindow;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub fn on() -> bool {
    std::env::var("D2R_ROOF_FADE").map_or(true, |v| v.trim() != "0")
}

/// Fading roofs and walls take their shadow casters from the original selection ([`directional_caster`]).
/// `D2R_ROOF_KEEP_SHADOW=0` is a NON-ORIGINAL DIAGNOSTIC: the earlier rule (casters leave unless
/// `ghostShadows`), kept for A/B frames only.
pub fn keep_shadow_on() -> bool {
    std::env::var("D2R_ROOF_KEEP_SHADOW").map_or(true, |v| v.trim() != "0")
}

/// Render faded `WallTransparencyComponent` front hut
/// walls semi-transparent (alpha floor 0.35) and fading roofs at their ramp alpha using the original Standard
/// shaders with constant-alpha blending, rather than disappearing completely. Off: `D2R_WALL_TRANSPARENT_PASS=0`.
pub fn wall_transparent_pass_on() -> bool {
    std::env::var("D2R_WALL_TRANSPARENT_PASS").map_or(true, |v| v.trim() != "0")
}

/// Retail-matched minimum alpha for faded `WallTransparencyComponent` front hut walls while inside.
pub const WALL_TRANSPARENT_ALPHA: f32 = 0.35;
/// Retail-matched minimum alpha for standalone `WallTransparencyComponent` walls without a `VisualDataBox`
/// (e.g. Act I burning hut `cott7.json` `cottage07_front_01`, where the front stone
/// walls fade almost completely clear so the wooden beams and hero stay crisp).
pub const STANDALONE_WALL_ALPHA: f32 = 0.12;

/// Hovered `LitVersion == 1` warp doorway highlight (`D2R_WARP_HIGHLIGHT=0` off).
pub fn warp_highlight_on() -> bool {
    std::env::var("D2R_WARP_HIGHLIGHT").map_or(true, |v| v.trim() != "0")
}

/// The warp highlight stays this long after the last timed hover report: only a missed frame of the
/// harness hover (retail clears it as soon as the pointer leaves; the 0.25 s hold lingered about 0.5 s with the pick
/// latency). `D2R_WARP_HOVER_HOLD_MS=<ms>` sets another hold (250: the earlier value).
fn warp_hover_hold() -> f64 {
    static HOLD: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *HOLD.get_or_init(|| std::env::var("D2R_WARP_HOVER_HOLD_MS").ok().and_then(|v| v.trim().parse::<f64>().ok()).map_or(0.05, |ms| ms.max(0.) / 1000.))
}
/// Safety expiry for live per-frame hover reports (cleared on mouse leave via [`clear_warp_hover`]).
const LIVE_WARP_HOLD_S: f64 = 5.0;

#[derive(Clone, Copy)]
struct WarpHover {
    rel_hd: [f32; 2],
    act_hd: Option<[f32; 2]>,
    at: f64,
    live: bool,
}

static WARP_HOVER: std::sync::Mutex<Option<WarpHover>> = std::sync::Mutex::new(None);

/// A `LitVersion == 1` warp at player-relative HD offset
/// `(dx, dz) = (warp_subtile - player_subtile) * 2.0` is hovered. Adding `focus` (`unit_at`) in
/// [`RoofFade::frame`] yields the exact plan-local world HD position matching `bankDraws` in every act/level.
pub fn hover_warp_rel(rel_hd: [f32; 2], now: f64) {
    if !warp_highlight_on() {
        return;
    }
    if let Ok(mut g) = WARP_HOVER.lock() {
        *g = Some(WarpHover { rel_hd, act_hd: None, at: now, live: false });
    }
}

/// Live per-frame warp doorway hover from the connected client: carries the warp's fixed act HD position
/// (resolving directly against the active plan origin so player motion never shifts it) and stays active
/// across slow streaming frames until [`clear_warp_hover`] is called on mouse leave.
pub fn hover_warp_live(rel_hd: [f32; 2], act_hd: Option<[f32; 2]>, now: f64) {
    if !warp_highlight_on() {
        return;
    }
    if let Ok(mut g) = WARP_HOVER.lock() {
        *g = Some(WarpHover { rel_hd, act_hd, at: now, live: true });
    }
}

/// Clears the active warp doorway hover immediately when the pointer leaves the warp.
pub fn clear_warp_hover() {
    if let Ok(mut g) = WARP_HOVER.lock() {
        *g = None;
    }
}

fn active_warp_hover(focus: [f32; 3], now: f64) -> Option<[f32; 2]> {
    if !warp_highlight_on() {
        return None;
    }
    let h = WARP_HOVER.lock().ok()?.as_ref().copied()?;
    let hold = if h.live { LIVE_WARP_HOLD_S } else { warp_hover_hold() };
    if now < h.at || now - h.at > hold {
        return None;
    }
    if let (Some(act), Some(origin)) = (h.act_hd, super::generated::with_plan(|p| p.origin_tiles)) {
        Some(crate::object_pick::actors::act_to_plan_hd(act, origin))
    } else {
        Some([focus[0] + h.rel_hd[0], focus[2] + h.rel_hd[1]])
    }
}

/// One placed draw candidate in a window's `bankDraws` for hovered `LitVersion == 1` warp doorway highlighting.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpDraw {
    pub mesh: usize,
    pub pos: [f32; 3],
    pub is_doorway: bool,
    pub is_terrain: bool,
    pub is_floor: bool,
}

/// Whether a world draw's entity/source name represents a warp doorway, stairs, cave entrance, or trapdoor
/// (matching CASC presets: `entrance01_01`, `stairs03_01`, `stairs_down01_01`, `entrance_cliff_structure01_01`, etc.).
pub fn is_warp_doorway_entity(entity: &str, source: &str) -> bool {
    let e = entity.to_ascii_lowercase();
    let s = source.to_ascii_lowercase();
    if e == "terrain" || e.starts_with("terrain_") || s.ends_with("/terrain.model") || s.contains("terrain_lod") {
        return false;
    }
    let has = |kw: &str| e.contains(kw) || s.contains(kw);
    has("stair") || has("entrance") || has("warp") || has("hatch") || has("trapdoor") || has("portal") || has("exit") || has("archway") || has("doorway")
}

pub fn warp_draws(bank_draws: &[Value]) -> Vec<WarpDraw> {
    let mut out = Vec::with_capacity(bank_draws.len());
    for (i, d) in bank_draws.iter().enumerate() {
        let entity = d["entity"].as_str().unwrap_or_default();
        let source = d["source"].as_str().unwrap_or_default();
        let el = entity.to_ascii_lowercase();
        let sl = source.to_ascii_lowercase();
        let is_terrain = el == "terrain" || el.starts_with("terrain_") || sl.ends_with("/terrain.model") || sl.contains("terrain_lod");
        let is_doorway = is_warp_doorway_entity(entity, source);
        let is_floor = d["floorModel"].as_bool().unwrap_or(false);
        let pos = world_pos(&d["world"]);
        if pos[0].is_finite() && pos[2].is_finite() {
            out.push(WarpDraw { mesh: i + 1, pos, is_doorway, is_terrain, is_floor });
        }
    }
    out
}

/// Select the doorway/stairs draw indices around hovered warp world HD position `warp_hd`.
/// Prefers explicit doorway/stairs/entrance entities within 24 HD units; falls back to the nearest non-terrain,
/// non-floor architectural entity within 14 HD units if no keyword-matched entity is nearby.
pub fn select_warp_highlight_meshes(draws: &[WarpDraw], warp_hd: [f32; 2]) -> BTreeSet<usize> {
    const DOORWAY_RADIUS_SQ: f32 = 24.0 * 24.0;
    const FALLBACK_RADIUS_SQ: f32 = 14.0 * 14.0;
    let d2 = |p: [f32; 3]| (p[0] - warp_hd[0]).powi(2) + (p[2] - warp_hd[1]).powi(2);
    let mut out = BTreeSet::new();
    for d in draws {
        if d.is_doorway && d2(d.pos) <= DOORWAY_RADIUS_SQ {
            out.insert(d.mesh);
        }
    }
    if out.is_empty() {
        if let Some(best) = draws
            .iter()
            .filter(|d| !d.is_terrain && !d.is_floor && d2(d.pos) <= FALLBACK_RADIUS_SQ)
            .min_by(|a, b| d2(a.pos).total_cmp(&d2(b.pos)))
        {
            let bp = best.pos;
            for d in draws {
                if !d.is_terrain && !d.is_floor && (d.pos[0] - bp[0]).powi(2) + (d.pos[2] - bp[2]).powi(2) <= 1.0 {
                    out.insert(d.mesh);
                }
            }
        }
    }
    out
}

/// One fading entity of one window: its draws (`ModelFacts::mesh` numbers = `bankDraws` index + 1), keep-shadow,
/// whether it is a `WallTransparencyComponent` front wall, and its placement world position `[x, y, z]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub target: String,
    pub meshes: Vec<usize>,
    /// The preset's `ghostShadows` (descriptor word24 bit 0, keep-shadow). It decides only for regular-query parts
    /// (no FadeTarget): a FadeTarget part is drawn by the special caster query at opacity 1.0 whatever this bit says
    /// (tavern-shadow, [`directional_caster`]); a wall-transparency fade sets word24 0x11 at run time.
    pub keep_shadow: bool,
    pub wall_transparency: bool,
    pub pos: [f32; 3],
    /// fade: the linked wall tile (preset origin + `wallTileLocalCoord`); `None`: `floor(pos / 10)`.
    pub wall_tile: Option<[i64; 2]>,
}

impl Entity {
    /// fade: the tile the original reads the entity's wall cell from (linked tile, else `floor(world / 10)`).
    pub fn wall_cell(&self) -> [i64; 2] {
        self.wall_tile.unwrap_or([(self.pos[0] / 10.).floor() as i64, (self.pos[2] / 10.).floor() as i64])
    }
}

/// fade: the ramp time of every WallTransparency target change (SOURCE: the D2R wall-transparency update writes
/// start = current, target, elapsed 0, duration 0.5). The target alpha
/// of an occluding cell is the settings value `transparentWallAlpha` (installed 0.5; code default 0.7), see
/// `Wall2Regions::wall_alpha`.
pub const WALL2_RAMP_S: f32 = 0.5;

/// fade: one wall entity's fade: the current alpha, the ramp start, the target and the time since the target was
/// set (the original's start / target / elapsed / duration record).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallFade {
    pub value: f32,
    pub start: f32,
    pub target: f32,
    pub elapsed: f32,
}

impl WallFade {
    const OPAQUE: Self = Self { value: 1., start: 1., target: 1., elapsed: WALL2_RAMP_S };
    /// A new target restarts the 0.5 s ramp from the current value; the same target keeps the running ramp.
    fn retarget(&mut self, target: f32) {
        if target != self.target {
            *self = Self { value: self.value, start: self.value, target, elapsed: 0. };
        }
    }
    fn step(&mut self, dt: f32) {
        self.elapsed = (self.elapsed + dt.max(0.)).min(WALL2_RAMP_S);
        self.value = self.start + (self.target - self.start) * (self.elapsed / WALL2_RAMP_S);
    }
}

/// The colour passes of a fading entity at instance fade `fade`: `None` while opaque (`fade >= 1`); otherwise its
/// draws leave the opaque passes and `Some(alpha)` gives the constant alpha of the semi-transparent stand-in pass
/// (`None` inside: not drawn). Shadow casters are not affected (see `Entity::keep_shadow`).
pub fn fading_colour(e: &Entity, fade: f32, wall2: bool, transparent_pass: bool) -> Option<Option<f32>> {
    if fade >= 1. {
        return None;
    }
    if !transparent_pass {
        return Some(None);
    }
    let alpha = fading_alpha(e, fade, wall2);
    Some((alpha > 0.02).then_some(alpha))
}

/// The directional casters one entity issues, per shadow state. `key` is S0 (pass key 0x2000,
/// `ps_models_shadows_p`, slice 0); `character` is S270 (key 0x4000, `ps_models_shadows_dither_p`, slice 1, also
/// gated by the part's `shadowMask & 0xc`). The value is the bank opacity the caster draws with (`None`: no item).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalCaster {
    pub key: Option<f32>,
    pub character: Option<f32>,
}

/// The item assembler emits no caster below an opacity of 2^-23.
pub const CASTER_OPACITY_MIN: f32 = 1.0 / 8_388_608.0;

/// Directional caster selection (STATIC) depends on whether the entity has a fade target
/// and, for regular casters, on the opacity and shadow flags.
///
/// - `fade_target`: the entity has a `FadeTargetComponent`. The regular query excludes it; the special query
///   requires it, stores opacity 1.0 and issues S0 only (with the shadow proxy). Result: a whole key caster.
/// - Otherwise (regular query): opacity = 1.0 when `word24 & 0x10`, else `min(ch0, ch1)`; below 2^-23 no item; below
///   1.0 the pass rewrite of a Standard material keeps the shadow keys only with the keep-shadow
///   bit (word24 bit 0, or bit 1 when `word24 & 4`). The S270 state reads the fade in its dither program.
pub fn directional_caster(fade_target: bool, word24: u16, ch0: f32, ch1: f32) -> DirectionalCaster {
    const NONE: DirectionalCaster = DirectionalCaster { key: None, character: None };
    if fade_target {
        return DirectionalCaster { key: Some(1.0), character: None };
    }
    let opacity = if word24 & 0x10 != 0 { 1.0 } else { ch0.min(ch1) };
    if opacity < CASTER_OPACITY_MIN {
        return NONE;
    }
    let keep = if word24 & 4 == 0 { word24 & 1 != 0 } else { word24 & 2 != 0 };
    if opacity < 1.0 && !keep {
        return NONE;
    }
    DirectionalCaster { key: Some(opacity), character: Some(opacity) }
}

/// Whether a fading entity's map casters (slice 0 only on the host) leave while it fades.
/// `box_fade` is the FadeTarget channel, `wall_fade` the wall-transparency channel (1.0 when not fading). With
/// `D2R_ROOF_KEEP_SHADOW=0` (`original = false`) the earlier, non-original rule applies.
pub fn fading_shadowless(e: &Entity, box_fade: f32, wall_fade: f32, wall2: bool, original: bool) -> bool {
    if !original {
        return !e.keep_shadow && (!wall2 || box_fade < 1.);
    }
    // `ghostShadows` sets word24 bit 0. An active wall-transparency fade sets bits 0 and 4 (0x11)
    // until both channels return to 1.0.
    let mut word24 = u16::from(e.keep_shadow);
    if e.wall_transparency && wall_fade < 1. {
        word24 |= 0x11;
    }
    directional_caster(!e.target.is_empty(), word24, wall_fade, box_fade).key.is_none()
}

/// The value the fade rows write into CB2[19].z: the instance fade itself with Wall2 (the original
/// fade channel); without Wall2 the stand-in wall floor of [`fading_colour`] stays (host policy).
pub fn fading_alpha(e: &Entity, fade: f32, wall2: bool) -> f32 {
    if wall2 {
        fade.clamp(0., 1.)
    } else {
        let floor_alpha = if e.wall_transparency {
            if e.target.is_empty() { STANDALONE_WALL_ALPHA } else { WALL_TRANSPARENT_ALPHA }
        } else {
            0.0
        };
        floor_alpha + (1. - floor_alpha) * fade.clamp(0., 1.)
    }
}

/// The original fade rows (layer depth, weighted colour, ghost depth dither, AO weight settle) on
/// windows whose pipeline has them; `D2R_ROOF_GHOST=0` = the constant-alpha stand-in (A/B switch).
pub fn ghost_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_ROOF_GHOST").map_or(true, |v| v.trim() != "0"))
}

/// One `ChangeVisibilityOnDataEventComponent` entity (`popGroup > 0`, e.g. River of Flame knight statue heads).
#[derive(Clone, Debug, PartialEq)]
pub struct DataEventEntity {
    pub pop_group: i64,
    pub visible_on_event: bool,
    pub meshes: Vec<usize>,
    pub pos: [f32; 3],
}

fn world_pos(world: &Value) -> [f32; 3] {
    let row3 = &world[3];
    [
        row3[0].as_f64().unwrap_or(0.0) as f32,
        row3[1].as_f64().unwrap_or(0.0) as f32,
        row3[2].as_f64().unwrap_or(0.0) as f32,
    ]
}

/// The fading entities of a window's `bankDraws`, keyed by (entity name, world as text): the draws of one placed
/// entity share both. Includes standalone `WallTransparencyComponent` entities (empty `target`, e.g. `cott7.json`).
pub fn entities(bank_draws: &[Value]) -> BTreeMap<(String, String), Entity> {
    let mut out: BTreeMap<(String, String), Entity> = BTreeMap::new();
    for (i, d) in bank_draws.iter().enumerate() {
        let target = d["fadeTarget"].as_str().unwrap_or_default();
        let wall_transparency = d["wallTransparency"].as_bool().unwrap_or(false);
        if target.is_empty() && !wall_transparency {
            continue;
        }
        let key = (d["entity"].as_str().unwrap_or_default().to_owned(), d["world"].to_string());
        let pos = world_pos(&d["world"]);
        let e = out.entry(key).or_insert_with(|| Entity {
            target: target.to_owned(),
            meshes: Vec::new(),
            keep_shadow: d["ghostShadows"].as_bool().unwrap_or(false),
            wall_transparency,
            pos,
            wall_tile: d["wallTile"].as_array().and_then(|t| Some([t.first()?.as_i64()?, t.get(1)?.as_i64()?])),
        });
        e.meshes.push(i + 1);
    }
    out
}

/// Extracts List-2 floor-model draw indices (`ModelFacts::mesh` = `i + 1`) from `bankDraws`
/// (`floorModel == true` OR root `ExtendedData.modelType == 2`).
pub fn floor_models(bank_draws: &[Value]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for (i, d) in bank_draws.iter().enumerate() {
        let flagged = d["floorModel"].as_bool().unwrap_or(false);
        let type2 = d["source"].as_str().is_some_and(|s| crate::map_grunge_mask::floor_model(s) == Some(true));
        if flagged || type2 {
            out.insert(i + 1);
            // Each distinct floor-model source once (which placements turn the floor depth separation on).
            static SEEN: std::sync::Mutex<Option<BTreeSet<String>>> = std::sync::Mutex::new(None);
            let src = d["source"].as_str().unwrap_or_default().to_owned();
            if let Ok(mut seen) = SEEN.lock()
                && seen.get_or_insert_with(BTreeSet::new).insert(src.clone())
            {
                eprintln!("regress floor model: {src} (floorModel {flagged}, root modelType 2 {type2})");
            }
        }
    }
    out
}

/// Batch 16A window model bounds in the draw test (default on); `D2R_WINDOW_MODEL_BOUNDS=0` restores the bare
/// terrain window test for before/after captures (L18map).
pub fn model_bounds_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_WINDOW_MODEL_BOUNDS").map_or(true, |v| v.trim() != "0"))
}

/// Computes the world XZ bounds `[min_x, min_z, max_x, max_z]` covering all `bankDraws` placements (with a
/// 48 HD overhang pad so large preset meshes like 120x110 HD Act II Sewer rooms never pop when their owner
/// corner window leaves the camera footprint).
pub fn model_bounds(bank_draws: &[Value]) -> Option<[f32; 4]> {
    const PAD: f32 = 48.0;
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    let mut any = false;
    for d in bank_draws {
        let p = world_pos(&d["world"]);
        if p[0].is_finite() && p[2].is_finite() {
            b[0] = b[0].min(p[0] - PAD);
            b[1] = b[1].min(p[2] - PAD);
            b[2] = b[2].max(p[0] + PAD);
            b[3] = b[3].max(p[2] + PAD);
            any = true;
        }
    }
    any.then_some(b)
}

/// Extracts `ChangeVisibilityOnDataEventComponent` entities (`popGroup > 0`) from `bankDraws`.
pub fn data_events(bank_draws: &[Value]) -> BTreeMap<(String, String), DataEventEntity> {
    let mut out: BTreeMap<(String, String), DataEventEntity> = BTreeMap::new();
    for (i, d) in bank_draws.iter().enumerate() {
        let Some(pop_group) = d["dataEventPopGroup"].as_i64().filter(|&g| g > 0) else { continue };
        let Some(visible_on_event) = d["visibleOnEvent"].as_bool() else { continue };
        let key = (d["entity"].as_str().unwrap_or_default().to_owned(), d["world"].to_string());
        let pos = world_pos(&d["world"]);
        let e = out.entry(key).or_insert_with(|| DataEventEntity { pop_group, visible_on_event, meshes: Vec::new(), pos });
        e.meshes.push(i + 1);
    }
    out
}

/// Synthetic `FadeSet` target ID for a standalone `WallTransparencyComponent` entity without a `VisualDataBox`.
fn standalone_target(window: &str, entity: &str, world: &str) -> String {
    format!("__wall:{window}:{entity}:{world}")
}

/// Whether a standalone `WallTransparencyComponent` wall at `wall_pos` occludes/frames the hero at `focus`
/// from camera `eye` (wall lies on the camera side of `focus` within a front-occlusion corridor).
pub fn standalone_wall_occludes(wall_pos: [f32; 3], focus: [f32; 3], eye: [f32; 3]) -> bool {
    let vx = eye[0] - focus[0];
    let vz = eye[2] - focus[2];
    let len = (vx * vx + vz * vz).sqrt();
    if !(len > 1e-3) {
        return false;
    }
    let (ux, uz) = (vx / len, vz / len);
    let dx = wall_pos[0] - focus[0];
    let dz = wall_pos[2] - focus[2];
    // Signed distance from focus toward camera (`along`) and perpendicular to camera ray (`lateral`).
    // Front cottage walls (`cott7.json` `cottage07_front_01` at center of a ~28x28 HD cottage) sit either
    // right around `focus` (`-6..+32` HD toward camera) within `±20` HD laterally.
    let along = dx * ux + dz * uz;
    let lateral = (dx * -uz + dz * ux).abs();
    along >= -8.0 && along <= 32.0 && lateral <= 22.0
}

/// Records key: (window key, entity, world text).
type Key = (String, String, String);

#[derive(Default)]
pub struct RoofFade {
    set: FadeSet<Key>,
    /// Per window: its fading entities (read once from the provenance when the window is bound).
    windows: BTreeMap<String, BTreeMap<(String, String), Entity>>,
    /// Per window: its `ChangeVisibilityOnDataEventComponent` entities (`popGroup > 0`).
    events: BTreeMap<String, BTreeMap<(String, String), DataEventEntity>>,
    /// Per window: draw candidates for hovered `LitVersion == 1` warp doorway highlighting.
    warp_draws: BTreeMap<String, Vec<WarpDraw>>,
    /// Triggered `popGroup` IDs (latch ON once hero walks between/past the group, e.g. River of Flame statues).
    triggered_groups: BTreeSet<i64>,
    said: BTreeSet<String>,
    /// fade: per `WallTransparencyComponent` entity, its wall fade.
    wall: BTreeMap<Key, WallFade>,
}

impl RoofFade {
    /// fade: step every `WallTransparencyComponent` entity from the Wall2 window cell of its tile around the
    /// player at `focus` (plan-local HD; tile = HD / 10): occluding cell -> `transparentWallAlpha`, cell with walls
    /// but none occluding -> 1, no wall tile or outside the 20x20 window -> unchanged. Each target change ramps
    /// linearly over [`WALL2_RAMP_S`]. Without regions every wall goes back to 1.
    pub fn step_walls(&mut self, regions: Option<&d2r_map::generation::wall2_regions::Wall2Regions>, focus: [f32; 3], dt: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let player = [(focus[0] / 10.).floor() as i64, (focus[2] / 10.).floor() as i64];
        let region = regions.map_or(0, |r| r.player_region(player));
        let alpha = regions.map_or(1., |r| r.wall_alpha.unwrap_or(d2r_map::generation::wall2_regions::WALL_ALPHA_DEFAULT));
        let mut fading = 0usize;
        for (k, entities) in &self.windows {
            for ((entity, world), e) in entities.iter().filter(|(_, e)| e.wall_transparency) {
                let key = (k.clone(), entity.clone(), world.clone());
                let st = self.wall.entry(key).or_insert(WallFade::OPAQUE);
                let tile = e.wall_cell();
                let cell = regions.and_then(|r| r.cell(tile, player, region));
                let outside_window = !d2r_map::generation::wall2_regions::Wall2Regions::in_window(tile, player);
                match (regions, cell) {
                    (None, _) | (_, Some(false)) => st.retarget(1.),
                    (_, Some(true)) => st.retarget(alpha),
                    (Some(_), None) if outside_window => st.retarget(1.),
                    (_, None) => {}
                }
                st.step(dt);
                if st.value < 1. {
                    fading += 1;
                }
            }
        }
        let line = format!("fade wall2 player tile {player:?} region {region}: {fading} wall entities below 1 (regions {}, transparentWallAlpha {alpha})", if regions.is_some() { "ready" } else { "pending" });
        if self.said.insert(line.clone()) {
            lines.push(line);
        }
        lines
    }

    /// One frame. `rows`: the source rows (window provenance); `inside`: the INSIDE boxes' targetIds;
    /// `focus` / `eye`: hero focus & camera eye world positions; `dt` seconds. Returns log lines (each said once).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self, rows: &BTreeMap<String, Arc<Value>>, inside: &[&str], focus: [f32; 3], eye: [f32; 3], dt: f32,
        models: &mut BTreeMap<String, StandardWindow>, casters: &mut BTreeMap<String, CasterWindow>,
        alpha: &mut BTreeMap<String, AlphaThresholdWindow>,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        if !on() {
            return lines;
        }
        // Windows bound since the last frame: their fading entities; unbound ones drop their records.
        let gone: Vec<String> = self.windows.keys().filter(|k| !models.contains_key(*k)).cloned().collect();
        for k in gone {
            if let Some(entities) = self.windows.remove(&k) {
                for (entity, world) in entities.keys() {
                    self.set.remove(&(k.clone(), entity.clone(), world.clone()));
                }
            }
            self.events.remove(&k);
            self.warp_draws.remove(&k);
            self.wall.retain(|key, _| key.0 != k);
        }
        let keys: Vec<String> = models.keys().cloned().collect();
        for k in keys {
            if self.windows.contains_key(&k) {
                continue;
            }
            let bank_draws = rows.get(&k).and_then(|r| r["provenance"]["bankDraws"].as_array());
            let entities = bank_draws.map(|d| entities(d)).unwrap_or_default();
            let evs = bank_draws.map(|d| data_events(d)).unwrap_or_default();
            let wdraws = bank_draws.map(|d| warp_draws(d)).unwrap_or_default();
            if let Some(d) = bank_draws {
                if let Some(m) = models.get_mut(&k) {
                    let fm = floor_models(d);
                    if !fm.is_empty() {
                        m.set_floor_models(&fm);
                    }
                    if let Some(mb) = model_bounds(d) {
                        m.set_model_bounds(mb);
                    }
                }
            }
            for ((entity, world), e) in &entities {
                let target = if e.target.is_empty() {
                    standalone_target(&k, entity, world)
                } else {
                    e.target.clone()
                };
                self.set.place((k.clone(), entity.clone(), world.clone()), &target);
            }
            if !entities.is_empty() && self.said.insert(format!("window {k}")) {
                let n: usize = entities.values().map(|e| e.meshes.len()).sum();
                lines.push(format!("roof window {k}: {} fading entities, {n} draws (targets {:?})", entities.len(),
                    entities.values().map(|e| e.target.as_str()).collect::<BTreeSet<_>>()));
            }
            self.windows.insert(k.clone(), entities);
            self.events.insert(k.clone(), evs);
            self.warp_draws.insert(k, wdraws);
        }
        // fade: the classic Wall2 occlusion of each wall entity's tile (D2R_WALL2_FADE=0: the camera corridor).
        let wall2 = d2r_map::generation::wall2_regions::wall2_fade_on();
        if wall2 {
            let regions = super::generated::wall2_regions();
            for l in self.step_walls(regions.as_deref(), focus, dt) {
                lines.push(l);
            }
        }
        // Standalone `WallTransparencyComponent` entities (without a `VisualDataBox`, e.g. burning hut `cott7.json`)
        // activate whenever the wall lies in front of the hero relative to the camera eye.
        let mut active_standalone: Vec<String> = Vec::new();
        for (k, entities) in self.windows.iter().filter(|_| !wall2) {
            for ((entity, world), e) in entities {
                if e.target.is_empty() && e.wall_transparency && standalone_wall_occludes(e.pos, focus, eye) {
                    active_standalone.push(standalone_target(k, entity, world));
                }
            }
        }
        let mut all_inside: Vec<&str> = Vec::with_capacity(inside.len() + active_standalone.len());
        all_inside.extend_from_slice(inside);
        all_inside.extend(active_standalone.iter().map(String::as_str));
        self.set.frame(&all_inside, dt);

        // `ChangeVisibilityOnDataEventComponent` (`popGroup > 0`, e.g. River of Flame knight statue heads):
        // compute each group's XZ centroid across resident windows.
        // River of Flame statue heads not turning with character position:
        // previously latched one-way at `dz <= 22.0` (larger than the 20 HD pair spacing in `bridgelava.json`),
        // triggering multiple pairs too early and never resetting when walking back south. Evaluate live per frame
        // with hysteresis around the pair's Z axis (`focus[2] <= cz + 4.0` turns heads to track hero walking north
        // past the statues; `focus[2] > cz + 10.0` or leaving corridor resets to neutral). Off: `D2R_DATA_EVENT_LIVE=0`.
        let live_data_event = std::env::var_os("D2R_DATA_EVENT_LIVE").is_none_or(|v| v != "0");
        let mut group_sums: BTreeMap<i64, ([f32; 2], usize)> = BTreeMap::new();
        for evs in self.events.values() {
            for e in evs.values() {
                let entry = group_sums.entry(e.pop_group).or_insert(([0.0, 0.0], 0));
                entry.0[0] += e.pos[0];
                entry.0[1] += e.pos[2];
                entry.1 += 1;
            }
        }
        for (pg, (sum, count)) in group_sums {
            if count == 0 {
                continue;
            }
            let cx = sum[0] / count as f32;
            let cz = sum[1] / count as f32;
            let dx = (focus[0] - cx).abs();
            if live_data_event {
                let was = self.triggered_groups.contains(&pg);
                let active = if was {
                    dx <= 55.0 && focus[2] <= cz + 10.0
                } else {
                    dx <= 40.0 && focus[2] <= cz + 4.0
                };
                if active && !was {
                    self.triggered_groups.insert(pg);
                    let line = format!("data_event popGroup {pg} turned at hero ({:.1}, {:.1}) near ({cx:.1}, {cz:.1})", focus[0], focus[2]);
                    if self.said.insert(line.clone()) {
                        lines.push(line);
                    }
                } else if !active && was {
                    self.triggered_groups.remove(&pg);
                }
            } else if !self.triggered_groups.contains(&pg) {
                let dz = (focus[2] - cz).abs();
                if dx <= 28.0 && dz <= 22.0 {
                    self.triggered_groups.insert(pg);
                    let line = format!("data_event popGroup {pg} triggered at hero ({:.1}, {:.1}) near ({cx:.1}, {cz:.1})", focus[0], focus[2]);
                    if self.said.insert(line.clone()) {
                        lines.push(line);
                    }
                }
            }
        }

        let transparent_pass = wall_transparent_pass_on();
        let keep_shadow = keep_shadow_on();
        let hovered_warp = active_warp_hover(focus, crate::object_pick::actors::door_anim::now());
        let warp_scalar = crate::object_pick::actors::door_anim::highlight_scalar_loaded().unwrap_or(0.35);
        for (k, entities) in &self.windows {
            let mut hidden = BTreeSet::new();
            let mut transparent = BTreeMap::new();
            let mut shadowless = BTreeSet::new();
            // `mesh -> (CB2[19].z fade, CB2[21].z settle, sort group = the entity)`.
            let ghost = ghost_on() && transparent_pass && models.get(k).is_some_and(|m| m.ghost_ready());
            let mut ghost_values: BTreeMap<usize, (f32, f32, u32)> = BTreeMap::new();
            for (gid, ((entity, world), e)) in entities.iter().enumerate() {
                let key = (k.clone(), entity.clone(), world.clone());
                let settle = if wall2 && e.target.is_empty() { 1. } else { self.set.get(&key).map_or(1., |r| r.ao_weight()) };
                let box_fade = if wall2 && e.target.is_empty() { 1. } else { self.set.get(&key).map_or(1., |r| r.instance_fade()) };
                // fade: a wall entity's alpha is its Wall2 value; with a FadeTarget too, the lower of the two
                // writers of the shared fade channel (HYPOTHESIS: the original's write order is UNRESOLVED).
                let wall_fade = if wall2 && e.wall_transparency { self.wall.get(&key).map_or(1., |v| v.value) } else { 1. };
                let fade = box_fade.min(wall_fade);
                if let Some(alpha) = fading_colour(e, fade, wall2, transparent_pass) {
                    hidden.extend(e.meshes.iter().copied());
                    if ghost {
                        let g = fading_alpha(e, fade, wall2);
                        for &m in &e.meshes {
                            ghost_values.insert(m, (g, settle, gid as u32));
                        }
                    } else if let Some(a) = alpha {
                        for &m in &e.meshes {
                            transparent.insert(m, a);
                        }
                    }
                    if fading_shadowless(e, box_fade, wall_fade, wall2, keep_shadow) {
                        shadowless.extend(e.meshes.iter().copied());
                    }
                } else if ghost && settle < 1. {
                    for &m in &e.meshes {
                        ghost_values.insert(m, (1., settle, gid as u32));
                    }
                }
            }
            if let Some(evs) = self.events.get(k) {
                for e in evs.values() {
                    let triggered = self.triggered_groups.contains(&e.pop_group);
                    let visible = if triggered { e.visible_on_event } else { !e.visible_on_event };
                    if !visible {
                        hidden.extend(e.meshes.iter().copied());
                        shadowless.extend(e.meshes.iter().copied());
                    }
                }
            }
            let mut changed = models.get_mut(k).is_some_and(|m| m.set_hidden(&hidden));
            if let Some(m) = models.get_mut(k) {
                changed |= m.set_transparent(&transparent);
                let ghost_changed = m.set_ghost(&ghost_values);
                if ghost_changed && !ghost_values.is_empty() {
                    let (fading, settling) = ghost_values.values().fold((0, 0), |(f, s), v| if v.0 < 1. { (f + 1, s) } else { (f, s + 1) });
                    let line = format!("roof_ghost window {k}: {fading} draws in the fade rows, {settling} settling (ready {}; D2R_ROOF_GHOST=0 = stand-in)", m.ghost_ready());
                    if self.said.insert(line.clone()) {
                        lines.push(line);
                    }
                }
                let hl = hovered_warp
                    .and_then(|pos| self.warp_draws.get(k).map(|d| select_warp_highlight_meshes(d, pos)))
                    .unwrap_or_default();
                if m.set_highlight(&hl, warp_scalar) && !hl.is_empty() {
                    let line = format!(
                        "warp_highlight window {k}: {} doorway draws highlighted, {} by the composer fields (scalar {warp_scalar:.2}; D2R_WARP_HIGHLIGHT=0 off, D2R_WARP_COMPOSER=1 composer)",
                        hl.len(),
                        m.composer_draws()
                    );
                    if self.said.insert(line.clone()) {
                        lines.push(line);
                    }
                }
            }
            // The alpha-tested parts (thatch: AlphaThreshold draws of the same packet) leave their passes too.
            if let Some(a) = alpha.get_mut(k) {
                changed |= a.set_hidden(&hidden, &shadowless);
            }
            if let Some(c) = casters.get_mut(k) {
                c.set_hidden(&shadowless);
            }
            if changed {
                let (standard, trans, at) = (
                    models.get(k).map_or(0, |m| m.hidden().len()),
                    models.get(k).map_or(0, |m| m.transparent_count()),
                    alpha.get(k).map_or(0, |a| a.hidden_count()),
                );
                let line = format!("roof window {k}: {} draws hidden ({standard} Standard, {trans} semi-transparent, {at} AlphaThreshold; inside {inside:?}; D2R_ROOF_FADE=0 / D2R_WALL_TRANSPARENT_PASS=0 off)", hidden.len());
                if self.said.insert(line.clone()) {
                    lines.push(line);
                }
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The draws of one placed fading entity group together; other draws are not records.
    #[test]
    fn fading_entities_from_bank_draws() {
        let w = json!([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [5., 0., 5., 1.]]);
        let draws = vec![
            json!({"entity": "walls", "world": w, "fadeTarget": "1870059252", "ghostShadows": false, "wallTransparency": true}),
            json!({"entity": "roof02", "world": w, "fadeTarget": "1870059252", "ghostShadows": false}),
            json!({"entity": "roof02", "world": w, "fadeTarget": "1870059252", "ghostShadows": false}),
            json!({"entity": "chimney", "world": w, "fadeTarget": "1870059252", "ghostShadows": true}),
        ];
        let e = entities(&draws);
        assert_eq!(e.len(), 3);
        let wall = &e[&("walls".to_owned(), w.to_string())];
        assert_eq!((wall.meshes.as_slice(), wall.wall_transparency), (&[1usize][..], true));
        let roof = &e[&("roof02".to_owned(), w.to_string())];
        assert_eq!((roof.meshes.as_slice(), roof.keep_shadow, roof.wall_transparency, roof.target.as_str()), (&[2usize, 3][..], false, false, "1870059252"));
        assert!(e[&("chimney".to_owned(), w.to_string())].keep_shadow);
    }

    /// A box-faded roof (Lut Gholein tavern `level02_01`, ghostShadows false) ramps its colour through the
    /// semi-transparent pass and leaves it at 0; a wall-transparency wall keeps its alpha floor without Wall2.
    #[test]
    fn fading_colour_ramps_and_hides_roofs() {
        let roof = Entity {
            target: "891859145".into(),
            meshes: vec![1, 2],
            keep_shadow: false,
            wall_transparency: false,
            pos: [313., 0., 102.],
            wall_tile: None,
        };
        assert_eq!(fading_colour(&roof, 1.0, false, true), None);
        assert_eq!(fading_colour(&roof, 0.5, false, true), Some(Some(0.5)));
        assert_eq!(fading_colour(&roof, 0.5, true, true), Some(Some(0.5)));
        // The fade rows take the fade itself (also 0, where the stand-in draws nothing).
        assert_eq!(fading_alpha(&roof, 0.0, false), 0.0);
        assert_eq!(fading_alpha(&roof, 0.25, true), 0.25);
        assert_eq!(fading_colour(&roof, 0.0, false, true), Some(None));
        assert_eq!(fading_colour(&roof, 0.5, false, false), Some(None));
        let wall = Entity { wall_transparency: true, ..roof.clone() };
        assert_eq!(fading_colour(&wall, 0.0, false, true), Some(Some(WALL_TRANSPARENT_ALPHA)));
        let standalone = Entity { target: String::new(), ..wall };
        assert_eq!(fading_colour(&standalone, 0.0, false, true), Some(Some(STANDALONE_WALL_ALPHA)));
    }

    /// Check both directional caster queries, including the opacity cutoff and keep-shadow flags.
    #[test]
    fn directional_caster_selection_follows_the_issuer() {
        let whole = |v: f32| DirectionalCaster { key: Some(v), character: Some(v) };
        let none = DirectionalCaster { key: None, character: None };
        // Special query: a FadeTarget part casts a whole key shadow at any fade, never the S270 state.
        for (w, c0, c1) in [(0u16, 1., 1.), (0, 1., 0.), (0, 0.5, 0.25), (1, 0., 0.), (0x10, 0., 0.)] {
            assert_eq!(directional_caster(true, w, c0, c1), DirectionalCaster { key: Some(1.0), character: None });
        }
        // Regular query: opacity min(ch0, ch1); the rewrite drops both shadow keys below 1 without keep-shadow.
        assert_eq!(directional_caster(false, 0, 1., 1.), whole(1.));
        assert_eq!(directional_caster(false, 0, 1., 0.5), none);
        assert_eq!(directional_caster(false, 1, 1., 0.5), whole(0.5));
        assert_eq!(directional_caster(false, 1, 0.25, 0.5), whole(0.25));
        // Keep-shadow is bit 1 instead of bit 0 when word24 bit 2 is set.
        assert_eq!(directional_caster(false, 0x4 | 1, 1., 0.5), none);
        assert_eq!(directional_caster(false, 0x4 | 2, 1., 0.5), whole(0.5));
        // Early-out below 2^-23 even with keep-shadow.
        assert_eq!(directional_caster(false, 1, 0., 1.), none);
        assert_eq!(directional_caster(false, 1, CASTER_OPACITY_MIN, 1.), whole(CASTER_OPACITY_MIN));
        // Caster-opacity bit 0x10 (wall transparency ORs 0x11): whole at any fade.
        assert_eq!(directional_caster(false, 0x11, 0.35, 1.), whole(1.));
        assert_eq!(directional_caster(false, 0x10, 0., 0.), whole(1.));
    }

    /// The Lut Gholein tavern roof (`level02_01`, FadeTarget 891859145, ghostShadows false) keeps
    /// its key caster through the whole box fade; the earlier rule (diagnostic) drops it.
    #[test]
    fn fading_roofs_and_walls_keep_their_key_casters() {
        let roof = Entity {
            target: "891859145".into(),
            meshes: vec![1, 2],
            keep_shadow: false,
            wall_transparency: false,
            pos: [313., 0., 102.],
            wall_tile: None,
        };
        for fade in [0.0, 0.5, 0.999] {
            for wall2 in [false, true] {
                assert!(!fading_shadowless(&roof, fade, 1., wall2, true), "fade {fade} wall2 {wall2}");
                assert!(fading_shadowless(&roof, fade, 1., wall2, false), "diagnostic fade {fade} wall2 {wall2}");
            }
        }
        // A standalone wall-transparency wall (no FadeTarget, regular query): word24 0x11 while it fades.
        let wall = Entity { target: String::new(), wall_transparency: true, ..roof.clone() };
        assert!(!fading_shadowless(&wall, 1., 0.35, true, true));
        assert!(!fading_shadowless(&wall, 1., 0.0, true, true));
        // A regular-query part fading without keep-shadow or the wall bit loses its casters.
        let plain = Entity { target: String::new(), wall_transparency: false, ..roof.clone() };
        assert!(fading_shadowless(&plain, 0.5, 1., true, true));
        assert!(!fading_shadowless(&Entity { keep_shadow: true, ..plain }, 0.5, 1., true, true));
    }

    #[test]
    fn wall2_fades_a_whole_wall_from_inside_only() {
        // Synthetic chamber (d2r-map fixture, not game data): logical 8x8 preset at tile (100, 200), a closed
        // chamber at tiles 102..106; its south wall row y = 206. Wall entities: three pieces of that wall, linked
        // and unlinked (floor(world / 10)), and one piece of a far wall outside the 20x20 window.
        let mut regions = d2r_map::generation::wall2_regions::fixture::chamber_regions([100, 200]);
        regions.wall_alpha = Some(0.5); // the installed transparentWallAlpha
        let w = |x: f32, z: f32| json!([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [x, 0., z, 1.]]);
        let draws = vec![
            json!({"entity": "wall_a", "world": w(1., 0.), "wallTransparency": true, "wallTile": [103, 206]}),
            json!({"entity": "wall_b", "world": w(1045., 2065.), "wallTransparency": true}),
            json!({"entity": "wall_c", "world": w(1., 0.), "wallTransparency": true, "wallTile": [105, 206]}),
            json!({"entity": "roof", "world": w(1045., 2045.), "fadeTarget": "7"}),
        ];
        let e = entities(&draws);
        assert_eq!(e[&("wall_a".to_owned(), w(1., 0.).to_string())].wall_cell(), [103, 206]);
        assert_eq!(e[&("wall_b".to_owned(), w(1045., 2065.).to_string())].wall_cell(), [104, 206]);
        let mut rf = RoofFade::default();
        rf.windows.insert("w0".to_owned(), e);
        let below = |rf: &RoofFade| rf.wall.values().filter(|v| v.value < 1.).count();
        // In front of the chamber (outside, south): nothing fades however close the hero stands.
        rf.step_walls(Some(&regions), [1045., 0., 2075.], 1.);
        assert_eq!(below(&rf), 0, "standing in front of a wall keeps every piece opaque");
        // Inside the chamber: all three pieces of the south wall fade together over 0.5 s to transparentWallAlpha.
        rf.step_walls(Some(&regions), [1045., 0., 2045.], 0.25);
        assert_eq!(below(&rf), 3, "the whole wall fades, not single elements");
        assert!(rf.wall.values().all(|v| (v.value - 0.75).abs() < 1e-4 && v.target == 0.5));
        rf.step_walls(Some(&regions), [1045., 0., 2045.], 1.);
        assert!(rf.wall.values().all(|v| (v.value - 0.5).abs() < 1e-6));
        // Leaving again: back to 1 over 0.5 s.
        rf.step_walls(Some(&regions), [1045., 0., 2075.], 0.25);
        assert!(rf.wall.values().all(|v| v.target == 1. && (v.value - 0.75).abs() < 1e-4));
        rf.step_walls(Some(&regions), [1045., 0., 2075.], 1.);
        assert_eq!(below(&rf), 0);
        // Leaving the 20x20 occlusion window while faded also restores opacity instead of staying stuck faded.
        rf.step_walls(Some(&regions), [1045., 0., 2045.], 1.);
        assert_eq!(below(&rf), 3);
        rf.step_walls(Some(&regions), [1045., 0., 1955.], 1.);
        assert_eq!(below(&rf), 0, "walls outside the 20x20 window return to opaque");
        // The roof (no WallTransparency) has no Wall2 state.
        assert_eq!(rf.wall.len(), 3);
    }

    #[test]
    fn statue_head_pop_group_turns_and_resets_live() {
        let mk_world = |x: f32, z: f32| json!([[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [x, 0., z, 1.]]);
        let draws = vec![
            json!({"entity": "statue01_frontleft_neutral", "world": mk_world(105.4, 135.3), "dataEventPopGroup": 1, "visibleOnEvent": false}),
            json!({"entity": "statue01_frontleft_turned", "world": mk_world(105.4, 135.3), "dataEventPopGroup": 1, "visibleOnEvent": true}),
            json!({"entity": "statue01_midleft_neutral", "world": mk_world(105.4, 115.2), "dataEventPopGroup": 2, "visibleOnEvent": false}),
            json!({"entity": "statue01_midleft_turned", "world": mk_world(105.4, 115.2), "dataEventPopGroup": 2, "visibleOnEvent": true}),
        ];
        let mut rf = RoofFade::default();
        rf.events.insert("w0".to_owned(), data_events(&draws));
        assert_eq!(rf.events["w0"].len(), 4);
        let rows = BTreeMap::new();
        let mut models = BTreeMap::new();
        let mut alpha = BTreeMap::new();
        let mut casters = BTreeMap::new();
        // Far south of front pair (z=160): neither pair triggered.
        rf.frame(&rows, &[], [120., 0., 160.], [150., 60., 190.], 0.016, &mut models, &mut alpha, &mut casters);
        assert!(!rf.triggered_groups.contains(&1) && !rf.triggered_groups.contains(&2));
        // Walk up to front pair (z=135): only popGroup 1 turns, popGroup 2 (20 HD north) stays neutral!
        rf.frame(&rows, &[], [120., 0., 135.], [150., 60., 165.], 0.016, &mut models, &mut alpha, &mut casters);
        assert!(rf.triggered_groups.contains(&1) && !rf.triggered_groups.contains(&2));
        // Walk up to mid pair (z=115): both 1 and 2 turned.
        rf.frame(&rows, &[], [120., 0., 115.], [150., 60., 145.], 0.016, &mut models, &mut alpha, &mut casters);
        assert!(rf.triggered_groups.contains(&1) && rf.triggered_groups.contains(&2));
        // Walk back south past front pair (z=150): both reset cleanly to neutral!
        rf.frame(&rows, &[], [120., 0., 150.], [150., 60., 180.], 0.016, &mut models, &mut alpha, &mut casters);
        assert!(!rf.triggered_groups.contains(&1) && !rf.triggered_groups.contains(&2));
    }

    #[test]
    fn warp_doorway_highlight_selects_only_doorway_mesh() {
        let mk = |entity: &str, source: &str, x: f32, z: f32, floor: bool| {
            json!({
                "entity": entity,
                "source": source,
                "floorModel": floor,
                "world": [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [x, 0., z, 1.]]
            })
        };
        let draws = vec![
            mk("terrain", "data/hd/env/preset/act1/caves/cavedr1/terrain.model", 0.0, 0.0, false),
            mk("entrance01_01", "data/hd/env/model/act1/caves/entrance01.model", 19.5, 61.5, true),
            mk("rock_small01_08", "data/hd/env/model/act1/caves/rock_small01.model", 23.2, 57.6, true),
            mk("stairs03_01", "data/hd/env/model/act1/catacomb/stairs03.model", 146.0, 150.0, false),
            mk("skull01_05", "data/hd/env/model/act2/sewer/skull01.model", 148.0, 151.0, true),
            mk("entrance_cliff_structure01_01", "data/hd/env/model/expansion/icecave/entrance_cliff_structure01.model", 343.8, 309.2, true),
        ];
        let wd = warp_draws(&draws);
        // Cave entrance warp at (20, 62): highlights ONLY mesh 2 (`entrance01_01`), NOT rock/terrain!
        assert_eq!(select_warp_highlight_meshes(&wd, [20.0, 62.0]), BTreeSet::from([2usize]));
        // Catacombs stairs at (146, 150): highlights ONLY mesh 4 (`stairs03_01`), NOT nearby skull!
        assert_eq!(select_warp_highlight_meshes(&wd, [146.0, 150.0]), BTreeSet::from([4usize]));
        // Act V Ice Cave entrance at (344, 309): highlights ONLY mesh 6 (`entrance_cliff_structure01_01`)!
        assert_eq!(select_warp_highlight_meshes(&wd, [344.0, 309.0]), BTreeSet::from([6usize]));
        // Far away from any doorway: highlights nothing!
        assert!(select_warp_highlight_meshes(&wd, [900.0, 900.0]).is_empty());
    }

    #[test]
    fn warp_hover_expires_on_session_clock_wrap_and_clears_idempotently() {
        clear_warp_hover();
        hover_warp_live([10.0, 20.0], None, 120.0);
        assert_eq!(active_warp_hover([100.0, 0.0, 200.0], 121.0), Some([110.0, 220.0]));
        // World clock restarted at 0.0 in the next session: stale timestamp must not match.
        assert_eq!(active_warp_hover([100.0, 0.0, 200.0], 0.5), None);
        clear_warp_hover();
        clear_warp_hover();
        assert_eq!(active_warp_hover([100.0, 0.0, 200.0], 121.0), None);
    }
}
