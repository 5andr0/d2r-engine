//! Verification only. One JSON line per completed Scene::frame, including load.
//! Bound sets are readiness. Draw arrays are ordered CPU recording evidence,
//! with zero counts retained. They say nothing about surviving pixels, GPU
//! contents, grunge, clutter, or temporal history. The optional actor_records
//! object covers only player recording sites. Absent keys mean no call, []
//! means a call with no actor records, and zero is a returned draw count.
//! Other players include the appended local unit. The fallback has no shadow
//! or weighted hair call. Only the avatar has a weighted hair pass.
//! Digests are lowercase SHA-256 over packed bytes, little-endian f32 bits,
//! UTF-8 keys or compact JSON for the actor pose key and bind descriptors.
use super::{AuthoredFrame, Scene, sm};
use crate::map_actor::bench_draw::Capture;
use crate::map_lights::{GRID_BYTES, LightGrid, TiledLights};
use d2r_shader::sha256;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

const ENV: &str = "D2R_BENCH_SCENE_TRACE";
const MAX_FRAMES: usize = 4096;

pub(super) struct Trace {
    path: PathBuf,
    out: BufWriter<File>,
    remaining: usize,
    pub(super) actor_flag: bool,
    pub(super) fallback_player: Option<u32>,
}

// The fixed-dt flag is private to the client host. Its headless frame-bench
// verb sets it before host 1 (zero during load), and clears it after the run.
fn requested(path: &OsStr, verb: Option<&OsStr>) -> bool {
    !path.is_empty() && verb == Some(OsStr::new("frame-bench"))
}

impl Trace {
    pub(super) fn open() -> Option<Box<Self>> {
        let path = PathBuf::from(std::env::var_os(ENV)?);
        if !requested(path.as_os_str(), std::env::args_os().nth(1).as_deref()) {
            return None;
        }
        let file = File::create(&path)
            .map_err(|e| eprintln!("{ENV} cannot create {}: {e}", path.display()))
            .ok()?;
        Some(Box::new(Self {
            path,
            out: BufWriter::new(file),
            remaining: MAX_FRAMES,
            actor_flag: std::env::var("D2R_BENCH_ACTOR_TRACE").as_deref() == Ok("1"),
            fallback_player: None,
        }))
    }

    fn write(&mut self, row: &Value) -> io::Result<()> {
        serde_json::to_writer(&mut self.out, row)?;
        self.out.write_all(b"\n")?;
        self.out.flush()
    }
}

fn floats<const N: usize>(values: [f32; N]) -> String {
    sha256(values.map(f32::to_le_bytes).as_flattened())
}

// Hash active offsets only, just like TiledLights::eq_used. Lengths
// delimit the rows even when two adjacent tiles trade an entry.
fn tile_hash(t: &TiledLights) -> String {
    let mut sha = Sha256::new();
    sha.update(&t.count);
    for (&used, row) in t.used.iter().zip(t.rows.chunks_exact(GRID_BYTES)) {
        sha.update(used.to_le_bytes());
        sha.update(&row[..usize::from(used) * 4]);
    }
    format!("{:x}", sha.finalize())
}

fn lights(grid: &LightGrid, tiles: Option<&TiledLights>) -> Value {
    json!({
        "one_cell_count": sha256(&grid.count), "one_cell_grid": sha256(&grid.grid),
        "data": sha256(&grid.data), "active_tiles": tiles.map(tile_hash),
    })
}

#[derive(Default)]
pub(super) struct Frame {
    host: u64,
    actors: Option<Value>,
    camera: Value,
    pub(super) smaa: Option<crate::map_smaa::SmaaFrame>,
    banks: BTreeMap<u32, String>,
    standard_colour: Vec<(String, Option<usize>)>,
    pub(super) alpha_colour: Vec<(String, usize)>,
    pub(super) foliage_depth_colour: Option<[usize; 2]>,
    pub(super) foliage_oit: Vec<(String, usize)>,
}

fn actor_records(flag: bool, host: u64) -> Option<Value> {
    (flag && matches!(host, 1..=8 | 488..=491)).then(|| json!({}))
}

#[inline]
pub(super) fn capture<'a>(
    bench: &'a mut Option<Box<Frame>>,
    path: &'static str,
) -> Option<Capture<'a>> {
    let rows = bench.as_mut()?.actors.as_mut()?;
    Some(Capture::begin(&mut rows[path]))
}

#[inline]
pub(super) fn shadow(
    bench: &mut Option<Box<Frame>>,
    path: &'static str,
    draws: usize,
    clip: &[f32; 16],
) {
    if let Some(rows) = bench.as_mut().and_then(|b| b.actors.as_mut()) {
        rows[path] = json!({"draws": draws, "clip_sha256": floats(*clip)});
    }
}

#[inline]
pub(super) fn other_shadow(bench: &mut Option<Box<Frame>>, draws: usize) {
    if let Some(rows) = bench.as_mut().and_then(|b| b.actors.as_mut()) {
        // The per-actor entries have the actual independently fitted matrices.
        rows["other_slice1"] = json!({"draws": draws});
    }
}

#[inline]
pub(super) fn weighted(bench: &mut Option<Box<Frame>>, draws: Option<usize>) {
    if let Some(rows) = bench.as_mut().and_then(|b| b.actors.as_mut()) {
        // A failed resolve can follow recorded draws. Do not report zero.
        rows["avatar_hair_weighted"] = json!({"draws": draws});
    }
}

impl Frame {
    #[cold]
    pub(super) fn new(
        host: u64,
        clock: u64,
        focus: [f32; 3],
        input: &AuthoredFrame,
        scene: &AuthoredFrame,
        actor_flag: bool,
    ) -> Box<Self> {
        Box::new(Self {
            host,
            actors: actor_records(actor_flag, host),
            camera: json!({
                "jitter_clock": clock, "extent": [scene.width, scene.height],
                "focus": floats(focus), "view": floats(scene.view),
                "projection_before": floats(input.projection), "projection_after": floats(scene.projection),
            }),
            ..Self::default()
        })
    }

    #[cold]
    pub(super) fn bank(&mut self, offset: u32, bytes: &[u8]) {
        self.banks.insert(offset, sha256(bytes));
    }

    // Both terrain loops consume 'drawn' verbatim. Offset joins shared banks
    // to the patched bytes staged once. MapEnvironment::stage hides the
    // plain bank, so its digest is null. Never substitute the pre-patch bank.
    fn terrain(&self, drawn: &[(String, u32)]) -> Value {
        Value::Array(
            drawn
                .iter()
                .map(|(key, off)| json!([key, self.banks.get(off)]))
                .collect(),
        )
    }

    #[cold]
    pub(super) fn standard(&mut self, key: &str, window: &sm::StandardWindow, reported: usize) {
        // The direct path with hidden roofs reports the unfiltered length.
        // Count visible Standard draws only when all admitted draws are bound.
        let hidden = window.hidden();
        let facts = window.facts();
        let count = if hidden.is_empty() {
            Some(reported)
        } else if facts.standard_admitted() == reported {
            Some(
                facts
                    .models
                    .iter()
                    .filter(|m| {
                        sm::standard_program_draw(m.mesh, facts.alpha_threshold_first)
                            && !hidden.contains(&m.mesh)
                    })
                    .count(),
            )
        } else {
            None
        };
        self.standard_colour.push((key.to_owned(), count));
    }

    #[cold]
    pub(super) fn finish(&self, scene: &mut Scene, drawn: &[(String, u32)]) {
        let Some(trace) = &mut scene.bench_trace else {
            return;
        };
        // These maps and the packed CPU light inputs have not changed since
        // recording. A no-draw prime must never inherit the previous grid.
        let light = scene
            .light_bytes
            .as_ref()
            .filter(|_| !scene.prime_no_draw)
            .map(|g| lights(g, scene.light_tiles.as_ref()));
        let mut row = json!({
            "host": self.host, "prime_no_draw": scene.prime_no_draw, "camera": self.camera,
            "smaa": self.smaa, "smaa_jitter_sha256": self.smaa.as_ref().map(|s| floats(s.jitter_px)),
            "light": light,
            "bound": {
                "terrain": scene.bound.keys().collect::<Vec<_>>(),
                "standard": scene.bound_models.keys().collect::<Vec<_>>(),
                "alpha_window": scene.bound_alpha.keys().collect::<Vec<_>>(),
                "foliage": scene.bound_foliage.keys().collect::<Vec<_>>(),
            },
            "terrain_bank_sha256": self.terrain(drawn),
            "standard_colour": self.standard_colour, "alpha_colour": self.alpha_colour,
            "foliage_depth_colour_total": self.foliage_depth_colour, "foliage_oit": self.foliage_oit,
        });
        if let Some(actors) = &self.actors {
            row["actor_records"] = actors.clone();
        }
        trace.remaining -= 1;
        if let Err(e) = trace.write(&row) {
            eprintln!(
                "{ENV} cannot write {} at host {}: {e}",
                trace.path.display(),
                self.host
            );
        } else if trace.remaining == 0 {
            eprintln!("{ENV} stopped at {MAX_FRAMES} frames (host {})", self.host);
        } else {
            return;
        }
        scene.bench_trace = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_without_path_or_bench_verb() {
        let bench = Some(OsStr::new("frame-bench"));
        let path = OsStr::new("scene.jsonl");
        assert!(!requested(OsStr::new(""), bench));
        assert!(!requested(path, None));
        assert!(!requested(path, Some(OsStr::new("realm-replay"))));
        assert!(requested(path, bench));
    }

    #[test]
    fn terrain_order_sharing_and_final_bytes() {
        let mut frame = Frame::default();
        assert_eq!(frame.terrain(&[]), json!([]));
        let mut drawn = [("z".into(), 9), ("a".into(), 9), ("b".into(), 3)];
        frame.bank(9, b"abc");
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let first = frame.terrain(&drawn);
        assert_eq!(first, json!([["z", hash], ["a", hash], ["b", null]]));
        drawn.swap(0, 1);
        assert_ne!(first, frame.terrain(&drawn));
        drawn.swap(0, 1);
        frame.bank(9, b"abd");
        assert_ne!(first, frame.terrain(&drawn));
    }

    #[test]
    fn camera_tracks_exact_jitter_bits() {
        let input = AuthoredFrame {
            width: 1920,
            height: 1080,
            seconds: 0.0,
            view: [0.0; 16],
            projection: [0.0; 16],
        };
        let mut scene = input.clone();
        scene.projection[8] = -0.0;
        let frame = Frame::new(1, 0, [0.0; 3], &input, &scene, false);
        assert_eq!(frame.host, 1);
        assert_eq!(frame.camera["projection_before"], floats(input.projection));
        assert_ne!(
            frame.camera["projection_before"],
            frame.camera["projection_after"]
        );
    }

    #[test]
    fn actor_records_only_in_selected_host_windows() {
        for host in 0..=MAX_FRAMES as u64 {
            assert!(actor_records(false, host).is_none());
            assert_eq!(
                actor_records(true, host).is_some(),
                [1, 2, 3, 4, 5, 6, 7, 8, 488, 489, 490, 491].contains(&host)
            );
        }
    }

    #[test]
    fn actor_calls_distinguish_absent_empty_zero_and_unknown() {
        let mut bench = Some(Box::new(Frame::default()));
        assert!(capture(&mut bench, "fallback").is_none());
        shadow(&mut bench, "avatar_slice0", 1, &[0.; 16]);
        weighted(&mut bench, Some(1));
        assert!(bench.as_ref().unwrap().actors.is_none());
        bench.as_mut().unwrap().actors = actor_records(true, 3);
        capture(&mut bench, "fallback").unwrap().finish([]);
        shadow(&mut bench, "avatar_slice1", 0, &[0.; 16]);
        other_shadow(&mut bench, 3);
        weighted(&mut bench, None);
        let rows = bench.unwrap().actors.unwrap();
        assert_eq!(rows["fallback"], json!([]));
        assert!(rows.get("avatar_slice0").is_none());
        assert_eq!(
            rows["avatar_slice1"],
            json!({"draws": 0, "clip_sha256": sha256(&[0; 64])})
        );
        assert_eq!(rows["other_slice1"], json!({"draws": 3}));
        assert_eq!(rows["avatar_hair_weighted"], json!({"draws": null}));
    }

    #[test]
    fn active_tile_bytes_exclude_unused_tail() {
        let mut t = TiledLights::empty();
        t.used[0] = 1;
        let initial = tile_hash(&t);
        t.rows[4] = 7;
        assert_eq!(initial, tile_hash(&t));
        t.rows[3] = 7;
        assert_ne!(initial, tile_hash(&t));
    }
}
