use super::WorldScene;
use crate::world_frame::{LocalHero, WorldFrameHost, WorldOpenOptions};
use d2r_map::{environment::TimeOfDay, vis_event::VisEvent::Desecrated};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[test]
#[ignore = "installed GameFiles and DX12 under gpu_run, writes D2R_TERROR_DUMP_DIR"]
fn installed_desecrated_night() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap().unwrap();
}

fn run() -> Result<(), String> {
    d2r_assets::gamefiles::require();
    let dir = PathBuf::from(std::env::var_os("D2R_TERROR_DUMP_DIR").filter(|p| !p.is_empty()).expect("output directory"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let options = WorldOpenOptions {
        root: std::env::var_os("D2R_CLIENT_WORLD_ROOT").map_or_else(|| PathBuf::from("."), PathBuf::from),
        extent: [1920, 1080],
        backend: "dx12".into(),
        seed: 1_014_991_838,
        level: "3".into(),
        difficulty: "0".into(),
    };
    assert_eq!(options.plan_level(), "3", "set D2R_BORDER_GROUP=0 for Cold Plains alone");
    let mut host = WorldScene::open(options)?;
    let result = (|| -> Result<(), String> {
        let start = crate::world_host::generated::plan_start().ok_or("no Cold Plains start")?;
        let at = host.plan_to_act_hd(start);
        host.set_focus(at);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: at }));
        host.set_fixed_dt(Some(1.0 / 25.0));
        let frame = |host: &mut WorldScene, active| -> Result<bool, String> {
            host.set_terrorized(active);
            let presented = host.frame(&mut |_, _, _, _| {})?.presented;
            Ok(presented)
        };
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            frame(&mut host, false)?;
            if Instant::now() > deadline {
                return Err("Cold Plains residency timed out".into());
            }
        }
        let mut profiles = Vec::new();
        let mut images = Vec::new();
        for (name, active) in [("before", false), ("during", true), ("after", false)] {
            let mut settled = 0;
            for _ in 0..500 {
                let presented = frame(&mut host, active)?;
                let expected = active.then_some((Desecrated, 1.0, true));
                if host.scene.env.vis_event.status() == expected && presented && host.resident() {
                    settled += 1;
                    if settled == 90 { break; }
                } else {
                    settled = 0;
                }
            }
            if settled != 90 {
                return Err(format!("{name}: event did not settle: {}", host.scene.env.vis_event.receipt()));
            }
            let env = &host.scene.env;
            assert_eq!(env.clock.cycle().0, TimeOfDay::Night as usize, "set D2R_CLOCK_START=night,0.5");
            let (profile, weight) = env.dominant_profile().ok_or("missing lighting profile")?;
            eprintln!("{name}: act HD {at:?}, clock {:?}, profile {profile} ({weight}), event {:?}", env.clock.cycle(), env.vis_event.status());
            if active {
                let map = env.vis_event.map.as_ref().ok_or("missing installed event map")?;
                assert_eq!(weight, 1.0);
                assert!(env.data.biomes.values().any(|b| map.profile_for(Desecrated, &b.name) == Some(profile.as_str())));
                eprintln!("installed event map {}", map.sha256);
            }
            profiles.push(profile);
            let rgba = host.scene.read_display().map_err(|e| e.to_string())?;
            assert_eq!(rgba.len(), 1920 * 1080 * 4);
            let file = std::fs::File::create(dir.join(format!("{name}.png"))).map_err(|e| e.to_string())?;
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 1920, 1080);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().and_then(|mut w| w.write_image_data(&rgba)).map_err(|e| e.to_string())?;
            images.push(rgba);
        }
        assert_eq!(profiles[0], profiles[2]);
        assert_ne!(profiles[0], profiles[1]);
        let delta = |a: usize, b: usize| -> u64 {
            images[a].chunks_exact(4).zip(images[b].chunks_exact(4))
                .map(|(x, y)| (0..3).map(|i| u64::from(x[i].abs_diff(y[i]))).sum::<u64>()).sum()
        };
        let (enter, exit, drift) = (delta(0, 1), delta(1, 2), delta(0, 2));
        eprintln!("RGB absolute differences: enter {enter}, exit {exit}, baseline drift {drift}");
        assert!(enter.min(exit) > drift, "lighting change must exceed scene motion");
        Ok(())
    })();
    let close = host.close();
    result.and(close)
}
