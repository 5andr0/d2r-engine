//! Positive matches from installed DS1s with a known area or authored room association.
use crate::{Entry, Read, Tables, tsv::Tsv};
use d2r_assets::source::{AssetBytes, AssetSource};
use d2r_map::generation::outdoor_official::load_preset_ds1;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Actor {
    Monster(usize),
    SuperUnique(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresetPlacement {
    pub level_row: usize,
    pub file: String,
    pub positions: Vec<[u32; 2]>,
    pub difficulties: [bool; 3],
    pub piece_local: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PresetIndex(BTreeMap<Actor, Vec<PresetPlacement>>);

impl PresetIndex {
    pub fn for_entry(&self, entry: &Entry) -> &[PresetPlacement] {
        let actor = entry.su_row.map_or(Actor::Monster(entry.row), Actor::SuperUnique);
        self.0.get(&actor).map_or(&[], Vec::as_slice)
    }
}

struct DataRead<'a>(Read<'a>);

impl AssetSource for DataRead<'_> {
    fn read(&mut self, path: &str) -> d2r_assets::Result<AssetBytes> {
        (self.0)(path).map(|bytes| AssetBytes::new(path, bytes)).map_err(d2r_assets::Error)
    }
}

pub(crate) fn load(tables: &Tables, lvlprest: &Tsv, read: Read<'_>) -> PresetIndex {
    let mut index = PresetIndex::default();
    let levels = &tables.levels;
    if lvlprest.is_empty() { return index; }
    let actors = ["1", "2", "3", "4", "5"].map(|act| actor_registry(tables, act));

    let mut source = DataRead(read);
    for level_row in 0..levels.len() {
        let act = match levels.get(level_row, "Act") {
            "0" => 0, "1" => 1, "2" => 2, "3" => 3, "4" => 4, _ => continue,
        };
        let id = levels.int(level_row, "Id");
        if id <= 0 || actors[act].is_empty() { continue; }
        let difficulties = ["", "(N)", "(H)"].map(|suffix| {
            let width = levels.int(level_row, &format!("SizeX{suffix}"));
            let height = levels.int(level_row, &format!("SizeY{suffix}"));
            // The Act V link builder supplies both dimensions for the Highland and Plateau areas.
            (width > 0 && height > 0) || (matches!(id, 111 | 112) && width == -1 && height == -1)
        });
        if !difficulties.into_iter().any(|available| available) { continue; }
        let (layouts, piece_local) = match levels.get(level_row, "DrlgType") {
            "2" => {
                // The preset-level generator takes the first LvlPrest row with this LevelId.
                let Some(row) = lvlprest.find("LevelId", levels.get(level_row, "Id")) else { continue; };
                let files = match (id, lvlprest.int(row, "Files")) {
                    (1, 0) => 1..=4, // Rogue Encampment orientation override
                    (40, _) => 2..=3, // Lut Gholein takes Rocky Waste's side (indices 1 and 2)
                    (_, n @ 1..=6) => 1..=n,
                    _ => continue,
                };
                (vec![(row, files)], false)
            }
            kind @ ("1" | "3") => (piece_layouts(id, kind, lvlprest), true),
            _ => continue,
        };
        let mut seen = BTreeSet::new();
        for (row, files) in layouts {
            for file_index in files {
                let file = lvlprest.get(row, &format!("File{file_index}")).replace('\\', "/");
                let path = file.to_ascii_lowercase();
                let relative = path.strip_prefix("data/global/tiles/").unwrap_or(&path);
                if !relative.ends_with(".ds1") || !seen.insert(relative.to_owned()) { continue; }
                let Ok(ds1) = load_preset_ds1(&mut source, relative) else { continue; };
                if ds1.act != act as u32 { continue; }
                let mut positions: BTreeMap<Actor, Vec<[u32; 2]>> = BTreeMap::new();
                for (kind, slot, x, y) in ds1.objects {
                    if kind == 1 && let Some(Some(actor)) = actors[act].get(slot as usize) {
                        positions.entry(*actor).or_default().push([x, y]);
                    }
                }
                for (actor, positions) in positions {
                    index.0.entry(actor).or_default().push(PresetPlacement {
                        level_row, file: file.clone(), positions, difficulties, piece_local,
                    });
                }
            }
        }
    }
    index
}

pub(crate) fn scripted_monster_id(tables: &Tables, act: &str, place: &str) -> Option<&'static str> {
    // Legacy D2GAME_SpawnPresetMonster dispatches MonPlace row 5 to Blood Raven.
    // Require the installed code at that row before taking this route.
    (act == "1"
        && place.eq_ignore_ascii_case("place_bloodraven")
        && tables.monplace.get(5, "code").eq_ignore_ascii_case(place))
        .then_some("bloodraven")
}

fn actor_registry(tables: &Tables, act: &str) -> Vec<Option<Actor>> {
    let preset = &tables.monpreset;
    // Type-1 DS1 IDs index this act section in row order, including script placeholders.
    (0..preset.len()).filter(|&row| preset.get(row, "Act") == act).map(|row| {
        let place = preset.get(row, "Place");
        if let Some(id) = scripted_monster_id(tables, act, place) {
            return tables.monstats.find("Id", id).map(Actor::Monster);
        }
        if place.is_empty() || place.starts_with("place_") { return None; }
        // Original preset object rewrites. The quest can later create an actor at its own position.
        if matches!((act, place),
            ("3", "natalya" | "compellingorb")
            | ("5", "nihlathak" | "ancientstatue1" | "ancientstatue2" | "ancientstatue3")
        ) { return None; }
        tables.superuniques.find("Superunique", place).map(Actor::SuperUnique)
            .or_else(|| tables.monstats.find("Id", place).map(Actor::Monster))
    }).collect()
}

fn piece_layouts(level: i32, kind: &str, lvlprest: &Tsv) -> Vec<(usize, RangeInclusive<i32>)> {
    // maze and the outdoor builders link these preset Defs to their areas.
    let defs: &[RangeInclusive<i32>] = match (kind, level) {
        ("3", 17) => &[108..=108], // Burial Grounds: Graveyard stamp
        ("1", 49) => &[341..=344], // Sewers: Radament's room
        ("1", 59) => &[464..=467], // Stony Tomb: Leatherarm room
        ("1", 60) => &[456..=459], // Halls of the Dead: Cube room
        ("1", 61) => &[480..=480], // Claw Viper Temple: Tainted Sun room
        ("1", 64) => &[509..=509], // Maggot Lair: Tight Spot
        ("1", 74) => &[525..=528], // Arcane Sanctuary: Summoner platform
        ("3", 41 | 42) => &[388..=388], // Desert tomb entrance
        ("3", 43) => &[390..=390], // Far Oasis: Maggot Lair entrance
        ("3", 44) => &[412..=412], // Lost City: sewer entrance ruins
        ("3", 45) => &[389..=389], // Valley of Snakes: Viper Temple entrance
        ("3", 78) => &[574..=574], // Flayer Jungle: both Travincal-side transition layouts
        ("3", 83) => &[654..=654], // Travincal: north temple piece
        ("1", 85) => &[663..=663], // Spider chest NW substitution
        ("1", 92) => &[739..=742], // Kurast Sewers: four drain orientations
        ("3", 105) => &[822..=822], // Plains of Despair: Izual piece
        ("3", 106) => &[823..=825], // City of the Damned: layouts with actor markers
        ("1", 107) => &[852..=856], // River of Flame: warp, forge and approach bridges
        ("3", 110) => &[865..=879], // Bloody Foothills: the fifteen siege strips
        ("3", 111) => &[880..=880, 909..=910, 915..=922, 931..=938], // Highlands: siege link, exits, barricades and prisons
        ("3", 112) => &[913..=914, 915..=922], // Arreat Plateau: cave entrances and barricades
        ("3", 117) => &[987..=994], // Frozen Tundra: snow barricade stamps
        ("1", 114) => &[1038..=1039], // Frozen River: both locked starter rooms
        ("1", 115) => &[1030..=1033], // Glacial Trail: four theme orientations
        ("1", 119) => &[1041..=1041], // Icy Cellar: locked pool room
        ("1", 128..=130) => &[1074..=1077], // Worldstone Keep: tee start presets
        _ => return Vec::new(),
    };
    defs.iter().cloned().flatten().filter_map(|def| {
        let row = lvlprest.find("Def", &def.to_string())?;
        let files = match (def, lvlprest.int(row, "Files")) {
            (574, _) => 2, // OutdoorAct3 selects explicit file index 0 or 1 even though Files is 0.
            (865..=879 | 915..=922 | 987..=994, _) => 1, // Siege strips and barricade stamps force File1.
            (_, files @ 1..=6) => files,
            _ => return None,
        };
        Some((row, 1..=files))
    }).collect()
}
