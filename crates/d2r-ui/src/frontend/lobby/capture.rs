//! The lobby's 3D captures as data (lane lobby): what the realm window shows where for reference capture 08.
//! The stage that renders them is realm's (`world_host/frontend.rs`, root split of 2026-11-29); this
//! module only reads the installed layout and pairs each capture view with its image rect.
//!
//! SOURCE (installed `lobbybackgroundpanelhd.json`, 3.3.93847 frozen host):
//! - `Camera3DWidget` MainCaptureCamera: `isCaptureCamera`, yaw 91, pitch 0, fov 42, position [65.14, 5.28, 108.8],
//!   frustum bounds [20, -10, 70] .. [120, 20, 150] (`overrideFrustumBoundsOnActivate`), `captureOffset` [0, 20, 0],
//!   vis `data/hd/env/vis/ui_frontend_lobby.json`, IBL `data/hd/env/ibl/act3_IW_over29_CUBEMAP.ibls`.
//! - `PlayerLoaderWidget` MainCharacterCapture (`captureInView` 0, [78, 1.1, 108.7], yaw -105, `FrontendNeutral`) and
//!   CharacterCapture1..8 (`captureInView` 1..8, y 21.1 .. 161.1: 20 apart, the camera's `captureOffset`). Their
//!   `playerClass` fields (Assassin, Sorceress, ...) are placeholders the lobby replaces with the members.
//! - `ImageWidget` MainFigurine (-390, 384, 780 x 880) and Figurine1..8 (466 x 525), `isLinear`, `skipScaling`. The
//!   layout lists them after FullLobbyBackground and the panel backgrounds, so a capture is composited over the panel
//!   art: the capture carries alpha (reference capture 08 shows the centre panel's stone behind the portrait and the
//!   grass band behind the figurines; reference-measured).
//!
//! HYPOTHESIS: view N is the MainCaptureCamera moved by N x `captureOffset`, so each view frames the player whose
//! `captureInView` is N (the players stand `captureOffset` apart). The layout gives the camera no player bounds; the
//! frustum bounds stand in for them here.

use super::super::stage3d::Camera3d;
use super::super::tree::{Node, Tree};
use crate::jsonc;
use serde_json::Value;

/// One capture player: the view it is drawn in and where it stands (layout units of the capture stage).
#[derive(Clone, Debug, PartialEq)]
pub struct CapturePlayer {
    pub view: usize,
    pub position: [f32; 3],
    pub yaw_degrees: f32,
    /// The animation state (`FrontendNeutral`).
    pub animation: String,
    /// The image the view is shown in (`MainFigurine`, `Figurine1` ..).
    pub image: String,
}

/// The lobby capture stage.
#[derive(Clone, Debug, PartialEq)]
pub struct LobbyCapture {
    pub camera: Camera3d,
    /// `captureOffset`: view N's camera is moved by N times this.
    pub offset: [f32; 3],
    /// View 0 (the account's own character) first, then 1..8.
    pub players: Vec<CapturePlayer>,
}

impl LobbyCapture {
    /// The camera eye of `view`.
    pub fn eye(&self, view: usize) -> [f32; 3] {
        std::array::from_fn(|i| self.camera.position[i] + self.offset[i] * view as f32)
    }

    pub fn player(&self, view: usize) -> Option<&CapturePlayer> {
        self.players.iter().find(|p| p.view == view)
    }
}

fn num(v: Option<&Value>, what: &str) -> Result<f32, String> {
    jsonc::num(v).filter(|n| n.is_finite()).ok_or_else(|| format!("{what}: not a number"))
}

fn vec3(n: &Node, key: &str) -> Result<[f32; 3], String> {
    let what = format!("{}.{key}", n.name);
    let a = n.fields.get(key).and_then(Value::as_array).filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: not a 3-vector"))?;
    Ok([num(a.first(), &what)?, num(a.get(1), &what)?, num(a.get(2), &what)?])
}

/// The capture stage of `lobbybackgroundpanelhd.json` (see the module notes).
pub fn lobby_capture(lobby: &Tree) -> Result<LobbyCapture, String> {
    let cam = lobby
        .nodes
        .iter()
        .find(|n| n.kind == "Camera3DWidget" && n.fields.get("isCaptureCamera").and_then(Value::as_bool) == Some(true))
        .ok_or_else(|| format!("{}: no capture camera", lobby.file))?;
    let f = |k: &str| num(cam.fields.get(k), &format!("{}.{k}", cam.name));
    let (lo, hi) = (vec3(cam, "frustumBoundsMin")?, vec3(cam, "frustumBoundsMax")?);
    let frustum = [std::array::from_fn(|i| lo[i].min(hi[i])), std::array::from_fn(|i| lo[i].max(hi[i]))];
    let camera = Camera3d {
        position: vec3(cam, "position")?,
        yaw_degrees: f("yawDegrees")?,
        pitch_degrees: f("pitchDegrees")?,
        fov_degrees: f("fovDegrees")?,
        frustum_bounds: frustum,
        player_bounds: frustum,
        outdoor_shadow: cam.fields.get("enableOutdoorShadow").and_then(Value::as_bool).unwrap_or(false),
        vis: cam.str("visDataPath").ok_or_else(|| format!("{}: no visDataPath", cam.name))?.into(),
        ibl: cam.str("iblDataPath").ok_or_else(|| format!("{}: no iblDataPath", cam.name))?.into(),
    };
    let offset = vec3(cam, "captureOffset")?;
    let mut players = vec![];
    for n in lobby.nodes.iter().filter(|n| n.kind == "PlayerLoaderWidget") {
        let view = num(n.fields.get("captureInView"), &format!("{}.captureInView", n.name))?;
        if view < 0. || view.fract() != 0. {
            return Err(format!("{}: captureInView {view}", n.name));
        }
        let view = view as usize;
        let image = if view == 0 { "MainFigurine".to_string() } else { format!("Figurine{view}") };
        if !lobby.nodes.iter().any(|i| i.kind == "ImageWidget" && i.name == image) {
            return Err(format!("{}: view {view} has no image {image}", lobby.file));
        }
        players.push(CapturePlayer {
            view,
            position: vec3(n, "position")?,
            yaw_degrees: num(n.fields.get("yawDegrees"), &format!("{}.yawDegrees", n.name))?,
            animation: n.str("animation").ok_or_else(|| format!("{}: no animation", n.name))?.into(),
            image,
        });
    }
    players.sort_by_key(|p| p.view);
    if players.first().map(|p| p.view) != Some(0) || players.windows(2).any(|w| w[0].view == w[1].view) {
        return Err(format!("{}: capture views {:?}", lobby.file, players.iter().map(|p| p.view).collect::<Vec<_>>()));
    }
    Ok(LobbyCapture { camera, offset, players })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing::installed;

    /// The installed lobby: the capture camera, nine players 20 apart, each framed by its own view.
    #[test]
    fn installed_lobby_capture() {
        let (assets, _) = installed();
        let tree = Tree::load(&assets, super::super::super::lobby::FILE).expect("lobby layout");
        let c = lobby_capture(&tree).expect("capture");
        assert_eq!(c.camera.position, [65.14, 5.28, 108.8]);
        assert_eq!((c.camera.yaw_degrees, c.camera.pitch_degrees, c.camera.fov_degrees), (91., 0., 42.));
        assert_eq!(c.offset, [0., 20., 0.]);
        assert!(c.camera.vis.ends_with("ui_frontend_lobby.json"), "{}", c.camera.vis);
        assert_eq!(c.players.len(), 9);
        for p in &c.players {
            assert_eq!((p.yaw_degrees, p.animation.as_str()), (-105., "FrontendNeutral"));
            // each player stands in front of its own view's camera (the eye moved by the same offset)
            let eye = c.eye(p.view);
            assert!((p.position[1] - eye[1] - (1.1 - 5.28)).abs() < 1e-3, "view {} at {:?}, eye {eye:?}", p.view, p.position);
            assert_eq!(p.image, if p.view == 0 { "MainFigurine".to_string() } else { format!("Figurine{}", p.view) });
        }
        assert_eq!(c.player(0).map(|p| p.position), Some([78.0, 1.1, 108.7]));
    }
}
