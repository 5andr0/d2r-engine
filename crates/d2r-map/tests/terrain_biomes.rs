//! terrain_packet: terrain base packet per biome, from the installed game only. For every
//! `data/hd/env/biome/<stem>.json` in the storage: CB4 + stored arrays t10..t13, t34 built by the
//! game's rules, or the rule that refuses. The priority biomes are also built as the full RGBA8
//! packet and parsed as the window producer's base packet; `act1_outdoors` must equal the
//! unparameterized build byte for byte.
//!
//! Needs the installed game files (`D2R_GAME_FILES`). Report table:
//! `D2R_TERRAIN_BIOME_REPORT=<file.tsv>` (optional). Run:
//! `cargo test -p d2r-map --profile iter --test terrain_biomes -- --nocapture`.
use d2r_map::generation::terrain_cache::BasePacket;
use d2r_map::terrain_packet::{biome_parts, build, build_biome, ACT1_OUTDOORS};
use std::sync::Arc;
use std::time::Instant;

const PRIORITY: [&str; 8] = ["act1_outdoors", "act1_caves", "act1_crypt", "act2_outdoors", "act2_tomb", "act3_jungle", "act4_lava", "expansion_icecave"];

#[test]
fn base_packet_per_biome() {
    let gf = d2r_assets::gamefiles::require();
    let mut read = |rel: &str| gf.read(rel).map(Arc::from);
    let mut stems: Vec<String> = gf
        .paths()
        .filter_map(|p| p.to_ascii_lowercase().strip_prefix("data/hd/env/biome/")?.strip_suffix(".json").map(str::to_owned))
        .filter(|s| !s.contains('/'))
        .collect();
    stems.sort();
    stems.dedup();
    assert!(stems.iter().any(|s| s == ACT1_OUTDOORS), "storage lists no act1_outdoors biome");

    let mut rows = vec!["biome\tresult\tlayers\tt10..t13 (w,h,mips,format)\tstored MiB\tRGBA8 MiB\tdetail".to_owned()];
    let (mut ok, mut refused) = (0, 0);
    for stem in &stems {
        match biome_parts(stem, &mut read) {
            Ok((cb4, arrays)) => {
                ok += 1;
                let layers = u32::from_le_bytes(cb4[656..660].try_into().unwrap());
                let shapes: Vec<String> = arrays.iter().filter(|a| a.slot != 34).map(|a| format!("{}x{},{},{}", a.width, a.height, a.mips, a.source_format)).collect();
                let stored: u64 = arrays.iter().map(|a| a.stored_bytes()).sum();
                let rgba: u64 = arrays.iter().map(|a| (0..a.mips).map(|m| { let (w, h) = a.level_size(m); u64::from(w) * u64::from(h) * 4 }).sum::<u64>() * u64::from(a.layers())).sum();
                rows.push(format!("{stem}\tbuilds\t{layers}\t{}\t{:.1}\t{:.1}\t", shapes.join(" "), stored as f64 / 1048576.0, rgba as f64 / 1048576.0));
            }
            Err(e) => {
                refused += 1;
                rows.push(format!("{stem}\tREFUSED\t\t\t\t\t{}", e.0));
            }
        }
    }
    for r in &rows {
        eprintln!("{r}");
    }
    eprintln!("terrain biomes: {} in storage, {ok} build, {refused} refused", stems.len());
    if let Some(p) = std::env::var_os("D2R_TERRAIN_BIOME_REPORT") {
        std::fs::write(p, rows.join("\n") + "\n").unwrap();
    }

    // Priority biomes: full packet, parsed as the window producer reads it.
    for stem in PRIORITY {
        let t = Instant::now();
        match build_biome(stem, &mut read, &mut |_, _| {}) {
            Ok(packet) => {
                let len = packet.len();
                let base = BasePacket::parse(packet.into()).unwrap_or_else(|e| panic!("{stem}: window producer refuses the packet: {e:?}"));
                let slots: Vec<(u32, u32)> = base.arrays.iter().map(|a| (a.slot, a.layers)).collect();
                eprintln!("PRIORITY {stem}: {len} B in {:.2} s, parses, (slot, layers) {slots:?}", t.elapsed().as_secs_f64());
            }
            Err(e) => eprintln!("PRIORITY {stem}: REFUSED {}", e.0),
        }
    }
    let a = build_biome(ACT1_OUTDOORS, &mut read, &mut |_, _| {}).unwrap();
    let b = build(&mut read).unwrap();
    assert!(a == b, "act1_outdoors per-biome packet differs from build()");
    eprintln!("act1_outdoors: per-biome packet == build() ({} B)", a.len());
}
