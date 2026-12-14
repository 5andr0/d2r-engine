//! Integration tests for `d2r-assets::mod_hooks`.

use std::sync::Arc;

use d2r_assets::mod_hooks::{
    apply_asset_hooks_with, parse_json_with_hooks, parse_tsv_with_hooks,
};
use d2r_mod::{
    AssetParseJson, AssetReadRaw, HookFlow, HookRegistry, Phase, TableParseTsv,
};

#[test]
fn asset_hooks_zero_overhead_when_empty() {
    let hooks = HookRegistry::new();
    let raw = b"name\tcode\tmindam\tmaxdam\r\nHand Axe\thax\t3\t6\r\n".to_vec();
    let (out, modified) =
        apply_asset_hooks_with(&hooks, "data/global/excel/weapons.txt", raw.clone());
    assert!(!modified);
    assert_eq!(out, raw);
}

#[test]
fn asset_hooks_chain_raw_and_tsv_on_excel_tables() {
    let hooks = HookRegistry::new();
    hooks.register::<AssetReadRaw, _>("raw-mod", Phase::Before, 0, |payload| {
        if payload.path.ends_with("weapons.txt") {
            let text = String::from_utf8(payload.bytes.clone()).unwrap();
            payload.bytes = text.replace("Hand Axe", "Iron Hand Axe").into_bytes();
        }
        HookFlow::Continue
    });
    hooks.register::<TableParseTsv, _>("table-mod", Phase::After, 0, |payload| {
        if payload.table_name == "weapons" {
            if let Some(row) = payload.table.find_row_index("code", "hax") {
                payload.table.set_cell(row, "maxdam", "18");
            }
        }
        HookFlow::Continue
    });

    let raw = b"name\tcode\tmindam\tmaxdam\r\nHand Axe\thax\t3\t6\r\n".to_vec();
    let (out, modified) = apply_asset_hooks_with(&hooks, "data/global/excel/weapons.txt", raw);
    assert!(modified);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("Iron Hand Axe\thax\t3\t18"), "got: {text}");
}

#[test]
fn asset_hooks_modify_json_config_files_and_guard_reentrancy() {
    let hooks = Arc::new(HookRegistry::new());
    let hooks_nested = Arc::clone(&hooks);
    hooks.register::<AssetParseJson, _>("json-mod", Phase::Before, 0, move |payload| {
        if payload.path.ends_with("layout.json") {
            // Nested call while already inside an asset hook must bypass hooks cleanly
            let (nested, nested_mod) = apply_asset_hooks_with(
                &hooks_nested,
                "data/global/ui/layouts/layout.json",
                br#"{"scale": 1.0}"#.to_vec(),
            );
            assert!(!nested_mod);
            assert_eq!(nested, br#"{"scale": 1.0}"#);

            payload.value["scale"] = serde_json::json!(1.25);
        }
        HookFlow::Continue
    });

    let raw = br#"{"scale": 1.0}"#.to_vec();
    let (out, modified) =
        apply_asset_hooks_with(&hooks, "data/global/ui/layouts/layout.json", raw);
    assert!(modified);
    let parsed: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(parsed["scale"], serde_json::json!(1.25));

    // Also verify direct typed helpers
    let direct_json =
        parse_json_with_hooks(&hooks, "data/global/ui/layouts/layout.json", br#"{"scale": 1.0}"#)
            .unwrap();
    assert_eq!(direct_json["scale"], serde_json::json!(1.25));

    hooks.register::<TableParseTsv, _>("tsv-helper-mod", Phase::Before, 0, |p| {
        if let Some(row) = p.table.find_row_index("code", "hax") {
            p.table.set_cell(row, "mindam", "5");
        }
        HookFlow::Continue
    });
    let table = parse_tsv_with_hooks(
        &hooks,
        "data/global/excel/weapons.txt",
        b"name\tcode\tmindam\r\nHand Axe\thax\t3\r\n",
    )
    .unwrap();
    assert_eq!(table.get_cell(0, "mindam"), Some("5"));
}
