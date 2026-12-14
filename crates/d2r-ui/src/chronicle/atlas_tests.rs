use crate::assets::{Assets, GameReader, Sheet, sprite_path};
use d2r_assets::gamefiles::{self, GameFiles};
use d2r_assets::item_catalog::{ItemCatalog, ItemCode, RUNES};
use d2r_assets::pool::{Hash, hex, md5};
use std::collections::{BTreeMap, BTreeSet};

type Fingerprint = (u32, u32, Hash);

struct Frame {
    full: Fingerprint,
    visible: Option<Fingerprint>,
    bounds: [u32; 4],
}

fn checked(files: &GameFiles, path: &str) -> Vec<u8> {
    let bytes = files.read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(files.content_key_bytes(path), Some(md5(&bytes)), "{path}: content key");
    bytes
}

// Frame origins use the same stride as the UI. Never feed an out-of-range index to
// frame_rect, which otherwise clamps to the last frame and creates false matches.
fn fingerprint(sheet: &Sheet, index: u32) -> Frame {
    assert!(index < sheet.frames);
    let [x, y, w, h] = sheet.frame_rect(index);
    assert!(w > 0 && h > 0 && x + w <= sheet.strip_w && y + h <= sheet.h);
    let mut pixels = Vec::with_capacity(w as usize * h as usize * 4);
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for row in 0..h {
        let start = ((y + row) as usize * sheet.strip_w as usize + x as usize) * 4;
        let line = &sheet.rgba[start..start + w as usize * 4];
        pixels.extend_from_slice(line);
        for (col, p) in line.chunks_exact(4).enumerate() {
            if p[3] != 0 {
                left = left.min(col as u32);
                top = top.min(row);
                right = right.max(col as u32 + 1);
                bottom = bottom.max(row + 1);
            }
        }
    }
    let full = (w, h, md5(&pixels));
    if right == 0 {
        return Frame { full, visible: None, bounds: [0; 4] };
    }
    // A second comparison ignores only outer padding and RGB under zero alpha.
    // Keep every visible pixel and its alpha at original resolution.
    let mut crop = Vec::<u8>::new();
    for row in top..bottom {
        let offset = row as usize * w as usize;
        let line = &pixels[(offset + left as usize) * 4..(offset + right as usize) * 4];
        for p in line.chunks_exact(4) {
            crop.extend_from_slice(if p[3] == 0 { &[0; 4] } else { p });
        }
    }
    let bounds = [left, top, right - left, bottom - top];
    Frame { full, visible: Some((bounds[2], bounds[3], md5(&crop))), bounds }
}

fn describe(frame: &Frame) -> String {
    let crop = frame.visible.map(|(_, _, hash)| hex(&hash)).unwrap_or_else(|| "-".into());
    format!("{}x{}\t{}\t{:?}\t{}", frame.full.0, frame.full.1, hex(&frame.full.2), frame.bounds, crop)
}

fn atlas(files: &GameFiles, path: &str) -> Vec<Frame> {
    let bytes = checked(files, path);
    let header = d2r_assets::sprite::header(&bytes).unwrap();
    let sheet = Sheet::decode(path, &bytes).unwrap();
    println!("ATLAS\t{path}\tfile_md5={}\tformat={}\tstrip={}x{}\tframe={}x{}\tstride={}\tframes={}",
        hex(&md5(&bytes)), header.version, sheet.strip_w, sheet.h, sheet.frame_w, sheet.h, sheet.stride, sheet.frames);
    let mut groups = BTreeMap::<Hash, Vec<u32>>::new();
    let mut frames = Vec::new();
    for index in 0..sheet.frames {
        let frame = fingerprint(&sheet, index);
        groups.entry(frame.full.2).or_default().push(index);
        println!("FRAME\t{path}\t{index}\t{}", describe(&frame));
        frames.push(frame);
    }
    println!("DISTINCT\t{path}\t{}\tblank={}", groups.len(), frames.iter().filter(|f| f.visible.is_none()).count());
    for (hash, indices) in groups {
        println!("HASH\t{path}\t{}\t{indices:?}", hex(&hash));
    }
    frames
}

#[test]
#[ignore = "CPU diagnostic for installed build 95032 via D2R_GAME_FILES, use --nocapture"]
fn installed_95032_runeword_atlas() {
    let files = gamefiles::require();
    let marker = checked(files, "data/global/dataversionbuild.txt");
    assert_eq!(marker.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&marker).trim_ascii(), b"95032");
    let assets = Assets::load(Box::new(GameReader::new().unwrap())).unwrap();
    let panel = assets.layout("chroniclerunewordslistpanelhd.json");
    let base = panel["basedOn"].as_str().expect("runeword list base").to_ascii_lowercase();
    let widget = "ChronicleRunewordAtlas";
    let fields = assets.fields(&base, widget);
    let child = crate::jsonc::find(&panel, widget).expect("runeword atlas widget");
    let name = child["fields"]["filename"].as_str().or_else(|| fields["filename"].as_str()).unwrap();
    let hd = sprite_path(name);
    let low = format!("{}.lowend.sprite", hd.strip_suffix(".sprite").unwrap());
    println!("LAYOUT\t95032\t{base}\t{widget}\t{fields}\t{child}");
    println!("COLUMNS\tFRAME\tpath\tindex0\tWxH\trgba_md5\talpha_xywh\tvisible_md5");
    let mut sheets = vec![("hd", atlas(files, &hd))];
    if files.contains(&low) {
        sheets.push(("lowend", atlas(files, &low)));
    } else {
        println!("ABSENT\t{low}");
    }

    let catalog = ItemCatalog::load(files, "enUS");
    let raw = checked(files, "data/local/lng/strings/item-runes.json");
    let names: serde_json::Value = serde_json::from_slice(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw)).unwrap();
    let mut ids = BTreeMap::new();
    for entry in names.as_array().unwrap() {
        if let (Some(key), Some(id)) = (entry["Key"].as_str(), entry["id"].as_u64()) {
            ids.entry(key).or_insert(id);
        }
    }
    let raw = checked(files, RUNES);
    let text = std::str::from_utf8(&raw).unwrap().trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    let cols: Vec<_> = lines.next().unwrap().split('\t').collect();
    let column = |key: &str| cols.iter().position(|&s| s == key).unwrap_or_else(|| panic!("missing column {key}"));
    let name_col = column("Name");
    let complete = column("complete");
    let ingredients = ["Rune1", "Rune2", "Rune3", "Rune4", "Rune5", "Rune6"].map(column);
    let types = ["itype1", "itype2", "itype3", "itype4", "itype5", "itype6"].map(column);
    let mut seen = BTreeSet::new();
    let mut codes = BTreeSet::<&str>::new();
    let mut sequences = BTreeSet::new();
    let mut first = BTreeSet::new();
    let mut count = 0usize;
    println!("COLUMNS\tRECIPE\trow0\tcomplete0\tkey\tstring_id\tname_enUS\tordered_codes\tallowed_types\tfirst_inventory_path");
    for line in lines.filter(|s| !s.trim().is_empty()) {
        let cells: Vec<_> = line.split('\t').collect();
        let get = |i: usize| cells.get(i).copied().unwrap_or("").trim();
        if get(name_col) == "Expansion" { continue; }
        let row = count;
        count += 1;
        if get(complete) != "1" { continue; }
        let key = get(name_col);
        let id = u16::try_from(ids[key]).unwrap();
        let record = catalog.runeword(id).unwrap_or_else(|| panic!("unresolved {key} ({id})"));
        assert_eq!(record.key, key);
        assert_eq!(usize::from(record.row), row);
        let ordinal = seen.len();
        assert!(seen.insert(id), "duplicate complete string id {id}");
        let parts = ingredients.map(get);
        let used = parts.iter().position(|s| s.is_empty()).unwrap_or(parts.len());
        assert!(used > 0 && parts[used..].iter().all(|s| s.is_empty()), "{key}");
        let sequence = parts[..used].join(" ");
        let allowed = types.map(get).into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        codes.extend(parts[..used].iter().copied());
        first.insert(parts[0]);
        let item = catalog.resolve(&ItemCode::new(parts[0]).unwrap()).unwrap();
        println!("RECIPE\t{row}\t{ordinal}\t{key}\t{id}\t{:?}\t{sequence}\t{allowed}\t{}",
            record.display_name.as_deref().unwrap(), item.base_icon.hd.path().unwrap_or("-"));
        sequences.insert(sequence);
    }
    println!("TABLE\trows={count}\tcomplete={}\tsequences={}\trunes={}\tfirst_codes={}",
        seen.len(), sequences.len(), codes.len(), first.len());

    // Compare each ingredient with both atlas variants. An equal hash is a pixel
    // observation, never evidence of a particular recipe-to-frame selection rule.
    println!("COLUMNS\tRUNE\tcode\tletter\tpath\tindex0\tWxH\trgba_md5\talpha_xywh\tvisible_md5");
    println!("COLUMNS\tMATCH\tcode\tinventory_variant\tindex0\tatlas_variant\texact_frames0\tvisible_frames0");
    let mut unresolved = Vec::new();
    for code in codes {
        let item = catalog.resolve(&ItemCode::new(code).unwrap()).unwrap();
        for (variant, art) in [("hd", &item.base_icon.hd), ("lowend", &item.base_icon.hd_lowend)] {
            let Some(path) = art.path() else {
                println!("NO_ART\t{code}\t{variant}\t{art:?}");
                if variant == "hd" { unresolved.push(code); }
                continue;
            };
            let sheet = Sheet::decode(path, &checked(files, path)).unwrap();
            for index in 0..sheet.frames {
                let rune = fingerprint(&sheet, index);
                println!("RUNE\t{code}\t{:?}\t{path}\t{index}\t{}", item.rune_letter, describe(&rune));
                for (atlas_variant, frames) in &sheets {
                    let mut exact = Vec::new();
                    let mut visible = Vec::new();
                    for (i, frame) in frames.iter().enumerate() {
                        if rune.visible.is_some() && rune.full == frame.full { exact.push(i); }
                        if rune.visible.is_some() && rune.visible == frame.visible { visible.push(i); }
                    }
                    println!("MATCH\t{code}\t{variant}\t{index}\t{atlas_variant}\t{exact:?}\t{visible:?}");
                }
            }
        }
    }
    assert_eq!(seen.len(), 99);
    assert!(unresolved.is_empty(), "incomplete HD comparison: {unresolved:?}");
}
