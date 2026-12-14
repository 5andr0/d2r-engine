use super::*;
use std::sync::Mutex;

/// Fixture of every released document version (rule 6: never edited).
const V1: &str = include_str!("../tests/fixtures/v1.json");
const V2_FIRST: &str = include_str!("../tests/fixtures/v2-first.json");

/// In-memory backend the test can still look into after the store took it.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<MemBackend>>);

impl Shared {
    fn with(name: &str, text: &str) -> Shared {
        let s = Shared::default();
        s.put(name, text);
        s
    }
    fn put(&self, name: &str, text: &str) {
        self.0.lock().unwrap().docs.insert(name.into(), text.into());
    }
    fn take(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().docs.remove(name)
    }
    fn doc(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().docs.get(name).cloned()
    }
    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.doc(name).expect(name)).unwrap()
    }
    fn refuse(&self, on: bool) {
        self.0.lock().unwrap().refuse = on;
    }
}

impl Backend for Shared {
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        self.0.lock().unwrap().read(name)
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.0.lock().unwrap().write(name, text)
    }
    fn describe(&self) -> String {
        "test memory".into()
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn viewer(b: &Shared) -> Store {
    Store::load(Box::new(b.clone()), no_env)
}

#[test]
fn every_fixture_version_loads() {
    let b = Shared::with(DOC, V1);
    let s = viewer(&b);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (24, 42));
    assert!(s.last_error.is_none());
    assert!(s.notes.iter().any(|n| n.contains("migrated from version 1 to 2")), "{:?}", s.notes);

    let b = Shared::with(DOC, V2_FIRST);
    let s = viewer(&b);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (80, 35));
    assert!(s.notes.is_empty() && s.last_error.is_none(), "{:?}", s.notes);
}

#[test]
fn missing_document_means_defaults_and_nothing_is_written_at_load() {
    let b = Shared::default();
    let s = viewer(&b);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (100, 100));
    assert!(b.doc(DOC).is_none());
}

#[test]
fn v1_is_rewritten_as_v2_on_save_and_kept_once_as_backup() {
    let b = Shared::with(DOC, V1);
    let mut s = viewer(&b);
    s.save().unwrap();
    assert_eq!(b.json(DOC), json!({"format": FORMAT, "version": 2, "options": {"audio.sound": 24, "audio.music": 42}}));
    assert_eq!(b.doc("options.v1.backup.json").as_deref(), Some(V1));
    // the backup is written once: a later save never replaces it
    b.put("options.v1.backup.json", "first backup");
    s.set(ids::SOUND, json!(10));
    s.save().unwrap();
    assert_eq!(b.doc("options.v1.backup.json").as_deref(), Some("first backup"));
    // the saved v2 document loads without a migration note
    let s2 = viewer(&b);
    assert_eq!(s2.get_i64(ids::SOUND), 10);
    assert!(s2.notes.is_empty(), "{:?}", s2.notes);
}

// A later version renames one option and removes another: the chain runs every step in order.
fn v2_to_v3(doc: &mut Map<String, Value>) {
    let o = doc.get_mut("options").and_then(Value::as_object_mut).unwrap();
    if let Some(v) = o.remove("video.old_name") {
        o.insert("video.new_name".into(), v);
    }
    o.remove("video.gone");
}

fn v3_defs() -> Vec<Def> {
    let mut d = viewer_defs();
    d.push(Def { id: "video.new_name", kind: Kind::Word(&["low", "high"]), default: json!("low"), env: None });
    d
}

fn v3_steps() -> Vec<Step> {
    vec![Step { from: 1, apply: v1_to_v2 }, Step { from: 2, apply: v2_to_v3 }]
}

#[test]
fn chain_migrates_a_v1_file_with_a_renamed_and_a_removed_option() {
    // a v1 (flat) document that already had the later-renamed and later-removed options
    let v1 = r#"{"sound": 7, "music": 8, "video.old_name": "high", "video.gone": true, "version": 1}"#;
    let b = Shared::with(DOC, v1);
    let mut s = Store::load_with(Box::new(b.clone()), DOC, v3_defs(), v3_steps(), 3, no_env);
    assert_eq!(s.get_i64(ids::SOUND), 7);
    assert_eq!(s.get_i64(ids::MUSIC), 8);
    assert_eq!(s.get("video.new_name"), json!("high"));
    assert_eq!(s.get("video.gone"), Value::Null);
    s.save().unwrap();
    let doc = b.json(DOC);
    assert_eq!(doc["version"], json!(3));
    assert_eq!(doc["options"], json!({"audio.sound": 7, "audio.music": 8, "video.new_name": "high"}));
    assert_eq!(b.doc("options.v1.backup.json").as_deref(), Some(v1));
}

#[test]
fn damaged_values_fall_back_to_their_default_with_one_note_each() {
    let doc = r#"{"format": "d2rvs-options", "version": 2, "options": {"audio.sound": "loud", "audio.music": 250}}"#;
    let b = Shared::with(DOC, doc);
    let s = viewer(&b);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (100, 100));
    assert_eq!(s.notes.len(), 2, "{:?}", s.notes);
    assert!(s.last_error.is_none());
    // one damaged option does not touch a good one
    let b = Shared::with(DOC, r#"{"format": "d2rvs-options", "version": 2, "options": {"audio.sound": 3.5, "audio.music": 20}}"#);
    let s = viewer(&b);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (100, 20));
}

#[test]
fn unknown_options_and_keys_survive_a_round_trip() {
    let doc = r#"{"format": "d2rvs-options", "version": 2, "note": {"by": "hand"},
        "options": {"audio.sound": 50, "hud.future": [1, 2, {"x": "y"}], "retired.thing": null}}"#;
    let b = Shared::with(DOC, doc);
    let mut s = viewer(&b);
    assert_eq!(s.get("hud.future"), json!([1, 2, {"x": "y"}]));
    s.set(ids::MUSIC, json!(60));
    s.save().unwrap();
    let out = b.json(DOC);
    assert_eq!(out["note"], json!({"by": "hand"}));
    assert_eq!(out["options"], json!({"audio.sound": 50, "audio.music": 60, "hud.future": [1, 2, {"x": "y"}], "retired.thing": null}));
}

#[test]
fn newer_version_loads_what_is_known_and_keeps_its_version_and_keys() {
    let doc = r#"{"format": "d2rvs-options", "version": 7, "options": {"audio.sound": 33, "audio.v7only": "x"}, "v7block": 1}"#;
    let b = Shared::with(DOC, doc);
    let mut s = viewer(&b);
    assert_eq!(s.get_i64(ids::SOUND), 33);
    assert!(s.last_error.is_none());
    s.set(ids::MUSIC, json!(1));
    s.save().unwrap();
    let out = b.json(DOC);
    assert_eq!(out["version"], json!(7));
    assert_eq!(out["v7block"], json!(1));
    assert_eq!(out["options"]["audio.v7only"], json!("x"));
    assert_eq!(out["options"]["audio.music"], json!(1));
    assert!(b.doc("options.v7.backup.json").is_none());
}

#[test]
fn non_json_document_means_defaults_the_text_kept_and_one_line() {
    for bad in ["{ \"format\": \"d2rvs-options\", ", "[1, 2]", "\u{0}\u{1}garbage"] {
        let b = Shared::with(DOC, bad);
        let mut s = viewer(&b);
        assert_eq!(s.get_i64(ids::SOUND), 100);
        let e = s.last_error.clone().expect("one line");
        assert!(!e.contains('\n') && e.contains("options.broken.json"), "{e}");
        assert_eq!(b.doc("options.broken.json").as_deref(), Some(bad));
        // the next save writes a fresh document
        s.set(ids::SOUND, json!(5));
        s.save().unwrap();
        assert_eq!(b.json(DOC)["options"], json!({"audio.sound": 5}));
    }
}

#[test]
fn only_values_that_differ_from_the_default_are_written() {
    let b = Shared::default();
    let mut s = viewer(&b);
    s.set(ids::SOUND, json!(100));
    s.set(ids::MUSIC, json!(40));
    s.save().unwrap();
    assert_eq!(b.json(DOC)["options"], json!({"audio.music": 40}));
    s.set_default(ids::MUSIC);
    s.save().unwrap();
    assert_eq!(b.json(DOC)["options"], json!({}));
}

#[test]
fn precedence_default_then_document_then_env_and_env_is_never_written() {
    let b = Shared::with(DOC, V2_FIRST); // sound 80, music 35
    let env = |k: &str| match k {
        "D2R_SOUND_VOLUME" => Some("12".to_string()),
        "D2R_MUSIC_VOLUME" => Some("loud".to_string()), // invalid: ignored with a note
        _ => None,
    };
    let mut s = Store::load(Box::new(b.clone()), env);
    assert_eq!(s.get_i64(ids::SOUND), 12);
    assert!(s.is_env_override(ids::SOUND));
    assert_eq!(s.get_i64(ids::MUSIC), 35);
    assert_eq!(s.notes.len(), 1, "{:?}", s.notes);
    s.set(ids::MUSIC, json!(36));
    s.save().unwrap();
    assert_eq!(b.json(DOC)["options"], json!({"audio.sound": 80, "audio.music": 36}));
    // a change in the window replaces the env value for the run, and is then saved
    assert!(s.set(ids::SOUND, json!(13)));
    assert!(!s.is_env_override(ids::SOUND));
    s.save().unwrap();
    assert_eq!(b.json(DOC)["options"]["audio.sound"], json!(13));
}

#[test]
fn reload_reads_the_document_into_ram_and_reports_changes() {
    let b = Shared::with(DOC, V2_FIRST);
    let mut s = viewer(&b);
    let mut seen = s.generation();
    b.put(DOC, r#"{"format": "d2rvs-options", "version": 2, "options": {"audio.sound": 81, "audio.music": 35}}"#);
    // nothing reads the document until Reload config
    assert_eq!(s.get_i64(ids::SOUND), 80);
    s.reload().unwrap();
    assert_eq!(s.get_i64(ids::SOUND), 81);
    assert_eq!(s.changes_since(&mut seen), vec![ids::SOUND.to_string()]);
    assert!(s.changes_since(&mut seen).is_empty());
    // a broken document keeps the values in use
    b.put(DOC, "not json");
    let e = s.reload().unwrap_err();
    assert!(e.contains("kept") && s.last_error.is_some());
    assert_eq!(s.get_i64(ids::SOUND), 81);
    // a deleted document means defaults
    b.take(DOC);
    s.reload().unwrap();
    assert_eq!(s.get_i64(ids::SOUND), 100);
}

#[test]
fn readers_work_with_the_document_deleted() {
    let b = Shared::with(DOC, V2_FIRST);
    let s = viewer(&b);
    b.take(DOC);
    assert_eq!((s.get_i64(ids::SOUND), s.get_i64(ids::MUSIC)), (80, 35));
}

#[test]
fn failed_write_keeps_ram_and_sets_one_line() {
    let b = Shared::with(DOC, V2_FIRST);
    let mut s = viewer(&b);
    s.set(ids::SOUND, json!(1));
    b.refuse(true);
    assert!(s.save().is_err());
    assert!(s.last_error.as_deref().is_some_and(|e| !e.contains('\n')));
    assert_eq!(s.get_i64(ids::SOUND), 1);
    assert_eq!(b.doc(DOC).as_deref(), Some(V2_FIRST));
    b.refuse(false);
    s.save().unwrap();
    assert!(s.last_error.is_none());
}

#[test]
fn edit_snapshot_restore_and_change_notes() {
    let b = Shared::default();
    let mut s = viewer(&b);
    let mut seen = 0;
    let snap = s.snapshot();
    assert!(s.set(ids::SOUND, json!(10)));
    assert!(!s.set(ids::SOUND, json!(10)), "same value is no change");
    assert!(!s.set(ids::SOUND, json!(101)), "out of range refused");
    assert!(!s.set("no.such", json!(1)));
    assert_eq!(s.changes_since(&mut seen), vec![ids::SOUND.to_string()]);
    s.restore(&snap);
    assert_eq!(s.get_i64(ids::SOUND), 100);
    assert_eq!(s.changes_since(&mut seen), vec![ids::SOUND.to_string()]);
}

#[test]
fn every_option_has_a_valid_default_and_no_retired_id() {
    let defs = viewer_defs();
    for d in &defs {
        assert!(check(d.kind, &d.default).is_some(), "{}", d.id);
        assert!(!RETIRED.contains(&d.id), "{} is retired", d.id);
        assert_eq!(defs.iter().filter(|e| e.id == d.id).count(), 1, "{} twice", d.id);
    }
    // the chain covers every version below the current one
    for v in 1..CURRENT {
        assert!(STEPS.iter().any(|s| s.from == v), "no step from {v}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_backend_atomic_write_read_and_carry_over() {
    use file::FileBackend;
    let root = std::env::temp_dir().join(format!("d2r-options-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let old = root.join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("options1192.json"), V1).unwrap();
    std::fs::write(old.join("keybindings1192.json"), "{}").unwrap();
    let mut fb = FileBackend::new(root.join("home").join(".d2rvs"));
    assert_eq!(fb.read(DOC).unwrap(), None);
    assert_eq!(fb.carry_over_from(&old).len(), 2);
    assert_eq!(fb.read(DOC).unwrap().as_deref(), Some(V1));
    assert!(old.join("options1192.json").exists(), "old file stays");
    // once only: an existing new document is never replaced
    std::fs::write(old.join("options1192.json"), "changed").unwrap();
    assert!(fb.carry_over_from(&old).is_empty());
    let mut s = Store::load(Box::new(fb.clone()), no_env);
    assert_eq!(s.get_i64(ids::SOUND), 24);
    s.set(ids::SOUND, json!(25));
    s.save().unwrap();
    assert!(!fb.path("options.json.tmp").exists());
    assert_eq!(fb.read("options.v1.backup.json").unwrap().as_deref(), Some(V1));
    fb.write(DOC, "x").unwrap();
    assert_eq!(fb.read(DOC).unwrap().as_deref(), Some("x"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Another document (the key bindings) is held in RAM once read or written: a write that the storage
/// refuses still serves the new text, and a change made to the storage behind the store's back shows only after
/// Reload config (a missing document too).
#[test]
fn other_documents_are_held_in_ram_between_reloads() {
    const KEYS: &str = "keys-test.json";
    let b = Shared::with(KEYS, "disk 1");
    let mut s = viewer(&b);
    assert_eq!(s.held_doc(KEYS).unwrap().as_deref(), Some("disk 1"));
    b.put(KEYS, "disk 2");
    assert_eq!(s.held_doc(KEYS).unwrap().as_deref(), Some("disk 1"), "held until Reload config");
    assert_eq!(s.read_doc(KEYS).unwrap().as_deref(), Some("disk 2"), "read_doc reads the storage");
    assert_eq!(s.reload_doc(KEYS).unwrap().as_deref(), Some("disk 2"));
    assert_eq!(s.held_doc(KEYS).unwrap().as_deref(), Some("disk 2"));

    s.write_doc(KEYS, "applied").unwrap();
    assert_eq!(b.doc(KEYS).as_deref(), Some("applied"));
    b.refuse(true);
    assert!(s.write_doc(KEYS, "in RAM only").is_err());
    assert_eq!(s.held_doc(KEYS).unwrap().as_deref(), Some("in RAM only"), "a failed write keeps the RAM text");
    assert_eq!(b.doc(KEYS).as_deref(), Some("applied"));
    b.refuse(false);

    assert_eq!(s.held_doc("absent.json").unwrap(), None);
    b.put("absent.json", "later");
    assert_eq!(s.held_doc("absent.json").unwrap(), None, "a missing document is held as missing");
    assert_eq!(s.reload_doc("absent.json").unwrap().as_deref(), Some("later"));
    assert_eq!(b.take(KEYS).as_deref(), Some("applied"));
    assert_eq!(s.reload_doc(KEYS).unwrap(), None, "a document removed from the storage reloads as missing");
    assert_eq!(s.held_doc(KEYS).unwrap(), None);
}
