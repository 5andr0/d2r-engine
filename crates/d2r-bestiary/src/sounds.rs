//! Monster sounds outside animations for the page's Sounds drop-down (user requests 2026-11-22 16:25 and
//! 16:52): built from the data chain monstats `MonSound` / `UMonSound` (superuniques `MonSound` overrides) ->
//! monsounds row -> sounds.txt; scripted rows from the static reads; as a last resort sounds.txt rows that no
//! monsounds row links but whose name carries the monster's token ("matched by name").
//!
//! DATA: monsounds.txt names one sounds.txt row per column; the columns `Neutral`, `Init`, `Taunt`, `Flee`
//! are not tied to a mode (the Sounds drop-down), the others are played by a mode or timeline event (they stay
//! with the animation drop-down). The HD game plays a row's `Redirect` row when it has one (sound's
//! resolver); a row's `Group Size` > 1 makes it the first of that many variants in table order, one drawn at
//! random per play. `IsLocal` rows are voice files of the locale storage (`data/local/sfx/...`).
//! STATIC: the trigger rules come from static reads (sound, music).
//! PUBLIC (sources in the wiki page "Technical/Bestiary monster sounds"): NeuTime counts 25 Hz game frames
//! (D2R Data Guide, monsounds.txt); the classic neutral scheduler's 1 in 15 roll and 30-90 frame shared gap
//! (a third-party classic 1.13c audit) agree with the STATIC read. Each rule text carries its class labels.
use crate::tables::Tables;
use std::collections::HashSet;

/// One sounds.txt row (the columns this module needs).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SoundRow {
    pub name: String,
    pub file: String,
    pub redirect: String,
    pub local: bool,
    pub group: i32,
    pub looped: bool,
    pub channel: String,
}

impl SoundRow {
    /// `none.flac` rows are silent placeholders.
    pub fn silent(&self) -> bool {
        self.file.is_empty() || self.file.eq_ignore_ascii_case("none.flac")
    }
    /// File stem for a short label (`act5\monster\baallaugh1.flac` -> `baallaugh1`).
    pub fn stem(&self) -> String {
        let f = self.file.rsplit(['\\', '/']).next().unwrap_or(&self.file);
        f.rsplit_once('.').map_or(f, |(s, _)| s).to_owned()
    }
}

/// One playable variant: the sounds.txt row name to play and its row.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundEntry {
    pub play: String,
    pub row: SoundRow,
    /// The line's text (vo.json) when its audio file names exactly one text; NPC speech only.
    pub caption: Option<String>,
}

/// A trigger group of the Sounds drop-down.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundGroup {
    /// monsounds column (Neutral, Taunt, Flee, Init), "Scripted" or "Name" (matched by name).
    pub column: &'static str,
    /// Divider text (the trigger).
    pub trigger: String,
    /// The known rule, printed next to the group (class labels in the text).
    pub rule: String,
    /// The monsounds cell, the scripted row, or the matched rows.
    pub source: String,
    /// How the sound is tied to the monster (DATA chain, static table, or matched by name).
    pub link: String,
    pub entries: Vec<SoundEntry>,
}

impl SoundGroup {
    /// Tooltip text of one entry: trigger, link, file, rule.
    pub fn tip(&self, e: &SoundEntry) -> String {
        let local = if e.row.local { " (IsLocal: locale voice file)" } else { "" };
        let looped = if e.row.looped { "; loops (sounds.txt Loop)" } else { "" };
        format!("{}\nLink: {}\nRow {} -> {}{local}{looped}\n{}", self.trigger, self.link, e.play, e.row.file, self.rule)
    }
}

/// The monsounds columns not tied to a mode, in drop-down order.
pub const SPECIAL_COLUMNS: [&str; 4] = ["Neutral", "Taunt", "Flee", "Init"];

/// Whether a monsounds column is played by a mode / timeline event (stays with the animation drop-down).
pub fn is_animation(column: &str) -> bool {
    !SPECIAL_COLUMNS.iter().any(|c| c.eq_ignore_ascii_case(column))
}

/// Scripted sounds outside monsounds and animation events (STATIC, music's static read): monstats `Id`,
/// sounds.txt row, trigger, rule. Only the rows whose code site was read; the rest stay UNKNOWN.
pub const SCRIPTED: [(&str, &str, &str, &str); 5] = [
    (
        "baalthrone",
        "monster_baal_taunt_1",
        "Scripted: throne waves",
        "Baal's throne script laughs (the taunt event) each time the throne room is cleared: before wave 1, after waves 1-4 about 10 s before the next wave, and after wave 5 before he walks to the portal (STATIC).",
    ),
    (
        "baaltaunt",
        "monster_baal_taunt_1",
        "Scripted: idle player",
        "The Baal Taunt unit (a map preset of the Throne of Destruction, no MonSound) counts AI calls while its target player stands idle; past the monstats AI parameter of the difficulty it casts Baal Taunt and the client plays the skill's sound (the laugh) with no unit, non-positional: laughs not tied to a wave (STATIC + DATA).",
    ),
    (
        "baalcrab",
        "monster_baal_taunt_3",
        "Scripted: clone",
        "Worldstone Baal plays his Taunt row when he makes his clone (Vile Effigy): the server function that creates the clone sends the taunt event to him; what makes his AI choose the clone cast is not read (STATIC). The community ties the line 'My brothers will not have died in vain!' to that cast (PUBLIC).",
    ),
    (
        "diablo",
        "monster_diablo_taunt_1",
        "Scripted: arrival",
        "Diablo's arrival: played non-positional 50 frames into the 'diablo appears' missile, which starts a screen shake at frame 150 (STATIC client); the server creating that missile when the last seal boss dies is HYPOTHESIS (classic).",
    ),
    (
        "diabloclone",
        "monster_diablo_taunt_ex",
        "Scripted: world event",
        "Diablo Clone world event ('Diablo walks the earth' spawn message tier): non-positional with a screen shake (STATIC); its file is not in the install index, so it may be silent (UNKNOWN).",
    ),
];

/// Load-time index: the sounds.txt rows some monsounds sound cell or skills / missiles cell links (with their
/// Redirect and group rows) and the rows that are only variants of another row (Redirect targets, group members after the
/// first). Names in lower case.
pub fn index_links(t: &mut Tables) {
    let mut linked = HashSet::new();
    let mut variant_rows = HashSet::new();
    for (i, r) in t.sound_rows.iter().enumerate() {
        if !r.redirect.is_empty() {
            variant_rows.insert(r.redirect.to_ascii_lowercase());
        }
        for m in t.sound_rows.iter().skip(i + 1).take((r.group.max(1) - 1) as usize) {
            variant_rows.insert(m.name.to_ascii_lowercase());
        }
    }
    for row in &t.monsounds.rows {
        for (c, h) in t.monsounds.header.iter().enumerate() {
            if !crate::catalog::SOUND_COLUMNS.iter().any(|s| s.eq_ignore_ascii_case(h)) {
                continue;
            }
            let Some(v) = row.get(c).filter(|v| !v.is_empty()) else { continue };
            linked.insert(v.to_ascii_lowercase());
            for e in variants(t, v) {
                linked.insert(e.play.to_ascii_lowercase());
            }
        }
    }
    // skills.txt / missiles.txt cells that name a sounds.txt row (cast, travel, hit sounds): linked by a table
    for tsv in [&t.skills, &t.missiles] {
        for row in &tsv.rows {
            for v in row.iter().filter(|v| !v.is_empty() && t.sound_index.contains_key(v.as_str())) {
                linked.insert(v.to_ascii_lowercase());
                for e in variants(t, v) {
                    linked.insert(e.play.to_ascii_lowercase());
                }
            }
        }
    }
    t.sound_linked = linked;
    t.sound_variant_rows = variant_rows;
}

/// The variants of sounds.txt row `name` as the HD game plays it: its `Redirect` row when that exists, then
/// that row's `Group Size` rows in table order; silent rows are left out.
pub fn variants(t: &Tables, name: &str) -> Vec<SoundEntry> {
    let Some(&i0) = t.sound_index.get(name) else { return Vec::new() };
    let first = &t.sound_rows[i0];
    let base = (!first.redirect.is_empty()).then(|| t.sound_index.get(&first.redirect).copied()).flatten().unwrap_or(i0);
    let n = t.sound_rows[base].group.max(1) as usize;
    t.sound_rows[base..(base + n).min(t.sound_rows.len())].iter().filter(|r| !r.silent()).map(|r| SoundEntry { play: r.name.clone(), row: r.clone(), caption: None }).collect()
}

/// The monster's name tokens for the name match: monstats `Id`, `BaseId`, its monsounds rows, each also without
/// trailing digits; lower case, at least 3 letters.
pub fn tokens(names: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for n in names {
        let n = n.to_ascii_lowercase();
        for t in [n.clone(), n.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned()] {
            if t.len() >= 3 && !v.contains(&t) {
                v.push(t);
            }
        }
    }
    v
}

/// Last resort: sounds.txt rows no monsounds cell links and that are not variants of another row, whose name
/// carries a token in its first two `_` segments (`monster_diablo_taunt_2`, `izual_greeting`) or whose file
/// sits in a folder named like a token; `skip` rows are already listed. Returns (row name, token).
pub fn name_matches(t: &Tables, tokens: &[String], skip: &HashSet<String>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if tokens.is_empty() {
        return out;
    }
    for r in &t.sound_rows {
        let low = r.name.to_ascii_lowercase();
        if r.silent() || t.sound_linked.contains(&low) || t.sound_variant_rows.contains(&low) || skip.contains(&low) {
            continue;
        }
        let segs: Vec<&str> = low.split('_').take(2).collect();
        let file = r.file.to_ascii_lowercase().replace('/', "\\");
        let dirs: Vec<&str> = file.split('\\').collect();
        let dirs = &dirs[..dirs.len().saturating_sub(1)];
        if let Some(tok) = tokens.iter().find(|tok| segs.contains(&tok.as_str()) || dirs.contains(&tok.as_str())) {
            out.push((r.name.clone(), tok.clone()));
        }
    }
    out
}

/// A row name with an `hd` part (`diablo_walk_step_hd1`, `deathhit_hd`): an HD-only row when nothing redirects to it.
pub fn hd_only(name: &str) -> bool {
    name.to_ascii_lowercase().split('_').any(|p| p.strip_prefix("hd").is_some_and(|d| d.chars().all(|c| c.is_ascii_digit())))
}

/// The groups of one monsounds row (Neutral / Taunt / Flee / Init); `profile` names the row's role for the
/// link text ("MonSound", "UMonSound", "superuniques MonSound").
fn monsound_groups(t: &Tables, monsound: &str, profile: &str, suffix: &str, out: &mut Vec<SoundGroup>) {
    let Some(r) = t.monsounds.find("Id", monsound) else { return };
    for col in SPECIAL_COLUMNS {
        let src = t.monsounds.get(r, col);
        if src.is_empty() {
            continue;
        }
        let entries = variants(t, src);
        let looped = entries.iter().any(|e| e.row.looped);
        let (trigger, rule) = match col {
            "Neutral" => {
                let nt = t.monsounds.get(r, "NeuTime");
                let secs = nt.parse::<f64>().ok().map_or(String::new(), |v| format!(" = {} s at 25 frames per second (PUBLIC, D2R Data Guide; the D2R tick being 25 Hz is HYPOTHESIS)", v / 25.));
                (
                    "Ambient (random while idle)".to_owned(),
                    format!(
                        "The client's periodic sound pass plays it at the monster while it stands, walks or runs (NU / WL / RN): never in a town, within audio distance, a 1 in 15 roll, only when the unit's own Neutral voice is not playing, the global gap has passed and NeuTime has passed since the unit's last action sound and vocal; afterwards the global gap is 30-90 ticks (STATIC; the D2R Data Guide and a classic scheduler audit agree, PUBLIC). NeuTime {}{secs}: a minimum quiet time, not an interval.",
                        if nt.is_empty() { "empty" } else { nt }
                    ),
                )
            }
            "Taunt" => (
                "On first sight / taunt".to_owned(),
                "The client plays Taunt on the unit's taunt event, always; the server sends that event once, when an eligible monster (unique, the Summoner, monstats boss: HYPOTHESIS) has a player target within 20, then the monster idles 20 frames (STATIC). AIs that pick no target never taunt this way; Baal's throne waves and his clone send the same event (STATIC), one more server site is not read (UNKNOWN).".to_owned(),
            ),
            "Flee" => (
                "On fleeing".to_owned(),
                "A 1 in 20 roll when the monster flees from a fresh corpse near it, played only when the global sound counter moved at least 4 since the last such play (STATIC).".to_owned(),
            ),
            _ => (
                "On spawn / appear (Init)".to_owned(),
                format!(
                    "Plays once at the unit when the client adds it to its world (spawn, or first entering view: which packet paths call it is HYPOTHESIS), only when alive and never stamped with a sound before; sets the global gap (STATIC){}.",
                    if looped { "; this row loops at the unit (sounds.txt Loop)" } else { "" }
                ),
            ),
        };
        out.push(SoundGroup {
            column: col,
            trigger: format!("{trigger}{suffix}"),
            rule,
            source: src.to_owned(),
            link: format!("{profile} {monsound} -> monsounds {col} -> sounds.txt {src} (DATA)"),
            entries,
        });
    }
}

/// The Sounds drop-down groups of a monster: its monsounds row (`monsound`, superunique override applied by
/// the caller), the `UMonSound` row when it differs (unique / minion profile), the scripted rows of
/// `monstats_id`, then the name matches of `tokens` (empty when there is nothing).
pub fn special_sounds(t: &Tables, monsound: &str, profile: &str, umonsound: &str, monstats_id: &str, tokens: &[String]) -> Vec<SoundGroup> {
    let mut out = Vec::new();
    monsound_groups(t, monsound, profile, "", &mut out);
    if !umonsound.is_empty() && !umonsound.eq_ignore_ascii_case(monsound) {
        monsound_groups(t, umonsound, "monstats UMonSound", " - unique / minion", &mut out);
    }
    for (id, row, trigger, rule) in SCRIPTED {
        if id.eq_ignore_ascii_case(monstats_id) {
            out.push(SoundGroup {
                column: "Scripted",
                trigger: trigger.to_owned(),
                rule: rule.to_owned(),
                source: row.to_owned(),
                link: format!("music's static read ties sounds.txt {row} to {id} (STATIC)"),
                entries: variants(t, row),
            });
        }
    }
    // The NPC's own voice rows (npc_speech) before the name match, so they are not listed twice.
    out.extend(crate::npc_speech::speech_groups(t, monstats_id));
    let skip: HashSet<String> = out.iter().flat_map(|g| std::iter::once(g.source.to_ascii_lowercase()).chain(g.entries.iter().map(|e| e.play.to_ascii_lowercase()))).collect();
    let matched = name_matches(t, tokens, &skip);
    let (hd, plain): (Vec<_>, Vec<_>) = matched.into_iter().partition(|(n, _)| hd_only(n));
    for (rows, column, trigger, rule) in [
        (plain, "Name", "Matched by name (no table link)", "No table links these rows; their sounds.txt name or folder carries the monster's name. Trigger UNKNOWN (may be scripted, cut or unused)."),
        (hd, "NameHd", "Matched by name, HD-only rows", "HD-only rows (an 'hd' name part, no classic row redirects to them) that carry the monster's name; no table links them. Probably events of the HD animation files (HYPOTHESIS, not checked against them)."),
    ] {
        if rows.is_empty() {
            continue;
        }
        let mut entries: Vec<SoundEntry> = Vec::new();
        for (name, _) in &rows {
            for e in variants(t, name) {
                if !entries.iter().any(|x| x.play == e.play) {
                    entries.push(e);
                }
            }
        }
        let mut toks: Vec<&str> = Vec::new();
        for (_, k) in &rows {
            if !toks.contains(&k.as_str()) {
                toks.push(k);
            }
        }
        out.push(SoundGroup {
            column,
            trigger: trigger.to_owned(),
            rule: rule.to_owned(),
            source: rows.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "),
            link: format!("matched by name: '{}' in the sounds.txt row name or folder", toks.join("', '")),
            entries,
        });
    }
    out
}
