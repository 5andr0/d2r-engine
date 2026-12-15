//! Per-area original environment fed into the streamed terrain pass (886).
//!
//! Milestone 2: the environment follows the original runtime model:
//! - active biome = biome of the focus room: top-level preset `biomeFilename`
//!   or the per-act generated-room table; hard switch of all six profiles;
//! - classic day/night clock (128 ticks/degree, 25 Hz, night x2) and the
//!   triangular time-of-day crossfade between neighbouring profiles; fields are
//!   weighted sums, key orientation nlerp;
//! - visual boxes: AABB trigger on the focus point, 0.5 s linear fade, lerp
//!   push (wA/wB); enableGlobalLights / enableIBL choose box or outdoor weights;
//! - exposure CB10[0].x = .18/((2^EV*10)/65) with the lightMask==1 adaptation.
//!
//! Banks still go through the canonical SourceBank setter (camera, time,
//! flags); this module supplies its environment rows and writes the blended
//! key-light view direction over the setter's hard-coded day vector.
//!
//! Terrain PS (6bf62d4e) registers written: PS CB0 row0 (iblIntensity, global
//! attenuation gate 0, 1, 1), rows1..9 biome `.sh3`; PS CB1 rows0..3 (count 1,
//! key color, diffuse/specular/power/shadow-select 0, view direction); VS/PS
//! CB10[0].x exposure. Not written (passes absent): shadow map/filter rows,
//! global-attenuation gate/t44, light volumes. Fog belongs to the atmosphere
//! pass (885).
use crate::map_terrain::{BANK_BYTES, BankRing, MapSetterRows, TerrainWindow, UNIT_LIGHT_FLAG};
use crate::standard_rock_component::{AuthoredFrame, patch_map_bank45};
use crate::{Error, Result, need};
use d2r_map::environment::{self as env, AreaIndex, Biome, Blended, BoxFade, BoxFlags, EnvironmentData, GameClock, TimeOfDay, Unresolved};
use d2r_map::generation::piece_environment::{BoxKey, PieceEnvironmentSet};
use serde_json::json;
use std::path::Path;

fn bad(s: impl ToString) -> Error {
    Error::Invalid(format!("map environment: {}", s.to_string()))
}
fn envr(e: env::Error) -> Error {
    bad(e)
}

pub const CB0_PS: usize = 14 * 1536;
pub const CB1_PS: usize = 15 * 1536;
pub const DIRECTION_AT: usize = CB1_PS + 48;
pub const FLAGS_AT: usize = 16 * 1536 + 320;
/// PS CB10[49].x = characterShadowDarkness (910 item 5; read by the shadow receiver).
pub const CHARACTER_DARKNESS_AT: usize = 24 * 1536 + 49 * 16;
/// VS/PS CB10[55] = weather wind (normalised windDirection.xyz, windScale).
pub const WIND_VS_AT: usize = 10 * 1536 + 55 * 16;
pub const WIND_PS_AT: usize = 24 * 1536 + 55 * 16;
/// Byte ranges this module may change relative to the canonical setter.
pub const ENVIRONMENT_RANGES: [std::ops::Range<usize>; 7] = [
    CB0_PS..CB0_PS + 160,
    CB1_PS..CB1_PS + 64,
    10 * 1536..10 * 1536 + 4,
    24 * 1536..24 * 1536 + 4,
    CHARACTER_DARKNESS_AT..CHARACTER_DARKNESS_AT + 4,
    WIND_VS_AT..WIND_VS_AT + 16,
    WIND_PS_AT..WIND_PS_AT + 16,
];
pub const STREAMED_ASSEMBLY: &str = "artifacts/blood-moor-endless151/pipeline17/region-5/assembly.json";
pub const EXTRACTED_DATA: &str = ".local/extracted";
/// Blood Moor: levels.txt Act 0, Id 2.
pub const BLOOD_MOOR: (u32, u32) = (0, 2);
/// Traversal focus height (843 camera target y).
pub const FOCUS_Y: f32 = 2.0;

/// Index identity. Pinned region: the fixed region-5 assembly hash (unchanged).
/// Generated (908, `generated_keys` = `PieceEnvironmentSet::box_keys`): the
/// composite per-piece identity is AUTHORED, so the hash does not apply; one
/// stable key per joined visual box is required instead.
pub fn check_identity(index: &AreaIndex, generated_keys: Option<&[BoxKey]>) -> Result<()> {
    match generated_keys {
        None => need(index.assembly_sha256 == env::STREAMED_ASSEMBLY_SHA, "streamed assembly identity"),
        Some(keys) => need(keys.len() == index.visual_boxes.len(), "one generated box key per visual box"),
    }
}
/// Fade state carried across a re-join: each new box takes the fade of the
/// same key, new boxes start faded out.
pub fn remap_fades(old_keys: &[BoxKey], old: &[BoxFade], new_keys: &[BoxKey]) -> Vec<BoxFade> {
    let by_key: std::collections::BTreeMap<BoxKey, BoxFade> = old_keys.iter().copied().zip(old.iter().copied()).collect();
    new_keys.iter().map(|k| by_key.get(k).copied().unwrap_or(BoxFade { weight: 0., inside: false })).collect()
}
/// Load the biomes (and their profiles) and box profiles of `index` not yet in `data`.
fn load_missing(root: &Path, data: &mut EnvironmentData, index: &AreaIndex) -> Result<()> {
    let mut biomes: Vec<&str> = index.preset_biome.values().chain(index.tile_biomes.values()).map(String::as_str).chain(std::iter::once(index.level_biome.as_str())).filter(|b| !data.biomes.contains_key(*b)).collect();
    biomes.sort();
    biomes.dedup();
    let mut read = env::file_reader(root.join(EXTRACTED_DATA));
    if !biomes.is_empty() {
        let more = EnvironmentData::load(&biomes, &mut read).map_err(envr)?;
        data.biomes.extend(more.biomes);
        for (k, v) in more.profiles {
            data.profiles.entry(k).or_insert(v);
        }
    }
    for path in index.visual_boxes.iter().map(|b| b.filename.as_str()).filter(|p| !p.is_empty()).collect::<std::collections::BTreeSet<_>>() {
        data.load_profile(path, &mut read).map_err(envr)?;
    }
    Ok(())
}

/// The setter rows carry IBL intensity 0;
/// `NOIBL_DIRTY` makes the next `update()` rebuild them.
pub static NOIBL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static NOIBL_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Assassin Cloak of Shadows (skills.txt 264, states.txt 153 `cloak_of_shadows`): ambient sky/sunlight darkening.
static CLOAK_OF_SHADOWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Off switch for Cloak of Shadows ambient darkening: `D2R_CLOAK_DARKNESS=0`.
pub fn cloak_darkness_on() -> bool {
    std::env::var_os("D2R_CLOAK_DARKNESS").is_none_or(|v| v != "0")
}

/// Publish whether any unit in the active world holds `states.txt` 153 (`cloak_of_shadows`).
pub fn set_cloak_of_shadows(active: bool) {
    CLOAK_OF_SHADOWS.store(active, std::sync::atomic::Ordering::Relaxed);
}

/// Resets session-scoped environment globals (`CLOAK_OF_SHADOWS` and published character shadow
/// orientation) at a session boundary so lighting or shadow direction from one world never leaks
/// into the lobby or the next joined game. Idempotent.
pub fn reset_session_state() {
    CLOAK_OF_SHADOWS.store(false, std::sync::atomic::Ordering::Relaxed);
    #[cfg(feature = "map-shadow")]
    publish_character_orientation(None);
}

const CLOAK_FADE_IN_S: f32 = 0.45;
const CLOAK_FADE_OUT_S: f32 = 0.60;
const CLOAK_IBL_ATTENUATION: f32 = 0.80;
const CLOAK_KEY_ATTENUATION: f32 = 0.85;

/// Environment setter rows from a blended environment and the biome SH.
/// The exposure container is produced (`captured_inputs::exposure_container`):
/// the setter reads only its exposure float (bytes 1552..1556). The rest of the former
/// container held an unrelated camera bank that no setter reads.
pub fn setter_rows(b: &Blended, biome: &Biome) -> Result<MapSetterRows> {
    let mut sh = [0u8; 144];
    for (i, c) in biome.sh.iter().enumerate() {
        for (j, v) in c.iter().chain(std::iter::once(&0.0)).enumerate() {
            sh[i * 16 + j * 4..i * 16 + j * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let mut day = [0u8; 80];
    let mut put = |at: usize, v: [u32; 4]| {
        for (k, w) in v.iter().enumerate() {
            day[at + k * 4..at + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
    };
    let f = f32::to_bits;
    let ibl = if NOIBL.load(std::sync::atomic::Ordering::Relaxed) { 0.0 } else { b.ibl_intensity };
    put(0, [f(ibl), 0, f(1.0), f(1.0)]);
    put(16, [1, 0, 0, 0]);
    put(32, [f(b.key_color[0]), f(b.key_color[1]), f(b.key_color[2]), f(1.0)]);
    put(48, [f(b.key_diffuse), f(b.key_specular), f(b.key_power), 0]);
    let exposure = d2r_map::captured_inputs::exposure_container(env::exposure_scalar(b.exposure_value)).map_err(bad)?;
    need(sh.chunks_exact(4).chain(day.chunks_exact(4)).all(|b| f32::from_le_bytes(b.try_into().unwrap()).is_finite()), "finite environment rows")?;
    Ok(MapSetterRows { sh, day, exposure })
}

/// Key-light direction in the setter's view basis (view * reflectZ).
pub fn view_direction(world: [f32; 3], frame: &AuthoredFrame) -> [f32; 4] {
    let mut reflected = d2r_animation::identity();
    reflected[10] = -1.;
    let vr = d2r_animation::multiply(&frame.view, &reflected);
    let v = [world[0], world[1], world[2], 0.];
    std::array::from_fn(|c| v[0] * vr[c] + v[1] * vr[4 + c] + v[2] * vr[8 + c] + v[3] * vr[12 + c])
}
/// CB10[49].x = the blended characterShadowDarkness (910 item 5;
/// corrects 886's "directional secondary" reading).
pub fn patch_character_darkness(bank: &mut [u8], darkness: f32) -> Result<()> {
    need(bank.len() == BANK_BYTES && darkness.is_finite(), "whole bank and finite character shadow darkness")?;
    bank[CHARACTER_DARKNESS_AT..CHARACTER_DARKNESS_AT + 4].copy_from_slice(&darkness.to_le_bytes());
    Ok(())
}
/// VS/PS CB10[55] = the blended weather wind row (normalised windDirection.xyz, windScale).
pub fn patch_wind(bank: &mut [u8], wind: [f32; 4]) -> Result<()> {
    need(bank.len() == BANK_BYTES && wind.iter().all(|v| v.is_finite()), "whole bank and finite wind row")?;
    for at in [WIND_VS_AT, WIND_PS_AT] {
        for (k, v) in wind.iter().enumerate() {
            bank[at + k * 4..at + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(())
}
/// PS CB1 rows of one directional set (10 rows): row 0 =
/// (count u32, 0, 0, 0); per light (colour, 1), (diffuse, specular, power,
/// shadow-select), (view-space direction, 0). The single-light form equals the
/// canonical setter's rows (count 1, key light).
pub fn cb1_set_rows(set: &[env::SetLight], frame: &AuthoredFrame) -> Result<[u8; 160]> {
    need(set.len() <= env::LIGHTS_PER_SET, "at most three lights per set")?;
    let mut b = [0u8; 160];
    b[0..4].copy_from_slice(&(set.len() as u32).to_le_bytes());
    for (i, l) in set.iter().enumerate() {
        let d = view_direction(l.world_direction.map(|v| v as f32), frame);
        let rows = [[l.color[0], l.color[1], l.color[2], 1.], [l.diffuse, l.specular, l.power, l.shadow_select], d];
        for (r, row) in rows.iter().enumerate() {
            for (k, v) in row.iter().enumerate() {
                let at = 16 + i * 48 + r * 16 + k * 4;
                b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    need(b.chunks_exact(4).all(|w| f32::from_le_bytes(w.try_into().unwrap()).is_finite()), "finite CB1 set rows")?;
    Ok(b)
}
pub fn patch_direction(bank: &mut [u8], dir: [f32; 4]) -> Result<()> {
    need(bank.len() == BANK_BYTES && dir.iter().all(|v| v.is_finite()), "whole bank and finite direction")?;
    for (k, v) in dir.iter().enumerate() {
        bank[DIRECTION_AT + k * 4..DIRECTION_AT + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    Ok(())
}

/// How the clock starts.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub enum ClockStart {
    /// Environment allocation state: noon, tick 0 (live SP start unresolved).
    Allocated,
    /// Declared test input: a position inside one cycle.
    At(TimeOfDay, f64),
}

/// Per-frame environment state of the traversal.
pub struct MapEnvironment {
    pub data: EnvironmentData,
    pub index: AreaIndex,
    pub clock: GameClock,
    pub start: ClockStart,
    pub fades: Vec<BoxFade>,
    /// Generated windows (908): stable key of each `fades[i]` / visual box
    /// (`PieceEnvironmentSet::box_keys`). None = the pinned region-5 index.
    fade_keys: Option<Vec<BoxKey>>,
    biome: Option<String>,
    rows: Option<MapSetterRows>,
    blended: Option<Blended>,
    key_world: [f32; 3],
    state: Option<(String, [i32; 2], bool, usize, Vec<(usize, bool)>)>,
    pub transitions: Vec<serde_json::Value>,
    pub load_ms: f64,
    /// Visual event layer (vis_event_map.json), pushed after the boxes.
    pub vis_event: crate::map_vis_event::VisEventLayer,
    /// fade: the hero's world height for the VisualDataBox test (None: [`FOCUS_Y`]).
    focus_y: Option<f32>,
    /// Smooth 0..1 darkening weight while Cloak of Shadows (state 153) is active.
    cloak_fade: f32,
}

/// fade off switch: `D2R_BOX_FOCUS_Y=0` tests VisualDataBoxes at the constant [`FOCUS_Y`] again.
pub fn box_focus_y_on() -> bool {
    std::env::var_os("D2R_BOX_FOCUS_Y").is_none_or(|v| v != "0")
}

impl MapEnvironment {
    /// fade: test the VisualDataBoxes at the hero's height `y` (plan-local HD). Raised towns such as Harrogath
    /// put their boxes above the constant [`FOCUS_Y`] (Malah's house: y 8.6 .. 45.7), so the hero was never inside.
    pub fn set_focus_y(&mut self, y: Option<f32>) {
        self.focus_y = y.filter(|_| box_focus_y_on());
    }
    /// The height of the VisualDataBox test: the hero's ([`Self::set_focus_y`]), else [`FOCUS_Y`]. The fog blend
    /// tests its boxes at the same point: one INSIDE box weights every box-weighted parameter, fog included.
    pub fn box_focus_y(&self) -> f32 {
        self.focus_y.unwrap_or(FOCUS_Y)
    }
    pub fn load(root: &Path, start: ClockStart) -> Result<Self> {
        let started = std::time::Instant::now();
        let bytes = std::fs::read(root.join(STREAMED_ASSEMBLY))?;
        let index = AreaIndex::from_assembly(&bytes, BLOOD_MOOR.0, BLOOD_MOOR.1).map_err(envr)?;
        drop(bytes);
        check_identity(&index, None)?;
        let mut data = EnvironmentData { biomes: Default::default(), profiles: Default::default() };
        load_missing(root, &mut data, &index)?;
        let mut s = Self::from_parts(data, index, start);
        s.vis_event.load(root, &mut s.data);
        s.load_ms = started.elapsed().as_secs_f64() * 1e3;
        Ok(s)
    }
    pub fn from_parts(data: EnvironmentData, index: AreaIndex, start: ClockStart) -> Self {
        let clock = match start {
            ClockStart::Allocated => GameClock::allocated(),
            ClockStart::At(t, f) => GameClock::at(t, f),
        };
        let fades = vec![BoxFade { weight: 0., inside: false }; index.visual_boxes.len()];
        Self { data, index, clock, start, fades, fade_keys: None, biome: None, rows: None, blended: None, key_world: [0.; 3], state: None, transitions: vec![], load_ms: 0., vis_event: Default::default(), focus_y: None, cloak_fade: 0. }
    }
    /// Generated windows (908): the joined per-piece environment of
    /// `generation::piece_environment`. Its identity is the AUTHORED composite
    /// of the resident pieces, so the fixed region-5 assembly hash is not checked
    /// here (ONLY here); box fades are keyed by `box_keys()`.
    pub fn load_generated(root: &Path, set: &PieceEnvironmentSet, start: ClockStart) -> Result<Self> {
        let started = std::time::Instant::now();
        let index = set.area_index().clone();
        check_identity(&index, Some(set.box_keys()))?;
        let mut data = EnvironmentData { biomes: Default::default(), profiles: Default::default() };
        load_missing(root, &mut data, &index)?;
        let mut s = Self::from_parts(data, index, start);
        s.vis_event.load(root, &mut s.data);
        s.fade_keys = Some(set.box_keys().to_vec());
        s.load_ms = started.elapsed().as_secs_f64() * 1e3;
        Ok(s)
    }
    /// Generated windows (908): adopt the joined index after pieces streamed in
    /// or out; biomes/profiles new to it are loaded, and the fade of every box
    /// still resident follows its stable key (joined indices shift, keys do not).
    pub fn set_generated(&mut self, root: &Path, set: &PieceEnvironmentSet) -> Result<()> {
        let old = self.fade_keys.as_ref().ok_or_else(|| bad("set_generated on the pinned region environment"))?;
        let index = set.area_index().clone();
        check_identity(&index, Some(set.box_keys()))?;
        load_missing(root, &mut self.data, &index)?;
        self.vis_event.load(root, &mut self.data);
        self.fades = remap_fades(old, &self.fades, set.box_keys());
        self.fade_keys = Some(set.box_keys().to_vec());
        self.index = index;
        Ok(())
    }
    /// Advance the clock by `dt` seconds, resolve the focus room/box state and
    /// rebuild the environment rows. Returns true when the applied rows changed.
    pub fn update(&mut self, focus_xz: [f32; 2], frame: u64, dt: f64) -> Result<bool> {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.clock.advance(dt);
        self.vis_event.step(dt);
        let area = self.index.resolve(focus_xz[0], focus_xz[1]);
        // Room biome switch: hard swap of all six profiles and the biome SH3 ambient table.
        let biome_changed = self.biome.as_deref() != Some(area.biome.as_str());
        self.biome = Some(area.biome.clone());
        let biome = self.data.biomes.get(&area.biome).ok_or_else(|| bad("active biome not loaded"))?;
        let (cycle, _) = self.clock.cycle();
        // Boxes: inside ones by ascending priority, then those still fading out.
        let p = [focus_xz[0], self.box_focus_y(), focus_xz[1]];
        for (i, b) in self.index.visual_boxes.iter().enumerate() {
            self.fades[i].step(b.contains(p), dt);
        }
        let (weights, ctx, flags, order) = self.contexts(biome)?;
        let mut blended = env::blend(&self.data.profiles, &ctx, flags).map_err(envr)?;
        let cloak_on = cloak_darkness_on() && CLOAK_OF_SHADOWS.load(std::sync::atomic::Ordering::Relaxed);
        let dt_f = dt.max(0.0) as f32;
        if cloak_on {
            self.cloak_fade = (self.cloak_fade + dt_f / CLOAK_FADE_IN_S).min(1.0);
        } else if self.cloak_fade > 0.0 {
            self.cloak_fade = (self.cloak_fade - dt_f / CLOAK_FADE_OUT_S).max(0.0);
        }
        if self.cloak_fade > 0.0 {
            let ibl_scale = 1.0 - CLOAK_IBL_ATTENUATION * self.cloak_fade;
            let key_scale = 1.0 - CLOAK_KEY_ATTENUATION * self.cloak_fade;
            blended.ibl_intensity *= ibl_scale;
            blended.key_power *= key_scale;
            blended.key_diffuse *= key_scale;
            blended.key_specular *= key_scale;
        }
        let changed = biome_changed || self.blended.as_ref() != Some(&blended) || NOIBL_DIRTY.swap(false, std::sync::atomic::Ordering::Relaxed); // Noibl
        if changed {
            self.rows = Some(setter_rows(&blended, biome)?);
            self.key_world = blended.key_world_direction().map(|v| v as f32);
            self.blended = Some(blended.clone());
            // pf HOOK (actor-prop-shadows-missing (a)): the slice-1 character shadow direction.
            #[cfg(feature = "map-shadow")]
            publish_character_orientation(blended.character_shadow_orientation);
            // The slice-0 key shadow pitch = blended keyLightShadowPitchDeg (910 item 5).
            #[cfg(feature = "map-shadow")]
            {
                let deg = blended.key_light_shadow_pitch_deg;
                let old = crate::map_shadows::key_shadow_pitch();
                crate::map_shadows::publish_key_shadow_pitch(Some(deg));
                let now = crate::map_shadows::key_shadow_pitch();
                if ((now - old).to_degrees()).abs() >= 0.5 { // log real changes only (the clock blend drifts slowly)
                    println!("pf_b key shadow pitch {:.3} deg (profile {deg:.3}, D2R_KEY_SHADOW_PITCH={})", now.to_degrees(), u8::from(crate::map_shadows::key_shadow_pitch_on()));
                }
            }
        }
        // Record discrete state changes (room source, cycle, box membership);
        // the JSON record is only built on a change (no per-frame allocation).
        let (cell, preset) = match &area.source {
            env::BiomeSource::Preset { cell, .. } => (*cell, true),
            env::BiomeSource::ActTable { cell, .. } => (*cell, false),
        };
        let membership: Vec<(usize, bool)> = order.iter().map(|&i| (i, self.fades[i].inside)).collect();
        // The per-tile override biome (terrain dispatch only) joins the state key, so the log shows where the
        // room light biome and the tile override differ.
        let tile = self.index.tile_biome(focus_xz[0], focus_xz[1]);
        let key = (format!("{}|{}", area.biome, tile), cell, preset, cycle, membership);
        if self.state.as_ref() != Some(&key) {
            let boxes: Vec<_> = key.4.iter().map(|&(i, inside)| json!({"entity":self.index.visual_boxes[i].entity,"inside":inside})).collect();
            let state = json!({"biome":biome.path,"source":area.source,"cycle":TimeOfDay::ALL[cycle],"boxes":boxes});
            // pf diagnostic (state changes only): the light biome and box membership at the focus.
            println!("env frame {frame} focus [{:.1}, {:.1}] biome {} tile {} boxes {} (D2R_ROOM_LIGHT_BIOME={})", focus_xz[0], focus_xz[1],
                biome.path, tile, serde_json::Value::Array(boxes.clone()), u8::from(d2r_map::environment::room_light_biome_on()));
            self.transitions.push(json!({"frame":frame,"focus":focus_xz,"clock_degrees":self.clock.degrees(),"weights":weights,"state":state,"blended":blended,"box_flags":flags}));
            self.state = Some(key);
        }
        Ok(changed)
    }
    /// The targetIds of the boxes the focus is INSIDE now (the original box writer
    /// compares each FadeTarget entity's targetId with the INSIDE list; wiki Technical/Roof fade).
    pub fn inside_target_ids(&self) -> Vec<&str> {
        inside_target_ids(&self.index.visual_boxes, &self.fades)
    }
    /// loadperf dynfix (test driver roof tour): the HD ground (x, z) centres of the loaded boxes that carry a
    /// targetId (the roof fade INSIDE boxes: huts, houses), deduplicated by targetId.
    pub fn target_box_centers(&self) -> Vec<(String, [f32; 2])> {
        let mut seen = std::collections::BTreeSet::new();
        self.index
            .visual_boxes
            .iter()
            .filter_map(|b| b.target_id.as_deref().map(|t| (t, b)))
            .filter(|(t, _)| seen.insert(t.to_string()))
            .map(|(t, b)| (t.to_string(), [(b.min[0] + b.max[0]) * 0.5, (b.min[2] + b.max[2]) * 0.5]))
            .collect()
    }
    /// Box processing order of the current fades: inside boxes by ascending
    /// priority, then those still fading out (the last one is the active box).
    pub fn box_order(&self) -> Vec<usize> {
        box_order(&self.index.visual_boxes, &self.fades)
    }
    /// Visual contexts of the current clock and box fades (time-of-day contexts,
    /// then each box pushed by `box_order`); flags published from the last box.
    pub fn contexts(&self, biome: &Biome) -> Result<(Vec<(TimeOfDay, f64)>, Vec<env::Context>, BoxFlags, Vec<usize>)> {
        let (cycle, frac) = self.clock.cycle();
        let weights = env::time_of_day_weights(cycle, frac);
        let mut ctx = env::time_of_day_contexts(biome, &weights).map_err(envr)?;
        let order = self.box_order();
        let flags = push_box_contexts(&mut ctx, &self.index.visual_boxes, &self.fades, &order);
        // The active visual event after the boxes (non-box push; at weight 1 it replaces the clock blend).
        self.vis_event.push(&mut ctx, &self.data, biome);
        Ok((weights, ctx, flags, order))
    }
    /// The profile and weight A of the context with the largest weight A (the first on
    /// ties) of the current state; the screen-space vis effect follows it (`map_particles::vis`).
    pub fn dominant_profile(&self) -> Option<(String, f64)> {
        let biome = self.data.biomes.get(self.biome.as_deref()?)?;
        let (_, ctx, _, _) = self.contexts(biome).ok()?;
        dominant(&ctx).map(|i| (ctx[i].profile.clone(), ctx[i].w_a))
    }
    /// 910 item 5: the active visual box (last processed; HYPOTHESIS for several fading boxes).
    pub fn active_box(&self) -> Option<&env::VisualBox> {
        self.box_order().last().map(|&i| &self.index.visual_boxes[i])
    }
    /// 910 item 5: runtime lightMask of a render instance (data mask, e.g. 19 for Act I
    /// props) at `world_origin` under the in-box writer.
    pub fn instance_light_mask(&self, data_mask: u32, world_origin: [f32; 3]) -> u32 {
        env::box_light_mask(data_mask, self.active_box().map(|b| env::instance_in_box(b, world_origin)))
    }
    /// 910 item 5: CB1 set index of a render instance (on its runtime mask).
    pub fn instance_light_set(&self, data_mask: u32, world_origin: [f32; 3]) -> usize {
        env::light_set_for_mask(self.instance_light_mask(data_mask, world_origin))
    }
    /// 910 item 5: enableInsideLighting of the active box (selects the set-3 secondary values).
    pub fn inside_lighting(&self) -> bool {
        self.active_box().is_some_and(|b| *b.flags.get("enableInsideLighting").unwrap_or(&false))
    }
    /// Smooth 0..=1 exterior-weather suppression weight from enclosed roof / interior visual boxes.
    /// Ramps 0 -> 1 over the visual box fade interval as the hero enters a roofed building and 1 -> 0 on exit.
    pub fn indoor_roof_fade(&self) -> f32 {
        self.index
            .visual_boxes
            .iter()
            .zip(&self.fades)
            .filter(|(b, _)| b.is_indoor_roof())
            .map(|(_, f)| if f.weight.is_finite() { f.weight.clamp(0.0, 1.0) as f32 } else { 0.0 })
            .fold(0.0f32, f32::max)
    }
    /// True while any enclosed roof or interior visual box has non-zero fade weight.
    pub fn is_under_enclosed_roof(&self) -> bool {
        self.indoor_roof_fade() > 0.0
    }
    /// 910 item 5: unit-light shadow-caster tag (inside lighting && hope light shadows).
    pub fn unit_light_shadow_tag(&self) -> bool {
        self.active_box().is_some_and(|b| env::unit_light_shadow_tag(&b.flags))
    }
    /// 910 item 5: the four CB1 directional sets of the current state.
    pub fn directional_sets(&self) -> Result<[Vec<env::SetLight>; 4]> {
        let biome = self.data.biomes.get(self.biome.as_deref().ok_or_else(|| bad("update() before directional_sets"))?).ok_or_else(|| bad("active biome not loaded"))?;
        let (_, ctx, flags, _) = self.contexts(biome)?;
        let inside = if self.inside_lighting() {
            self.active_box().map(|b| b.filename.as_str()).filter(|p| !p.is_empty())
        } else { None };
        let mut sets = env::light_sets(&env::runtime_directionals(&self.data.profiles, &ctx, flags, inside).map_err(envr)?);
        if self.cloak_fade > 0.0 {
            let key_scale = 1.0 - CLOAK_KEY_ATTENUATION * self.cloak_fade;
            for set in &mut sets {
                for l in set {
                    l.power *= key_scale;
                    l.diffuse *= key_scale;
                    l.specular *= key_scale;
                }
            }
        }
        Ok(sets)
    }
    /// Blended characterBrightnessFactor and characterContrastPoints of the last
    /// `update()` (never box-weighted; source of the player CB2[18]/[19], `map_player`).
    pub fn character_adjustment(&self) -> Result<(f32, [f32; 4])> {
        let b = self.blended.as_ref().ok_or_else(|| bad("update() before staging"))?;
        Ok((b.character_brightness_factor, b.character_contrast_points))
    }
    fn darkness(&self) -> Result<f32> {
        Ok(self.blended.as_ref().ok_or_else(|| bad("update() before staging"))?.character_shadow_darkness)
    }
    /// Blended weather wind row (`CB10[55]`: normalised `windDirection.xyz`, `windScale`) of the last `update()`.
    pub fn wind_row(&self) -> Result<[f32; 4]> {
        Ok(self.blended.as_ref().ok_or_else(|| bad("update() before staging"))?.wind_row())
    }
    /// Clock-blended setter rows (SH, day profile, exposure). Hosts that run the
    /// canonical setter themselves (foliage) take these; the setter writes the key
    /// direction CB1[3] from its own fixed world vector, not from day row 4.
    /// The blended world key-light direction of the last `update()` (terrain and
    /// foliage write `view_direction(key_world, frame)` into CB1[3] after the setter).
    pub fn key_world(&self) -> Result<[f32; 3]> {
        self.rows()?;
        Ok(self.key_world)
    }
    pub fn rows(&self) -> Result<&MapSetterRows> {
        self.rows.as_ref().ok_or_else(|| bad("update() before staging"))
    }
    /// Setter rows for admission guards before the first `update()`: the
    /// current clock blend of the level biome without visual boxes (same producer as
    /// `update()`; replaces the captured rows the admission workers used to load).
    pub fn admission_rows(&self) -> Result<MapSetterRows> {
        let biome = self.data.biomes.get(&self.index.level_biome).ok_or_else(|| bad("level biome not loaded"))?;
        let (cycle, frac) = self.clock.cycle();
        let ctx = env::time_of_day_contexts(biome, &env::time_of_day_weights(cycle, frac)).map_err(envr)?;
        let blended = env::blend(&self.data.profiles, &ctx, BoxFlags { global_lights: true, ibl: true }).map_err(envr)?;
        setter_rows(&blended, biome)
    }
    /// Environment-fed bank of one window (pure CPU; preflight and tests).
    pub fn bank(&self, original: &[u8], frame: &AuthoredFrame) -> Result<Vec<u8>> {
        self.bank_unit(original, frame, UNIT_LIGHT_FLAG)
    }
    /// `bank` with an explicit unit-light flag (Standard props: `map_standard::STANDARD_UNIT_LIGHT`).
    pub fn bank_unit(&self, original: &[u8], frame: &AuthoredFrame, unit: bool) -> Result<Vec<u8>> {
        let r = self.rows()?;
        let mut b = patch_map_bank45(original, frame, &r.sh, &r.day, &r.exposure, unit)?;
        let flags = u32::from_le_bytes(b[FLAGS_AT..FLAGS_AT + 4].try_into().unwrap());
        need(flags & 0x10000 == 0 && (flags & 2 != 0) == unit, "bank flags: bit16 off, unit light as requested (terrain ON 878d)")?;
        patch_direction(&mut b, view_direction(self.key_world, frame))?;
        patch_character_darkness(&mut b, self.darkness()?)?;
        patch_wind(&mut b, self.wind_row()?)?;
        Ok(b)
    }
    pub fn stage(&self, w: &TerrainWindow, frame: &AuthoredFrame, ring: &mut BankRing) -> Result<u32> {
        let mut b = w.current_bank(frame, self.rows()?)?;
        patch_direction(&mut b, view_direction(self.key_world, frame))?;
        patch_character_darkness(&mut b, self.darkness()?)?;
        patch_wind(&mut b, self.wind_row()?)?;
        ring.stage(&b)
    }
    fn active_biome(&self) -> Result<&Biome> {
        let path = self.biome.as_deref().unwrap_or(&self.index.level_biome);
        self.data.biomes.get(path).ok_or_else(|| bad("active biome not loaded"))
    }
    /// The visual-profile bloom fields (bloomCutoff, bloomIntensity, bloomSoftness,
    /// bloomSoftnessMultiplier) of the active biome, visual boxes, and visual event.
    /// Bloom is box-weighted (`w_a`); the dominant context selects the fields when profiles disagree.
    pub fn bloom_fields(&self) -> Result<[f32; 4]> {
        let biome = self.active_biome()?;
        let (_, ctx, _, _) = self.contexts(biome)?;
        let mut fields = Vec::new();
        for c in &ctx {
            let p = self.data.profiles.get(&c.profile).ok_or_else(|| bad(format!("profile {} not loaded", c.profile)))?;
            fields.push((c.w_a, p.bloom));
        }
        let dominant = fields.iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1).ok_or_else(|| bad("no visual context"))?;
        Ok(dominant)
    }
    /// The dominant active visual profile's `gradingLutFile` path (or `default.dds` when unset).
    /// Respects the active biome, visual events, and `enableGradingLutFile` on the active visual box.
    pub fn grading_lut(&self) -> Result<String> {
        let biome = self.active_biome()?;
        let (_, ctx, _, _) = self.contexts(biome)?;
        let use_box_lut = self.active_box().map_or(true, |b| *b.flags.get("enableGradingLutFile").unwrap_or(&false));
        let mut luts = Vec::new();
        for c in &ctx {
            let p = self.data.profiles.get(&c.profile).ok_or_else(|| bad(format!("profile {} not loaded", c.profile)))?;
            let w = if use_box_lut { c.w_a } else { c.w_b };
            luts.push((w, p.grading_lut.as_str()));
        }
        let dominant = luts.iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1).ok_or_else(|| bad("no visual context"))?;
        if dominant.trim().is_empty() {
            Ok("data/hd/env/lut/default.dds".into())
        } else {
            Ok(dominant.to_owned())
        }
    }
    pub fn blended(&self) -> Option<&Blended> {
        self.blended.as_ref()
    }
    pub fn receipt(&self) -> serde_json::Value {
        json!({
            "visibility":"private","publish":false,
            "assembly_sha256": self.index.assembly_sha256,
            "generated_room_biome": self.index.level_biome, "act": self.index.act,
            "preset_cells": self.index.cells.len(),
            "cluster_biome_references_not_applied": self.index.cluster_biomes,
            "visual_boxes": self.index.visual_boxes,
            "biomes": self.data.biomes.values().map(|b| json!({"path":b.path,"sha256":b.sha256,"cubemap":b.cubemap,"sh3":b.sh3,"sh3_sha256":b.sh3_sha256,"profiles":b.visual_profiles})).collect::<Vec<_>>(),
            "profiles": self.data.profiles.values().map(|p| json!({"path":p.path,"sha256":p.sha256,"exposure_value":p.exposure_value,"ibl_intensity":p.ibl_intensity,"fog_for_atmosphere_owner":p.fog,"grading_lut":p.grading_lut,"bloom":p.bloom})).collect::<Vec<_>>(),
            "clock_start": self.start, "clock_degrees_now": self.clock.degrees(),
            "blended_now": self.blended,
            "model": {
                "clock": "classic cycles (original behaviour: dawn1 320, dawn2 340, day 0, dusk1 160, dusk2 180, night 200 deg), 128 ticks/deg, 25 Hz, night x2",
                "weights": "triangular crossfade (EMULATED from the original)",
                "blend": "weighted sums; key quaternion nlerp; cubemap/SH from the biome (original behaviour)",
                "boxes": "AABB on focus point, 0.5 s linear fade, lerp push wA/wB, flags from last box (original behaviour)",
                "exposure": ".18/((2^EV*10)/65) -> CB10[0].x (original behaviour); EV' = EV + log2(L/S) for lightMask==1 lights",
                "biome": "player room: preset biomeFilename or act table (original behaviour); hard switch (original behaviour)",
            },
            "not_applied_passes": [
                "shadows: 2-slice directional depth array + filter mode (Shadow Quality default 3) - needs shadow pass + PS projection with shadows",
                "global attenuation (t44, CB0[0].y per-level gate; Blood Moor gate HYP on) - needs ps_global_attenuation_p pass",
                "3D light volumes t45..t48 - zero local lights in the streamed windows (disabled is original here)",
            ],
            "unresolved": [Unresolved::LiveClockStart, Unresolved::VisualBoxTriggerTag, Unresolved::InsideLightingAndHopeShadows,
                           Unresolved::TerrainDirectionalPacker, Unresolved::NestedClusterBiomeReference],
            "vis_event": self.vis_event.receipt(),
            "transitions": self.transitions,
            "load_ms": self.load_ms,
        })
    }
}

/// Original quality0 global sampler table (11 D3D12_SAMPLER_DESC, s0..s10),
/// obtained by running the original quality-descriptor writer and D3D12 conversion.
/// The same 11-descriptor root range (type 3, base register 0) is bound for the
/// graphics passes; qualities 1..4 raise s0/s1 anisotropy to 2^q (source
/// descriptors). See [`original_sampler_table_at`] for the quality selection.
pub const SAMPLER_TABLE: &str = "artifacts/fallen-monster153/hair153/source-samplers-quality0-11x52.bin";
pub const SAMPLER_TABLE_SHA: &str = "75404bf3713327a78d000ae1b498e20704bab485da6edb0894fad2c7a7ade563";
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct OriginalSampler {
    pub register: u32,
    pub filter: u32,
    pub address: [u32; 3],
    pub mip_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: [f32; 4],
    pub min_lod: f32,
    pub max_lod: f32,
}
/// The original "Texture Anisotropy" setting value used by the port (922).
///
/// Source (STATIC, wiki `Technical/Foliage and grass quality parity922`):
/// the setting descriptor has range 0..4; its change callback stores the value
/// unchanged in the renderer quality index, which selects the common sampler
/// table built per quality by the pool initializer (s0 = WRAP[q], s1 = CLAMP[q],
/// s2..s10 fixed). 4 is the original VeryHigh graphics-preset value
/// (`graphicspresetdata.json`) and matches the observed installed setting.
pub const ORIGINAL_TEXTURE_ANISOTROPY: u32 = 4;
/// Highest original sampler quality index (MaxAnisotropy 1, 2, 4, 8, 16).
pub const MAX_SAMPLER_QUALITY: u32 = 4;

/// perf seam (ui settings row): the quality index chosen before the first table is built.
static TEXTURE_ANISOTROPY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

/// perf seam (ui): sets the "Texture Anisotropy" quality index (0..=4, MaxAnisotropy 1, 2, 4, 8, 16) the
/// sampler table is built at. Call it before the scene loads; the first table (or the first
/// [`texture_anisotropy`] call) fixes the value for the process, so a later call returns an error and the
/// change applies at the next start (the samplers are bound into the subsystems' bind groups at load).
pub fn set_texture_anisotropy(quality: u32) -> Result<()> {
    need(quality <= MAX_SAMPLER_QUALITY, "Texture Anisotropy quality 0..4")?;
    let now = *TEXTURE_ANISOTROPY.get_or_init(|| quality);
    need(now == quality, "Texture Anisotropy is fixed for this run (applies at the next start)")
}

/// Parses `D2R_TEXTURE_ANISOTROPY` (`0..=4` or `1x` / `2x` / `4x` / `8x` / `16x`, case-insensitive).
pub fn parse_texture_anisotropy(raw: &str) -> Option<u32> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "0" | "1x" => Some(0),
        "1" | "2x" => Some(1),
        "2" | "4x" => Some(2),
        "3" | "8x" => Some(3),
        "4" | "16x" => Some(4),
        _ => None,
    }
}

/// The "Texture Anisotropy" quality index of this run: [`set_texture_anisotropy`] if
/// it was called first, else `D2R_TEXTURE_ANISOTROPY` (`0..=4` or `1x`..`16x`), else
/// [`ORIGINAL_TEXTURE_ANISOTROPY`] (4, the original VeryHigh value). Invalid values are
/// ignored with one console line.
pub fn texture_anisotropy() -> u32 {
    *TEXTURE_ANISOTROPY.get_or_init(|| match std::env::var("D2R_TEXTURE_ANISOTROPY") {
        Ok(v) => match parse_texture_anisotropy(&v) {
            Some(q) => {
                println!("perf Texture Anisotropy quality {q} (D2R_TEXTURE_ANISOTROPY; MaxAnisotropy {})", 1u32 << q);
                q
            }
            None => {
                println!("perf D2R_TEXTURE_ANISOTROPY={v:?} ignored (0..4 or 1x..16x); quality {ORIGINAL_TEXTURE_ANISOTROPY}");
                ORIGINAL_TEXTURE_ANISOTROPY
            }
        },
        Err(_) => ORIGINAL_TEXTURE_ANISOTROPY,
    })
}

/// The original global sampler table at this run's "Texture Anisotropy" quality ([`texture_anisotropy`],
/// default [`ORIGINAL_TEXTURE_ANISOTROPY`]) (922).
pub fn original_sampler_table(root: &Path) -> Result<Vec<OriginalSampler>> {
    original_sampler_table_at(root, texture_anisotropy())
}

/// The original global sampler table at sampler quality `quality` (0..=4).
///
/// Quality q only changes s0 (WRAP) and s1 (CLAMP): the original pool writer
/// builds five descriptors per address mode whose only difference is
/// MaxAnisotropy = 1, 2, 4, 8, 16, and the original `CreateSampler` conversion
/// turns MaxAnisotropy >= 2 into D3D12_FILTER_ANISOTROPIC (0x55, plus the
/// reduction bits, zero for these non-comparison samplers). s2..s10 are fixed.
pub fn original_sampler_table_at(root: &Path, quality: u32) -> Result<Vec<OriginalSampler>> {
    need(quality <= MAX_SAMPLER_QUALITY, "original sampler quality 0..4")?;
    let mut t = original_quality0_sampler_table(root)?;
    let aniso = 1u32 << quality;
    for s in &mut t[..2] {
        need(s.filter == 0x15 && s.max_anisotropy == 1 && s.comparison == 1, "quality0 s0/s1 trilinear non-comparison")?;
        s.max_anisotropy = aniso;
        if aniso >= 2 {
            s.filter = 0x55;
        }
    }
    Ok(t)
}

/// The retained original quality0 table, exactly as executed (`SAMPLER_TABLE`).
///
/// Produced by `d2r_map::captured_inputs::sampler_table(0)` (values written in
/// the original program; byte-equal to the former retained capture `SAMPLER_TABLE`, test
/// `sampler_table_quality0_equals_the_hair_capture`). `root` is no longer read.
pub fn original_quality0_sampler_table(_root: &Path) -> Result<Vec<OriginalSampler>> {
    let b = d2r_map::captured_inputs::sampler_table_bytes(&d2r_map::captured_inputs::sampler_table(0).map_err(bad)?);
    Ok((0..11)
        .map(|i| {
            let w = |n: usize| u32::from_le_bytes(b[i * 52 + n * 4..i * 52 + n * 4 + 4].try_into().unwrap());
            let f = |n: usize| f32::from_bits(w(n));
            OriginalSampler { register: i as u32, filter: w(0), address: [w(1), w(2), w(3)], mip_bias: f(4), max_anisotropy: w(5), comparison: w(6),
                border: [f(7), f(8), f(9), f(10)], min_lod: f(11), max_lod: f(12) }
        })
        .collect())
}
/// wgpu descriptor of an original non-comparison sampler (filter 0x15 linear,
/// 0x0 point, 0x55 anisotropic with MaxAnisotropy 2..16; address 1 wrap,
/// 2 mirror, 3 clamp, 4 border). Comparison filters refuse.
#[cfg(feature = "gpu")]
pub fn wgpu_sampler(s: &OriginalSampler) -> Result<wgpu::SamplerDescriptor<'static>> {
    let (lin, aniso) = match s.filter {
        0x15 => (true, 1u16),
        0x00 => (false, 1u16),
        0x55 if (2..=16).contains(&s.max_anisotropy) && s.max_anisotropy.is_power_of_two() => (true, s.max_anisotropy as u16),
        _ => return Err(bad("sampler filter not admitted (comparison or anisotropy out of range)")),
    };
    let addr = |a: u32| -> Result<wgpu::AddressMode> {
        Ok(match a {
            1 => wgpu::AddressMode::Repeat,
            2 => wgpu::AddressMode::MirrorRepeat,
            3 => wgpu::AddressMode::ClampToEdge,
            4 => wgpu::AddressMode::ClampToBorder,
            _ => return Err(bad("sampler address mode")),
        })
    };
    // D3D12 ignores MaxAnisotropy for non-anisotropic filters (s5 of the table keeps 4 with 0x55).
    need(s.mip_bias == 0. && (aniso > 1 || s.max_anisotropy <= 1), "zero bias; anisotropy only with filter 0x55")?;
    let (f, m) = if lin { (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear) } else { (wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest) };
    Ok(wgpu::SamplerDescriptor {
        label: Some(if aniso > 1 { "922 original anisotropic sampler" } else { "886 original sampler" }),
        address_mode_u: addr(s.address[0])?,
        address_mode_v: addr(s.address[1])?,
        address_mode_w: addr(s.address[2])?,
        mag_filter: f,
        min_filter: f,
        mipmap_filter: m,
        lod_min_clamp: s.min_lod,
        lod_max_clamp: s.max_lod,
        compare: None,
        anisotropy_clamp: aniso,
        border_color: if s.address.contains(&4) { Some(wgpu::SamplerBorderColor::TransparentBlack) } else { None },
    })
}

#[cfg(test)]
#[path = "map_environment_tests.rs"]
mod tests;

/// Box processing order of `fades`: inside boxes by ascending priority, then those still fading out
/// (the last one is the active box).
pub fn box_order(boxes: &[d2r_map::environment::VisualBox], fades: &[BoxFade]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..fades.len()).filter(|i| fades[*i].weight > 0.).collect();
    order.sort_by_key(|i| (!fades[*i].inside, boxes[*i].priority, *i));
    order
}
/// Index of the context with the largest weight A, the first on ties (the consumer's compare loop takes a later
/// entry only when it is strictly greater). `None` for no contexts.
pub fn dominant(ctx: &[env::Context]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, c) in ctx.iter().enumerate() {
        if best.is_none_or(|(_, w)| c.w_a > w) {
            best = Some((i, c.w_a));
        }
    }
    best.map(|b| b.0)
}
/// The blended characterShadowOrientation of the current environment (x, y, z, w), published by
/// `MapEnvironment::update` (slice-1 direction, 910 item 5, STATIC). Bits of four f32.
#[cfg(feature = "map-shadow")]
pub static ORIENTATION: std::sync::Mutex<Option<[f32; 4]>> = std::sync::Mutex::new(None);
#[cfg(feature = "map-shadow")]
pub fn publish_character_orientation(q: Option<[f64; 4]>) {
    *ORIENTATION.lock().unwrap_or_else(|e| e.into_inner()) = q.map(|q| q.map(|v| v as f32));
}
/// Pushes the box contexts in `order` (from `box_order`) and returns the flags of the last box processed.
/// A box can carry flags and a fade target without an authored visual profile: it adds no context.
pub fn push_box_contexts(ctx: &mut Vec<env::Context>, boxes: &[d2r_map::environment::VisualBox], fades: &[BoxFade], order: &[usize]) -> BoxFlags {
    let mut flags = BoxFlags { global_lights: true, ibl: true };
    for &i in order {
        let b = &boxes[i];
        if !b.filename.is_empty() {
            env::push_context(ctx, &b.filename, fades[i].weight, true);
        }
        flags = b.flags_for_blend();
    }
    flags
}

/// 908 generated-window identity and box-key fades (CPU, synthetic indices; no game data).
/// TargetIds of the INSIDE boxes (boxes without a targetId are skipped).
pub fn inside_target_ids<'a>(boxes: &'a [d2r_map::environment::VisualBox], fades: &[BoxFade]) -> Vec<&'a str> {
    boxes.iter().zip(fades).filter(|(_, f)| f.inside).filter_map(|(b, _)| b.target_id.as_deref()).collect()
}

#[cfg(test)]
mod generated_tests {
    use super::*;
    use d2r_map::environment::VisualBox;
    use d2r_map::generation::piece_environment::PieceEnvironment;
    use std::sync::Arc;

    fn vbox(entity: &str, x0: f32) -> VisualBox {
        VisualBox { entity: entity.into(), source: "synthetic".into(), min: [x0, -10., 0.], max: [x0 + 40., 10., 40.], filename: "synthetic.json".into(), priority: 0, flags: Default::default(), target_id: None }
    }
    fn piece(i: i64, boxes: usize) -> Arc<PieceEnvironment> {
        let x = (640 * i) as f32;
        let mut piece = PieceEnvironment::from_piece(i, &Default::default(), BLOOD_MOOR.0, BLOOD_MOOR.1).unwrap();
        piece.area.assembly_sha256 = format!("synthetic piece {i}");
        piece.area.visual_boxes = (0..boxes).map(|k| vbox(&format!("p{i}b{k}"), x + 100. * k as f32)).collect();
        piece.box_is_preset = vec![true; boxes];
        Arc::new(piece)
    }

    /// prep roof fade: only INSIDE boxes with a targetId report it; a box fading out does not.
    #[test]
    fn inside_target_ids_follow_box_membership() {
        let mut boxes = vec![vbox("cottage", 0.), vbox("plain", 100.), vbox("tower", 200.)];
        boxes[0].target_id = Some("1870059252".into());
        boxes[2].target_id = Some("313385637".into());
        let mut fades = vec![BoxFade { weight: 0., inside: false }; 3];
        assert!(inside_target_ids(&boxes, &fades).is_empty());
        fades[0].step(true, 0.1);
        fades[1].step(true, 0.1);
        assert_eq!(inside_target_ids(&boxes, &fades), ["1870059252"]);
        fades[0].step(true, 0.2);
        fades[0].step(false, 0.1);
        assert!(fades[0].weight > 0., "still fading out");
        assert!(inside_target_ids(&boxes, &fades).is_empty(), "a box fading out is not INSIDE");
    }

    #[test]
    fn visual_box_without_profile_keeps_its_flags_and_fade_target() {
        let mut index = piece(0, 1).area.clone();
        let b = &mut index.visual_boxes[0];
        b.filename.clear();
        b.target_id = Some("roof-target".into());
        let biome = Biome {
            path: index.level_biome.clone(), sha256: String::new(), name: "fixture".into(),
            visual_profiles: TimeOfDay::ALL.iter().map(|t| format!("fixture_{}.json", t.suffix())).collect(),
            cubemap: String::new(), sh3: String::new(), sh3_sha256: String::new(), sh: [[0.; 3]; 9],
        };
        let mut data = EnvironmentData { biomes: [(biome.path.clone(), biome.clone())].into(), profiles: Default::default() };
        load_missing(Path::new("."), &mut data, &index).unwrap();
        assert!(data.profiles.is_empty());
        let mut environment = MapEnvironment::from_parts(data, index, ClockStart::Allocated);
        environment.fades[0].step(true, 1.);
        let (weights, contexts, flags, order) = environment.contexts(&biome).unwrap();
        assert_eq!(order, [0]);
        assert_eq!(contexts.len(), weights.len());
        assert!(contexts.iter().all(|c| !c.profile.is_empty()));
        assert!(!flags.global_lights && !flags.ibl);
        assert_eq!(environment.inside_target_ids(), ["roof-target"]);
    }



    #[test]
    fn pinned_index_still_requires_the_region5_assembly_hash() {
        let mut idx = piece(0, 1).area.clone();
        assert!(check_identity(&idx, None).is_err(), "pinned path must refuse a non-region-5 index");
        idx.assembly_sha256 = env::STREAMED_ASSEMBLY_SHA.into();
        check_identity(&idx, None).unwrap();
    }

    #[test]
    fn generated_index_skips_the_hash_and_keys_fades_by_box_keys() {
        let set = PieceEnvironmentSet::from_pieces(BLOOD_MOOR.0, BLOOD_MOOR.1, [piece(0, 2), piece(1, 1)]).unwrap();
        // Composite per-piece identity: refused as pinned, accepted as generated.
        assert!(check_identity(set.area_index(), None).is_err());
        check_identity(set.area_index(), Some(set.box_keys())).unwrap();
        assert!(check_identity(set.area_index(), Some(&set.box_keys()[1..])).is_err(), "key count must match the boxes");
        assert_eq!(set.box_keys(), &[(0, 0), (0, 1), (1, 0)]);
        // Box (1,0) fading in at joined index 2.
        let mut fades = vec![BoxFade { weight: 0., inside: false }; 3];
        fades[2].step(true, 0.25);
        let w = fades[2].weight;
        assert!(w > 0.);
        // Piece -1 streams in (shifts every joined index), piece 0 streams out.
        let mut set2 = set.clone();
        set2.insert(piece(-1, 2)).unwrap();
        set2.remove(0).unwrap();
        check_identity(set2.area_index(), Some(set2.box_keys())).unwrap();
        assert_eq!(set2.box_keys(), &[(-1, 0), (-1, 1), (1, 0)]);
        let re = remap_fades(set.box_keys(), &fades, set2.box_keys());
        assert_eq!(re.len(), set2.area_index().visual_boxes.len());
        assert_eq!((re[2].weight, re[2].inside), (w, true), "fade follows its key");
        assert!(re[..2].iter().all(|f| f.weight == 0. && !f.inside), "new boxes start faded out");
        assert_eq!(set2.area_index().visual_boxes[2].entity, "p1b0");
    }

    #[test]
    fn grading_lut_and_bloom_follow_active_profile() {
        let index = piece(0, 0).area.clone();
        let make_profile = |path: &str, lut: &str, bloom: [f32; 4]| env::VisualProfile {
            path: path.into(),
            sha256: String::new(),
            exposure_value: 4.0,
            ibl_intensity: 0.33,
            key_light_shadow_pitch_deg: 45.0,
            character_shadow_darkness: 0.5,
            character_brightness_factor: 0.0,
            character_contrast_points: [0.25, 0.25, 0.75, 0.99],
            character_shadow_orientation: None,
            grading_lut: lut.into(),
            bloom,
            wind_direction: [1.0, 0.0, 0.0],
            wind_scale: 0.5,
            fog: serde_json::Value::Null,
            lights: vec![],
        };
        let act1 = "data/hd/env/vis/ui_frontend_act1_vignette.json";
        let create = "data/hd/env/vis/ui_frontend_charactercreate.json";
        let empty_lut = "data/hd/env/vis/empty_lut.json";
        let biome = Biome {
            path: index.level_biome.clone(),
            sha256: String::new(),
            name: "frontend".into(),
            visual_profiles: vec![act1.to_owned(); 6],
            cubemap: String::new(),
            sh3: String::new(),
            sh3_sha256: String::new(),
            sh: [[0.; 3]; 9],
        };
        let data = EnvironmentData {
            biomes: [(biome.path.clone(), biome)].into(),
            profiles: [
                (act1.to_owned(), make_profile(act1, "data/hd/env/lut/default.dds", [0.8, 2.0, 1.0, 1.0])),
                (create.to_owned(), make_profile(create, "data/hd/env/lut/characterCreate_1.characterCreate.dds", [1.0, 1.0, 0.0, 1.0])),
                (empty_lut.to_owned(), make_profile(empty_lut, "", [1.0, 1.0, 0.0, 1.0])),
            ]
            .into(),
        };
        let mut environment = MapEnvironment::from_parts(data, index, ClockStart::Allocated);
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/default.dds");
        assert_eq!(environment.bloom_fields().unwrap(), [0.8, 2.0, 1.0, 1.0]);
        for b in environment.data.biomes.values_mut() {
            b.visual_profiles = vec![create.to_owned(); 6];
        }
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/characterCreate_1.characterCreate.dds");
        assert_eq!(environment.bloom_fields().unwrap(), [1.0, 1.0, 0.0, 1.0]);
        for b in environment.data.biomes.values_mut() {
            b.visual_profiles = vec![empty_lut.to_owned(); 6];
        }
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/default.dds");
    }

    fn key_light_fixture() -> env::DirectionalLight {
        env::DirectionalLight {
            entity: "global_key_light".into(),
            color: [1.0, 0.9, 0.8],
            power: 10.0,
            diffuse: 1.0,
            specular: 1.0,
            light_mask: 1,
            shadow_caster: true,
            orientation: [0.0, 0.0, 0.0, 1.0],
        }
    }

    fn profile_fixture(path: &str, lut: &str, bloom: [f32; 4], wind_direction: [f32; 3], wind_scale: f32) -> env::VisualProfile {
        env::VisualProfile {
            path: path.into(),
            sha256: String::new(),
            exposure_value: 4.0,
            ibl_intensity: 0.5,
            key_light_shadow_pitch_deg: 45.0,
            character_shadow_darkness: 0.5,
            character_brightness_factor: 0.0,
            character_contrast_points: [0.25, 0.25, 0.75, 0.99],
            character_shadow_orientation: None,
            grading_lut: lut.into(),
            bloom,
            wind_direction,
            wind_scale,
            fog: serde_json::Value::Null,
            lights: vec![key_light_fixture()],
        }
    }

    #[test]
    fn biome_switch_with_shared_vis_profiles_rebuilds_sh_rows() {
        let mut index = piece(0, 0).area.clone();
        index.level_biome = "data/hd/env/biome/act3_jungle.json".into();
        index.preset_biome.insert("p_jungle".into(), "data/hd/env/biome/act3_jungle.json".into());
        index.preset_biome.insert("p_kurast".into(), "data/hd/env/biome/act3_kurast.json".into());
        index.cells.insert((0, 0), "p_jungle".into());
        index.cells.insert((1, 0), "p_kurast".into());
        let shared = "data/hd/env/vis/act3_docktown_day.json";
        let jungle = Biome {
            path: "data/hd/env/biome/act3_jungle.json".into(),
            sha256: String::new(),
            name: "jungle".into(),
            visual_profiles: vec![shared.into(); 6],
            cubemap: String::new(),
            sh3: String::new(),
            sh3_sha256: String::new(),
            sh: [[0.25, 0.5, 0.75]; 9],
        };
        let kurast = Biome {
            path: "data/hd/env/biome/act3_kurast.json".into(),
            sha256: String::new(),
            name: "kurast".into(),
            visual_profiles: vec![shared.into(); 6],
            cubemap: String::new(),
            sh3: String::new(),
            sh3_sha256: String::new(),
            sh: [[1.25, 1.5, 1.75]; 9],
        };
        let data = EnvironmentData {
            biomes: [(jungle.path.clone(), jungle), (kurast.path.clone(), kurast)].into(),
            profiles: [(shared.into(), profile_fixture(shared, "data/hd/env/lut/act3_kurast_day_1.act3_day.dds", [1.0, 1.0, 0.0, 1.0], [0.5, 0.0, 1.0], 0.5))].into(),
        };
        let mut environment = MapEnvironment::from_parts(data, index, ClockStart::At(TimeOfDay::Day, 0.5));
        assert!(environment.update([10.0, 10.0], 0, 0.0).unwrap());
        let sh_jungle = environment.rows().unwrap().sh;
        // Crossing into a biome with identical vis profiles must still rebuild SH3 rows.
        assert!(environment.update([90.0, 10.0], 1, 0.0).unwrap());
        let sh_kurast = environment.rows().unwrap().sh;
        assert_ne!(sh_jungle, sh_kurast);
        assert_eq!(f32::from_le_bytes(sh_kurast[0..4].try_into().unwrap()), 1.25);
    }

    #[test]
    fn grading_lut_bloom_and_wind_follow_active_biome_and_boxes() {
        let mut index = piece(0, 2).area.clone();
        index.level_biome = "data/hd/env/biome/act2_town.json".into();
        index.preset_biome.insert("p_town".into(), "data/hd/env/biome/act2_town.json".into());
        index.preset_biome.insert("p_summit".into(), "data/hd/env/biome/expansion_mountaintop.json".into());
        index.cells.insert((0, 0), "p_town".into());
        index.cells.insert((1, 0), "p_town".into());
        index.cells.insert((2, 0), "p_town".into());
        index.cells.insert((3, 0), "p_summit".into());
        // Box 0: interior with enableGradingLutFile = true and calm wind.
        index.visual_boxes[0].min = [0.0, -10.0, 0.0];
        index.visual_boxes[0].max = [40.0, 10.0, 40.0];
        index.visual_boxes[0].filename = "data/hd/env/vis/act2_town_interior_vis.json".into();
        index.visual_boxes[0].flags.insert("enableGradingLutFile".into(), true);
        // Box 1: interior with enableGradingLutFile = false and opposite wind.
        index.visual_boxes[1].min = [100.0, -10.0, 0.0];
        index.visual_boxes[1].max = [140.0, 10.0, 40.0];
        index.visual_boxes[1].filename = "data/hd/env/vis/box_no_lut.json".into();
        index.visual_boxes[1].flags.insert("enableGradingLutFile".into(), false);

        let town_vis = "data/hd/env/vis/act2_town_day.json";
        let summit_vis = "data/hd/env/vis/expansion_mountaintop_day.json";
        let box_lut_vis = "data/hd/env/vis/act2_town_interior_vis.json";
        let box_no_lut_vis = "data/hd/env/vis/box_no_lut.json";
        let make_biome = |path: &str, vis: &str| Biome {
            path: path.into(),
            sha256: String::new(),
            name: path.into(),
            visual_profiles: vec![vis.into(); 6],
            cubemap: String::new(),
            sh3: String::new(),
            sh3_sha256: String::new(),
            sh: [[0.5; 3]; 9],
        };
        let data = EnvironmentData {
            biomes: [
                ("data/hd/env/biome/act2_town.json".into(), make_biome("data/hd/env/biome/act2_town.json", town_vis)),
                ("data/hd/env/biome/expansion_mountaintop.json".into(), make_biome("data/hd/env/biome/expansion_mountaintop.json", summit_vis)),
            ]
            .into(),
            profiles: [
                (town_vis.into(), profile_fixture(town_vis, "data/hd/env/lut/default.dds", [1.0, 1.0, 0.0, 1.0], [0.0, 0.0, -1.0], 0.5)),
                (summit_vis.into(), profile_fixture(summit_vis, "data/hd/env/lut/act3_kurast_day_1.act3_day.dds", [0.7, 1.5, 0.5, 1.0], [1.0, 0.0, 0.0], 1.5)),
                (box_lut_vis.into(), profile_fixture(box_lut_vis, "data/hd/env/lut/act2/lut_act2_town01.dds", [0.9, 1.2, 0.2, 1.0], [1.0, 0.0, 0.0], 0.0)),
                (box_no_lut_vis.into(), profile_fixture(box_no_lut_vis, "data/hd/env/lut/ignored.dds", [0.8, 0.8, 0.0, 1.0], [0.0, 0.0, 1.0], 0.5)),
            ]
            .into(),
        };
        let mut environment = MapEnvironment::from_parts(data, index, ClockStart::At(TimeOfDay::Day, 0.5));
        // Outside boxes in town biome.
        environment.update([60.0, 10.0], 0, 0.0).unwrap();
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/default.dds");
        assert_eq!(environment.wind_row().unwrap(), [0.0, 0.0, -1.0, 0.5]);

        // Inside box 0 (enableGradingLutFile = true): LUT switches, bloom switches, calm wind scale 0.0.
        environment.update([20.0, 20.0], 1, 1.0).unwrap();
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/act2/lut_act2_town01.dds");
        assert_eq!(environment.bloom_fields().unwrap(), [0.9, 1.2, 0.2, 1.0]);
        assert_eq!(environment.wind_row().unwrap(), [1.0, 0.0, 0.0, 0.0]);

        // Inside box 1 halfway through fade: opposite wind vectors cancel safely to finite fallback;
        // enableGradingLutFile = false keeps the outdoor LUT.
        environment.update([60.0, 10.0], 2, 1.0).unwrap(); // fade box 0 back out
        environment.update([120.0, 20.0], 3, 0.25).unwrap(); // w_a = 0.5 for box 1, 0.5 for town
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/default.dds");
        assert_eq!(environment.wind_row().unwrap(), [1.0, 0.0, 0.0, 0.0]);

        // Crossing into summit biome (cell 3,0 = x 240..320) updates LUT, bloom, and 1.5x wind.
        environment.update([260.0, 20.0], 4, 1.0).unwrap();
        assert_eq!(environment.grading_lut().unwrap(), "data/hd/env/lut/act3_kurast_day_1.act3_day.dds");
        assert_eq!(environment.bloom_fields().unwrap(), [0.7, 1.5, 0.5, 1.0]);
        assert_eq!(environment.wind_row().unwrap(), [1.0, 0.0, 0.0, 1.5]);
    }

    #[test]
    fn reset_session_state_clears_cloak_and_shadow_orientation_idempotently() {
        set_cloak_of_shadows(true);
        #[cfg(feature = "map-shadow")]
        publish_character_orientation(Some([0.0, 0.5, 0.0, 0.866]));

        reset_session_state();
        assert!(!CLOAK_OF_SHADOWS.load(std::sync::atomic::Ordering::Relaxed));
        #[cfg(feature = "map-shadow")]
        assert_eq!(*ORIENTATION.lock().unwrap_or_else(|e| e.into_inner()), None);

        // Idempotent second call.
        reset_session_state();
        assert!(!CLOAK_OF_SHADOWS.load(std::sync::atomic::Ordering::Relaxed));
        #[cfg(feature = "map-shadow")]
        assert_eq!(*ORIENTATION.lock().unwrap_or_else(|e| e.into_inner()), None);
    }

    #[test]
    fn indoor_roof_fade_ramps_smoothly_and_guards_non_finite_dt() {
        let mut index = piece(0, 2).area.clone();
        // Box 0: enclosed cottage roof (enableInsideLighting + targetId).
        index.visual_boxes[0].min = [0.0, -10.0, 0.0];
        index.visual_boxes[0].max = [40.0, 10.0, 40.0];
        index.visual_boxes[0].filename.clear();
        index.visual_boxes[0].flags.insert("enableInsideLighting".into(), true);
        index.visual_boxes[0].target_id = Some("cottage_roof".into());
        // Box 1: open-air mood box (no inside lighting, no roof targetId) must NOT suppress weather.
        index.visual_boxes[1].min = [100.0, -10.0, 0.0];
        index.visual_boxes[1].max = [140.0, 10.0, 40.0];
        index.visual_boxes[1].filename.clear();
        index.visual_boxes[1].target_id = None;

        let vis = "data/hd/env/vis/act1_outdoors_day.json";
        let biome = Biome {
            path: index.level_biome.clone(),
            sha256: String::new(),
            name: "act1_outdoors".into(),
            visual_profiles: vec![vis.into(); 6],
            cubemap: String::new(),
            sh3: String::new(),
            sh3_sha256: String::new(),
            sh: [[0.5; 3]; 9],
        };
        let data = EnvironmentData {
            biomes: [(biome.path.clone(), biome)].into(),
            profiles: [(vis.into(), profile_fixture(vis, "", [1.0, 1.0, 0.0, 1.0], [1.0, 0.0, 0.0], 0.5))].into(),
        };
        let mut env = MapEnvironment::from_parts(data, index, ClockStart::At(TimeOfDay::Day, 0.5));

        // Outdoors: zero roof suppression.
        env.update([60.0, 20.0], 0, 0.1).unwrap();
        assert_eq!(env.indoor_roof_fade(), 0.0);
        assert!(!env.is_under_enclosed_roof());

        // Inside open-air visual box: still zero roof suppression.
        env.update([120.0, 20.0], 1, 1.0).unwrap();
        assert_eq!(env.indoor_roof_fade(), 0.0);

        // Enter enclosed roof: ramps smoothly over 0.5 s.
        env.update([20.0, 20.0], 2, 0.25).unwrap();
        assert!((env.indoor_roof_fade() - 0.5).abs() < 1e-5, "halfway fade: {}", env.indoor_roof_fade());
        assert!(env.is_under_enclosed_roof());

        // Non-finite / negative dt must NOT corrupt or snap fade weight.
        env.update([20.0, 20.0], 3, f64::NAN).unwrap();
        assert!((env.indoor_roof_fade() - 0.5).abs() < 1e-5);
        env.update([20.0, 20.0], 4, -2.0).unwrap();
        assert!((env.indoor_roof_fade() - 0.5).abs() < 1e-5);

        // Complete fade in.
        env.update([20.0, 20.0], 5, 0.5).unwrap();
        assert_eq!(env.indoor_roof_fade(), 1.0);

        // Exit roof: fades cleanly back to 0.
        env.update([60.0, 20.0], 6, 0.25).unwrap();
        assert!((env.indoor_roof_fade() - 0.5).abs() < 1e-5);
        env.update([60.0, 20.0], 7, 0.5).unwrap();
        assert_eq!(env.indoor_roof_fade(), 0.0);
        assert!(!env.is_under_enclosed_roof());
    }
}
