//! The Bestiary overview and selector entries, built from the installed game tables.
//! Every value is DATA (a table cell), SOURCE (a ported classic rule) or written "unknown".
use crate::catalog::Info;
use crate::modifiers::{self, ModifierId, Rank};
use crate::skill_damage::{self, Damage, DamageRange};
use crate::stats::{element_name, Stats, DIFFICULTY_NAMES, RES_NAMES, SFX};
use crate::support::SupportLevel;
use crate::tables::Tables;

/// Colour class of a line (the UI maps it to the profile's font colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Source notes, secondary values.
    Dim,
    Good,
    Bad,
    /// "unknown" (STATIC / UNRESOLVED or not answerable).
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// Section title.
    Head(String),
    /// Label and value.
    Kv(String, String, Tone),
    /// Free text (wrapped by the UI).
    Text(String, Tone),
    Gap,
    /// A table with a header row (the UI draws cell borders).
    Table(Table),
    /// The stats block starts / ends here (the UI puts the stat inputs beside it).
    StatsBegin,
    StatsEnd,
}

/// One table of the info page: a title, the header row and the rows (each with its tone).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub title: String,
    pub header: Vec<String>,
    pub rows: Vec<(Vec<String>, Tone)>,
    pub tip: Option<String>,
    pub row_tips: std::collections::BTreeMap<usize, String>,
}

impl Table {
    pub fn new(title: impl Into<String>, header: &[&str]) -> Self {
        Table { title: title.into(), header: header.iter().map(|h| h.to_string()).collect(), ..Default::default() }
    }
    pub fn row(&mut self, cells: Vec<String>, tone: Tone) {
        self.rows.push((cells, tone));
    }
    pub fn row_with_tip(&mut self, cells: Vec<String>, tone: Tone, tip: String) {
        self.row_tips.insert(self.rows.len(), tip);
        self.row(cells, tone);
    }
    /// The cell of the row whose first cell is `row` in the column named `col`.
    pub fn cell(&self, row: &str, col: &str) -> Option<&str> {
        let c = self.header.iter().position(|h| h == col)?;
        self.rows.iter().find(|(r, _)| r.first().is_some_and(|x| x == row)).and_then(|(r, _)| r.get(c)).map(String::as_str)
    }
}

/// One drop-down item: a divider (not clickable) or a choice with its key.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub label: String,
    /// `None` = divider.
    pub key: Option<String>,
}

impl Pick {
    pub fn divider(label: &str) -> Self {
        Pick { label: label.to_owned(), key: None }
    }
    pub fn item(label: String, key: String) -> Self {
        Pick { label, key: Some(key) }
    }
}

/// Mode tokens of the "regular" group (movement, reactions, death); the rest are attacks and skills.
pub const REGULAR_MODES: [&str; 9] = ["NU", "WL", "RN", "GH", "BL", "KB", "DT", "DD", "SQ"];

pub const SUICIDE_MINION_HD: &str = "suicideminion1";

pub fn supports_suicide_detonation(info: &Info) -> bool {
    info.base_id == SUICIDE_MINION_HD && info.ai == "SuicideMinion"
        && info.hd_dir.as_deref() == Some(SUICIDE_MINION_HD)
}

/// The approved conditional 426/428 inspection was for Insane Ice Spawn.
/// Its source row identifies the preview, independently of language or modifier rolls.
pub fn suicide_detonation_cold(id: &str) -> bool { id == "suicideminion8" }

/// Animation list: regular animations, then attacks and skills, each group under a divider. The key
/// is the mode token; skill modes name the skills that use them (monstats `Sk<n>mode`).
pub fn anim_picks(info: &Info, t: &Tables) -> Vec<Pick> {
    let mut regular = Vec::new();
    let mut skills = Vec::new();
    for m in &info.modes {
        let clip = if m.clip.is_empty() { "unknown clip".to_owned() } else { m.clip.clone() };
        if REGULAR_MODES.contains(&m.token) {
            let label = if m.token == "DT" && supports_suicide_detonation(info) {
                if suicide_detonation_cold(&info.monstats_id) {
                    "Detonate (Cold Demo)".to_owned()
                } else {
                    "Death / Detonate".to_owned()
                }
            } else {
                format!("{clip} ({})", m.token)
            };
            regular.push(Pick::item(label, m.token.to_owned()));
        } else {
            let users: Vec<String> = info.skills.iter().filter(|s| s.mode.eq_ignore_ascii_case(m.token)).map(|s| skill_label(s, t)).collect();
            let label = if users.is_empty() { format!("{clip} ({})", m.token) } else { format!("{clip} ({}): {}", m.token, users.join(", ")) };
            skills.push(Pick::item(label, m.token.to_owned()));
        }
    }
    let mut out = Vec::new();
    if !regular.is_empty() {
        out.push(Pick::divider("Animations"));
        out.extend(regular);
    }
    if !skills.is_empty() {
        out.push(Pick::divider("Attacks and skills"));
        out.extend(skills);
    }
    out
}

/// Weapon list: the monstats2 `RHv` / `LHv` / `SHv` choices (key `"<slot>:<index>"`), one divider per
/// slot. Empty when the unit has no weapon component.
pub fn weapon_picks(info: &Info) -> Vec<Pick> {
    let mut out = Vec::new();
    for c in info.components.iter().filter(|c| matches!(c.slot, "RH" | "LH" | "SH")) {
        out.push(Pick::divider(match c.slot {
            "RH" => "Right hand",
            "LH" => "Left hand",
            _ => "Shield",
        }));
        for (i, (code, name)) in c.choices.iter().enumerate() {
            let label = match name {
                Some(n) => format!("{n} ({code})"),
                None => code.clone(),
            };
            out.push(Pick::item(label, format!("{}:{i}", c.slot)));
        }
    }
    out
}

/// First choice (not a divider) whose key is `key`, else the first choice.
pub fn pick_index(picks: &[Pick], key: &str) -> Option<usize> {
    picks.iter().position(|p| p.key.as_deref() == Some(key)).or_else(|| picks.iter().position(|p| p.key.is_some()))
}

fn skill_label(s: &crate::catalog::SkillSlot, _t: &Tables) -> String {
    match &s.name {
        Some(n) => format!("{n} [{}]", s.skill),
        None => s.skill.clone(),
    }
}

/// Why a monster is never terrorized (STATIC, terror.rs): `CannotDesecrate` set or `Align` not 0.
pub fn never_terrorized(info: &Info) -> Option<String> {
    if info.cannot_desecrate {
        return Some("monstats CannotDesecrate is set".into());
    }
    match info.align {
        Some(0) | None => None,
        Some(a) => Some(format!("monstats Align is {a} (only hostile monsters, Align 0, are terrorized)")),
    }
}

/// The terror zone rule of difficulty `d` when the slider is on and the monster can be terrorized.
pub fn terror_rule(t: &Tables, info: &Info, d: usize, terror: Option<i32>) -> Option<(crate::terror::DiffRule, i32)> {
    let zone = terror?;
    if never_terrorized(info).is_some() {
        return None;
    }
    Some((t.terror.as_ref()?.host()[d.min(2)]?, zone))
}

/// The level the stats of difficulty `d` are shown at, and how it was chosen.
/// Without terror: the monstats level, or on Nightmare / Hell the lowest area level of the spawn levels
/// when the area level replaces it. With the slider (zone level Z, standing for `min(first player's
/// level + boost_level, max)`): max(that level, bound min, min(Z, bound max)) (STATIC, terror.rs).
pub fn shown_level(t: &Tables, info: &Info, d: usize, terror: Option<i32>) -> (i32, String) {
    let (base, how) = untouched_level(t, info, d);
    match terror_rule(t, info, d, terror) {
        Some((r, z)) => {
            let l = r.monster_level(base, z);
            (l, format!("terror zone: max(untouched level {base}, bound {}, min(zone level {z}, bound {})) = {l} (STATIC); untouched level from {how}", r.min, r.max))
        }
        None => (base, how),
    }
}

fn untouched_level(t: &Tables, info: &Info, d: usize) -> (i32, String) {
    let base = info.base_levels[d];
    if info.uses_area_level[d] {
        let lv: Vec<i32> = info.spawns.iter().map(|s| s.area_level[d]).filter(|&l| l > 0).collect();
        if let (Some(lo), Some(hi)) = (lv.iter().min(), lv.iter().max()) {
            let range = if lo == hi { lo.to_string() } else { format!("{lo}-{hi}") };
            return (*lo, format!("area level of the spawn levels (levels.txt MonLvlEx{}) {range}; shown at {lo}", SFX[d]));
        }
        let _ = t;
        return (base, format!("monstats Level{}; no random spawn-list area level available for this estimate", SFX[d]));
    }
    (base, format!("monstats Level{}", SFX[d]))
}

/// The calculation inputs of the info page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Inputs {
    pub difficulty: usize,
    /// Terror zone level (the slider) when terror zone stats are on.
    pub terror: Option<i32>,
    /// Players in the game, 1..8 (0 counts as 1).
    pub players: i32,
    /// Herald tier, 1-based; 0 = not a herald.
    pub herald: usize,
    /// None selects the authored rank for this entry.
    pub rank: Option<Rank>,
    /// Requested rolls in selector order. The profile rechecks legality before projection.
    pub modifiers: Vec<ModifierId>,
    /// The `L-` monlvl family instead of the plain one (stats.rs).
    pub l_columns: bool,
    /// Installed game build (`.build.info` Version), when known.
    pub build: Option<String>,
}

/// Sounds drop-down picks: one divider per trigger group, its variants as items (key = sounds.txt row to
/// play), scripted groups included; Loop rows are listed as dividers (no stop from the menu). Groups without a
/// playable file are left out. Empty: no drop-down.
pub fn sound_picks(info: &Info) -> Vec<Pick> {
    sound_list(info).into_iter().map(|(p, _)| p).collect()
}

/// Trigger details for playable entries, in the same order as the picks.
pub fn sound_tips(info: &Info) -> Vec<String> {
    sound_list(info).into_iter().map(|(_, t)| t).collect()
}

fn sound_list(info: &Info) -> Vec<(Pick, String)> {
    let mut v = Vec::new();
    for g in &info.special_sounds {
        if g.entries.is_empty() {
            continue;
        }
        v.push((Pick::divider(&g.trigger), String::new()));
        for e in &g.entries {
            // a Loop row would play until stopped and the menu has no stop: listed, not clickable
            // NPC speech rows are labelled by their row name and the start of their text
            let speech = crate::npc_speech::COLUMNS.contains(&g.column);
            let shown = if speech { crate::npc_speech::pick_label(e) } else { e.row.stem() };
            let p = if e.row.looped { Pick::divider(&format!("{shown} (loops: not played here)")) } else { Pick::item(shown, e.play.clone()) };
            let tip = if p.key.is_none() {
                String::new()
            } else if matches!(g.column, "Name" | "NameHd") {
                "Trigger: unknown".into()
            } else {
                format!("Trigger: {}", g.rule)
            };
            let tip = if speech { crate::npc_speech::pick_tip(tip, e) } else { tip };
            v.push((p, tip));
        }
    }
    v
}

/// `.build.info` text -> the `Version` of the active row (DATA).
pub fn parse_build_info(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split('|').map(|h| h.split('!').next().unwrap_or("")).collect();
    let (vi, ai) = (head.iter().position(|h| *h == "Version")?, head.iter().position(|h| *h == "Active"));
    let rows: Vec<Vec<&str>> = lines.filter(|l| !l.trim().is_empty()).map(|l| l.split('|').collect()).collect();
    let row = rows.iter().find(|r| ai.is_some_and(|a| r.get(a) == Some(&"1"))).or(rows.first())?;
    row.get(vi).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn count_text([min, max]: [i32; 2]) -> String {
    if min == max { min.to_string() } else { format!("{min}-{max}") }
}

/// The page lines of `info` for the inputs `inp`.
pub fn lines(t: &Tables, info: &Info, inp: &Inputs) -> Vec<Line> {
    let (d, terror, l_columns) = (inp.difficulty.min(2), inp.terror, inp.l_columns);
    let mut v = Vec::new();
    let kv = |v: &mut Vec<Line>, k: &str, val: String, tone: Tone| v.push(Line::Kv(k.to_owned(), val, tone));
    let labels: Vec<_> = info.type_flags.iter().map(|&label| match label {
        "Demon" => t.mon_names.get("DemonID").unwrap_or(label),
        "Undead" => t.mon_names.get("UndeadDescriptX").unwrap_or(label),
        _ => label,
    }).collect();
    let ty = if labels.is_empty() { "-".into() } else { labels.join(", ") };
    kv(&mut v, "Type", ty, Tone::Normal);
    let mut flags = Vec::new();
    if info.entry.boss {
        flags.push("Boss");
    }
    if info.entry.prime_evil {
        flags.push("Prime Evil");
    }
    if info.entry.npc {
        flags.push("NPC");
    }
    if !info.entry.killable {
        flags.push("Invulnerable");
    }
    if !flags.is_empty() {
        kv(&mut v, "Traits", flags.join(", "), Tone::Normal);
    }
    if let Some([lo, hi]) = info.su_group {
        // SuperUnique packs add the difficulty index when both authored bounds are positive.
        let bonus = if lo > 0 && hi > 0 { d as i32 } else { 0 };
        kv(&mut v, "Minions", count_text([lo + bonus, hi + bonus]), Tone::Normal);
    }
    v.push(Line::Gap);
    v.push(Line::StatsBegin);
    let row = info.entry.row;
    let (level, _) = shown_level(t, info, d, terror);
    let rule = terror_rule(t, info, d, terror);
    let boost = rule.map_or(0, |(r, _)| r.boost_experience_percent);
    let raw = t.stats_with(row, d, level, l_columns, boost);
    let family = |l: bool| if l { "L-" } else { "plain" };
    // player count (SOURCE classic Monster.cpp: only Align 0 monsters scale; STATIC table, cleanup)
    let hostile = matches!(info.align, Some(0) | None);
    let mut n = if hostile { inp.players.max(1) } else { 1 };
    if let Some((r, _)) = rule {
        n = n.max(r.difficulty_scale.unwrap_or(1));
    }
    let (hp_n, exp_n) = raw.for_players(n);
    let mut base = raw.clone();
    base.hp = hp_n;
    base.experience = exp_n;
    let profile = modifiers::profile(t, &info.entry, d);
    let selection = profile.resolve(inp.rank.unwrap_or(profile.default_rank), &inp.modifiers);
    let project = |s: &modifiers::Selection| {
        let at_rank = t.stats_with(row, d, level + profile.selection_level_bonus(s), l_columns, boost);
        profile.project(s, &base, &at_rank)
    };
    let selected = project(&selection);
    let st = &selected.stats;
    v.push(Line::Head(format!("{} - level {}{}", DIFFICULTY_NAMES[d], st.level, if rule.is_some() { " (terrorized)" } else { "" })));
    let (lp, xp) = crate::terror::player_bonus(n);
    let unit = |p: Option<i32>| p.map_or("?".to_owned(), |x| x.to_string());
    let plus = |x: i32, p: i32| x + crate::stats::apply_ratio(x, p, 100);
    let span = |r: [i32; 2]| format!("{}-{}", r[0], r[1]);
    // herald tier (DATA herald_tiers; STATIC order: the tier applies last)
    let herald = rule.filter(|_| profile.allow_unique).and_then(|_| t.terror.as_ref()?.herald_set(d))
        .and_then(|set| inp.herald.checked_sub(1).and_then(|tier| set.tiers.get(tier)));
    // life and experience per rank (rank bonuses STATIC, cleanup second pass; percents DATA monumod constants)
    let mut ranks = Table::new("Life and experience", &["Rank", "Level", "Life", "Life bonus", "Experience"]);
    let possible = [(Rank::Normal, "Normal", profile.default_rank == Rank::Normal),
                    (Rank::Champion, "Champion", profile.allow_champion), (Rank::Unique, "Unique", profile.allow_unique)];
    let mut unique_hp = None;
    for (rank, label, _) in possible.into_iter().filter(|(_, _, allowed)| *allowed) {
        let chosen = rank == selection.rank;
        let choice = if chosen { selection.clone() } else { profile.resolve(rank, &[]) };
        let stats = if chosen { st.clone() } else { project(&choice).stats };
        let ratio = profile.life_multiplier(&choice);
        let bonus = ratio.map_or_else(|| "Unknown".into(), |(mul, div)| {
            let pct = 100. * f64::from(mul - div) / f64::from(div);
            match pct {
                0. => "-".into(),
                pct if pct.fract() == 0. => format!("{pct:+.0} %"),
                _ => format!("{pct:+.1} %"),
            }
        });
        let life = ratio.map_or_else(|| "Unknown".into(), |_| span(stats.hp));
        let tone = if ratio.is_none() { Tone::Unknown } else if chosen && rank != Rank::Normal { Tone::Good } else { Tone::Normal };
        ranks.row(vec![label.into(), stats.level.to_string(), life, bonus, stats.experience.to_string()], tone);
        if rank == Rank::Unique {
            unique_hp = ratio.map(|_| (stats.level, stats.hp, stats.experience));
        }
    }
    if profile.allow_champion {
        if let Some(p) = t.monumod_constant(d + 1) {
            ranks.row(vec!["Minion of unique".into(), "unknown".into(), span([plus(hp_n[0], p), plus(hp_n[1], p)]), format!("+{p} %"), "unknown".into()], Tone::Normal);
        }
    }
    if let (Some(h), Some((level, [min, max], xp))) = (herald, unique_hp) {
        ranks.row(vec![format!("Herald tier {}", inp.herald), level.to_string(), span([plus(min, h.herald_health), plus(max, h.herald_health)]), format!("+{} % (on the unique life)", h.herald_health), xp.to_string()], Tone::Normal);
    }
    let mut rank = vec!["Rank".to_owned()];
    if hostile {
        rank.push("Rank life bonuses apply after player scaling. Standard champions gain 2 levels and triple experience. Uniques gain 3 levels and quintuple experience. Base life, defense and attacks use the pre-rank level. Champion types may apply additional rules. Named boss stat parity and minion level adjustment are unresolved.".into());
    }
    if n > 1 {
        rank.push(format!("{n} players: life +{lp}%, experience +{xp}%. One-player life {}, experience {}.", span(raw.hp), raw.experience));
    } else if !hostile && inp.players > 1 {
        rank.push("Player bonuses apply to hostile monsters.".into());
    }
    let [hp, ac, xp, dm, th] = st.monlvl;
    let values = if st.no_ratio {
        "Values\nThis monster uses the raw monstats values (NoRatio).".into()
    } else {
        format!(
            "Values\nThe base value is multiplied by the level-{level} {}{} monlvl percentage and divided by 100.\nLife {}%  |  Defense {}%  |  XP {}%  |  Damage {}%  |  Attack rating {}%",
            family(l_columns), SFX[d], unit(hp), unit(ac), unit(xp), unit(dm), unit(th)
        )
    };
    rank.extend([String::new(), values.clone()]);
    ranks.tip = Some(rank.join("\n"));
    v.push(Line::Table(ranks));
    // attacks
    if !st.attacks.is_empty() {
        let mut head = vec!["Attack", "Damage components", "Total", "Attack rating"];
        if herald.is_some() {
            head.push("Damage with herald");
        }
        let mut at = Table::new("Attacks", &head);
        for a in &st.attacks {
            let damage = skill_damage::attack_damage(t, info, st, a.mode);
            let mut cells = vec![attack_name(a.mode).into(), damage_components(&damage), damage.total.map_or("-".into(), damage_range), a.to_hit.to_string()];
            if let Some(h) = herald {
                cells.push(format!("{}-{}", plus(a.min, h.herald_damage), plus(a.max, h.herald_damage)));
            }
            let mut tip = vec![values.clone(), "\nDamage per hit, before target defenses".into()];
            append_damage_details(&damage, &mut tip);
            at.row_with_tip(cells, Tone::Normal, tip.join("\n"));
        }
        at.tip = Some(values.clone());
        v.push(Line::Table(at));
    }
    if !st.elementals.is_empty() {
        let mut et = Table::new("Element damage", &["Slot", "Element", "On", "Chance", "Damage", "Duration"]);
        for e in &st.elementals {
            let dur = if e.dur > 0 { format!("{:.1} s", e.dur as f32 / 25.0) } else { "-".into() };
            et.row(
                vec![e.slot.to_string(), element_name(&e.etype).to_string(), attack_name(&e.mode).into(), format!("{} %", e.pct), format!("{}-{}", e.min, e.max), dur],
                if st.no_ratio { Tone::Unknown } else { Tone::Normal },
            );
        }
        et.tip = Some(if st.no_ratio {
            "Values\nThe NoRatio calculation leaves the result's element fields unwritten in the observed code path. The overview shows zero.".into()
        } else {
            values.clone()
        });
        v.push(Line::Table(et));
    }
    v.push(Line::Table(defense_table(t, info, st, hp_n, selected.suppresses_regeneration, &values)));
    let mut rt = Table::new("Resistances", &RES_NAMES);
    rt.row(st.resist.iter().map(|r| format!("{r} %")).collect(), Tone::Normal);
    rt.tip = Some("Values\nResistances start with the selected difficulty’s percentages. The active modifiers can change these totals.".into());
    v.push(Line::Table(rt));
    v.push(Line::Table(movement_table(t, info, selected.movement_bonus_percent)));
    if !selected.effects.is_empty() {
        let mut effects = Table::new("Modifier effects", &["Effect on this monster"]);
        for effect in selected.effects {
            effects.row(vec![effect], Tone::Normal);
        }
        effects.tip = Some("These effects apply through the selected modifier’s own combat rules. Conditional damage is listed separately from ordinary attack and skill totals.".into());
        v.push(Line::Table(effects));
    }
    if let Some(h) = herald {
        let mut mt = Table::new("Herald minions and mods", &["Minions", "Minion life", "Minion damage", "Herald unique mods"]);
        mt.row(vec![
            count_text(h.minions),
            format!("+{} %", h.minion_health),
            format!("+{} %", h.minion_damage),
            format!("{}-{}", h.unique_mods[0], h.unique_mods[1]),
        ], Tone::Normal);
        mt.tip = Some("Values\nThe herald tier adds a percentage to final life and to the damage-percent stat after unique modifiers. The timing of minion bonuses is unresolved.".into());
        v.push(Line::Table(mt));
    }
    v.push(Line::StatsEnd);

    v.push(Line::Gap);
    v.push(Line::Head("Treasure classes".into()));
    let mut tc = Table::new("", &["Drop", "Treasure class"]);
    for (key, value) in &info.treasure[d] {
        let label = match key.as_str() {
            "" => "Normal",
            "Champ" => "Champion",
            "Unique" => "Unique",
            "Quest" => "Quest",
            "SuperUnique" => "Super unique",
            _ => continue,
        };
        tc.row(vec![label.into(), value.clone()], Tone::Normal);
    }
    if tc.rows.is_empty() {
        v.push(Line::Text("-".into(), Tone::Dim));
    } else {
        v.push(Line::Table(tc));
    }
    if terror.is_some() {
        v.push(Line::Text("Terror Zones can change treasure classes. Terror Zone drops are unsupported here.".into(), Tone::Dim));
    }

    v.push(Line::Gap);
    append_skills(t, info, st, &mut v);
    v.push(Line::Gap);
    append_locations(t, info, &mut v);

    // ---- support
    v.push(Line::Gap);
    v.push(Line::Head(format!("Support: {}", info.support.level.label())));
    v.push(Line::Gap);
    let category = if info.entry.npc { "npc" } else { "enemy" };
    let model = info.hd_dir.as_ref().map_or("-".into(), |dir| format!("data/hd/character/{category}/{dir}.json"));
    kv(&mut v, "Model path", model, Tone::Dim);
    v
}

fn defense_table(t: &Tables, info: &Info, st: &Stats, spawn_hp: [i32; 2], regen_suppressed: bool, values: &str) -> Table {
    let suffix = SFX[st.difficulty];
    let percent = |column: &str, value: i32| {
        if t.monstats.has(&format!("{column}{suffix}")) { format!("{value} %") } else { "-".into() }
    };
    let mut headers = vec!["Defense", "Block", "Drain effectiveness", "Chill effectiveness"];
    let mut cells = vec![st.defense.to_string(), format!("{} %", st.block), percent("Drain", st.drain), percent("coldeffect", st.cold_effect)];
    let mut tip = format!("{values}\n\nDrain effectiveness scales the life and mana leeched from this monster. Difficulty penalties also apply.\nChill effectiveness adds the signed percentage to movement, attack and idle rate while chilled. A nonnegative value prevents chill in the classic calculation.");
    let regen = t.monstats.int(info.entry.row, "DamageRegen");
    if regen > 0 {
        headers.push("Life regeneration");
        if regen_suppressed {
            cells.push("Suppressed".into());
            tip.push_str("\n\nThe selected rank suppresses passive life regeneration through its base modifier rule.");
        } else {
            let [min, max] = spawn_hp.map(|hp| (((i64::from(hp) << 8) * i64::from(regen)) >> 12) as f64 * 25. / 256.);
            let speed = if min == max { format!("{min:.2}") } else { format!("{min:.2}–{max:.2}") };
            cells.push(format!("{speed} HP/s"));
            tip.push_str(&format!("\n\nBase life regeneration uses the spawn life roll after player scaling and DamageRegen {regen}. The game stores the rate in 1/256 HP per 25 Hz frame and caps recovery at maximum life."));
        }
    }
    let mut table = Table::new("Defense", &headers);
    table.row(cells, Tone::Normal);
    table.tip = Some(tip);
    table
}

fn movement_table(t: &Tables, info: &Info, bonus: i32) -> Table {
    let mut table = Table::new("Movement", &["Movement", "Base stat", "Base HD units/s", "Animation mode"]);
    let mut tip = "Base movement uses the authored walk or run value at the standard 75% monster path rate. AI, animation state and speed effects can change actual movement.".to_owned();
    if bonus != 0 {
        table.header.push("With modifiers (HD units/s)".into());
        tip.push_str(&format!("\n\nThe active modifiers add {bonus:+} points to the velocity-percent stat. The adjusted column uses that path rate before AI, animation state and any live effects."));
    }
    let ex = t.monstats.get(info.entry.row, "MonStatsEx");
    let id = if ex.is_empty() { &info.monstats_id } else { ex };
    let mode_row = t.monstats2.find("Id", id);
    for (label, field, flag, base) in [("Walk", "Velocity", "mWL", info.velocity), ("Run", "Run", "mRN", info.run)] {
        let (raw, speed) = if t.monstats.has(field) {
            (base.to_string(), format!("{:.2}", base as f32 * info.hd_per_s))
        } else {
            ("-".into(), "-".into())
        };
        let availability = match mode_row.filter(|_| t.monstats2.has(flag)) {
            Some(row) if t.monstats2.flag(row, flag) => "Available",
            Some(_) => "Unavailable",
            None => "Unknown",
        };
        let mut cells = vec![label.into(), raw, speed, availability.into()];
        if bonus != 0 {
            let adjusted = if availability == "Available" && t.monstats.has(field) {
                format!("{:.2}", base as f32 * info.hd_per_s * (75 + bonus).max(25) as f32 / 75.)
            } else {
                "-".into()
            };
            cells.push(adjusted);
        }
        table.row_with_tip(cells, Tone::Normal, format!("{tip}\n\nBase {label} speed comes from monstats {field}. The monstats2 {flag} flag indicates whether the animation mode is authored. An authored speed can exist without that mode."));
    }
    table.tip = Some(tip);
    table
}

fn attack_name(mode: &str) -> &str {
    match mode {
        "A1" => "Attack 1",
        "A2" => "Attack 2",
        "S1" => "Skill attack",
        "" => "-",
        mode => mode,
    }
}

fn damage_range(range: DamageRange) -> String {
    if range.min == range.max { range.min.to_string() } else { format!("{}–{}", range.min, range.max) }
}

fn damage_components(damage: &Damage) -> String {
    if damage.components.is_empty() {
        return if damage.unresolved.is_some() { "Unknown" } else { "No damage" }.into();
    }
    let names: Vec<_> = damage.components.iter().map(|component| format!("{} {}", component.kind, damage_range(component.range))).collect();
    let base_only = damage.variance.is_some() || (damage.unresolved.is_some() && damage.total.is_none());
    format!("{}{}", names.join(" · "), if base_only { " (base)" } else { "" })
}

fn append_damage_details(damage: &Damage, tip: &mut Vec<String>) {
    for component in &damage.components {
        let mut detail = format!("{} {}", component.kind, damage_range(component.range));
        if let Some(chance) = component.chance_percent {
            detail.push_str(&format!(" · {chance}% chance"));
        }
        if let Some(frames) = component.duration_frames {
            let secs = f64::from(frames) / 25.;
            match component.kind.as_str() {
                "Poison" | "Burn" => detail.push_str(&format!(" over {secs:.2} s")),
                _ => detail.push_str(&format!(" · {secs:.2} s duration")),
            }
        }
        tip.push(detail);
    }
    if let Some(total) = damage.total {
        tip.push(format!("Combined damage {} HP per impact", damage_range(total)));
    }
    if let Some(variance) = &damage.variance {
        tip.push(variance.clone());
    }
    if let Some(reason) = &damage.unresolved {
        tip.push(reason.clone());
    }
    tip.extend(damage.sources.iter().cloned());
}

fn append_skills(t: &Tables, info: &Info, stats: &Stats, lines: &mut Vec<Line>) {
    let mut skills = Table::new("Skills", &["Skill", "Base level", "Damage components", "Total"]);
    for skill in &info.skills {
        let name = skill.name.as_ref().unwrap_or(&skill.skill);
        let mut tip = vec![name.clone(), format!("Level {}", skill.level)];
        if let Some(mode) = info.modes.iter().find(|m| m.token.eq_ignore_ascii_case(&skill.mode) && !m.clip.is_empty()) {
            tip.push(format!("Animation: {}", mode.clip));
        }
        if !skill.etype.is_empty() {
            tip.push(format!("Damage type: {}", element_name(&skill.etype)));
        }
        for (missile, element) in skill.missiles.iter().zip(&skill.missile_etypes) {
            let damage = if element.is_empty() { String::new() } else { format!(" ({})", element_name(element)) };
            tip.push(format!("Missile: {missile}{damage}"));
        }
        if !skill.summon.is_empty() {
            let name = t.monstats.find("Id", &skill.summon).and_then(|row| t.monster_name(row));
            tip.push(format!("Summons: {}", name.as_deref().unwrap_or(&skill.summon)));
        }
        if !skill.found {
            tip.push("Skill details unknown.".into());
        }
        let mut effects = Vec::new();
        crate::indirect::append_effects(t, &skill.skill, &mut effects);
        tip.extend(effects.into_iter().filter_map(|line| match line {
            Line::Text(text, _) => Some(text),
            _ => None,
        }));
        let tone = if skill.found { Tone::Normal } else { Tone::Unknown };
        let damage = skill_damage::skill_damage(t, info, stats, skill);
        if !damage.components.is_empty() {
            tip.push("\nDamage per impact, before target defenses".into());
        }
        append_damage_details(&damage, &mut tip);
        skills.row_with_tip(vec![name.clone(), skill.level.to_string(), damage_components(&damage),
            damage.total.map_or("-".into(), damage_range)], tone, tip.join("\n"));
    }
    if !t.monstats.get(info.entry.row, "MissSQ").is_empty() {
        let damage = skill_damage::attack_damage(t, info, stats, "SQ");
        if !damage.components.is_empty() {
            let label = if info.monstats_id.eq_ignore_ascii_case("bloodraven") { "Fire Arrow (missile reference)" } else { "Sequence missile (reference)" };
            let mut tip = vec!["Authored sequence missile damage per impact.".into()];
            append_damage_details(&damage, &mut tip);
            skills.row_with_tip(vec![label.into(), "-".into(), damage_components(&damage),
                damage.total.map_or("-".into(), damage_range)], Tone::Dim, tip.join("\n"));
        }
    }
    if skills.rows.is_empty() {
        lines.push(Line::Head(skills.title));
        lines.push(Line::Text("No listed skills.".into(), Tone::Dim));
    } else {
        lines.push(Line::Table(skills));
    }
}

fn append_locations(t: &Tables, info: &Info, lines: &mut Vec<Line>) {
    use std::collections::{BTreeMap, BTreeSet};

    let normal_level = if t.levels.has("MonLvlEx") { "MonLvlEx" } else { "MonLvl" };
    let columns = [normal_level, "MonLvlEx(N)", "MonLvlEx(H)"];
    let area_level = |row, d: usize| {
        let level = t.levels.int(row, columns[d]);
        if level > 0 { level.to_string() } else { "?".into() }
    };
    let mut areas = Table::new("Spawn locations", &["Area", "Normal", "Nightmare", "Hell"]);
    areas.tip = Some("The columns show area levels for listed spawns. An asterisk marks a Normal unique-only spawn. Preset placements come from map layouts.".into());
    let mut zone_levels = BTreeSet::new();
    for spawn in &info.spawns {
        let normal = spawn.lists.contains(&"mon");
        let unique = spawn.lists.contains(&"umon");
        let later = spawn.lists.contains(&"nmon");
        let cells = [
            if normal { area_level(spawn.level_row, 0) }
            else if unique { format!("{}*", area_level(spawn.level_row, 0)) }
            else { "-".into() },
            if later { area_level(spawn.level_row, 1) } else { "-".into() },
            if later { area_level(spawn.level_row, 2) } else { "-".into() },
        ];
        let label = format!("{} (Act {})", spawn.name, spawn.act);
        areas.row(std::iter::once(label).chain(cells).collect(), Tone::Normal);
        zone_levels.insert(spawn.level_id);
    }
    let mut presets = BTreeMap::<usize, ([bool; 3], Vec<String>)>::new();
    for placement in &info.preset_placements {
        let (difficulties, details) = presets.entry(placement.level_row).or_default();
        for (present, source) in difficulties.iter_mut().zip(placement.difficulties) {
            *present |= source;
        }
        let points: Vec<_> = placement.positions.iter().map(|[x, y]| format!("({x}, {y})")).collect();
        let scope = if placement.piece_local { "Preset piece " } else { "" };
        details.push(format!("{scope}{} at {}", placement.file, points.join(", ")));
    }
    for (row, (available, details)) in presets {
        let label = format!("{} (preset)", t.level_name(row));
        let cells = available.into_iter().enumerate().map(|(d, exists)| {
            if exists { area_level(row, d) } else { "-".into() }
        });
        let tip = format!("Authored placement\nCoordinates are local map subtiles. Preset piece coordinates are relative to the piece. Piece positions can vary with the map seed. Quest state can affect the final spawn.\n{}", details.join("\n"));
        areas.row_with_tip(std::iter::once(label).chain(cells).collect(), Tone::Normal, tip);
        zone_levels.insert(t.levels.int(row, "Id"));
    }
    if areas.rows.is_empty() {
        lines.push(Line::Head(areas.title));
        lines.push(Line::Text("No resolved spawn locations.".into(), Tone::Dim));
    } else {
        lines.push(Line::Table(areas));
    }
    if !info.presets.is_empty() && info.preset_placements.is_empty() {
        let acts: Vec<_> = info.presets.iter().map(u8::to_string).collect();
        lines.push(Line::Text(format!("Registered preset in Act {}. Exact location unknown.", acts.join(", ")), Tone::Dim));
    }
    if let Some(rules) = &t.terror {
        let mut zones = Table::new("Terror Zones", &["Zone", "Spawn areas"]);
        for zone in &rules.zones {
            let names = (0..t.levels.len())
                .filter(|&row| {
                    let id = t.levels.int(row, "Id");
                    zone_levels.contains(&id) && zone.level_ids.contains(&id)
                })
                .map(|row| t.level_name(row))
                .collect::<Vec<_>>();
            if names.is_empty() { continue; }
            let first_area = zone.level_ids.first().and_then(|id| t.levels.find("Id", &id.to_string()));
            let label = t.level_names.get(&zone.id).map(str::to_owned)
                .or_else(|| first_area.map(|row| t.level_name(row)))
                .unwrap_or_else(|| names[0].clone());
            zones.row(vec![label, names.join(", ")], Tone::Normal);
        }
        if !zones.rows.is_empty() {
            lines.push(Line::Table(zones));
        }
    }
}

/// Explanation for the Terror Zone control, including the active difficulty and monster.
pub fn terror_tip(t: &Tables, info: &Info, d: usize, zone: i32, enabled: bool) -> String {
    let d = d.min(2);
    let name = DIFFICULTY_NAMES[d];
    let mut tip = vec![format!("Terror Zone level ({name})")];
    let Some(rule) = t.terror.as_ref().and_then(|rules| rules.host()[d]) else {
        tip.push("The installed game data has no Terror Zone rule for this difficulty.".into());
        return tip.join("\n");
    };
    let (base, how) = untouched_level(t, info, d);
    let applied = zone.clamp(rule.min, rule.max);
    tip.extend([
        format!("In game, the zone starts at the first player's level +{}, up to {}.", rule.boost_level, rule.max),
        format!("The slider uses that zone level. {name} limits it to {}-{}. The current setting of {zone} applies as {applied}.", rule.min, rule.max),
        format!("The monster uses the higher of its base level ({base}) and {applied}. Base level comes from {how}."),
        format!("Champions add 2 levels, up to {}. Uniques add 3, up to {}, when scaled from the maximum zone level.", rule.max + 2, rule.max + 3),
        format!("Base experience gains {}% before level scaling. Player count floor: {}.", rule.boost_experience_percent, rule.difficulty_scale.unwrap_or(1).max(1)),
    ]);
    if let Some(why) = never_terrorized(info) {
        tip.push(format!("This monster cannot be terrorized. {why}."));
    } else if enabled {
        tip.push(format!("Current monster level: {}.", rule.monster_level(base, zone)));
    }
    tip.join("\n")
}

/// Short support tag of a list row.
pub fn support_tag(l: Option<SupportLevel>) -> (&'static str, Tone) {
    match l {
        Some(SupportLevel::Full) => ("full", Tone::Good),
        Some(SupportLevel::Engine) => ("engine", Tone::Good),
        Some(SupportLevel::Partial) => ("partial", Tone::Unknown),
        Some(SupportLevel::None) => ("none", Tone::Bad),
        Some(SupportLevel::Unknown) => ("?", Tone::Dim),
        None => ("?", Tone::Dim),
    }
}
