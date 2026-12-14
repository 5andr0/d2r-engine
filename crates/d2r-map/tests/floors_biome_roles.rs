//! Step F through the room-biome rule. The Act I wilderness hashes (bed24637 + 42d4c614)
//! used the initial room seed and dropped conflicting floor layers before drawing masks.
//! Check those exact records, then compare the two seeds with today's layer policy.
//! Town and cave levels are report-only because their biomes differ from `act1_outdoors`.
//! Reads the installed game storage: run alone with `D2R_GAME_FILES` (`--ignored`).
use d2r_assets::source::{AssetBytes, AssetSource};
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::floor_writer_room::enabled;
use d2r_map::generation::floors::{
    ACT1_OUTDOOR_BIOME, FloorReader, FloorRecord, FloorTables, MaskRule, PieceFloors, WriterFloor, multi_floor_layers_on, piece_floors, write_room_masks,
};
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::outdoor_official::load_preset_ds1;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

const SEEDS: [u32; 3] = [3101, 12345, 777];
const ORIGIN: [i64; 2] = [1024, 1024];

// Supply exactly the original FloorTables inputs. Without the optional tile-build tables
// the production writer uses the initial seed and listed floors. Scope this view to table
// construction only, so both calls use the same installed assets and no process-global
// switch is changed while the town/caves test may be running.
struct InitialSeedTables<'a>(&'a mut dyn AssetSource);

impl AssetSource for InitialSeedTables<'_> {
    fn read(&mut self, path: &str) -> d2r_assets::Result<AssetBytes> {
        match path {
            "data/global/excel/lvltypes.txt" | "data/global/excel/lvlsub.txt" | "data/global/excel/lvlprest.txt" | ACT1_OUTDOOR_BIOME => self.0.read(path),
            _ => Err(d2r_assets::Error(format!("outside initial floor table set: {path}"))),
        }
    }
}

fn digest(rows: &[FloorRecord]) -> String {
    let mut s = Sha256::new();
    for c in rows {
        s.update(format!("{:?}{:?};", c.tile, c.record));
    }
    format!("{:x}", s.finalize())
}

// The original writer removed a tile with two different accepted layers *before* the
// room's RNG pass. Only the Inifuss preset has such a tile in these plans. Find it from
// the installed first layer and the winning floor, then replay the room with one fewer
// draw. Simply deleting the output row would leave later weighted picks out of step.
fn inifuss_digest(initial: &PieceFloors, tables: &FloorTables, reader: &mut FloorReader<'_>) -> Result<String, String> {
    let path = tables.preset_ds1(161, 0).ok_or("missing Inifuss preset")?;
    let rooms: Vec<_> = initial.preset_rooms.iter().filter(|r| r.source_ds1 == path).collect();
    let [room] = rooms.as_slice() else { return Err(format!("expected one Inifuss room, got {}", rooms.len())) };
    let file = path.strip_prefix("data/global/tiles/").ok_or("invalid preset path")?;
    let ds1 = load_preset_ds1(reader.source, file).map_err(|e| e.to_string())?;
    if (ds1.width, ds1.height, ds1.floor0.len()) != (9, 9, 81) || room.floors.len() != 64 {
        return Err("expected one complete 8x8 Inifuss room".into());
    }
    let mut conflicts = Vec::new();
    let mut rules = Vec::new();
    for (i, floor) in room.floors.iter().enumerate() {
        let first = ds1.floor0[i / 8 * 9 + i % 8];
        if floor.tile != [(i % 8) as i64, (i / 8) as i64] || first & 2 == 0 {
            return Err(format!("unexpected first layer at {:?}", floor.tile));
        }
        if first != floor.packed {
            conflicts.push(i);
        }
        // Reuse the matched biome rule, including the writer's f64 sum before conversion to f32.
        let mut matched = Vec::new();
        for m in &floor.mask_rules {
            let raw = &m.rule;
            let mut total = 0.0f64;
            let mut variants = Vec::new();
            for v in raw["variants"].as_array().ok_or("missing variants")? {
                let weight = v["weight"].as_f64().ok_or("missing weight")?;
                total += weight;
                variants.push((weight as f32, v["mask_type"].as_u64().ok_or("missing mask type")? as u32));
            }
            matched.push(MaskRule {
                raw: raw.clone(),
                primary: raw["isPrimary"].as_bool().unwrap_or(false),
                sequence: raw["sequence"].as_i64().ok_or("missing sequence")?,
                style: raw["style"].as_i64().ok_or("missing style")?,
                variants,
                total: total as f32,
            });
        }
        rules.push(matched);
    }
    let &[conflict] = conflicts.as_slice() else { return Err(format!("unexpected Inifuss conflicts {conflicts:?}")) };
    // Both layers have a single variant here. The winning entry can occupy the first
    // layer's draw slot for the full-room control, since its own draw cannot change it.
    if room.floors[conflict].tile != [4, 4] || !matches!(rules[conflict].as_slice(), [r] if r.variants.len() == 1) {
        return Err("expected a single winning mask at Inifuss [4, 4]".into());
    }
    let mut floors: Vec<_> = room
        .floors
        .iter()
        .zip(&rules)
        .map(|(f, rules)| WriterFloor { tile: f.tile, style: f.style, sequence: f.sequence, rules })
        .collect();
    let [x, z] = room.absolute_room;
    let origin = [x - ORIGIN[0], z - ORIGIN[1]];
    let start = initial.combined.iter().position(|r| r.tile == origin).ok_or("missing Inifuss origin")?;
    let replay = |list: &[WriterFloor<'_>]| -> Result<Vec<FloorRecord>, String> {
        let masks = write_room_masks(room.init_seed as u32, list, tables.roles).map_err(|e| e.to_string())?;
        Ok(list
            .iter()
            .zip(masks)
            .map(|(f, record)| FloorRecord { tile: [origin[0] + f.tile[0], origin[1] + f.tile[1]], record })
            .collect())
    };
    let range = start..start + floors.len();
    if initial.combined.get(range.clone()) != Some(replay(&floors)?.as_slice()) {
        return Err("full Inifuss replay disagrees with initial writer".into());
    }
    floors.remove(conflict);
    let mut historical = initial.combined.clone();
    historical.splice(range, replay(&floors)?);
    Ok(digest(&historical))
}

fn variant_changes(initial: &PieceFloors, current: &PieceFloors) -> Result<usize, String> {
    if initial.map_records != current.map_records {
        return Err("generated room records changed".into());
    }
    if initial.combined.len() != current.combined.len() {
        return Err(format!("record count {} -> {}", initial.combined.len(), current.combined.len()));
    }
    let mut rules = std::collections::HashMap::new();
    for room in &initial.preset_rooms {
        let [x, z] = room.absolute_room;
        for floor in &room.floors {
            if let [m] = floor.mask_rules.as_slice() {
                let tile = [x - ORIGIN[0] + floor.tile[0], z - ORIGIN[1] + floor.tile[1]];
                rules.insert(tile, &m.rule["variants"]);
            }
        }
    }
    let mut changes = 0;
    for (a, b) in initial.combined.iter().zip(&current.combined) {
        if a == b {
            continue;
        }
        let valid_mask = rules
            .get(&a.tile)
            .and_then(|v| v.as_array())
            .is_some_and(|vs| vs.iter().any(|v| v["mask_type"].as_u64() == Some(u64::from(b.record[1]))));
        if a.tile != b.tile || a.record[0] != 1 || b.record[0] != 1 || a.record[2..] != b.record[2..] || !valid_mask {
            return Err(format!("unexpected floor change {a:?} -> {b:?}"));
        }
        changes += 1;
    }
    Ok(changes)
}

/// Print current hashes for every plan and verify all historical pins in the same pass.
fn check_plans(levels: &[i32], pins: &[(i32, u32, &str)]) {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut g = SeedGenerator::open(&r).unwrap_or_else(|e| panic!("layout roots under {}: {e}", r.display()));
    let mut roots = Roots::from_window_sources(&r).expect("floor roots");
    let tables = FloorTables::load(&mut roots).expect("floor tables");
    let strict = !pins.is_empty();
    let initial = strict.then(|| FloorTables::load(&mut InitialSeedTables(&mut roots)).expect("initial floor tables"));
    let layout_tables = LayoutTables::load(&mut Roots::layout(&r).expect("layout roots")).expect("layout tables");
    let mut reader = FloorReader::new(&mut roots);
    let mut checked = 0;
    let mut errors = Vec::new();
    let mut changes = 0;
    for &lid in levels {
        for seed in SEEDS {
            let sp = g
                .level_plan(UserSeed::CommandLine(seed), 0, lid, &PlanOptions::default())
                .unwrap_or_else(|e| panic!("level {lid} seed {seed}: {e}"));
            let layout = serde_json::to_value(sp.plan.to_layout(&layout_tables).unwrap()).unwrap();
            let h = match piece_floors(&layout, 0, ORIGIN, &tables, &mut reader) {
                Ok(f) => {
                    if let Some(t) = &initial {
                        let old = piece_floors(&layout, 0, ORIGIN, t, &mut reader).unwrap_or_else(|e| panic!("level {lid} seed {seed} initial writer: {e}"));
                        let delta = variant_changes(&old, &f);
                        let hash = if lid == 5 && multi_floor_layers_on() {
                            eprintln!("layered level={lid} seed={seed} sha256={}", digest(&old.combined));
                            inifuss_digest(&old, t, &mut reader)
                        } else {
                            Ok(digest(&old.combined))
                        };
                        match hash {
                            Ok(hash) => {
                                eprintln!("initial level={lid} seed={seed} sha256={hash} variant_changes={delta:?}");
                                let expected = pins.get(checked);
                                if expected != Some(&(lid, seed, hash.as_str())) {
                                    errors.push(format!("level {lid} seed {seed}: initial hash {hash}, expected {expected:?}"));
                                }
                            }
                            Err(e) => errors.push(format!("level {lid} seed {seed}: historical replay: {e}")),
                        }
                        checked += 1;
                        match delta {
                            Ok(n) => changes += n,
                            Err(e) => errors.push(format!("level {lid} seed {seed}: {e}")),
                        }
                    }
                    let mut roles = std::collections::BTreeMap::new();
                    for c in f.combined.iter().filter(|c| c.record[0] == 1) {
                        *roles.entry(c.record[2]).or_insert(0) += 1;
                    }
                    format!("{} ({} records, mask records by role {roles:?})", digest(&f.combined), f.combined.len())
                }
                Err(e) if !strict => format!("error: {e}"),
                Err(e) => panic!("level {lid} seed {seed}: {e}"),
            };
            eprintln!("level {lid} seed {seed}: {h}");
        }
    }
    assert_eq!(checked, pins.len());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    if strict {
        assert_eq!(
            changes > 0,
            enabled(),
            "unexpected writer contrast across the matrix ({changes} variant changes)"
        );
    }
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn act1_outdoor_floor_records_unchanged() {
    let want: &[(i32, u32, &str)] = &[
        (2, 3101, "8801f0dbe85a04217fcefcc7d10dd62ab67f89ba97039aa905e284269f876164"),
        (2, 12345, "b1a885eacbbe27ffc02a7b904636c776a52e23b14be92e1c8aa96664bc50be2f"),
        (2, 777, "14f1f29e76fdc3e0b942804346eb78a9ed865c4d55accff6ed456963a891e345"),
        (3, 3101, "dfaf7ea66025bb3b383a9d4574e8122a07498ad2ead43417829ad40220394ef1"),
        (3, 12345, "040b847d71bff48d1218fa52d4a3938ecfd2fe7ef9fb5d0e9c5503ec12a489b9"),
        (3, 777, "72cdbc0434b8449593b9f59b07205cf0fc0533ae85c56c8003ac003056911b0c"),
        (4, 3101, "fafbc70a6426157b24652d6856cf8cf64e7528704b21bf5f902e407a4d1c7e01"),
        (4, 12345, "cf10c676c854ddbc3c425683832f4289e03329aebf78ed19f9de41c17bcd20cd"),
        (4, 777, "dadae27c55f4bff59a7272d14b453ecb4ea21f945b33f67f0daca065410e9883"),
        (5, 3101, "6a1d54eb96ad8bfce15cf135da936ff36f7cbdef2b4d314c1c02eb1f83acf115"),
        (5, 12345, "0208de6347d06fd08098775449ca091ee68cb36e0dee9e9b041f19e26ea893e2"),
        (5, 777, "489413d7bf98fed122b0e67a0632275c67989a66a8b18b8ea6fe2f5503ffeb54"),
        (6, 3101, "ebfda829c7a8df7837d10f2f6c4dc9ef02cb33ff0f4f882d0205bf63c5376e7f"),
        (6, 12345, "22319d6040f3deae5b0495d6af0f294362d528b7f68494589599a42b42ec8fa4"),
        (6, 777, "8a25b49a892bf2201db5408696826c72718eaf53a9f6aa3bc675bdde40e96449"),
        (7, 3101, "e505e5aaeacc8dd5b3e38b55e9b3be2734416e72eb3ffce933c1817f49f5b8da"),
        (7, 12345, "25a76c0fa04e4038a283f9ee1f1295a1d59050ccad65c2600461b95eb5d8aedd"),
        (7, 777, "325a7f948d6165fb2c546bcac617296c9573c8affe54687586e316427631f82a"),
        (17, 3101, "f722b9f7d0e55b3b9407a1510101b5ed0927ea7c7b1fff0024ed365c0f94ba2f"),
        (17, 12345, "79f31c4d545fb63c80463a101b49735337ed5e9ffbcd13e6a6ce6604b8cdd5f7"),
        (17, 777, "5d654b96509a73ff51a3a2e934f9de21aeb9c8038d8e431b10b23e5ae6edd9ab"),
        (39, 3101, "398b9b9af8c47b9e7e4ee05fb2cde6c373bdd4faecba7829980c70482726bd00"),
        (39, 12345, "03adc6468f4d7b996bf80fb9ac5ef61542c692d7e2dab8736a8fca8fd87b205c"),
        (39, 777, "175395b25548244a7c75ba4d9c511fdaf6a65f25d615b9096bf00bf0ff0f2474"),
    ];
    assert_eq!(want.len(), 8 * SEEDS.len());
    check_plans(&[2, 3, 4, 5, 6, 7, 17, 39], want);
}

/// Rogue Encampment, Den of Evil, Cave Level 1, Crypt: printed for the report.
#[test]
#[ignore = "report only"]
fn act1_town_and_caves_report() {
    check_plans(&[1, 8, 9, 18], &[]);
}
