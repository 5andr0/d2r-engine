//! The game's loading logo group (`LoadingScreen` of `data/global/ui/layouts/titlescreenpanelhd.json`): its layout
//! reader, its pixel placement and its frame clock. Moved unchanged from `map-viewer/loadscreen.rs` (clientui
//! round 9), so the viewer's loading screen and the connected client's Loading Screen `corner` place the same
//! group. Source notes and labels: the viewer module note and wiki `Technical/Loading screen.md`.
//! - hypothesis: `rect` is the image's top-left offset from the anchor in layout units (layout height 2160,
//!   skills), unscaled; `scale` scales the image only.
//! - AUTHORED (user request 2026-11-20 02:13): [`Placement::Fit`] fits the group's box to [`FIT`] of the window.

pub const LAYOUT: &str = "data/global/ui/layouts/titlescreenpanelhd.json";
/// Layout units per output height (skills: `_profilehd.json` side catchers, height 2160).
pub const LAYOUT_HEIGHT: f32 = 2160.;
/// AUTHORED (user request 2026-11-20 02:13): the group's bounding box fits 80 % of the window
/// width and 80 % of its height, whichever limits.
pub const FIT: f32 = 0.8;

#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub name: String,
    /// Layout `filename` (e.g. `LogoAnimation/LogoAnimation`).
    pub filename: String,
    pub anchor: [f32; 2],
    pub rect: [f32; 2],
    pub scale: f32,
    /// 0 = still image.
    pub fps: f32,
}

impl Widget {
    pub fn sprite_path(&self) -> String {
        sprite_path(&self.filename)
    }
}

/// `data/hd/global/ui/<filename lower case>.sprite` (separators normalised).
pub fn sprite_path(filename: &str) -> String {
    let f = filename.replace('\\', "/");
    let parts: Vec<&str> = f.split('/').filter(|p| !p.is_empty()).collect();
    format!("data/hd/global/ui/{}.sprite", parts.join("/").to_ascii_lowercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// AUTHORED (user request 2026-11-20 02:13, default): the group centred, scaled uniformly to fit
    /// [`FIT`] of the window.
    Fit,
    /// The layout's own placement (source): small, bottom right.
    Corner,
}

/// `D2R_LOADSCREEN`: unset/other = [`Placement::Fit`] (`center` is the same), `corner` = the game's
/// own placement, `0`/`off` = off.
pub fn mode_from(v: Option<&str>) -> Option<Placement> {
    match v.map(|s| s.trim().to_ascii_lowercase()) {
        Some(s) if s == "0" || s == "off" => None,
        Some(s) if s == "corner" || s == "source" => Some(Placement::Corner),
        _ => Some(Placement::Fit),
    }
}

fn f32_of(v: Option<&serde_json::Value>, d: f32) -> f32 {
    v.and_then(|x| x.as_f64()).map_or(d, |x| x as f32)
}

fn find_named<'v>(v: &'v serde_json::Value, name: &str) -> Option<&'v serde_json::Value> {
    if v.get("name").and_then(|n| n.as_str()) == Some(name) {
        return Some(v);
    }
    v.get("children")?.as_array()?.iter().find_map(|c| find_named(c, name))
}

/// The image widgets of the layout's `LoadingScreen` group, in draw order.
pub fn widgets_from_layout(v: &serde_json::Value) -> Result<Vec<Widget>, String> {
    let g = find_named(v, "LoadingScreen").ok_or("no LoadingScreen group")?;
    let mut out = vec![];
    for c in g.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
        let ty = c.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if ty != "ImageWidget" && ty != "AnimatedImageWidget" {
            continue;
        }
        let f = c.get("fields");
        let Some(filename) = f.and_then(|f| f.get("filename")).and_then(|x| x.as_str()) else { continue };
        let anchor = f.and_then(|f| f.get("anchor"));
        let rect = f.and_then(|f| f.get("rect"));
        out.push(Widget {
            name: c.get("name").and_then(|n| n.as_str()).unwrap_or("").to_owned(),
            filename: filename.to_owned(),
            anchor: [f32_of(anchor.and_then(|a| a.get("x")), 0.), f32_of(anchor.and_then(|a| a.get("y")), 0.)],
            rect: [f32_of(rect.and_then(|r| r.get("x")), 0.), f32_of(rect.and_then(|r| r.get("y")), 0.)],
            scale: f32_of(rect.and_then(|r| r.get("scale")), 1.),
            fps: if ty == "AnimatedImageWidget" { f32_of(f.and_then(|f| f.get("fps")), 0.) } else { 0. },
        });
    }
    if out.is_empty() {
        return Err("LoadingScreen has no image widgets".into());
    }
    Ok(out)
}

/// The installed 3.3.93847 group (source values), used when the layout file cannot be read.
pub fn fallback_widgets() -> Vec<Widget> {
    let w = |name: &str, filename: &str, x: f32, y: f32, fps: f32| Widget { name: name.into(), filename: filename.into(), anchor: [1., 1.], rect: [x, y], scale: 0.5, fps };
    vec![
        w("FullGlow", "LogoAnimation/FullGlow_PC", -400., -420., 20.),
        w("Logo", "LogoAnimation/LogoAnimation", -399., -412., 20.),
        w("ResurrectedText", "LogoAnimation/ResurrectedText", -370., -246., 0.),
        w("BottomFlames", "LogoAnimation/Logo_BottomFlame", -319., -228., 20.),
    ]
}

/// Pixel rects `[x, y, w, h]` of the widgets (image sizes `sizes`) in a `target` output.
pub fn rects_px(widgets: &[Widget], sizes: &[[u32; 2]], target: [u32; 2], placement: Placement) -> Vec<[f32; 4]> {
    let k = target[1] as f32 / LAYOUT_HEIGHT;
    let (tw, th) = (target[0] as f32, target[1] as f32);
    let src: Vec<[f32; 4]> = widgets
        .iter()
        .zip(sizes)
        .map(|(w, s)| [w.anchor[0] * tw + w.rect[0] * k, w.anchor[1] * th + w.rect[1] * k, s[0] as f32 * w.scale * k, s[1] as f32 * w.scale * k])
        .collect();
    match placement {
        Placement::Corner => src,
        Placement::Fit => {
            let (x0, y0) = src.iter().fold((f32::MAX, f32::MAX), |a, r| (a.0.min(r[0]), a.1.min(r[1])));
            let (x1, y1) = src.iter().fold((f32::MIN, f32::MIN), |a, r| (a.0.max(r[0] + r[2]), a.1.max(r[1] + r[3])));
            let (bw, bh) = ((x1 - x0).max(1e-3), (y1 - y0).max(1e-3));
            let z = (FIT * tw / bw).min(FIT * th / bh);
            let (cx, cy) = ((x0 + x1) / 2., (y0 + y1) / 2.);
            src.iter().map(|r| [tw / 2. + (r[0] - cx) * z, th / 2. + (r[1] - cy) * z, r[2] * z, r[3] * z]).collect()
        }
    }
}

/// Animation frame at `t` seconds (looping; `fps` 0 or one frame = frame 0).
pub fn frame_at(fps: f32, frames: u32, t: f64) -> u32 {
    if fps <= 0. || frames <= 1 || t <= 0. {
        return 0;
    }
    ((t * fps as f64).floor() as u64 % frames as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installed sizes (wiki `Technical/Loading screen.md`) give the viewer's corner rects.
    #[test]
    fn corner_rects_and_frame_clock_keep_the_viewer_values() {
        let w = fallback_widgets();
        let sizes = [[591, 393], [584, 328], [474, 28], [271, 34]];
        let r = rects_px(&w, &sizes, [1920, 1080], Placement::Corner);
        assert_eq!(r[1], [1920. - 199.5, 1080. - 206., 146., 82.]);
        let r4 = rects_px(&w, &sizes, [3840, 2160], Placement::Corner);
        assert_eq!(r4[1], [3840. - 399., 2160. - 412., 292., 164.]);
        assert_eq!((frame_at(20., 27, 0.), frame_at(20., 27, 0.5), frame_at(20., 27, 1.35), frame_at(0., 1, 3.)), (0, 10, 0, 0));
        assert_eq!((mode_from(Some("corner")), mode_from(Some("off")), mode_from(None)), (Some(Placement::Corner), None, Some(Placement::Fit)));
        let v = serde_json::json!({"name": "TitleScreen", "children": [{"name": "LoadingScreen", "children": [
            {"type": "AnimatedImageWidget", "name": "FullGlow", "fields": {"filename": "LogoAnimation/FullGlow_PC", "anchor": {"x": 1, "y": 1}, "rect": {"x": -400, "y": -420, "scale": 0.5}, "fps": 20}},
            {"type": "TextBoxWidget", "name": "Text", "fields": {"filename": "x"}}]}]});
        assert_eq!(widgets_from_layout(&v).unwrap(), vec![w[0].clone()]);
        assert_eq!(w[0].sprite_path(), "data/hd/global/ui/logoanimation/fullglow_pc.sprite");
    }
}
