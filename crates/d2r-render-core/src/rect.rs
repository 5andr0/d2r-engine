//! Screen rectangles that bound a weighted (OIT) pass, so its
//! original transparent resolve copies and resolves only that part of the HDR target.
//!
//! Exactness: outside the rectangle the weighted targets hold their clear values (sum 0, reveal 1), where the
//! original resolve writes the copied base unchanged; skipping those pixels leaves the same HDR values. A
//! rectangle that is too small would clip the pass, so the box is a generous world box around the unit
//! (pixel A/B against the full resolve checks it).
//!
//! Host protocol: the scene sets the player hair rectangle right before the hair's weighted pass;
//! `map_hair` takes it at its resolve (one-shot: an unset frame resolves the full target).
use std::sync::Mutex;

static HAIR: Mutex<Option<[u32; 4]>> = Mutex::new(None);

/// `D2R_HAIR_RECT=0` turns the rectangle off (full-screen copy and resolve as before). Otherwise
/// `D2R_HAIR_RECT=<r>,<h>` sets the world box half-width and height (default [`HAIR_BOX`]).
pub fn hair_box() -> Option<(f32, f32)> {
    static BOX: std::sync::OnceLock<Option<(f32, f32)>> = std::sync::OnceLock::new();
    *BOX.get_or_init(|| {
        let v = std::env::var("D2R_HAIR_RECT").unwrap_or_default();
        let b = match v.trim() {
            "0" => None,
            "" => Some(HAIR_BOX),
            s => s.split_once(',').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))).or(Some(HAIR_BOX)),
        };
        match b {
            Some((r, h)) => println!("906 HAIR_RECT on (player hair resolve inside the projected world box +-{r} x {h} around the player; D2R_HAIR_RECT=0 = full-screen copy and resolve)"),
            None => println!("906 HAIR_RECT off (full-screen hair copy and resolve)"),
        }
        b
    })
}

/// HOST POLICY (AUTHORED, generous): world box half-width and height around the player position.
pub const HAIR_BOX: (f32, f32) = (6.0, 14.0);

/// Sets the rectangle for the next hair resolve.
pub fn set_hair(r: Option<[u32; 4]>) {
    if let Ok(mut g) = HAIR.lock() {
        *g = r;
    }
}

/// Takes the rectangle for this hair resolve (None: full target).
pub fn take_hair() -> Option<[u32; 4]> {
    HAIR.lock().ok().and_then(|mut g| g.take())
}

/// Screen rectangle `[x, y, w, h]` of the world box `center +- r` (x, z) by `0..height` (y), projected with the
/// row-vector `view * projection`, widened by 16 px and clamped to `extent`. None when a corner is behind
/// the camera or the box is off screen (callers then resolve the full target or skip nothing).
pub fn project_box(view: &[f32; 16], projection: &[f32; 16], extent: [u32; 2], center: [f32; 3], r: f32, height: f32) -> Option<[u32; 4]> {
    let mul = |v: [f32; 4], m: &[f32; 16]| -> [f32; 4] { std::array::from_fn(|c| (0..4).map(|k| v[k] * m[k * 4 + c]).sum()) };
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for i in 0..8 {
        let p = [center[0] + if i & 1 == 0 { -r } else { r }, center[1] + if i & 2 == 0 { 0.0 } else { height }, center[2] + if i & 4 == 0 { -r } else { r }, 1.0];
        let c = mul(mul(p, view), projection);
        if c[3] <= 1e-6 {
            return None;
        }
        let s = [(c[0] / c[3] * 0.5 + 0.5) * extent[0] as f32, (0.5 - c[1] / c[3] * 0.5) * extent[1] as f32];
        for a in 0..2 {
            lo[a] = lo[a].min(s[a]);
            hi[a] = hi[a].max(s[a]);
        }
    }
    let x0 = (lo[0] - 16.0).floor().clamp(0.0, extent[0] as f32) as u32;
    let y0 = (lo[1] - 16.0).floor().clamp(0.0, extent[1] as f32) as u32;
    let x1 = (hi[0] + 16.0).ceil().clamp(0.0, extent[0] as f32) as u32;
    let y1 = (hi[1] + 16.0).ceil().clamp(0.0, extent[1] as f32) as u32;
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn box_in_front_projects_inside_and_clamps() {
        let id = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        // Orthographic-like: w = 1 everywhere; the box [-0.1, 0.1] x [0, 0.2] maps around the centre.
        let r = project_box(&id, &id, [1000, 500], [0., 0., 0.], 0.1, 0.2).unwrap();
        assert_eq!(r, [434, 184, 132, 82]);
        // A huge box clamps to the extent (the box rises from y = 0, the screen middle here).
        assert_eq!(project_box(&id, &id, [1000, 500], [0., 0., 0.], 10., 10.).unwrap(), [0, 0, 1000, 266]); // y 0..10 from the screen middle up: top clamps
    }
}
