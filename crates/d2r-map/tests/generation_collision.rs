//! Compare d2r-map's `src/generation/collision.rs` output per piece with the generated region-5 static collision gate.
//! The region-5 bytes are the OFF path of the bit-17 rule (`D2R_UNWALKABLE_WALL=0`, bit-17 records
//! unknown). The ON path (default; SOURCE classic InitTileData: bit 17 -> wall 0x1 on all 25 sub-tiles) has its own
//! expected bytes below. Bit 16 (missile barrier 0x4) is on in both; region 5 has no bit-16 record.
//! Reads original/derived data from the main repo at run time; skips if absent.
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::collision::*;
use d2r_map::generation::floors::{FloorReader, FloorTables, ensure_preset_rooms, piece_floors};
use d2r_map::generation::layout::LayoutTables;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

/// Region-5 `collision/source-candidates.json` summary + gate block (read once, constants).
const REGION_RECORDS: usize = 24049;
const REGION_INVARIANT: usize = 23979;
const REGION_VARIANT_DEPENDENT: usize = 70;
const REGION_LIBRARIES: usize = 12;
const REGION_KNOWN: usize = 476125;
const REGION_BLOCKED_KNOWN: usize = 188978;
const REGION_SHA256: &str = "0e228489d911fad93eb369b83699896fb8f4a622fd98338d042e42c9127c9cb8";
/// bmcol ON path (bit 17 -> wall 0x1, known): joined pieces 0..4.
const REGION_ON_SHA256: &str = "efa2cb6b4c8b8352c53dbe510b8bb94bcbd7e4554c9d381a543319a56c605d15";
const REGION_ON_KNOWN: usize = 476650;
const REGION_ON_BLOCKED_KNOWN: usize = 189503;
/// Cells that the ON path makes known (all carry 0x1) and, of those, cells that gain the missile barrier 0x4 (where
/// CollideType 3 missiles newly stop under the default `UnknownPolicy::Block`).
const REGION_ON_NEWLY_KNOWN: usize = 525;
const REGION_ON_GAIN_BARRIER: usize = 0;

#[test]
fn dt1_flags_row_order() {
    let mut b = vec![0u8; 276 + 96];
    b[0] = 7;
    b[4] = 6;
    b[268] = 1;
    b[272..276].copy_from_slice(&276u32.to_le_bytes());
    let h = 276;
    for k in 0..25 {
        b[h + 40 + k] = k as u8;
    }
    let t = parse_dt1_collision(&b).unwrap();
    // Header stores the bottom row first.
    assert_eq!(&t[0].flags[..5], &[20, 21, 22, 23, 24]);
    assert_eq!(&t[0].flags[20..], &[0, 1, 2, 3, 4]);
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn pieces_match_region5_static_gate() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let gate_path = e.join("pipeline17/region-5/collision/static-gate.bin");
    assert!(gate_path.exists(), "missing private input: {} absent", gate_path.display());
    let region = std::fs::read(&gate_path).unwrap();
    assert_eq!(&region[..8], MAGIC);
    let rw = u32::from_le_bytes(region[8..12].try_into().unwrap()) as usize;
    let rh = u32::from_le_bytes(region[12..16].try_into().unwrap()) as usize;
    let n = rw * rh;
    let (rflags, rknown) = (&region[16..16 + n], &region[16 + n..16 + 2 * n]);

    let t = Instant::now();
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let floor_tables = FloorTables::load(&mut roots).unwrap();
    let tables = CollisionTables::load(&mut roots).unwrap();
    let mut folder = Roots::layout(&r).unwrap();
    let layout_tables = LayoutTables::load(&mut folder).unwrap();
    eprintln!("tables loaded in {:?}", t.elapsed());
    let mut roots2 = Roots::from_window_sources(&r).unwrap();
    let mut freader = FloorReader::new(&mut roots);
    let mut reader = CollisionReader::new(&mut roots2);

    let mut gates = Vec::new();
    let mut on_gates = Vec::new();
    let (mut newly_known, mut ct3_pass, mut bit16, mut bit17) = (0usize, 0usize, 0usize, 0usize);
    let (mut records, mut statuses, mut libraries) = (0, BTreeMap::new(), BTreeSet::new());
    for i in 0..5i64 {
        let chunk = read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")));
        let layout = ensure_preset_rooms(&chunk["layout"], &layout_tables).unwrap();
        let floors = piece_floors(&layout, i, [1024, 1024], &floor_tables, &mut freader).unwrap();
        let t = Instant::now();
        let p = piece_collision(&chunk["layout"], i, &floors, &tables, &mut reader).unwrap();
        let dt = t.elapsed();
        assert!(p.gaps.is_empty(), "piece {i} gaps {:?}", p.gaps);
        let off = piece_gate(&p, i, &chunk["layout"], false).unwrap();
        let on = piece_gate(&p, i, &chunk["layout"], true).unwrap();
        assert_eq!(p.gate.as_ref(), Some(if unwalkable_wall_on() { &on } else { &off }), "piece {i} default gate follows the switch");
        bit16 += p.records.iter().filter(|r| r.packed & FILL_LOS_BIT != 0).count();
        bit17 += p.records.iter().filter(|r| r.packed & GATE_REJECT_BIT != 0).count();
        for (k, (&a, &b)) in off.known.iter().zip(&on.known).enumerate() {
            if a == 0 && b == 1 {
                assert_eq!(on.flags[k] & UNWALKABLE_FLAGS, UNWALKABLE_FLAGS, "piece {i} cell {k}: newly known without the wall bit");
                newly_known += 1;
                ct3_pass += usize::from(off.flags[k] & FILL_LOS_FLAGS == 0 && on.flags[k] & FILL_LOS_FLAGS != 0);
            }
        }
        let g = &off;
        assert_eq!(g.origin, [320 * i, 0]);
        assert_eq!((g.width as usize, g.height as usize), (320, rh));
        let x0 = g.origin[0] as usize;
        let (mut df, mut dk) = (0, 0);
        for z in 0..rh {
            for x in 0..320 {
                let (a, b) = (z * 320 + x, z * rw + x0 + x);
                df += usize::from(g.flags[a] != rflags[b]);
                dk += usize::from(g.known[a] != rknown[b]);
            }
        }
        let st = p.statuses();
        eprintln!(
            "piece {i}: {} records {:?}, {} libraries, known {} blockedKnown {}; flag diffs {df}, known diffs {dk}; {:?}",
            p.records.len(),
            st,
            p.receipts.len(),
            g.known_count(),
            g.blocked_known(),
            dt
        );
        assert_eq!((df, dk), (0, 0), "piece {i} gate differs from region-5 static-gate.bin");
        records += p.records.len();
        for (k, v) in st {
            *statuses.entry(k).or_insert(0) += v;
        }
        libraries.extend(p.receipts.keys().cloned());
        gates.push(off);
        on_gates.push(on);
    }
    let joined = join_bmcol(&gates).unwrap();
    assert_eq!(joined, region, "pieces 0..4 joined == region-5 static-gate.bin");
    let sha = format!("{:x}", Sha256::digest(&joined));
    assert_eq!(sha, REGION_SHA256);
    assert_eq!(records, REGION_RECORDS);
    assert_eq!(statuses.get(&Status::Invariant).copied().unwrap_or(0), REGION_INVARIANT);
    assert_eq!(statuses.get(&Status::VariantDependent).copied().unwrap_or(0), REGION_VARIANT_DEPENDENT);
    assert_eq!(statuses.get(&Status::Unresolved), None);
    assert_eq!(libraries.len(), REGION_LIBRARIES);
    assert_eq!(gates.iter().map(PieceGate::known_count).sum::<usize>(), REGION_KNOWN);
    assert_eq!(gates.iter().map(PieceGate::blocked_known).sum::<usize>(), REGION_BLOCKED_KNOWN);
    eprintln!("joined pieces 0..4 byte-equal region-5 static-gate.bin ({} B, sha256 {sha})", joined.len());
    let on_joined = join_bmcol(&on_gates).unwrap();
    let on_sha = format!("{:x}", Sha256::digest(&on_joined));
    let (on_known, on_blocked) = (on_gates.iter().map(PieceGate::known_count).sum::<usize>(), on_gates.iter().map(PieceGate::blocked_known).sum::<usize>());
    eprintln!(
        "bmcol ON path: {bit16} bit-16 records, {bit17} bit-17 records; known {on_known} blockedKnown {on_blocked}; newly known {newly_known}, of those {ct3_pass} gain 0x4; sha256 {on_sha}"
    );
    assert_eq!(bit16, 0, "region 5 has no bit-16 record (the OFF parity would change otherwise)");
    assert_eq!(on_sha, REGION_ON_SHA256);
    assert_eq!((on_known, on_blocked), (REGION_ON_KNOWN, REGION_ON_BLOCKED_KNOWN));
    assert_eq!((newly_known, ct3_pass), (REGION_ON_NEWLY_KNOWN, REGION_ON_GAIN_BARRIER));
    assert_eq!(on_known - REGION_KNOWN, newly_known);

    // Warm caches replay identically.
    let chunk = read(e.join("pipeline17/source-world/pieces/chunk-0.json"));
    let layout = ensure_preset_rooms(&chunk["layout"], &layout_tables).unwrap();
    let floors = piece_floors(&layout, 0, [1024, 1024], &floor_tables, &mut freader).unwrap();
    let t = Instant::now();
    let a = piece_collision(&chunk["layout"], 0, &floors, &tables, &mut reader).unwrap();
    eprintln!("warm piece 0 in {:?}", t.elapsed());
    assert_eq!(piece_gate(&a, 0, &chunk["layout"], false).as_ref().ok(), Some(&gates[0]));
    assert_eq!(piece_gate(&a, 0, &chunk["layout"], true).as_ref().ok(), Some(&on_gates[0]));
}
