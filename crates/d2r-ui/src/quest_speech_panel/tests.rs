//! Quest dialogue replay CPU tests.
//! - `installed_*`: the original layout, `vo.json`, `metadata-audio-vo.json`, `sounds.txt` and the voice files read
//!   from the local game (GameFiles or CASC, `D2R_GAME`); skipped with a note without game files.
//! - the others: authored fixtures for the pure logic.
use super::*;
use crate::jsonc::parse;

fn profile() -> Profile {
    Profile::from_value(parse(r#"{ "Rect": { "x": 10, "y": 100, "width": 300, "height": 120 }, "Size": 20,
        "White": { "r": 240, "g": 240, "b": 240, "a": 255 } }"#).unwrap())
}

/// Synthetic panel of the installed file's shape (numbers are authored).
const PANEL: &str = r#"{
    "type": "QuestLogSpeechPanel", "name": "QuestLogSpeechPanel", "fields": { "fitToParent": true },
    "children": [
        { "type": "ClickCatcherWidget", "name": "SpeechClickCatcher", "fields": { "fitToParent": true } },
        { "type": "Widget", "name": "ScrollingSpeechParent", "fields": { "rect": "$Rect" }, "children": [
            { "type": "ScrollingSpeechWidget", "name": "ScrollSpeechWidget",
              "fields": { "fitToParent": true, "onSpeechOverMessage": "Done", "scrollRate": -0.5 },
              "children": [ { "type": "TextBoxWidget", "name": "ScrollingText", "fields": { "rect": { "x": 0, "y": 90, "width": 300, "height": 900 },
                  "style": { "fontFace": "Formal", "pointSize": "$Size", "alignment": { "h": "left" }, "fontColor": "$White" } } } ] },
            { "type": "ImageWidget", "name": "ScrollBarBackground", "fields": { "rect": { "x": 0, "y": 7 }, "anchor": { "x": 1.0 } }, "children": [
                { "type": "ScrollControllerWidget", "name": "ScrollController", "fields": { "rect": { "x": 1, "y": 2, "width": 20, "height": 150 },
                  "upArrowFilepath": "Up", "downArrowFilepath": "Down", "barFilepath": "Bar", "wheelScrollAmount": 11, "buttonScrollAmount": 22 } } ] } ] }
    ]
}"#;

#[test]
fn synthetic_layout_reads_the_installed_widgets() {
    let l = QuestSpeechLayout::from_tree(&parse(PANEL).unwrap(), &profile()).unwrap();
    assert_eq!(l.parent, LRect { x: 10., y: 100., w: 300., h: 120. });
    assert_eq!((l.text_y, l.text_w, l.style.size, l.scroll_rate), (90., 300., 20., -0.5));
    assert_eq!(l.finished_message, "Done");
    // ScrollBarBackground (0, 7) + ScrollController (1, 2), from the view's right edge
    assert_eq!(l.controller, LRect { x: 1., y: 9., w: 20., h: 150. });
    assert_eq!((l.parts.up.as_str(), l.parts.down.as_str(), l.parts.thumb.as_str()), ("Up", "Down", "Bar"));
    assert_eq!((l.parts.wheel_amount, l.parts.button_amount), (11., 22.));
    let (view, bar) = rects(&l, [100., 50.], 0.5);
    assert_eq!(view, Rect::new(105., 100., 150., 60.));
    assert_eq!(bar, Rect::new(255.5, 104.5, 10., 75.));
    assert!(QuestSpeechLayout::from_tree(&parse(&PANEL.replace("QuestLogSpeechPanel\", \"name", "Other\", \"name")).unwrap(), &profile()).is_err());
    assert!(QuestSpeechLayout::from_tree(&parse(&PANEL.replace("\"ScrollController\"", "\"Other\"")).unwrap(), &profile()).is_err());
}

#[test]
fn line_rate_follows_the_classic_control_number() {
    assert_eq!(line_rate("43Seek the Den of Evil"), (43, "Seek the Den of Evil"));
    assert_eq!(line_rate("72\nOh!"), (72, "\nOh!"));
    // a number followed by a space is text, not a rate; no number: the default 8
    assert_eq!(line_rate("5 left"), (8, "5 left"));
    assert_eq!(line_rate("Hello"), (8, "Hello"));
    assert_eq!(line_rate("0Zero"), (8, "0Zero"));
    assert_eq!(QuestSpeech::new("K", "36Text \n").text, "Text");
}

#[test]
fn auto_offset_is_the_classic_tick_rule_in_layout_units() {
    // 1 s at rate 8 and |scrollRate| 0.6: 250 ticks x 8 x 0.6 / 250 = 4.8 units
    assert!((auto_offset(1000, 8, -0.6) - 4.8).abs() < 1e-4);
    // the classic 4 ms tick: 3 ms does not move yet
    assert_eq!(auto_offset(3, 50, -0.6), 0.);
    // classic px: rate 1024 at |scrollRate| 250/1024 moves 1 px per 4 ms tick
    assert!((auto_offset(4, 1024, -250. / 1024.) - 1.).abs() < 1e-4);
    let ms = auto_ms(500., 43, -0.6);
    assert!(auto_offset(ms, 43, -0.6) >= 500. && auto_offset(ms - 4, 43, -0.6) < 500.);
    assert_eq!(auto_ms(1., 0, -0.6), u64::MAX);
}

fn installed() -> (Assets, crate::assets::GameReader) {
    use crate::assets::GameReader;
    let reader = || GameReader::new().unwrap_or_else(|e| panic!("the installed game files: {e}"));
    let assets = Assets::load(Box::new(reader())).unwrap_or_else(|e| panic!("installed UI assets: {e}"));
    (assets, reader())
}

#[test]
fn installed_layout_values() {
    let (assets, _) = installed();
    let l = QuestSpeechLayout::load(&assets).unwrap();
    assert_eq!(l.parent, LRect { x: 198., y: 1015., w: 770., h: 254. });
    assert_eq!((l.text_y, l.text_w, l.style.size, l.scroll_rate), (205., 770., 26., -0.6));
    assert_eq!(l.style.color, [240. / 255., 240. / 255., 240. / 255., 1.]);
    assert_eq!(l.finished_message, "QuestLogPanelMessage:DialogueFinished");
    assert_eq!(l.controller, LRect { x: 0., y: 20., w: 26., h: 332. });
    assert_eq!((l.parts.wheel_amount, l.parts.button_amount), (50., 100.));
    for sheet in [l.parts.up.as_str(), l.parts.down.as_str(), l.parts.thumb.as_str()] {
        assert!(assets.sheet(sheet).is_some(), "installed sprite {sheet}");
    }
}

/// FLAC STREAMINFO duration in seconds.
fn flac_seconds(b: &[u8]) -> Option<f64> {
    if b.get(..4)? != b"fLaC" {
        return None;
    }
    let si = b.get(8..8 + 34)?;
    let x = u64::from_be_bytes(si[10..18].try_into().ok()?);
    let rate = x >> 44;
    let total = x & ((1 << 36) - 1);
    (rate > 0).then(|| total as f64 / rate as f64)
}

/// The evidence check of the module's automatic scroll: for each quest speech key with one installed voice file,
/// the scroll that moves the whole wrapped text out of the view top ends with the voice.
#[test]
fn installed_scroll_end_matches_the_voice() {
    use crate::assets::Files;
    use crate::quest_log_panel::progress::STATE_TABLES;
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    use std::collections::HashMap;
    let (assets, reader) = installed();
    let json = |p: &str| -> Vec<Value> {
        let raw = reader.read(p).unwrap();
        serde_json::from_str(String::from_utf8_lossy(&raw).trim_start_matches('\u{feff}')).unwrap()
    };
    let vo = json("data/local/lng/strings/vo.json");
    let meta = json("data/local/lng/strings/metadata/metadata-audio-vo.json");
    let sounds = String::from_utf8_lossy(&reader.read("data/global/excel/sounds.txt").unwrap()).into_owned();
    let stem = |f: &str| {
        let n = f.rsplit(['\\', '/']).next().unwrap_or(f);
        n.rsplit_once('.').map_or(n, |(s, _)| s).to_ascii_lowercase()
    };
    let mut hd: HashMap<String, Vec<String>> = HashMap::new();
    for row in sounds.lines().skip(1) {
        let c: Vec<&str> = row.split('\t').collect();
        if c.len() > 4 && c[3] == "vo/eax/dialog_hd" {
            hd.entry(stem(c[4])).or_default().push(c[4].replace('\\', "/"));
        }
    }
    let file_of: HashMap<i64, String> = meta.iter().filter_map(|m| Some((m.get("Id")?.as_i64()?, m.get("AudioFileName")?.as_str()?.to_string()))).collect();
    let by_key: HashMap<&str, &Value> = vo.iter().filter_map(|e| Some((e.get("Key")?.as_str()?, e))).collect();
    let mut keys: Vec<&str> = STATE_TABLES.iter().flat_map(|t| t.speech[1..].iter().copied()).filter(|k| !k.starts_with("qst")).collect();
    keys.sort_unstable();
    keys.dedup();

    let l = QuestSpeechLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let input = Input::default();
    let (asc, desc) = fonts.metrics(l.style.face, 100.);
    eprintln!("quest speech font {:?}: ascent {asc:.2} descent {desc:.2} per 100 px em", l.style.face);
    let ui = Ui::new(&assets, &mut fonts, &input, &mut state, 1920, 1080);
    let st = l.style.align(l.style.h, VAlign::Top);
    let mut ratios = Vec::new();
    let mut table = String::new();
    for key in keys {
        let Some(e) = by_key.get(key) else { continue };
        let (Some(raw), Some(id)) = (e.get("enUS").and_then(Value::as_str), e.get("id").and_then(Value::as_i64)) else { continue };
        let Some(file) = file_of.get(&id) else { continue };
        let Some([path]) = hd.get(&stem(file)).map(Vec::as_slice) else { continue };
        let Ok(bytes) = reader.read(&format!("data/local/sfx/{path}")) else { continue };
        let Some(voice_s) = flac_seconds(&bytes) else { continue };
        let speech = QuestSpeech::new(key, raw);
        let lines = wrap(&ui, &speech.text, &st, ui.px(l.text_w)).len();
        let ms = auto_ms(run_distance(&l, lines), speech.rate, l.scroll_rate);
        let ratio = ms as f64 / 1000. / voice_s;
        table.push_str(&format!("{key:28} rate {:3} lines {lines:2} scroll {:6.2} s voice {voice_s:6.2} s ratio {ratio:.3}\n", speech.rate, ms as f64 / 1000.));
        ratios.push(ratio);
    }
    eprintln!("{table}");
    assert!(ratios.len() >= 40, "quest speech lines with a voice: {}", ratios.len());
    ratios.sort_by(f64::total_cmp);
    let median = ratios[ratios.len() / 2];
    let (p10, p90) = (ratios[ratios.len() / 10], ratios[ratios.len() * 9 / 10]);
    eprintln!("quest speech scroll / voice: n {} median {median:.3} p10 {p10:.3} p90 {p90:.3}", ratios.len());
    assert!((0.85..=1.1).contains(&median) && p10 > 0.75 && p90 < 1.15, "scroll / voice median {median:.3} p10 {p10:.3} p90 {p90:.3}");
}

/// Installed: the draw starts with the text at its lead-in, runs to its end and reports the finish.
#[test]
fn installed_draw_scrolls_and_finishes() {
    use crate::text::Fonts;
    use crate::ui::{Input, UiState};
    let (assets, _) = installed();
    let l = QuestSpeechLayout::load(&assets).unwrap();
    let mut fonts = Fonts::new(&assets).unwrap();
    let mut state = UiState::default();
    let input = Input::default();
    let mut speech = QuestSpeech::new("A1Q3SuccessfulCharsi", "72Oh! Thanks so much for returning the Horadric Malus! I'll make something great for you.");
    let mut frame = |state: &mut UiState, speech: &mut QuestSpeech, ms: u64| {
        let mut ui = Ui::new(&assets, &mut fonts, &input, state, 1920, 1080);
        let s = ui.scale;
        draw(&mut ui, &l, [0., 0.], s, speech, ms)
    };
    let start = frame(&mut state, &mut speech, 0);
    assert_eq!((start.offset, start.finished), (0., false));
    let mid = frame(&mut state, &mut speech, 2000);
    assert!((mid.offset - auto_offset(2000, 72, -0.6)).abs() < 1e-3);
    assert!(!mid.finished);
    let end = frame(&mut state, &mut speech, 60_000);
    assert!(end.finished);
    assert_eq!(speech.manual, 0.);
}

/// Evidence export (panels): `PANELS_EXPORT=<dir>` writes the installed quest icon helper sprites that no
/// layout names (`questicons/questgem`, `goldframe`, `done`, `questcomplete/quest_complete`) as raw `.sprite` files.
#[test]
fn installed_quest_icon_helper_sprites_export() {
    let Some(dir) = std::env::var_os("PANELS_EXPORT").map(std::path::PathBuf::from) else { return };
    use crate::assets::{Files, GameReader};
    let reader = GameReader::new().expect("the installed game files");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["questicons/questgem", "questicons/goldframe", "questicons/done", "questicons/questcomplete/quest_complete"] {
        let bytes = reader.read(&format!("data/hd/global/ui/{name}.sprite")).expect(name);
        std::fs::write(dir.join(format!("{}.sprite", name.replace('/', "_"))), &bytes).unwrap();
        eprintln!("exported {name}: {} bytes", bytes.len());
    }
}
