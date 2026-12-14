//! Local original-data CPU acceptance. No assets are embedded or redistributed.
use d2r_animation::decode::read_animation;
use d2r_assets::{gr2::Reader, skeleton::read_skeleton};
use d2r_motion::{ActorClocks, OriginalMotion, PAIRS};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 4 {
        return Err(
            "usage: original_source <source.skeleton> <source.animations> <new receipt.json>"
                .into(),
        );
    }
    let output = PathBuf::from(&args[3]);
    if output.exists() {
        return Err("receipt must be new".into());
    }
    let skeleton_bytes = fs::read(&args[1])?;
    let animation_bytes = fs::read(&args[2])?;
    let skeleton = read_skeleton(&mut Reader::new(&skeleton_bytes)?)?;
    let mut reader = Reader::new(&animation_bytes)?;
    let mut clips = BTreeMap::new();
    for name in PAIRS
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .collect::<BTreeSet<_>>()
    {
        clips.insert(name.to_string(), read_animation(&mut reader, name)?);
    }
    let a = OriginalMotion::initialize(skeleton.clone(), clips.clone())?;
    let mut bad = skeleton.clone();
    bad.bones[4].parent = 4;
    assert!(OriginalMotion::initialize(bad, clips.clone()).is_err());
    let mut bad = clips.clone();
    bad.remove("hth_cast");
    assert!(OriginalMotion::initialize(skeleton.clone(), bad).is_err());
    let b = OriginalMotion::initialize(skeleton, clips)?;
    assert!(a.sample(6, ActorClocks::default().phase()).is_err());
    let mut bad_phase = ActorClocks::default().phase();
    bad_phase.upper_weight = f32::NAN;
    assert!(a.sample(0, bad_phase).is_err());
    let mut hash = Sha256::new();
    let mut samples = 0u32;
    let mut lower = 0f32;
    for pair in 0..6 {
        let mut clocks = ActorClocks::default();
        clocks.advance(0.8)?;
        clocks.begin_action(a.action_duration(pair)?)?;
        for frame in 0..121 {
            if frame == 30 {
                let before = clocks.phase();
                clocks.set_run_rate(2.25)?;
                clocks.set_action_rate(0.5)?;
                assert_eq!(before, clocks.phase());
            }
            let p = a.sample(pair, clocks.phase())?;
            let q = b.sample(pair, clocks.phase())?;
            assert_eq!(p.skin, q.skin);
            assert_eq!(p.local, q.local);
            assert_eq!(p.world, q.world);
            lower = lower.max(p.lower_global_max_error);
            for matrix in &p.skin {
                for v in matrix {
                    assert!(v.is_finite());
                    hash.update(v.to_le_bytes());
                }
            }
            samples += 1;
            clocks.advance(1. / 60.)?;
        }
    }
    let report = serde_json::json!({"scope":"original source curves -> approved custom RUN/action blend; CPU only", "pairs":6,"samples":samples,"bones":181,"upper_mask":127,"lower_mask":54,"lower_error":lower,"reinitialization_byte_exact":true,"mid_action_rates_independent":true,"invalid_inputs_rejected":4,"palette_sha256":format!("{:x}",hash.finalize()),"skeleton_sha256":format!("{:x}",Sha256::digest(&skeleton_bytes)),"animation_sha256":format!("{:x}",Sha256::digest(&animation_bytes))});
    fs::write(output, serde_json::to_vec_pretty(&report)?)?;
    println!("{report}");
    Ok(())
}
