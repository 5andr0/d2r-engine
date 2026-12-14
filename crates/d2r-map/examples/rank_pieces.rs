//! Rank original Act I outdoor preset pieces by openness (arrow tile picker).
//!
//! For every `lvlprest.txt` row whose File1 lies under `Act1\Outdoors` and each of its DS1
//! files: build a single-piece [`MapPlan`], run the original collision step (DS1 floor and
//! wall layers -> DT1 subtile flags, `flags & 9` = blocked), and assemble its HD preset
//! (scenery models), counting fence / wall / cliff / stone models. Everything is read from
//! the installed game through CASC. Output: a JSON ranking and a Markdown table.
//!
//! Usage: rank_pieces [--out <dir>] [--act-dir Act1/Outdoors]
//! Env: D2R_CASCLIB (CascLib.dll), D2R_GAME (install folder).
use d2r_assets::casc::CascSource;
use d2r_map::generation::assembly::{AssemblyInputs, DefinitionReader, InstalledCatalog, PresetFiles, assemble_typed};
use d2r_map::generation::collision::{CollisionReader, CollisionTables, piece_collision};
use d2r_map::generation::floors::PieceFloors;
use d2r_map::placement::{MapPlan, PieceSizes, piece_rooms};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

struct Row {
    name: String,
    def: u16,
    size: [i32; 2],
    files: Vec<String>,
}
struct Sizes(HashMap<u16, [i32; 2]>);
impl PieceSizes for Sizes {
    fn size_tiles(&self, def: u16) -> Option<[i32; 2]> {
        self.0.get(&def).copied()
    }
}

/// Model categories that obstruct walking or are the "stone wall / fence" the user wants to
/// avoid, matched on the installed model path.
const CATEGORIES: [(&str, &[&str]); 4] = [
    ("fence", &["fence"]),
    ("wall", &["wall"]),
    ("cliff", &["cliff"]),
    ("stone", &["stone", "rock", "boulder"]),
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let out_dir = std::path::PathBuf::from(arg("--out").unwrap_or_else(|| ".".into()));
    let act_dir = arg("--act-dir").unwrap_or_else(|| "act1/outdoors".into()).to_ascii_lowercase().replace('\\', "/");
    let mut casc = CascSource::locate().expect("open CASC");
    let catalog = InstalledCatalog::from_paths(casc.list().expect("list CASC").into_iter().map(|e| e.path));
    let lvlprest = casc.read_raw("data/global/excel/lvlprest.txt").expect("lvlprest");
    let text = String::from_utf8_lossy(&lvlprest).into_owned();
    let presets = PresetFiles::from_lvlprest_txt(&text).expect("lvlprest files");

    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let col = |n: &str| head.iter().position(|h| *h == n).unwrap_or_else(|| panic!("lvlprest column {n}"));
    let (c_name, c_def, c_sx, c_sy) = (col("Name"), col("Def"), col("SizeX"), col("SizeY"));
    let c_files: Vec<usize> = (1..=6).map(|i| col(&format!("File{i}"))).collect();
    let mut rows = Vec::new();
    let mut sizes = HashMap::new();
    for l in lines {
        let c: Vec<&str> = l.split('\t').collect();
        let Some(def) = c.get(c_def).and_then(|s| s.parse::<u16>().ok()) else { continue };
        let num = |i: usize| c.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        let size = [num(c_sx), num(c_sy)];
        sizes.insert(def, size);
        let files: Vec<String> = c_files.iter().map(|&i| c.get(i).unwrap_or(&"").to_string()).collect();
        if !files[0].to_ascii_lowercase().replace('\\', "/").starts_with(&act_dir) || size[0] <= 0 {
            continue;
        }
        rows.push(Row { name: c[c_name].to_string(), def, size, files });
    }
    let sizes = Sizes(sizes);
    let tables = CollisionTables::load(&mut casc).expect("collision tables");
    eprintln!("{} {act_dir} preset rows", rows.len());

    let mut results = Vec::new();
    for r in &rows {
        for (fi, f) in r.files.iter().enumerate() {
            if f.is_empty() || f == "0" {
                continue;
            }
            let rooms = piece_rooms(r.size);
            let seeds = (1..=(rooms[0] * rooms[1]) as u32).collect();
            let mut rec = json!({"def": r.def, "file": fi, "name": r.name, "ds1": f, "sizeTiles": r.size});
            let result = (|| -> Result<(), String> {
                let plan = MapPlan::single(r.def, fi as u8, r.size, seeds).map_err(|e| e.0)?;
                let layout = serde_json::to_value(plan.to_layout(&sizes).map_err(|e| e.0)?).map_err(|e| e.to_string())?;
                // Collision (preset DS1 walls/floors; a lone piece has no generated rooms).
                let mut reader = CollisionReader::new(&mut casc);
                let col = piece_collision(&layout, 0, &PieceFloors::default(), &tables, &mut reader).map_err(|e| e.0)?;
                let gate = col.gate.as_ref().ok_or("no gate")?;
                let cells = (gate.width * gate.height) as usize;
                let (known, blocked) = (gate.known_count(), gate.blocked_known());
                let statuses: BTreeMap<String, usize> = col.statuses().into_iter().map(|(k, v)| (format!("{k:?}"), v)).collect();
                rec["collision"] = json!({
                    "subtiles": cells, "known": known, "blocked": blocked,
                    "unknown": cells - known,
                    "blockedFraction": blocked as f64 / known.max(1) as f64,
                    "statuses": statuses, "gaps": col.gaps.len(),
                });
                // Scenery from the HD preset JSON.
                let inputs = AssemblyInputs { catalog: &catalog, presets: &presets };
                let mut dr = DefinitionReader::new(&mut casc);
                match assemble_typed(&layout, [1024, 1024], &inputs, &mut dr) {
                    Ok(piece) => {
                        let mut cats: BTreeMap<&str, usize> = BTreeMap::new();
                        let mut models: BTreeMap<String, usize> = BTreeMap::new();
                        for p in &piece.placements {
                            let m = p.row.resolved_model.to_ascii_lowercase();
                            for (cat, keys) in CATEGORIES {
                                if keys.iter().any(|k| m.contains(k)) {
                                    *cats.entry(cat).or_default() += 1;
                                }
                            }
                            *models.entry(m).or_default() += 1;
                        }
                        rec["scenery"] = json!({
                            "placements": piece.placements.len(), "entities": piece.entities.len(),
                            "categories": cats, "missingPresets": piece.missing_presets.len(),
                            "issues": piece.issue_count(), "models": models,
                        });
                    }
                    Err(e) => rec["sceneryError"] = json!(e.0),
                }
                Ok(())
            })();
            if let Err(e) = result {
                rec["error"] = json!(e);
            }
            eprintln!("def {:3} file {} {:28} {}", r.def, fi, r.name, rec["collision"]["blockedFraction"]);
            results.push(rec);
        }
    }
    // Rank: no error, scenery assembled, then fewest fence+wall models, then lowest blocked
    // fraction, then largest piece (more walkable ground).
    let key = |v: &Value| -> (u8, u64, u64, i64) {
        let ok = v.get("error").is_none() && v.get("scenery").is_some() && v["collision"]["unknown"].as_u64() == Some(0);
        let c = &v["scenery"]["categories"];
        let fw = c["fence"].as_u64().unwrap_or(0) + c["wall"].as_u64().unwrap_or(0);
        let frac = (v["collision"]["blockedFraction"].as_f64().unwrap_or(1.0) * 1e6) as u64;
        let area = v["sizeTiles"][0].as_i64().unwrap_or(0) * v["sizeTiles"][1].as_i64().unwrap_or(0);
        (u8::from(!ok), fw, frac, -area)
    };
    results.sort_by_key(|v| key(v));
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(out_dir.join("rank.json"), serde_json::to_vec_pretty(&results).unwrap()).unwrap();
    let mut md = String::from(
        "| # | def:file | name | DS1 | tiles | blocked/known subtiles | unknown | fence | wall | cliff | stone | models | note |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (i, v) in results.iter().enumerate() {
        let c = &v["collision"];
        let s = &v["scenery"]["categories"];
        let n = |x: &Value| x.as_u64().unwrap_or(0);
        let note = v["error"].as_str().or(v["sceneryError"].as_str()).unwrap_or("").chars().take(60).collect::<String>();
        md += &format!(
            "| {} | {}:{} | {} | {} | {}x{} | {}/{} ({:.1}%) | {} | {} | {} | {} | {} | {} | {} |\n",
            i + 1,
            v["def"],
            v["file"],
            v["name"].as_str().unwrap_or(""),
            v["ds1"].as_str().unwrap_or("").replace('\\', "/"),
            v["sizeTiles"][0],
            v["sizeTiles"][1],
            n(&c["blocked"]),
            n(&c["known"]),
            c["blockedFraction"].as_f64().unwrap_or(f64::NAN) * 100.0,
            n(&c["unknown"]),
            n(&s["fence"]),
            n(&s["wall"]),
            n(&s["cliff"]),
            n(&s["stone"]),
            n(&v["scenery"]["placements"]),
            note.replace('|', "/"),
        );
    }
    std::fs::write(out_dir.join("rank.md"), &md).unwrap();
    println!("{md}");
}
