//! clientportal round 1319: HD door mode clips on the server object path, headless, one launch.
//!
//! Opens `WorldScene` as d2r-client does (level 1, the camp), supplies six server doors around the start through
//! `ServerObjectHost::object_command` (record -1: never bound to a camp preset, so the server path draws them),
//! and drives their live mode through `object_fx::set_mode` as d2r-client's `portal_pick` does:
//!
//! | door | draw form (round 1319 census) |
//! |---|---|
//! | door_wooden_left, door_wooden_right | instance matrix (one rigid mesh on `main_bind_jnt`) |
//! | door_cathedral_double | posed rows (two rigid leaves on two bones) |
//! | door_courtyard_double_left | posed rows (skinned leaves) |
//! | gate | instance matrix, Operating 0.967 s |
//! | tomb_door_left | instance matrix, Operating 0.300 s |
//! | chest_5 x3 | posed rows (skinned), one model: one driven, one held Opened, one held Neutral |
//!
//! The three chests share one model: they check the per-instance pose variants (`door_anim`), so the driven chest
//! opens while the other two keep their own held poses.
//!
//! Optional (not waited for, informational verdict): the shrines of [`SHRINES`], driven 0 -> 1 -> 0 with the doors
//! (Neutral outside the Operating dumps). The Den shrine program (`object_fx::PROGRAMS`, packed at
//! `__a_ObjectState` 1) has live layers only in state 1 (round 1315 CPU probe), so its fire shows in the Operating
//! dumps. Round 1319c packs the other shrine programs: a wilderness shrine at Neutral (fire before use) and a health
//! shrine at Operating (liquid mesh in both states, bubbles in Operating).
//!
//! Event-driven timeline after every door is drawn: Neutral (0); Operating (1), dumps 0.15 s and 0.5 s after the
//! switch; Opened (2), dump 0.2 s after; Special0 (3, the closing clip), dumps 0.05 s and 0.35 s after; Neutral, dump
//! 0.2 s after. Dumps 1920x1080 frames and the drawn screen box of every door. Checks: each door moved between
//! Neutral and Opened (its box changed, or the pixels in its Neutral box changed by more than twice the end
//! difference) and is back at the end; each held chest stays steady (box unchanged, pixel difference below 3).
//! Exit 0 when every object passed, 2 otherwise. After `index.json` the harness prints `DOORS MEASURED DONE` and
//! ends at once through `TerminateProcess` (no teardown: the measured work ends there, the process exit tail is the
//! kernel's). It reads `D2R_STOP_FILE` (gpu_run `--stop-env`) in every frame loop: a stop request ends the timeline,
//! writes what was dumped and exits 75.
//!
//! `--part doors` (the 9 doors and chests, no shrine), `--part shrines` (the 3 shrines, no door) or
//! `--part all` (default, both; run 6 measured 53.3 s), one GPU hold per part. Each part loads only its own object
//! programs (`D2R_OBJECT_FX_ONLY`, set here unless the caller set it): the scene start builds a render pipeline
//! for every pair of the object catalogue, and the 75 shrine programs added 21 pairs and 8.4 s of pipeline creation
//! in run 6. `MEASURED DONE` prints the process private commit (`loss::process_commit`).
//!
//! `--warm`: run the part up to "all doors drawn" and exit there (`DOORS WARM DONE`), no timeline, no dump. The
//! particle pair cache keys each pair by its scene number (`map-particles/pair<N>`), so another program set
//! renumbers pairs and translates them again inside the hold (run 5: 254 translations, the scene opened at 51.9 s):
//! a warm launch pays that in its own short hold and the render launch after it finds every pair cached.
//!
//! `--part portals` places the town portal and two red portal records ([`PORTALS`], their own
//! definitions and programs, packed at Opened 2) held at Opened through the whole timeline, and the three shrines of
//! [`HOST_SHRINES`] (the programs the round 1319h pack host packs), driven 0 -> 1 -> 0 like the shrines part.
//! No door. No portal verdict: the dumps are inspected; the shrines get the informational verdict. `all` does not
//! include them.
//!
//!     client-doors --root <installed root> --out <dir> [--seed N] [--level 1] [--part doors|shrines|portals|all] [--warm]
//!
//! For doors, compare the supported wooden and courtyard doors in modes 2, 5 and 4 with
//! a final frame taken after removing them. Require the host's confirmed hidden rows as well.
//! The ignored GPU test takes `D2R_DOORS_GPU=<root>|<out>|<part>`. For the Den of Evil hover timeline
//! set `D2R_START_FROM=8` and use part `den` (equivalent to `--part den --level 2 --start-map entrance`).

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    imp::hard_exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-doors: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-doors needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    /// Ends the process without the DLL detach pass: `std::process::exit` (ExitProcess) hung for minutes in the
    /// first GPU run after the teardown (driver and particle-builder threads still alive), holding the GPU lock.
    pub fn hard_exit(code: i32) -> ! {
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn TerminateProcess(process: isize, code: u32) -> i32;
        }
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        // As client-equip does: TerminateProcess skips the DLL detach routines that ExitProcess runs (HYPOTHESIS:
        // the GPU driver's user-mode DLL spends the exit stall there). The kernel still frees the address space after
        // it (UNRESOLVED tail, host-load dependent). D2R_DOORS_EXIT=exit restores std::process::exit.
        if std::env::var("D2R_DOORS_EXIT").is_ok_and(|v| v == "exit") {
            std::process::exit(code)
        }
        // SAFETY: the pseudo handle of this process; TerminateProcess does not return on success.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::exit(code)
    }

    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::object_pick::actors::ServerObjectHost;
    use d2r_render::world_frame::{LocalHero, WorldFrameHost, WorldOpenOptions};
    use d2r_render::world_host::client::WorldScene;
    use d2r_render::world_host::object_fx::set_mode;

    /// (key, definition, plan offset from the start in HD units, held mode: `None` = driven through the timeline).
    const DOORS: [(u64, &str, [f32; 2], Option<u8>); 9] = [
        ((1 << 32) | 9101, "data/hd/objects/doors/door_wooden_left.json", [-14., -8.], None),
        ((1 << 32) | 9102, "data/hd/objects/doors/door_wooden_right.json", [-4., -12.], None),
        ((1 << 32) | 9103, "data/hd/objects/doors/door_cathedral_double.json", [8., -12.], None),
        ((1 << 32) | 9104, "data/hd/objects/doors/door_courtyard_double_left.json", [18., -6.], None),
        ((1 << 32) | 9105, "data/hd/objects/doors/gate.json", [-12., 8.], None),
        ((1 << 32) | 9106, "data/hd/objects/doors/tomb_door_left.json", [10., 8.], None),
        ((1 << 32) | 9107, CHEST, [-2., 28.], None),
        // Keep the entire held Opened box clear of the driven tomb door behind [13, 13] and the campfire
        // behind [3, 23]. One spacing left of the driven chest on the same screen row.
        ((1 << 32) | 9108, CHEST, [-7., 33.], Some(2)),
        ((1 << 32) | 9109, CHEST, [8., 18.], Some(0)),
    ];
    /// Skinned chest (posed rows; round 1319 census: Operating 0.10 s).
    const CHEST: &str = "data/hd/objects/chests/chest_5.json";
    /// The Den of Evil shrine (directory of the packed program `magic_shrines_caves_act_1`; definition name assumed
    /// from that directory: if it is not installed the shrine is reported as not drawn and nothing else changes).
    const SHRINES: [(u64, &str, [f32; 2]); 3] = [
        // 15 HD units further left than rounds 1315-1319c ([-8, 22]); there its Operating light lit the
        // ground in the held Opened chest's box and failed that chest's steady check (harness placement, not render).
        ((1 << 32) | 9110, "data/hd/objects/shrines_other/magic_shrines_caves_act_1.json", [-23., 37.]),
        ((1 << 32) | 9111, "data/hd/objects/shrines_other/shrine_wilderness_exp_2.json", [28., 4.]),
        ((1 << 32) | 9112, "data/hd/objects/shrines_healthmana/shrine_health.json", [34., 14.]),
    ];
    /// Round 1319h portals (objects.txt records 59, 60, 321), held at Opened (2). Harness placement only.
    /// `--part tp`: six town portals on a screen row. The town portal program has no mode-gated layers, so
    /// its opening follows the effect's age: the warm-up portals are removed and the row is supplied again (new keys,
    /// Operating) at staggered times so that one dump shows the opening at these ages in seconds (retail clip: the
    /// slit, then the wide oval at about 0.08..0.23 s, the steady ring from about 0.4 s after the slit).
    const TP: [(u64, f32, [f32; 2]); 6] = [
        ((1 << 32) | 9130, 1.6, [-15., 15.]),
        ((1 << 32) | 9131, 0.8, [-9., 9.]),
        ((1 << 32) | 9132, 0.4, [-3., 3.]),
        ((1 << 32) | 9133, 0.25, [3., -3.]),
        ((1 << 32) | 9134, 0.15, [9., -9.]),
        ((1 << 32) | 9135, 0.05, [15., -15.]),
    ];
    const TP_DEF: &str = "data/hd/objects/vfx_only/town_portal.json";
    const PORTALS: [(u64, &str, [f32; 2]); 3] = [
        ((1 << 32) | 9120, "data/hd/objects/vfx_only/town_portal.json", [-7., 7.]),
        ((1 << 32) | 9121, "data/hd/objects/vfx_only/portal_permanent.json", [7., -7.]),
        ((1 << 32) | 9122, "data/hd/objects/vfx_only/permanent_portal_2.json", [9., 9.]),
    ];
    /// the shrines whose programs pack under the round 1319h host (cast instance rule). Harness
    /// placement only.
    const HOST_SHRINES: [(u64, &str, [f32; 2]); 3] = [
        ((1 << 32) | 9123, "data/hd/objects/shrines_other/holy_shrine_act_1.json", [-15., -3.]),
        ((1 << 32) | 9124, "data/hd/objects/shrines_other/snake_woman_shrine.json", [-3., -15.]),
        ((1 << 32) | 9125, "data/hd/objects/shrines_other/shrine_magic_sewer_2.json", [19., 1.]),
    ];
    /// Wells (Act I HP spring `healing_well`, `fountain_1`, `fountain_5`) + Cairn Stones + scripted quest objects.
    /// (key, definition, HD offset from start, held mode: None = driven 0 -> 1 -> 2).
    const QUESTS: [(u64, &str, [f32; 2], Option<u8>); 15] = [
        ((1 << 32) | 9201, "data/hd/objects/fountains/fountain_1.json", [-22., -4.], Some(0)),
        ((1 << 32) | 9214, "data/hd/objects/wells/healing_well.json", [-24., 6.], Some(0)),
        ((1 << 32) | 9215, "data/hd/objects/fountains/fountain_5.json", [-24., 16.], Some(0)),
        ((1 << 32) | 9202, "data/hd/objects/env_stone/stone_alpha.json", [-16., -16.], None),
        ((1 << 32) | 9203, "data/hd/objects/vfx_only/portal_permanent.json", [-6., -18.], Some(2)),
        ((1 << 32) | 9204, "data/hd/objects/env_manmade/gibbet.json", [6., -18.], None),
        ((1 << 32) | 9205, "data/hd/objects/vfx_only/cain_portal.json", [14., -14.], Some(2)),
        ((1 << 32) | 9206, "data/hd/objects/env_manmade/beneath_the_city_lever.json", [22., -4.], None),
        ((1 << 32) | 9207, "data/hd/objects/env_manmade/beneath_the_city_stairs.json", [26., 4.], None),
        ((1 << 32) | 9208, "data/hd/objects/env_pillars/seven_tombs_receptacle.json", [-18., 12.], None),
        ((1 << 32) | 9209, "data/hd/objects/doors/duriels_door.json", [-10., 18.], None),
        ((1 << 32) | 9210, "data/hd/objects/doors/duriel_portal.json", [-2., 22.], None),
        ((1 << 32) | 9211, "data/hd/objects/env_manmade/soul_stone_forge.json", [10., 18.], None),
        ((1 << 32) | 9212, "data/hd/objects/env_manmade/compelling_orb.json", [18., 12.], None),
        ((1 << 32) | 9213, "data/hd/objects/env_manmade/mephisto_door.json", [14., 2.], None),
    ];
    /// Chaos Sanctuary Seals 1..5, Act III Durance blood-moat bridge
    /// (`mephisto_bridge`), Act II Tainted Sun Altar (`tainted_sun_shrine` + `yellow_ball_glow_intro/2`), and
    /// Radament death `HandofGodMissile` sky beam.
    const SEALS: [(u64, &str, [f32; 2], Option<u8>); 7] = [
        ((1 << 32) | 9221, "data/hd/objects/env_manmade/diablo_seal_1.json", [-20., -10.], None),
        ((1 << 32) | 9222, "data/hd/objects/env_manmade/diablo_seal_2.json", [-10., -16.], None),
        ((1 << 32) | 9223, "data/hd/objects/env_manmade/diablo_seal_3.json", [2., -18.], None),
        ((1 << 32) | 9224, "data/hd/objects/env_manmade/diablo_seal_4.json", [14., -14.], None),
        ((1 << 32) | 9225, "data/hd/objects/env_manmade/diablo_seal_5.json", [22., -4.], None),
        ((1 << 32) | 9226, "data/hd/objects/env_skeletons/mephisto_bridge.json", [-12., 12.], None),
        ((1 << 32) | 9227, "data/hd/objects/shrines_other/tainted_sun_shrine.json", [12., 12.], None),
    ];
    /// Every OperateFn 22 well
    /// of objects.txt (14), the six Casket records, two magic shrines and the three portals, in one scene.
    /// Kind: 0 well (driven 0 -> 1 -> 2 -> 0: full, one drink, two drinks, refilled), 1 casket or shrine (driven
    /// 0 -> 1 -> 2, then held Opened), 2 portal (held Opened). Harness placement only (rows of 10 HD units).
    const WELLS: [(u64, &str, [f32; 2], u8); 25] = [
        ((1 << 32) | 9301, "data/hd/objects/fountains/fountain_1.json", [-30., -22.], 0),
        ((1 << 32) | 9302, "data/hd/objects/fountains/fountain_2.json", [-20., -22.], 0),
        ((1 << 32) | 9303, "data/hd/objects/fountains/fountain_3.json", [-10., -22.], 0),
        ((1 << 32) | 9304, "data/hd/objects/fountains/fountain_4.json", [0., -22.], 0),
        ((1 << 32) | 9305, "data/hd/objects/fountains/fountain_5.json", [10., -22.], 0),
        ((1 << 32) | 9306, "data/hd/objects/fountains/fountain_6.json", [20., -22.], 0),
        ((1 << 32) | 9307, "data/hd/objects/fountains/fountain_7.json", [30., -22.], 0),
        ((1 << 32) | 9308, "data/hd/objects/fountains/fountain_8.json", [-30., -10.], 0),
        ((1 << 32) | 9309, "data/hd/objects/wells/tomb_well.json", [-20., -10.], 0),
        ((1 << 32) | 9310, "data/hd/objects/wells/well_exp.json", [-10., -10.], 0),
        ((1 << 32) | 9311, "data/hd/objects/wells/well_snowy.json", [0., -10.], 0),
        ((1 << 32) | 9312, "data/hd/objects/wells/well_baal.json", [10., -10.], 0),
        ((1 << 32) | 9313, "data/hd/objects/wells/well_temple.json", [20., -10.], 0),
        ((1 << 32) | 9314, "data/hd/objects/wells/well_ice_cave.json", [30., -10.], 0),
        ((1 << 32) | 9321, "data/hd/objects/caskets/casket_1.json", [-25., 2.], 1),
        ((1 << 32) | 9322, "data/hd/objects/caskets/casket_2.json", [-15., 2.], 1),
        ((1 << 32) | 9323, "data/hd/objects/caskets/casket_3.json", [-5., 2.], 1),
        ((1 << 32) | 9324, "data/hd/objects/caskets/casket_4.json", [5., 2.], 1),
        ((1 << 32) | 9325, "data/hd/objects/caskets/casket_5.json", [15., 2.], 1),
        ((1 << 32) | 9326, "data/hd/objects/caskets/casket_6.json", [25., 2.], 1),
        ((1 << 32) | 9331, "data/hd/objects/shrines_other/magic_shrines_caves_act_1.json", [-25., 14.], 1),
        ((1 << 32) | 9332, "data/hd/objects/shrines_other/shrine_wilderness_exp_2.json", [-12., 14.], 1),
        ((1 << 32) | 9341, "data/hd/objects/vfx_only/town_portal.json", [2., 14.], 2),
        ((1 << 32) | 9342, "data/hd/objects/vfx_only/portal_permanent.json", [14., 14.], 2),
        ((1 << 32) | 9343, "data/hd/objects/vfx_only/permanent_portal_2.json", [26., 14.], 2),
    ];
    /// The town portal and its red records, the
    /// Act I waypoint, the Arcane Sanctuary portal and four effect-only definitions, in one scene for the camera-facing
    /// A/B (`D2R_OBJECT_FX_VIEW`, `D2R_EFFECT_ROOT_RULE`). Same kinds as [`WELLS`]: 2 held Opened, 3 held
    /// Neutral. A definition that is not installed or not packed is reported as not drawn. Harness placement only.
    const FACING_EFFECTS: [(u64, &str, [f32; 2], u8); 10] = [
        ((1 << 32) | 9401, "data/hd/objects/vfx_only/town_portal.json", [-8., 0.], 2),
        ((1 << 32) | 9402, "data/hd/objects/vfx_only/portal_permanent.json", [6., -12.], 2),
        ((1 << 32) | 9403, "data/hd/objects/vfx_only/permanent_portal_2.json", [12., 6.], 2),
        ((1 << 32) | 9404, "data/hd/objects/waypoint_portals/waypoint_outside_act_1.json", [-22., -14.], 2),
        ((1 << 32) | 9405, "data/hd/objects/waypoint_portals/arcane_sanctuary_portal.json", [-24., 10.], 2),
        ((1 << 32) | 9406, "data/hd/objects/vfx_only/arcane_rune_1.json", [20., -16.], 3),
        ((1 << 32) | 9407, "data/hd/objects/vfx_only/arcane_rune_3.json", [26., -6.], 3),
        ((1 << 32) | 9408, "data/hd/objects/vfx_only/fire_small.json", [-10., 18.], 3),
        ((1 << 32) | 9409, "data/hd/objects/vfx_only/ripple_1.json", [4., 20.], 3),
        ((1 << 32) | 9410, "data/hd/objects/vfx_only/hellfire_1.json", [22., 16.], 3),
    ];
    /// 1209 order 2 (Q41b, ambient view): the Act I waypoint (its only camera-facing parts are the two
    /// `vfx_waypoint_fire` flames; no installed waypoint definition names a portal program), the Arcane Sanctuary
    /// teleport pad (`vfx_arcaneportal_red_rotated` reads the camera) and the town portal for reference, in open
    /// ground. Kinds as [`FACING_EFFECTS`]. Harness placement only.
    const FACING_PORTALS: [(u64, &str, [f32; 2], u8); 4] = [
        ((1 << 32) | 9421, "data/hd/objects/waypoint_portals/waypoint_outside_act_1.json", [22., -10.], 2),
        ((1 << 32) | 9422, "data/hd/objects/waypoint_portals/teleport_pad_1.json", [-12., 20.], 0),
        ((1 << 32) | 9423, "data/hd/objects/vfx_only/town_portal.json", [-8., 0.], 2),
        ((1 << 32) | 9424, "data/hd/objects/waypoint_portals/teleport_pad_3.json", [6., 16.], 0),
    ];
    fn is_well(k: u64) -> bool {
        WELLS.iter().chain(FACING_EFFECTS.iter()).chain(FACING_PORTALS.iter()).any(|w| w.0 == k)
    }
    fn is_shrine(k: u64) -> bool {
        SHRINES.iter().chain(HOST_SHRINES.iter()).any(|s| s.0 == k)
    }
    fn is_quest(k: u64) -> bool {
        QUESTS.iter().chain(SEALS.iter()).any(|q| q.0 == k)
    }

    /// gpu_run `--stop-env`: the runner creates this file at the cap.
    fn stop_requested() -> bool {
        std::env::var_os("D2R_STOP_FILE").is_some_and(|p| Path::new(&p).exists())
    }

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        part: String,
        warm: bool,
        start_map: Option<String>,
    }

    #[cfg(test)]
    fn args() -> Result<Args, String> {
        let value = std::env::var("D2R_DOORS_GPU").map_err(|_| "D2R_DOORS_GPU=<root>|<out>|<part> is not set".to_string())?;
        gpu_args(&value, std::env::var("D2R_START_FROM").ok().as_deref())
    }

    #[cfg(test)]
    fn gpu_args(value: &str, start_from: Option<&str>) -> Result<Args, String> {
        let mut fields = value.split('|');
        let (Some(root), Some(out), Some(part), None) = (fields.next(), fields.next(), fields.next(), fields.next()) else {
            return Err("D2R_DOORS_GPU: expected <root>|<out>|<part>".into());
        };
        if root.trim().is_empty() || out.trim().is_empty() || part.trim().is_empty() {
            return Err("D2R_DOORS_GPU: root, out and part must be nonempty".into());
        }
        let mut flags = vec!["--root", root, "--out", out, "--part", part];
        if part == "den" {
            // rof::play_start_joined reads the destination separately from the Blood Moor level.
            if start_from.map(str::trim) != Some("8") {
                return Err("den requires D2R_START_FROM=8 (Den of Evil)".into());
            }
            flags.extend(["--level", "2", "--start-map", "entrance"]);
        }
        parse_args(flags.into_iter().map(str::to_owned))
    }

    #[cfg(not(test))]
    fn args() -> Result<Args, String> {
        parse_args(std::env::args().skip(1))
    }

    fn parse_args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-doors".into(), seed: 0x1300, level: "1".into(), part: "all".into(), warm: false, start_map: None };
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--part" => a.part = v()?,
                "--warm" => a.warm = true,
                "--start-map" => a.start_map = Some(v()?),
                _ => return Err(format!("unknown option {k}")),
            }
        }
        if !["doors", "shrines", "portals", "quests", "seals", "wells", "face", "face_b", "den", "doors", "tp", "all"].contains(&a.part.as_str()) {
            return Err(format!("--part {}: doors, shrines, portals, quests, seals, wells, face, face_b, den, doors, tp or all", a.part));
        }
        Ok(a)
    }

    #[test]
    fn doors_selector_den_uses_blood_moor_entrance() {
        let a = gpu_args("game root|dump dir|den", Some("8")).unwrap();
        assert_eq!(a.root, Path::new("game root"));
        assert_eq!(a.out, Path::new("dump dir"));
        assert_eq!(a.part, "den");
        assert_eq!(a.level, "2");
        assert_eq!(a.start_map.as_deref(), Some("entrance"));
        assert_eq!(a.seed, 0x1300);
        assert!(!a.warm);
    }

    #[test]
    fn doors_selector_keeps_camp_defaults() {
        for part in ["all", "doors", "doors", "shrines", "portals", "tp", "quests", "seals", "wells", "face", "face_b"] {
            let a = gpu_args(&format!("root|out|{part}"), None).unwrap();
            assert_eq!(a.part, part);
            assert_eq!(a.level, "1");
            assert_eq!(a.start_map, None);
        }
    }

    #[test]
    fn doors_selector_rejects_bad_fields_and_wrong_warp() {
        for value in ["root|out", "|out|all", "root| |doors", "root|out|", "root|out|typo", "root|out|den|entrance"] {
            assert!(gpu_args(value, Some("8")).is_err(), "{value}");
        }
        for from in [None, Some(""), Some("1"), Some("8x")] {
            assert!(gpu_args("root|out|den", from).is_err(), "{from:?}");
        }
    }

    /// The presented output of one frame, read back when asked (client-other-players pattern).
    #[derive(Default)]
    struct Grab {
        want: bool,
        pending: Option<(wgpu::Buffer, u32, u32, u32, wgpu::TextureFormat)>,
        error: Option<String>,
    }

    fn present_into(grab: Rc<RefCell<Grab>>) -> impl FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture) {
        move |device, _queue, encoder, texture| {
            let mut g = grab.borrow_mut();
            if !g.want {
                return;
            }
            g.want = false;
            if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
                g.error = Some(format!("output texture has no COPY_SRC ({:?})", texture.usage()));
                return;
            }
            let (w, h) = (texture.width(), texture.height());
            let row = (w * 4).div_ceil(256) * 256;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("client-doors readback"),
                size: u64::from(row) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            g.pending = Some((buffer, w, h, row, texture.format()));
        }
    }

    /// Maps the read-back buffer of the last presented frame, writes it as RGB PNG and returns the RGB bytes.
    fn save(grab: &RefCell<Grab>, device: Option<&wgpu::Device>, path: &Path) -> Result<Vec<u8>, String> {
        let mut g = grab.borrow_mut();
        if let Some(e) = g.error.take() {
            return Err(e);
        }
        let (buffer, w, h, row, format) = g.pending.take().ok_or("no frame was presented")?;
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(d) = device {
                let _ = d.poll(wgpu::PollType::Poll);
            }
            match rx.try_recv() {
                Ok(r) => {
                    r.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => return Err(format!("readback map: {e:?}")),
            }
        }
        let data = slice.get_mapped_range().map_err(|e| format!("read-back range: {e:?}"))?;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..][..(w * 4) as usize];
            for px in line.chunks_exact(4) {
                let p = [px[0], px[1], px[2], px[3]];
                match format {
                    wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => rgb.extend([p[0], p[1], p[2]]),
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => rgb.extend([p[2], p[1], p[0]]),
                    wgpu::TextureFormat::Rgb10a2Unorm => {
                        let v = u32::from_le_bytes(p);
                        rgb.extend([(v & 1023) >> 2, ((v >> 10) & 1023) >> 2, ((v >> 20) & 1023) >> 2].map(|c| c as u8));
                    }
                    f => return Err(format!("output format {f:?} not supported by the dump")),
                }
            }
        }
        drop(data);
        buffer.unmap();
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().and_then(|mut wr| wr.write_image_data(&rgb)).map_err(|e| e.to_string())?;
        Ok(rgb)
    }

    /// Mean absolute RGB difference of two 1920x1080 dumps inside a screen box (every second pixel).
    fn box_diff(a: &[u8], b: &[u8], r: &[f32; 4]) -> f32 {
        let (x0, y0) = (r[0].max(0.) as usize, r[1].max(0.) as usize);
        let (x1, y1) = (((r[0] + r[2]) as usize).min(1920), ((r[1] + r[3]) as usize).min(1080));
        let (mut sum, mut n) = (0u64, 0u64);
        for y in (y0..y1).step_by(2) {
            for x in (x0..x1).step_by(2) {
                let i = (y * 1920 + x) * 3;
                if i + 2 < a.len().min(b.len()) {
                    sum += (0..3).map(|c| u64::from(a[i + c].abs_diff(b[i + c]))).sum::<u64>();
                    n += 3;
                }
            }
        }
        if n == 0 { 0. } else { sum as f32 / n as f32 }
    }

    fn boxes(host: &WorldScene) -> BTreeMap<u64, [f32; 4]> {
        host.object_bounds().into_iter().filter(|(k, _)| DOORS.iter().any(|d| d.0 == *k) || is_shrine(*k) || is_quest(*k) || is_well(*k)).collect()
    }

    // Intersection of this fixture with the host's verified single-part door catalog.
    fn checked_record(part: &str, def: &str) -> Option<u16> {
        if part != "doors" {
            return None;
        }
        match def {
            "data/hd/objects/doors/door_wooden_left.json" => Some(15),
            "data/hd/objects/doors/door_wooden_right.json" => Some(16),
            "data/hd/objects/doors/door_courtyard_double_left.json" => Some(23),
            _ => None,
        }
    }

    const HIDDEN_STEPS: [(&str, u8); 3] = [("04-opened", 2), ("04b-blocked", 5), ("04c-corpse-blocked", 4)];
    const EMPTY: &str = "08-removed";

    type HiddenRow = (u64, u16, u8, [f32; 4]);

    fn confirmed_hidden(rows: &[HiddenRow], key: u64, record: u16, mode: u8, drawn: bool) -> bool {
        let mut matches = rows.iter().filter(|row| row.0 == key);
        let Some(&(_, rec, shown, r)) = matches.next() else { return false };
        !drawn && matches.next().is_none() && rec == record && shown == mode
            && r.iter().all(|v| v.is_finite()) && r[2] > 0. && r[3] > 0.
            && r[0] < 1920. && r[1] < 1080. && r[0] + r[2] > 0. && r[1] + r[3] > 0.
    }

    // Sample only pixels for which both neutral controls agree and the removed control differs.
    // Count ambiguous samples against the verdict. The thresholds are diagnostic, not game data.
    #[derive(Default)]
    struct Evidence {
        changed: usize,
        empty: usize,
    }

    impl Evidence {
        fn sample(&mut self, a: &[u8], b: &[u8], removed: &[u8], actual: &[u8]) {
            let distance = |x: &[u8], y: &[u8]| x.iter().zip(y).map(|(&l, &r)| u32::from(l.abs_diff(r))).sum::<u32>();
            let contrast = distance(a, removed).min(distance(b, removed));
            if contrast >= 72 && 2 * distance(a, b) < contrast {
                self.changed += 1;
                if 2 * distance(actual, removed) < distance(actual, a).min(distance(actual, b)) {
                    self.empty += 1;
                }
            }
        }

        fn passes(&self) -> bool {
            self.changed >= 64 && 5 * self.empty >= 4 * self.changed
        }
    }

    fn leaf_pixels(pixels: &BTreeMap<&str, Vec<u8>>, rect: Option<&[f32; 4]>, name: &str) -> Option<Evidence> {
        let &r = rect?;
        if !r.iter().all(|v| v.is_finite()) || r[2] <= 0. || r[3] <= 0. {
            return None;
        }
        let frames = [pixels.get("01-neutral")?, pixels.get("07-neutral")?, pixels.get(EMPTY)?, pixels.get(name)?];
        if frames.iter().any(|rgb| rgb.len() != 1920 * 1080 * 3) {
            return None;
        }
        let mut evidence = Evidence::default();
        for y in (r[1].max(0.) as usize..((r[1] + r[3]) as usize).min(1080)).step_by(2) {
            for x in (r[0].max(0.) as usize..((r[0] + r[2]) as usize).min(1920)).step_by(2) {
                let i = (y * 1920 + x) * 3;
                let [a, b, removed, actual] = frames.map(|rgb| &rgb[i..i + 3]);
                evidence.sample(a, b, removed, actual);
            }
        }
        Some(evidence)
    }

    #[test]
    fn doors_requires_unique_hidden_owner_and_exact_mode() {
        let records = DOORS.iter().filter_map(|d| checked_record("doors", d.1)).collect::<Vec<_>>();
        assert_eq!(records, [15, 16, 23]);
        assert!(DOORS.iter().all(|d| checked_record("doors", d.1).is_none()));
        assert_eq!(HIDDEN_STEPS.map(|s| s.1), [2, 5, 4]);
        for (_, mode) in HIDDEN_STEPS {
            let row = (42, 16, mode, [30., 10., 50., 60.]);
            let valid = |rows: &[HiddenRow]| confirmed_hidden(rows, 42, 16, mode, false);
            assert!(valid(&[row]));
            assert!(!valid(&[]) && !valid(&[row, row]));
            assert!(!confirmed_hidden(&[row], 42, 16, mode, true));
            assert!(!valid(&[(43, 16, mode, row.3)]));
            assert!(!valid(&[(42, 15, mode, row.3)]));
            assert!(!valid(&[(42, 16, if mode == 5 { 4 } else { 5 }, row.3)]));
            assert!(!valid(&[(42, 16, mode, [f32::NAN; 4])]));
        }
    }

    #[test]
    fn doors_rejects_visible_leaf_and_indistinguishable_controls() {
        let (door, empty) = ([180; 3], [10; 3]);
        let mut e = Evidence::default();
        for _ in 0..64 {
            e.sample(&door, &door, &door, &door);
            e.sample(&door, &empty, &empty, &empty);
        }
        assert_eq!(e.changed, 0);
        for _ in 0..63 {
            e.sample(&door, &door, &empty, &empty);
        }
        assert!(!e.passes());
        e.sample(&door, &door, &empty, &empty);
        assert!(e.passes());
        for _ in 0..16 {
            e.sample(&door, &door, &empty, &door);
        }
        assert!(e.passes());
        e.sample(&door, &door, &empty, &door);
        assert!(!e.passes());
        assert!(leaf_pixels(&BTreeMap::new(), Some(&[0., 0., 20., 20.]), "04b-blocked").is_none());
    }

    fn differ(a: Option<&[f32; 4]>, b: Option<&[f32; 4]>, px: f32) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => a.iter().zip(b).any(|(x, y)| (x - y).abs() > px),
            _ => true,
        }
    }

    fn shot(step: &str, t: f32, png: &Path, b: &BTreeMap<u64, [f32; 4]>) -> serde_json::Value {
        let boxes: BTreeMap<String, Vec<f32>> = b.iter().map(|(k, r)| (format!("{k:#x}"), r.to_vec())).collect();
        serde_json::json!({"step": step, "t": t, "png": png.file_name().map(|f| f.to_string_lossy().to_string()), "boxes": boxes})
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        let t0 = Instant::now();
        let doors: Vec<(u64, &str, [f32; 2], Option<u8>)> = DOORS.iter().copied().filter(|_| a.part == "doors" || a.part == "doors" || a.part == "all").collect();
        let shrines: Vec<(u64, &str, [f32; 2])> = if a.part == "portals" {
            HOST_SHRINES.to_vec()
        } else {
            SHRINES.iter().copied().filter(|_| a.part == "shrines" || a.part == "all").collect()
        };
        let portals: Vec<(u64, &str, [f32; 2])> = PORTALS.iter().copied().filter(|_| a.part == "portals").collect();
        let quests: Vec<(u64, &str, [f32; 2], Option<u8>)> = if a.part == "quests" {
            QUESTS.to_vec()
        } else if a.part == "seals" {
            SEALS.to_vec()
        } else {
            Vec::new()
        };
        let wells: Vec<(u64, &str, [f32; 2], u8)> = match a.part.as_str() {
            "wells" => WELLS.to_vec(),
            "face" => FACING_EFFECTS.to_vec(),
            "face_b" => FACING_PORTALS.to_vec(),
            _ => Vec::new(),
        };
        // Object programs of this part only (bundle keys of object_fx::PROGRAMS).
        let only = match a.part.as_str() {
            "doors" | "doors" | "den" | "tp" => Some("1314townportal"),
            "shrines" => Some("1314townportal,1314shrinecave1,1319shrinewildernessexp2,1319shrinehealth"),
            "portals" => Some("1314townportal,redportal_h,redversionportal_h,1319holyshrineact1,1319snakewomanshrine,1319shrinemagicsewer2"),
            "quests" => Some("1314townportal,redportal_h,1204wellfountain1,1204wellhealing,1204wellfountain5,1204stoneglowlight,1204stoneglow,1204cairnbolt,1204cairnground,1204qdurieldust,1204qhellforge,1204qcompellingorb,1204qsewerstairs,1204evhoradricstaff,1204evsmithholebirth,1204evsmithholeneutral"),
            "wells" => Some("1314townportal,redportal_h,redversionportal_h,1314shrinecave1,1319shrinewildernessexp2,1204wellfountain1,1204wellfountain2,1204wellfountain3,1204wellfountain4,1204wellfountain5,1204wellfountain6,1204wellfountain7,1204wellfountain8,1204welltomb,1204wellexp,1204wellsnowy,1204wellbaal,1204welltemple,1204wellicecave"),
            "face_b" => Some("1314townportal,1204arcanepadred,1204arcanepadrot"),
            "face" => Some("1314townportal,redportal_h,redversionportal_h,1204arcaneportal,1204arcanepadred,1204arcanepadrot,1204arcanerune1,1204arcanerune3"),
            "seals" => Some("1314townportal,1204qseal1,1204qseal2,1204qseal3,1204qseal4,1204qseal5,1319taintedsunshrine,1204evradamenthandofgod,1204evtaintedsunintro,1204evtaintedsunball"),
            _ => None,
        };
        if let (Some(only), None) = (only, std::env::var_os("D2R_OBJECT_FX_ONLY")) {
            // SAFETY: set before the scene opens, while this is the only thread of the process.
            unsafe { std::env::set_var("D2R_OBJECT_FX_ONLY", only) };
        }
        println!("DOORS part {}: {} doors, {} shrines, object programs {:?}", a.part, doors.len(), shrines.len(), std::env::var("D2R_OBJECT_FX_ONLY").ok());
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let mut frames = 0u64;
        if let Some(m) = &a.start_map {
            d2r_render::world_host::rof::flag(m)?;
        }
        let mut host = WorldScene::open(WorldOpenOptions { root: a.root.clone(), extent: [1920, 1080], backend: "dx12".into(), seed: a.seed, level: a.level.clone(), difficulty: "0".into() })?;
        let plan = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
        let start = host.plan_to_act_hd(plan);
        host.set_focus(start);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: start }));
        for &(key, def, off, held) in &doors {
            let record = checked_record(&a.part, def).map_or(-1, i32::from);
            host.object_command(key, Some((record, def, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, held.unwrap_or(0));
        }
        for &(key, def, off) in &shrines {
            host.object_command(key, Some((-1, def, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, 0);
        }
        for &(key, def, off) in &portals {
            host.object_command(key, Some((-1, def, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, 2);
        }
        for &(key, def, off, held) in &quests {
            host.object_command(key, Some((-1, def, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, held.unwrap_or(0));
        }
        for &(key, _, off) in TP.iter().filter(|_| a.part == "tp") {
            host.object_command(key, Some((-1, TP_DEF, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, 0);
        }
        for &(key, def, off, kind) in &wells {
            host.object_command(key, Some((-1, def, [start[0] + off[0], start[1] + off[1]])));
            set_mode(key, if kind == 2 { 2 } else { 0 });
        }
        println!("DOORS open level {} {:.1} s, start HD [{:.1}, {:.1}], {} doors supplied", a.level, t0.elapsed().as_secs_f32(), start[0], start[1], doors.len());
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut resident_at: Option<Instant> = None;
        loop {
            frames += 1;
            host.frame(&mut present)?;
            let b = boxes(&host);
            let drawn = b.keys().filter(|k| !is_shrine(**k) && !is_quest(**k) && !is_well(**k) && !TP.iter().any(|t| t.0 == **k)).count();
            if host.resident() {
                resident_at.get_or_insert_with(Instant::now);
            }
            // Shrines are not required (the health shrine model is withheld): wait for every one or 5 s after
            // residency, whichever comes first.
            let shrines_drawn = b.keys().filter(|k| is_shrine(**k)).count();
            let shrines_ready = shrines_drawn == shrines.len() || resident_at.is_some_and(|t| t.elapsed() > Duration::from_secs(5));
            // Portals/quests include VFX-only definitions: wait 4 s after residency for models & particles to spawn.
            let shrines_ready = shrines_ready
                && ((portals.is_empty() && quests.is_empty() && wells.is_empty() && a.part != "tp") || resident_at.is_some_and(|t| t.elapsed() > Duration::from_secs(4)));
            if host.resident() && drawn == doors.len() && shrines_ready {
                break;
            }
            if stop_requested() {
                println!("DOORS STOP requested before every door was drawn; exiting 75");
                // exit here; returning dropped the scene first (doors_g: teardown 30.4 s in the hold).
                hard_exit(75)
            }
            if Instant::now() > deadline {
                let b = boxes(&host);
                let missing: Vec<&str> = doors.iter().filter(|d| !b.contains_key(&d.0)).map(|d| d.1).collect();
                return Err(format!("resident {} doors drawn {drawn} of {} after 30 s (missing {missing:?})", host.resident(), doors.len()));
            }
        }
        println!("DOORS all doors drawn {:.1} s after {frames} frames ({} of {} shrines drawn)", t0.elapsed().as_secs_f32(), boxes(&host).keys().filter(|k| is_shrine(**k)).count(), shrines.len());
        // the warm launch runs to here, the same work as the render launch before its timeline (an exit at
        // scene ready left the late-pair prefetch and other background translations unfinished: shrines_g
        // translated 35 more after the warm launch).
        if a.warm {
            let commit = d2r_render::loss::process_commit().map_or("unknown".to_string(), |(c, p)| format!("{c:.2} GiB (peak {p:.2} GiB)"));
            println!("DOORS WARM DONE {:.1} s (part {}); private commit {commit}; exiting 0 without teardown", t0.elapsed().as_secs_f32(), a.part);
            hard_exit(0)
        }
        for _ in 0..10 {
            frames += 1;
            host.frame(&mut present)?;
        }
        let device = host.device().clone();
        // (dump name, mode set just before it, seconds after that mode switch). Event-driven: a dump frame costs
        // about 0.7 s, so wall-clock switches merged modes 2 and 3 into one frame in the second GPU run.
        let steps: Vec<(&str, Option<u8>, f32)> = if a.part == "face" || a.part == "face_b" {
            // Held objects only: three dumps of the settled effects (no mode switch).
            vec![("01-held-a", None, 2.5), ("02-held-b", None, 3.5), ("03-held-c", None, 5.0)]
        } else if a.part == "doors" {
            // Keep the existing unit-blocked shot name. Remove the checked instances only after closing.
            vec![
                ("01-neutral", None, 0.0),
                ("02-operating-0050", Some(1), 0.05),
                ("03-operating-0150", None, 0.15),
                (HIDDEN_STEPS[0].0, Some(HIDDEN_STEPS[0].1), 0.2),
                (HIDDEN_STEPS[1].0, Some(HIDDEN_STEPS[1].1), 0.2),
                (HIDDEN_STEPS[2].0, Some(HIDDEN_STEPS[2].1), 0.2),
                ("05-closing-0050", Some(3), 0.05),
                ("06-closed-0350", None, 0.35),
                ("07-neutral", Some(0), 0.2),
                (EMPTY, None, 0.2),
            ]
        } else if a.part == "tp" {
            // The staggered opening runs before the steps (see TP); then the row at once and 2 s later.
            vec![("01-tp-ages", None, 0.0), ("02-tp-later-2000", None, 2.0)]
        } else if a.part == "den" {
            // The warp hover (Den of Evil entrance): no hover, hovered, released. A step whose
            // name holds "-hover-" reports the hover every frame; a hover change restarts the step clock.
            vec![
                ("01-nohover-a", None, 3.0),
                ("02-hover-0300", None, 0.3),
                ("03-hover-1200", None, 1.2),
                ("04-hover-3000", None, 3.0),
                ("05-nohover-0300", None, 0.3),
                ("06-nohover-1500", None, 1.5),
            ]
        } else if a.part == "wells" {
            // Two Neutral dumps 0.4 s apart (a closed casket must not move), then each drink settles 3 s.
            vec![
                ("01-full-a", None, 2.5),
                ("02-full-b", None, 2.9),
                ("03-drink1-0300", Some(1), 0.3),
                ("04-drink1-3000", None, 3.0),
                ("05-drink2-3000", Some(2), 3.0),
                ("06-refill-0500", Some(0), 0.5),
                ("07-refill-3500", None, 3.5),
            ]
        } else if a.part == "quests" || a.part == "seals" {
            vec![
                ("01-neutral", None, 0.0),
                ("02-op-0150", Some(1), 0.15),
                ("03-op-0350", None, 0.35),
                ("04-op-0550", None, 0.55),
                ("05-op-0800", None, 0.80),
                ("06-op-1100", None, 1.10),
                ("07-op-1450", None, 1.45),
                ("08-op-1850", None, 1.85),
                ("09-opened-0200", Some(2), 0.20),
                ("10-opened-0500", None, 0.50),
                ("11-opened-0900", None, 0.90),
                ("12-opened-1400", None, 1.40),
            ]
        } else {
            vec![
                ("01-neutral", None, 0.0),
                ("02-operating-0150", Some(1), 0.15),
                ("03-operating-0500", None, 0.5),
                ("04-opened", Some(2), 0.2),
                ("05-closing-0050", Some(3), 0.05),
                ("06-closed-0350", None, 0.35),
                ("07-neutral", Some(0), 0.2),
            ]
        };
        let mut shots = vec![];
        let mut hidden: BTreeMap<&str, Vec<HiddenRow>> = BTreeMap::new();
        let mut captures_ok = true;
        let mut at_step: BTreeMap<&str, BTreeMap<u64, [f32; 4]>> = BTreeMap::new();
        let mut pixels: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        let mut switched = Instant::now();
        let mut stopped = false;
        // The doorway highlight keeps the warp cell corner; the room-tile light takes the warp unit, which
        // the server places at the warp tile * 5 + LvlWarp OffsetX/Y subtiles (DRLGROOMTILE_CreateExitWarp), the
        // appear point the player starts on. The connected client reports that unit position for both.
        let (hover_rel, light_rel): (Option<[f32; 2]>, [f32; 2]) = if a.part == "den" {
            let (appear, base) = d2r_render::world_host::rof::entrance().ok_or("den: no --start-map entrance warp")?;
            println!("DOORS den start [{:.1}, {:.1}] warp base [{:.1}, {:.1}] warp unit [{:.1}, {:.1}]", plan[0], plan[1], base[0], base[1], appear[0], appear[1]);
            (Some([base[0] - plan[0], base[1] - plan[1]]), [appear[0] - plan[0], appear[1] - plan[1]])
        } else {
            (None, [0., 0.])
        };
        if a.part == "tp" {
            let first = TP[0].1;
            for &(key, _, _) in &TP {
                host.object_command(key, None);
            }
            let t = Instant::now();
            let mut next = 0;
            loop {
                let el = t.elapsed().as_secs_f32();
                while next < TP.len() && el >= first - TP[next].1 {
                    let (key, _, off) = TP[next];
                    host.object_command(key + 100, Some((-1, TP_DEF, [start[0] + off[0], start[1] + off[1]])));
                    set_mode(key + 100, 1);
                    println!("DOORS tp portal {next} supplied (Operating) at {el:.3} s (target age {:.2} s)", TP[next].1);
                    next += 1;
                }
                if el >= first || stopped {
                    break;
                }
                frames += 1;
                host.frame(&mut present)?;
                stopped = stop_requested();
            }
            switched = Instant::now();
        }
        let mut hovering = false;
        let hover = |on: bool| {
            if let (true, Some(r)) = (on, hover_rel) {
                let now = d2r_render::object_pick::actors::door_anim::now();
                d2r_render::world_host::roof_fade::hover_warp_rel(r, now);
                d2r_render::world_host::warp_light::hover(light_rel, d2r_render::world_host::rof::entrance_name().unwrap_or(""), now);
            }
        };
        for (name, mode, after) in steps {
            if name == EMPTY {
                for &(key, def, ..) in &doors {
                    if checked_record(&a.part, def).is_some() {
                        host.object_command(key, None);
                    }
                }
                switched = Instant::now();
            }
            let hover_now = hover_rel.is_some() && name.contains("-hover-");
            if hover_now != hovering {
                hovering = hover_now;
                switched = Instant::now();
                println!("DOORS hover {hover_now} before {name}");
            }
            if let Some(m) = mode {
                for &(key, .., held) in &doors {
                    if held.is_none() {
                        set_mode(key, m);
                    }
                }
                for &(key, ..) in &shrines {
                    set_mode(key, if m == 1 { 1 } else { 0 });
                }
                for &(key, .., held) in &quests {
                    if held.is_none() {
                        set_mode(key, m);
                    }
                }
                for &(key, .., kind) in &wells {
                    // Wells refill (mode 0); caskets and shrines stay Opened; portals stay Opened.
                    if kind == 0 || (kind == 1 && m != 0) {
                        set_mode(key, m);
                    }
                }
                if a.part == "quests" && m == 1 {
                    d2r_render::world_host::object_fx::trigger_cairn_stones_portal();
                    d2r_render::world_host::object_fx::trigger_horadric_staff();
                    d2r_render::world_host::object_fx::trigger_hellforge_smash();
                } else if a.part == "seals" && m == 1 {
                    d2r_render::world_host::object_fx::trigger_tainted_sun();
                    d2r_render::world_host::object_fx::trigger_radament_death([plan[0], plan[1] + 2.0]);
                }
                switched = Instant::now();
                println!("DOORS mode {m} before {name}");
            }
            while switched.elapsed().as_secs_f32() < after && !stopped {
                frames += 1;
                hover(hovering);
                host.frame(&mut present)?;
                stopped = stop_requested();
            }
            if stopped {
                println!("DOORS STOP requested before {name}; timeline ended");
                break;
            }
            let s = switched.elapsed().as_secs_f32();
            grab.borrow_mut().want = true;
            frames += 1;
            hover(hovering);
            let frame = host.frame(&mut present)?;
            let b = boxes(&host);
            let p = a.out.join(format!("{name}.png"));
            let native = grab.borrow().pending.as_ref().is_some_and(|(_, w, h, ..)| (*w, *h) == (1920, 1080));
            match save(&grab, Some(&device), &p) {
                Ok(rgb) => {
                    pixels.insert(name, rgb);
                }
                Err(e) => println!("DOORS {name}: dump error {e}"),
            }
            let mut info = shot(name, s, &p, &b);
            if a.part == "doors" {
                let rows = host.hidden_door_bounds();
                let captured = native && frame.presented && host.resident() && pixels.get(name).is_some_and(|rgb| rgb.len() == 1920 * 1080 * 3);
                captures_ok &= captured;
                info["captured"] = serde_json::json!(captured);
                info["hidden"] = serde_json::json!(rows);
                hidden.insert(name, rows);
            }
            shots.push(info);
            at_step.insert(name, b);
        }
        let mut failed = 0;
        if a.part == "doors" {
            let records = doors.iter().filter_map(|d| checked_record(&a.part, d.1)).collect::<Vec<_>>();
            let held_visible = doors.iter().filter(|d| d.3.is_some()).all(|d| {
                at_step.get(EMPTY).is_some_and(|boxes| boxes.contains_key(&d.0))
            });
            captures_ok &= records == [15, 16, 23] && hidden.len() == 10 && held_visible;
            if !captures_ok {
                println!("DOORS incomplete controls: records {records:?}, shots {}, held visible {held_visible}", hidden.len());
                failed += 1;
            }
        }
        let mut verdicts = vec![];
        for &(key, def, _, held) in &doors {
            let step = |x: &str| at_step.get(x).and_then(|b| b.get(&key));
            let (n, o, e) = (step("01-neutral"), step("04-opened"), step("07-neutral"));
            // The box follows the matrix form only; the rows form poses vertices inside the static box, so the
            // pixels in the Neutral box decide too (rain and lights add noise: the end must differ less).
            let px = |x: &str| match (n, pixels.get("01-neutral"), pixels.get(x)) {
                (Some(r), Some(a), Some(b)) => box_diff(a, b, r),
                _ => 0.,
            };
            let (d_open, d_end) = (px("04-opened"), px("07-neutral"));
            let pixel_moved = d_open > 2. && d_open > 2. * d_end;
            let moved = differ(n, o, 2.) || pixel_moved;
            let back = !differ(n, e, 2.) && d_end < d_open;
            // A held instance of the shared chest model keeps its own pose while the driven one opens.
            let steady = !differ(n, o, 2.) && !differ(n, e, 2.) && d_open < 3. && d_end < 3.;
            let mut ok = n.is_some() && !stopped && if held.is_some() { steady } else { moved && back };
            let mut checks = vec![];
            if let Some(record) = checked_record(&a.part, def) {
                let controls = captures_ok && n.is_some() && e.is_some() && step(EMPTY).is_none()
                    && ["01-neutral", "07-neutral", EMPTY].iter().all(|&name| {
                        hidden.get(name).is_some_and(|rows| rows.iter().all(|row| row.0 != key))
                    });
                for (name, mode) in HIDDEN_STEPS {
                    let confirmed = hidden.get(name).is_some_and(|rows| confirmed_hidden(rows, key, record, mode, step(name).is_some()));
                    let evidence = leaf_pixels(&pixels, n, name).unwrap_or_default();
                    let pass = controls && confirmed && evidence.passes();
                    ok &= pass;
                    println!("DOORS {key:#x} {name} mode {mode}: controls {controls} hidden {confirmed} empty {}/{} pass {pass}", evidence.empty, evidence.changed);
                    checks.push(serde_json::json!({"step":name, "record":record, "mode":mode, "controls":controls,
                        "confirmed_hidden":confirmed, "empty_pixels":evidence.empty, "changed_pixels":evidence.changed, "ok":pass}));
                }
            }
            failed += usize::from(!ok);
            let role = match held {
                None => "driven".to_string(),
                Some(m) => format!("held mode {m}"),
            };
            println!("DOORS {def} {key:#x} ({role}): neutral {n:?} opened {o:?} end {e:?}; pixel diff opened {d_open:.2} end {d_end:.2}: moved {moved} back {back} steady {steady} {}", if ok { "OK" } else { "FAIL" });
            verdicts.push(serde_json::json!({"key": format!("{key:#x}"), "definition": def, "held": held, "neutral": n, "opened": o, "end": e, "pixel_opened": d_open, "pixel_end": d_end, "moved": moved, "back": back, "steady": steady, "ok": ok}));
            if !checks.is_empty() {
                verdicts.last_mut().unwrap()["disappearance"] = serde_json::json!(checks);
            }
        }
        // Shrine: informational (round 1315 GPU result). Fire = the pixels in its box change between Neutral and
        // Operating (0.5 s) by more than twice the Neutral-to-end difference.
        let shrine_verdicts: Vec<serde_json::Value> = shrines.iter().map(|&(key, def, _)| {
            let n = at_step.get("01-neutral").and_then(|b| b.get(&key));
            let d = |x: &str| match (n, pixels.get("01-neutral"), pixels.get(x)) {
                (Some(r), Some(a), Some(b)) => box_diff(a, b, r),
                _ => 0.,
            };
            let (d_op, d_end) = (d("03-operating-0500"), d("07-neutral"));
            let fire = n.is_some() && d_op > 2. && d_op > 2. * d_end;
            println!("DOORS shrine {def}: drawn {} box {n:?}; pixel diff operating {d_op:.2} end {d_end:.2}: fire {fire} (informational)", n.is_some());
            serde_json::json!({"key": format!("{key:#x}"), "definition": def, "drawn": n.is_some(), "neutral": n, "pixel_operating": d_op, "pixel_end": d_end, "fire": fire})
        }).collect();
        // Informational per-object pixel differences inside the first Neutral box.
        let wells_verdicts: Vec<serde_json::Value> = wells.iter().map(|&(key, def, _, kind)| {
            let n = at_step.get("01-full-a").or_else(|| at_step.get("01-held-a")).and_then(|b| b.get(&key));
            let d = |x: &str, y: &str| match (n, pixels.get(x), pixels.get(y)) {
                (Some(r), Some(a), Some(b)) => box_diff(a, b, r),
                _ => -1.,
            };
            let (still, drink1, drink2, refill) = (d("01-full-a", "02-full-b"), d("01-full-a", "04-drink1-3000"), d("04-drink1-3000", "05-drink2-3000"), d("01-full-a", "07-refill-3500"));
            println!("WELLS {def} kind {kind}: drawn {} box {n:?}; neutral 0.4 s {still:.2}, full->drink1 {drink1:.2}, drink1->drink2 {drink2:.2}, full->refill {refill:.2}", n.is_some());
            serde_json::json!({"key": format!("{key:#x}"), "definition": def, "kind": kind, "drawn": n.is_some(), "box": n, "neutral_still": still, "full_drink1": drink1, "drink1_drink2": drink2, "full_refill": refill})
        }).collect();
        let index = serde_json::json!({"part": a.part, "wells": wells_verdicts, "shrines": shrine_verdicts, "seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "stopped": stopped, "shots": shots, "doors": verdicts});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("DOORS done {:.1} s, {} doors, {failed} failed, {frames} frames", t0.elapsed().as_secs_f32(), doors.len());
        let code = if stopped { 75 } else if failed == 0 { 0 } else { 2 };
        // The measured work ends here. The teardown is skipped: the kernel-side exit tail after it (Connected client
        // equipment, round 4) only extended the GPU hold.
        let commit = d2r_render::loss::process_commit().map_or("unknown".to_string(), |(c, p)| format!("{c:.2} GiB (peak {p:.2} GiB)"));
        println!("DOORS MEASURED DONE {:.1} s; private commit {commit}; exiting {code} without teardown", t0.elapsed().as_secs_f32());
        drop(device);
        hard_exit(code)
    }

    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_DOORS_GPU"]
    fn doors_gpu_harness() {
        if let Err(e) = run() {
            panic!("client-doors: {e}");
        }
    }
}
