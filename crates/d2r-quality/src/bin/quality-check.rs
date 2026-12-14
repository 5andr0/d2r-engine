//! quality-check: one launch over the installed game's storage index.
//!
//! - Parses `data/hd/model_lod_desc.bin` and matches every group to the installed `*.model` files.
//! - Checks the availability bits against the `_lodN` files that exist.
//! - Resolves every declared model at the four tiers and compares the VeryHigh result with the viewer's fixed
//!   `<stem>_lod0.model`.
//! - Counts the textures that Texture Quality can reduce.
//!
//! Needs `D2R_GAME_FILES` (default `%LOCALAPPDATA%/D2RVS/cache`). Prints a plain report; exit code 1 on a
//! contract failure.
use d2r_quality::{lod, texture, QualitySettings, Row};
use std::collections::{BTreeMap, BTreeSet};

fn split_lod(path: &str) -> Option<(String, u8)> {
    let dot = path.rfind('.')?;
    let b = path.as_bytes();
    (dot >= 5 && &b[dot - 5..dot - 1] == b"_lod" && b[dot - 1].is_ascii_digit())
        .then(|| (format!("{}{}", &path[..dot - 5], &path[dot..]), b[dot - 1] - b'0'))
}

fn main() {
    if std::env::var_os(d2r_assets::gamefiles::ENV).is_none() {
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            // SAFETY: single-threaded start, before any other thread exists.
            unsafe { std::env::set_var(d2r_assets::gamefiles::ENV, std::path::Path::new(&l).join("D2RVS/cache")) };
        }
    }
    let files = match d2r_assets::gamefiles::init_from_env() {
        Ok(Some(f)) => f,
        other => {
            eprintln!("quality-check: GameFiles unavailable: {:?}", other.err());
            std::process::exit(2);
        }
    };
    let mut fail = Vec::new();
    let bytes = files.read(lod::PATH).expect("read model_lod_desc.bin");
    use sha2::Digest;
    let sha: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let table = lod::LodTable::parse(&bytes).expect("parse");
    println!("table {} bytes sha256 {sha} groups {}", bytes.len(), table.groups.len());
    for g in &table.groups {
        if g.available.count_ones() != g.view_count {
            fail.push(format!("group {:08x}: availability popcount != view count", g.key));
        }
    }

    // Installed models: declared path -> LOD files present; plain files.
    let mut lods: BTreeMap<String, BTreeSet<u8>> = BTreeMap::new();
    let mut plain: BTreeSet<String> = BTreeSet::new();
    let mut textures = (0usize, 0usize);
    for p in files.paths() {
        if p.ends_with(".model") {
            match split_lod(p) {
                Some((d, l)) => {
                    lods.entry(d).or_default().insert(l);
                }
                None => {
                    plain.insert(p.to_string());
                }
            }
        } else if p.ends_with(".texture") {
            textures.0 += 1;
            textures.1 += texture::eligible(p) as usize;
        }
    }
    println!("installed: {} declared models with _lodN files, {} plain .model files", lods.len(), plain.len());
    println!("textures: {} .texture files, {} under the Texture Quality prefixes", textures.0, textures.1);

    // Match groups by key.
    let mut by_key: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
    for d in lods.keys().chain(plain.iter()) {
        by_key.entry(lod::key(d)).or_default().push(d);
    }
    let (mut matched, mut unmatched, mut collisions, mut mask_bad) = (0, 0, 0, 0);
    let mut classes: BTreeMap<(bool, String), usize> = BTreeMap::new();
    let mut avail_class: BTreeMap<(bool, u8), usize> = BTreeMap::new();
    let mut examples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for g in &table.groups {
        *avail_class.entry((g.environment(), g.available)).or_default() += 1;
        let Some(names) = by_key.get(&g.key) else {
            unmatched += 1;
            continue;
        };
        if names.len() > 1 {
            collisions += 1;
        }
        matched += 1;
        let d = names[0];
        let top: String = d.split('/').take(4).collect::<Vec<_>>().join("/");
        *classes.entry((g.environment(), format!("{top} class {}", g.class))).or_default() += 1;
        let present: u8 = lods.get(d).map_or(0, |s| s.iter().fold(0u8, |m, l| m | (1 << (l + 1))));
        if present != g.available {
            mask_bad += 1;
            let e = examples.entry("availability != files".into()).or_default();
            if e.len() < 8 {
                e.push(format!("{d}: bits {:#04x} files {:#04x}", g.available, present));
            }
        }
        if g.available & 2 == 0 {
            let e = examples.entry(format!("no LOD0 (bits {:#04x})", g.available)).or_default();
            if e.len() < 6 {
                e.push(format!("{d} plain-file-present={}", plain.contains(d)));
            }
        }
    }
    println!("groups matched {matched}, unmatched {unmatched}, key collisions {collisions}, availability mismatches {mask_bad}");
    let unlisted = lods.keys().filter(|d| table.find(d).is_none()).count();
    println!("declared models with _lodN files but no group: {unlisted}");
    println!("-- class (environment?, availability) census");
    for ((e, a), n) in &avail_class {
        println!("  env={e} bits={a:#04x} groups={n}");
    }
    println!("-- class by path prefix (matched groups)");
    for ((e, k), n) in &classes {
        println!("  env={e} {k}: {n}");
    }
    for (k, v) in &examples {
        println!("-- {k}");
        for x in v {
            println!("  {x}");
        }
    }

    // Tier resolution of every declared model; compare VeryHigh with the viewer's fixed `_lod0`.
    let mut per_tier: BTreeMap<u8, BTreeMap<String, usize>> = BTreeMap::new();
    let mut viewer_diff = Vec::new();
    for d in lods.keys() {
        for v in 2..=5u8 {
            let mut s = QualitySettings::default();
            s.set(Row::CharacterDetail, v as i64);
            s.set(Row::EnvironmentDetail, v as i64);
            let r = lod::resolve(&table, d, None, s.character_lod(), s.environment_lod());
            let label = r.lod.map_or("as given".to_string(), |l| format!("lod{l}"));
            *per_tier.entry(v).or_default().entry(label).or_default() += 1;
            if v == 5 {
                let viewer = format!("{}_lod0.model", d.strip_suffix(".model").unwrap_or(d));
                if r.path != viewer {
                    viewer_diff.push(format!("{d} -> {} (viewer {viewer})", r.path));
                }
            }
        }
    }
    println!("-- resolved LOD per tier (declared models with _lodN files)");
    for (v, m) in &per_tier {
        println!("  {} {}: {:?}", Row::EnvironmentDetail.word(*v), v, m);
    }
    println!("-- VeryHigh: resolver differs from the viewer's fixed _lod0 for {} models", viewer_diff.len());
    for x in viewer_diff.iter().take(20) {
        println!("  {x}");
    }
    for stem in [
        "data/hd/env/model/ui/ui_act2_vignette/ui_act2_vignette_terrain.model",
        "data/hd/env/model/ui/ui_act2_vignette/architecture/ui_entrance01.model",
    ] {
        let g = table.find(stem);
        println!(
            "act2 {stem}: group {:?} files {:?} VeryHigh -> {:?}",
            g.map(|g| (g.available, g.class, g.environment())),
            lods.get(stem),
            lod::resolve(&table, stem, None, 0, 0)
        );
    }

    if !fail.is_empty() {
        for f in fail.iter().take(20) {
            println!("FAIL {f}");
        }
        std::process::exit(1);
    }
    println!("quality-check: OK");
}
