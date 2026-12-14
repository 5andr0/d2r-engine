//! `DRLG_ActCreate` for Acts I-V: the act seed draws, the act link setup and
//! the Act III jungle layout. CPU model of the pinned public specification
//! `docs/specs/rng/seeds.md` step 3, `docs/specs/drlg/warps.md` § A-C and
//! `docs/specs/drlg/outdoor.md` § J1-J3. Grades are the specification's: `[C]` corroborated
//! by logged 1.14d runs, `[I]` inferred. D2R parity is unverified.
//!
//! Every act of a game gets the same map seed, so every act has the same `levelSeedBase`
//! (step 3b): a level's seed depends only on the map seed and its id. The act-specific draws
//! (3c) and the link setup (3d) come after it.
//!
//! - Act I: tables `0x006F0750` / `0x006F0840` (checks 1A / 1B), `LevelBorderAdj(1..17)`.
//! - Act II: two distinct tomb ids (3c), tables `0x006F0930` / `0x006F0A20` (plain checks),
//!   `LevelBorderAdj(40..46)`; Lut Gholein's preset index is Rocky Waste's side.
//! - Act III: the gate bit (3c), level 75 at its `Levels` offset, the jungle layout on the act
//!   seed itself, the Kurast stack, `LevelSeamsByTouch(75, 83)`, `LevelBorderAdj(75..83)`.
//! - Act IV: tables `0x006F0C00` / `0x006F0CF0` (plain), the Outer Steppes pick flag into level
//!   104's outdoor data, `LevelBorderAdj(103..106)`.
//! - Act V: tables `0x006F0DE0` / `0x006F0ED0` (no check), the seams by touch, then table
//!   `0x006F0B10` (check 5C); the builder writes no seams in Act V.
//!
//! UNRESOLVED: which of the two Act II tomb fields is the real tomb (their readers are not
//! modelled).
use super::outdoor_official::{
    act1_links, act_new, chk_plain, level_border_adj, link_build, Act, GenError, Rect, Tables, R, T2, T3, T4, T5, T6, T7,
    T8,
};

fn fatal<T>(s: impl Into<String>) -> R<T> {
    Err(GenError::Fatal(s.into()))
}

/// `DRLG_ActCreate(actIndex, mapSeed)` up to the end of `ActLinkInit` (rng/seeds step 3,
/// warps.md § A1). `index` is 0-based (Act I = 0). [C]
pub fn act_create(t: &Tables, map_seed: u32, diff: usize, index: u8) -> R<Act<'_>> {
    let mut act = act_new(t, map_seed, diff, index);
    // 3c. Act-specific draws.
    match index {
        1 => loop {
            let a = act.seed.step() % 7;
            let b = act.seed.step() % 7;
            if a != b {
                act.tombs = Some([a as i32 + 66, b as i32 + 66]);
                break;
            }
        },
        2 => act.act3_bit = Some(act.seed.step() & 1),
        _ => {}
    }
    // 3d. ActLinkInit.
    match index {
        0 => act1_links(&mut act)?,
        1 => {
            link_build(&mut act, &T2, Some(chk_plain))?;
            link_build(&mut act, &T3, Some(chk_plain))?;
            level_border_adj(&mut act, 40, 46);
        }
        2 => {
            let l = t.level(75)?;
            act.rect.insert(75, [l.ox, l.oy, l.sx[diff], l.sy[diff]]);
            let l78 = jungle_layout(&mut act)?;
            kurast_stack(&mut act, l78)?;
            seams_by_touch(&mut act, 75, 83)?;
            level_border_adj(&mut act, 75, 83);
        }
        3 => {
            let mut flag = link_build(&mut act, &T5, Some(chk_plain))?;
            flag |= link_build(&mut act, &T6, Some(chk_plain))?;
            *act.oflags.entry(104).or_insert(0) |= flag;
            level_border_adj(&mut act, 103, 106);
        }
        4 => {
            link_build(&mut act, &T7, None)?;
            link_build(&mut act, &T8, None)?;
            seams_by_touch(&mut act, 111, 112)?;
            level_border_adj(&mut act, 111, 112);
            seams_by_touch(&mut act, 110, 111)?;
            seams_by_touch(&mut act, 109, 110)?;
            link_build(&mut act, &T4, Some(chk_plain))?;
        }
        _ => return fatal(format!("act index {index}")),
    }
    Ok(act)
}

/// `RectTouch(A, B, t = -1)`: the rects share an edge segment, not just a corner. [C]
/// (warps.md § C3)
pub fn rect_touch(a: &Rect, b: &Rect) -> bool {
    let gx = if a[0] <= b[0] { b[0] - a[2] - a[0] } else { a[0] - b[2] - b[0] };
    let gy = if a[1] <= b[1] { b[1] - a[3] - a[1] } else { a[1] - b[3] - b[1] };
    (gx == 0 && gy <= -1) || (gy == 0 && gx <= -1)
}

/// `LevelSeamsByTouch(lo, hi)`: a walkable seam both ways between touching levels. [C]
/// (warps.md § C3)
fn seams_by_touch(act: &mut Act, lo: i32, hi: i32) -> R<()> {
    for a in lo..=hi {
        let Some(ra) = act.rect.get(&a).copied() else {
            return Err(GenError::Unresolved(format!("LevelSeamsByTouch({lo}, {hi}): level {a} has no rect")));
        };
        act.ensure_link_node(a);
        for b in lo..=hi {
            if b == a {
                continue;
            }
            let Some(rb) = act.rect.get(&b).copied() else {
                return Err(GenError::Unresolved(format!("LevelSeamsByTouch({lo}, {hi}): level {b} has no rect")));
            };
            if rect_touch(&ra, &rb) {
                act.link_set(a, b)?;
            }
        }
    }
    Ok(())
}

/// One jungle of the layout (outdoor.md § J2a).
#[derive(Clone, Debug)]
struct Jungle {
    rect: Rect,
    dir: i32,
    kids: Vec<usize>,
    defs: Vec<i32>,
    clr: i32,
}

/// `g_JungleSideDefs[mask][W, E, S, N]`. [C] (outdoor.md § J)
const SIDE_DEFS: [[i32; 4]; 16] = [
    [0, 0, 0, 0],
    [0, 545, 546, 547],
    [548, 0, 549, 550],
    [0, 0, 551, 552],
    [553, 554, 0, 555],
    [0, 556, 0, 557],
    [558, 0, 0, 559],
    [0, 0, 0, 560],
    [561, 562, 563, 0],
    [0, 564, 565, 0],
    [566, 0, 567, 0],
    [0, 0, 568, 0],
    [569, 570, 0, 0],
    [0, 571, 0, 0],
    [572, 0, 0, 0],
    [0, 0, 0, 0],
];
/// `g_JungleClearingDefs[v >> 4]` for 1..12 (0 elsewhere: fatal 0x799). [C]
const CLEARING_DEFS: [i32; 16] = [0, 575, 576, 577, 578, 579, 580, 0, 581, 582, 583, 0, 584, 0, 0, 0];

/// `JungleRectRel(parent, w, h, d)`. [C] (outdoor.md § J2)
fn jungle_rect_rel(p: &Rect, w: i32, h: i32, d: u32) -> Rect {
    let q1 = -h / 3;
    let q2 = (-2 * h) / 3;
    let (dx, dy) = match d {
        0 => (0, -h),
        1 => (-w, q1),
        2 => (w, q1),
        3 => (-w, q2),
        _ => (w, q2),
    };
    [p[0] + dx, p[1] + dy, w, h]
}

/// `RectGapTest(A, B, 0) = 0`: both gaps negative. [C]
fn overlaps(a: &Rect, b: &Rect) -> bool {
    let gx = if a[0] < b[0] { b[0] - a[2] - a[0] } else { a[0] - b[2] - b[0] };
    let gy = if a[1] < b[1] { b[1] - a[3] - a[1] } else { a[1] - b[3] - b[1] };
    gx < 0 && gy < 0
}

/// The jungle layout's cell grid (32-tile cells, one-cell margin).
struct Grid {
    gw: i32,
    gh: i32,
    owner: Vec<i32>,
    order: Vec<i32>,
    marks: Vec<i32>,
    res: Vec<u32>,
}

impl Grid {
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.gw && y < self.gh).then(|| (y * self.gw + x) as usize)
    }
    fn owner(&self, x: i32, y: i32) -> i32 {
        self.at(x, y).map_or(0, |i| self.owner[i])
    }
    fn order(&self, x: i32, y: i32) -> i32 {
        self.at(x, y).map_or(0, |i| self.order[i])
    }
    fn marks(&self, x: i32, y: i32) -> i32 {
        self.at(x, y).map_or(0, |i| self.marks[i])
    }
    fn res(&self, x: i32, y: i32) -> u32 {
        self.at(x, y).map_or(0, |i| self.res[i])
    }
    fn set_marks(&mut self, x: i32, y: i32, v: i32) -> R<()> {
        let i = self.at(x, y).ok_or_else(|| GenError::Fatal(format!("jungle grid cell ({x}, {y}) outside")))?;
        self.marks[i] = v;
        Ok(())
    }
    fn or_res(&mut self, x: i32, y: i32, v: u32) {
        if let Some(i) = self.at(x, y) {
            self.res[i] |= v;
        }
    }
}

/// Neighbours U (N), D (S), Rt (E), Lf (W) and their exit bits. [C] (outdoor.md § J2c)
const NB: [(i32, i32, u32); 4] = [(0, -1, 8), (0, 1, 4), (1, 0, 2), (-1, 0, 1)];
/// The clearing side bits N, S, E, W in J2d's neighbour order. [C]
const CLR_BIT: [u32; 4] = [0x80, 0x40, 0x20, 0x10];

/// `JungleLayout(T)` (outdoor.md § J2): the three jungle rects on the act seed itself, their
/// path cells, clearings and `Def`s; levels 76..78 by y descending. Returns level 78's rect. [C]
fn jungle_layout(act: &mut Act) -> R<Rect> {
    let t = act.t;
    let diff = act.diff;
    let town = act.rect[&75];
    let l76 = t.level(76)?;
    let (w, h) = (l76.sx[diff], l76.sy[diff]);
    let (nx, ny) = (w / 32, h / 32);
    let a = &mut act.seed;
    let start = a.draws;
    // J2a. The three rectangles.
    let mut rec = vec![Jungle { rect: [town[0], town[1] - h, w, h], dir: 0, kids: Vec::new(), defs: Vec::new(), clr: 0 }];
    let (mut minx, mut miny, mut maxx, maxy) = (town[0], town[1] - h, town[0] + w, town[1]);
    let mut guard = 0u32;
    while rec.len() < 3 {
        guard += 1;
        if guard > 1_000_000 {
            return fatal("jungle rect loop");
        }
        let n = rec.len() as i32;
        let k = a.range(n) as usize;
        let d = a.step() % 5;
        let r = jungle_rect_rel(&rec[k].rect, w, h, d);
        if rec.iter().any(|m| overlaps(&m.rect, &r)) {
            continue;
        }
        if rec[k].kids.len() >= 3 {
            return fatal("jungle: more than 3 children (0x63E)");
        }
        let n_new = rec.len();
        rec[k].kids.push(n_new);
        rec.push(Jungle { rect: r, dir: d as i32, kids: Vec::new(), defs: Vec::new(), clr: 0 });
        minx = minx.min(r[0]);
        miny = miny.min(r[1]);
        maxx = maxx.max(r[0] + r[2]);
    }
    if (maxx - minx) % 32 != 0 || (maxy - miny) % 32 != 0 {
        return fatal("jungle extent off the 32 grid (0x64D / 0x64E)");
    }
    let (gw, gh) = ((maxx - minx) / 32 + 2, (maxy - miny) / 32 + 2);
    let cells = (gw * gh) as usize;
    let mut g = Grid { gw, gh, owner: vec![0; cells], order: vec![0; cells], marks: vec![0; cells], res: vec![0; cells] };
    let mut restarts = 0u32;
    'restart: loop {
        restarts += 1;
        if restarts > 100_000 {
            return fatal("jungle restart loop");
        }
        // J2b. Owners, paths and dead-end candidates.
        g.owner.fill(0);
        g.order.fill(0);
        g.marks.fill(0);
        g.res.fill(0);
        for (j, rj) in rec.iter().enumerate() {
            let r = rj.rect;
            let cx0 = (r[0] - minx) / 32 + 1;
            let cy0 = (r[1] - miny) / 32 + 1;
            let bottom = cy0 + ny - 1;
            let mut s: i32 = if j == 0 { (a.step() & 1) as i32 } else { rj.dir & 1 };
            let side = |s: i32| if s != 0 { -1 } else { 1 };
            let mut retries = 0u32;
            loop {
                retries += 1;
                if retries > 100_000 {
                    return fatal("jungle path retry loop");
                }
                for y in cy0..cy0 + ny {
                    for x in cx0..cx0 + nx {
                        let i = g.at(x, y).ok_or_else(|| GenError::Fatal("jungle cell outside the grid".into()))?;
                        g.owner[i] = j as i32 + 1;
                        g.order[i] = 0;
                        g.marks[i] = 0;
                        g.res[i] = 0;
                    }
                }
                let mut col = cx0 + s;
                if j != 0 {
                    g.set_marks(col, bottom, 1)?;
                    g.set_marks(col + side(s), bottom, 2)?;
                }
                for &kid in &rj.kids {
                    match rec[kid].dir {
                        0 => g.set_marks(cx0, cy0, 1)?,
                        1 => g.set_marks(cx0, cy0 + 3, 1)?,
                        2 => g.set_marks(cx0 + 1, cy0 + 3, 1)?,
                        3 => g.set_marks(cx0, cy0 + 1, 1)?,
                        _ => g.set_marks(cx0 + 1, cy0 + 1, 1)?,
                    }
                }
                let mut cnt: i32 = if j != 0 { 1 } else { 0 };
                let mut run = 0;
                let mut row = bottom;
                let mut num = 100 * (j as i32 + 1);
                while row >= cy0 {
                    let i = g.at(col, row).ok_or_else(|| GenError::Fatal("jungle path outside the grid".into()))?;
                    g.order[i] = num;
                    num += 1;
                    if run != 0 && row != cy0 && a.step() % 3 == 0 {
                        run = 0;
                        col += side(s);
                        s ^= 1;
                    } else {
                        run += 1;
                        let ox = col + side(s);
                        if run > 1 && row > 1 && g.marks(ox, row) == 0 {
                            g.set_marks(ox, row, 2)?;
                            cnt += 1;
                        }
                        row -= 1;
                    }
                }
                if cnt < 2 {
                    continue;
                }
                while cnt > 3 {
                    let tsel = a.range(cnt) as usize;
                    let mut found = None;
                    let mut q = 0;
                    'find: for y in cy0..cy0 + ny {
                        for x in cx0..cx0 + nx {
                            if g.marks(x, y) == 2 {
                                if q == tsel {
                                    found = Some((x, y));
                                    break 'find;
                                }
                                q += 1;
                            }
                        }
                    }
                    let Some((x, y)) = found else {
                        return Err(GenError::Unresolved(format!("jungle trim: cell {tsel} of {cnt} marked cells is missing")));
                    };
                    g.set_marks(x, y, 0)?;
                    cnt -= 1;
                }
                break;
            }
        }
        // J2c. Exit masks.
        for y in 0..gh {
            for x in 0..gw {
                let mut m: u32 = 0;
                let own = g.owner(x, y);
                if g.marks(x, y) == 1 {
                    let mut best = i32::MAX;
                    let mut chosen = None;
                    for &(dx, dy, bit) in &NB {
                        let o = g.order(x + dx, y + dy);
                        if o != 0 && o < best && g.owner(x + dx, y + dy) == own {
                            m = bit;
                            best = o;
                            chosen = Some((dx, dy, bit));
                        }
                    }
                    if let Some((dx, dy, bit)) = chosen {
                        let opp = match bit {
                            8 => 4,
                            4 => 8,
                            2 => 1,
                            _ => 2,
                        };
                        g.or_res(x + dx, y + dy, opp);
                    }
                    for &(dx, dy, bit) in &NB {
                        if g.marks(x + dx, y + dy) == 1 && g.owner(x + dx, y + dy) != own {
                            m |= bit;
                        }
                    }
                }
                let oc = g.order(x, y);
                if oc != 0 {
                    for &(dx, dy, bit) in &NB {
                        if (oc - g.order(x + dx, y + dy)).abs() == 1 {
                            m |= bit;
                        }
                    }
                }
                g.or_res(x, y, m);
            }
        }
        // J2d. Clearings: one act draw per grid cell.
        for y in 0..gh {
            for x in 0..gw {
                let mut r = a.step() & 3;
                let mut v = g.res(x, y);
                let zero = v == 0;
                if g.marks(x, y) == 2 {
                    let own = g.owner(x, y);
                    let nb = |q: usize| (x + NB[q].0, y + NB[q].1);
                    for i in 0..4 {
                        let q = ((i + r) & 3) as usize;
                        let (nx_, ny_) = nb(q);
                        let rn = g.res(nx_, ny_);
                        if g.owner(nx_, ny_) == own && rn > 0 && rn < 15 {
                            v |= CLR_BIT[q];
                            break;
                        }
                    }
                    if v == 0 {
                        continue 'restart;
                    }
                    if zero {
                        let mut found = false;
                        for i in 0..4 {
                            let q = ((i + r) & 3) as usize;
                            let (nx_, ny_) = nb(q);
                            if g.owner(nx_, ny_) != own && g.marks(nx_, ny_) == 2 {
                                v |= CLR_BIT[q];
                                found = true;
                                break;
                            }
                        }
                        let t1 = a.step() & 1;
                        r = a.step() & 3;
                        if t1 != 0 && !found {
                            for i in 0..4 {
                                let q = ((i + r) & 3) as usize;
                                let (nx_, ny_) = nb(q);
                                let rn = g.res(nx_, ny_);
                                if rn > 0 && rn < 15 && v & CLR_BIT[q] == 0 {
                                    v |= CLR_BIT[q];
                                    break;
                                }
                            }
                        }
                    }
                    if v & 0x80 != 0 {
                        g.or_res(x, y - 1, 0x40);
                    }
                    if v & 0x40 != 0 {
                        g.or_res(x, y + 1, 0x80);
                    }
                    if v & 0x20 != 0 {
                        g.or_res(x + 1, y, 0x10);
                    }
                    if v & 0x10 != 0 {
                        g.or_res(x - 1, y, 0x20);
                    }
                    g.set_marks(x, y, 0)?;
                }
                g.or_res(x, y, v);
            }
        }
        break;
    }
    // J2e. Defs.
    for rj in rec.iter_mut() {
        let r = rj.rect;
        let cx0 = (r[0] - minx) / 32 + 1;
        let cy0 = (r[1] - miny) / 32 + 1;
        let mut defs = Vec::with_capacity((nx * ny) as usize);
        for y in cy0..cy0 + ny {
            for x in cx0..cx0 + nx {
                defs.push(jungle_def(g.res(x, y))?);
            }
        }
        rj.clr = defs.iter().filter(|&&d| d > 574).count() as i32;
        rj.defs = defs;
    }
    // Stable bubble sort by y descending: 76 southernmost, then 77, 78.
    let mut order: Vec<usize> = (0..rec.len()).collect();
    for i in 0..order.len() {
        for j in 0..order.len() - 1 - i {
            if rec[order[j]].rect[1] < rec[order[j + 1]].rect[1] {
                order.swap(j, j + 1);
            }
        }
    }
    for (k, &ri) in order.iter().enumerate() {
        let lid = 76 + k as i32;
        act.rect.insert(lid, rec[ri].rect);
        act.jungle.insert(lid, (rec[ri].defs.clone(), rec[ri].clr));
    }
    act.act_steps_after_3c += act.seed.draws - start;
    Ok(act.rect[&78])
}

/// J2e: a cell's `Def` from its exit mask and clearing bits. [C]
fn jungle_def(v: u32) -> R<i32> {
    let low = (v & 15) as usize;
    if low == 0 {
        if v < 16 {
            return Ok(0);
        }
        let d = *CLEARING_DEFS.get((v >> 4) as usize).unwrap_or(&0);
        if d == 0 {
            return fatal(format!("jungle clearing value {v:#x} (0x799)"));
        }
        return Ok(d);
    }
    if v < 16 {
        return Ok(529 + low as i32);
    }
    let mut d = low as i32;
    for (b, col) in [(0x10u32, 0usize), (0x20, 1), (0x40, 2), (0x80, 3)] {
        if v & b != 0 {
            // A second side bit would index a row past the table. [I]
            let row = SIDE_DEFS.get(d as usize).ok_or_else(|| GenError::Unresolved(format!("jungle side lookup row {d} (value {v:#x})")))?;
            d = row[col];
        }
    }
    if d == 0 {
        return fatal(format!("jungle side value {v:#x} (0x78C)"));
    }
    Ok(d)
}

/// `KurastStack(L78)`: levels 79..83 stacked north of 78, centred on it; no draw. [C]
/// (outdoor.md § J3)
fn kurast_stack(act: &mut Act, l78: Rect) -> R<()> {
    let mut acc = 0;
    for id in 79..=83 {
        let l = act.t.level(id)?;
        let (w, h) = (l.sx[act.diff], l.sy[act.diff]);
        acc -= h;
        act.rect.insert(id, [l78[0] + l78[2] / 2 - w / 2, l78[1] + acc, w, h]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::assembly::Roots;
    use crate::generation::outdoor_official::Outdoor;

    fn tables() -> Tables {
        let root = std::env::var("D2R_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        d2r_assets::gamefiles::require();
        Tables::load(&mut Roots::layout(&root).expect("roots")).expect("tables")
    }

    /// rng/0002: map seed 12345 gives tombs 72 / 71 and Act III bit 0; the act seed is
    /// stepped 0 times after 3c in Acts I, II, IV, V and 119 times in Act III (the jungle
    /// layout); Act I with map seed 777 once (the level-27 draw). [spec logged values]
    #[test]
    fn act_seed_draws_logged() {
        let t = tables();
        let a2 = act_create(&t, 12345, 0, 1).unwrap();
        assert_eq!(a2.tombs, Some([72, 71]));
        let a3 = act_create(&t, 12345, 0, 2).unwrap();
        assert_eq!(a3.act3_bit, Some(0));
        assert_eq!(a3.act_steps_after_3c, 119);
        for i in [0u8, 1, 3, 4] {
            assert_eq!(act_create(&t, 12345, 0, i).unwrap().act_steps_after_3c, 0, "act {i}");
        }
        assert_eq!(act_create(&t, 777, 0, 0).unwrap().act_steps_after_3c, 1);
        // One levelSeedBase for every act of a game (seeds step note 3).
        let base = act_create(&t, 12345, 0, 0).unwrap().level_seed_base;
        for i in 1..5u8 {
            assert_eq!(act_create(&t, 12345, 0, i).unwrap().level_seed_base, base);
        }
    }

    /// outdoor.md § J figure: map seed 3103, level 76's `Def`s (2 x 6 blocks; the last row
    /// is the Jungle Head's). [spec figure]
    #[test]
    fn jungle_defs_seed_3103() {
        let t = tables();
        let a3 = act_create(&t, 3103, 0, 2).unwrap();
        let (defs, _clr) = &a3.jungle[&76];
        assert_eq!(&defs[..10], &[578, 533, 552, 544, 576, 569, 580, 569, 559, 538]);
    }

    type WindowRow = (u8, i32, [i32; 4], u32, u32, (u32, u32), u64);

    /// Runs the windows of map seed 3101 (normal) and lists every mismatch.
    fn window_mismatches(t: &Tables, rows: &[WindowRow]) -> Vec<String> {
        let mut fails = Vec::new();
        for &(ai, lid, rect, flags, seed_in, out, draws) in rows {
            let act = act_create(t, 3101, 0, ai).unwrap();
            if act.rect.get(&lid) != Some(&rect) {
                fails.push(format!("level {lid}: rect {:?}", act.rect.get(&lid)));
                continue;
            }
            let mut o = Outdoor::new(&act, lid).unwrap();
            if o.seed.low != seed_in {
                fails.push(format!("level {lid}: seed in {:08X}", o.seed.low));
            }
            if let Err(e) = o.run() {
                fails.push(format!("level {lid}: {e}"));
                continue;
            }
            if (o.flags, (o.seed.low, o.seed.high), o.seed.draws) != (flags, out, draws) {
                fails.push(format!("level {lid}: flags {:#x} seed out {} draws {}", o.flags, o.seed.fmt(), o.seed.draws));
            }
        }
        fails
    }

    /// outdoor.md worked example 5 (map seed 3101, expansion normal): Acts II-V windows, rect,
    /// cells, flags, seed in and out, level draws. Levels 111 and 117 are in
    /// [`windows_seed_3101_barricade_logged`]. [spec logged values]
    #[test]
    fn windows_seed_3101_logged() {
        let t = tables();
        let rows: [WindowRow; 9] = [
            (1, 41, [1000, 920, 80, 80], 0, 0x6747_A514, (0x4474_724A, 0x5BC5_999C), 4029),
            (1, 45, [1048, 824, 32, 32], 0, 0x6747_A518, (0x019A_A0B7, 0x3422_6D3E), 19),
            (2, 76, [1000, 808, 64, 192], 0, 0x6747_A537, (0xE720_9ACB, 0x59A4_DDDC), 8),
            (2, 79, [1056, 616, 80, 64], 0, 0x6747_A53A, (0xA386_D481, 0x560F_0233), 776),
            (2, 82, [1072, 472, 48, 16], 0, 0x6747_A53D, (0x6747_A53D, 0x0000_029A), 0),
            (2, 83, [1064, 408, 64, 64], 0, 0x6747_A53E, (0x6120_1543, 0x63DB_C94E), 6),
            (3, 104, [1032, 992, 80, 64], 0x40_0000, 0x6747_A553, (0x4873_0D9A, 0x0FB7_84FE), 3953),
            (3, 108, [1500, 1000, 120, 120], 0, 0x6747_A557, (0xAB0C_034D, 0x3178_4D68), 7),
            (4, 110, [760, 1000, 240, 48], 0, 0x6747_A559, (0x6747_A559, 0x0000_029A), 0),
        ];
        let fails = window_mismatches(&t, &rows);
        assert!(fails.is_empty(), "{fails:#?}");
    }

    /// Worked example 5's Barricade levels 111 and 117. Their LvlSub `Type` 12 DS1
    /// (`Expansion/Siege/...`) is not in the repository's extracted trees, so this test reads the
    /// installed game storage: run it alone with `D2R_GAME_FILES=<mirror>` and CascLib
    /// (`--ignored`); activating GameFiles reroutes every extraction root of the process.
    /// [spec logged values]
    #[test]
    #[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
    fn windows_seed_3101_barricade_logged() {
        d2r_assets::gamefiles::require();
        let t = tables();
        let rows: [WindowRow; 2] = [
            (4, 111, [696, 872, 64, 160], 0, 0x6747_A55A, (0xE645_993C, 0x40AF_44A9), 2376),
            (4, 117, [2000, 1896, 64, 160], 0, 0x6747_A560, (0x5AFE_4F8E, 0x6978_7FC5), 3802),
        ];
        let fails = window_mismatches(&t, &rows);
        assert!(fails.is_empty(), "{fails:#?}");
    }

    /// outdoor.md worked examples 2-4 (map seed 3103, normal): Valley of Snakes draw by draw,
    /// Chaos Sanctuary's seven first uses, Spider Forest's blocks. [spec logged values]
    #[test]
    fn windows_seed_3103_logged() {
        let t = tables();
        let a2 = act_create(&t, 3103, 0, 1).unwrap();
        assert_eq!(a2.rect[&45], [872, 744, 32, 32]);
        let mut o = Outdoor::new(&a2, 45).unwrap();
        assert_eq!((o.seed.low, o.seed.high), (0x3CD4_C6A2, 0x0000_029A));
        o.seed.log = Some(Vec::new());
        o.run().unwrap();
        let log = o.seed.log.clone().unwrap();
        assert_eq!(log.len(), 19);
        assert_eq!(&log[10..18], &[0x29D0C97F, 0x359DFD8E, 0x1A78E0D6, 0xF55E662F, 0x7483A7B9, 0x71158971, 0x6AE1371F, 0x95757C5F]);
        assert_eq!((o.seed.low, o.seed.high), (0xCD6C_4C8F, 0x3E56_92E2));
        assert_eq!((o.def_at(0, 1), o.def_at(0, 2), o.def_at(1, 1)), (373, 372, 389));

        let a4 = act_create(&t, 3103, 0, 3).unwrap();
        assert_eq!(a4.rect[&108], [1500, 1000, 120, 120]);
        let mut o = Outdoor::new(&a4, 108).unwrap();
        assert_eq!(o.seed.low, 0x3CD4_C6E1);
        o.seed.log = Some(Vec::new());
        o.run().unwrap();
        assert_eq!(o.seed.log.clone().unwrap(), vec![0x7BA19DBF, 0x3D331D4C, 0x2D291BB7, 0x2F49E619, 0x59782E0C, 0x1C637668, 0x94E5C6A5]);
        assert_eq!((o.seed.low, o.seed.high), (0x94E5_C6A5, 0x0BD7_3402));

        let a3 = act_create(&t, 3103, 0, 2).unwrap();
        assert_eq!(a3.rect[&76], [1000, 808, 64, 192]);
        let mut o = Outdoor::new(&a3, 76).unwrap();
        assert_eq!(o.seed.low, 0x3CD4_C6C1);
        o.run().unwrap();
        assert_eq!((o.seed.low, o.seed.high, o.seed.draws), (0xC0C6_D42A, 0x0D2F_6FCB, 7));
        let blocks: Vec<(i32, i32)> = (0..5).map(|j| (o.def_at(0, 4 * j), o.def_at(4, 4 * j))).collect();
        assert_eq!(blocks, vec![(578, 533), (552, 544), (576, 569), (580, 569), (559, 538)]);
        assert_eq!(o.def_at(0, 20), 573);
        // The clearings take indices 1, 2, 0 from the permutation.
        assert_eq!([o.cell_at(0, 0) >> 16 & 0xF, o.cell_at(0, 8) >> 16 & 0xF, o.cell_at(0, 12) >> 16 & 0xF], [1, 2, 0]);
    }

    /// Every Act II-V outdoor window over 300 map seeds x 3 difficulties: lists the errors and
    /// the unresolved paths taken. Reads the installed game storage (Act V LvlSub); run alone
    /// with `D2R_GAME_FILES` and `--ignored --nocapture`. [sweep]
    #[test]
    #[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
    fn acts_2_to_5_window_sweep() {
        d2r_assets::gamefiles::require();
        let t = tables();
        let mut errors: std::collections::BTreeMap<String, (u32, String)> = Default::default();
        let mut hits: std::collections::BTreeMap<String, u32> = Default::default();
        let mut windows = 0u32;
        for diff in 0..3 {
            for seed in 1..=300u32 {
                for ai in 1..5u8 {
                    let act = act_create(&t, seed, diff, ai).unwrap();
                    let ids: Vec<i32> = act.rect.keys().copied().filter(|id| t.levels.get(id).is_some_and(|r| r.drlg == 3)).collect();
                    for lid in ids {
                        windows += 1;
                        let mut o = Outdoor::new(&act, lid).unwrap();
                        match o.run() {
                            Ok(()) => {
                                for (k, v) in &o.hits {
                                    if k.contains("unresolved") {
                                        *hits.entry(format!("{lid}: {k}")).or_default() += v;
                                    }
                                }
                            }
                            Err(e) => {
                                let key = format!("{lid}: {e}");
                                let key: String = key.chars().take(120).collect();
                                let ent = errors.entry(key).or_insert((0, format!("seed {seed} diff {diff}")));
                                ent.0 += 1;
                            }
                        }
                    }
                }
            }
        }
        // Room creation and the out-room prepare on a smaller sample.
        let mut src = Roots::layout(std::path::Path::new(&std::env::var("D2R_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))).unwrap();
        let mut levels = 0u32;
        for diff in 0..3 {
            for seed in 1..=10u32 {
                for ai in 1..5u8 {
                    let act = act_create(&t, seed, diff, ai).unwrap();
                    let ids: Vec<i32> = act.rect.keys().copied().filter(|id| t.levels.get(id).is_some_and(|r| r.drlg == 3)).collect();
                    for lid in ids {
                        levels += 1;
                        if let Err(e) = crate::generation::outdoor_official::generate_level(&mut src, &act, lid) {
                            let key: String = format!("rooms {lid}: {e}").chars().take(160).collect();
                            errors.entry(key).or_insert((0, format!("seed {seed} diff {diff}"))).0 += 1;
                        }
                    }
                }
            }
        }
        eprintln!("windows {windows}, levels with rooms {levels}");
        for (k, (n, first)) in &errors {
            eprintln!("error x{n} ({first}): {k}");
        }
        for (k, n) in &hits {
            eprintln!("unresolved path x{n}: {k}");
        }
        assert!(errors.is_empty());
    }

    /// Invariants over many seeds and all difficulties: plain-check tables never overlap,
    /// Rocky Waste ends on side 1 or 2 and is Lut Gholein's index, the jungles are 76 south
    /// of 77 south of 78 and the Kurast stack sits on 78, Act V's levels 109..112 are seamed
    /// by touch, and Act IV writes a pick flag. [invariants]
    #[test]
    fn acts_2_to_5_invariants() {
        let t = tables();
        for diff in 0..3 {
            for seed in 1..=200u32 {
                let a2 = act_create(&t, seed, diff, 1).unwrap();
                let [x, y] = a2.tombs.unwrap();
                assert!(x != y && (66..=72).contains(&x) && (66..=72).contains(&y));
                assert!(a2.lut_idx == 1 || a2.lut_idx == 2);
                assert_eq!(a2.sides[&41].0, a2.lut_idx);
                let ids = [40, 41, 42, 43, 44, 45];
                for (i, a) in ids.iter().enumerate() {
                    for b in &ids[..i] {
                        let anchor = super::super::outdoor_official::T2[i].anchor;
                        if anchor >= 0 && ids[anchor as usize] == *b {
                            continue;
                        }
                        assert!(!overlaps(&a2.rect[a], &a2.rect[b]), "seed {seed} diff {diff}: {a} overlaps {b}");
                    }
                }
                let a3 = act_create(&t, seed, diff, 2).unwrap();
                assert!(a3.rect[&76][1] > a3.rect[&77][1] && a3.rect[&77][1] >= a3.rect[&78][1]);
                for id in 76..=78 {
                    let (defs, clr) = &a3.jungle[&id];
                    assert_eq!(defs.len(), 12);
                    assert_eq!(*clr, defs.iter().filter(|&&d| d > 574).count() as i32);
                }
                assert_eq!(a3.rect[&79][1] + a3.rect[&79][3], a3.rect[&78][1]);
                for id in 75..=83 {
                    assert!(a3.vis(id).iter().any(|&v| v != 0), "seed {seed}: level {id} has no link");
                }
                let a4 = act_create(&t, seed, diff, 3).unwrap();
                let f = a4.oflags.get(&104).copied().unwrap_or(0);
                assert!(f == 0x80_0000 || f == 0x40_0000);
                let a5 = act_create(&t, seed, diff, 4).unwrap();
                for (a, b) in [(111, 112), (110, 111), (109, 110)] {
                    assert!(rect_touch(&a5.rect[&a], &a5.rect[&b]), "seed {seed} diff {diff}: {a}/{b} do not touch");
                    assert!(a5.vis(a).contains(&b) && a5.vis(b).contains(&a));
                }
            }
        }
    }
}
