//! Warlock model effect parameters decoded from `WarlockEffectsDefinitionComponent`,
//! constant-buffer row packing for `ps_models_p` (FRESNEL) and `ps_models_outline_p`,
//! outline blur parameters, and `AnimateWarlockEffect` animation state.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Shared white fallback mask texture bound to `t24` for weapon and item draws.
pub const WHITE_MASK_TEXTURE: &str = "data/hd/global/textures/white4x4_alb.texture";

/// Default `WeaponState` bitmask when no hex weapon state is active (`firstbit_lo(8) == 3`).
pub const DEFAULT_WEAPON_STATE: u32 = 8;

/// Byte offsets within the 1,536-byte PS `CB2` (root 16) slice.
pub mod cb2 {
    pub const WEAPON_STATE: usize = 0x15C;
    pub const FRESNEL_GRADIENT_CURSOR: usize = 0x160;
    pub const FRESNEL_U_SCROLL: usize = 0x164;
    pub const FRESNEL_V_SCROLL: usize = 0x168;
    pub const FRESNEL_POWER: usize = 0x16C;
    pub const FRESNEL_VERTICAL_STEP: usize = 0x170;
    pub const FRESNEL_ALPHA: usize = 0x174;
    pub const FRESNEL_NOISE_BASE: usize = 0x178;
    pub const FRESNEL_NOISE_BLEND: usize = 0x17C;
    pub const FRESNEL_UV_SCALE_X: usize = 0x180;
    pub const FRESNEL_UV_SCALE_Y: usize = 0x184;
    pub const MASK_CHANNEL: usize = 0x188;
    pub const UNUSED_ROW24_W: usize = 0x18C;
    pub const OUTLINE_GRADIENT_CURSOR: usize = 0x190;
    pub const OUTLINE_U_SCROLL: usize = 0x194;
    pub const OUTLINE_V_SCROLL: usize = 0x198;
    pub const OUTLINE_INTENSITY: usize = 0x19C;
    pub const OUTLINE_VERTICAL_STEP: usize = 0x1A0;
    pub const OUTLINE_HORIZONTAL_OFFSET: usize = 0x1A4;
    pub const OUTLINE_NOISE_BASE: usize = 0x1A8;
    pub const OUTLINE_NOISE_BLEND: usize = 0x1AC;
    pub const FRESNEL_ENABLE: usize = 0x1B0;
    pub const OUTLINE_ENABLE: usize = 0x1B4;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fresnel {
    pub hand_fresnel_gradient_cursor: f64,
    pub hand_fresnel_u_scroll_step: f64,
    pub hand_fresnel_v_scroll_step: f64,
    pub hand_fresnel_power: f64,
    pub hand_fresnel_alpha: f64,
    pub hand_noise_base_contribution: f64,
    pub hand_noise_blend_contribution: f64,
    #[serde(rename = "handUVScaleX")]
    pub hand_uv_scale_x: f64,
    #[serde(rename = "handUVScaleY")]
    pub hand_uv_scale_y: f64,
    pub weapon_fresnel_gradient_cursor: f64,
    pub weapon_fresnel_u_scroll_step: f64,
    pub weapon_fresnel_v_scroll_step: f64,
    pub weapon_fresnel_power: f64,
    pub weapon_fresnel_alpha: f64,
    pub weapon_noise_base_contribution: f64,
    pub weapon_noise_blend_contribution: f64,
    #[serde(rename = "weaponUVScaleX")]
    pub weapon_uv_scale_x: f64,
    #[serde(rename = "weaponUVScaleY")]
    pub weapon_uv_scale_y: f64,
    pub vertical_cursor_step: f64,
    pub mirrored_weapon_starting_strength: f64,
    pub is_on_arm: bool,
    pub is_on_weapon: bool,
    pub is_on_mirrored_weapon: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    pub hand_outline_gradient_cursor: f64,
    pub hand_outline_u_scroll_step: f64,
    pub hand_outline_v_scroll_step: f64,
    pub hand_outline_intensity: f64,
    pub hand_noise_base_contribution: f64,
    pub hand_noise_blend_contribution: f64,
    pub weapon_outline_gradient_cursor: f64,
    pub weapon_outline_u_scroll_step: f64,
    pub weapon_outline_v_scroll_step: f64,
    pub weapon_outline_intensity: f64,
    pub weapon_noise_base_contribution: f64,
    pub weapon_noise_blend_contribution: f64,
    pub vertical_cursor_step: f64,
    pub horizontal_cursor_offset: f64,
    pub mirrored_weapon_starting_strength: f64,
    pub is_on_arm: bool,
    pub is_on_weapon: bool,
    pub is_on_mirrored_weapon: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelEffects {
    pub fresnel_effect_settings: Fresnel,
    pub outline_effect_settings: Outline,
    #[serde(rename = "GradientRemap")]
    pub gradient_remap: String,
    #[serde(rename = "NoiseBase")]
    pub noise_base: String,
    #[serde(rename = "NoiseBlend")]
    pub noise_blend: String,
    #[serde(rename = "WarlockEffectGradient")]
    pub warlock_effect_gradient: String,
    #[serde(rename = "WarlockEffectMaskHand")]
    pub warlock_effect_mask_hand: String,
    #[serde(rename = "WarlockEffectMaskGlove")]
    pub warlock_effect_mask_glove: String,
}

/// Decodes the unique `WarlockEffectsDefinitionComponent` from a unit JSON document, if present.
pub fn decode(unit: &Value) -> Result<Option<ModelEffects>, String> {
    let entities = unit["entities"].as_array().ok_or("missing entities")?;
    let mut rows = entities
        .iter()
        .filter_map(|entity| entity["components"].as_array())
        .flatten()
        .filter(|row| row["type"] == "WarlockEffectsDefinitionComponent");
    let Some(row) = rows.next() else {
        return Ok(None);
    };
    if rows.next().is_some() {
        return Err("ambiguous Warlock model effects".into());
    }
    if row["fresnelEffectSettings"]["type"] != "FresnelModelEffectParameters"
        || row["outlineEffectSettings"]["type"] != "OutlineModelEffectParameters"
    {
        return Err("unexpected model effect parameter type".into());
    }
    let effects: ModelEffects = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
    for path in [
        &effects.gradient_remap,
        &effects.noise_base,
        &effects.noise_blend,
        &effects.warlock_effect_gradient,
        &effects.warlock_effect_mask_hand,
        &effects.warlock_effect_mask_glove,
    ] {
        if !path.starts_with("data/") || !path.ends_with(".texture") {
            return Err("invalid model effect texture reference".into());
        }
    }
    Ok(Some(effects))
}

/// Resolves the `t24` mask channel index (`0=R`, `1=G`, `2=B`) from a `rarm` armor variant or model path.
pub fn rarm_mask_channel(path_or_variant: &str) -> u32 {
    let lower = path_or_variant.to_ascii_lowercase();
    if lower.contains("hvy") {
        2
    } else if lower.contains("med") {
        1
    } else {
        0
    }
}

/// Material admission for `ps_models_p` FRESNEL permutations (`modelType in {0, 0x40, 0x200}`).
pub fn fresnel_admitted(model_type: u32) -> bool {
    (model_type & !0x240) == 0 && model_type != 0x240
}

/// Selects the `t24` mask texture path for an admitted model material.
pub fn mask_texture_path<'a>(
    effects: &'a ModelEffects,
    model_type: u32,
    material_name: &str,
) -> &'a str {
    if model_type == 0x200 {
        if material_name.contains("Body") {
            &effects.warlock_effect_mask_hand
        } else {
            &effects.warlock_effect_mask_glove
        }
    } else {
        WHITE_MASK_TEXTURE
    }
}

/// Per-model Warlock effect role used when packing PS `CB2` rows 21..=27.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelRole {
    /// Warlock right arm (`rarm`) meshes; `mask_channel` selects R/G/B (`0`/`1`/`2`) of `t24`.
    Arm { mask_channel: u32 },
    /// Warlock slot 5/6 weapon meshes.
    Weapon,
    /// Projected/mirrored weapon copy scaled by `entity_alpha * mirroredWeaponStartingStrength`.
    MirroredWeapon { entity_alpha: f32 },
    /// All other parts and non-Warlock classes (both branch gates zero).
    Disabled,
}

/// Live Warlock effect scalars and switches (initialized from authored JSON defaults and driven
/// by `AnimateWarlockEffect` events when present).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuntimeState {
    pub weapon_state: u32,
    pub arm_fresnel_enabled: bool,
    pub arm_outline_enabled: bool,
    pub weapon_fresnel_enabled: bool,
    pub weapon_outline_enabled: bool,
    pub hand_fresnel_alpha: f32,
    pub hand_outline_intensity: f32,
    pub weapon_fresnel_alpha: f32,
    pub weapon_outline_intensity: f32,
    pub hand_effect_value: f32,
}

impl RuntimeState {
    /// Character-select and weapon-attach defaults copied directly from `WarlockEffectsDefinitionComponent`.
    pub fn from_definition(def: &ModelEffects) -> Self {
        Self {
            weapon_state: DEFAULT_WEAPON_STATE,
            arm_fresnel_enabled: def.fresnel_effect_settings.is_on_arm,
            arm_outline_enabled: def.outline_effect_settings.is_on_arm,
            weapon_fresnel_enabled: def.fresnel_effect_settings.is_on_weapon,
            weapon_outline_enabled: def.outline_effect_settings.is_on_weapon,
            hand_fresnel_alpha: def.fresnel_effect_settings.hand_fresnel_alpha as f32,
            hand_outline_intensity: def.outline_effect_settings.hand_outline_intensity as f32,
            weapon_fresnel_alpha: def.fresnel_effect_settings.weapon_fresnel_alpha as f32,
            weapon_outline_intensity: def.outline_effect_settings.weapon_outline_intensity as f32,
            hand_effect_value: 1.0,
        }
    }

    /// All arm Fresnel, weapon outline, and hand VFX intensities disabled (unarmed Warlock).
    pub fn disabled() -> Self {
        Self {
            weapon_state: 0,
            arm_fresnel_enabled: false,
            arm_outline_enabled: false,
            weapon_fresnel_enabled: false,
            weapon_outline_enabled: false,
            hand_fresnel_alpha: 0.0,
            hand_outline_intensity: 0.0,
            weapon_fresnel_alpha: 0.0,
            weapon_outline_intensity: 0.0,
            hand_effect_value: 0.0,
        }
    }

    /// Applies one `AnimateWarlockEffect` value update for `(effect_type, part)`.
    ///
    /// Mapping:
    /// - `(0, 0)` -> `hand_fresnel_alpha` (`CB2[23].y` on `rarm`, enables arm Fresnel)
    /// - `(1, 0)` -> `hand_outline_intensity` (`CB2[25].w` on `rarm`, enables arm outline)
    /// - `(0, 1)` -> `weapon_fresnel_alpha` (`CB2[23].y` on weapon, enables weapon Fresnel)
    /// - `(1, 1)` -> `weapon_outline_intensity` (`CB2[25].w` on weapon, enables weapon outline)
    /// - `(2, 0)` -> `hand_effect_value` (`WarlockEffectValue` on `vfx_warlock_hand`)
    pub fn apply_animation_value(&mut self, effect_type: u32, part: u32, value: f32) {
        match (effect_type, part) {
            (0, 0) => {
                self.hand_fresnel_alpha = value;
                self.arm_fresnel_enabled = true;
            }
            (1, 0) => {
                self.hand_outline_intensity = value;
                self.arm_outline_enabled = true;
            }
            (0, 1) => {
                self.weapon_fresnel_alpha = value;
                self.weapon_fresnel_enabled = true;
            }
            (1, 1) => {
                self.weapon_outline_intensity = value;
                self.weapon_outline_enabled = true;
            }
            (2, 0) => {
                self.hand_effect_value = value;
            }
            _ => {}
        }
    }

    /// Reads the current value of `(effect_type, part)` for `useCurrentAsStart`.
    pub fn current_animation_value(&self, effect_type: u32, part: u32) -> f32 {
        match (effect_type, part) {
            (0, 0) => self.hand_fresnel_alpha,
            (1, 0) => self.hand_outline_intensity,
            (0, 1) => self.weapon_fresnel_alpha,
            (1, 1) => self.weapon_outline_intensity,
            (2, 0) => self.hand_effect_value,
            _ => 0.0,
        }
    }
}

/// Evaluates `AnimateWarlockEffect` easing over normalized progress `t in [0, 1]`.
///
/// Modes: `0` linear, `1` cubic ease-in, `2` cubic ease-out, `3` cubic ease-in-out.
pub fn ease(mode: u32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match mode {
        1 => t * t * t,
        2 => {
            let u = t - 1.0;
            u * u * u + 1.0
        }
        3 => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                let u = 2.0 * t - 2.0;
                0.5 * u * u * u + 1.0
            }
        }
        _ => t,
    }
}

/// Evaluates one `AnimateWarlockEffect` event at `elapsed` seconds since the event start.
pub fn eval_animation(start_value: f32, end_value: f32, easing: u32, elapsed: f32, duration: f32) -> f32 {
    let t = if duration <= 0.0 {
        1.0
    } else {
        (elapsed / duration).clamp(0.0, 1.0)
    };
    let k = ease(easing, t);
    start_value + (end_value - start_value) * k
}

/// Packs PS `CB2` rows 21..=27 (`0x15C..0x1B8`) inside a 1,536-byte root16 slice.
pub fn write_cb2_slice(
    root16: &mut [u8],
    def: Option<&ModelEffects>,
    role: ModelRole,
    state: Option<&RuntimeState>,
) -> Result<(), String> {
    if root16.len() < cb2::OUTLINE_ENABLE + 4 {
        return Err(format!("root16 slice too short ({} B)", root16.len()));
    }
    let write_u32 = |buf: &mut [u8], at: usize, v: u32| {
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };
    let write_f32 = |buf: &mut [u8], at: usize, v: f32| {
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    };

    // Zero rows 21.w..27.y first so disabled parts and non-Warlock classes stay clean.
    root16[cb2::WEAPON_STATE..cb2::OUTLINE_ENABLE + 4].fill(0);
    let (Some(def), false) = (def, matches!(role, ModelRole::Disabled)) else {
        return Ok(());
    };
    let default_state = RuntimeState::from_definition(def);
    let st = state.unwrap_or(&default_state);
    let weapon_state = if st.weapon_state != 0 {
        st.weapon_state
    } else {
        DEFAULT_WEAPON_STATE
    };
    let f = &def.fresnel_effect_settings;
    let o = &def.outline_effect_settings;

    write_u32(root16, cb2::WEAPON_STATE, weapon_state);
    match role {
        ModelRole::Arm { mask_channel } => {
            write_f32(root16, cb2::FRESNEL_GRADIENT_CURSOR, f.hand_fresnel_gradient_cursor as f32);
            write_f32(root16, cb2::FRESNEL_U_SCROLL, f.hand_fresnel_u_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_V_SCROLL, f.hand_fresnel_v_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_POWER, f.hand_fresnel_power as f32);
            write_f32(root16, cb2::FRESNEL_VERTICAL_STEP, f.vertical_cursor_step as f32);
            write_f32(root16, cb2::FRESNEL_ALPHA, st.hand_fresnel_alpha);
            write_f32(root16, cb2::FRESNEL_NOISE_BASE, f.hand_noise_base_contribution as f32);
            write_f32(root16, cb2::FRESNEL_NOISE_BLEND, f.hand_noise_blend_contribution as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_X, f.hand_uv_scale_x as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_Y, f.hand_uv_scale_y as f32);
            write_u32(root16, cb2::MASK_CHANNEL, mask_channel);
            write_u32(root16, cb2::UNUSED_ROW24_W, 0);
            write_f32(root16, cb2::OUTLINE_GRADIENT_CURSOR, o.hand_outline_gradient_cursor as f32);
            write_f32(root16, cb2::OUTLINE_U_SCROLL, o.hand_outline_u_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_V_SCROLL, o.hand_outline_v_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_INTENSITY, st.hand_outline_intensity);
            write_f32(root16, cb2::OUTLINE_VERTICAL_STEP, o.vertical_cursor_step as f32);
            write_f32(root16, cb2::OUTLINE_HORIZONTAL_OFFSET, o.horizontal_cursor_offset as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BASE, o.hand_noise_base_contribution as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BLEND, o.hand_noise_blend_contribution as f32);
            write_u32(root16, cb2::FRESNEL_ENABLE, u32::from(st.arm_fresnel_enabled));
            write_u32(root16, cb2::OUTLINE_ENABLE, u32::from(st.arm_outline_enabled));
        }
        ModelRole::Weapon => {
            write_f32(root16, cb2::FRESNEL_GRADIENT_CURSOR, f.weapon_fresnel_gradient_cursor as f32);
            write_f32(root16, cb2::FRESNEL_U_SCROLL, f.weapon_fresnel_u_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_V_SCROLL, f.weapon_fresnel_v_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_POWER, f.weapon_fresnel_power as f32);
            write_f32(root16, cb2::FRESNEL_VERTICAL_STEP, f.vertical_cursor_step as f32);
            write_f32(root16, cb2::FRESNEL_ALPHA, st.weapon_fresnel_alpha);
            write_f32(root16, cb2::FRESNEL_NOISE_BASE, f.weapon_noise_base_contribution as f32);
            write_f32(root16, cb2::FRESNEL_NOISE_BLEND, f.weapon_noise_blend_contribution as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_X, f.weapon_uv_scale_x as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_Y, f.weapon_uv_scale_y as f32);
            write_u32(root16, cb2::MASK_CHANNEL, 0);
            write_u32(root16, cb2::UNUSED_ROW24_W, 0);
            write_f32(root16, cb2::OUTLINE_GRADIENT_CURSOR, o.weapon_outline_gradient_cursor as f32);
            write_f32(root16, cb2::OUTLINE_U_SCROLL, o.weapon_outline_u_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_V_SCROLL, o.weapon_outline_v_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_INTENSITY, st.weapon_outline_intensity);
            write_f32(root16, cb2::OUTLINE_VERTICAL_STEP, o.vertical_cursor_step as f32);
            write_f32(root16, cb2::OUTLINE_HORIZONTAL_OFFSET, o.horizontal_cursor_offset as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BASE, o.weapon_noise_base_contribution as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BLEND, o.weapon_noise_blend_contribution as f32);
            write_u32(root16, cb2::FRESNEL_ENABLE, u32::from(st.weapon_fresnel_enabled));
            write_u32(root16, cb2::OUTLINE_ENABLE, u32::from(st.weapon_outline_enabled));
        }
        ModelRole::MirroredWeapon { entity_alpha } => {
            write_f32(root16, cb2::FRESNEL_GRADIENT_CURSOR, f.weapon_fresnel_gradient_cursor as f32);
            write_f32(root16, cb2::FRESNEL_U_SCROLL, f.weapon_fresnel_u_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_V_SCROLL, f.weapon_fresnel_v_scroll_step as f32);
            write_f32(root16, cb2::FRESNEL_POWER, f.weapon_fresnel_power as f32);
            write_f32(root16, cb2::FRESNEL_VERTICAL_STEP, f.vertical_cursor_step as f32);
            write_f32(root16, cb2::FRESNEL_ALPHA, entity_alpha * f.mirrored_weapon_starting_strength as f32);
            write_f32(root16, cb2::FRESNEL_NOISE_BASE, f.weapon_noise_base_contribution as f32);
            write_f32(root16, cb2::FRESNEL_NOISE_BLEND, f.weapon_noise_blend_contribution as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_X, f.weapon_uv_scale_x as f32);
            write_f32(root16, cb2::FRESNEL_UV_SCALE_Y, f.weapon_uv_scale_y as f32);
            write_u32(root16, cb2::MASK_CHANNEL, 0);
            write_u32(root16, cb2::UNUSED_ROW24_W, 0);
            write_f32(root16, cb2::OUTLINE_GRADIENT_CURSOR, o.weapon_outline_gradient_cursor as f32);
            write_f32(root16, cb2::OUTLINE_U_SCROLL, o.weapon_outline_u_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_V_SCROLL, o.weapon_outline_v_scroll_step as f32);
            write_f32(root16, cb2::OUTLINE_INTENSITY, entity_alpha * o.mirrored_weapon_starting_strength as f32);
            write_f32(root16, cb2::OUTLINE_VERTICAL_STEP, o.vertical_cursor_step as f32);
            write_f32(root16, cb2::OUTLINE_HORIZONTAL_OFFSET, o.horizontal_cursor_offset as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BASE, o.weapon_noise_base_contribution as f32);
            write_f32(root16, cb2::OUTLINE_NOISE_BLEND, o.weapon_noise_blend_contribution as f32);
            write_u32(root16, cb2::FRESNEL_ENABLE, u32::from(f.is_on_mirrored_weapon));
            write_u32(root16, cb2::OUTLINE_ENABLE, u32::from(o.is_on_mirrored_weapon));
        }
        ModelRole::Disabled => unreachable!(),
    }
    Ok(())
}

/// Separable 1D box-blur constant buffer (`CB4`, 32 bytes) for `ps_outline_blur_p`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineBlurCb4 {
    pub inv_width: f32,
    pub inv_height: f32,
    pub axis: u32,
    pub radius: u32,
    pub weight: f32,
    pub _pad: [u32; 3],
}

/// Computes the 1D box-blur half-extent `radius = ceil(height / 480.0)` and uniform tap weight `1 / (2 * radius + 1)`.
pub fn outline_blur_params(height: u32) -> (u32, f32) {
    let radius = ((height as f32) * 0.0020833332_f32).ceil() as u32;
    let weight = 1.0_f32 / (2.0_f32 * (radius as f32) + 1.0_f32);
    (radius, weight)
}

impl OutlineBlurCb4 {
    /// Builds `CB4` for vertical (`axis = 0`) or horizontal (`axis = 1`) pass at `(width, height)`.
    pub fn new(width: u32, height: u32, axis: u32) -> Self {
        let (radius, weight) = outline_blur_params(height);
        Self {
            inv_width: 1.0 / width.max(1) as f32,
            inv_height: 1.0 / height.max(1) as f32,
            axis,
            radius,
            weight,
            _pad: [0; 3],
        }
    }

    pub fn to_le_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[0..4].copy_from_slice(&self.inv_width.to_le_bytes());
        out[4..8].copy_from_slice(&self.inv_height.to_le_bytes());
        out[8..12].copy_from_slice(&self.axis.to_le_bytes());
        out[12..16].copy_from_slice(&self.radius.to_le_bytes());
        out[16..20].copy_from_slice(&self.weight.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_def() -> ModelEffects {
        ModelEffects {
            fresnel_effect_settings: Fresnel {
                hand_fresnel_gradient_cursor: 0.35,
                hand_fresnel_u_scroll_step: -0.7,
                hand_fresnel_v_scroll_step: 0.5,
                hand_fresnel_power: 1.0,
                hand_fresnel_alpha: 1.0,
                hand_noise_base_contribution: 1.0,
                hand_noise_blend_contribution: 1.0,
                hand_uv_scale_x: 5.0,
                hand_uv_scale_y: 10.0,
                weapon_fresnel_gradient_cursor: 0.3,
                weapon_fresnel_u_scroll_step: 0.5,
                weapon_fresnel_v_scroll_step: 1.25,
                weapon_fresnel_power: 1.0,
                weapon_fresnel_alpha: 1.0,
                weapon_noise_base_contribution: 1.0,
                weapon_noise_blend_contribution: 1.0,
                weapon_uv_scale_x: 1.0,
                weapon_uv_scale_y: 1.0,
                vertical_cursor_step: 0.325,
                mirrored_weapon_starting_strength: 0.8,
                is_on_arm: true,
                is_on_weapon: false,
                is_on_mirrored_weapon: true,
            },
            outline_effect_settings: Outline {
                hand_outline_gradient_cursor: 1.0,
                hand_outline_u_scroll_step: 0.5,
                hand_outline_v_scroll_step: 1.25,
                hand_outline_intensity: 2.3,
                hand_noise_base_contribution: 1.0,
                hand_noise_blend_contribution: 1.0,
                weapon_outline_gradient_cursor: 0.3,
                weapon_outline_u_scroll_step: 0.5,
                weapon_outline_v_scroll_step: 1.25,
                weapon_outline_intensity: 1.5,
                weapon_noise_base_contribution: 1.0,
                weapon_noise_blend_contribution: 1.2,
                vertical_cursor_step: 0.325,
                horizontal_cursor_offset: 0.4,
                mirrored_weapon_starting_strength: 0.8,
                is_on_arm: false,
                is_on_weapon: true,
                is_on_mirrored_weapon: true,
            },
            gradient_remap: "data/hd/vfx/textures/fresnel/FX_T_gradientMap_Eldritch_hexAll_01.texture".into(),
            noise_base: "data/hd/vfx/textures/fresnel/T_FX_smokey_01.texture".into(),
            noise_blend: "data/hd/vfx/textures/fresnel/T_FX_gaussian_noise_gray.texture".into(),
            warlock_effect_gradient: "data/hd/vfx/textures/fresnel/T_FX_FresnelGrad_03_Hori_Mirror.texture".into(),
            warlock_effect_mask_hand: "data/hd/vfx/textures/fresnel/warlock_vfx_hand_ALB.texture".into(),
            warlock_effect_mask_glove: "data/hd/vfx/textures/fresnel/warlock_vfx_glove_ALB.texture".into(),
        }
    }

    fn rd_u32(buf: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(buf[at..at + 4].try_into().unwrap())
    }

    fn rd_f32(buf: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(buf[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn cb2_packing_matches_all_roles_and_offsets() {
        let def = sample_def();
        let mut r16 = [0xAAu8; 1536];

        // Arm (lit / med / hvy -> mask channels 0 / 1 / 2)
        for (variant, expected_ch) in [("rarm_lit_lod0.model", 0u32), ("rarm_med_lod0.model", 1), ("rarm_hvy_lod0.model", 2)] {
            let ch = rarm_mask_channel(variant);
            assert_eq!(ch, expected_ch);
            write_cb2_slice(&mut r16, Some(&def), ModelRole::Arm { mask_channel: ch }, None).unwrap();
            assert_eq!(rd_u32(&r16, cb2::WEAPON_STATE), 8);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_GRADIENT_CURSOR), 0.35);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_U_SCROLL), -0.7);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_V_SCROLL), 0.5);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_POWER), 1.0);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_VERTICAL_STEP), 0.325);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_ALPHA), 1.0);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_NOISE_BASE), 1.0);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_NOISE_BLEND), 1.0);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_UV_SCALE_X), 5.0);
            assert_eq!(rd_f32(&r16, cb2::FRESNEL_UV_SCALE_Y), 10.0);
            assert_eq!(rd_u32(&r16, cb2::MASK_CHANNEL), expected_ch);
            assert_eq!(rd_u32(&r16, cb2::UNUSED_ROW24_W), 0);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_GRADIENT_CURSOR), 1.0);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_U_SCROLL), 0.5);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_V_SCROLL), 1.25);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_INTENSITY), 2.3);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_VERTICAL_STEP), 0.325);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_HORIZONTAL_OFFSET), 0.4);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_NOISE_BASE), 1.0);
            assert_eq!(rd_f32(&r16, cb2::OUTLINE_NOISE_BLEND), 1.0);
            assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 1);
            assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 0);
        }

        // Weapon
        write_cb2_slice(&mut r16, Some(&def), ModelRole::Weapon, None).unwrap();
        assert_eq!(rd_u32(&r16, cb2::WEAPON_STATE), 8);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_GRADIENT_CURSOR), 0.3);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_U_SCROLL), 0.5);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_V_SCROLL), 1.25);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_UV_SCALE_X), 1.0);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_UV_SCALE_Y), 1.0);
        assert_eq!(rd_u32(&r16, cb2::MASK_CHANNEL), 0);
        assert_eq!(rd_f32(&r16, cb2::OUTLINE_GRADIENT_CURSOR), 0.3);
        assert_eq!(rd_f32(&r16, cb2::OUTLINE_INTENSITY), 1.5);
        assert_eq!(rd_f32(&r16, cb2::OUTLINE_NOISE_BLEND), 1.2);
        assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 0);
        assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 1);

        // Mirrored weapon
        write_cb2_slice(&mut r16, Some(&def), ModelRole::MirroredWeapon { entity_alpha: 0.5 }, None).unwrap();
        assert!((rd_f32(&r16, cb2::FRESNEL_ALPHA) - 0.4).abs() < 1e-6);
        assert!((rd_f32(&r16, cb2::OUTLINE_INTENSITY) - 0.4).abs() < 1e-6);
        assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 1);
        assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 1);

        // Disabled / non-Warlock
        write_cb2_slice(&mut r16, Some(&def), ModelRole::Disabled, None).unwrap();
        assert_eq!(rd_u32(&r16, cb2::WEAPON_STATE), 0);
        assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 0);
        assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 0);

        // Unarmed Warlock (`RuntimeState::disabled()`) keeps arm Fresnel and weapon outline off.
        let unarmed = RuntimeState::disabled();
        write_cb2_slice(&mut r16, Some(&def), ModelRole::Arm { mask_channel: 0 }, Some(&unarmed)).unwrap();
        assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 0);
        assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 0);
        assert_eq!(rd_f32(&r16, cb2::FRESNEL_ALPHA), 0.0);
        write_cb2_slice(&mut r16, Some(&def), ModelRole::Weapon, Some(&unarmed)).unwrap();
        assert_eq!(rd_u32(&r16, cb2::FRESNEL_ENABLE), 0);
        assert_eq!(rd_u32(&r16, cb2::OUTLINE_ENABLE), 0);
        assert_eq!(rd_f32(&r16, cb2::OUTLINE_INTENSITY), 0.0);
    }

    #[test]
    fn blur_params_match_expected_resolutions() {
        let (r720, w720) = outline_blur_params(720);
        assert_eq!(r720, 2);
        assert!((w720 - 1.0 / 5.0).abs() < 1e-6);

        let (r1080, w1080) = outline_blur_params(1080);
        assert_eq!(r1080, 3);
        assert!((w1080 - 1.0 / 7.0).abs() < 1e-6);

        let (r2160, w2160) = outline_blur_params(2160);
        assert_eq!(r2160, 5);
        assert!((w2160 - 1.0 / 11.0).abs() < 1e-6);
    }

    #[test]
    fn material_admission_and_mask_selection() {
        let def = sample_def();
        assert!(fresnel_admitted(0));
        assert!(fresnel_admitted(0x40));
        assert!(fresnel_admitted(0x200));
        assert!(!fresnel_admitted(0x240));
        assert!(!fresnel_admitted(1));
        assert_eq!(mask_texture_path(&def, 0x200, "Warlock_Body_Mat"), def.warlock_effect_mask_hand);
        assert_eq!(mask_texture_path(&def, 0x200, "Warlock_Glove_Mat"), def.warlock_effect_mask_glove);
        assert_eq!(mask_texture_path(&def, 0x0, "Weapon_Mat"), WHITE_MASK_TEXTURE);
        assert_eq!(mask_texture_path(&def, 0x40, "Item_Mat"), WHITE_MASK_TEXTURE);
    }

    #[test]
    fn animate_warlock_effect_easing_and_targets() {
        let def = sample_def();
        let mut st = RuntimeState::from_definition(&def);
        assert_eq!(st.hand_fresnel_alpha, 1.0);
        assert_eq!(st.weapon_outline_intensity, 1.5);
        assert!((ease(0, 0.5) - 0.5).abs() < 1e-6);
        assert!((ease(1, 0.5) - 0.125).abs() < 1e-6);
        assert!((ease(2, 0.5) - 0.875).abs() < 1e-6);
        assert!((ease(3, 0.5) - 0.5).abs() < 1e-6);
        assert!((ease(3, 0.25) - 0.0625).abs() < 1e-6);
        assert!((ease(3, 0.75) - 0.9375).abs() < 1e-6);

        st.apply_animation_value(0, 0, 0.25);
        assert_eq!(st.hand_fresnel_alpha, 0.25);
        assert!(st.arm_fresnel_enabled);
        st.apply_animation_value(1, 1, 0.75);
        assert_eq!(st.weapon_outline_intensity, 0.75);
        assert!(st.weapon_outline_enabled);
        st.apply_animation_value(2, 0, 0.5);
        assert_eq!(st.hand_effect_value, 0.5);
    }
}
