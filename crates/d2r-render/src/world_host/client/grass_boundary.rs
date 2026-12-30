use super::WorldScene;
use crate::world_frame::{LocalHero, WorldFrameHost, WorldOpenOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Intersect the rectangles along the shared axis. For the other axis the
/// midpoint is the border (or the middle of a small overlap between plans).
fn crossing(a: [i64; 4], b: [i64; 4]) -> ([f32; 2], [f32; 2]) {
    let gap = |i: usize| a[i].max(b[i]) - (a[i] + a[i + 2]).min(b[i] + b[i + 2]);
    let axis = usize::from(gap(1) > gap(0));
    let center = std::array::from_fn(|i| {
        (a[i].max(b[i]) + (a[i] + a[i + 2]).min(b[i] + b[i + 2])) as f32 * 5.
    });
    let mut direction = [0.; 2];
    direction[axis] = if b[axis] > a[axis] { 1. } else { -1. };
    (center, direction)
}

#[test]
fn crossing_uses_shared_edge_in_both_directions() {
    let a = [0, 0, 40, 20];
    let b = [40, 10, 10, 30];
    assert_eq!(crossing(a, b), ([400., 150.], [1., 0.]));
    assert_eq!(crossing(b, a), ([400., 150.], [-1., 0.]));
    assert_eq!(crossing(a, [10, 20, 10, 30]), ([150., 200.], [0., 1.]));
}

#[test]
#[ignore = "installed GameFiles and DX12 under gpu_run, D2R_BORDER_GROUP=0"]
fn installed_act_five_grass_crossings() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
}

fn run() -> Result<(), String> {
    d2r_assets::gamefiles::require();
    let options = WorldOpenOptions {
        root: std::env::var_os("D2R_CLIENT_WORLD_ROOT")
            .map_or_else(|| PathBuf::from("."), PathBuf::from),
        extent: [1920, 1080],
        backend: "dx12".into(),
        seed: 3101,
        level: "109+110+111".into(),
        difficulty: "0".into(),
    };
    let mut host = WorldScene::open(options)?;
    let result = sample(&mut host);
    result.and(host.close())
}

fn sample(host: &mut WorldScene) -> Result<(), String> {
    let levels = crate::world_host::generated::plan_levels();
    eprintln!("grass crossing levels {levels:?}");
    if levels.len() != 3 {
        return Err("expected the three joined Act V levels".into());
    }
    host.set_fixed_dt(Some(1.0 / 25.0));
    let deadline = Instant::now() + Duration::from_secs(375);
    for (from, to) in [(0, 1), (1, 2), (2, 1), (1, 0)] {
        let (center, dir) = crossing(levels[from].1, levels[to].1);
        let mut samples = 0;
        for offset in (-120..=120).step_by(10) {
            let pos = std::array::from_fn(|i| center[i] + dir[i] * offset as f32);
            let at = host.plan_to_act_hd(pos);
            host.set_focus(at);
            host.set_local_hero(Some(LocalHero {
                player: 1,
                class: 1,
                ground_hd: at,
            }));
            let mut settled = 0;
            while settled < 3 {
                if Instant::now() > deadline {
                    return Err(format!("grass crossing timeout at {at:?}"));
                }
                let presented = host.frame(&mut |_, _, _, _| {})?.presented;
                settled = if presented && host.resident() {
                    settled + 1
                } else {
                    0
                };
            }
            let grass = host
                .scene
                .grass_dom
                .as_ref()
                .and_then(|d| d.frame_grass())
                .ok_or("no frame grass")?;
            let (selected, sources) = grass.biome_coverage();
            eprintln!(
                "grass crossing {from}->{to} offset {offset} act {at:?} host {selected:?} blocks {sources:?}"
            );
            assert_eq!(
                selected.is_some(),
                !sources.is_empty(),
                "resident grass lost its draw host at {at:?}"
            );
            if let Some(key) = selected {
                assert!(
                    sources.contains_key(&key),
                    "host missing from the resident ring"
                );
                samples += 1;
            }
        }
        if samples == 0 {
            return Err(format!("no resident grass samples along {from}->{to}"));
        }
    }
    Ok(())
}
