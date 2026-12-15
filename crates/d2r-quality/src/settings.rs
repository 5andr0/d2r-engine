//! Quality option rows: menu word -> stored value -> engine value (STATIC unless marked).
//!
//! The stored value is the number in the game's `Settings.json`. The menu index becomes the stored value by a
//! fixed offset, and the row's descriptor clamps it to its range. Option words follow the viewer's options
//! crate (lower case, `very-high`). The `D2R_*` variables carry the stored value, as `D2R_SHADOW_QUALITY` does.

/// One original quality row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    TextureQuality,
    TextureAnisotropy,
    CharacterDetail,
    EnvironmentDetail,
    TransparencyQuality,
    VfxLightingQuality,
}

impl Row {
    pub const ALL: [Row; 6] = [
        Row::TextureQuality,
        Row::TextureAnisotropy,
        Row::CharacterDetail,
        Row::EnvironmentDetail,
        Row::TransparencyQuality,
        Row::VfxLightingQuality,
    ];

    /// Key in the game's `Settings.json` (DATA: installed `graphicspresetdata.json` & user file).
    pub fn settings_key(self) -> &'static str {
        match self {
            Row::TextureQuality => "Texture Quality",
            Row::TextureAnisotropy => "Texture Anisotropy",
            Row::CharacterDetail => "Character Detail",
            Row::EnvironmentDetail => "Environment Detail",
            Row::TransparencyQuality => "Transparency Quality",
            Row::VfxLightingQuality => "Vfx Lighting Quality",
        }
    }

    /// Menu states in menu order, as option words.
    pub fn words(self) -> &'static [&'static str] {
        match self {
            Row::TextureAnisotropy => &["1x", "2x", "4x", "8x", "16x"],
            Row::TransparencyQuality => &["high", "very-high", "ultra"],
            Row::VfxLightingQuality => &["low", "medium", "high", "ultra"],
            _ => &["low", "medium", "high", "very-high"],
        }
    }

    /// Stored value of the first menu state: menu index + this offset.
    pub fn offset(self) -> u8 {
        match self {
            Row::TextureAnisotropy | Row::VfxLightingQuality => 0,
            Row::TransparencyQuality => 3,
            _ => 2,
        }
    }

    /// Inclusive range of the stored value.
    pub fn range(self) -> (u8, u8) {
        (self.offset(), self.offset() + self.words().len() as u8 - 1)
    }

    /// The default registered by the original descriptor, where it was read.
    /// Character Detail, Environment Detail and Texture Anisotropy: UNRESOLVED (not read).
    pub fn original_default(self) -> Option<u8> {
        match self {
            Row::TextureQuality => Some(5),
            Row::TransparencyQuality => Some(3),
            Row::VfxLightingQuality => Some(2),
            Row::TextureAnisotropy | Row::CharacterDetail | Row::EnvironmentDetail => None,
        }
    }

    /// The viewer's default: the top tier, which the viewer has always loaded and which is the user's install.
    pub fn viewer_default(self) -> u8 {
        self.range().1
    }

    /// Environment variable that carries the stored value.
    pub fn env(self) -> &'static str {
        match self {
            Row::TextureQuality => "D2R_TEXTURE_QUALITY",
            Row::TextureAnisotropy => "D2R_TEXTURE_ANISOTROPY",
            Row::CharacterDetail => "D2R_CHARACTER_DETAIL",
            Row::EnvironmentDetail => "D2R_ENVIRONMENT_DETAIL",
            Row::TransparencyQuality => "D2R_TRANSPARENCY_QUALITY",
            Row::VfxLightingQuality => "D2R_VFX_LIGHTING_QUALITY",
        }
    }

    /// Clamp a stored value into the row's range, as the descriptor does.
    pub fn clamp(self, stored: i64) -> u8 {
        let (lo, hi) = self.range();
        stored.clamp(lo as i64, hi as i64) as u8
    }

    pub fn word(self, stored: u8) -> &'static str {
        self.words()[(self.clamp(stored as i64) - self.offset()) as usize]
    }

    /// Accepts an option word or a stored number.
    pub fn parse(self, text: &str) -> Option<u8> {
        let t = text.trim();
        if let Some(i) = self.words().iter().position(|w| w.eq_ignore_ascii_case(t)) {
            return Some(self.offset() + i as u8);
        }
        t.parse::<i64>().ok().map(|v| self.clamp(v))
    }
}

/// Stored values of the quality rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QualitySettings {
    pub texture_quality: u8,
    pub texture_anisotropy: u8,
    pub character_detail: u8,
    pub environment_detail: u8,
    pub transparency_quality: u8,
    pub vfx_lighting_quality: u8,
}

impl Default for QualitySettings {
    /// Top tiers: what the viewer loads today.
    fn default() -> Self {
        Self {
            texture_quality: Row::TextureQuality.viewer_default(),
            texture_anisotropy: Row::TextureAnisotropy.viewer_default(),
            character_detail: Row::CharacterDetail.viewer_default(),
            environment_detail: Row::EnvironmentDetail.viewer_default(),
            transparency_quality: Row::TransparencyQuality.viewer_default(),
            vfx_lighting_quality: Row::VfxLightingQuality.viewer_default(),
        }
    }
}

impl QualitySettings {
    pub fn get(&self, row: Row) -> u8 {
        match row {
            Row::TextureQuality => self.texture_quality,
            Row::TextureAnisotropy => self.texture_anisotropy,
            Row::CharacterDetail => self.character_detail,
            Row::EnvironmentDetail => self.environment_detail,
            Row::TransparencyQuality => self.transparency_quality,
            Row::VfxLightingQuality => self.vfx_lighting_quality,
        }
    }

    pub fn set(&mut self, row: Row, stored: i64) {
        let v = row.clamp(stored);
        match row {
            Row::TextureQuality => self.texture_quality = v,
            Row::TextureAnisotropy => self.texture_anisotropy = v,
            Row::CharacterDetail => self.character_detail = v,
            Row::EnvironmentDetail => self.environment_detail = v,
            Row::TransparencyQuality => self.transparency_quality = v,
            Row::VfxLightingQuality => self.vfx_lighting_quality = v,
        }
    }

    /// Read the quality rows from the text of a game `Settings.json`. Missing or non-numeric rows keep `self`.
    pub fn with_settings_json(mut self, text: &str) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("Settings.json: {e}"))?;
        for row in Row::ALL {
            if let Some(n) = v.get(row.settings_key()).and_then(|x| x.as_i64()) {
                self.set(row, n);
            }
        }
        Ok(self)
    }

    /// Apply `D2R_*` overrides through a lookup (normally `std::env::var`). Unparsable values are ignored.
    pub fn with_env(mut self, lookup: impl Fn(&str) -> Option<String>) -> Self {
        for row in Row::ALL {
            if let Some(v) = lookup(row.env()).and_then(|t| row.parse(&t)) {
                self.set(row, v as i64);
            }
        }
        self
    }

    pub fn from_process_env() -> Self {
        Self::default().with_env(|k| std::env::var(k).ok())
    }

    /// Texture Quality: global number of top mips the loader may drop, `5 - value` (0..3).
    pub fn texture_skip(&self) -> u32 {
        5 - self.texture_quality.clamp(2, 5) as u32
    }

    /// Texture Anisotropy: sampler `MaxAnisotropy` (`1, 2, 4, 8, 16`) for s0/s1.
    pub fn max_anisotropy(&self) -> u32 {
        1u32 << self.texture_anisotropy.min(4)
    }

    /// Character Detail: default LOD for models the LOD table does not class as environment,
    /// `min(5 - value, 4)` (0..3 through the menu).
    pub fn character_lod(&self) -> u8 {
        (5 - self.character_detail.clamp(2, 5)).min(4)
    }

    /// Environment Detail: default LOD for models the LOD table classes as environment.
    pub fn environment_lod(&self) -> u8 {
        (5 - self.environment_detail.clamp(2, 5)).min(4)
    }

    /// Environment Detail >= 4 (High, VeryHigh): the foliage and clutter alpha-threshold flag.
    pub fn environment_flag(&self) -> bool {
        self.environment_detail >= 4
    }

    /// VFX Lighting Quality tier (`0..=3`: Low..Ultra).
    pub fn vfx_lighting_tier(&self) -> crate::vfx_lighting::Tier {
        crate::vfx_lighting::Tier::from_stored(self.vfx_lighting_quality as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_to_stored_to_engine() {
        assert_eq!(Row::TextureQuality.range(), (2, 5));
        assert_eq!(Row::TextureAnisotropy.range(), (0, 4));
        assert_eq!(Row::TransparencyQuality.range(), (3, 5));
        assert_eq!(Row::VfxLightingQuality.range(), (0, 3));
        assert_eq!(Row::TransparencyQuality.parse("ultra"), Some(5));
        assert_eq!(Row::TextureAnisotropy.parse("1x"), Some(0));
        assert_eq!(Row::TextureAnisotropy.parse("16x"), Some(4));
        assert_eq!(Row::TextureAnisotropy.parse("9"), Some(4));
        assert_eq!(Row::TextureAnisotropy.word(2), "4x");
        assert_eq!(Row::VfxLightingQuality.parse("medium"), Some(1));
        assert_eq!(Row::VfxLightingQuality.parse("ultra"), Some(3));
        assert_eq!(Row::VfxLightingQuality.parse("9"), Some(3));
        assert_eq!(Row::VfxLightingQuality.word(0), "low");
        assert_eq!(Row::CharacterDetail.parse("Very-High"), Some(5));
        assert_eq!(Row::CharacterDetail.parse("9"), Some(5));
        assert_eq!(Row::EnvironmentDetail.word(2), "low");
        let mut s = QualitySettings::default();
        assert_eq!(
            (s.texture_skip(), s.max_anisotropy(), s.character_lod(), s.environment_lod(), s.environment_flag(), s.vfx_lighting_tier()),
            (0, 16, 0, 0, true, crate::vfx_lighting::Tier::ULTRA)
        );
        for (v, lod, skip, flag) in [(2, 3, 3, false), (3, 2, 2, false), (4, 1, 1, true), (5, 0, 0, true)] {
            s.set(Row::TextureQuality, v);
            s.set(Row::CharacterDetail, v);
            s.set(Row::EnvironmentDetail, v);
            assert_eq!((s.character_lod(), s.environment_lod(), s.texture_skip(), s.environment_flag()), (lod, lod, skip, flag));
        }
        for (q, aniso) in [(0, 1), (1, 2), (2, 4), (3, 8), (4, 16)] {
            s.set(Row::TextureAnisotropy, q);
            assert_eq!(s.max_anisotropy(), aniso);
        }
    }

    #[test]
    fn settings_json_and_env() {
        let s = QualitySettings::default()
            .with_settings_json(
                r#"{"Texture Quality": 3, "Texture Anisotropy": 2, "Character Detail": 2, "Environment Detail": 4, "Transparency Quality": 1, "Vfx Lighting Quality": 1}"#,
            )
            .unwrap();
        assert_eq!(
            (s.texture_quality, s.texture_anisotropy, s.character_detail, s.environment_detail, s.transparency_quality, s.vfx_lighting_quality),
            (3, 2, 2, 4, 3, 1)
        );
        let e = s.with_env(|k| match k {
            "D2R_TEXTURE_QUALITY" => Some("very-high".into()),
            "D2R_TEXTURE_ANISOTROPY" => Some("1x".into()),
            "D2R_ENVIRONMENT_DETAIL" => Some("2".into()),
            "D2R_CHARACTER_DETAIL" => Some("nonsense".into()),
            "D2R_VFX_LIGHTING_QUALITY" => Some("low".into()),
            _ => None,
        });
        assert_eq!(
            (e.texture_quality, e.texture_anisotropy, e.character_detail, e.environment_detail, e.vfx_lighting_quality),
            (5, 0, 2, 2, 0)
        );
        assert_eq!(QualitySettings::default().with_env(|_| None), QualitySettings::default());
    }
}
