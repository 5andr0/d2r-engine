//! Video options (Video page, owner ui).
//!
//! DLSS, anti-aliasing, AO quality and Perspective are live: the viewer glue calls
//! dlsskeys `live::set_sr` / `set_aa` / `set_ao` / `set_perspective`, the scene applies a request between
//! two frames and [`set_busy`] tells the rows while a switch runs. Their start values still come from the owners'
//! environment variables (dlss `D2R_DLSS_SR`, aa925 `D2R_ANTIALIASING` / `D2R_AMBIENT_OCCLUSION`, camera
//! `D2R_PERSPECTIVE`), set by [`exports`] from the stored values. VSync is live: dlsskeys `vsync::set` / `get` (key Y changes the same
//! state); its start value is `D2R_PRESENT`. Display Mode switches live in a DX12 window
//! ([`set_window_live`]), else at the next start. The owners' code stays unchanged: the viewer loads the store once at the start of a
//! windowed run and [`exports`] gives the stored values in each owner's own env syntax, set only for variables
//! the run does not set itself (HOST POLICY; precedence default < file < env stays). Headless runs export
//! nothing, so other lanes' scripted holds keep their defaults.
//!
//! Rows (SOURCE `videooptionspanelhd.json`): `Row DLSS` (`@DLSS`, `SetDLSSMode`; the game's `@Auto` state is not
//! hosted), `Row VSync` (`@VSync`, a toggle, the viewer default is off), `Row AntiAliasing`
//! (`@AntiAliasing`, states Off / FXAA / SMAA1x / SMAAT2x; FXAA is not hosted by aa925). DLSS Super Resolution turns the original AA off (sr).
use crate::{Def, Kind, Source, Store};
use serde_json::{json, Value};
use std::sync::RwLock;

/// Option ids (permanent document keys).
pub mod ids {
    pub use crate::viewer::DLSS5_STABILIZATION;
    /// DLSS Super Resolution mode (dlss; `D2R_DLSS_SR`).
    pub const DLSS_SR: &str = "video.dlss_sr";
    /// DLSS 5.0 Neural Rendering, independent of Super Resolution.
    pub const DLSS_NR: &str = "video.dlss_nr";
    /// VSync on / off (dlsskeys `vsync`, live; start value `D2R_PRESENT`: fifo = on, anything else = off).
    pub const VSYNC: &str = "video.vsync";
    /// The original anti-aliasing (aa925; `D2R_ANTIALIASING` 0 / 2 / 3).
    pub const ANTI_ALIASING: &str = "video.anti_aliasing";
    /// The original ASSAO quality (ao925 `map_assao::AoQuality::from_env`; `D2R_AMBIENT_OCCLUSION` 0 / 3 / 4).
    pub const AMBIENT_OCCLUSION: &str = "video.ambient_occlusion";
    /// The original "Perspective" option (camera `perspective`; `D2R_PERSPECTIVE`, default off).
    pub const PERSPECTIVE: &str = "video.perspective";
    /// Window mode (viewer `--window`: windowed / fullscreen = borderless at the monitor size). No env: the
    /// viewer applies a stored value at start when the command line gives no `--window` ([`stored_window_mode`]).
    pub const WINDOW_MODE: &str = "video.window_mode";
    /// Graphics Quality preset selector (`Low` / `Medium` / `High` / `Very High` / `Custom`).
    pub const GRAPHICS_PRESET: &str = "video.graphics_preset";
    /// Original texture detail tier, applied during resource loading at startup.
    pub const CHARACTER_DETAIL: &str = "video.character_detail";
    pub const ENVIRONMENT_DETAIL: &str = "video.environment_detail";
    pub const TEXTURE_QUALITY: &str = "video.texture_quality";
    /// Original "Anisotropic Filtering" (`Row TextureAnisotropy`, `SetTextureAnisotropy`; stored 0..4 = 1x..16x):
    /// selects `map_environment::original_sampler_table` s0/s1 `MaxAnisotropy` (`D2R_TEXTURE_ANISOTROPY`, applies at next start).
    pub const TEXTURE_ANISOTROPY: &str = "video.texture_anisotropy";
    /// Transparent particle draw resolution, selected on startup.
    pub const TRANSPARENCY_QUALITY: &str = "video.transparency_quality";
    /// The original "Vfx Quality" (SOURCE `Row VfxQuality`, `SetVfxQuality`; stored 0..4 = Low..Ultra): the particle
    /// budget of vfx `map_particles::vfx` (start value `D2R_VFX_QUALITY`, word or 0..4; live via
    /// `set_tier`). Viewer default Ultra = no budget (the original descriptor default is Very High).
    pub const VFX_QUALITY: &str = "video.vfx_quality";
    /// Original "VFX Lighting Quality" (`Row VfxLightingQuality`, `SetVfxLightingQuality`; stored 0..3 = Low..Ultra):
    /// particle light admission budgets in `map_lights` (`D2R_VFX_LIGHTING_QUALITY`, live via `set_vfx_lighting_quality`).
    pub const VFX_LIGHTING_QUALITY: &str = "video.vfx_lighting_quality";
    /// The original "Shadow Quality" (perf `map_shadows::set_shadow_quality`, live; start value
    /// `D2R_SHADOW_QUALITY` 1..4).
    pub const SHADOW_QUALITY: &str = "video.shadow_quality";
    /// The original "Framerate Cap" (camera `framecap::viewer::set`, live; start value `D2R_FRAMECAP`,
    /// 0 = uncapped).
    pub const FRAMERATE_CAP: &str = "video.framerate_cap";
    /// The original "Sharpening" slider (SOURCE `Row Sharpening`, `SetSharpening`; 0..100, step 1, default 6, cleanup
    /// STATIC): live through dlsskeys `live::set_sharpening` (final upsample CB4[1].z and DLSS SR Sharpness =
    /// value / 100 from the next frame); start value `D2R_SHARPENING` (map_display `sharpening_setting`).
    pub const SHARPENING: &str = "video.sharpening";
    /// The original "Brightness" (SOURCE `Row GammaCalibration`, label `@BrightnessHD`; its
    /// calibration panel `gammacalibrationpanelhd.json` holds one slider `GammaHD`, `SetGammaHD`, `"increment": 100`).
    /// Stored as the client stores it: 1600..3200, default 2400 (STATIC descriptor; this host's Settings.json
    /// "GammaHD": 2400). Live through d2r_render `display_calibration` (LUT_COMBINE1 CB10 [52].z = value / 1000,
    /// [49].w = the SDR slope; SDR only); start value `D2R_GAMMA_HD`.
    pub const GAMMA_HD: &str = "video.gamma_hd";
}

/// SOURCE `Row WindowMode` states `@Windowed` / `@Fullscreen` (the viewer's fullscreen is borderless, HOST POLICY).
pub const WINDOW_MODE: &[&str] = &["windowed", "fullscreen"];

/// The stored window mode as the viewer's `--window` word, only when the options file sets it (the default leaves the
/// viewer's own `auto`).
pub fn stored_window_mode(s: &Store) -> Option<&'static str> {
    if s.source(ids::WINDOW_MODE) != Source::Stored {
        return None;
    }
    let v = s.get(ids::WINDOW_MODE);
    WINDOW_MODE.iter().copied().find(|w| v.as_str() == Some(*w))
}

/// Graphics Quality presets in exact retail order (`Custom` rightmost).
pub const GRAPHICS_PRESET: &[&str] = &["low", "medium", "high", "very-high", "custom"];

/// Individual graphics quality option ids controlled by the Graphics Quality preset table.
pub const GRAPHICS_PRESET_ROWS: &[&str] = &[
    ids::TEXTURE_QUALITY,
    ids::TEXTURE_ANISOTROPY,
    ids::AMBIENT_OCCLUSION,
    ids::CHARACTER_DETAIL,
    ids::ENVIRONMENT_DETAIL,
    ids::TRANSPARENCY_QUALITY,
    ids::SHADOW_QUALITY,
    ids::ANTI_ALIASING,
    ids::VFX_QUALITY,
    ids::VFX_LIGHTING_QUALITY,
];

/// Preset values for each named Graphics Quality tier (`low`, `medium`, `high`, `very-high`).
/// Returns `None` for `"custom"` or unknown names.
pub fn graphics_preset_values(preset: &str) -> Option<[(&'static str, &'static str); 10]> {
    match preset {
        "low" => Some([
            (ids::TEXTURE_QUALITY, "low"),
            (ids::TEXTURE_ANISOTROPY, "1x"),
            (ids::AMBIENT_OCCLUSION, "off"),
            (ids::CHARACTER_DETAIL, "low"),
            (ids::ENVIRONMENT_DETAIL, "low"),
            (ids::TRANSPARENCY_QUALITY, "high"),
            (ids::SHADOW_QUALITY, "low"),
            (ids::ANTI_ALIASING, "off"),
            (ids::VFX_QUALITY, "low"),
            (ids::VFX_LIGHTING_QUALITY, "low"),
        ]),
        "medium" => Some([
            (ids::TEXTURE_QUALITY, "medium"),
            (ids::TEXTURE_ANISOTROPY, "1x"),
            (ids::AMBIENT_OCCLUSION, "off"),
            (ids::CHARACTER_DETAIL, "medium"),
            (ids::ENVIRONMENT_DETAIL, "medium"),
            (ids::TRANSPARENCY_QUALITY, "high"),
            (ids::SHADOW_QUALITY, "medium"),
            (ids::ANTI_ALIASING, "smaa-1x"),
            (ids::VFX_QUALITY, "medium"),
            (ids::VFX_LIGHTING_QUALITY, "medium"),
        ]),
        "high" => Some([
            (ids::TEXTURE_QUALITY, "high"),
            (ids::TEXTURE_ANISOTROPY, "2x"),
            (ids::AMBIENT_OCCLUSION, "high"),
            (ids::CHARACTER_DETAIL, "high"),
            (ids::ENVIRONMENT_DETAIL, "high"),
            (ids::TRANSPARENCY_QUALITY, "high"),
            (ids::SHADOW_QUALITY, "high"),
            (ids::ANTI_ALIASING, "smaa-t2x"),
            (ids::VFX_QUALITY, "high"),
            (ids::VFX_LIGHTING_QUALITY, "high"),
        ]),
        "very-high" => Some([
            (ids::TEXTURE_QUALITY, "veryhigh"),
            (ids::TEXTURE_ANISOTROPY, "16x"),
            (ids::AMBIENT_OCCLUSION, "very-high"),
            (ids::CHARACTER_DETAIL, "veryhigh"),
            (ids::ENVIRONMENT_DETAIL, "veryhigh"),
            (ids::TRANSPARENCY_QUALITY, "very-high"),
            (ids::SHADOW_QUALITY, "very-high"),
            (ids::ANTI_ALIASING, "smaa-t2x"),
            (ids::VFX_QUALITY, "very-high"),
            (ids::VFX_LIGHTING_QUALITY, "high"),
        ]),
        _ => None,
    }
}

/// Returns the named Graphics Quality preset whose table matches every individual graphics setting in `s`,
/// or `"custom"` when no named preset matches.
pub fn detect_graphics_preset(s: &Store) -> &'static str {
    for preset in ["low", "medium", "high", "very-high"] {
        if let Some(entries) = graphics_preset_values(preset) {
            if entries.iter().all(|(id, expected)| s.get(id).as_str() == Some(*expected)) {
                return preset;
            }
        }
    }
    "custom"
}

/// Applies a named Graphics Quality preset (`low` / `medium` / `high` / `very-high`) to all individual quality
/// settings, or selects `"custom"` without altering individual settings. Returns `true` for any valid preset
/// (including idempotent re-application of the currently active preset) and `false` for unknown names.
pub fn apply_graphics_preset(s: &mut Store, preset: &str) -> bool {
    if !GRAPHICS_PRESET.contains(&preset) || s.def(ids::GRAPHICS_PRESET).is_none() {
        return false;
    }
    let _ = s.set(ids::GRAPHICS_PRESET, Value::from(preset));
    true
}

pub const DLSS_SR: &[&str] = &["off", "quality", "balanced", "performance", "ultra-performance"];
pub const ANTI_ALIASING: &[&str] = &["off", "smaa-1x", "smaa-t2x"];
/// Hosted AO qualities (the game's Low / Medium are not hosted by ao925).
pub const AMBIENT_OCCLUSION: &[&str] = &["off", "high", "very-high"];
pub const TRANSPARENCY_QUALITY: &[&str] = &["high", "very-high", "ultra"];
/// SOURCE `Row VfxQuality` states Low / Medium / High / VeryHigh / Ultra = stored values 0..4 (vfx `Tier`).
pub const VFX_QUALITY: &[&str] = &["low", "medium", "high", "very-high", "ultra"];
/// SOURCE `Row VfxLightingQuality` states Low / Medium / High / Ultra = stored values 0..3.
pub const VFX_LIGHTING_QUALITY: &[&str] = &["low", "medium", "high", "ultra"];
/// The VFX Lighting Quality stored level (0..=3) of a stored word and back.
pub fn vfx_lighting_level(w: &str) -> Option<u8> {
    VFX_LIGHTING_QUALITY.iter().position(|x| *x == w).map(|i| i as u8)
}
pub fn vfx_lighting_word(level: u8) -> Option<&'static str> {
    VFX_LIGHTING_QUALITY.get(level as usize).copied()
}
pub const TEXTURE_QUALITY: &[&str] = &["low", "medium", "high", "veryhigh"];
/// SOURCE `Row TextureAnisotropy` states Anisotropy1..Anisotropy16 = stored values 0..4 (MaxAnisotropy 1..16).
pub const TEXTURE_ANISOTROPY: &[&str] = &["1x", "2x", "4x", "8x", "16x"];
/// The Texture Anisotropy quality index (0..=4) of a stored word and back.
pub fn anisotropy_quality(w: &str) -> Option<u32> {
    TEXTURE_ANISOTROPY.iter().position(|x| *x == w).map(|i| i as u32)
}
pub fn anisotropy_word(quality: u32) -> Option<&'static str> {
    TEXTURE_ANISOTROPY.get(quality as usize).copied()
}
/// SOURCE `Row ShadowQuality` states Low / Medium / High / VeryHigh = option values 1..4 (map_shadows filter modes).
pub const SHADOW_QUALITY: &[&str] = &["low", "medium", "high", "very-high"];
/// The Shadow Quality level (1..4) of a stored word and back.
pub fn shadow_level(w: &str) -> Option<u32> {
    SHADOW_QUALITY.iter().position(|x| *x == w).map(|i| i as u32 + 1)
}
pub fn shadow_word(level: u32) -> Option<&'static str> {
    SHADOW_QUALITY.get((level as usize).checked_sub(1)?).copied()
}

/// perf OP4: GammaHD descriptor range and default (STATIC; d2r_render `display_calibration` has the same).
pub const GAMMA_HD_MIN: i64 = 1600;
pub const GAMMA_HD_MAX: i64 = 3200;
pub const GAMMA_HD_DEFAULT: i64 = 2400;

pub fn defs() -> Vec<Def> {
    vec![
        Def { id: ids::DLSS_SR, kind: Kind::Word(DLSS_SR), default: json!("off"), env: Some("D2R_DLSS_SR") },
        Def { id: ids::DLSS_NR, kind: Kind::OptionalBool, default: Value::Null, env: None },
        Def { id: ids::DLSS5_STABILIZATION, kind: Kind::Bool, default: json!(true), env: None },
        Def { id: ids::VSYNC, kind: Kind::Bool, default: json!(false), env: Some("D2R_PRESENT") },
        Def { id: ids::ANTI_ALIASING, kind: Kind::Word(ANTI_ALIASING), default: json!("smaa-t2x"), env: Some("D2R_ANTIALIASING") },
        Def { id: ids::AMBIENT_OCCLUSION, kind: Kind::Word(AMBIENT_OCCLUSION), default: json!("very-high"), env: Some("D2R_AMBIENT_OCCLUSION") },
        Def { id: ids::PERSPECTIVE, kind: Kind::Bool, default: json!(false), env: Some("D2R_PERSPECTIVE") },
        Def { id: ids::WINDOW_MODE, kind: Kind::Word(WINDOW_MODE), default: json!("windowed"), env: None },
        Def { id: ids::GRAPHICS_PRESET, kind: Kind::Word(GRAPHICS_PRESET), default: json!("custom"), env: None },
        Def { id: ids::TEXTURE_QUALITY, kind: Kind::Word(TEXTURE_QUALITY), default: json!("veryhigh"), env: Some("D2R_TEXTURE_QUALITY") },
        Def { id: ids::TEXTURE_ANISOTROPY, kind: Kind::Word(TEXTURE_ANISOTROPY), default: json!("16x"), env: Some("D2R_TEXTURE_ANISOTROPY") },
        Def { id: ids::CHARACTER_DETAIL, kind: Kind::Word(TEXTURE_QUALITY), default: json!("veryhigh"), env: Some("D2R_CHARACTER_DETAIL") },
        Def { id: ids::ENVIRONMENT_DETAIL, kind: Kind::Word(TEXTURE_QUALITY), default: json!("veryhigh"), env: Some("D2R_ENVIRONMENT_DETAIL") },
        Def { id: ids::TRANSPARENCY_QUALITY, kind: Kind::Word(TRANSPARENCY_QUALITY), default: json!("ultra"), env: Some("D2R_TRANSPARENCY_QUALITY") },
        // default Ultra = no particle budget, the viewer's behaviour before vfx (the game's is Very High)
        Def { id: ids::VFX_QUALITY, kind: Kind::Word(VFX_QUALITY), default: json!("ultra"), env: Some("D2R_VFX_QUALITY") },
        // default Ultra = 1024-light admission tier (the original descriptor default is High = 2)
        Def { id: ids::VFX_LIGHTING_QUALITY, kind: Kind::Word(VFX_LIGHTING_QUALITY), default: json!("ultra"), env: Some("D2R_VFX_LIGHTING_QUALITY") },
        // default High = 3: the game's registered default (map_shadows SHADOW_QUALITY_DEFAULT, STATIC) and the viewer's
        // mode today; this host's Settings.json has 4, which renders wrong in the viewer (perf, UNRESOLVED)
        Def { id: ids::SHADOW_QUALITY, kind: Kind::Word(SHADOW_QUALITY), default: json!("high"), env: Some("D2R_SHADOW_QUALITY") },
        // range and default 0 = uncapped: framecap MIN / MAX / DEFAULT (STATIC); this host's Settings.json: 0
        Def { id: ids::FRAMERATE_CAP, kind: Kind::Int { min: 0, max: 300 }, default: json!(0), env: Some("D2R_FRAMECAP") },
        // range 0..100 and default 6: cleanup STATIC read of the setting (host Settings.json "Sharpening": 6)
        Def { id: ids::SHARPENING, kind: Kind::Int { min: 0, max: 100 }, default: json!(6), env: Some("D2R_SHARPENING") },
        // Range 1600..3200 and default 2400 (STATIC descriptor; host Settings.json "GammaHD": 2400)
        Def { id: ids::GAMMA_HD, kind: Kind::Int { min: GAMMA_HD_MIN, max: GAMMA_HD_MAX }, default: json!(GAMMA_HD_DEFAULT), env: Some("D2R_GAMMA_HD") },
    ]
}

/// The original frame-rate slider table (camera STATIC): 101
/// positions; position 0 = 0, then bands of (first position, first value, step). Framerate Target uses it directly;
/// Framerate Cap through the shifted pair ([`cap_value`] / [`cap_position`]).
const RATE_BANDS: [(i32, i32, i32); 5] = [(1, 8, 1), (23, 30, 2), (44, 72, 3), (68, 144, 4), (86, 216, 6)];
/// The last slider position of the frame-rate rows (positions 0..=100).
pub const RATE_POSITIONS: i32 = 100;

/// Framerate Target value at a slider position (0 -> 0, 1..22 -> 8..29, ..., 100 -> 300).
pub fn rate_value(pos: i32) -> i32 {
    let pos = pos.clamp(0, RATE_POSITIONS);
    RATE_BANDS.iter().rev().find(|(p, _, _)| pos >= *p).map_or(0, |(p, v, step)| v + (pos - p) * step)
}

/// The slider position of a Framerate Target value: the first band whose start is at or below it, integer division
/// (an off-grid value shows at the position below; 1..7 -> 0).
pub fn rate_position(v: i32) -> i32 {
    RATE_BANDS.iter().rev().find(|(_, s, _)| v >= *s).map_or(0, |(p, s, step)| (p + (v - s) / step).min(RATE_POSITIONS))
}

/// Framerate Cap value at a slider position: positions 0..99 = the table one position up (8..300), the right end 100
/// = 0 = no cap (camera STATIC).
pub fn cap_value(pos: i32) -> i32 {
    if pos >= RATE_POSITIONS {
        0
    } else {
        rate_value(pos.max(0) + 1)
    }
}

/// The slider position of a stored Framerate Cap: 0 -> the right end; else the table position one down. HYPOTHESIS:
/// 1..7 (no table position) show at position 0, like the target's 1..7.
pub fn cap_position(v: i32) -> i32 {
    if v <= 0 {
        RATE_POSITIONS
    } else {
        (rate_position(v) - 1).max(0)
    }
}

/// Saved Video preference. The ordinary renderer starts with DLSS 5.0 off on absence.
pub fn dlss_nr_preference(s: &Store) -> Option<bool> {
    s.get(ids::DLSS_NR).as_bool()
}

static DLSS_NR_UNAVAILABLE: RwLock<Option<String>> = RwLock::new(None);

/// Publish hardware and runtime availability without editing the user's stored setting.
pub fn set_dlss_nr_unavailable(reason: Option<String>) {
    *DLSS_NR_UNAVAILABLE.write().unwrap_or_else(|e| e.into_inner()) = reason;
}

pub fn dlss_nr_unavailable() -> Option<String> {
    DLSS_NR_UNAVAILABLE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn stabilization_has_context(s: &Store) -> bool {
    s.get_bool(ids::DLSS_NR) || crate::viewer::bestiary_dlss_nr_preference(s) == Some(true)
}

pub fn dlss_nr_locked(s: &Store, id: &str) -> bool {
    match id {
        ids::DLSS_NR => !s.get_bool(id) && dlss_nr_unavailable().is_some(),
        ids::DLSS5_STABILIZATION => !stabilization_has_context(s) || dlss_nr_unavailable().is_some(),
        _ => false,
    }
}

/// The owner's env spelling -> the stored word, per option (the same digit means different things: DLSS "2" =
/// quality, AA "2" = SMAA 1x). Spellings from `sr::Mode::parse` and `map_smaa::from_setting`.
pub fn alias(id: &str, w: &str) -> Option<&'static str> {
    Some(match (id, w) {
        (ids::DLSS_SR, "" | "0" | "none") => "off",
        (ids::DLSS_SR, "q" | "2") => "quality",
        (ids::DLSS_SR, "b" | "3") => "balanced",
        (ids::DLSS_SR, "perf" | "p" | "4") => "performance",
        (ids::DLSS_SR, "ultraperformance" | "up") => "ultra-performance",
        (ids::ANTI_ALIASING, "0") => "off",
        (ids::ANTI_ALIASING, "2") => "smaa-1x",
        (ids::ANTI_ALIASING, "3") => "smaa-t2x",
        (ids::AMBIENT_OCCLUSION, "0") => "off",
        (ids::AMBIENT_OCCLUSION, "3") => "high",
        (ids::AMBIENT_OCCLUSION, "4") => "very-high",
        // Recognized menu words already matched in parse_env. Other launch
        // values follow the original numeric clamp and full-detail fallback.
        (ids::TEXTURE_QUALITY | ids::CHARACTER_DETAIL | ids::ENVIRONMENT_DETAIL, value) => match value.parse::<i64>() {
            Ok(n) => TEXTURE_QUALITY[(n.clamp(2, 5) - 2) as usize],
            Err(_) => "veryhigh",
        },
        (ids::TRANSPARENCY_QUALITY, value) => match value.parse::<i64>() {
            Ok(n) => TRANSPARENCY_QUALITY[(n.clamp(3, 5) - 3) as usize],
            Err(_) => "ultra",
        },
        (ids::TEXTURE_ANISOTROPY, "0") => "1x",
        (ids::TEXTURE_ANISOTROPY, "1") => "2x",
        (ids::TEXTURE_ANISOTROPY, "2") => "4x",
        (ids::TEXTURE_ANISOTROPY, "3") => "8x",
        (ids::TEXTURE_ANISOTROPY, "4") => "16x",
        // vfx `Tier::parse`: the stored value 0..4 (clamped like the descriptor), anything else Ultra
        (ids::VFX_QUALITY, "veryhigh" | "very high") => "very-high",
        (ids::VFX_QUALITY, value) => match value.parse::<i64>() {
            Ok(n) => VFX_QUALITY[n.clamp(0, 4) as usize],
            Err(_) => "ultra",
        },
        (ids::VFX_LIGHTING_QUALITY, value) => match value.parse::<i64>() {
            Ok(n) => VFX_LIGHTING_QUALITY[n.clamp(0, 3) as usize],
            Err(_) => "ultra",
        },
        (ids::SHADOW_QUALITY, "1") => "low",
        (ids::SHADOW_QUALITY, "2") => "medium",
        (ids::SHADOW_QUALITY, "3") => "high",
        (ids::SHADOW_QUALITY, "4") => "very-high",
        _ => return None,
    })
}

/// `D2R_PRESENT` as `vsync::initial_from` reads it: `fifo` / `vsync` / `on` = vsync on, everything else
/// (`auto`, `mailbox`, `immediate`, other words) = off.
/// `D2R_PERSPECTIVE` as camera `env_flag` reads it: anything but 0 / off / false / empty = on.
pub fn bool_alias(id: &str, w: &str) -> Option<bool> {
    match id {
        ids::VSYNC => Some(matches!(w.trim().to_ascii_lowercase().as_str(), "fifo" | "vsync" | "on")),
        ids::PERSPECTIVE => Some(!matches!(w.trim(), "0" | "off" | "false" | "")),
        _ => None,
    }
}

/// The stored value in the owner's env syntax; `None` = the owner's default, nothing to set.
pub fn env_value(id: &str, v: &serde_json::Value) -> Option<String> {
    Some(match (id, v.as_str()) {
        (ids::VSYNC, _) => return v.as_bool().filter(|on| *on).map(|_| "fifo".into()),
        (ids::PERSPECTIVE, _) => return v.as_bool().filter(|on| *on).map(|_| "1".into()),
        (ids::AMBIENT_OCCLUSION, Some("off")) => "0".into(),
        (ids::AMBIENT_OCCLUSION, Some("high")) => "3".into(),
        (ids::AMBIENT_OCCLUSION, Some("very-high")) => "4".into(),
        (ids::ANTI_ALIASING, Some("off")) => "0".into(),
        (ids::ANTI_ALIASING, Some("smaa-1x")) => "2".into(),
        (ids::ANTI_ALIASING, Some("smaa-t2x")) => "3".into(),
        (ids::TEXTURE_ANISOTROPY, Some(w)) => anisotropy_quality(w)?.to_string(),
        (ids::SHADOW_QUALITY, Some(w)) => shadow_level(w)?.to_string(),
        // 0 (uncapped) is framecap's default; "0" in its env would turn the port off, so it is never exported
        (ids::FRAMERATE_CAP, _) => return v.as_i64().filter(|n| *n > 0).map(|n| n.to_string()),
        // map_display reads 0..100 as given (0 = identity), so every stored value is exported
        (ids::SHARPENING, _) => return v.as_i64().map(|n| n.to_string()),
        // display_calibration reads the stored GammaHD as given
        (ids::GAMMA_HD, _) => return v.as_i64().map(|n| n.to_string()),
        (_, w) => w?.into(),
    })
}

/// (env variable, value) for every video option the options file sets and the run's environment does not
/// (VSync: its start value; later changes go live through `vsync::set`).
pub fn exports(s: &Store) -> Vec<(&'static str, String)> {
    defs()
        .iter()
        .filter(|d| s.source(d.id) == Source::Stored)
        .filter_map(|d| Some((d.env?, env_value(d.id, &s.get(d.id))?)))
        .collect()
}

/// The rows that switch at run time through dlsskeys `live`.
pub const LIVE: &[&str] = &[ids::DLSS_SR, ids::ANTI_ALIASING, ids::AMBIENT_OCCLUSION, ids::PERSPECTIVE, ids::SHARPENING, ids::GAMMA_HD];

static BUSY: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);

/// The viewer glue, every frame: `live::busy()` (Some while a switch is being applied).
pub fn set_busy(b: Option<&'static str>) {
    *BUSY.write().unwrap_or_else(|e| e.into_inner()) = b;
}

static WINDOW_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The viewer glue: true while a window can switch Display Mode live (a DX12 window); else
/// the row applies at the next start.
pub fn set_window_live(on: bool) {
    WINDOW_LIVE.store(on, std::sync::atomic::Ordering::Relaxed);
}
pub fn window_live() -> bool {
    WINDOW_LIVE.load(std::sync::atomic::Ordering::Relaxed)
}

static SR_NEXT_START: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The viewer glue, every frame: dlsskeys `live::nr_ngx_up()` (DLSS NR holds NGX on the device, so the scene
/// refuses a live DLSS SR switch; the stored mode is exported at the next start).
pub fn set_sr_next_start(on: bool) {
    SR_NEXT_START.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The line under a [`LIVE`] row while a switch runs, or under the DLSS row while DLSS NR runs (AUTHORED text),
/// else None.
pub fn busy_note(id: &str) -> Option<String> {
    if id == ids::DLSS_SR && SR_NEXT_START.load(std::sync::atomic::Ordering::Relaxed) {
        return Some("applies at the next start while DLSS NR runs".into());
    }
    let b = *BUSY.read().unwrap_or_else(|e| e.into_inner());
    b.filter(|_| LIVE.contains(&id)).map(|w| format!("{w}, one moment"))
}

/// The store word of the owner's live byte (AA 0 / 2 / 3, AO 0 / 3 / 4) and back: the same spellings as the env.
pub fn word_of_byte(id: &str, b: u8) -> Option<&'static str> {
    alias(id, &b.to_string())
}
pub fn byte_of_word(id: &str, w: &str) -> Option<u8> {
    env_value(id, &json!(w))?.parse().ok()
}

/// A line under a row that depends on another option or value (AUTHORED text).
pub fn note(s: &Store, id: &str) -> Option<String> {
    match id {
        ids::DLSS_NR => dlss_nr_unavailable(),
        ids::DLSS5_STABILIZATION if !stabilization_has_context(s) => Some("Requires DLSS 5.0".into()),
        ids::DLSS5_STABILIZATION => dlss_nr_unavailable().or_else(|| (!s.get_bool(ids::DLSS_NR)).then(|| "Applies in Bestiary only".into())),
        ids::ANTI_ALIASING => s.get(ids::DLSS_SR).as_str().is_some_and(|m| m != "off").then(|| "off while DLSS is on".to_string()),
        // Mode 4 runs the original PCSS branch but large shadowed areas come out lit
        ids::SHADOW_QUALITY => (s.get(id).as_str() == Some("very-high")).then(|| "Very High renders wrong in the viewer today (shadowed areas lit)".to_string()),
        ids::WINDOW_MODE => (!window_live()).then(|| "applies at the next start".to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemBackend, DOC};

    #[test]
    fn dlss5_preferences_are_independent_and_explicit_off_survives() {
        use crate::viewer::{self, ids::BESTIARY_DLSS_NR};
        let mut s = store(Some(r#"{"version":1,"music":50,"video.dlss_nr":false,"video.dlss_sr":"quality"}"#), &[]);
        assert_eq!(dlss_nr_preference(&s), Some(false));
        assert_eq!(viewer::bestiary_dlss_nr_preference(&s), None);
        assert!(s.get_bool(ids::DLSS5_STABILIZATION));
        assert_eq!(note(&s, ids::DLSS5_STABILIZATION).as_deref(), Some("Requires DLSS 5.0"));
        assert!(dlss_nr_locked(&s, ids::DLSS5_STABILIZATION));

        for (gameplay, bestiary) in [(true, false), (false, true), (false, false), (true, true)] {
            s.set(ids::DLSS_NR, Value::Bool(gameplay));
            s.set(BESTIARY_DLSS_NR, Value::Bool(bestiary));
            s.set(ids::DLSS5_STABILIZATION, Value::Bool(false));
            s.save().unwrap();
            s.reload().unwrap();
            assert_eq!(dlss_nr_preference(&s), Some(gameplay));
            assert_eq!(viewer::bestiary_dlss_nr_preference(&s), Some(bestiary));
            assert!(!s.get_bool(ids::DLSS5_STABILIZATION));
            assert_eq!(s.get(ids::DLSS_SR), json!("quality"));
            assert_eq!(dlss_nr_locked(&s, ids::DLSS5_STABILIZATION), !(gameplay || bestiary));
        }

        s.set_default(ids::DLSS_NR);
        s.set_default(ids::DLSS5_STABILIZATION);
        s.save().unwrap();
        s.reload().unwrap();
        assert_eq!(dlss_nr_preference(&s), None);
        assert_eq!(viewer::bestiary_dlss_nr_preference(&s), Some(true));
        assert!(s.get_bool(ids::DLSS5_STABILIZATION));
        assert_eq!(note(&s, ids::DLSS5_STABILIZATION).as_deref(), Some("Applies in Bestiary only"));
    }

    #[test]
    fn saving_bestiary_dlss_does_not_apply_pending_video_edits() {
        use crate::viewer;
        let mut s = store(Some(r#"{"version":1,"video.dlss_nr":true,"video.dlss5_stabilization":false,"future":123}"#), &[]);
        assert!(s.set(ids::DLSS_NR, Value::Bool(false)));
        assert!(s.set(ids::DLSS5_STABILIZATION, Value::Bool(true)));
        viewer::save_bestiary_dlss_nr(&mut s, false).unwrap();
        assert_eq!(dlss_nr_preference(&s), Some(false));
        assert!(s.get_bool(ids::DLSS5_STABILIZATION));
        let saved = s.read_doc(DOC).unwrap().unwrap();
        let reopened = store(Some(&saved), &[]);
        assert_eq!(dlss_nr_preference(&reopened), Some(true));
        assert!(!reopened.get_bool(ids::DLSS5_STABILIZATION));
        assert_eq!(viewer::bestiary_dlss_nr_preference(&reopened), Some(false));
        assert_eq!(reopened.get("future"), json!(123));
        assert!(s.read_doc("options.v1.backup.json").unwrap().is_some());
    }

    #[test]
    fn bestiary_stabilization_saves_the_video_key_without_applying_other_edits() {
        use crate::viewer::{self, ids::BESTIARY_DLSS_NR};
        let mut s = store(Some(r#"{"version":1,"video.dlss_nr":false,"viewer.bestiary_dlss_nr":true,"video.dlss_sr":"quality","future":123}"#), &[]);
        assert!(s.set(ids::DLSS_NR, Value::Bool(true)));
        assert!(s.set(BESTIARY_DLSS_NR, Value::Bool(false)));
        assert!(s.get_bool(ids::DLSS5_STABILIZATION));

        for on in [false, true] {
            viewer::save_dlss5_stabilization(&mut s, on).unwrap();
            assert_eq!(s.get_bool(ids::DLSS5_STABILIZATION), on);
            assert_eq!(dlss_nr_preference(&s), Some(true));
            assert_eq!(viewer::bestiary_dlss_nr_preference(&s), Some(false));
            let saved = s.read_doc(DOC).unwrap().unwrap();
            let reopened = store(Some(&saved), &[]);
            assert_eq!(reopened.get_bool(ids::DLSS5_STABILIZATION), on);
            assert_eq!(dlss_nr_preference(&reopened), Some(false));
            assert_eq!(viewer::bestiary_dlss_nr_preference(&reopened), Some(true));
            assert_eq!(reopened.get(ids::DLSS_SR), json!("quality"));
            assert_eq!(reopened.get("future"), json!(123));
        }
    }

    fn store(doc: Option<&str>, env: &[(&str, &str)]) -> Store {
        let mut b = MemBackend::default();
        if let Some(d) = doc {
            b.docs.insert(DOC.into(), d.into());
        }
        let env: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Store::load(Box::new(b), move |k| env.iter().find(|(e, _)| e == k).map(|(_, v)| v.clone()))
    }

    /// camera STATIC table: the band edges join, position 100 = 300, off-grid values show at the position below,
    /// the cap is the shifted pair with the right end = no cap.
    #[test]
    fn frame_rate_sliders_follow_the_original_table() {
        assert_eq!((rate_value(0), rate_value(1), rate_value(22), rate_value(23)), (0, 8, 29, 30));
        assert_eq!((rate_value(43), rate_value(44), rate_value(67), rate_value(68)), (70, 72, 141, 144));
        assert_eq!((rate_value(85), rate_value(86), rate_value(100)), (212, 216, 300));
        for p in 0..=RATE_POSITIONS {
            assert_eq!(rate_position(rate_value(p)), p, "target round trip at {p}");
            assert_eq!(cap_position(cap_value(p)), p, "cap round trip at {p}");
            if p > 0 {
                assert!(rate_value(p) > rate_value(p - 1), "monotonic at {p}");
            }
        }
        assert_eq!((rate_position(31), rate_position(71), rate_position(301)), (rate_position(30), rate_position(70), 100));
        assert!((1..8).all(|v| rate_position(v) == 0), "1..7 -> position 0");
        assert_eq!((cap_value(0), cap_value(99), cap_value(100)), (8, 300, 0));
        assert_eq!((cap_position(0), cap_position(8), cap_position(300), cap_position(60)), (100, 0, 99, 37));
        assert_eq!(cap_position(31), cap_position(30), "off-grid cap shows at the position below");
        assert_eq!(cap_position(5), 0);
    }

    #[test]
    fn sharpening_is_the_original_slider_and_exports_every_stored_value() {
        let d = defs().into_iter().find(|d| d.id == ids::SHARPENING).unwrap();
        assert_eq!((d.kind, d.default.clone(), d.env), (Kind::Int { min: 0, max: 100 }, json!(6), Some("D2R_SHARPENING")));
        assert!(LIVE.contains(&ids::SHARPENING));
        assert_eq!(store(None, &[]).get(ids::SHARPENING), json!(6));
        assert!(exports(&store(None, &[])).is_empty(), "nothing stored: map_display keeps its default 6");
        for v in [0, 6, 100] {
            let s = store(Some(&format!(r#"{{"format":"d2rvs-options","version":2,"options":{{"video.sharpening":{v}}}}}"#)), &[]);
            assert_eq!(exports(&s), vec![("D2R_SHARPENING", v.to_string())], "stored {v}");
        }
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.sharpening":40}}"#), &[("D2R_SHARPENING", "12")]);
        assert_eq!(s.get(ids::SHARPENING), json!(12), "the run's variable wins");
        assert!(exports(&s).is_empty());
        assert_eq!(note(&s, ids::SHARPENING), None);
    }

    #[test]
    fn stored_values_export_in_the_owners_syntax_unless_the_run_sets_them() {
        let doc = r#"{"format":"d2rvs-options","version":2,"options":{"video.dlss_sr":"balanced","video.vsync":true,"video.anti_aliasing":"smaa-1x"}}"#;
        let s = store(Some(doc), &[]);
        let mut e = exports(&s);
        e.sort();
        assert_eq!(e, vec![("D2R_ANTIALIASING", "2".to_string()), ("D2R_DLSS_SR", "balanced".to_string()), ("D2R_PRESENT", "fifo".to_string())]);
        // a variable given for this run wins and is not exported again
        let s = store(Some(doc), &[("D2R_ANTIALIASING", "0"), ("D2R_DLSS_SR", "q")]);
        assert_eq!(exports(&s), vec![("D2R_PRESENT", "fifo".to_string())]);
        assert_eq!(s.get(ids::ANTI_ALIASING), json!("off"));
        assert_eq!(s.get(ids::DLSS_SR), json!("quality"));
        assert_eq!(s.source(ids::DLSS_SR), Source::Env);
        // nothing stored: nothing exported, the owners keep their own defaults
        assert!(exports(&store(None, &[])).is_empty());
    }

    /// Window Mode: only a stored value reaches the viewer (no env, never exported).
    #[test]
    fn window_mode_only_from_the_file() {
        assert_eq!(stored_window_mode(&store(None, &[])), None, "default: the viewer keeps --window auto");
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.window_mode":"fullscreen"}}"#), &[]);
        assert_eq!(stored_window_mode(&s), Some("fullscreen"));
        assert!(exports(&s).is_empty());
    }

    #[test]
    fn aliases_are_per_option() {
        assert_eq!(alias(ids::DLSS_SR, "2"), Some("quality"));
        assert_eq!(alias(ids::ANTI_ALIASING, "2"), Some("smaa-1x"));
        assert_eq!(alias(ids::VSYNC, "2"), None);
        for w in ANTI_ALIASING {
            assert_eq!(alias(ids::ANTI_ALIASING, &env_value(ids::ANTI_ALIASING, &json!(w)).unwrap()), Some(*w), "round trip {w}");
        }
        // D2R_PRESENT as vsync reads it ('1' is not fifo there, so it is off here too)
        for (raw, on) in [("fifo", true), ("FIFO", true), ("vsync", true), ("on", true), ("mailbox", false), ("immediate", false), ("auto", false), ("1", false)] {
            assert_eq!(store(None, &[("D2R_PRESENT", raw)]).get(ids::VSYNC), json!(on), "D2R_PRESENT={raw}");
        }
        assert_eq!(env_value(ids::VSYNC, &json!(false)), None, "off is the viewer default: nothing to set");
        for w in AMBIENT_OCCLUSION {
            assert_eq!(alias(ids::AMBIENT_OCCLUSION, &env_value(ids::AMBIENT_OCCLUSION, &json!(w)).unwrap()), Some(*w), "round trip {w}");
        }
        assert_eq!(store(None, &[("D2R_PERSPECTIVE", "yes")]).get(ids::PERSPECTIVE), json!(true), "camera env_flag");
        assert_eq!(store(None, &[("D2R_PERSPECTIVE", "off")]).get(ids::PERSPECTIVE), json!(false));
        assert_eq!(env_value(ids::PERSPECTIVE, &json!(true)).as_deref(), Some("1"));
        for (id, words) in [(ids::ANTI_ALIASING, ANTI_ALIASING), (ids::AMBIENT_OCCLUSION, AMBIENT_OCCLUSION)] {
            for w in words {
                let b = byte_of_word(id, w).unwrap();
                assert_eq!(word_of_byte(id, b), Some(*w), "live byte round trip {id} {w}");
            }
        }
        set_busy(Some("switching"));
        assert_eq!(busy_note(ids::DLSS_SR).as_deref(), Some("switching, one moment"));
        assert_eq!(busy_note(ids::VSYNC), None, "only the live rows");
        set_busy(None);
        assert_eq!(busy_note(ids::DLSS_SR), None);
        set_sr_next_start(true);
        set_busy(Some("switching"));
        assert_eq!(busy_note(ids::DLSS_SR).as_deref(), Some("applies at the next start while DLSS NR runs"), "refused, not switching");
        assert_eq!(busy_note(ids::ANTI_ALIASING).as_deref(), Some("switching, one moment"));
        set_sr_next_start(false);
        set_busy(None);
        assert_eq!(busy_note(ids::DLSS_SR), None);
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.dlss_sr":"quality"}}"#), &[]);
        assert_eq!(note(&s, ids::ANTI_ALIASING).as_deref(), Some("off while DLSS is on"));
        assert_eq!(note(&store(None, &[]), ids::ANTI_ALIASING), None);
    }

    #[test]
    fn transparency_quality_exports_saved_levels_and_respects_startup_overrides() {
        let id = ids::TRANSPARENCY_QUALITY;
        let key = "D2R_TRANSPARENCY_QUALITY";
        assert_eq!(store(None, &[]).get(id), json!("ultra"));
        for &tier in TRANSPARENCY_QUALITY {
            let doc = json!({"format": "d2rvs-options", "version": 2, "options": {(id): tier}}).to_string();
            assert!(exports(&store(Some(&doc), &[])).contains(&(key, tier.to_owned())));
            for (raw, expected) in [("0", "high"), ("4", "very-high"), ("8", "ultra"), ("off", "ultra")] {
                let overridden = store(Some(&doc), &[(key, raw)]);
                assert_eq!(overridden.get(id), json!(expected));
                assert!(exports(&overridden).is_empty());
            }
        }
    }

    /// vfx: every saved level survives a restart as `D2R_VFX_QUALITY` in a word vfx `Tier::parse` reads;
    /// an explicit start value wins over the file and is not exported back.
    #[test]
    fn vfx_quality_exports_saved_levels_and_respects_startup_overrides() {
        let id = ids::VFX_QUALITY;
        let key = "D2R_VFX_QUALITY";
        assert_eq!(store(None, &[]).get(id), json!("ultra"));
        for &tier in VFX_QUALITY {
            let doc = json!({"format": "d2rvs-options", "version": 2, "options": {(id): tier}}).to_string();
            let saved = store(Some(&doc), &[]);
            assert_eq!(saved.get(id), json!(tier));
            assert!(exports(&saved).contains(&(key, tier.to_owned())), "{tier}");
            for (raw, expected) in [("0", "low"), ("1", "medium"), ("2", "high"), ("3", "very-high"), ("4", "ultra"), ("-2", "low"), ("9", "ultra"), ("off", "ultra"), ("Very-High", "very-high"), ("veryhigh", "very-high")] {
                let overridden = store(Some(&doc), &[(key, raw)]);
                assert_eq!(overridden.get(id), json!(expected), "{tier} with {key}={raw}");
                assert!(exports(&overridden).is_empty());
            }
        }
    }

    #[test]
    fn texture_quality_persists_and_respects_launch_override() {
        assert_eq!(store(None, &[]).get(ids::TEXTURE_QUALITY), json!("veryhigh"));
        for (raw, tier) in [("-1", "low"), ("2", "low"), ("3", "medium"), ("4", "high"), ("5", "veryhigh"), ("9", "veryhigh"), ("Very-High", "veryhigh"), ("off", "veryhigh")] {
            assert_eq!(store(None, &[("D2R_TEXTURE_QUALITY", raw)]).get(ids::TEXTURE_QUALITY), json!(tier));
        }
        for &tier in TEXTURE_QUALITY {
            let doc = json!({"format": "d2rvs-options", "version": 2,
                             "options": {"video.texture_quality": tier}}).to_string();
            let saved = store(Some(&doc), &[]);
            assert!(exports(&saved).contains(&("D2R_TEXTURE_QUALITY", tier.to_owned())));
            let overridden = store(Some(&doc), &[("D2R_TEXTURE_QUALITY", "medium")]);
            assert_eq!(overridden.get(ids::TEXTURE_QUALITY), json!("medium"));
            assert!(exports(&overridden).is_empty());
        }
    }

    /// Shadow Quality and Framerate Cap: the owners' env spellings, the start exports, the notes.
    #[test]
    fn shadow_quality_and_framerate_cap_rows() {
        let s = store(None, &[]);
        assert_eq!(s.get(ids::SHADOW_QUALITY), json!("high"), "the game's registered default 3");
        assert_eq!(s.get(ids::FRAMERATE_CAP), json!(0), "uncapped");
        for (i, w) in SHADOW_QUALITY.iter().enumerate() {
            let l = i as u32 + 1;
            assert_eq!((shadow_level(w), shadow_word(l)), (Some(l), Some(*w)));
            assert_eq!(store(None, &[("D2R_SHADOW_QUALITY", &l.to_string())]).get(ids::SHADOW_QUALITY), json!(w), "env {l}");
        }
        assert_eq!(shadow_word(0), None);
        let doc = r#"{"format":"d2rvs-options","version":2,"options":{"video.shadow_quality":"medium","video.framerate_cap":144}}"#;
        let mut e = exports(&store(Some(doc), &[]));
        e.sort();
        assert_eq!(e, vec![("D2R_FRAMECAP", "144".to_string()), ("D2R_SHADOW_QUALITY", "2".to_string())]);
        // a stored 0 is the owner's default: "0" would turn framecap off, so nothing is exported
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.framerate_cap":0}}"#), &[]);
        assert!(exports(&s).is_empty());
        assert_eq!(note(&s, ids::FRAMERATE_CAP), None, "retail shows no note under Framerate Cap");
        // D2R_FRAMECAP=off (the port off) is no number: the stored value stays
        assert_eq!(store(Some(doc), &[("D2R_FRAMECAP", "off")]).get(ids::FRAMERATE_CAP), json!(144));
        assert_eq!(store(None, &[("D2R_FRAMECAP", "999")]).get(ids::FRAMERATE_CAP), json!(0), "out of range: refused, the default stays");
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.shadow_quality":"very-high"}}"#), &[]);
        assert!(note(&s, ids::SHADOW_QUALITY).is_some_and(|n| n.contains("renders wrong")));
        assert_eq!(note(&store(None, &[]), ids::SHADOW_QUALITY), None);
    }

    /// Display Mode is live only while the viewer says so (a DX12 window).
    #[test]
    fn window_mode_note_follows_the_live_state() {
        let s = store(None, &[]);
        set_window_live(false);
        assert_eq!(note(&s, ids::WINDOW_MODE).as_deref(), Some("applies at the next start"));
        set_window_live(true);
        assert_eq!(note(&s, ids::WINDOW_MODE), None);
        set_window_live(false);
    }

    /// perf OP4: Brightness (GammaHD) 1600..3200 default 2400; a stored value is kept and exported as given; out of
    /// range is refused (the display clamps its own env).
    #[test]
    fn gamma_hd_row_keeps_saved_values_and_exports_as_given() {
        let s = store(None, &[]);
        assert_eq!((s.get(ids::GAMMA_HD), s.source(ids::GAMMA_HD)), (json!(2400), Source::Default));
        assert!(exports(&s).iter().all(|(k, _)| *k != "D2R_GAMMA_HD"), "default exports nothing");
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.gamma_hd":2800,"video.sharpening":12}}"#), &[]);
        assert_eq!((s.get(ids::GAMMA_HD), s.get(ids::SHARPENING)), (json!(2800), json!(12)));
        assert!(exports(&s).contains(&("D2R_GAMMA_HD", "2800".to_string())));
        let s = store(Some(r#"{"format":"d2rvs-options","version":2,"options":{"video.gamma_hd":5000}}"#), &[]);
        assert_eq!(s.get(ids::GAMMA_HD), json!(2400), "out of range is refused");
        assert!(LIVE.contains(&ids::GAMMA_HD));
    }

    #[test]
    fn texture_anisotropy_exports_sampler_quality_and_respects_startup_overrides() {
        let id = ids::TEXTURE_ANISOTROPY;
        let key = "D2R_TEXTURE_ANISOTROPY";
        assert_eq!(store(None, &[]).get(id), json!("16x"));
        assert!(exports(&store(None, &[])).iter().all(|(k, _)| *k != key));
        for (i, &tier) in TEXTURE_ANISOTROPY.iter().enumerate() {
            assert_eq!((anisotropy_quality(tier), anisotropy_word(i as u32)), (Some(i as u32), Some(tier)));
            let doc = json!({"format": "d2rvs-options", "version": 2, "options": {(id): tier}}).to_string();
            let saved = store(Some(&doc), &[]);
            assert_eq!(saved.get(id), json!(tier));
            assert!(exports(&saved).contains(&(key, i.to_string())), "{tier}");
            for (raw, expected) in [("0", "1x"), ("1", "2x"), ("2", "4x"), ("3", "8x"), ("4", "16x"), ("2X", "2x"), ("8x", "8x")] {
                let overridden = store(Some(&doc), &[(key, raw)]);
                assert_eq!(overridden.get(id), json!(expected), "{tier} with {key}={raw}");
                assert!(exports(&overridden).iter().all(|(k, _)| *k != key));
            }
        }
        assert_eq!(anisotropy_word(5), None);
        // Invalid env value is refused; the default stays.
        assert_eq!(store(None, &[(key, "9")]).get(id), json!("16x"));
        assert_eq!(store(None, &[(key, "32x")]).get(id), json!("16x"));
    }

    #[test]
    fn vfx_lighting_quality_exports_saved_levels_and_respects_startup_overrides() {
        let id = ids::VFX_LIGHTING_QUALITY;
        let key = "D2R_VFX_LIGHTING_QUALITY";
        assert_eq!(store(None, &[]).get(id), json!("ultra"));
        for (i, &tier) in VFX_LIGHTING_QUALITY.iter().enumerate() {
            assert_eq!((vfx_lighting_level(tier), vfx_lighting_word(i as u8)), (Some(i as u8), Some(tier)));
            let doc = json!({"format": "d2rvs-options", "version": 2, "options": {(id): tier}}).to_string();
            let saved = store(Some(&doc), &[]);
            assert_eq!(saved.get(id), json!(tier));
            assert!(exports(&saved).contains(&(key, tier.to_owned())), "{tier}");
            for (raw, expected) in [("0", "low"), ("1", "medium"), ("2", "high"), ("3", "ultra"), ("-1", "low"), ("9", "ultra"), ("off", "ultra"), ("High", "high")] {
                let overridden = store(Some(&doc), &[(key, raw)]);
                assert_eq!(overridden.get(id), json!(expected), "{tier} with {key}={raw}");
                assert!(exports(&overridden).is_empty());
            }
        }
        assert_eq!(vfx_lighting_word(4), None);
    }

    #[test]
    fn graphics_presets_apply_and_transition_to_custom_on_any_individual_edit() {
        assert_eq!(GRAPHICS_PRESET, &["low", "medium", "high", "very-high", "custom"]);

        // Fresh default store doesn't match any single named preset -> Custom.
        let mut s = store(None, &[]);
        assert_eq!(s.get(ids::GRAPHICS_PRESET), json!("custom"));
        assert_eq!(detect_graphics_preset(&s), "custom");

        // Apply each named preset and verify every controlled quality setting matches its table.
        for preset in ["low", "medium", "high", "very-high"] {
            assert!(apply_graphics_preset(&mut s, preset), "apply {preset}");
            assert_eq!(s.get(ids::GRAPHICS_PRESET), json!(preset), "selected {preset}");
            assert_eq!(detect_graphics_preset(&s), preset);
            let entries = graphics_preset_values(preset).unwrap();
            for (row_id, expected) in entries {
                assert_eq!(s.get(row_id), json!(expected), "{preset} -> {row_id}");
            }

            // Editing ANY individual graphics quality setting must auto-transition preset to Custom.
            for (row_id, expected) in entries {
                assert!(apply_graphics_preset(&mut s, preset));
                let def = defs().into_iter().find(|d| d.id == row_id).unwrap();
                let crate::Kind::Word(words) = def.kind else { panic!("{row_id} not a Word option") };
                let alt = words.iter().copied().find(|w| *w != expected).unwrap();
                assert!(s.set(row_id, json!(alt)), "edit {row_id} from {expected} to {alt}");
                assert_eq!(
                    s.get(ids::GRAPHICS_PRESET),
                    json!("custom"),
                    "editing {row_id} from {preset} must switch preset to custom"
                );
            }
        }

        // Selecting Custom explicitly keeps individual settings untouched.
        assert!(apply_graphics_preset(&mut s, "high"));
        assert!(apply_graphics_preset(&mut s, "custom"));
        assert_eq!(s.get(ids::GRAPHICS_PRESET), json!("custom"));
        assert_eq!(s.get(ids::SHADOW_QUALITY), json!("high"));
        assert_eq!(s.get(ids::TEXTURE_ANISOTROPY), json!("2x"));

        // Save/reload preserves named presets automatically from individual settings.
        assert!(apply_graphics_preset(&mut s, "medium"));
        s.save().unwrap();
        s.reload().unwrap();
        assert_eq!(s.get(ids::GRAPHICS_PRESET), json!("medium"));
        assert_eq!(s.get(ids::SHADOW_QUALITY), json!("medium"));

        // Loading mismatched settings shows Custom even if the file stored a stale named preset.
        let mismatched = r#"{"format":"d2rvs-options","version":2,"options":{"video.graphics_preset":"high","video.shadow_quality":"low","video.character_detail":"veryhigh"}}"#;
        let loaded = store(Some(mismatched), &[]);
        assert_eq!(loaded.get(ids::GRAPHICS_PRESET), json!("custom"));

        // Invalid preset name is refused.
        assert!(!apply_graphics_preset(&mut s, "ultra"));
    }
}
