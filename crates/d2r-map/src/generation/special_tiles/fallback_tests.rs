//! A room pick searches the masked libraries. A collision record searches the
//! DS1 header's libraries. A missing key in one is not evidence about the other.
use super::*;
use crate::generation::{
    collision::{self, CollisionReader, CollisionTables, PieceCollision, PieceGate, Status},
    floor_writer_room::{self as writer, PresetTilePickCtx},
    floors::PieceFloors,
};

fn source() -> impl AssetSource {
    let files = d2r_assets::gamefiles::require();
    d2r_assets::source::ExtractedFolder::new(files.mirror()).unwrap()
}

fn room(
    src: &mut dyn AssetSource,
    tables: &PickTables,
    def: i64,
    file: i64,
    level: i64,
) -> PresetTilePickCtx {
    let path = writer::preset_ds1_path(tables, def, file).unwrap();
    PresetTilePickCtx::load(
        tables,
        &mut PickReader::default(),
        src,
        tables.level_types[&level],
        level,
        def,
        &path,
    )
    .unwrap()
}

// Inspect the head directly. Asking the weighted picker for an ordinary
// (10,0,0) would select by rarity and could itself consume the room seed.
fn fallback(ctx: &PresetTilePickCtx) -> (&str, &Dt1Tile) {
    let index = Dt1Index::build(&ctx.list);
    let (file, tile) = index.by_key[&(10, 0, 0)].0[0];
    let (path, tiles) = &ctx.list[file];
    (path, &tiles[tile])
}

fn collision(src: &mut dyn AssetSource, def: i64, file: i64) -> (Value, PieceCollision) {
    let layout = json!({
        "gridWidth": 3, "gridHeight": 4,
        "tiles": [{"def": def, "fileIndex": file, "x": 0, "y": 0}],
    });
    let tables = CollisionTables::load(src).unwrap();
    let piece = collision::piece_collision(
        &layout,
        0,
        &PieceFloors::default(),
        &tables,
        &mut CollisionReader::new(src),
    )
    .unwrap();
    (layout, piece)
}

fn coverage(gate: &PieceGate, [x, y]: [usize; 2]) -> (usize, usize) {
    let mut known = 0;
    let mut blocked = 0;
    for z in 0..5 {
        let start = (5 * y + z) * gate.width as usize + 5 * x;
        for i in start..start + 5 {
            known += usize::from(gate.known[i] != 0);
            blocked += usize::from(gate.flags[i] & 9 != 0);
        }
    }
    (known, blocked)
}

#[test]
#[ignore = "requires installed game files"]
fn installed_fallback_head_depends_on_room_libraries() {
    let mut src = source();
    let tables = PickTables::load(&mut src).unwrap();
    // The Tower and Cathedral both precede the fixed Warp library. Even
    // when the material is zero, the sub-tile flags need not be zero.
    for (def, level, path, index, rarity, material, barriers) in [
        (164, 20, "act1/outdoors/towerb.dt1", 22, 0, 1, 5),
        (257, 33, "act1/cathedrl/stained.dt1", 15, 1, 0, 5),
        (1089, 120, FIXED_FILES[2], 80, 0, 0, 0),
    ] {
        let ctx = room(&mut src, &tables, def, 0, level);
        let (file, t) = fallback(&ctx);
        assert_eq!(file, tiles_path(path));
        assert_eq!(
            (t.index, t.rarity, t.material_flags),
            (index, rarity, material)
        );
        assert_eq!(t.flags.iter().filter(|&&b| b == 7).count(), barriers);
        assert!(t.flags.iter().all(|&b| b == 0 || b == 7));
    }
}

#[test]
#[ignore = "requires installed game files"]
fn installed_barricade_farm_missing_floor_keeps_ds1_collision() {
    let mut src = source();
    let tables = PickTables::load(&mut src).unwrap();
    let rows = src.read("data/global/excel/lvlprest.txt").unwrap();
    let presets = PresetFiles::from_lvlprest_txt(&String::from_utf8_lossy(rows.bytes())).unwrap();
    let temp = tiles_path("expansion/siege/temptile.dt1");
    for file in [0, 2] {
        let mut ctx = room(&mut src, &tables, 939, file, 112);
        assert!(!ctx.list.iter().any(|(path, _)| path == &temp));
        let (path, t) = fallback(&ctx);
        assert_eq!(path, tiles_path(FIXED_FILES[2]));
        assert_eq!((t.index, t.material_flags, t.flags), (80, 0, [0; 25]));
        // Check the installed material rules separately from tile headers.
        // Neither the missing overlay nor its underlying floor paints a mask.
        let mut read =
            |p: &str| serde_json::from_slice::<Value>(src.read(p).unwrap().bytes()).unwrap();
        let hd = read(&presets.hd_preset(939, file).unwrap());
        assert!(hd["specialTiles"].as_object().unwrap().is_empty());
        let biome = read(hd["biomeFilename"].as_str().unwrap());
        let masks = read(biome["tileMaskFilename"].as_str().unwrap());
        let base = tiles_path("expansion/siege/building.dt1");
        for (lib, rules) in masks["path_masks"].as_object().unwrap() {
            let normalized = lib.replace('\\', "/").to_ascii_lowercase();
            if normalized == temp || normalized == path || normalized == base {
                assert!(rules.as_array().unwrap().is_empty(), "{lib}");
            }
        }
        let build = |c: &PresetTilePickCtx| {
            writer::preset_room_writer_with_ctx(
                c,
                112,
                [0, 0, 8, 8],
                3101,
                BorderPolicy::NoNeighbourBuilt,
            )
            .unwrap()
        };
        ctx.dt1_idx = Some(Arc::new(Dt1Index::build(&ctx.list)));
        let indexed = build(&ctx);
        assert!(
            indexed
                .entries
                .iter()
                .any(|e| e.tile == [1, 1] && e.dt1.as_ref() == Some(&base))
        );
        ctx.dt1_idx = None;
        assert_eq!(indexed, build(&ctx));
        let missing: Vec<_> = indexed
            .entries
            .iter()
            .filter(|e| e.dt1.is_none())
            .map(|e| e.tile)
            .collect();
        assert_eq!(
            missing,
            [[1, 1], [2, 1], [3, 1], [4, 1], [1, 2], [1, 3], [1, 4]]
        );
        // Remove just the hidden second floor in a private DS1 copy. These
        // entries still occupy writer positions but take no tile draws.
        let layer = Arc::make_mut(&mut ctx.ds1)
            .layers
            .iter_mut()
            .find(|l| l.kind == LayerKind::Floor && l.index == 1)
            .unwrap();
        assert_eq!(layer.values[10], 0x8300_27c2);
        layer.values.fill(0);
        let control = build(&ctx);
        assert_eq!(
            (indexed.draws, indexed.seed, indexed.high),
            (control.draws, control.seed, control.high)
        );
        assert_eq!(indexed.entries.len(), control.entries.len() + missing.len());

        let (_, piece) = collision(&mut src, 939, file);
        let mut blocked = 0;
        for tile in missing {
            let record = piece
                .records
                .iter()
                .find(|r| r.tile == tile && r.kind == 0 && r.style == 48)
                .unwrap();
            assert_eq!(record.status, Status::Invariant);
            assert_eq!(record.candidates.len(), 1);
            assert_eq!(record.candidates[0].0, temp);
            blocked += record
                .flags
                .unwrap()
                .iter()
                .filter(|&&b| b & 9 != 0)
                .count();
        }
        assert_eq!(blocked, 57);
        assert_eq!(coverage(piece.gate.as_ref().unwrap(), [1, 1]), (25, 4));
    }
}

#[test]
#[ignore = "requires installed game files"]
fn installed_summit_hidden_wall_compares_mask_and_ds1_sources() {
    let mut src = source();
    let tables = PickTables::load(&mut src).unwrap();
    // Same room type and masked libraries. The first is a hidden warp
    // marker. The second is a hidden orientation-zero wall, not a warp.
    for (def, level, x, y, orientation, raw) in [
        (1089, 120, 11, 25, 10, 0x8000_1781),
        (1091, 137, 9, 5, 0, 0x8010_1681),
    ] {
        let ctx = room(&mut src, &tables, def, 0, level);
        let cell = y * ctx.ds1.width as usize + x;
        assert_eq!(ctx.ds1.layers[2].values[cell], raw);
        assert_eq!(ctx.ds1.layers[3].values[cell], orientation as u32);
        let index = Dt1Index::build(&ctx.list);
        let mut rng = Rng::init(3101);
        let before = rng.clone();
        let (picked, refs) = pick_tile_indexed_raw(&ctx.list, &index, orientation, raw, &mut rng);
        assert!(picked.is_none() && refs.is_empty());
        let quiet = tables.warp_quiet(level).unwrap()[(raw >> 20 & 63) as usize];
        assert!(
            room_cell_build_indexed_nocands(
                &ctx.list,
                &index,
                orientation,
                raw,
                level,
                true,
                BorderPolicy::NoNeighbourBuilt,
                quiet,
                &mut rng
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(rng, before);
        let (layout, mut piece) = collision(&mut src, def, 0);
        let record = piece
            .records
            .iter_mut()
            .find(|r| r.tile == [x as i64, y as i64] && r.packed == raw)
            .unwrap();
        if orientation == 10 {
            assert_eq!(
                record.candidates,
                [(tiles_path("expansion/icecave/warps.dt1"), 0)]
            );
            assert_eq!(record.flags, Some([0; 25]));
            assert_eq!(coverage(piece.gate.as_ref().unwrap(), [x, y]), (25, 12));
            continue;
        }
        assert!(record.candidates.is_empty());
        assert_eq!(record.status, Status::Unresolved);
        assert_eq!(coverage(piece.gate.as_ref().unwrap(), [x, y]), (0, 10));
        // Diagnostic only. Applying a fallback to this single unresolved
        // record would leave the neighbouring wall geometry in force. This
        // does not establish that the server permits the other sub-tiles.
        let (path, t) = fallback(&ctx);
        assert_eq!(path, tiles_path(FIXED_FILES[2]));
        record.status = Status::Invariant;
        record.flags = Some(t.flags);
        let alternate = collision::piece_gate(&piece, 0, &layout, true).unwrap();
        assert_eq!(coverage(&alternate, [x, y]), (25, 10));
    }
}
