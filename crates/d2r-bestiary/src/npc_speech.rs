//! sound npc (v130): the speech catalogue of one NPC for the Bestiary Sounds drop-down.
//!
//! DATA (installed tables, static reading):
//! - sounds.txt: every NPC voice line plays on `vo/eax/dialog_hd` / `vo/eax/dialog_sd`. The row name starts with the
//!   speaker token (`akara_`, `qualkehk_`, `anya_`, ...) and its `FileName` sits in a speaker folder
//!   (`act1\akara\...`, `act5\qual-kehk\...`). Classes by name: `<speaker>_act<N>_...` = conversation (intro, gossip,
//!   quest `q<N>` lines, chat), `_greeting` = greetings, the rest = barks (mercenary command lines and others).
//! - The SD row redirects to its HD row (sound's resolver: the HD game plays the `Redirect` row, then its
//!   `Group Size` rows); [`crate::sounds::variants`] follows that, so each line is listed once with its HD variants.
//!   Rows that are only variants of another row are not listed on their own; rows whose every variant is silent
//!   (`none.flac`) are left out; rows a table already links (monsounds, skills, missiles) stay where they are.
//! - Speaker of a monstats row (no table names an NPC's voice set: NPC `MonSound` profiles are shared, e.g.
//!   `mednpc`): the row's keys are its `NameStr`, its display name (monsters.json, then npcs.json: `Drehya` -> "Anya"),
//!   the first word of a several-word name (`Ancient Statue 1` -> "ancient"), and its `Id` without trailing digits
//!   (`cain3` -> "cain"), all lower case, letters and digits only. A voice row belongs to the NPC when its speaker
//!   token or its file folder equals a key.
//! - Conversation lines and greetings go only to monsters you can talk to (monstats `interact` 1): the boss Izual and
//!   the boss Nihlathak (same names, `interact` empty) get none. Barks go to `interact` NPCs and to a hireling whose
//!   own monsounds row names rows of the same token and whose name is that token (`roguehire` "Rogue": act1hire
//!   `rogue_hit_1`; `act3hire` "Iron Wolf": act3hire `ironwolf_hit_1`), and only for tokens without conversation
//!   lines. So the camp rogues, the Rogue Scout and Flavie, which share act1hire, get no mercenary lines.
//! - Not attributable by data (listed for no NPC; UNRESOLVED): `angel_` (folder act4\angel; Hadriel is monstats
//!   `malachai`), `guard_` (act2\guard; the palace guards are `act2guard*`, Kaelan), `narrator_`, `wussie_`
//!   (act5\soldier; monstats `act5pow` "POW"), `hire_` / `hireable_` (common\hireables).
//! - Labels: the row name without the speaker and the HD suffix ("Act 1 gossip 3", "greeting inactive 1").
//! - Captions (npc131): `data/local/lng/strings/metadata/metadata-audio-vo.json` lists the string `Id` and the
//!   `AudioFileName` of each voice line; `data/local/lng/strings/vo.json` holds the text of that `Id`. A row gets the
//!   text when its `FileName` stem (no folder, no extension, any case) names metadata entries whose texts in the
//!   text language are one and the same text (`jer_act2_gossip_01` has two `Id`s with the same text: one caption).
//!   A stem with two different texts, without a metadata entry, or whose `Id` has no text keeps the row-name label
//!   only, and so does a stem whose metadata entries name two speakers.
//! - Control number: 866 vo.json texts start with ASCII digits written straight onto the text ("45Greetings,
//!   stranger ..."). In the installed tables that number is not dialogue: all 866 are voiced lines (metadata `Id`s;
//!   no unvoiced text has one), it stands in enUS, deDE, esES, frFR, itIT and plPL (864) but in none of the later
//!   esMX, ptBR, ruRU, zhCN texts, it differs between languages of the same line (deDE "52" where enUS has "45"),
//!   the zhTW / koKR copies that keep it put a line break after it ("95\n..."), and it falls as the text grows
//!   (enUS 31..600, correlation with the text length -0.46). So it is a control field (DATA); what it controls is
//!   UNRESOLVED (no classic source found; text timing is a HYPOTHESIS). It is cut off only when the digits are ASCII,
//!   followed directly by text or a line break (never by a space), and the same line has such a number in another
//!   language too; otherwise the digits stay (jaJP "１年程前に..." "about a year ago" starts with a full-width digit
//!   and keeps it). Line breaks become spaces. The text language is `enUS` like every Bestiary string (the viewer
//!   reads no text language setting: UNRESOLVED).
//! - Language: every NPC voice row is `IsLocal` 1, so a pick plays the locale file of the installed storage (the
//!   installed voice language) through the existing Bestiary preview (sound ui_sound, Menu scope), which the NPC
//!   Speech option does not gate.
use crate::sounds::{variants, SoundEntry, SoundGroup};
use crate::tables::Tables;
use std::collections::{HashMap, HashSet};

/// The VO text table and the table naming each text's audio file.
pub const VO_STRINGS: &str = "data/local/lng/strings/vo.json";
pub const VO_METADATA: &str = "data/local/lng/strings/metadata/metadata-audio-vo.json";
/// Text language of the captions (the Bestiary's string tables are read in enUS).
pub const TEXT_LANGUAGE: &str = "enUS";
/// Drop-down label length of a caption (the full text is in the tooltip).
const SHORT: usize = 56;

/// VO captions by audio file stem (npc131).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Captions {
    /// Lower-case audio file stem -> text (one text language).
    by_stem: HashMap<String, String>,
    /// Stems with two or more different texts or speakers (left without a caption).
    pub ambiguous: Vec<String>,
    /// Why the tables could not be read (no captions then).
    pub error: Option<String>,
}

/// File name without folder and extension, lower case (`act1\warriv\War_act1_intro.flac` -> `war_act1_intro`).
pub fn file_stem(file: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let name = name.rsplit_once('.').map_or(name, |(s, _)| s);
    name.to_ascii_lowercase()
}

/// Byte length of a leading control number: ASCII digits followed directly by text or a line break (0 otherwise).
pub fn control_digits(raw: &str) -> usize {
    let n = raw.bytes().take_while(u8::is_ascii_digit).count();
    match raw[n..].chars().next() {
        Some(c) if n > 0 && (c == '\n' || c == '\r' || !c.is_whitespace()) => n,
        _ => 0,
    }
}

/// The caption of one vo.json entry in `lang`: the control number cut off when another language of the entry has
/// one too (else the digits are kept as dialogue), line breaks and runs of spaces as one space. `None`: no text.
pub fn caption_of(entry: &serde_json::Value, lang: &str) -> Option<String> {
    let raw = entry.get(lang)?.as_str()?;
    let n = control_digits(raw);
    let other = n > 0
        && entry.as_object().is_some_and(|o| o.iter().any(|(k, v)| k != lang && k != "id" && k != "Key" && v.as_str().is_some_and(|s| control_digits(s) > 0)));
    let body = if other { &raw[n..] } else { raw };
    let s = body.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// Speaker name of a metadata entry, lower case letters and digits (`DeckardCain` -> `deckardcain`).
fn speaker_of(e: &serde_json::Value) -> String {
    norm(e.get("Speaker").and_then(|x| x.as_str()).unwrap_or(""))
}

fn json_array(bytes: &[u8], what: &str) -> Result<Vec<serde_json::Value>, String> {
    let text = String::from_utf8_lossy(bytes);
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{what}: {e}"))?;
    match v {
        serde_json::Value::Array(a) => Ok(a),
        _ => Err(format!("{what}: not an array")),
    }
}

impl Captions {
    /// Reads both tables; a missing or unreadable table leaves no captions and says why in `error`.
    pub fn load(read: crate::Read, lang: &str) -> Self {
        let both = read(VO_STRINGS).and_then(|s| read(VO_METADATA).map(|m| (s, m)));
        match both.and_then(|(s, m)| Self::parse(&s, &m, lang)) {
            Ok(c) => c,
            Err(e) => Captions { error: Some(e), ..Captions::default() },
        }
    }

    /// vo.json (`id`, `<lang>`) and metadata-audio-vo.json (`Id`, `AudioFileName`) -> captions by stem.
    pub fn parse(strings: &[u8], metadata: &[u8], lang: &str) -> Result<Self, String> {
        // id -> text; an id listed twice with two texts has no text
        let mut text: HashMap<i64, Option<String>> = HashMap::new();
        for e in json_array(strings, VO_STRINGS)? {
            let (Some(id), Some(s)) = (e.get("id").and_then(|x| x.as_i64()), caption_of(&e, lang)) else { continue };
            text.entry(id).and_modify(|old| if old.as_deref() != Some(s.as_str()) { *old = None }).or_insert(Some(s));
        }
        // stem -> (texts, speakers)
        let mut found: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
        for e in json_array(metadata, VO_METADATA)? {
            let (Some(id), Some(file)) = (e.get("Id").and_then(|x| x.as_i64()), e.get("AudioFileName").and_then(|x| x.as_str())) else { continue };
            let stem = file_stem(file);
            let Some(Some(s)) = text.get(&id) else { continue };
            if stem.is_empty() {
                continue;
            }
            let (texts, speakers) = found.entry(stem).or_default();
            if !texts.contains(s) {
                texts.push(s.clone());
            }
            let who = speaker_of(&e);
            if !who.is_empty() && !speakers.contains(&who) {
                speakers.push(who);
            }
        }
        let mut c = Captions::default();
        for (stem, (v, speakers)) in found {
            if v.len() == 1 && speakers.len() <= 1 {
                c.by_stem.insert(stem, v.into_iter().next().unwrap_or_default());
            } else {
                c.ambiguous.push(stem);
            }
        }
        c.ambiguous.sort();
        Ok(c)
    }

    /// Caption of a sounds.txt `FileName`.
    pub fn get(&self, file: &str) -> Option<&str> {
        self.by_stem.get(&file_stem(file)).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.by_stem.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_stem.is_empty()
    }
}

/// The shown start of a caption: the whole text when short, else a cut at a word near [`SHORT`] characters.
/// Always a prefix of the caption (the tooltip shows the whole caption).
pub fn caption_start(c: &str) -> (&str, bool) {
    if c.chars().count() <= SHORT {
        return (c, false);
    }
    let end = c.char_indices().nth(SHORT).map_or(c.len(), |(i, _)| i);
    let cut = &c[..end];
    let cut = cut.rfind(' ').filter(|&i| i > SHORT / 2).map_or(cut, |i| &cut[..i]);
    (cut.trim_end_matches([',', ';', ':', '.', ' ']), true)
}

/// Drop-down text of a catalogue pick: the row label, then the start of its caption when there is one.
pub fn pick_label(e: &SoundEntry) -> String {
    let l = label(&e.play);
    match e.caption.as_deref().map(caption_start) {
        Some((s, true)) => format!("{l}: {s}..."),
        Some((s, false)) => format!("{l}: {s}"),
        None => l,
    }
}

/// Tooltip of a catalogue pick: the page's tip, then the whole caption and its source.
pub fn pick_tip(tip: String, e: &SoundEntry) -> String {
    match e.caption.as_deref() {
        Some(c) if !tip.is_empty() => format!("{tip}\n\n\"{c}\"\n(text: vo.json via metadata-audio-vo.json, {TEXT_LANGUAGE})"),
        _ => tip,
    }
}

/// Group columns of this catalogue (for labels and tooltips in the page).
pub const COLUMNS: [&str; 3] = ["Speech", "Greeting", "Bark"];

/// The NPC voice channel.
pub fn npc_channel(channel: &str) -> bool {
    channel.eq_ignore_ascii_case("vo/eax/dialog_hd") || channel.eq_ignore_ascii_case("vo/eax/dialog_sd")
}

/// Line class by row name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// `<speaker>_act<N>_...`, not a greeting; the act number.
    Conversation(u32),
    Greeting,
    Bark,
}

pub fn line(name: &str) -> Line {
    let s = name.to_ascii_lowercase();
    if s.contains("_greeting") {
        return Line::Greeting;
    }
    for (i, _) in s.match_indices("_act") {
        let rest = &s[i + 4..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest[digits.len()..].starts_with('_') {
            return Line::Conversation(digits.parse().unwrap_or(0));
        }
    }
    Line::Bark
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The speaker token of a row: its first `_` part, normalised.
pub fn speaker_token(name: &str) -> String {
    norm(name.split('_').next().unwrap_or(""))
}

/// The speaker folder of a file (`act5\qual-kehk\x.flac` -> "qualkehk"; `common\cain\x.flac` -> "cain"); "" for none.
pub fn speaker_folder(file: &str) -> String {
    let f = file.replace('\\', "/");
    let mut parts: Vec<&str> = f.split('/').collect();
    parts.pop();
    parts.last().map_or(String::new(), |d| norm(d))
}

/// How a key was found (for the link text).
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub key: String,
    pub how: &'static str,
}

/// The speaker keys and the `interact` flag of monstats `Id` `id` (case-insensitive); None when absent.
pub fn speaker_keys(t: &Tables, id: &str) -> Option<(Vec<Key>, bool)> {
    let ms = &t.monstats;
    let r = (0..ms.len()).find(|&r| ms.get(r, "Id").eq_ignore_ascii_case(id))?;
    let interact = ms.get(r, "interact") == "1";
    let name_str = ms.get(r, "NameStr");
    let shown = t.mon_names.0.get(name_str).map(String::as_str).unwrap_or("");
    let mut keys: Vec<Key> = Vec::new();
    let mut add = |k: String, how: &'static str| {
        if k.len() >= 3 && k != "dummy" && !keys.iter().any(|x| x.key == k) {
            keys.push(Key { key: k, how });
        }
    };
    add(norm(name_str), "monstats NameStr");
    add(norm(shown), "display name (monsters.json / npcs.json)");
    for n in [name_str, shown] {
        let words: Vec<&str> = n.split_whitespace().collect();
        if words.len() > 1 {
            add(norm(words[0]), "first word of the name");
        }
    }
    add(norm(ms.get(r, "Id").trim_end_matches(|c: char| c.is_ascii_digit())), "monstats Id without its number");
    Some((keys, interact))
}

/// Tokens of the rows the monster's own monsounds row names (`act1hire` -> {"rogue"}).
fn profile_tokens(t: &Tables, id: &str) -> HashSet<String> {
    let ms = &t.monstats;
    let mut out = HashSet::new();
    let Some(r) = (0..ms.len()).find(|&r| ms.get(r, "Id").eq_ignore_ascii_case(id)) else { return out };
    for col in ["MonSound", "UMonSound"] {
        let Some(m) = t.monsounds.find("Id", ms.get(r, col)) else { continue };
        for c in &t.monsounds.header {
            if crate::catalog::SOUND_COLUMNS.iter().any(|s| s.eq_ignore_ascii_case(c)) {
                let v = t.monsounds.get(m, c);
                if !v.is_empty() {
                    out.insert(speaker_token(v));
                }
            }
        }
    }
    out
}

/// The row label: the name without the speaker token and the HD suffix, `act<N>` as "Act N", `q<N>` as "quest N".
pub fn label(play: &str) -> String {
    let parts: Vec<&str> = play.split('_').skip(1).collect();
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        let low = p.to_ascii_lowercase();
        if low == "hd" {
            continue;
        }
        if let Some(d) = low.strip_prefix("hd").filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())) {
            out.push(d.to_owned());
            continue;
        }
        if let Some(d) = low.strip_prefix("act").filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())) {
            out.push(format!("Act {d}"));
            continue;
        }
        if let Some(d) = low.strip_prefix('q').filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())) {
            out.push(format!("quest {d}"));
            continue;
        }
        out.push(low);
    }
    if out.is_empty() { play.to_owned() } else { out.join(" ") }
}

/// One attributed row: (row index, class, matched key).
fn attributed(t: &Tables, id: &str) -> Vec<(usize, Line, Key)> {
    let Some((keys, interact)) = speaker_keys(t, id) else { return Vec::new() };
    let profile = profile_tokens(t, id);
    // tokens that have conversation lines (a hireling voice set has none)
    let talking: HashSet<String> = t.sound_rows.iter().filter(|r| npc_channel(&r.channel) && matches!(line(&r.name), Line::Conversation(_))).map(|r| speaker_token(&r.name)).collect();
    let mut out = Vec::new();
    for (i, r) in t.sound_rows.iter().enumerate() {
        let low = r.name.to_ascii_lowercase();
        if !npc_channel(&r.channel) || t.sound_variant_rows.contains(&low) || t.sound_linked.contains(&low) {
            continue;
        }
        let tok = speaker_token(&r.name);
        let dir = speaker_folder(&r.file);
        let Some(k) = keys.iter().find(|k| k.key == tok || (!dir.is_empty() && k.key == dir)) else { continue };
        let class = line(&r.name);
        let ok = match class {
            Line::Conversation(_) | Line::Greeting => interact,
            Line::Bark => interact || (k.how != "monstats Id without its number" && k.how != "first word of the name" && profile.contains(&k.key) && !talking.contains(&k.key)),
        };
        if ok {
            out.push((i, class, k.clone()));
        }
    }
    out
}

/// The speech groups of monstats `Id` `id`: one "Speech" group per act (conversation), then "Greeting", then "Bark";
/// empty when the NPC has no attributable voice rows.
pub fn speech_groups(t: &Tables, id: &str) -> Vec<SoundGroup> {
    let rows = attributed(t, id);
    if rows.is_empty() {
        return Vec::new();
    }
    let mut acts: Vec<u32> = rows.iter().filter_map(|(_, c, _)| if let Line::Conversation(a) = c { Some(*a) } else { None }).collect();
    acts.sort_unstable();
    acts.dedup();
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut group = |column: &'static str, trigger: String, rule: &str, pick: &dyn Fn(Line) -> bool, out: &mut Vec<SoundGroup>| {
        let mut entries: Vec<SoundEntry> = Vec::new();
        let mut sources: Vec<&str> = Vec::new();
        let mut how: Vec<String> = Vec::new();
        for (i, c, k) in &rows {
            if !pick(*c) {
                continue;
            }
            let r = &t.sound_rows[*i];
            let vs = variants(t, &r.name);
            if vs.is_empty() {
                continue;
            }
            sources.push(&r.name);
            let h = format!("'{}' ({})", k.key, k.how);
            if !how.contains(&h) {
                how.push(h);
            }
            for mut e in vs {
                if seen.insert(e.play.to_ascii_lowercase()) {
                    e.caption = t.npc_captions.get(&e.row.file).map(str::to_owned);
                    entries.push(e);
                }
            }
        }
        if entries.is_empty() {
            return;
        }
        out.push(SoundGroup {
            column,
            trigger,
            rule: rule.to_owned(),
            source: sources.join(", "),
            link: format!("sounds.txt NPC voice rows (vo/eax/dialog_*) whose speaker token or folder is {} (DATA)", how.join(", ")),
            entries,
        });
    };
    for a in acts {
        group(
            "Speech",
            format!("NPC speech: Act {a} conversation"),
            "Conversation lines (intro, gossip, quest lines): played when the player talks to the NPC; the original choice of line and the text scroll are not read here (UNRESOLVED). Text: vo.json where the audio file names one text.",
            &|c| c == Line::Conversation(a),
            &mut out,
        );
    }
    group(
        "Greeting",
        "NPC speech: greetings".to_owned(),
        "Greetings: played when the player starts talking to the NPC; which one plays when is not read here (UNRESOLVED).",
        &|c| c == Line::Greeting,
        &mut out,
    );
    group("Bark", "NPC speech: other lines".to_owned(), "Other voice lines of this speaker (mercenary commands and the like); trigger not read here (UNRESOLVED).", &|c| c == Line::Bark, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npc_line_classes_and_labels() {
        assert_eq!(line("warriv_act1_gossip_1"), Line::Conversation(1));
        assert_eq!(line("cain_act4_greeting"), Line::Greeting);
        assert_eq!(line("rogue_confirm_a_1"), Line::Bark);
        assert_eq!(speaker_token("qualkehk_act5_intro"), "qualkehk");
        assert_eq!(speaker_folder("act5\\qual-kehk\\x.flac"), "qualkehk");
        assert_eq!(speaker_folder("x.flac"), "");
        assert_eq!(label("warriv_act1_gossip_1_hd"), "Act 1 gossip 1");
        assert_eq!(label("akara_greeting_hd1"), "greeting 1");
        assert_eq!(label("cain_act1_q4_rescued_hero_hd"), "Act 1 quest 4 rescued hero");
    }

    /// Authored shape-only tables (no game text): one stem with one text, one with two `Id`s of the same text, one
    /// with two different texts, one `Id` without text, digits and line breaks.
    #[test]
    fn npc_caption_join_shape() {
        let strings = br#"[{"id":1,"Key":"A","enUS":"12First line\nnext","deDE":"14Erste"},{"id":2,"Key":"B","enUS":"Same"},{"id":3,"Key":"B2","enUS":"Same"},
            {"id":4,"Key":"C","enUS":"One"},{"id":5,"Key":"C2","enUS":"Two"},{"id":7,"Key":"D","enUS":"42"},
            {"id":8,"Key":"E","enUS":"3rd time","deDE":"Drittes Mal"},{"id":9,"Key":"F","enUS":"20 years","deDE":"20Jahre"},
            {"id":10,"Key":"G","enUS":"Hi","deDE":"Hallo"},{"id":11,"Key":"G2","enUS":"Hi","deDE":"Hallo"}]"#;
        let meta = br#"[{"Id":1,"AudioFileName":"Aaa_act1_intro.wav"},{"Id":2,"AudioFileName":"bbb.wav"},{"Id":3,"AudioFileName":"BBB.wav"},
            {"Id":4,"AudioFileName":"ccc.wav"},{"Id":5,"AudioFileName":"ccc.wav"},{"Id":6,"AudioFileName":"ddd.wav"},{"Id":7,"AudioFileName":""},
            {"Id":8,"AudioFileName":"eee.wav"},{"Id":9,"AudioFileName":"fff.wav"},
            {"Id":10,"Speaker":"Ann","AudioFileName":"ggg.wav"},{"Id":11,"Speaker":"Bob","AudioFileName":"ggg.wav"}]"#;
        let c = Captions::parse(strings, meta, "enUS").expect("parse");
        assert_eq!(c.get("act1\\aaa\\aaa_act1_intro.flac"), Some("First line next"), "control number (also in deDE) cut");
        assert_eq!(c.get("x/bbb.flac"), Some("Same"));
        assert_eq!(c.get("ccc.flac"), None);
        assert_eq!(c.ambiguous, vec!["ccc".to_owned(), "ggg".to_owned()], "two texts / two speakers");
        assert_eq!(c.get("ddd.flac"), None);
        assert_eq!(c.get("eee.flac"), Some("3rd time"), "digits only in this language: dialogue, kept");
        assert_eq!(c.get("fff.flac"), Some("20 years"), "digits before a space: dialogue, kept");
        assert_eq!(c.len(), 4);
        assert_eq!(control_digits("42"), 0);
        assert_eq!(control_digits("95\n..."), 2);
        assert_eq!(control_digits("\u{ff11}\u{5e74}"), 0, "full-width digit is text");
        assert!(Captions::load(&|p: &str| -> Result<Vec<u8>, String> { Err(format!("{p}: absent")) }, "enUS").error.is_some());
        let row = crate::sounds::SoundRow { name: "aaa_act1_gossip_1_hd".into(), file: "a.flac".into(), redirect: String::new(), local: true, group: 0, looped: false, channel: "vo/eax/dialog_hd".into() };
        let mut e = SoundEntry { play: row.name.clone(), row, caption: None };
        assert_eq!(pick_label(&e), "Act 1 gossip 1");
        assert_eq!(pick_tip("Trigger: x".into(), &e), "Trigger: x");
        e.caption = Some("I am a rather long line of text that goes on well past the drop-down width".into());
        assert_eq!(pick_label(&e), "Act 1 gossip 1: I am a rather long line of text that goes on well past...");
        assert!(e.caption.as_deref().is_some_and(|c| c.starts_with(caption_start(c).0)), "label text is the start of the tooltip text");
        assert!(pick_tip("Trigger: x".into(), &e).contains("\"I am a rather long line"));
        assert_eq!(pick_tip(String::new(), &e), "");
    }

    fn installed() -> &'static Tables {
        static DATA: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            d2r_assets::gamefiles::require();
            Tables::load(&crate::game_reader(std::path::PathBuf::new())).unwrap_or_else(|e| panic!("installed tables: {e}"))
        })
    }

    /// Every monstats row at once: speakers from data, no row under two speaker keys, no SD / HD duplicate, the
    /// bosses and the shared-profile rogues get nothing, unattributable rows listed.
    #[test]
    fn npc_installed_catalogue_one_speaker_per_row() {
        let t = installed();
        let mut owner: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
        let mut leaks = Vec::new();
        let mut per: std::collections::HashMap<String, Vec<SoundGroup>> = std::collections::HashMap::new();
        for r in 0..t.monstats.len() {
            let id = t.monstats.get(r, "Id").to_owned();
            if id.is_empty() {
                continue;
            }
            for (i, _, k) in attributed(t, &id) {
                if let Some(o) = owner.insert(i, k.key.clone()).filter(|o| *o != k.key) {
                    leaks.push(format!("{} under '{o}' and '{}' ({id})", t.sound_rows[i].name, k.key));
                }
            }
            let g = speech_groups(t, &id);
            if !g.is_empty() {
                per.insert(id.to_ascii_lowercase(), g);
            }
        }
        assert!(leaks.is_empty(), "cross-speaker rows: {leaks:?}");
        for (id, gs) in &per {
            let n: usize = gs.iter().map(|g| g.entries.len()).sum();
            eprintln!("npc130 {id}: {} groups, {n} lines: {:?}", gs.len(), gs.iter().map(|g| (g.trigger.as_str(), g.entries.len())).collect::<Vec<_>>());
            for g in gs {
                let mut seen = HashSet::new();
                for e in &g.entries {
                    assert!(seen.insert(label(&e.play)), "{id}: label {} twice in {}", label(&e.play), g.trigger);
                    assert!(e.row.channel.eq_ignore_ascii_case("vo/eax/dialog_hd"), "{id}: {} is not the HD row (SD / HD duplicate)", e.play);
                }
            }
        }
        let has = |id: &str, col: &str| per.get(id).is_some_and(|gs| gs.iter().any(|g| g.column == col));
        for (id, col) in [("akara", "Speech"), ("akara", "Greeting"), ("cain1", "Speech"), ("cain6", "Speech"), ("drehya", "Speech"), ("qual-kehk", "Speech"), ("izualghost", "Greeting"), ("ancientstatue1", "Speech"), ("nihlathak", "Bark"), ("roguehire", "Bark"), ("act3hire", "Bark"), ("warriv2", "Greeting")] {
            assert!(has(id, col), "{id}: no {col} group");
        }
        for id in ["izual", "uberizual", "nihlathakboss", "rogue1", "rogue2", "rogue3", "navi", "ancientbarb1", "malachai", "act2guard2", "act5pow", "andariel"] {
            assert!(!per.contains_key(id), "{id}: speech attributed");
        }
        let missing: Vec<&str> = t
            .sound_rows
            .iter()
            .enumerate()
            .filter(|(i, r)| npc_channel(&r.channel) && !owner.contains_key(i) && !t.sound_variant_rows.contains(&r.name.to_ascii_lowercase()) && !t.sound_linked.contains(&r.name.to_ascii_lowercase()) && !variants(t, &r.name).is_empty())
            .map(|(_, r)| r.name.as_str())
            .collect();
        eprintln!("npc130 unattributed NPC voice rows: {} {missing:?}", missing.len());
        // npc131 captions: read, joined by file, one text per pick; known lines carry their text
        assert!(t.npc_captions.error.is_none(), "captions: {:?}", t.npc_captions.error);
        let (mut with, mut without) = (0usize, Vec::new());
        for gs in per.values() {
            for e in gs.iter().flat_map(|g| &g.entries) {
                match &e.caption {
                    Some(c) => {
                        with += 1;
                        assert!(!c.is_empty() && !c.contains('\n'), "{}: caption {c:?}", e.play);
                        // the drop-down start and the tooltip show the same text
                        let (start, _) = caption_start(c);
                        assert!(c.starts_with(start) && pick_label(e).contains(start), "{}: label / caption differ", e.play);
                        assert!(pick_tip("Trigger: x".into(), e).contains(&format!("\"{c}\"")), "{}: tooltip lacks the caption", e.play);
                        if c.starts_with(|ch: char| ch.is_ascii_digit()) {
                            eprintln!("npc131 caption keeps leading digits (dialogue): {} {c:?}", e.play);
                        }
                    }
                    None => without.push(e.play.clone()),
                }
            }
        }
        eprintln!("npc131 captions: {} stems, {} ambiguous {:?}; picks with text {with}, without {} {without:?}", t.npc_captions.len(), t.npc_captions.ambiguous.len(), t.npc_captions.ambiguous, without.len());
        let cap = |id: &str, play: &str| per.get(id).and_then(|gs| gs.iter().flat_map(|g| &g.entries).find(|e| e.play.eq_ignore_ascii_case(play))).and_then(|e| e.caption.clone());
        assert!(cap("akara", "akara_act1_intro_hd").is_some_and(|c| c.starts_with("I am Akara")), "akara intro caption");
        assert!(cap("warriv1", "warriv_act1_intro_hd").is_some_and(|c| c.starts_with("Greetings, stranger")), "warriv intro caption");
        assert!(with > without.len() * 10, "most catalogue picks have their text");
        assert!(missing.iter().all(|n| ["angel", "guard", "narrator", "wussie", "hire", "hireable"].contains(&speaker_token(n).as_str())), "unexpected unattributed rows");
    }
}
