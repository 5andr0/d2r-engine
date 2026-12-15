//! The Bestiary's entries (one per monstats row and one per superuniques row) and the per-monster
//! info page data. Everything is read from [`Tables`]; nothing is typed in.
use crate::stats::{Stats, SFX};
use crate::support::{Probe, Support, SupportLevel};
use crate::tables::Tables;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKind {
    Monster,
    SuperUnique,
}

/// One list entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: EntryKind,
    /// monstats `Id` (Monster) or superuniques `Superunique` (SuperUnique).
    pub id: String,
    /// monstats row (the super unique's `Class` row).
    pub row: usize,
    pub su_row: Option<usize>,
    /// In-game name (enUS); `None` when the string table has no entry (`dummy`, `unused` rows).
    pub name: Option<String>,
    pub enabled: bool,
    /// Acts (1..5) of the spawn levels and act presets.
    pub acts: BTreeSet<u8>,
    pub boss: bool,
    pub prime_evil: bool,
    pub npc: bool,
    /// Catalogue NPC whose installed type is human and whose killable flag is clear.
    pub human_invulnerable_npc: bool,
    pub killable: bool,
    /// Has at least one spawn list, preset or super unique placement.
    pub spawns: bool,
}

impl Entry {
    /// Display label: the in-game name, else `[id]`.
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| format!("[{}]", self.id))
    }
}

/// One spawn location.
#[derive(Clone, Debug, PartialEq)]
pub struct Spawn {
    pub level_id: i32,
    pub level_row: usize,
    pub name: String,
    /// 1..5.
    pub act: u8,
    /// The lists that name the monster: "mon" (Normal), "nmon" (Nightmare / Hell), "umon" (Normal uniques).
    pub lists: Vec<&'static str>,
    /// levels.txt `MonLvl`, `MonLvlEx(N)`, `MonLvlEx(H)` (the area level per difficulty, expansion game).
    pub area_level: [i32; 3],
    pub terror_zone: Option<String>,
}

/// One monstats skill slot.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillSlot {
    pub slot: u8,
    /// skills.txt `skill`.
    pub skill: String,
    /// In-game name when skilldesc names one (monster skills mostly have none).
    pub name: Option<String>,
    /// monstats `Sk<n>mode` (mode token or monseq sequence).
    pub mode: String,
    pub level: i32,
    pub srvdofunc: Option<i32>,
    /// skills.txt `EType`.
    pub etype: String,
    /// skills.txt `srvmissile` .. `srvmissilec` (non-empty ones).
    pub missiles: Vec<String>,
    /// missiles.txt `EType` of each missile (same order; "" when the row sets none).
    pub missile_etypes: Vec<String>,
    /// States the skill names: `aurastate`, `auratargetstate`, `passivestate`.
    pub states: Vec<String>,
    /// skills.txt `summon` (a summoned monster id).
    pub summon: String,
    pub found: bool,
}

/// One animation mode the monster has (monstats2 `m<token>` set).
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    /// Mode token (DT, NU, WL, GH, A1, A2, BL, SC, S1..S4, DD, KB, SQ, RN).
    pub token: &'static str,
    /// monmode.txt `name` (death, neutral, walk, ...): the HD clip key.
    pub clip: String,
    /// monstats2 `d<token>` directions (classic) and `<token>mv` (moves while playing).
    pub directions: i32,
    pub moves: bool,
}

/// One component slot (monstats2 `<slot>v` choices).
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub slot: &'static str,
    /// (item / part code, display name when the code is an item).
    pub choices: Vec<(String, Option<String>)>,
}

/// One monsounds sound.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundRef {
    /// monsounds column (Attack1, Weapon1, HitSound, ...).
    pub column: &'static str,
    pub sound: String,
    /// sounds.txt `FileName` (None: no sounds.txt row of that name).
    pub file: Option<String>,
}

/// Monster mode tokens in monmode.txt order, with the monstats2 flag column.
pub const MODE_TOKENS: [&str; 16] = ["DT", "NU", "WL", "GH", "A1", "A2", "BL", "SC", "S1", "S2", "S3", "S4", "DD", "KB", "SQ", "RN"];
/// monsounds columns that name a sound.
pub const SOUND_COLUMNS: [&str; 16] = ["Attack1", "Weapon1", "Attack2", "Weapon2", "HitSound", "DeathSound", "Skill1", "Skill2", "Skill3", "Skill4", "Footstep", "FootstepLayer", "Neutral", "Init", "Taunt", "Flee"];
/// Component slots, monstats2 `HDv` .. `S8v` (map_units::COMPONENT_SLOTS order).
pub const COMPONENT_SLOTS: [&str; 16] = ["HD", "TR", "LG", "RA", "LA", "RH", "LH", "SH", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"];

/// The full info page of one entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub entry: Entry,
    pub monstats_id: String,
    pub base_id: String,
    pub hd_dir: Option<String>,
    /// montype chain (`type`, then `equiv1..3` recursively), e.g. skeleton, lowundead, undead.
    pub montype: Vec<String>,
    /// montype `strplur` string of the type when set.
    pub montype_plural: Option<String>,
    /// The in-game type line from the flags: "Undead" (`lUndead` / `hUndead`), "Demon" (`demon`).
    pub type_flags: Vec<&'static str>,
    pub ai: String,
    pub velocity: i32,
    pub run: i32,
    /// HD units per second per velocity point (SOURCE map_monsters::HD_PER_S_PER_VELOCITY).
    pub hd_per_s: f32,
    /// monstats `Level` per difficulty.
    pub base_levels: [i32; 3],
    pub uses_area_level: [bool; 3],
    pub no_ratio: bool,
    pub cannot_desecrate: bool,
    /// monstats `Align` (0 hostile, 1 ally, 2 neutral); None = no such column.
    pub align: Option<i32>,
    pub treasure: [Vec<(String, String)>; 3],
    pub skills: Vec<SkillSlot>,
    pub modes: Vec<Mode>,
    pub components: Vec<Component>,
    pub sounds: Vec<SoundRef>,
    pub monsound_row: String,
    /// monstats `UMonSound` (unique / minion profile), "" when empty.
    pub umonsound_row: String,
    /// Where `monsound_row` comes from: "monstats MonSound" or "superuniques MonSound".
    pub monsound_profile: String,
    /// Sounds that do not belong to an animation (Neutral, Taunt, Flee, Init), by trigger (sounds.rs).
    pub special_sounds: Vec<crate::sounds::SoundGroup>,
    pub spawns: Vec<Spawn>,
    /// Act presets (monpreset.txt `Act`) that place the monster or the super unique.
    pub presets: Vec<u8>,
    pub(crate) preset_placements: Vec<crate::presets::PresetPlacement>,
    /// Super unique: monumod names of Mod1..Mod3.
    pub su_mods: Vec<String>,
    pub su_group: Option<[i32; 2]>,
    pub support: Support,
}

/// HD units per second per monstats velocity point: SOURCE `256*75/100*16/65536*2*25`
/// (map_monsters::HD_PER_S_PER_VELOCITY, wiki Act I monster animation and sound).
pub const HD_PER_S_PER_VELOCITY: f32 = 256.0 * 75.0 / 100.0 * 16.0 / 65536.0 * 2.0 * 25.0;

impl Tables {
    /// Resolve the installed NameStr, including summons named in the skill strings.
    pub fn monster_name(&self, row: usize) -> Option<String> {
        let key = self.monstats.get(row, "NameStr");
        self.mon_names.get(key).or_else(|| self.skill_names.get(key)).map(str::to_owned)
    }

    /// Spawn locations of monstats id `id` from levels.txt lists (DATA).
    pub fn spawns_of(&self, id: &str) -> Vec<Spawn> {
        let lv = &self.levels;
        let mut out = Vec::new();
        for r in 0..lv.len() {
            let mut lists = Vec::new();
            for (prefix, tag) in [("mon", "mon"), ("nmon", "nmon"), ("umon", "umon")] {
                if (1..=25).any(|i| lv.get(r, &format!("{prefix}{i}")).eq_ignore_ascii_case(id)) {
                    lists.push(tag);
                }
            }
            if lists.is_empty() {
                continue;
            }
            let level_id = lv.int(r, "Id");
            out.push(Spawn {
                level_id,
                level_row: r,
                name: self.level_name(r),
                act: (lv.int(r, "Act") + 1).clamp(1, 5) as u8,
                lists,
                area_level: [lv.int(r, "MonLvl"), lv.int(r, "MonLvlEx(N)"), lv.int(r, "MonLvlEx(H)")],
                terror_zone: self.terror.as_ref().and_then(|t| t.zone_of(level_id)).map(str::to_owned),
            });
        }
        out
    }

    /// monpreset.txt acts placing `place` (a monstats id or a super unique name).
    pub fn presets_of(&self, place: &str) -> Vec<u8> {
        let p = &self.monpreset;
        let mut acts: Vec<u8> = (0..p.len()).filter(|&r| {
            let code = p.get(r, "Place");
            code.eq_ignore_ascii_case(place)
                || crate::presets::scripted_monster_id(self, p.get(r, "Act"), code)
                    .is_some_and(|id| id.eq_ignore_ascii_case(place))
        }).map(|r| p.int(r, "Act").clamp(1, 5) as u8).collect();
        acts.dedup();
        acts
    }

    fn monster_presets_of(&self, id: &str) -> Vec<u8> {
        // A super unique can own the same preset key as its ordinary class.
        if self.superuniques.find("Superunique", id).is_some() { Vec::new() }
        else { self.presets_of(id) }
    }

    /// Every list entry: monstats rows in file order, then superuniques rows (the `Expansion` marker
    /// rows are skipped).
    pub fn entries(&self) -> Vec<Entry> {
        let ms = &self.monstats;
        let mut out = Vec::new();
        for r in 0..ms.len() {
            let id = ms.get(r, "Id").to_owned();
            if id.is_empty() || id.eq_ignore_ascii_case("Expansion") {
                continue;
            }
            let spawns = self.spawns_of(&id);
            let presets = self.monster_presets_of(&id);
            let mut acts: BTreeSet<u8> = spawns.iter().map(|s| s.act).collect();
            acts.extend(presets.iter().copied());
            let npc = ms.flag(r, "npc") || (ms.flag(r, "inTown") && self.skills.find("summon", &id).is_none());
            let killable = ms.flag(r, "killable");
            out.push(Entry {
                kind: EntryKind::Monster,
                name: self.monster_name(r),
                enabled: ms.flag(r, "enabled"),
                boss: ms.flag(r, "boss"),
                prime_evil: ms.flag(r, "primeevil"),
                npc,
                human_invulnerable_npc: npc && !killable && ms.get(r, "MonType").eq_ignore_ascii_case("human"),
                killable,
                spawns: !spawns.is_empty() || !presets.is_empty(),
                acts,
                id,
                row: r,
                su_row: None,
            });
        }
        let su = &self.superuniques;
        for s in 0..su.len() {
            let key = su.get(s, "Superunique").to_owned();
            if key.is_empty() || key.eq_ignore_ascii_case("Expansion") {
                continue;
            }
            let class = su.get(s, "Class");
            let Some(r) = ms.find("Id", class) else { continue };
            let name_key = su.get(s, "Name");
            let presets = self.presets_of(&key);
            out.push(Entry {
                kind: EntryKind::SuperUnique,
                name: self.mon_names.get(name_key).or_else(|| self.skill_names.get(name_key)).map(str::to_owned),
                enabled: ms.flag(r, "enabled"),
                boss: true,
                prime_evil: false,
                npc: false,
                human_invulnerable_npc: false,
                killable: ms.flag(r, "killable"),
                spawns: !presets.is_empty(),
                acts: presets.iter().copied().collect(),
                id: key,
                row: r,
                su_row: Some(s),
            });
        }
        out
    }

    /// The type and its transitive equivalents, each visited once.
    pub fn montype_chain(&self, ty: &str) -> Vec<String> {
        let mt = &self.montype;
        let mut out: Vec<String> = Vec::new();
        let mut queue = vec![ty.to_owned()];
        while let Some(t) = queue.pop() {
            if t.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(&t)) {
                continue;
            }
            out.push(t.clone());
            if let Some(r) = mt.find("type", &t) {
                for c in ["equiv3", "equiv2", "equiv1"] {
                    let e = mt.get(r, c);
                    if !e.is_empty() {
                        queue.push(e.to_owned());
                    }
                }
            }
        }
        out
    }

    pub fn skill_slots(&self, row: usize) -> Vec<SkillSlot> {
        let (ms, sk) = (&self.monstats, &self.skills);
        let mut out = Vec::new();
        for i in 1..=8u8 {
            let skill = ms.get(row, &format!("Skill{i}")).to_owned();
            if skill.is_empty() {
                continue;
            }
            let sr = sk.find("skill", &skill);
            let g = |c: &str| sr.map_or(String::new(), |r| sk.get(r, c).to_owned());
            let missiles: Vec<String> = ["srvmissile", "srvmissilea", "srvmissileb", "srvmissilec"].iter().map(|c| g(c)).filter(|m| !m.is_empty()).collect();
            let missile_etypes = missiles.iter().map(|m| self.missiles.find("Missile", m).map_or(String::new(), |r| self.missiles.get(r, "EType").to_owned())).collect();
            let states = ["aurastate", "auratargetstate", "passivestate"].iter().map(|c| g(c)).filter(|s| !s.is_empty()).collect();
            let desc = g("skilldesc");
            let name = (!desc.is_empty()).then(|| self.skilldesc.find("skilldesc", &desc)).flatten().and_then(|d| self.skill_names.get(self.skilldesc.get(d, "str name")).map(str::to_owned));
            out.push(SkillSlot {
                slot: i,
                name,
                mode: ms.get(row, &format!("Sk{i}mode")).to_owned(),
                level: ms.int(row, &format!("Sk{i}lvl")),
                srvdofunc: sr.and_then(|r| sk.get(r, "srvdofunc").parse().ok()),
                etype: g("EType"),
                missiles,
                missile_etypes,
                states,
                summon: g("summon"),
                found: sr.is_some(),
                skill,
            });
        }
        out
    }

    /// Modes of monstats2 row `row2` (monstats2 `m<token>` = 1).
    pub fn modes(&self, row2: Option<usize>) -> Vec<Mode> {
        let Some(r) = row2 else { return Vec::new() };
        let m2 = &self.monstats2;
        MODE_TOKENS
            .iter()
            .enumerate()
            .filter(|(_, t)| m2.flag(r, &format!("m{t}")))
            .map(|(i, t)| Mode {
                token: t,
                clip: self
                    .monmode
                    .find("code", t)
                    .or_else(|| (self.monmode.len() > i).then_some(i))
                    .map(|row| self.monmode.get(row, "name").to_owned())
                    .unwrap_or_default(),
                directions: m2.int(r, &format!("d{t}")),
                moves: m2.flag(r, &format!("{t}mv")),
            })
            .collect()
    }

    /// Component choices (monstats2 `<slot>v`, the map_units::component_choices split rule).
    pub fn components(&self, row2: Option<usize>) -> Vec<Component> {
        let Some(r) = row2 else { return Vec::new() };
        COMPONENT_SLOTS
            .iter()
            .filter_map(|s| {
                let cell = self.monstats2.get(r, &format!("{s}v"));
                let cell = cell.strip_prefix('"').and_then(|c| c.strip_suffix('"')).unwrap_or(cell);
                let mut choices = Vec::new();
                for t in cell.split(',') {
                    let t = t.trim();
                    if t.is_empty() || t.len() > 4 || choices.len() >= 12 {
                        break;
                    }
                    let name = if matches!(*s, "RH" | "LH" | "SH") { self.item_name(t) } else { None };
                    choices.push((t.to_owned(), name));
                }
                (!choices.is_empty()).then_some(Component { slot: s, choices })
            })
            .collect()
    }

    /// monsounds sounds of a monsounds row.
    pub fn sounds_of(&self, monsound: &str) -> Vec<SoundRef> {
        let Some(r) = self.monsounds.find("Id", monsound) else { return Vec::new() };
        SOUND_COLUMNS
            .iter()
            .filter_map(|c| {
                let s = self.monsounds.get(r, c);
                (!s.is_empty()).then(|| SoundRef { column: c, sound: s.to_owned(), file: self.sound_files.get(s).cloned() })
            })
            .collect()
    }

    /// The info page of `e`. `probe` answers the engine checks (model load, clips, ported skills,
    /// approval); [`crate::support::NoEngine`] answers "unknown" for each.
    pub fn info(&self, e: &Entry, probe: &dyn Probe) -> Info {
        let (ms, r) = (&self.monstats, e.row);
        let id = ms.get(r, "Id").to_owned();
        let ex = ms.get(r, "MonStatsEx");
        let row2 = self.monstats2.find("Id", if ex.is_empty() { &id } else { ex });
        let mt = ms.get(r, "MonType");
        let montype = self.montype_chain(mt);
        let montype_plural = self.montype.find("type", mt).map(|x| self.montype.get(x, "strplur").to_owned()).filter(|s| !s.is_empty());
        let mut type_flags = Vec::new();
        let inherits = |ty: &str| montype.iter().any(|parent| parent.eq_ignore_ascii_case(ty));
        if ms.flag(r, "lUndead") || ms.flag(r, "hUndead") || inherits("undead") {
            type_flags.push("Undead");
        }
        if ms.flag(r, "demon") || inherits("demon") {
            type_flags.push("Demon");
        }
        for (key, label) in [("insect", "Insect"), ("human", "Human"), ("construct", "Construct")] {
            if inherits(key) {
                type_flags.push(label);
            }
        }
        let monsound_row = match e.su_row {
            Some(s) if !self.superuniques.get(s, "MonSound").is_empty() => self.superuniques.get(s, "MonSound").to_owned(),
            _ => ms.get(r, "MonSound").to_owned(),
        };
        let treasure = std::array::from_fn(|d| {
            if let Some(s) = e.su_row {
                let value = self.superuniques.get(s, &format!("TC{}", SFX[d]));
                return (!value.is_empty()).then(|| ("SuperUnique".to_owned(), value.to_owned())).into_iter().collect();
            }
            ["TreasureClass", "TreasureClassChamp", "TreasureClassUnique", "TreasureClassQuest", "TreasureClassDesecrated", "TreasureClassDesecratedChamp", "TreasureClassDesecratedUnique", "TreasureClassHerald"]
                .iter()
                .filter_map(|c| {
                    let v = ms.get(r, &format!("{c}{}", SFX[d]));
                    (!v.is_empty()).then(|| (c.trim_start_matches("TreasureClass").to_owned(), v.to_owned()))
                })
                .collect()
        });
        let (spawns, presets, su_mods, su_group) = match e.su_row {
            Some(s) => {
                let su = &self.superuniques;
                let mods = ["Mod1", "Mod2", "Mod3"]
                    .iter()
                    .map(|c| su.int(s, c))
                    .take_while(|m| *m > 0)
                    .map(|m| (0..self.monumod.len()).find(|&x| self.monumod.has("id") && self.monumod.int(x, "id") == m).map_or(format!("mod {m}"), |x| self.monumod.get(x, "uniquemod").to_owned()))
                    .collect();
                (Vec::new(), self.presets_of(su.get(s, "Superunique")), mods, Some([su.int(s, "MinGrp"), su.int(s, "MaxGrp")]))
            }
            None => (self.spawns_of(&id), self.monster_presets_of(&id), Vec::new(), None),
        };
        let hd_dir = self.hd_dirs.get(&id.to_ascii_lowercase()).cloned();
        let skills = self.skill_slots(r);
        let modes = self.modes(row2);
        let sounds = self.sounds_of(&monsound_row);
        let umonsound_row = ms.get(r, "UMonSound").to_owned();
        let monsound_profile = match e.su_row {
            Some(s) if !self.superuniques.get(s, "MonSound").is_empty() => "superuniques MonSound",
            _ => "monstats MonSound",
        }
        .to_owned();
        let tokens = crate::sounds::tokens(&[&id, ms.get(r, "BaseId"), &monsound_row, &umonsound_row]);
        let special_sounds = crate::sounds::special_sounds(self, &monsound_row, &monsound_profile, &umonsound_row, &id, &tokens);
        let support = crate::support::evaluate(self, &id, hd_dir.as_deref(), &modes, &skills, &sounds, probe);
        Info {
            entry: e.clone(),
            base_id: ms.get(r, "BaseId").to_owned(),
            hd_dir,
            montype,
            montype_plural,
            type_flags,
            ai: ms.get(r, "AI").to_owned(),
            velocity: ms.int(r, "Velocity"),
            run: ms.int(r, "Run"),
            hd_per_s: HD_PER_S_PER_VELOCITY,
            base_levels: std::array::from_fn(|d| self.base_level(r, d)),
            uses_area_level: std::array::from_fn(|d| self.uses_area_level(r, d)),
            no_ratio: ms.flag(r, "noRatio"),
            cannot_desecrate: ms.flag(r, "CannotDesecrate"),
            align: ms.int_opt(r, "Align"),
            treasure,
            skills,
            modes,
            components: self.components(row2),
            sounds,
            monsound_row,
            umonsound_row,
            monsound_profile,
            special_sounds,
            spawns,
            presets,
            preset_placements: self.preset_placements.for_entry(e).to_vec(),
            su_mods,
            su_group,
            support,
            monstats_id: id,
        }
    }

    /// The supported flag of `e` alone (the list filter; cheaper than [`Tables::info`]: no spawns or treasure).
    pub fn support_of(&self, e: &Entry, probe: &dyn Probe) -> Support {
        let (ms, r) = (&self.monstats, e.row);
        let id = ms.get(r, "Id");
        let ex = ms.get(r, "MonStatsEx");
        let row2 = self.monstats2.find("Id", if ex.is_empty() { id } else { ex });
        let monsound = match e.su_row {
            Some(s) if !self.superuniques.get(s, "MonSound").is_empty() => self.superuniques.get(s, "MonSound"),
            _ => ms.get(r, "MonSound"),
        };
        let hd_dir = self.hd_dirs.get(&id.to_ascii_lowercase()).cloned();
        crate::support::evaluate(self, id, hd_dir.as_deref(), &self.modes(row2), &self.skill_slots(r), &self.sounds_of(monsound), probe)
    }

    /// Stats per difficulty at the monstats level (the table rows of the page).
    pub fn base_stats(&self, e: &Entry, l_columns: bool) -> [Stats; 3] {
        std::array::from_fn(|d| self.stats_at(e.row, d, self.base_level(e.row, d), l_columns))
    }
}

/// List filter (the page's filter selector plus the search text).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum FilterKind {
    /// Enabled rows with an in-game name (default).
    #[default]
    Named,
    All,
    Act(u8),
    Bosses,
    SuperUniques,
    Npcs,
    Support(SupportLevel),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Filter {
    pub kind: FilterKind,
    pub search: String,
}

impl Filter {
    /// The filter selector's choices in display order (labels for the UI).
    pub fn choices() -> Vec<(FilterKind, &'static str)> {
        vec![
            (FilterKind::Named, "All monsters"),
            (FilterKind::Act(1), "Act 1"),
            (FilterKind::Act(2), "Act 2"),
            (FilterKind::Act(3), "Act 3"),
            (FilterKind::Act(4), "Act 4"),
            (FilterKind::Act(5), "Act 5"),
            (FilterKind::Bosses, "Bosses"),
            (FilterKind::SuperUniques, "Super uniques"),
            (FilterKind::Support(SupportLevel::Full), "Full support"),
            (FilterKind::Support(SupportLevel::Engine), "Engine support, not approved"),
            (FilterKind::Support(SupportLevel::Partial), "Partial support"),
            (FilterKind::Support(SupportLevel::None), "Not supported"),
            (FilterKind::Support(SupportLevel::Unknown), "Support unknown"),
            (FilterKind::Npcs, "NPCs"),
            (FilterKind::All, "Every table row"),
        ]
    }

    /// `level`: the entry's support level when known (support filters drop entries without one).
    pub fn matches(&self, e: &Entry, level: Option<SupportLevel>) -> bool {
        let kind_ok = match &self.kind {
            FilterKind::All => true,
            FilterKind::Named => e.enabled && e.name.is_some() && !e.npc,
            FilterKind::Act(a) => e.acts.contains(a) && e.name.is_some(),
            FilterKind::Bosses => (e.boss || e.prime_evil) && e.name.is_some(),
            FilterKind::SuperUniques => e.kind == EntryKind::SuperUnique,
            FilterKind::Npcs => e.npc && e.name.is_some(),
            FilterKind::Support(l) => level == Some(*l) && e.name.is_some(),
        };
        if !kind_ok {
            return false;
        }
        let q = normalize_search(&self.search);
        q.is_empty()
            || normalize_search(&e.label()).contains(&q)
            || normalize_search(&e.id).contains(&q)
    }
}

fn normalize_search(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.extend(ch.to_lowercase());
    }
    out
}
