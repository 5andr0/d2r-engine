//! The monster cursor hit box from the classic animation bounds, independent of facing.
//!
//! Player report (v0.0.132, 2026-11-28): the hover highlight drops as soon as the monster turns a bit; the
//! in-game box is more generous. The former test was the exact posed-mesh triangle under the cursor.
//!
//! SOURCE (community claim of one mod project, github.com/synpoox/pd2-resurrected issue 1092): the client's cursor hit test (CUnit.cpp) uses the classic
//! COF bounding box in HD too, unless the monstats2 hit box is set (`noGfxHitTest` 1 with `htLeft`, `htTop`,
//! `htWidth`, `htHeight`). Public field guides (The Phrozen Keep MonStats2 guide) describe the ht* values as a
//! box measured from the animation pivot. INSTALLED monstats2 confirms the convention: Tyrael has top -100,
//! left -20, width 60, height 100 (a 60 x 100 box standing on the pivot).
//!
//! COF header (wiki `Technical/Hover and selection boxes.md`; public format documentation: the Phrozen Keep COF
//! guide, and the OpenDiablo2 `d2cof` reader as a reimplementation reference): layers, frames per direction, directions,
//! version (u8 each), 4 unknown bytes, then the bounding box xMin, xMax, yMin, yMax (i32, classic screen
//! pixels relative to the unit pivot, y down), animation rate. One box per COF (mode and weapon class) for
//! every direction, so it does not change when the unit turns.
//!
//! HYPOTHESIS (HD mapping): the classic box is scaled into the HD view with the classic ground metric at the
//! unit's feet. A sub-tile diagonal that runs across the screen is 32 classic pixels for sqrt(2) sub-tiles
//! (2 sqrt(2) HD units); the HD pixel length of the same screen-horizontal ground direction at the feet gives the
//! pixel ratio, applied to both axes (square pixels in both views). The weapon class is monstats2 `BaseW`
//! (a unit with another current weapon class still uses the base class: UNRESOLVED).
use crate::map_viewer::{M4, transform};
use std::collections::BTreeMap;

/// Classic pixels along the screen-horizontal ground direction per HD unit (32 px per sqrt(2) sub-tiles).
pub const CLASSIC_PX_PER_HD: f32 = 32.0 / (std::f32::consts::SQRT_2 * crate::map_units::HD_PER_SUBTILE);

/// A pivot-relative box in classic screen pixels: [left, right, top, bottom] (y down).
pub type ClassicBox = [i32; 4];

/// The COF header box, or None when the bytes are not a COF header.
pub fn cof_box(bytes: &[u8]) -> Option<ClassicBox> {
    let int = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.len() < 28 || bytes[0] == 0 || bytes[2] == 0 {
        return None;
    }
    let [left, right, top, bottom] = [int(8)?, int(12)?, int(16)?, int(20)?];
    (left < right && top < bottom).then_some([left, right, top, bottom])
}

/// One installed monstats2 cell of the row `id` (`MonStatsEx`, equal to the monstats Id of the drawn kinds),
/// the table parsed once per process.
pub fn monstats2_cell(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, id: &str, column: &str) -> Option<String> {
    type Table = Option<(Vec<String>, BTreeMap<String, Vec<String>>)>;
    static TABLE: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    let (head, rows) = TABLE
        .get_or_init(|| {
            let text = String::from_utf8_lossy(&read("data/global/excel/monstats2.txt").ok()?).into_owned();
            let mut lines = text.lines();
            let head: Vec<String> = lines.next()?.split('\t').map(|h| h.trim().to_string()).collect();
            let rows = lines
                .filter_map(|l| {
                    let cells: Vec<String> = l.split('\t').map(|c| c.trim().to_string()).collect();
                    Some((cells.first()?.to_ascii_lowercase(), cells))
                })
                .collect();
            Some((head, rows))
        })
        .as_ref()?;
    let at = head.iter().position(|h| h.eq_ignore_ascii_case(column))?;
    rows.get(&id.to_ascii_lowercase())?.get(at).cloned()
}

/// The installed monstats `Code` (the classic token folder) of the row `id`, the table parsed once per
/// process. For a kind built without its table columns (`UnitKind::blank`: every on-demand kind of the
/// connected client had an empty code, so no classic box was loaded and only the posed mesh was hit; user report on
/// zip 19 "Warriv has a way bigger hover box in the game").
pub fn monstats_code(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, id: &str) -> Option<String> {
    static TABLE: std::sync::OnceLock<Option<BTreeMap<String, String>>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| Some(monstats_codes(&String::from_utf8_lossy(&read("data/global/excel/monstats.txt").ok()?))))
        .as_ref()?
        .get(&id.to_ascii_lowercase())
        .cloned()
}

/// monstats `Id` (lower case) -> `Code` of every row with a code.
fn monstats_codes(text: &str) -> BTreeMap<String, String> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap_or_default().split('\t').map(str::trim).collect();
    let (Some(id_at), Some(code_at)) = (head.iter().position(|h| h.eq_ignore_ascii_case("Id")), head.iter().position(|h| h.eq_ignore_ascii_case("Code"))) else {
        return BTreeMap::new();
    };
    lines
        .filter_map(|l| {
            let cells: Vec<&str> = l.split('\t').map(str::trim).collect();
            let code = cells.get(code_at).filter(|c| !c.is_empty())?;
            Some((cells.get(id_at)?.to_ascii_lowercase(), code.to_string()))
        })
        .collect()
}

/// The monstats2 superimposed hit box (`noGfxHitTest` 1), or None.
pub fn monstats2_box(row: &dyn Fn(&str) -> Option<String>) -> Option<ClassicBox> {
    let n = |c: &str| row(c).and_then(|v| v.trim().parse::<i32>().ok());
    if n("noGfxHitTest") != Some(1) {
        return None;
    }
    let (top, left, width, height) = (n("htTop")?, n("htLeft")?, n("htWidth")?, n("htHeight")?);
    (width > 0 && height > 0).then_some([left, left + width, top, top + height])
}

/// The hit boxes of one monster kind: the superimposed monstats2 box, else one COF box per HD clip.
#[derive(Clone, Debug, Default)]
pub struct HoverBox {
    fixed: Option<ClassicBox>,
    by_clip: BTreeMap<&'static str, ClassicBox>,
}

const MODES: [crate::map_units::UnitMode; 14] = {
    use crate::map_units::UnitMode::*;
    [Neutral, Walk, Run, Attack1, Attack2, Cast, GetHit, Block, Knockback, Skill1, Skill2, Skill3, Death, Dead]
};

/// `D2R_HOVER_BOX=0`: the former exact-mesh hover only.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_HOVER_BOX").map_or(true, |v| v.trim() != "0" && v.trim() != "off"))
}

impl HoverBox {
    /// `code` = monstats `Code` (the classic token folder), `weapon` = monstats2 `BaseW`, `monstats2` = the
    /// kind's monstats2 row (`MonStatsEx`).
    pub fn load(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, code: &str, weapon: &str, monstats2: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut out = Self { fixed: monstats2_box(monstats2), by_clip: BTreeMap::new() };
        let (code, weapon) = (code.trim().to_ascii_lowercase(), weapon.trim().to_ascii_lowercase());
        if code.is_empty() {
            return out;
        }
        for mode in MODES {
            for w in [weapon.as_str(), "hth"] {
                if w.is_empty() {
                    continue;
                }
                let path = format!("data/global/monsters/{code}/cof/{code}{}{w}.cof", mode.token().to_ascii_lowercase());
                if let Some(b) = read(&path).ok().and_then(|bytes| cof_box(&bytes)) {
                    out.by_clip.insert(mode.clip(), b);
                    break;
                }
            }
        }
        out
    }

    pub fn summary(&self) -> String {
        match self.fixed {
            Some(b) => format!("monstats2 hit box {b:?}"),
            None if self.by_clip.is_empty() => "no classic COF box (exact posed mesh only)".into(),
            None => format!("classic COF boxes {:?}", self.by_clip),
        }
    }

    /// The box for the displayed clip: the monstats2 box, the clip's COF, else the neutral COF.
    pub fn box_for(&self, clip: &str) -> Option<ClassicBox> {
        self.fixed.or_else(|| self.by_clip.get(clip).or_else(|| self.by_clip.get("neutral")).copied())
    }

    /// View depth `w` of the pivot when the cursor (`ndc`) is inside the box of `clip` at `pivot`.
    pub fn hit(&self, clip: &str, pivot: [f32; 3], vp: &M4, ndc: [f32; 2], size: [f32; 2]) -> Option<f32> {
        if !on() {
            return None;
        }
        screen_box_hit(self.box_for(clip)?, pivot, vp, ndc, size)
    }
}

/// HD pixels per classic pixel at `pivot` (the HYPOTHESIS of the module text) and the pivot's screen pixel
/// and view depth.
pub fn pixel_ratio(pivot: [f32; 3], vp: &M4, size: [f32; 2]) -> Option<(f32, [f32; 2], f32)> {
    let screen = |p: [f32; 3]| {
        let [x, y, _, w] = transform([p[0], p[1], p[2], 1.], vp);
        (w > 1e-6).then(|| ([(x / w + 1.) * 0.5 * size[0], (1. - y / w) * 0.5 * size[1]], w))
    };
    let (origin, w) = screen(pivot)?;
    let (ax, _) = screen([pivot[0] + 1., pivot[1], pivot[2]])?;
    let (az, _) = screen([pivot[0], pivot[1], pivot[2] + 1.])?;
    // Screen Jacobian of a ground step (dx, dz) at the feet.
    let jx = [ax[0] - origin[0], az[0] - origin[0]];
    let jy = [ax[1] - origin[1], az[1] - origin[1]];
    let len = jy[0].hypot(jy[1]);
    if len < 1e-9 {
        return None;
    }
    // The ground direction that moves only across the screen.
    let d = [-jy[1] / len, jy[0] / len];
    let hd_px_per_hd = (jx[0] * d[0] + jx[1] * d[1]).abs();
    let ratio = hd_px_per_hd / CLASSIC_PX_PER_HD;
    (ratio.is_finite() && ratio > 0.).then_some((ratio, origin, w))
}

pub fn screen_box_hit(b: ClassicBox, pivot: [f32; 3], vp: &M4, ndc: [f32; 2], size: [f32; 2]) -> Option<f32> {
    let (ratio, origin, w) = pixel_ratio(pivot, vp, size)?;
    let cursor = [(ndc[0] + 1.) * 0.5 * size[0], (1. - ndc[1]) * 0.5 * size[1]];
    let [dx, dy] = [(cursor[0] - origin[0]) / ratio, (cursor[1] - origin[1]) / ratio];
    (dx >= b[0] as f32 && dx <= b[1] as f32 && dy >= b[2] as f32 && dy <= b[3] as f32).then_some(w)
}

/// Verification aid (AUTHORED, scripted hover only): the unit a script points the cursor at, the pixel
/// it chose and what the two pick paths saw there.
#[derive(Clone, Debug)]
pub struct HoverProbe {
    pub id: u64,
    pub monstats: String,
    pub clip: &'static str,
    /// Facing of the drawn body around the vertical axis (model +Z in world), degrees.
    pub yaw_deg: f32,
    pub pixel: [i32; 2],
    /// The exact posed mesh under the pixel.
    pub mesh: bool,
    /// The classic box under the pixel.
    pub classic: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_viewer::{DepthConvention, FlyCamera, ORIGINAL_VFOV_DEG, mul, perspective};

    #[test]
    fn a_kind_without_its_code_reads_it_from_monstats() {
        let codes = monstats_codes("Id	hcIdx	NameStr	Code	enabled
warriv1	155	Warriv	WA	1
nocode	9	x		1
Zombie1	5	Zombie	ZM	1
");
        assert_eq!(codes.get("warriv1").map(String::as_str), Some("WA"));
        assert_eq!(codes.get("zombie1").map(String::as_str), Some("ZM"));
        assert_eq!(codes.get("nocode"), None);
        assert!(monstats_codes("Id	Name
warriv1	Warriv
").is_empty());
    }

    #[test]
    fn hover_box_reads_cof_and_monstats2_boxes() {
        let mut cof = vec![3u8, 16, 8, 20, 0, 0, 0, 0];
        for v in [-40i32, 42, -110, 12] {
            cof.extend_from_slice(&v.to_le_bytes());
        }
        cof.extend_from_slice(&[0; 4]);
        assert_eq!(cof_box(&cof), Some([-40, 42, -110, 12]));
        assert_eq!(cof_box(&cof[..20]), None);
        let tyrael = |c: &str| match c {
            "noGfxHitTest" => Some("1".to_string()),
            "htTop" => Some("-100".into()),
            "htLeft" => Some("-20".into()),
            "htWidth" => Some("60".into()),
            "htHeight" => Some("100".into()),
            _ => None,
        };
        assert_eq!(monstats2_box(&tyrael), Some([-20, 40, -100, 0]));
        assert_eq!(monstats2_box(&|c: &str| (c != "noGfxHitTest").then(|| "5".to_string())), None);
        let read = |p: &str| if p == "data/global/monsters/co/cof/conuhth.cof" { Ok(cof.clone()) } else { Err(p.to_string()) };
        let boxes = HoverBox::load(&read, "CO", "HTH", &|_| None);
        assert_eq!(boxes.box_for("neutral"), Some([-40, 42, -110, 12]));
        // A clip without its own COF uses the neutral box; the box has no facing input.
        assert_eq!(boxes.box_for("walk"), Some([-40, 42, -110, 12]));
        assert_eq!(HoverBox::load(&read, "CO", "HTH", &tyrael).box_for("walk"), Some([-20, 40, -100, 0]));
    }

    #[test]
    fn hover_box_is_on_screen_above_the_feet_and_independent_of_facing() {
        let pivot = [30., 0., -10.];
        let camera = FlyCamera::original_pose(pivot);
        let vp = mul(&camera.view(), &perspective(ORIGINAL_VFOV_DEG, DepthConvention::ReversedInfinite));
        let size = [1920., 1080.];
        let (ratio, origin, _) = pixel_ratio(pivot, &vp, size).unwrap();
        assert!(ratio > 0.1 && ratio < 20., "{ratio}");
        let ndc = |p: [f32; 2]| [2. * p[0] / size[0] - 1., 1. - 2. * p[1] / size[1]];
        let b = [-40, 42, -110, 12];
        // Inside: just above the feet; at the box top; outside: beyond the right edge and below the bottom.
        assert!(screen_box_hit(b, pivot, &vp, ndc([origin[0], origin[1] - 20. * ratio]), size).is_some());
        assert!(screen_box_hit(b, pivot, &vp, ndc([origin[0] + 41. * ratio, origin[1] - 109. * ratio]), size).is_some());
        assert!(screen_box_hit(b, pivot, &vp, ndc([origin[0] + 43. * ratio, origin[1] - 20. * ratio]), size).is_none());
        assert!(screen_box_hit(b, pivot, &vp, ndc([origin[0], origin[1] + 13. * ratio]), size).is_none());
    }

    #[test]
    #[ignore = "reads installed monstats, monstats2 and classic COF files (D2R_GAME_FILES)"]
    fn installed_cof_hover_boxes() {
        let files = d2r_assets::gamefiles::require();
        let read = |p: &str| files.read(p).map_err(|e| e.to_string());
        let monstats = String::from_utf8_lossy(&read("data/global/excel/monstats.txt").unwrap()).into_owned();
        let mut lines = monstats.lines();
        let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
        let col = |name: &str| head.iter().position(|h| h.eq_ignore_ascii_case(name)).unwrap();
        let (id_at, code_at) = (col("Id"), col("Code"));
        let mut found = 0;
        for id in ["hellbovine", "fallen1", "zombie1", "skeleton1", "quillrat1", "andariel", "tyrael1", "cr_archer1"] {
            let row: Vec<&str> = lines.clone().map(|l| l.split('\t').collect::<Vec<_>>()).find(|c| c[id_at].eq_ignore_ascii_case(id)).unwrap();
            let base_w = monstats2_cell(&read, id, "BaseW").unwrap_or_default();
            let boxes = HoverBox::load(&read, row[code_at], &base_w, &|c| monstats2_cell(&read, id, c));
            println!("paladin hover {id} code {} BaseW {base_w}: {} (neutral {:?}, walk {:?})", row[code_at], boxes.summary(), boxes.box_for("neutral"), boxes.box_for("walk"));
            if let Some(b) = boxes.box_for("neutral") {
                assert!(b[0] < 0 && b[1] > 0 && b[2] < 0, "{id} {b:?}");
                found += 1;
            }
        }
        assert_eq!(boxes_tyrael(&read), Some([-20, 40, -100, 0]));
        assert!(found >= 7, "classic boxes found for {found} of 8 kinds");
    }

    fn boxes_tyrael(read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Option<ClassicBox> {
        monstats2_box(&|c| monstats2_cell(read, "tyrael1", c))
    }
}
