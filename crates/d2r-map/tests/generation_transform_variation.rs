//! TransformVariation placement on stock data: the graveyard preset
//! (lvlprest def 108, `act1/graveyard/gravey.json`) has 66 walkway entities without a
//! `TransformDefinitionComponent`; they are placed by their
//! `TransformVariationDefinitionComponent`. Reads the extraction under `D2R_ROOT` (default: the
//! repo root); skips if absent.
use d2r_map::generation::assembly::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

const GRAVEY: &str = "data/hd/env/preset/act1/graveyard/gravey.json";

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

/// TEST-ONLY source (not a draw-source policy): word 0 for every model pick, the minimum
/// rotation for every transform pick; records the call order.
#[derive(Default)]
struct MinPick {
    log: Vec<String>,
}
impl VariationDrawSource for MinPick {
    fn label(&self) -> &str {
        "test-only minimum picks (AUTHORED)"
    }
    fn begin(&mut self, definition: &str, _: &Value) {
        self.log.push(format!("begin {definition}"));
    }
    fn draw(&mut self, _: &VariationVisit<'_>) -> Option<u32> {
        self.log.push("draw".into());
        Some(0)
    }
    fn rotation(&mut self, v: &TransformVariationVisit<'_>) -> Option<[f32; 3]> {
        self.log.push("rotation".into());
        Some(v.min_rotation)
    }
}

struct Inputs {
    catalog: InstalledCatalog,
    presets: PresetFiles,
}

fn inputs() -> (Inputs, Roots) {
    let r = root();
    let game = d2r_assets::gamefiles::require();
    let catalog = InstalledCatalog::from_paths(game.paths().map(str::to_owned));
    let presets = PresetFiles::from_lvlprest_txt(&String::from_utf8(game.read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap()).unwrap();
    (Inputs { catalog, presets }, Roots::layout(&r).unwrap())
}

fn layout() -> Value {
    json!({"seed": 1, "gridWidth": 1, "gridHeight": 1, "tiles": [{"def": 108, "fileIndex": 0, "x": 0, "y": 0}]})
}

/// The 66 walkway entities of the graveyard file with their authored positions.
fn walkways(roots: &mut Roots) -> Vec<(Value, Value)> {
    use d2r_assets::source::AssetSource;
    let d: Value = serde_json::from_slice(roots.read(GRAVEY).unwrap().bytes()).unwrap();
    d["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| {
            let c = e["components"].as_array()?;
            let tv = c.iter().find(|c| c["type"] == "TransformVariationDefinitionComponent")?;
            (!c.iter().any(|c| c["type"] == "TransformDefinitionComponent")).then(|| (e["id"].clone(), tv["position"].clone()))
        })
        .collect()
}

#[test]
fn gravey_walkways_take_their_file_positions() {
    let (inp, mut roots) = inputs();
    let want = walkways(&mut roots);
    assert_eq!(want.len(), 66, "stock graveyard walkway entities");
    assert_eq!(inp.presets.hd_preset(108, 0).as_deref(), Some(GRAVEY));
    let ai = AssemblyInputs { catalog: &inp.catalog, presets: &inp.presets };

    // Default (no source): every walkway omitted, one issue each naming what is unresolved.
    let mut reader = DefinitionReader::new(&mut roots);
    let a = assemble_typed(&layout(), [1024, 1024], &ai, &mut reader).unwrap();
    let tv_issues: Vec<&Value> = a.issues().filter(|i| i["reason"] == TRANSFORM_VARIATION_UNRESOLVED).collect();
    assert_eq!(tv_issues.len(), 66);
    assert!(tv_issues.iter().all(|i| i["resolved"] == json!(["position", "scale"]) && i["unresolved"] == json!(["rotation", "model"])));
    let at_tv = |a: &AssembledPiece| -> Vec<(Value, Value)> {
        a.placements
            .iter()
            .filter_map(|p| {
                let l = p.row.chain.last()?;
                l.get("transformVariation").map(|_| (l["id"].clone(), l["transform"].clone()))
            })
            .collect()
    };
    assert!(at_tv(&a).is_empty());
    assert!(
        !a.placements.iter().any(|p| p.row.chain.last().is_some_and(|l| l["transform"].is_null())
            && want.iter().any(|(id, _)| *id == l_id(p))),
        "no walkway row with a null transform"
    );

    // Test-only source: every walkway placed at its own file position, none at the origin.
    drop(reader);
    let mut reader = DefinitionReader::new(&mut roots);
    reader.set_variation_draw_source(Box::new(MinPick::default()));
    let a = assemble_typed(&layout(), [1024, 1024], &ai, &mut reader).unwrap();
    let got = at_tv(&a);
    assert_eq!(got.len(), 66, "one walkway model row each");
    let ids: BTreeSet<String> = got.iter().map(|(id, _)| id.to_string()).collect();
    assert_eq!(ids.len(), 66);
    for (id, pos) in &want {
        let (_, tr) = got.iter().find(|(g, _)| g == id).unwrap_or_else(|| panic!("walkway {id} not placed"));
        assert_eq!(&tr["position"], pos, "walkway {id}");
        assert_eq!(tr["scale"], json!({"x": 1.0, "y": 1.0, "z": 1.0}));
        let p = [pos["x"].as_f64().unwrap(), pos["z"].as_f64().unwrap()];
        assert!(p[0].abs() > 1.0 || p[1].abs() > 1.0, "walkway {id} at the origin");
    }
    assert!(!a.issues().any(|i| i["reason"] == TRANSFORM_VARIATION_UNRESOLVED || i["reason"] == VARIATION_UNRESOLVED));
    // Entity 665 (root's example): rotation y 90 -> q = (0, sin 45, 0, cos 45).
    let (_, tr) = got.iter().find(|(id, _)| *id == json!(1091424235u64)).expect("first walkway");
    assert!((tr["orientation"]["y"].as_f64().unwrap() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9);
}

fn l_id(p: &Placement) -> Value {
    p.row.chain.last().map(|l| l["id"].clone()).unwrap_or(Value::Null)
}
