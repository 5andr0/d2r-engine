//! Official Act I outdoor generator CLI.
//!
//!   outdoor_official --level cold-plains --seed 3101 --difficulty 0 [--out DIR] [--scale 8]
//!   outdoor_official --level act1 --seed 3101 --difficulty 0 [--out DIR] [--scale 4]
//!
//! Writes `<out>/<level>-s<seed>-d<diff>.plan.json` (the tile loader's `MapPlan`),
//! `.layout.json` (the generator's full record: rect, links, grids, rooms, seeds, draw
//! counts), `.warps.json` (warps.md § D1/E1: each room's warp-slot and waypoint flags, the
//! DS1 warp-slot cells, level points and warp points) and `.png` (a CPU overview drawn from
//! the pieces' DS1 cells).
//! `--level act1` generates every Act I outdoor level of the map seed (2-7, 17), writes their
//! plans, a world index `act1-s<seed>-d<diff>.world.json` (level id, name, act-tile origin and
//! size, plan file) for every level the link builder placed, and one stitched PNG at act
//! coordinates (one panel per connected group of levels, each panel labelled with its origin).
//! `--seed N` is the game's `-seed N` (seed pairing); plans come from
//! `seed_world::SeedGenerator`, the same path the viewer's `--seed` uses.
//! Game data is read from the extraction under `D2R_ROOT` (default: the repo root).

use std::path::PathBuf;

use d2r_assets::source::AssetSource;
use d2r_map::generation::outdoor_official::{load_preset_ds1, LevelLayout};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{difficulty_ref, level_ref, LevelKind, PlanOptions, SeedGenerator, SeedPlan, ACT1_MAZE, ACT1_OUTDOOR, ACT1_PRESET};

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut level = "cold-plains".to_string();
    let mut seed: u32 = 3101;
    let mut diff: usize = 0;
    let mut out = None;
    let mut scale: i32 = 8;
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let v = a.next().ok_or(format!("{k}: missing value"))?;
        match k.as_str() {
            "--level" => level = v,
            "--seed" => seed = v.parse()?,
            "--difficulty" => diff = difficulty_ref(&v).ok_or(format!("unknown difficulty {v}"))?,
            "--out" => out = Some(PathBuf::from(v)),
            "--scale" => scale = v.parse()?,
            _ => return Err(format!("unknown argument {k}").into()),
        }
    }
    let root = PathBuf::from(std::env::var("D2R_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let out = out.unwrap_or_else(|| root.join("S/coldplains1122/out"));
    std::fs::create_dir_all(&out)?;
    let mut g = SeedGenerator::open(&root)?;
    let user = UserSeed::CommandLine(seed);
    if level == "act1" {
        let s = if scale == 8 { 4 } else { scale };
        return run_act(&mut g, seed, diff, &out, s);
    }
    let lid = level_ref(&level).ok_or(format!("unknown level {level}"))?;
    let SeedPlan { plan, layout: lay, .. } = g.act1_level_plan(user, diff, lid, &PlanOptions::default())?;
    let stem = out.join(format!("{level}-s{seed}-d{diff}"));
    std::fs::write(stem.with_extension("plan.json"), serde_json::to_vec_pretty(&plan)?)?;
    std::fs::write(stem.with_extension("layout.json"), serde_json::to_vec_pretty(&lay)?)?;
    let warps = g.act1_level_warps(user, diff, &lay)?;
    std::fs::write(stem.with_extension("warps.json"), serde_json::to_vec_pretty(&warps)?)?;
    println!(
        "warps: {} rooms with warp-slot or waypoint bits, {} warp cells, {} level points, {} warp points {:?}",
        warps.rooms.iter().filter(|r| r.flags != 0).count(),
        warps.cells.len(),
        warps.level_points.len(),
        warps.points.len(),
        warps.points.iter().map(|p| p.subtile).collect::<Vec<_>>()
    );
    let png = stem.with_extension("png");
    g.with_act1(user, diff, |act, src| draw(src, act, &lay, scale, &png))??;
    println!(
        "level {} {} seed {} diff {}: rect {:?}, {}x{} cells, flags 0x{:X} -> 0x{:X}, window {} draws (seed out {:08X}:{:08X}), \
         rooms {} ({} pieces, {} out rooms), room draws {}, roads {}",
        lay.level,
        lay.name,
        seed,
        diff,
        lay.rect,
        lay.cells[0],
        lay.cells[1],
        lay.flags_in,
        lay.flags_out,
        lay.window_draws,
        lay.seed_window_out.low,
        lay.seed_window_out.high,
        lay.rooms.len(),
        lay.pieces.len(),
        lay.rooms.iter().filter(|r| r.piece.is_none()).count(),
        lay.room_draws,
        lay.roads.len()
    );
    println!("wrote {}", png.display());
    Ok(())
}

/// `--level act1`: all outdoor, preset and maze levels, their plans, the world index and the
/// stitched PNG (outdoor levels, the town and Monastery Gate: the act's outdoor grid).
fn run_act(g: &mut SeedGenerator, seed: u32, diff: usize, out: &std::path::Path, s: i32) -> Result<(), Box<dyn std::error::Error>> {
    let user = UserSeed::CommandLine(seed);
    let world = g.act1_world(user, diff)?;
    let mut lays = std::collections::BTreeMap::new();
    for (lid, name) in ACT1_OUTDOOR.into_iter().chain(ACT1_PRESET).chain(ACT1_MAZE) {
        let p = g.act1_level_plan(user, diff, lid, &PlanOptions::default())?;
        let file = format!("{name}-s{seed}-d{diff}.plan.json");
        std::fs::write(out.join(&file), serde_json::to_vec_pretty(&p.plan)?)?;
        lays.insert(lid, (p.layout, file));
    }
    g.with_act1(user, diff, |act, src| act_png(act, src, &world, &lays, seed, diff, out, s))?
}

/// The world index JSON and the stitched act PNG.
#[allow(clippy::too_many_arguments)]
fn act_png(
    act: &d2r_map::generation::outdoor_official::Act,
    src: &mut dyn AssetSource,
    world: &d2r_map::generation::seed_world::SeedWorld,
    lays: &std::collections::BTreeMap<i32, (LevelLayout, String)>,
    seed: u32,
    diff: usize,
    out: &std::path::Path,
    s: i32,
) -> Result<(), Box<dyn std::error::Error>> {
    // World index: every level the link builder placed (act tiles).
    let mut levels = Vec::new();
    for l in &world.levels {
        let lid = l.level;
        let g = lays.get(&lid);
        levels.push(serde_json::json!({
            "level": lid,
            "name": l.name,
            "originTiles": l.origin_tiles,
            "sizeTiles": l.size_tiles,
            "originSource": l.origin_source,
            "sizeCells": g.map(|(l, _)| serde_json::json!(l.cells)),
            "plan": g.map(|(_, f)| f.as_str()),
            "kind": match (g.is_some(), l.kind) {
                (true, LevelKind::Preset) => "preset (generated)",
                (true, LevelKind::Maze) => "maze (generated)",
                (true, _) => "outdoor (generated)",
                (false, _) => "not generated here (other generator)",
            },
        }));
    }
    let index = serde_json::json!({
        "act": 0,
        "mapSeed": seed,
        "difficulty": diff,
        "coordinates": "act tiles; originSource link-builder = the Act I outdoor grid, level-set-position = LevelSetPosition from the Depend level (off that grid), maze-rooms-bbox = the Barracks rooms placed against Outer Cloister; a level's plan has its own level-local frame",
        "levels": levels,
    });
    let stem = format!("act1-s{seed}-d{diff}");
    std::fs::write(out.join(format!("{stem}.world.json")), serde_json::to_vec_pretty(&index)?)?;

    // Panels: levels 1-7, 17 and 26 drawn; a gap over 256 tiles along x starts a new panel.
    let mut by_x: Vec<(i32, [i32; 4])> =
        act.rect.iter().filter(|(l, _)| (1..=7).contains(*l) || **l == 17 || **l == 26).map(|(l, r)| (*l, *r)).collect();
    by_x.sort_by_key(|(_, r)| r[0]);
    let mut panels: Vec<Vec<(i32, [i32; 4])>> = Vec::new();
    let mut right = i32::MIN;
    for (l, r) in by_x {
        if panels.is_empty() || r[0] > right.saturating_add(256) {
            panels.push(Vec::new());
        }
        right = right.max(r[0] + r[2]);
        panels.last_mut().unwrap().push((l, r));
    }
    let m = 8; // margin tiles
    let bbox: Vec<[i32; 4]> = panels
        .iter()
        .map(|p| {
            let x0 = p.iter().map(|(_, r)| r[0]).min().unwrap() - m;
            let y0 = p.iter().map(|(_, r)| r[1]).min().unwrap() - m;
            let x1 = p.iter().map(|(_, r)| r[0] + r[2]).max().unwrap() + m;
            let y1 = p.iter().map(|(_, r)| r[1] + r[3]).max().unwrap() + m;
            [x0, y0, x1 - x0, y1 - y0]
        })
        .collect();
    let gap = 24;
    let head = 40;
    let w = bbox.iter().map(|b| b[2] * s).sum::<i32>() + gap * (bbox.len() as i32 + 1);
    let h = bbox.iter().map(|b| b[3] * s).max().unwrap_or(0) + head + gap;
    let mut img = Img::new(w, h, [16, 16, 20]);
    let all: Vec<i32> = act.rect.keys().copied().collect();
    let nbr = |lid: i32| NBR[all.iter().position(|&l| l == lid).unwrap_or(0) % NBR.len()];
    let mut px0 = gap;
    for (p, b) in panels.iter().zip(&bbox) {
        img.fill(px0, head, b[2] * s, b[3] * s, [24, 24, 28]);
        // Panel label: its act-tile origin (x, y).
        img.text(px0, 8, 4, &format!("{} {}", b[0], b[1]), [200, 200, 200]);
        for &(lid, r) in p {
            let (lx, ly) = (px0 + (r[0] - b[0]) * s, head + (r[1] - b[1]) * s);
            match lays.get(&lid) {
                Some((lay, _)) => draw_level(&mut img, src, lay, s, lx, ly, &nbr)?,
                None => {
                    let c = nbr(lid);
                    img.fill(lx, ly, r[2] * s, r[3] * s, shade(c, -150));
                    img.rect(lx, ly, r[2] * s, r[3] * s, 2, shade(c, -40));
                    img.text(lx + 6, ly + 6, 4, &lid.to_string(), c);
                }
            }
        }
        px0 += b[2] * s + gap;
    }
    let png = out.join(format!("{stem}.png"));
    img.save(&png)?;
    for (lid, (lay, file)) in lays {
        println!("level {lid:>2} {:<16} origin {:?} size {}x{} -> {file}", lay.name, [lay.rect[0], lay.rect[1]], lay.rect[2], lay.rect[3]);
    }
    println!("wrote {} and {}", out.join(format!("{stem}.world.json")).display(), png.display());
    Ok(())
}

// ------------------------------------------------------------------------------------ overview

type Rgb = [u8; 3];

struct Img {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

impl Img {
    fn new(w: i32, h: i32, c: Rgb) -> Self {
        let mut px = Vec::with_capacity((w * h * 3) as usize);
        for _ in 0..w * h {
            px.extend_from_slice(&c);
        }
        Self { w, h, px }
    }
    fn set(&mut self, x: i32, y: i32, c: Rgb) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let i = ((y * self.w + x) * 3) as usize;
            self.px[i..i + 3].copy_from_slice(&c);
        }
    }
    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, t: i32, c: Rgb) {
        self.fill(x, y, w, t, c);
        self.fill(x, y + h - t, w, t, c);
        self.fill(x, y, t, h, c);
        self.fill(x + w - t, y, t, h, c);
    }
    fn line(&mut self, a: (i32, i32), b: (i32, i32), t: i32, c: Rgb) {
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
        for k in 0..=n {
            let x = a.0 + (b.0 - a.0) * k / n;
            let y = a.1 + (b.1 - a.1) * k / n;
            self.fill(x - t / 2, y - t / 2, t, t, c);
        }
    }
    /// 3x5 digit font, scaled by `s`.
    fn text(&mut self, x: i32, y: i32, s: i32, txt: &str, c: Rgb) {
        const G: [[u8; 5]; 10] = [
            [7, 5, 5, 5, 7],
            [2, 6, 2, 2, 7],
            [7, 1, 7, 4, 7],
            [7, 1, 7, 1, 7],
            [5, 5, 7, 1, 1],
            [7, 4, 7, 1, 7],
            [7, 4, 7, 5, 7],
            [7, 1, 1, 1, 1],
            [7, 5, 7, 5, 7],
            [7, 5, 7, 1, 7],
        ];
        let mut cx = x;
        for ch in txt.chars() {
            if let Some(d) = ch.to_digit(10) {
                for (r, bits) in G[d as usize].iter().enumerate() {
                    for col in 0..3 {
                        if bits & (4 >> col) != 0 {
                            self.fill(cx + col * s, y + r as i32 * s, s, s, c);
                        }
                    }
                }
            }
            cx += 4 * s;
        }
    }
    fn save(&self, p: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
        let f = std::io::BufWriter::new(std::fs::File::create(p)?);
        let mut e = png::Encoder::new(f, self.w as u32, self.h as u32);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(&self.px)?;
        Ok(())
    }
}

fn shade(c: Rgb, k: i32) -> Rgb {
    let f = |v: u8| (v as i32 + k).clamp(0, 255) as u8;
    [f(c[0]), f(c[1]), f(c[2])]
}

fn piece_color(def: i32) -> Rgb {
    match def {
        4..=15 => [104, 120, 70],     // wilderness border edge/corner
        16..=23 => [125, 92, 60],     // cliff border
        24 | 25 | 51 | 52 => [150, 60, 55], // cave entrances
        26 | 27 => [58, 104, 168],    // river
        28 => [160, 128, 80],         // bridge
        2 | 3 => [150, 150, 150],     // town transitions
        _ => [176, 132, 70],          // areas (cottages, camps, stones, ...)
    }
}

const NBR: [Rgb; 6] = [[230, 80, 80], [80, 200, 230], [230, 200, 60], [190, 90, 230], [90, 220, 120], [240, 140, 60]];

fn draw(src: &mut dyn AssetSource, act: &d2r_map::generation::outdoor_official::Act, lay: &LevelLayout, s: i32, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let m = 16 * s; // margin: 16 tiles of the neighbours
    let (lw, lh) = (lay.rect[2], lay.rect[3]);
    let mut img = Img::new(lw * s + 2 * m, lh * s + 2 * m, [24, 24, 28]);
    let (ox, oy) = (m - lay.rect[0] * s, m - lay.rect[1] * s); // act tile -> pixel
    // Neighbour levels (every level the act laid out), clipped to the margin.
    let nbr_color = |lid: i32| NBR[act.rect.keys().filter(|&&l| l != lay.level).position(|&l| l == lid).unwrap_or(0) % NBR.len()];
    for (&lid, r) in act.rect.iter() {
        if lid == lay.level {
            continue;
        }
        let (x0, y0) = ((r[0] * s + ox).max(0), (r[1] * s + oy).max(0));
        let (x1, y1) = (((r[0] + r[2]) * s + ox).min(img.w), ((r[1] + r[3]) * s + oy).min(img.h));
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let c = nbr_color(lid);
        img.fill(x0, y0, x1 - x0, y1 - y0, shade(c, -150));
        img.rect(x0, y0, x1 - x0, y1 - y0, 2, shade(c, -60));
        img.text(x0 + 4, y0 + 4, 3, &lid.to_string(), c);
    }
    draw_level(&mut img, src, lay, s, m, m, &nbr_color)?;
    img.save(path)
}

/// One level's cells, pieces (DS1 floor/wall/warp cells and objects), seams, waypoint,
/// shrines, roads and outline, with the level's top-left tile at pixel `(lx, ly)`.
fn draw_level(
    img: &mut Img,
    src: &mut dyn AssetSource,
    lay: &LevelLayout,
    s: i32,
    lx: i32,
    ly: i32,
    nbr: &dyn Fn(i32) -> Rgb,
) -> Result<(), Box<dyn std::error::Error>> {
    let (cw, ch) = (lay.cells[0], lay.cells[1]);
    let px = |cx: i32| lx + cx * 8 * s;
    let py = |cy: i32| ly + cy * 8 * s;
    // Cells: out rooms grass, covered cells void.
    for cy in 0..ch {
        for cx in 0..cw {
            // A preset level has no outdoor window grids: every cell is its instance's.
            let c = lay.grid_cell.get((cy * cw + cx) as usize).copied().unwrap_or(0x100);
            let col = if c & 0x200 != 0 {
                [60, 60, 60]
            } else if c & 0x100 != 0 {
                [16, 16, 18]
            } else {
                [78, 104, 52]
            };
            img.fill(px(cx), py(cy), 8 * s, 8 * s, col);
            if c & 0x80 != 0 && c & 0x200 == 0 {
                // road cell of the search grid
                img.fill(px(cx) + 3 * s, py(cy) + 3 * s, 2 * s, 2 * s, [120, 110, 70]);
            }
        }
    }
    // Pieces from their DS1 cells.
    for p in &lay.pieces {
        let base = piece_color(p.def);
        // Maze instances lie at any tile offset (`origin`); others at their cell.
        let o = p.origin.unwrap_or([p.cell[0] * 8, p.cell[1] * 8]);
        let (x0, y0) = (lx + o[0] * s, ly + o[1] * s);
        let [sx, sy] = p.instance_size.unwrap_or(p.size_tiles);
        let ds1 = if p.ds1.is_empty() || p.ds1 == "0" { None } else { load_preset_ds1(src, &p.ds1).ok() };
        match &ds1 {
            Some(d) => {
                for ty in 0..sy.min(d.height) {
                    for tx in 0..sx.min(d.width) {
                        let i = (ty * d.width + tx) as usize;
                        let f = d.floor0.get(i).copied().unwrap_or(0);
                        let w = d.wall0.get(i).copied().unwrap_or(0);
                        let o = d.orient0.get(i).copied().unwrap_or(0) & 0xFF;
                        let mut c = if f != 0 {
                            shade(base, ((f >> 20) & 0x3F) as i32 % 5 * 6 - 12)
                        } else {
                            shade(base, -70)
                        };
                        if w != 0 {
                            c = shade(base, -95);
                        }
                        if o == 10 || o == 11 {
                            c = [230, 60, 230]; // warp cell
                        }
                        img.fill(x0 + tx * s, y0 + ty * s, s, s, c);
                    }
                }
                for &(typ, _id, x, y) in &d.objects {
                    let (x, y) = (x as i32 * s / 5, y as i32 * s / 5);
                    let c = if typ == 1 { [235, 70, 60] } else { [250, 230, 90] };
                    img.fill(x0 + x - 1, y0 + y - 1, 3.max(s / 3), 3.max(s / 3), c);
                }
            }
            None => img.fill(x0, y0, sx * s, sy * s, shade(base, -40)),
        }
        let edge = if matches!(p.def, 24 | 25 | 51 | 52) { ([255, 60, 60], 3) } else { ([10, 10, 10], 1) };
        img.rect(x0, y0, sx * s, sy * s, edge.1, edge.0);
    }
    // Faint cell grid.
    for cx in 0..=cw {
        img.fill(px(cx), ly, 1, ch * 8 * s, [40, 40, 44]);
    }
    for cy in 0..=ch {
        img.fill(lx, py(cy), cw * 8 * s, 1, [40, 40, 44]);
    }
    // Seam cells: warp slot bit 0x10 << k, coloured by the neighbour level.
    for cy in 0..ch {
        for cx in 0..cw {
            let g = lay.grid0.get((cy * cw + cx) as usize).copied().unwrap_or(0);
            for slot in 0..8 {
                if g & (0x10 << slot) != 0 {
                    img.rect(px(cx) + 2, py(cy) + 2, 8 * s - 4, 8 * s - 4, 3, nbr(lay.vis[slot]));
                }
            }
            let c = lay.grid_cell.get((cy * cw + cx) as usize).copied().unwrap_or(0);
            if c & 0x400 != 0 {
                // seam opening (index 3/4 border piece)
                img.fill(px(cx) + 2 * s, py(cy) + 2 * s, 4 * s, 4 * s, [255, 255, 255]);
            }
            if g & 0x30000 != 0 {
                // waypoint room
                img.rect(px(cx) + s, py(cy) + s, 6 * s, 6 * s, 3, [60, 230, 255]);
                img.fill(px(cx) + 3 * s, py(cy) + 3 * s, 2 * s, 2 * s, [60, 230, 255]);
            }
            if g & 0xF000 != 0 {
                // shrine room
                img.rect(px(cx) + 2 * s, py(cy) + 2 * s, 4 * s, 4 * s, 3, [200, 110, 255]);
            }
        }
    }
    // Roads (level-local tiles).
    for road in &lay.roads {
        for w in road.windows(2) {
            img.line((lx + w[0][0] * s, ly + w[0][1] * s), (lx + w[1][0] * s, ly + w[1][1] * s), 3.max(s / 2), [214, 180, 110]);
        }
    }
    // Level outline and the level id.
    img.rect(lx - 2, ly - 2, lay.rect[2] * s + 4, lay.rect[3] * s + 4, 2, [240, 240, 240]);
    img.text(lx + 6, ly + 6, 4, &lay.level.to_string(), [240, 240, 240]);
    Ok(())
}
