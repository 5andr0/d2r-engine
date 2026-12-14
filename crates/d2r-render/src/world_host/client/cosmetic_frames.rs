//! Detached DX12 proof of confirmed presentation inputs in a connected world.
use super::WorldScene;
use crate::locomotion::{HeroMotion, Locomotion};
use crate::object_pick::actors::ServerObjectHost;
use crate::world_frame::{LocalHero, OtherPlayer, OtherPlayerPose, WorldFrameHost, WorldOpenOptions};
use crate::world_frame::unit_overlay::{StagedOverlays, StagedOverlayOwner};
use crate::world_host::object_state::Inputs;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const IDS: [u32; 2] = [41, 52];
const KEYS: [u64; 2] = [0x1000_0001_0000_0017, 0x1000_0002_0000_0018];
const OWNERS: [StagedOverlayOwner; 2] = [
    StagedOverlayOwner::Local(IDS[0]),
    StagedOverlayOwner::Other { id: IDS[1], generation: 1 },
];
const BLUE: &str = "data/hd/objects/vfx_only/town_portal.json";
const BASE: &str = "data/hd/vfx/particles/objects/vfx_only/town_portal/vfx_town_portal_newstuff.particles";
const SPECIAL: &str = "data/hd/vfx/particles/objects/vfx_only/town_portal/vfx_town_portal_chronicle.particles";
const STEP: &str = "data/hd/vfx/particles/character/common/fx_chronicle_footprint.particles";
const BACK: u16 = 315;

#[test]
#[ignore = "installed game, DX12 under gpu_run, new D2R_COSMETIC_FRAMES directory"]
fn confirmed_chronicle_cosmetics() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap().unwrap();
}

fn run() -> Result<(), String> {
    d2r_assets::gamefiles::require();
    let dir = PathBuf::from(std::env::var_os("D2R_COSMETIC_FRAMES").ok_or("set D2R_COSMETIC_FRAMES")?);
    std::fs::create_dir(&dir).map_err(|e| format!("new directory {}: {e}", dir.display()))?;
    let inputs = Arc::new(Inputs::default());
    let mut host = WorldScene::open_with_object_inputs(WorldOpenOptions {
        root: d2r_assets::casc::CascSource::locate_game(),
        extent: [1920, 1080],
        backend: "dx12".into(),
        seed: 688935003,
        level: "40".into(),
        difficulty: "0".into(),
    }, Some(1), inputs.clone())?;
    let result = exercise(&mut host, &inputs, &dir);
    let close = host.close();
    result.and(close)
}

fn place(host: &mut WorldScene, [x, z]: [f32; 2], dx: f32, moving: bool) {
    let motion = HeroMotion {
        mode: if moving { Locomotion::TownWalk } else { Locomotion::TownNeutral },
        rate: 1.,
    };
    let local = host.plan_to_act_hd([x + dx, z - 5.]);
    let peer = host.plan_to_act_hd([x + dx, z + 5.]);
    host.set_assigned_local_hero(
        Some(LocalHero { player: IDS[0], class: 1, ground_hd: local }),
        Some((IDS[0], 1)),
    );
    host.set_local_motion(Some(motion));
    host.set_other_players(vec![OtherPlayer {
        id: IDS[1], generation: 1, class: 3, ground_hd: peer,
        pose: OtherPlayerPose::Loco(motion), worn: Vec::new(), corpse_of: None,
    }]);
}

fn display(host: &WorldScene, name: &str) -> Result<Vec<u8>, String> {
    let rgba = host.scene.read_display().map_err(|e| e.to_string())?;
    if rgba.len() != 1920 * 1080 * 4 || rgba.chunks_exact(4).all(|p| p[..3] == rgba[..3]) {
        return Err(format!("{name}: invalid or flat display"));
    }
    Ok(rgba)
}

fn save(rgba: &[u8], dir: &Path, name: &str) -> Result<(), String> {
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 1920, 1080);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().and_then(|mut w| w.write_image_data(rgba)).map_err(|e| e.to_string())
}

fn pixel(host: &WorldScene, p: [f32; 3]) -> Result<[f32; 2], String> {
    let v = host.view_projection();
    let c: [f32; 4] = std::array::from_fn(|r| v[r]*p[0] + v[4+r]*p[1] + v[8+r]*p[2] + v[12+r]);
    if !(c[3] > 0. && c[0].abs() < c[3] && c[1].abs() < c[3]) {
        return Err(format!("off-screen anchor {p:?}, clip {c:?}"));
    }
    Ok([960.*(1. + c[0]/c[3]), 540.*(1. - c[1]/c[3])])
}

// Two 64 x 80 strips around the projected ring, above the ground and clear of
// the central opening. Bright counts and channel sums are observations only.
fn rim_stats(rgba: &[u8], [x, y]: [f32; 2]) -> Option<[[u32; 4]; 2]> {
    let (x, y) = (x.round() as i32, y.round() as i32);
    if rgba.len() != 1920 * 1080 * 4 || !(88..=1832).contains(&x) || !(120..=1080).contains(&y) {
        return None;
    }
    let mut sides = [[0; 4]; 2];
    for (side, left) in sides.iter_mut().zip([x - 88, x + 24]) {
        for row in y - 120..y - 40 {
            let start = (row * 1920 + left) as usize * 4;
            for rgb in rgba[start..start + 64 * 4].chunks_exact(4) {
                for c in 0..3 { side[c] += u32::from(rgb[c]); }
                side[3] += u32::from(rgb[..3].iter().all(|&c| c >= 220));
            }
        }
    }
    Some(sides)
}

#[test]
fn portal_rim_stats_separate_sides_and_ignore_alpha_and_center() {
    let mut rgba = vec![0; 1920 * 1080 * 4];
    let anchor = [772.8, 393.2];
    for (x, color) in [(685, [220, 230, 255, 0]), (773, [255; 4]), (860, [255, 192, 0, 255])] {
        let start = (273 * 1920 + x) * 4;
        rgba[start..start + 4].copy_from_slice(&color);
    }
    assert_eq!(rim_stats(&rgba, anchor), Some([[220, 230, 255, 1], [255, 192, 0, 0]]));
    assert_eq!(rim_stats(&rgba, [87., 393.]), None);
}

// Sample both sides of a switch, including the unchanged control. Keep the last
// settled anchor during a missing placement so a blank tick is still observable.
fn observe_switch(
    host: &WorldScene, phase: &str, tick: usize, masks: [u8; 2],
    previous: &[Option<(u64, bool)>; 2], anchors: &mut [Option<[f32; 2]>; 2], rgba: &[u8],
    bad: &mut BTreeSet<String>,
) {
    let s = &host.scene.p_streamer;
    for (i, key) in KEYS.into_iter().enumerate() {
        let special = masks[i] & 4 != 0;
        let changed = previous[i].is_some_and(|(_, was)| was != special);
        let serials = crate::host_jobs::world_objects().map(|world| world.visit(|state| {
            state.spawned.get(&key).map(|row| row.1.clone()).unwrap_or_default()
        })).unwrap_or_default();
        let mut rows = Vec::new();
        for serial in serials {
            let Some(inst) = s.instances.get(&serial) else { continue };
            if inst.key != BASE && inst.key != SPECIAL { continue; }
            if let Ok(p) = pixel(host, [inst.world[12], inst.world[13], inst.world[14]]) {
                anchors[i] = Some(p);
            }
            let variant = if inst.key == SPECIAL { "gold" } else { "blue" };
            let activity = s.native.as_ref().and_then(|native| {
                let sim = native.sims.get(&serial)?;
                let effect = native.effects.get(&inst.key)?;
                let counts = effect.frames_indexed(&sim.inst).map(|live| {
                    let prepared = live.iter().filter(|(r, _)| host.scene.p_gpu.has_prepared_record(&inst.key, *r)).count();
                    (live.len(), prepared)
                }).map_err(|e| e.to_string());
                Some((sim.inst.frame, counts))
            });
            if changed && tick == 0 {
                if let Some(native) = &s.native
                    && let Some(sim) = native.sims.get(&serial)
                {
                    let budget = native.cfg.catch_up;
                    let due = crate::map_particles::placement_frame(host.scene.world_time.seconds, inst.spawned) + 1;
                    let steps = sim.inst.frame as usize;
                    println!("portal-replay {phase} owner={} serial={serial} due={due} steps={steps} budget={budget} sim_tick_ms={:.3}", IDS[i], sim.tick_ms);
                    // The preceding phase ran 112 presentations at 25 Hz. Each
                    // changed portal is settled before replacement in this fixture.
                    if due != budget || steps != due || steps == 0 {
                        bad.insert(format!("portal {key:#x} replay due={due} steps={steps} budget={budget}"));
                    }
                }
                if !matches!(&activity, Some((_, Ok((live, ready)))) if *live > 0 && live == ready) {
                    bad.insert(format!("portal {key:#x} replacement lacks prepared live records at switch"));
                }
            }
            rows.push((serial, variant, activity));
        }
        if changed && tick == 0 && (rows.len() != 1 || rows[0].1 != (if special { "gold" } else { "blue" })) {
            bad.insert(format!("portal {key:#x} expected one replacement on switch, got {rows:?}"));
        }
        let anchor = anchors[i];
        let rims = anchor.and_then(|p| rim_stats(rgba, p));
        println!("portal-switch {phase}/{tick:03} key={key:#x} owner={} changed={changed} special={special} prior={:?} current={rows:?} anchor={anchor:?} rims={rims:?}", IDS[i], previous[i]);
    }
}

// Check both live endpoints by object generation and actual resident simulation.
fn portals(host: &WorldScene, masks: [u8; 2], previous: &mut [Option<(u64, bool)>; 2]) -> Result<(), String> {
    let world = crate::host_jobs::world_objects().ok_or("no scoped world")?;
    let s = &host.scene.p_streamer;
    for (i, key) in KEYS.into_iter().enumerate() {
        let special = masks[i] & 4 != 0;
        let expected = if special { SPECIAL } else { BASE };
        let (variant, serials) = world.visit(|state| {
            (state.spawned_chronicle_portals.contains(&key),
             state.spawned.get(&key).map(|row| row.1.clone()).unwrap_or_default())
        });
        let programs: Vec<_> = serials.iter().filter_map(|id| s.instances.get(id))
            .filter(|inst| inst.key == BASE || inst.key == SPECIAL).collect();
        if variant != special || programs.len() != 1 || programs[0].key != expected {
            return Err(format!("endpoint {key:#x}: expected {expected}, variant={variant}, serials={serials:?}"));
        }
        let inst = programs[0];
        let serial = inst.serial;
        let native = s.native.as_ref().ok_or("no native particles")?;
        let sim = native.sims.get(&serial).ok_or("missing native portal")?;
        let effect = native.effects.get(expected).ok_or("no installed portal effect")?;
        let live = effect.frames_indexed(&sim.inst).map_err(|e| e.to_string())?;
        let count = live.len();
        if count == 0 { return Err(format!("portal {key:#x} has no live records")); }
        let missing: Vec<_> = live.iter().map(|(r, _)| *r)
            .filter(|&r| !host.scene.p_gpu.has_prepared_record(expected, r)).collect();
        if !missing.is_empty() {
            return Err(format!("portal {key:#x} serial {serial} {expected} missing GPU records {missing:?} of {count} live"));
        }
        if sim.inst.frame == 0 { return Err(format!("portal {key:#x} did not tick")); }
        if let Some((old, was)) = previous[i] {
            if was != special && (s.instances.contains_key(&old) || native.sims.contains_key(&old)) {
                return Err(format!("stale portal serial {old}"));
            }
            if was == special && old != serial { return Err(format!("unchanged portal {key:#x} restarted")); }
        }
        previous[i] = Some((serial, special));
        let p = pixel(host, [inst.world[12], inst.world[13], inst.world[14]])?;
        println!("endpoint {key:#x} serial {serial} pixel {p:?} tick {} records {count} {expected}", sim.inst.frame);
    }
    Ok(())
}

fn exercise(host: &mut WorldScene, inputs: &Inputs, dir: &Path) -> Result<(), String> {
    host.set_fixed_dt(Some(1. / 25.));
    host.install_monsters(&[], 16)?;
    let center = crate::world_host::generated::plan_start().ok_or("no town start")?;
    let [x, z] = center;
    host.set_focus(host.plan_to_act_hd(center));
    host.player_class(1);
    place(host, center, -6., false);
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let presented = host.frame(&mut |_, _, _, _| {})?.presented;
        if presented && host.resident() && host.scene.player_actor.is_some()
            && host.other_bounds().iter().any(|(id, _)| *id == IDS[1]) { break; }
        if Instant::now() >= deadline { return Err("terrain or installed heroes did not settle".into()); }
    }
    for (i, key) in KEYS.into_iter().enumerate() {
        let ground = host.plan_to_act_hd([x + [-13., 13.][i], z]);
        inputs.set_mode(key, 1);
        host.object_command(key, Some((59, BLUE, ground)));
    }
    let mut held: [Option<u64>; 2] = [None; 2];
    let mut previous: [Option<(u64, bool)>; 2] = [None; 2];
    let mut anchors = [None; 2];
    let mut seen = BTreeSet::new();
    let mut failures = Vec::new();
    for (name, masks) in [
        ("00-off", [0u8, 0]), ("01-local", [7, 0]), ("02-peer", [0, 7]),
        ("03-split", [2, 1]), ("04-off", [0, 0]),
    ] {
        println!("phase {name} confirmed masks {masks:?}");
        inputs.set_chronicle_footsteps(IDS.into_iter().enumerate()
            .filter_map(|(i, id)| (masks[i] & 1 != 0).then_some(id)));
        for i in 0..2 { inputs.set_chronicle_portal(KEYS[i], masks[i] & 4 != 0); }
        let mut fresh = BTreeSet::new();
        let mut steps = [false; 2];
        let mut glow = [false; 2];
        let mut bad = BTreeSet::new();
        for tick in 0..112 {
            // Identical out-and-back walk in each phase, with the camera fixed.
            let k = (tick as i32 - 40).clamp(0, 48);
            let dx = 6. - (k - 24).abs() as f32 * 0.5;
            place(host, center, dx, (41..=88).contains(&tick));
            let mut poses = [None; 2];
            let mut update = |stage: &mut dyn StagedOverlays| {
                for i in 0..2 {
                    poses[i] = stage.overlay_pose(OWNERS[i]);
                    if masks[i] & 2 == 0 {
                        if let Some(serial) = held[i].take() { stage.cut_overlay(serial); }
                    } else if let Some(pose) = poses[i] {
                        if let Some(serial) = held[i] {
                            if !stage.overlay_playing(serial) {
                                bad.insert(format!("owner {} lost continuous Backlight", IDS[i]));
                            }
                            stage.follow_overlay(serial, pose);
                        } else if stage.overlay_ready(BACK) {
                            held[i] = stage.start_overlay(BACK, pose);
                        }
                    }
                }
            };
            let frame_start = Instant::now();
            let frame = host.frame_with_unit_overlays(&mut |_, _, _, _| {}, Some(&mut update))?;
            let frame_ms = frame_start.elapsed().as_secs_f64() * 1000.;
            if tick <= 1 || tick == 111 {
                println!("portal-host-frame {name}/{tick:03} elapsed_ms={frame_ms:.3}");
            }
            if !frame.presented { return Err(format!("{name}/{tick}: missing presentation")); }
            let s = &host.scene.p_streamer;
            let mut receipt = Vec::new();
            for fx in &s.casts {
                let r = &fx.report;
                let step = r.program.eq_ignore_ascii_case(STEP);
                if !step && r.skill != "chronicle_backlight" { continue; }
                let serial = fx.serial();
                if !r.errors.is_empty() { bad.insert(format!("{} {:?}", r.skill, r.errors)); }
                if r.finished { continue; }
                let (at, records) = fx.probe();
                let decal = step && fx.decal_input().is_some_and(|(key, effect, inst, _, _)| {
                    crate::map_particles::cast_decals::live(key, effect, inst)
                });
                let live = !fx.turn_hidden() && (decal || (!records.is_empty() && s.instances.contains_key(&serial)));
                if step {
                    if name == "04-off" && tick == 111 && live {
                        bad.insert(format!("Footsteps serial {serial} still live after 112 disabled ticks"));
                    }
                    let i = if r.skill.starts_with("footprint avatar ") { 0 }
                        else if r.skill.starts_with("footprint other ") { 1 }
                        else { return Err(format!("unexpected Footsteps source {}", r.skill)); };
                    if seen.insert(serial) {
                        fresh.insert(serial);
                        if masks[i] & 1 == 0 { bad.insert(format!("new disabled Footsteps for {}", IDS[i])); }
                    }
                    // Old decals can finish naturally. Never count them toward a later owner.
                    if live && fresh.contains(&serial) && !steps[i] {
                        steps[i] = true;
                        receipt.push(format!("step-{}", IDS[i]));
                        println!("{name}/{tick} {} serial {serial} pixel {:?} records {} decal={decal}", r.skill, pixel(host, at)?, records.len());
                    }
                } else if let Some(i) = held.iter().position(|v| *v == Some(serial)) {
                    if live && !glow[i] {
                        glow[i] = true;
                        receipt.push(format!("backlight-{}", IDS[i]));
                        println!("{name}/{tick} {} serial {serial} pixel {:?} records {}", r.program, pixel(host, at)?, records.len());
                    }
                } else {
                    bad.insert(format!("unowned Backlight serial {serial}"));
                }
            }
            let capture = matches!(tick, 39 | 52 | 64 | 76 | 111) || !receipt.is_empty();
            let switching = (0..2).any(|i| previous[i].is_some_and(|(_, was)| was != (masks[i] & 4 != 0)));
            let observe = tick == 39 || tick == 111 || (tick < 39 && switching);
            if capture || observe {
                let rgba = match display(host, &format!("{name}/{tick}")) {
                    Ok(rgba) => rgba,
                    Err(e) if !capture => {
                        println!("portal-switch {name}/{tick:03} unavailable readback {e}");
                        Vec::new()
                    }
                    Err(e) => return Err(e),
                };
                if observe {
                    observe_switch(host, name, tick, masks, &previous, &mut anchors, &rgba, &mut bad);
                }
                if !capture { continue; }
                let mut label = format!("{name}-{tick:03}");
                for tag in receipt { label.push('-'); label.push_str(&tag); }
                save(&rgba, dir, &label)?;
                for i in 0..2 {
                    let at = poses[i].ok_or_else(|| format!("{label} no staged pose for {}", IDS[i]))?.at;
                    println!("{label} hero {} pixel {:?}", IDS[i], pixel(host, at)?);
                }
                if tick == 39 || tick == 111 {
                    if let Err(e) = portals(host, masks, &mut previous) { bad.insert(e); }
                }
            }
        }
        for i in 0..2 {
            if steps[i] != (masks[i] & 1 != 0) || glow[i] != (masks[i] & 2 != 0) {
                bad.insert(format!("owner {} mask {} live Footsteps {} Backlight {}", IDS[i], masks[i], steps[i], glow[i]));
            }
        }
        failures.extend(bad.into_iter().map(|e| format!("{name}: {e}")));
    }
    for key in KEYS { host.object_command(key, None); }
    host.frame(&mut |_, _, _, _| {})?;
    let s = &host.scene.p_streamer;
    for (serial, _) in previous.into_iter().flatten() {
        if s.instances.contains_key(&serial) || s.native.as_ref().is_some_and(|n| n.sims.contains_key(&serial)) {
            failures.push(format!("removed endpoint retained serial {serial}"));
        }
    }
    let removed = display(host, "05-removed")?;
    for (i, anchor) in anchors.into_iter().enumerate() {
        println!("portal-switch 05-removed owner={} anchor={anchor:?} rims={:?}", IDS[i], anchor.and_then(|p| rim_stats(&removed, p)));
    }
    save(&removed, dir, "05-removed")?;
    if failures.is_empty() { Ok(()) } else { Err(failures.join("\n")) }
}
