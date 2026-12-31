//! ui asset layer: the installed game's UI layouts, sprite sheets, fonts and strings, read at
//! run time (GameFiles when active, else the installed CASC storage; never copied, never packaged).
//!
//! Sheets are immutable and shared: one [`Sheet`] (`Arc`) per file, one GPU texture per sheet
//! (`gpu.rs`). Sources:
//! - sprite name `F` in a layout -> `data/hd/global/ui/<F lower case, '\' -> '/'>.sprite`
//!   (skills / load rule, SOURCE: every file named by the panels below exists).
//! - fonts: the layouts name three faces, `"fontFace": "Exocet" | "Formal" | "BlizzardGlobal"`
//!   ([`Face`]). The installed `globaldatahd.json` `LanguageFontRemapper` lists the fonts the game loads
//!   (`fontLoadingInfo`) and, per language, which loaded font draws a face (`fontRemapping`, e.g. Russian draws Formal
//!   with Philosopher). English has no remapping, so each face draws with its own font. Font name -> installed file
//!   ([`FONT_FILES`]): HYPOTHESIS by the files' own `name` table family names (wiki Technical/UI fonts per face).
//! - strings: `data/local/lng/strings/*.json`, `Key` -> `enUS` (SOURCE; `@Key` in a layout).
use crate::jsonc::{self, Profile};
use crate::read_ahead::{Picture, ReadAhead};
use ab_glyph::FontArc;
use d2_mod::{HookPoint, HookRegistry, LocalizationResolve, LocalizationResolvePayload};
use serde_json::Value;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const PROFILE_HD: &str = "data/global/ui/layouts/_profilehd.json";
/// Large Font Mode profile (`"basedOn": "HD"`; Settings.json "Low Vision Mode").
pub const PROFILE_LV: &str = "data/global/ui/layouts/_profilelv.json";
pub const LAYOUTS: &str = "data/global/ui/layouts/";
pub const FONT_EXOCET: &str = "data/hd/ui/fonts/exocetblizzardot-medium.otf";
pub const FONT_FORMAL: &str = "data/hd/ui/fonts/formal436bt.ttf";
pub const FONT_BLIZZARD_GLOBAL: &str = "data/hd/ui/fonts/blizzardglobal-v5_81.ttf";
/// The installed layout holding `LanguageFontRemapper` (SOURCE, frozen host 3.3.93847).
pub const GLOBAL_DATA: &str = "data/global/ui/layouts/globaldatahd.json";
/// The current UI language is English. A future Settings option passes another
/// `LanguageFontRemapper` language name to [`font_names`].
pub const FONT_LANGUAGE: &str = "English";
/// Every font name of the installed `fontLoadingInfo` -> installed file. Each file's `name` table family matches its
/// font name: `BlizzardGlobal` exactly; `Exocet Blizzard Mixed Caps`, `Formal BT`, `Philosopher`, `kodia`, `Iris`
/// (typographic family of `Iris L`), `SNReiIWA-HW-Md`, `TBPGothic-DB`, `AR FangXinShuH7C95U20 EB`,
/// `BlizzardGlobalJAP`, `BlizzardGlobalTCUnicode` (HYPOTHESIS).
pub const FONT_FILES: [(&str, &str); 11] = [
    ("Exocet", FONT_EXOCET),
    ("Formal", FONT_FORMAL),
    ("BlizzardGlobal", FONT_BLIZZARD_GLOBAL),
    ("Philosopher", "data/hd/ui/fonts/philosopher-bolditalic.ttf"),
    ("SNReilWA", "data/hd/ui/fonts/ik4ll3.ttf"),
    ("TB Gothic", "data/hd/ui/fonts/tbgdb_0pp.ttf"),
    ("KoDia", "data/hd/ui/fonts/kodia.ttf"),
    ("Iris", "data/hd/ui/fonts/irisl.ttf"),
    ("AR FangXinShuh", "data/hd/ui/fonts/arfangxinshuh7c95b5_eb_t.ttf"),
    ("BlizzardGlobalJapanese", "data/hd/ui/fonts/bljap_v8_3.ttf"),
    ("BlizzardGlobalTraditionalChinese", "data/hd/ui/fonts/blizzardglobaltcunicode.ttf"),
];

/// Installed file of the `fontLoadingInfo` font `name` (case-insensitive).
pub fn font_file(name: &str) -> Option<&'static str> {
    FONT_FILES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, f)| *f)
}

/// The font that draws each [`Face`] in `language`: the installed `fontRemapping` row with that language and
/// `asFont` = the face, else the face's own font (SOURCE rows; HYPOTHESIS: a face without a row keeps its own font,
/// as English, which has no row, must).
pub fn font_names(remapper: Option<&Value>, language: &str) -> [String; Face::COUNT] {
    let rows = remapper.and_then(|r| r.get("fontRemapping")).and_then(Value::as_array);
    Face::ALL.map(|face| {
        rows.into_iter()
            .flatten()
            .find(|r| {
                r.get("inLanguage").and_then(Value::as_str) == Some(language)
                    && r.get("asFont").and_then(Value::as_str).is_some_and(|a| a.eq_ignore_ascii_case(face.name()))
            })
            .and_then(|r| r.get("useFont").and_then(Value::as_str))
            .unwrap_or(face.name())
            .to_string()
    })
}

/// The `LanguageFontRemapper` fields of the installed global data layout.
pub fn remapper_of(global: &Value) -> Option<&Value> {
    let mut stack = vec![global];
    while let Some(v) = stack.pop() {
        if v.get("type").and_then(Value::as_str) == Some("LanguageFontRemapper") {
            return v.get("fields");
        }
        stack.extend(v.get("children").and_then(Value::as_array).into_iter().flatten());
    }
    None
}
/// Read in order. The first table containing a key wins. Item and skill tables
/// provide localized titles and tab labels. Lobby command completion uses the final table.
pub const STRING_TABLES: [&str; 6] = [
    "data/local/lng/strings/ui.json",
    "data/local/lng/strings/keybinds.json",
    "data/local/lng/strings/ui-controller.json",
    "data/local/lng/strings/item-names.json",
    "data/local/lng/strings/skills.json",
    "data/local/lng/strings/commands.json",
];

/// Read only selected keys from additional tables, preserving earlier translations.
/// ItemStats1j is the presumed connector for the maximum-level CombinedXP line.
pub const STRING_KEYS: [(&str, &str); 1] = [("data/local/lng/strings/item-modifiers.json", "ItemStats1j")];

/// Original file reader (`data/...` path -> bytes).
pub trait Files {
    fn read(&self, rel: &str) -> Result<Vec<u8>, String>;
    /// `read` is GameFiles itself, so a helper thread may read the same bytes through
    /// `d2r_assets::gamefiles::active()` ([`Assets::prefetch_sheets`]).
    fn reads_game_files(&self) -> bool {
        false
    }
}

/// GameFiles when active, else CASC (`CascSource::locate`).
pub struct GameReader {
    casc: Mutex<Option<d2r_assets::casc::CascSource>>,
}

impl GameReader {
    pub fn new() -> Result<Self, String> {
        if d2r_assets::gamefiles::active().is_some() {
            return Ok(GameReader { casc: Mutex::new(None) });
        }
        let c = d2r_assets::casc::CascSource::locate().map_err(|e| e.0)?;
        Ok(GameReader { casc: Mutex::new(Some(c)) })
    }
    pub fn describe(&self) -> &'static str {
        if d2r_assets::gamefiles::active().is_some() { "GameFiles" } else { "CASC" }
    }
}

impl Files for GameReader {
    fn reads_game_files(&self) -> bool {
        d2r_assets::gamefiles::active().is_some()
    }
    fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        if let Some(g) = d2r_assets::gamefiles::active() {
            return g.read(rel).map_err(|e| e.0);
        }
        let mut c = self.casc.lock().map_err(|_| "casc lock".to_string())?;
        match c.as_mut() {
            Some(c) => c.read_raw(rel).map_err(|e| e.0),
            None => Err(format!("{rel}: no game file source")),
        }
    }
}

/// Test / tool reader: a folder holding `data/...`.
pub struct DirReader(pub std::path::PathBuf);
impl Files for DirReader {
    fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.0.join(rel)).map_err(|e| format!("{rel}: {e}"))
    }
}

/// Layout sprite name -> installed file.
pub fn sprite_path(name: &str) -> String {
    let n = name.replace('\\', "/").to_ascii_lowercase();
    let n = n.trim_start_matches('/').trim_end_matches(".sprite");
    format!("data/hd/global/ui/{n}.sprite")
}

/// One decoded `SpA1` strip (RGBA8 straight alpha), frames side by side at `stride`.
#[derive(Debug)]
pub struct Sheet {
    pub name: String,
    pub frame_w: u32,
    pub h: u32,
    pub frames: u32,
    pub stride: u32,
    pub strip_w: u32,
    pub rgba: Vec<u8>,
}

impl Sheet {
    pub fn decode(name: &str, bytes: &[u8]) -> Result<Self, String> {
        // Decode BC1 and BC3 strips from the HD loading panel to RGBA8 too.
        let (h, rgba) = d2r_assets::sprite::strip_rgba(bytes).map_err(|e| format!("{name}: {}", e.0))?;
        Ok(Sheet {
            name: name.to_string(),
            frame_w: h.frame_width,
            h: h.height,
            frames: h.frames,
            // This strip has a one-pixel gutter between frames and none after the last.
            stride: if name.ends_with("/creategame_advancedcheckbox.sprite")
                && u64::from(h.strip_width) + 1 == (u64::from(h.frame_width) + 1) * u64::from(h.frames)
            { h.frame_width + 1 } else { h.stride() },
            strip_w: h.strip_width,
            rgba,
        })
    }
    /// Source rect (x, y, w, h) of frame `f` in the strip (clamped to the last frame).
    pub fn frame_rect(&self, f: u32) -> [u32; 4] {
        let f = f.min(self.frames.saturating_sub(1));
        [f * self.stride, 0, self.frame_w, self.h]
    }
    pub fn size(&self) -> [f32; 2] {
        [self.frame_w as f32, self.h as f32]
    }
    /// Wraps a packed single-image RGBA8 atlas (such as a classic DC6 sprite or bitmap font atlas).
    pub fn from_rgba_atlas(name: impl Into<String>, w: u32, h: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
        Sheet {
            name: name.into(),
            frame_w: w,
            h,
            frames: 1,
            stride: w,
            strip_w: w,
            rgba,
        }
    }
    /// Synthetic sheet for tests.
    pub fn solid(name: &str, w: u32, h: u32, frames: u32, rgba: [u8; 4]) -> Self {
        let strip_w = w * frames;
        Sheet { name: name.into(), frame_w: w, h, frames, stride: w, strip_w, rgba: rgba.repeat((strip_w * h) as usize) }
    }
}

/// Embedded options overlays. Use [`Assets::layout`] to resolve the selected fields
/// from installed layouts before rendering. Row order and store bindings remain local.
pub const OWN_LAYOUTS: &[(&str, &str)] = &[
    ("settingspanel_hd.json", include_str!("../layouts/settingspanelhd.json")),
    ("videooptionspanel_hd.json", include_str!("../layouts/videooptionspanelhd.json")),
    ("gameplayoptionspanel_hd.json", include_str!("../layouts/gameplayoptionspanelhd.json")),
    ("vieweroptionspanel_hd.json", include_str!("../layouts/vieweroptionspanelhd.json")),
];

/// These messages are dispatched by options::frame. Never let a mismatched
/// installed button apply, discard or reset a different action.
fn valid_import(widget: &str, key: &str, value: &Value) -> bool {
    match key {
        "onClickMessage" => matches!(
            (widget, value.as_str()),
            ("AcceptButton", Some("OptionsPanelMessage:AcceptChanges"))
                | ("DefaultButton", Some("OptionsPanelMessage:ResetToDefaults"))
                | ("CancelButton", Some("OptionsPanelMessage:CancelChanges"))
        ),
        "tooltipString" => value.is_string() || value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        "rect" => value.is_object() || value.as_str().is_some_and(|s| s.starts_with('$')),
        "filename" => value.as_str().is_some_and(|s| !s.trim().is_empty()),
        _ => !value.is_null(),
    }
}

/// Resolve only fields selected by the embedded overlay. Match direct children within
/// their parent because names such as Background and Divider recur in different branches.
/// Both inputs have already passed through jsonc::parse, including repeated-key refinement.
/// Keep profile references unresolved so changing font size still affects cached layouts.
fn import_widget_fields(widget: &mut Value, source: Option<&Value>, calibration: &Value) -> Result<(), String> {
    let name = widget["name"].as_str().ok_or("unnamed overlay widget")?.to_owned();
    let obj = widget.as_object_mut().ok_or("invalid overlay widget")?;
    obj.remove("sourceName");
    obj.remove("sourceType");
    if let Some(keys) = obj.remove("importFields").or_else(|| obj.remove("calibrationFields")) {
        let donor = source.ok_or_else(|| format!("missing or ambiguous installed widget {name}"))?;
        let keys = keys.as_array().ok_or_else(|| format!("invalid field list for {name}"))?;
        let fields = obj.get_mut("fields").and_then(Value::as_object_mut).ok_or_else(|| format!("missing fields for {name}"))?;
        for key in keys {
            let key = key.as_str().ok_or_else(|| format!("invalid field name for {name}"))?;
            let value = donor["fields"].get(key).ok_or_else(|| format!("missing installed field {name}.{key}"))?;
            if !valid_import(&name, key, value) {
                return Err(format!("invalid installed field {name}.{key}"));
            }
            if fields.insert(key.to_owned(), value.clone()).is_some() {
                return Err(format!("duplicate overlay field {name}.{key}"));
            }
        }
    }
    if let Some(children) = obj.get_mut("children").and_then(Value::as_array_mut) {
        for child in children {
            let parent = if child.get("calibrationFields").is_some() { Some(calibration) } else { source };
            let matched = parent.and_then(|p| {
                let name = child.get("sourceName").unwrap_or(&child["name"]);
                let kind = child.get("sourceType").unwrap_or(&child["type"]);
                let mut matches = p["children"].as_array()?.iter().filter(|w| w["name"] == *name && w["type"] == *kind);
                let found = matches.next()?;
                matches.next().is_none().then_some(found)
            });
            import_widget_fields(child, matched, calibration)?;
        }
    }
    Ok(())
}

/// Everything the UI reads from the game, loaded once.
pub struct Assets {
    files: Box<dyn Files>,
    pub profile: Profile,
    pub(crate) bestiary_title: Option<SheetRef>,
    pub(crate) bestiary_crystal: Option<SheetRef>,
    pub(crate) bestiary_rail: OnceCell<Option<crate::cinematic_chrome::RailArt>>,
    /// the HD profile while Large Font Mode is on ([`Assets::set_large_font`])
    hd_saved: Option<Profile>,
    layouts: RefCell<HashMap<String, Arc<Value>>>,
    sheets: RefCell<HashMap<String, Option<Arc<Sheet>>>>,
    /// Raw layout-name lookup cache avoiding per-frame `sprite_path` String allocation (`D2R_UI_HUD_CACHE=0` off).
    raw_sheets: RefCell<HashMap<String, Option<Arc<Sheet>>>>,
    /// Cached resolved lower HUD layout + sheets (`D2R_UI_HUD_CACHE=0` off).
    pub(crate) lower_hud: RefCell<Option<Arc<crate::playtest_hud::LowerHudCache>>>,
    /// The prefetch helpers' sheets; a finished one moves into `sheets` at its first use.
    prefetched: Arc<Mutex<Prefetched>>,
    pub strings: HashMap<String, String>,
    /// One parsed font per [`Face`] (`FontArc` shares its bytes: every [`crate::text::Fonts`] clones the handle).
    fonts: Vec<FontArc>,
    /// The `fontLoadingInfo` font name drawing each face ([`Assets::font_name`]).
    font_names: [String; Face::COUNT],
    /// Item pictures read before their first draw (shared with `legacy`).
    read_ahead: ReadAhead,
    /// Lazily populated classic legacy 2D UI sprite, palette, font, and SD layout cache.
    legacy: crate::legacy_assets::LegacyUiAssets,
    pub missing: RefCell<Vec<String>>,
}

pub type SheetRef = Arc<Sheet>;

#[derive(Default)]
struct Prefetched {
    done: HashMap<String, SheetRef>,
    /// Keys a helper has taken and not delivered; false once it could not read one.
    reading: HashMap<String, bool>,
}

/// What [`Assets::sheet_ready`] knows about a sheet without reading it.
#[derive(Debug, Clone)]
pub enum SheetState {
    Ready(SheetRef),
    /// A prefetch helper is on it.
    Reading,
    /// Read before and missing or unreadable.
    Absent,
    /// Nothing has asked for it.
    Unread,
}

/// Font faces of the layouts: every `fontFace` value of the installed layouts and profiles (SOURCE scan of
/// `data/global/ui/layouts/**`, frozen host 3.3.93847: BlizzardGlobal 69 uses in 36 files, Formal 76 in 18,
/// Exocet 5 in 4). They are also the three `asFont` targets of the installed `fontRemapping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    /// also a style without `fontFace` (HYPOTHESIS: the HD default; `StyleSettingsNumeric` names it `Exocet`).
    Exocet = 0,
    /// `"fontFace": "Formal"` (Controls list, character stats, speech).
    Formal = 1,
    /// `"fontFace": "BlizzardGlobal"` (message log, chat, lobby, game lists, credits).
    BlizzardGlobal = 2,
}

impl Face {
    pub const COUNT: usize = 3;
    pub const ALL: [Face; Face::COUNT] = [Face::Exocet, Face::Formal, Face::BlizzardGlobal];

    /// The layout name of the face.
    pub fn name(self) -> &'static str {
        match self {
            Face::Exocet => "Exocet",
            Face::Formal => "Formal",
            Face::BlizzardGlobal => "BlizzardGlobal",
        }
    }

    /// A layout `fontFace`; none = Exocet. An unknown name draws in Exocet and is logged once per name.
    pub fn of(name: Option<&str>) -> Face {
        let Some(name) = name else { return Face::Exocet };
        match Face::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name)) {
            Some(f) => f,
            None => {
                static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
                let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
                if !seen.iter().any(|s| s == name) {
                    eprintln!("906 ui WARNING fontFace {name:?} is not a known face; drawn in Exocet");
                    seen.push(name.to_string());
                }
                Face::Exocet
            }
        }
    }
}

/// Parses each face's font. A face whose font is missing or unreadable draws with the first face's font and is
/// noted in `missing`. None when the first face (Exocet) itself has no font.
fn parse_faces(bytes: Vec<Result<Vec<u8>, String>>, names: &[String; Face::COUNT], missing: &mut Vec<String>) -> Option<Vec<FontArc>> {
    let mut out: Vec<FontArc> = Vec::with_capacity(Face::COUNT);
    for (i, b) in bytes.into_iter().enumerate().take(Face::COUNT) {
        match b.and_then(|b| FontArc::try_from_vec(b).map_err(|e| e.to_string())) {
            Ok(f) => out.push(f),
            Err(e) => {
                let first = out.first()?.clone();
                missing.push(format!("font {} ({}): {e}; drawn with {}", Face::ALL[i].name(), names[i], names[0]));
                out.push(first);
            }
        }
    }
    while out.len() < Face::COUNT {
        out.push(out.first()?.clone());
    }
    Some(out)
}

impl Assets {
    pub(crate) fn read_game_file(&self, path: &str) -> Result<Vec<u8>, String> {
        self.files.read(path)
    }

    /// Underlying game file reader (`data/...` -> bytes).
    pub fn files(&self) -> &dyn Files {
        self.files.as_ref()
    }

    /// Lazily populated classic legacy 2D UI asset cache (zero I/O until first use).
    pub fn legacy(&self) -> &crate::legacy_assets::LegacyUiAssets {
        &self.legacy
    }

    /// Sets the active Act (`1..=5`) palette for classic legacy 2D UI sprites.
    pub fn set_legacy_act(&self, act: u8) {
        self.legacy.set_act(act);
    }

    /// Loads or returns a cached classic legacy `.dc6` sprite atlas using the active Act palette.
    pub fn legacy_sprite(&self, path: &str) -> Option<Arc<crate::legacy_assets::LegacySprite>> {
        self.legacy.sprite(self.files.as_ref(), path)
    }

    /// Loads or returns a cached classic inventory item `.dc6` icon (`data/global/items/<invfile>.dc6`).
    pub fn legacy_item_sprite(&self, invfile: &str) -> Option<Arc<crate::legacy_assets::LegacySprite>> {
        self.legacy.item_sprite(self.files.as_ref(), invfile)
    }

    /// Loads or returns a cached classic class skill icon sheet (`0..=7` class, `8` shared).
    pub fn legacy_skill_icons(&self, class_id: u8) -> Option<Arc<crate::legacy_assets::LegacySprite>> {
        self.legacy.skill_icons(self.files.as_ref(), class_id)
    }

    /// Loads or returns a cached classic Latin bitmap font atlas.
    pub fn legacy_font(
        &self,
        id: d2r_legacy::ui_font::ClassicFontId,
    ) -> Option<Arc<crate::legacy_assets::LegacyFontSheet>> {
        self.legacy.font(self.files.as_ref(), id)
    }

    pub fn load(files: Box<dyn Files>) -> Result<Self, String> {
        let profile = Profile::from_value(jsonc::parse(&String::from_utf8_lossy(&files.read(PROFILE_HD)?))?);
        let mut strings = HashMap::new();
        for t in STRING_TABLES {
            match files.read(t) {
                Ok(b) => {
                    if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)) {
                        for r in rows {
                            if let (Some(k), Some(v)) = (r.get("Key").and_then(Value::as_str), r.get("enUS").and_then(Value::as_str)) {
                                strings.entry(k.to_string()).or_insert_with(|| v.to_string());
                            }
                        }
                    }
                }
                Err(e) => eprintln!("906 ui WARNING string table {t}: {e}"),
            }
        }
        for (t, key) in STRING_KEYS {
            if strings.contains_key(key) {
                continue;
            }
            match files.read(t) {
                Ok(b) => {
                    if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)) {
                        let row = rows.iter().find(|r| r.get("Key").and_then(Value::as_str) == Some(key));
                        if let Some(v) = row.and_then(|r| r.get("enUS")).and_then(Value::as_str) {
                            strings.insert(key.to_string(), v.to_string());
                        }
                    }
                }
                Err(e) => eprintln!("906 ui WARNING string table {t}: {e}"),
            }
        }
        let global = files.read(GLOBAL_DATA).and_then(|b| jsonc::parse(&String::from_utf8_lossy(&b)));
        if let Err(e) = &global {
            eprintln!("906 ui WARNING {GLOBAL_DATA}: {e}; every face draws with its own font");
        }
        let font_names = font_names(global.as_ref().ok().and_then(remapper_of), FONT_LANGUAGE);
        let bytes = font_names
            .iter()
            .map(|n| font_file(n).ok_or_else(|| format!("no installed file for font {n:?}")).and_then(|path| files.read(path)))
            .collect();
        let mut missing = Vec::new();
        let fonts = parse_faces(bytes, &font_names, &mut missing).ok_or_else(|| format!("font Exocet ({}): unreadable", font_names[0]))?;
        for m in &missing {
            eprintln!("906 ui WARNING {m}");
        }
        let read_ahead = ReadAhead::default();
        let mut assets = Assets {
            files,
            profile,
            hd_saved: None,
            bestiary_title: None,
            bestiary_crystal: None,
            bestiary_rail: OnceCell::new(),
            layouts: RefCell::new(HashMap::new()),
            sheets: RefCell::new(HashMap::new()),
            raw_sheets: RefCell::new(HashMap::new()),
            lower_hud: RefCell::new(None),
            prefetched: Default::default(),
            strings,
            fonts,
            font_names,
            read_ahead: read_ahead.clone(),
            legacy: crate::legacy_assets::LegacyUiAssets::with_read_ahead(read_ahead),
            missing: RefCell::new(missing),
        };
        use crate::bestiary::trial;
        assets.bestiary_title = assets.sheet(trial::TABS)
            .and_then(|tabs| trial::centered_title(&tabs)).map(Arc::new);
        assets.bestiary_crystal = assets.bestiary_title.as_deref().and_then(|title| {
            let lobby = assets.sheet("Lobby/Final/ChatGem")?;
            crate::title_crystal::pink_overlay(title, &lobby).map(Arc::new)
        });
        // Register the generated sheet, including a negative cache entry for incomplete installs.
        let badge = crate::town_portal_badge::load(assets.files.as_ref()).map(Arc::new);
        if let Err(reason) = &badge {
            assets.missing.borrow_mut().push(format!("Town Portal badge: {reason}"));
        }
        assets.sheets.get_mut().insert(sprite_path(crate::town_portal_badge::NAME), badge.ok());
        Ok(assets)
    }

    /// Installed dependencies use the same reader and cache as the options row ordering.
    /// Only embedded layouts may request imports. Installed documents cannot select files.
    fn own_layout(&self, name: &str, text: &str) -> Result<Value, String> {
        use crate::options::{GAMEPLAY, GAME_GAMEPLAY, GAME_VIDEO, SETTINGS, VIDEO, VIEWER};

        let mut overlay = jsonc::parse(text)?;
        let (base, calibration) = match name {
            SETTINGS => ("settingspanelhd.json", None),
            VIEWER => (GAME_VIDEO, None),
            VIDEO => (GAME_VIDEO, Some("gammacalibrationpanelhd.json")),
            GAMEPLAY => (GAME_GAMEPLAY, Some("colorblindcalibrationpanelhd.json")),
            _ => return Err(format!("unknown overlay {name}")),
        };
        let page = self.layout(base);
        let calibration = calibration.map(|file| self.layout(file));
        import_widget_fields(&mut overlay, Some(&page), calibration.as_deref().unwrap_or(&Value::Null))?;
        if name == SETTINGS {
            // Validate the hit area using the same profile and coordinate forms as options::frame.
            let tabs = jsonc::fields(&overlay, &self.profile, "OptionsTabs").ok_or("missing OptionsTabs")?;
            if !jsonc::xy_of(tabs.get("tabSize")).iter().all(|n| n.is_finite() && *n > 0.) {
                return Err("invalid installed field OptionsTabs.tabSize".into());
            }
        }
        Ok(overlay)
    }

    /// Layout file `name` (e.g. `pauselayouthd.json`), parsed once.
    pub fn layout(&self, name: &str) -> Arc<Value> {
        if let Some(v) = self.layouts.borrow().get(name) {
            return v.clone();
        }
        let parsed = match OWN_LAYOUTS.iter().find(|(n, _)| *n == name) {
            Some((_, text)) => self.own_layout(name, text),
            None => self.files.read(&format!("{LAYOUTS}{name}")).and_then(|b| jsonc::parse(&String::from_utf8_lossy(&b))),
        };
        let v = match parsed {
            Ok(v) => v,
            Err(e) => {
                self.missing.borrow_mut().push(format!("layout {name}: {e}"));
                Value::Null
            }
        };
        let v = Arc::new(v);
        self.layouts.borrow_mut().insert(name.to_string(), v.clone());
        v
    }

    /// Replaces the cached layout `name` (a game panel with its `basedOn` chain merged,
    /// `options::frame`).
    pub fn put_layout(&self, name: &str, v: Value) {
        self.layouts.borrow_mut().insert(name.to_string(), Arc::new(v));
        if name == crate::playtest_hud::HUD_PANEL {
            *self.lower_hud.borrow_mut() = None;
        }
    }

    /// Resolved fields of widget `widget` in layout `file`.
    pub fn fields(&self, file: &str, widget: &str) -> Value {
        jsonc::fields(&self.layout(file), &self.profile, widget).unwrap_or(Value::Null)
    }

    /// Resolved profile value `$name`.
    pub fn var(&self, name: &str) -> Value {
        self.profile.resolve(&Value::String(format!("${name}")))
    }

    /// Reads ahead what [`Assets::sheet`] will need for the item pictures `icons` (GameFiles only), skipping what is cached.
    pub fn read_ahead_item_icons<'a>(&self, icons: impl IntoIterator<Item = &'a str>) {
        let sheets = self.sheets.borrow();
        let keys = icons.into_iter().map(sprite_path).filter(|key| !sheets.contains_key(key)).collect();
        self.read_ahead.request(keys, || self.game_reader());
    }

    /// [`Assets::read_ahead_item_icons`] for the Legacy 2D panels, which draw `data/global/items/<invfile>.dc6`.
    pub fn read_ahead_legacy_items<'a>(&self, invfiles: impl IntoIterator<Item = &'a str>) {
        let keys = invfiles.into_iter()
            .map(crate::legacy_assets::paths::item_dc6_path)
            .filter(|key| !self.legacy.has_dc6(key))
            .collect();
        self.read_ahead.request(keys, || self.game_reader());
    }

    fn game_reader(&self) -> Option<crate::read_ahead::Reader> {
        let games = d2r_assets::gamefiles::active().filter(|_| self.files.reads_game_files())?;
        Some(Box::new(move |key: &str| games.read(key).map_err(|e| e.0)))
    }

    /// Sprite sheet of a layout name (shared; `None` when the file is missing or unreadable).
    pub fn sheet(&self, name: &str) -> Option<SheetRef> {
        let fast = crate::playtest_hud::ui_hud_cache_on();
        if fast {
            if let Some(s) = self.raw_sheets.borrow().get(name) {
                return s.clone();
            }
        }
        let key = sprite_path(name);
        if let Some(s) = self.sheets.borrow().get(&key) {
            if fast {
                self.raw_sheets.borrow_mut().insert(name.to_string(), s.clone());
            }
            return s.clone();
        }
        if let Some(s) = self.prefetched.lock().unwrap_or_else(|e| e.into_inner()).done.remove(&key) {
            self.sheets.borrow_mut().insert(key, Some(s.clone()));
            if fast {
                self.raw_sheets.borrow_mut().insert(name.to_string(), Some(s.clone()));
            }
            return Some(s);
        }
        let ahead = match self.read_ahead.take(&key) {
            Some(Picture::Sheet(sheet)) => Some(sheet),
            _ => None,
        };
        let s = match ahead.map_or_else(|| self.files.read(&key).and_then(|b| Sheet::decode(&key, &b)).map(Arc::new), Ok) {
            Ok(s) => Some(s),
            Err(e) => {
                self.missing.borrow_mut().push(format!("sprite {name}: {e}"));
                None
            }
        };
        self.sheets.borrow_mut().insert(key, s.clone());
        if fast {
            self.raw_sheets.borrow_mut().insert(name.to_string(), s.clone());
        }
        s
    }

    /// Takes the decoded sheet of the layout sprite `name` out of the cache, so
    /// its pixels are freed once the renderer drops its texture too (`gpu::Renderer::forget_sheet`). A later
    /// [`Assets::sheet`] reads it again.
    pub fn forget_sheet(&self, name: &str) -> Option<SheetRef> {
        self.raw_sheets.borrow_mut().clear();
        *self.lower_hud.borrow_mut() = None;
        let key = sprite_path(name);
        self.prefetched.lock().unwrap_or_else(|e| e.into_inner()).done.remove(&key);
        self.sheets.borrow_mut().remove(&key).flatten()
    }

    /// The sheet of the layout sprite `name` if it is in memory. Never reads or decodes.
    pub fn sheet_ready(&self, name: &str) -> SheetState {
        let key = sprite_path(name);
        if let Some(held) = self.sheets.borrow().get(&key) {
            return held.clone().map_or(SheetState::Absent, SheetState::Ready);
        }
        let mut prefetched = self.prefetched.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = prefetched.done.remove(&key) {
            self.sheets.borrow_mut().insert(key, Some(s.clone()));
            return SheetState::Ready(s);
        }
        match prefetched.reading.get(&key) {
            Some(true) => SheetState::Reading,
            Some(false) => SheetState::Absent,
            None => SheetState::Unread,
        }
    }

    /// Read and decode the sheets of the layout sprite `names` on a helper thread, so that their
    /// first draw takes them from memory. Opening the Bestiary read 12 page sheets on the frame thread (a
    /// 131 ms frame: each first read of an installed file took 7 to 17 ms). The helper reads the same bytes as
    /// the frame would (GameFiles only; another reader keeps reading on first use). A sheet the helper has not
    /// finished yet, or failed to read, is read by the frame as before, which also records a failure.
    pub fn prefetch_sheets(&self, names: &[&str]) -> Option<std::thread::JoinHandle<()>> {
        let games = d2r_assets::gamefiles::active().filter(|_| self.files.reads_game_files())?;
        self.prefetch_with(names, move |key| games.read(key).map_err(|e| e.0))
    }

    /// [`Assets::prefetch_sheets`] over `read`; a sheet held or already being read is not read again.
    fn prefetch_with(&self, names: &[&str], read: impl Fn(&str) -> Result<Vec<u8>, String> + Send + 'static) -> Option<std::thread::JoinHandle<()>> {
        let keys: Vec<String> = {
            let mut prefetched = self.prefetched.lock().unwrap_or_else(|e| e.into_inner());
            let sheets = self.sheets.borrow();
            names.iter().map(|name| sprite_path(name))
                .filter(|key| !sheets.contains_key(key) && !prefetched.done.contains_key(key))
                .collect::<Vec<_>>().into_iter()
                .filter(|key| !prefetched.reading.contains_key(key) && prefetched.reading.insert(key.clone(), true).is_none())
                .collect()
        };
        let into = self.prefetched.clone();
        let taken = keys.clone();
        let helper = std::thread::Builder::new().name("ui sheet prefetch".into()).spawn(move || {
            for key in keys {
                let sheet = read(&key).and_then(|bytes| Sheet::decode(&key, &bytes));
                let mut prefetched = into.lock().unwrap_or_else(|e| e.into_inner());
                match sheet {
                    Ok(sheet) => {
                        prefetched.reading.remove(&key);
                        prefetched.done.insert(key, Arc::new(sheet));
                    }
                    Err(_) => {
                        prefetched.reading.insert(key, false);
                    }
                }
            }
        });
        if helper.is_err() {
            let mut prefetched = self.prefetched.lock().unwrap_or_else(|e| e.into_inner());
            taken.iter().for_each(|key| { prefetched.reading.remove(key); });
        }
        helper.ok()
    }

    /// Inserts a sheet directly (tests).
    pub fn insert_sheet(&self, name: &str, s: Sheet) {
        self.raw_sheets.borrow_mut().clear();
        *self.lower_hud.borrow_mut() = None;
        self.sheets.borrow_mut().insert(sprite_path(name), Some(Arc::new(s)));
    }

    /// `@Key` -> enUS text; other text unchanged; unknown keys keep the key (visible, never invented).
    /// A layout text: `@Key` from the strings, else the text as written. Leading spaces stay and the key after them
    /// is resolved (SOURCE `soundoptionspanelhd.json` indents the Sound Effects sub-rows: `"        @AdvancedUI"`).
    ///
    /// When mod hooks are active, key lookups pass through `localization.resolve` with zero
    /// overhead when unmodded (`d2_mod::has_global_hooks()`).
    pub fn text(&self, s: &str) -> String {
        if !d2_mod::has_global_hooks() {
            return self.text_unhooked(s);
        }
        self.text_with_hooks(d2_mod::global_hooks(), s)
    }

    fn text_unhooked(&self, s: &str) -> String {
        let body = s.trim_start_matches(' ');
        let lead = &s[..s.len() - body.len()];
        match body.strip_prefix('@') {
            Some(k) => format!("{lead}{}", self.strings.get(k).cloned().unwrap_or_else(|| k.to_string())),
            None => s.to_string(),
        }
    }

    /// Resolves `@Key` layout text through an explicit [`HookRegistry`]'s `localization.resolve` hooks.
    pub fn text_with_hooks(&self, hooks: &HookRegistry, s: &str) -> String {
        let body = s.trim_start_matches(' ');
        let lead = &s[..s.len() - body.len()];
        match body.strip_prefix('@') {
            Some(k) => {
                let base = self.strings.get(k).map(String::as_str);
                let resolved = resolve_localized_with(hooks, k, "enUS", base)
                    .unwrap_or_else(|| k.to_string());
                format!("{lead}{resolved}")
            }
            None => s.to_string(),
        }
    }

    /// The parsed font drawing face `f` (a shared handle); None for synthetic assets without fonts.
    pub fn font(&self, f: Face) -> Option<FontArc> {
        self.fonts.get(f as usize).cloned()
    }

    /// The `fontLoadingInfo` font name drawing face `f`.
    pub fn font_name(&self, f: Face) -> &str {
        &self.font_names[f as usize]
    }

    /// Diagnostics (`ui-font-faces --legacy`): the mapping before uifont, every face but Formal drawn with the
    /// Exocet font. Call before creating a [`crate::text::Fonts`].
    #[doc(hidden)]
    pub fn legacy_faces(&mut self) {
        if let Some(exocet) = self.fonts.first().cloned() {
            for f in Face::ALL.into_iter().filter(|f| *f != Face::Formal) {
                self.fonts[f as usize] = exocet.clone();
                self.font_names[f as usize] = Face::Exocet.name().to_string();
            }
        }
    }

    /// Test assets: no files; fonts are given in [`Face`] order (a face without one draws with the first font).
    pub fn synthetic(profile: Profile, fonts: Vec<Vec<u8>>, strings: HashMap<String, String>) -> Self {
        struct NoFiles;
        impl Files for NoFiles {
            fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
                Err(format!("{rel}: synthetic assets"))
            }
        }
        let read_ahead = ReadAhead::default();
        Assets {
            files: Box::new(NoFiles),
            profile,
            hd_saved: None,
            bestiary_title: None,
            bestiary_crystal: None,
            bestiary_rail: OnceCell::new(),
            layouts: RefCell::new(HashMap::new()),
            sheets: RefCell::new(HashMap::new()),
            raw_sheets: RefCell::new(HashMap::new()),
            lower_hud: RefCell::new(None),
            prefetched: Default::default(),
            strings,
            fonts: if fonts.is_empty() {
                Vec::new()
            } else {
                parse_faces(fonts.into_iter().map(Ok).collect(), &Face::ALL.map(|f| f.name().to_string()), &mut Vec::new()).unwrap_or_default()
            },
            font_names: Face::ALL.map(|f| f.name().to_string()),
            read_ahead: read_ahead.clone(),
            legacy: crate::legacy_assets::LegacyUiAssets::with_read_ahead(read_ahead),
            missing: RefCell::new(Vec::new()),
        }
    }
    /// Large Font Mode on / off (Gameplay page). On: the values of `_profilelv.json` replace the
    /// HD profile's values of the same name (SOURCE file, `"basedOn": "HD"`; HYPOTHESIS: the game merges per name,
    /// each value replaced whole). Every layout field is resolved per draw, so the change shows on the next frame.
    /// Off: the HD profile again. The LV file is read at each switch on.
    pub fn set_large_font(&mut self, on: bool) {
        if on == self.large_font() {
            return;
        }
        if !on {
            self.profile = self.hd_saved.take().unwrap_or_default();
            *self.lower_hud.borrow_mut() = None;
            return;
        }
        match self.files.read(PROFILE_LV).and_then(|b| jsonc::parse(&String::from_utf8_lossy(&b))) {
            Ok(lv) => self.apply_lv(lv),
            Err(e) => self.missing.borrow_mut().push(format!("Large Font Mode {PROFILE_LV}: {e}")),
        }
    }

    pub fn large_font(&self) -> bool {
        self.hd_saved.is_some()
    }

    /// The HD profile whether or not Large Font Mode is on: for text that Large Font Mode leaves at its HD size
    /// (in the game, the automap's unit labels keep their size).
    pub fn hd_profile(&self) -> &Profile {
        self.hd_saved.as_ref().unwrap_or(&self.profile)
    }

    fn apply_lv(&mut self, lv: Value) {
        let Value::Object(lv) = lv else { return };
        let mut p = self.profile.clone();
        for (k, v) in lv {
            if k != "basedOn" {
                p.vars.insert(k, v);
            }
        }
        self.hd_saved = Some(std::mem::replace(&mut self.profile, p));
        *self.lower_hud.borrow_mut() = None;
    }

    pub fn insert_layout(&self, name: &str, v: Value) {
        self.layouts.borrow_mut().insert(name.to_string(), Arc::new(v));
        if name == crate::playtest_hud::HUD_PANEL {
            *self.lower_hud.borrow_mut() = None;
        }
    }
}

/// Resolves a localization key through the process-wide `localization.resolve` hook.
///
/// Fast-paths immediately when no global hooks are registered (`d2_mod::has_global_hooks()`).
#[inline]
pub fn resolve_localized(key: &str, locale: &str, default_text: Option<&str>) -> Option<String> {
    if !d2_mod::has_global_hooks() {
        return default_text.map(str::to_owned);
    }
    resolve_localized_with(d2_mod::global_hooks(), key, locale, default_text)
}

/// Resolves a localization key through an explicit [`HookRegistry`]'s `localization.resolve` hooks.
pub fn resolve_localized_with(
    hooks: &HookRegistry,
    key: &str,
    locale: &str,
    default_text: Option<&str>,
) -> Option<String> {
    if !hooks.has_hooks(LocalizationResolve::ID) {
        return default_text.map(str::to_owned);
    }
    let mut payload = LocalizationResolvePayload {
        key: key.to_owned(),
        locale: locale.to_owned(),
        text: default_text.map(str::to_owned),
    };
    hooks.dispatch::<LocalizationResolve>(&mut payload);
    payload.text
}

#[cfg(test)]
mod item_read_ahead_tests;
#[cfg(test)]
mod overlay_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_imports_only_selected_fields_in_the_correct_branch() {
        let source = jsonc::parse(r#"{
            "children": [
                {"type":"Box", "name":"Left", "children":[
                    {"type":"Label", "name":"Title", "fields":{"text":"@Left"}}
                ]},
                {"type":"Box", "name":"Right", "children":[
                    {"type":"Label", "name":"Title", "fields":{
                        "text":"@Right", "style":"$Heading", "style":{"weight":2}, "unused":1
                    }}
                ]}
            ]
        }"#).unwrap();
        let mut overlay = jsonc::parse(r#"{
            "name":"Test", "children":[
                {"type":"Box", "name":"Right", "children":[
                    {"type":"Caption", "name":"Heading", "sourceName":"Title", "sourceType":"Label",
                     "importFields":["style","text"], "fields":{"optionId":"test"}}
                ]},
                {"type":"Box", "name":"Local"}
            ]
        }"#).unwrap();
        import_widget_fields(&mut overlay, Some(&source), &Value::Null).unwrap();
        let heading = &overlay["children"][0]["children"][0];
        assert_eq!(*heading, serde_json::json!({
            "type":"Caption", "name":"Heading",
            "fields":{"optionId":"test", "text":"@Right", "style":{"$base":"$Heading", "weight":2}}
        }));
        assert_eq!(overlay["children"][1]["name"], "Local");
    }

    #[test]
    fn overlay_rejects_missing_or_ambiguous_calibration_inputs() {
        let overlay = serde_json::json!({"name":"Test", "children":[
            {"type":"Control", "name":"Dial", "calibrationFields":["rect"], "fields":{}}
        ]});
        let dial = serde_json::json!({"type":"Control", "name":"Dial", "fields":{"rect":"$Area"}});
        let page = serde_json::json!({"children":[dial]});
        let duplicate = serde_json::json!({"children":[dial, dial]});
        let missing = serde_json::json!({"children":[{"type":"Control", "name":"Dial", "fields":{}}]});
        for invalid in [&Value::Null, &duplicate, &missing] {
            assert!(import_widget_fields(&mut overlay.clone(), Some(&page), invalid).is_err());
        }
        let mut valid = overlay;
        import_widget_fields(&mut valid, None, &page).unwrap();
        assert_eq!(valid["children"][0]["fields"]["rect"], "$Area");
    }

    #[test]
    fn installed_options_overlays_resolve_and_share_the_cached_layout() {
        use crate::options::{self, Page};
        d2r_assets::gamefiles::require();
        let reader = GameReader::new().expect("installed game files");
        let assets = Assets::load(Box::new(reader)).expect("installed UI assets");
        for &(name, _) in OWN_LAYOUTS {
            let layout = assets.layout(name);
            assert!(layout.is_object(), "{name}: {:?}", assets.missing.borrow());
            assert!(Arc::ptr_eq(&layout, &assets.layout(name)));
        }
        let pages = [Page::Sound, Page::Video, Page::Gameplay, Page::KeyBindings, Page::Viewer, Page::About];
        assert_eq!(options::tab_count(&assets), pages.len());
        for (index, page) in pages.into_iter().enumerate() {
            assert_eq!(options::page(&assets, index), page);
        }
        let source = assets.layout(options::GAME_GAMEPLAY);
        let resolved = assets.layout(options::GAMEPLAY);
        let donor = jsonc::find(&source, "ChatFontSize").expect("installed chat carousel");
        let control = jsonc::find(&resolved, "ChatFontSize").expect("resolved chat carousel");
        assert!(!donor["fields"]["tooltipString"].is_null());
        assert_eq!(control["fields"]["tooltipString"], donor["fields"]["tooltipString"]);
        assert_eq!(control["fields"]["optionId"], options::store::gameplay::ids::CHAT_FONT_SIZE);
    }

    #[test]
    fn large_font_replaces_the_named_values_and_restores_hd() {
        let hd: Value = serde_json::json!({"MediumFontSize": 26, "SmallFontSize": 22, "FontColorWhite": [1, 1, 1, 1]});
        let mut a = Assets::synthetic(Profile::from_value(hd), Vec::new(), HashMap::new());
        a.apply_lv(serde_json::json!({"basedOn": "HD", "MediumFontSize": 32, "TooltipFontSize": 40}));
        assert!(a.large_font());
        assert_eq!((a.var("MediumFontSize"), a.var("SmallFontSize"), a.var("TooltipFontSize")), (32.into(), 22.into(), 40.into()));
        assert!(a.profile.vars.get("basedOn").is_none());
        a.set_large_font(false);
        assert!(!a.large_font());
        assert_eq!((a.var("MediumFontSize"), a.var("TooltipFontSize")), (26.into(), Value::String("$TooltipFontSize".into())));
        // a missing LV file keeps the HD profile and notes it once
        a.set_large_font(true);
        assert!(!a.large_font());
        assert_eq!(a.missing.borrow().len(), 1);
    }

    #[test]
    fn sprite_names() {
        assert_eq!(sprite_path("PauseMenu\\PauseButton"), "data/hd/global/ui/pausemenu/pausebutton.sprite");
        assert_eq!(sprite_path("\\PANEL\\Options\\FrontEndOptionsBG"), "data/hd/global/ui/panel/options/frontendoptionsbg.sprite");
        assert_eq!(sprite_path("FrontEnd/HD/Final/FrontEnd_ButtonSmall"), "data/hd/global/ui/frontend/hd/final/frontend_buttonsmall.sprite");
    }
    #[test]
    fn frame_rects() {
        let s = Sheet::solid("x", 10, 4, 3, [1, 2, 3, 4]);
        assert_eq!(s.frame_rect(1), [10, 0, 10, 4]);
        assert_eq!(s.frame_rect(9), [20, 0, 10, 4]);
    }
    /// Every layout face resolves to itself; none is Exocet; an unknown name falls back to Exocet.
    #[test]
    fn layout_faces_resolve_by_name() {
        assert_eq!(Face::of(Some("BlizzardGlobal")), Face::BlizzardGlobal);
        assert_eq!(Face::of(Some("blizzardglobal")), Face::BlizzardGlobal);
        assert_eq!(Face::of(Some("Formal")), Face::Formal);
        assert_eq!(Face::of(Some("Exocet")), Face::Exocet);
        assert_eq!(Face::of(None), Face::Exocet);
        assert_eq!(Face::of(Some("NoSuchFace")), Face::Exocet);
        assert_eq!(Face::of(Some("NoSuchFace")), Face::Exocet, "logged once, still Exocet");
        for f in Face::ALL {
            assert_eq!(Face::of(Some(f.name())), f);
            assert!(font_file(f.name()).is_some(), "{f:?} has an installed file");
        }
    }

    /// AUTHORED fixture in the shape of the installed `LanguageFontRemapper` rows.
    #[test]
    fn font_remapping_per_language() {
        let r = serde_json::json!({ "fontRemapping": [
            { "inLanguage": "Russian", "useFont": "Philosopher", "asFont": "Formal" },
            { "inLanguage": "Japanese", "useFont": "SNReilWA", "asFont": "Exocet" },
            { "inLanguage": "Japanese", "useFont": "BlizzardGlobalJapanese", "asFont": "BlizzardGlobal" },
        ]});
        let names = |lang| font_names(Some(&r), lang);
        assert_eq!(names("English"), ["Exocet", "Formal", "BlizzardGlobal"]);
        assert_eq!(names("Russian"), ["Exocet", "Philosopher", "BlizzardGlobal"]);
        assert_eq!(names("Japanese"), ["SNReilWA", "Formal", "BlizzardGlobalJapanese"]);
        assert_eq!(font_names(None, "Russian"), ["Exocet", "Formal", "BlizzardGlobal"]);
        let global = serde_json::json!({ "type": "GlobalData", "children": [
            { "type": "SpriteColoringHelper" }, { "type": "LanguageFontRemapper", "fields": r.clone() } ] });
        assert_eq!(remapper_of(&global), Some(&r));
    }

    /// Fonts given for fewer faces: the others draw with the first font (synthetic test assets keep working).
    #[test]
    fn missing_face_fonts_fall_back_to_the_first() {
        let mut missing = Vec::new();
        let names = Face::ALL.map(|f| f.name().to_string());
        assert!(parse_faces(vec![Err("absent".into())], &names, &mut missing).is_none());
        assert!(parse_faces(vec![Ok(vec![0; 4])], &names, &mut missing).is_none(), "an unreadable Exocet font fails");
    }

    /// Installed check. English draws each face with its own installed font, the
    /// BlizzardGlobal face is not the Exocet font, and every installed `fontLoadingInfo` font has its file.
    #[test]
    fn installed_faces_load_their_own_fonts() {
        let reader = GameReader::new().expect("the installed game files");
        let global = reader.read(GLOBAL_DATA).and_then(|b| jsonc::parse(&String::from_utf8_lossy(&b))).unwrap();
        let remapper = remapper_of(&global).expect("LanguageFontRemapper");
        for row in remapper["fontLoadingInfo"].as_array().unwrap() {
            let name = row["loadFont"].as_str().unwrap();
            let file = font_file(name).unwrap_or_else(|| panic!("no file for {name}"));
            assert!(reader.read(file).is_ok_and(|b| FontArc::try_from_vec(b).is_ok()), "{name}: {file}");
        }
        assert_eq!(font_names(Some(remapper), "Russian")[1], "Philosopher");
        let a = Assets::load(Box::new(reader)).unwrap();
        assert_eq!(Face::ALL.map(|f| a.font_name(f).to_string()), ["Exocet", "Formal", "BlizzardGlobal"]);
        assert!(a.missing.borrow().iter().all(|m| !m.starts_with("font ")), "{:?}", a.missing.borrow());
        let fonts = crate::text::Fonts::new(&a).unwrap();
        let line = "Player has expressed hostility towards you.";
        let [e, f, b] = Face::ALL.map(|face| fonts.measure(face, 34.67, 1., line));
        assert!(b > 0. && (b - e).abs() > 10. && (b - f).abs() > 1., "widths exocet {e} formal {f} blizzardglobal {b}");
    }

    /// SOURCE soundoptionspanelhd.json indents sub-rows with spaces before the key.
    #[test]
    fn indented_keys_resolve() {
        let strings = HashMap::from([("AdvancedUI".to_string(), "User Interface".to_string())]);
        let a = Assets::synthetic(Profile::default(), Vec::new(), strings);
        assert_eq!(a.text("        @AdvancedUI"), "        User Interface");
        assert_eq!(a.text("@AdvancedUI"), "User Interface");
        assert_eq!(a.text("  plain"), "  plain");
        assert_eq!(a.text("@Missing"), "Missing");
    }

    #[test]
    fn localization_resolve_hook_overrides_and_restores_ui_strings() {
        use d2_mod::{HookFlow, ModManager, ModManifest, Phase};

        let strings = HashMap::from([
            ("AdvancedUI".to_string(), "User Interface".to_string()),
            ("hax".to_string(), "Hand Axe".to_string()),
        ]);
        let assets = Assets::synthetic(Profile::default(), Vec::new(), strings);
        let hooks = Arc::new(HookRegistry::new());

        // Zero-hook fast path preserves default behavior.
        assert_eq!(assets.text_with_hooks(&hooks, "  @AdvancedUI"), "  User Interface");
        assert_eq!(assets.text_with_hooks(&hooks, "@Missing"), "Missing");

        // Declarative mod.toml localization override + Rust After hook compose cleanly.
        let mut manager = ModManager::new(Arc::clone(&hooks));
        let manifest = ModManifest::parse_toml(
            r#"
id = "loc-override"
name = "Localization Override"
load_order = 10

[[localization_overrides]]
key = "AdvancedUI"
locale = "enUS"
text = "Modded UI"

[[localization_overrides]]
key = "Missing"
text = "Injected Label"
"#,
        )
        .expect("parse manifest");
        manager.register_manifest(manifest, None).unwrap();
        manager.enable_all().unwrap();

        let after_handle = hooks.register::<LocalizationResolve, _>(
            "loc-suffix",
            Phase::After,
            0,
            |payload| {
                if payload.key == "AdvancedUI" {
                    if let Some(t) = payload.text.as_mut() {
                        t.push_str(" [Ext]");
                    }
                }
                HookFlow::Continue
            },
        );

        assert_eq!(
            assets.text_with_hooks(&hooks, "  @AdvancedUI"),
            "  Modded UI [Ext]"
        );
        assert_eq!(assets.text_with_hooks(&hooks, "@Missing"), "Injected Label");
        assert_eq!(assets.text_with_hooks(&hooks, "@hax"), "Hand Axe");

        // Teardown cleanly restores default strings.
        assert_eq!(manager.disable_mod("loc-override").unwrap(), 1);
        assert!(hooks.deregister(after_handle));
        assert!(!hooks.has_any_hooks());
        assert_eq!(assets.text_with_hooks(&hooks, "  @AdvancedUI"), "  User Interface");
        assert_eq!(assets.text_with_hooks(&hooks, "@Missing"), "Missing");
    }
}

#[cfg(test)]
mod ready_lookup_tests {
    use super::*;
    use std::sync::mpsc;

    fn assets() -> Assets {
        Assets::synthetic(Profile::default(), Vec::new(), HashMap::new())
    }

    /// A 2 x 2 RGBA8 `SpA1` strip of one frame.
    fn sprite() -> Vec<u8> {
        let mut b = d2r_assets::sprite::MAGIC.to_le_bytes().to_vec();
        b.extend_from_slice(&31u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        for v in [2u32, 2, 0, 1, 0, 0, 16, 4] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[255; 16]);
        b
    }

    #[test]
    fn a_sheet_being_read_is_reported_without_waiting_for_it_and_is_read_once() {
        let assets = assets();
        let (release, held) = mpsc::channel::<()>();
        let (reads_tx, reads) = mpsc::channel::<String>();
        assert!(matches!(assets.sheet_ready("Loading/one"), SheetState::Unread));
        let helper = assets.prefetch_with(&["Loading/one"], move |key| {
            reads_tx.send(key.to_string()).unwrap();
            held.recv().unwrap();
            Ok(sprite())
        }).expect("helper thread");
        reads.recv().unwrap();
        assert!(matches!(assets.sheet_ready("Loading/one"), SheetState::Reading), "the read is still held");
        let again = assets.prefetch_with(&["Loading/one"], |key| panic!("{key} read twice")).expect("helper thread");
        again.join().unwrap();
        release.send(()).unwrap();
        helper.join().unwrap();
        assert!(matches!(assets.sheet_ready("Loading/one"), SheetState::Ready(s) if s.frames == 1));
        assert!(assets.sheet("Loading/one").is_some(), "the draw takes the same sheet");
        assert!(assets.missing.borrow().is_empty());
    }

    #[test]
    fn an_unreadable_sheet_is_absent_and_forgetting_drops_an_undrawn_one() {
        let assets = assets();
        assets.prefetch_with(&["Loading/gone"], |_| Err("no such file".into())).unwrap().join().unwrap();
        assert!(matches!(assets.sheet_ready("Loading/gone"), SheetState::Absent));
        assets.prefetch_with(&["Loading/gone"], |key| panic!("{key} read again")).unwrap().join().unwrap();
        assets.prefetch_with(&["Loading/unused"], |_| Ok(sprite())).unwrap().join().unwrap();
        assets.forget_sheet("Loading/unused");
        assert!(matches!(assets.sheet_ready("Loading/unused"), SheetState::Unread));
    }
}
