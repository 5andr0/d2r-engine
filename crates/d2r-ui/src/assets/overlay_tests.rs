use super::*;
use crate::options::{GAME_GAMEPLAY, GAME_VIDEO, GAMEPLAY, SETTINGS, VIDEO, VIEWER};
use serde_json::json;

#[test]
fn rejects_malformed_fields_and_crossed_button_actions() {
    for (name, key, value) in [
        ("Dial", "style", Value::Null),
        ("Dial", "rect", json!(false)),
        ("Dial", "filename", json!(" ")),
        ("Dial", "tooltipString", json!(["@Test", 4])),
        (
            "CancelButton",
            "onClickMessage",
            json!("OptionsPanelMessage:AcceptChanges"),
        ),
        ("AcceptButton", "onClickMessage", json!("unrecognized")),
    ] {
        let mut overlay = json!({"name":name, "fields":{}, "importFields":[key]});
        let donor = json!({"fields":{(key):value}});
        let error = import_widget_fields(&mut overlay, Some(&donor), &Value::Null).unwrap_err();
        assert!(error.contains(&format!("{name}.{key}")), "{error}");
    }
    assert!(valid_import("Dial", "tooltipString", &json!(["@First", "@Second"])));
    assert!(valid_import("Dial", "rect", &json!("$Area")));
}

#[test]
fn missing_and_unparseable_inputs_report_once_per_cached_layout() {
    struct Broken;
    impl Files for Broken {
        fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
            if rel == format!("{LAYOUTS}{GAME_VIDEO}") {
                Ok(b"{".to_vec())
            } else {
                Err(format!("{rel}: unavailable"))
            }
        }
    }
    let mut assets = Assets::synthetic(Profile::default(), vec![], HashMap::new());
    assets.files = Box::new(Broken);
    for page in [VIEWER, VIDEO, GAMEPLAY, SETTINGS] {
        let failed = assets.layout(page);
        assert!(failed.is_null(), "{page}");
        assert!(Arc::ptr_eq(&failed, &assets.layout(page)));
    }
    let missing = assets.missing.borrow();
    for file in [
        GAME_VIDEO,
        GAME_GAMEPLAY,
        "settingspanelhd.json",
        "gammacalibrationpanelhd.json",
        "colorblindcalibrationpanelhd.json",
        VIEWER,
        VIDEO,
        GAMEPLAY,
        SETTINGS,
    ] {
        let prefix = format!("layout {file}:");
        assert_eq!(
            missing.iter().filter(|m| m.starts_with(&prefix)).count(),
            1,
            "{file}: {missing:?}"
        );
    }
    assert!(
        missing
            .iter()
            .any(|m| m.contains(GAME_VIDEO) && m.contains("layout json"))
    );
}

#[test]
fn rejects_unusable_tab_geometry_without_freezing_profile_values() {
    let mut assets = Assets::synthetic(Profile::default(), vec![], HashMap::new());
    let text = r#"{"name":"OptionsTabs","fields":{},"importFields":["tabSize"]}"#;
    for size in [json!({"x":1}), json!([1, 0]), json!("$Unknown")] {
        assets.insert_layout("settingspanelhd.json", json!({"fields":{"tabSize":size}}));
        assert!(
            assets
                .own_layout(SETTINGS, text)
                .unwrap_err()
                .contains("OptionsTabs.tabSize")
        );
    }
    assets.profile.vars.insert("TabArea".into(), json!([1, 2]));
    assets.insert_layout("settingspanelhd.json", json!({"fields":{"tabSize":"$TabArea"}}));
    let overlay = assets.own_layout(SETTINGS, text).unwrap();
    assert_eq!(overlay["fields"]["tabSize"], "$TabArea");
    assets.apply_lv(json!({"TabArea":{"x":3,"y":4}}));
    let fields = jsonc::fields(&overlay, &assets.profile, "OptionsTabs").unwrap();
    assert_eq!(jsonc::xy_of(fields.get("tabSize")), [3., 4.]);
}
