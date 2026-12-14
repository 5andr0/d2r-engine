//! equip item colours: the (class, color) selector of a worn item and its colour transform block.
//!
//! PORT of the classic `ITEMS_GetColor(player, item, &color, 0)` (public legacy code reconstruction, D2MOO
//! `D2Common/src/Items/Items.cpp`, pinned copy `artifacts/sorc-run-melee173/d2moo-Items.cpp` lines 3843-4166; caller
//! `INVENTORY_GetItemSaveGfxInfo`). `class` is the base item's armor / weapons / misc.txt `Transform`, `color` a
//! colors.txt row (0 whit .. 20 bwht). The first matching step wins:
//!
//! 0. unit colour states (D2MOO `Items.cpp` 3876-3893, the "step 1" of the round 5 order): the colour-state list is
//!    the states.txt rows with an `itemtype` (`DataTbls.cpp` 405-409), in row order. The first state the holder unit
//!    has whose `itemtrans` is a colors.txt row (< 21) and whose `itemtype` the item is (`ITEMS_CheckItemTypeId`: the
//!    base's `type`, then `type2`, each with its itemtypes `Equiv1` / `Equiv2` ancestors) gives (`Transform`,
//!    `itemtrans`). Installed: enchant, lightningenchant, coldenchant (weap, cred); venomclaws (mele, cgrn); hexbane,
//!    hexsiphon, hexpurge (mele, no `itemtrans`: states.bin byte 255, skipped; HYPOTHESIS: the 1.14d compare is
//!    unsigned, D2MOO declares the field `char`). The unit states come from the client's confirmed state messages
//!    ([`ColourItem::unit_states`]).
//! 1. magic / rare: the first affix with a `transformcolor`, the three suffix slots before the three prefix slots;
//!    none: step 5.
//! 2. unique: uniqueitems.txt `chrtransform` (none: no colour, step 5 is not reached).
//! 3. set: setitems.txt `chrtransform` (same rule).
//! 4. any other quality: a socketed item whose first socket child is a gem takes gems.txt `transform`; then step 5.
//!    The child must be of item type `gem`
//!    (`ITEMS_CheckItemTypeId(child, ITEMTYPE_GEM)`, D2MOO `Items.cpp` `ITEMS_GetColor` socket branch) and the base
//!    must allow gem sockets (`ITEMS_GetAllowedGemSocketsFromItemId`: items.txt `gemsockets` > 0). Runes (type `rune`)
//!    and jewels give no colour; the installed gems.txt gives the runes `transform` 18 (`dpur`), which painted every
//!    rune-socketed item dark purple. The itemtypes `MaxSock1/25/40` clamp by item level is not applied (the client
//!    does not read the item level here; a base type with gem sockets has MaxSock1 > 0 in the installed tables:
//!    HYPOTHESIS). Off switch: `D2R_CLIENT_GEM_TYPE=0` (any gems.txt row colours, the former rule).
//! 5. the automagic affix's `transformcolor`.
//!
//! Valid when `Transform` is 1..8 and `color` < 21 (else no colour). The classic saved byte
//! `(color & 31) + 32 * class + 1` overflows for class 8; the pair is used as is (HYPOTHESIS: the HD table is 9 x 21
//! and the proved selector of Tal Rasha's armor is (8, 18); the native producer of the HD selector is UNRESOLVED).
//!
//! The block: `data/hd/global/palette/itemtransforms.json` `classes[class].transforms[color]`, one 96-byte block of
//! six vec4 (colorAdjustment, hueAdjustment0, hueAdjustment1, satAdjustment0, satAdjustment1, colorTint;
//! `map_cold::transform_block`'s packing). The material composer writes it three times into PS CB2
//! 0x000..0x11F with the mask floor 0 at +0x148 for items (SOURCE: the executed original, `item-color-proof`).
//!
//! Ethereal: `ITEMS_GetColor` ignores it (the colour rule above applies); its HD look is UNRESOLVED. Dye: the
//! installed tables have no dye column (itemstatcost `customization_index` is the only candidate; UNRESOLVED).

use std::collections::BTreeMap;

use serde_json::Value;

pub const ITEM_TRANSFORMS_JSON: &str = "data/hd/global/palette/itemtransforms.json";

/// Only a gem socket child colours its item (module notes, step 4). `D2R_CLIENT_GEM_TYPE=0` off.
pub fn gem_type_on() -> bool {
    std::env::var("D2R_CLIENT_GEM_TYPE").map_or(true, |v| v.trim() != "0")
}
/// colors.txt rows (the `color` index).
pub const COLORS: usize = 21;
/// itemtransforms classes (`Transform` 0..8; 0 = none).
pub const CLASSES: usize = 9;

/// Item quality (the wire's quality numbers, D2 `D2C_ItemQualities`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Low = 1,
    Normal = 2,
    Superior = 3,
    Magic = 4,
    Set = 5,
    Rare = 6,
    Unique = 7,
    Crafted = 8,
    Tempered = 9,
}

impl Quality {
    pub fn from_wire(q: u8) -> Option<Self> {
        Some(match q {
            1 => Self::Low,
            2 => Self::Normal,
            3 => Self::Superior,
            4 => Self::Magic,
            5 => Self::Set,
            6 => Self::Rare,
            7 => Self::Unique,
            8 => Self::Crafted,
            9 => Self::Tempered,
            _ => return None,
        })
    }
}

/// One worn item's colour inputs (what the server's item message carries).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColourItem {
    pub code: String,
    pub quality: Option<Quality>,
    /// uniqueitems / setitems row (`*ID`) of a unique or set item.
    pub quality_row: Option<u32>,
    /// Magic / rare prefix and suffix rows (1-based wire ids, 0 = none): up to three each.
    pub prefixes: Vec<u32>,
    pub suffixes: Vec<u32>,
    /// The automagic affix row (1-based wire id).
    pub auto_affix: Option<u32>,
    /// The first socket child's item code (a gem colours a normal / superior / low / crafted item).
    pub first_socket: Option<String>,
    /// the holder unit's active states (states.txt rows, from the confirmed state messages); empty: none
    /// known.
    pub unit_states: Vec<u32>,
    /// the item is ethereal (item flag 0x0040_0000); a worn ethereal weapon or shield draws see-through
    /// (`ethereal`).
    pub ethereal: bool,
}

/// The installed colour columns.
#[derive(Clone, Debug, Default)]
pub struct ColourTables {
    /// item code -> `Transform` (armor, weapons, misc).
    pub transform: BTreeMap<String, u32>,
    /// colors.txt code -> row.
    pub colors: BTreeMap<String, u32>,
    /// uniqueitems / setitems `*ID` -> chrtransform code ("" = none).
    pub unique: BTreeMap<u32, String>,
    pub set: BTreeMap<u32, String>,
    /// 1-based row -> transformcolor code ("" = none).
    pub prefix: Vec<String>,
    pub suffix: Vec<String>,
    pub automagic: Vec<String>,
    /// gem code -> transform code.
    pub gems: BTreeMap<String, String>,
    /// Item code -> items.txt `gemsockets` (armor, weapons, misc; absent column: not listed).
    pub gem_sockets: BTreeMap<String, u32>,
    /// item code -> (`type`, `type2`) (armor, weapons, misc).
    pub item_types: BTreeMap<String, (String, String)>,
    /// itemtypes `Code` -> its `Equiv1` / `Equiv2` codes.
    pub type_parents: BTreeMap<String, Vec<String>>,
    /// The colour states in states.txt row order: (state row, `itemtype`, `itemtrans` colors row; None: empty).
    pub colour_states: Vec<(u32, String, Option<u32>)>,
}

fn rows_of(rows: &[BTreeMap<String, String>], col: &str) -> Vec<String> {
    rows.iter().map(|r| r.get(col).cloned().unwrap_or_default()).collect()
}

impl ColourTables {
    /// From the excel rows (`map_avatar::excel_rows` maps: header -> value).
    #[allow(clippy::too_many_arguments)]
    pub fn from_rows(
        bases: &[&[BTreeMap<String, String>]],
        colors: &[BTreeMap<String, String>],
        unique: &[BTreeMap<String, String>],
        set: &[BTreeMap<String, String>],
        prefix: &[BTreeMap<String, String>],
        suffix: &[BTreeMap<String, String>],
        automagic: &[BTreeMap<String, String>],
        gems: &[BTreeMap<String, String>],
    ) -> Self {
        let mut t = Self::default();
        for rows in bases {
            for r in rows.iter() {
                if let (Some(code), Some(x)) = (r.get("code").filter(|c| !c.is_empty()), r.get("Transform").and_then(|v| v.trim().parse().ok())) {
                    t.transform.insert(code.clone(), x);
                }
                if let Some(code) = r.get("code").filter(|c| !c.is_empty()) {
                    let ty = |k: &str| r.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
                    t.item_types.insert(code.clone(), (ty("type"), ty("type2")));
                    if let Some(n) = r.get("gemsockets").and_then(|v| v.trim().parse().ok()) {
                        t.gem_sockets.insert(code.clone(), n);
                    }
                }
            }
        }
        for (i, r) in colors.iter().enumerate() {
            if let Some(c) = r.get("Code").filter(|c| !c.is_empty()) {
                t.colors.insert(c.clone(), i as u32);
            }
        }
        let by_id = |rows: &[BTreeMap<String, String>]| -> BTreeMap<u32, String> {
            rows.iter().filter_map(|r| Some((r.get("*ID")?.trim().parse().ok()?, r.get("chrtransform").cloned().unwrap_or_default()))).collect()
        };
        t.unique = by_id(unique);
        t.set = by_id(set);
        t.prefix = rows_of(prefix, "transformcolor");
        t.suffix = rows_of(suffix, "transformcolor");
        t.automagic = rows_of(automagic, "transformcolor");
        t.gems = gems.iter().filter_map(|r| Some((r.get("code")?.clone(), r.get("transform").cloned().unwrap_or_default()))).collect();
        t
    }

    /// the colour-state list (states.txt rows with an `itemtype`, row order; `*ID` or the data row) and the
    /// itemtypes `Equiv1` / `Equiv2` links.
    pub fn with_colour_states(mut self, states: &[BTreeMap<String, String>], item_types: &[BTreeMap<String, String>]) -> Self {
        for r in item_types {
            if let Some(code) = r.get("Code").map(|c| c.trim()).filter(|c| !c.is_empty()) {
                let parents = ["Equiv1", "Equiv2"].iter().filter_map(|k| r.get(*k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())).collect();
                self.type_parents.insert(code.to_string(), parents);
            }
        }
        for (i, r) in states.iter().enumerate() {
            let Some(want) = r.get("itemtype").map(|c| c.trim()).filter(|c| !c.is_empty()) else { continue };
            let row = r.get("*ID").and_then(|v| v.trim().parse().ok()).unwrap_or(i as u32);
            let trans = r.get("itemtrans").map(|c| c.trim()).filter(|c| !c.is_empty()).and_then(|c| self.color(c));
            self.colour_states.push((row, want.to_string(), trans));
        }
        self
    }

    /// `ITEMS_CheckItemTypeId(item, want)`: the base's `type` or (when set) `type2`, or one of their itemtypes
    /// `Equiv1` / `Equiv2` ancestors, is `want` (D2MOO `Items.cpp` 3477-3498, the equivalence LUT = the ancestors).
    pub fn is_type(&self, code: &str, want: &str) -> bool {
        let Some((t1, t2)) = self.item_types.get(code) else { return false };
        [t1, t2].into_iter().filter(|t| !t.is_empty()).any(|t| {
            let mut open = vec![t.as_str()];
            let mut seen = std::collections::BTreeSet::new();
            while let Some(x) = open.pop() {
                if x == want {
                    return true;
                }
                if seen.insert(x) {
                    open.extend(self.type_parents.get(x).into_iter().flatten().map(String::as_str));
                }
            }
            false
        })
    }

    /// A colors.txt code, or a colors.txt row number: gems.txt `transform` holds the row (SOURCE: the installed table,
    /// perfect ruby 9 = `cred`, perfect sapphire 6 = `cblu`; D2MOO reads the gem's `nTransform` byte as the colour).
    fn color(&self, code: &str) -> Option<u32> {
        let c = code.trim();
        c.parse::<u32>().ok().or_else(|| self.colors.get(c).copied())
    }

    fn affix(rows: &[String], id: u32) -> Option<&str> {
        // HYPOTHESIS: the wire id is the 1-based data row of the affix table (0 = none).
        id.checked_sub(1).and_then(|i| rows.get(i as usize)).map(String::as_str).filter(|c| !c.trim().is_empty())
    }

    /// Whether the first socket child `child` may colour `base` (module notes, step 4).
    fn socket_colours(&self, base: &str, child: &str) -> bool {
        if !gem_type_on() {
            return true;
        }
        self.is_type(child, "gem") && self.gem_sockets.get(base).is_none_or(|n| *n > 0)
    }

    /// The (class, color) selector of `item` (None: no colour), with the step that chose it.
    pub fn selector(&self, item: &ColourItem) -> Option<(u32, u32, &'static str)> {
        let class = *self.transform.get(&item.code)?;
        if !(1..CLASSES as u32).contains(&class) {
            return None;
        }
        let valid = |c: Option<u32>, step: &'static str| c.filter(|c| (*c as usize) < COLORS).map(|c| (class, c, step));
        // Step 0: the holder's colour states, before the quality steps.
        for (state, want, trans) in &self.colour_states {
            if item.unit_states.contains(state) && trans.is_some_and(|c| (c as usize) < COLORS) && self.is_type(&item.code, want) {
                return valid(*trans, "state itemtrans");
            }
        }
        let automagic = || valid(item.auto_affix.and_then(|a| Self::affix(&self.automagic, a)).and_then(|c| self.color(c)), "automagic affix");
        match item.quality {
            Some(Quality::Magic | Quality::Rare) => {
                for (rows, ids) in [(&self.suffix, &item.suffixes), (&self.prefix, &item.prefixes)] {
                    for id in ids.iter().take(3) {
                        if let Some(c) = Self::affix(rows, *id).and_then(|c| self.color(c)) {
                            return valid(Some(c), "affix transformcolor");
                        }
                    }
                }
                automagic()
            }
            Some(Quality::Unique) => valid(item.quality_row.and_then(|r| self.unique.get(&r)).and_then(|c| self.color(c)), "uniqueitems chrtransform"),
            Some(Quality::Set) => valid(item.quality_row.and_then(|r| self.set.get(&r)).and_then(|c| self.color(c)), "setitems chrtransform"),
            _ => {
                let gem = item.first_socket.as_ref().filter(|g| self.socket_colours(&item.code, g)).and_then(|g| self.gems.get(g)).and_then(|c| self.color(c));
                valid(gem, "gems transform").or_else(automagic)
            }
        }
    }
}

/// The 96-byte colour block of (class, color) in itemtransforms.json, with its name.
pub fn item_block(item_transforms: &[u8], class: u32, color: u32) -> Result<(Vec<u8>, String), String> {
    let v: Value = serde_json::from_slice(item_transforms).map_err(|e| format!("{ITEM_TRANSFORMS_JSON}: {e}"))?;
    let t = &v["classes"][class as usize]["transforms"][color as usize];
    if t.is_null() {
        return Err(format!("{ITEM_TRANSFORMS_JSON}: no transform ({class}, {color})"));
    }
    let mut out = Vec::with_capacity(96);
    for field in ["colorAdjustment", "hueAdjustment0", "hueAdjustment1", "satAdjustment0", "satAdjustment1", "colorTint"] {
        let f = &t[field];
        for axis in ["x", "y", "z", "w"] {
            let x = f[axis].as_f64().or_else(|| f.as_array().and_then(|a| a.get(["x", "y", "z", "w"].iter().position(|a| *a == axis)?)?.as_f64()));
            out.extend((x.ok_or_else(|| format!("({class}, {color}) {field}.{axis}"))? as f32).to_le_bytes());
        }
    }
    let name = t["name"].as_str().or_else(|| t["_name"].as_str()).unwrap_or_default().to_string();
    Ok((out, name))
}

/// The item draw's PS CB2 colour rows: the block three times (0x000..0x11F) and the mask floor 0 at +0x148
/// (items; the cold state writes 1.0). 0x150 bytes, the rest zero.
pub fn item_cb2(block: &[u8]) -> Result<Vec<u8>, String> {
    if block.len() != 96 {
        return Err(format!("colour block of {} bytes", block.len()));
    }
    let mut out = vec![0u8; 0x150];
    for i in 0..3 {
        out[i * 96..(i + 1) * 96].copy_from_slice(block);
    }
    out[0x148..0x14C].copy_from_slice(&0f32.to_le_bytes());
    Ok(out)
}

impl ColourTables {
    /// The installed colour columns (armor / weapons / misc, colors, uniqueitems, setitems, magicprefix,
    /// magicsuffix, automagic, gems; round 5: states, itemtypes).
    pub fn load(source: &mut dyn d2r_assets::source::AssetSource) -> Result<Self, String> {
        let mut read = |name: &str| crate::map_avatar::excel_rows(source, &format!("data/global/excel/{name}.txt")).map_err(|e| format!("{name}.txt: {e}"));
        let (armor, weapons, misc) = (read("armor")?, read("weapons")?, read("misc")?);
        let (colors, unique, set) = (read("colors")?, read("uniqueitems")?, read("setitems")?);
        let (prefix, suffix, automagic, gems) = (read("magicprefix")?, read("magicsuffix")?, read("automagic")?, read("gems")?);
        let (states, item_types) = (read("states")?, read("itemtypes")?);
        Ok(Self::from_rows(&[&armor, &weapons, &misc], &colors, &unique, &set, &prefix, &suffix, &automagic, &gems).with_colour_states(&states, &item_types))
    }
}
