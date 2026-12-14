//! Explicit local original-data acceptance tool; assets and derived corpus remain ignored.
use d2r_animation::{
    decode::{animation_names, read_animation},
    pose_original, sample_original,
};
use d2r_assets::{gr2::Reader, skeleton::read_skeleton};
use std::{collections::BTreeSet, fs, path::Path};
struct Corpus {
    bytes: Vec<u8>,
    offset: usize,
}
impl Corpus {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.offset.checked_add(n).ok_or("Corpus length overflow")?;
        let b = self.bytes.get(self.offset..end).ok_or("Truncated corpus")?;
        self.offset = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u32()? as usize;
        if n > 1024 {
            return Err("Corpus string bound".into());
        }
        String::from_utf8(self.take(n)?.to_vec()).map_err(|e| e.to_string())
    }
}
fn times(c: &d2r_animation::Curve, d: f32) -> Vec<f32> {
    let mut ts = vec![0., d * 0.123, d * 0.37, d * 0.5, d * 0.9, d];
    for (i, &t) in c.times.iter().enumerate() {
        for v in [t, t - 1e-6, t + 1e-6] {
            if v >= 0. && v <= d {
                ts.push(v)
            }
        }
        if i > 0 {
            ts.push((t + c.times[i - 1]) * 0.5)
        }
    }
    ts.sort_by(f32::total_cmp);
    ts.dedup();
    ts.retain(|t| *t >= 0. && *t <= d);
    ts
}
fn load(p: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meta = fs::metadata(p)?;
    if meta.len() > 256 * 1024 * 1024 {
        return Err("Acceptance input byte bound".into());
    }
    Ok(fs::read(p)?)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 6 && args.len() != 7 {
        return Err("Usage: animation_parity source.skeleton source.animations native-corpus.bin decoded-run-keys.bin output-dir [retained-bevy-fixture.bin]".into());
    }
    fs::create_dir_all(&args[5])?;
    let mut sr = Reader::new(&load(&args[1])?)?;
    let skeleton = read_skeleton(&mut sr)?;
    let mut ar = Reader::new(&load(&args[2])?)?;
    let names = animation_names(&mut ar)?;
    let mut corpus = Corpus {
        bytes: load(&args[3])?,
        offset: 0,
    };
    assert_eq!(corpus.take(8)?, b"D2ORC187");
    assert_eq!(corpus.u32()? as usize, names.len());
    assert_eq!(names.len(), 229);
    let mut maximum = [0_f32; 3];
    let mut samples = 0_u64;
    let mut components = 0_u64;
    let mut formats = BTreeSet::new();
    for name in names {
        let a = read_animation(&mut ar, &name)?;
        assert_eq!(corpus.string()?, name);
        assert_eq!(corpus.f32()?, a.duration);
        assert_eq!(corpus.u32()? as usize, a.tracks.len());
        for t in &a.tracks {
            assert_eq!(corpus.string()?, t.name);
            for (channel, c) in [&t.orientation, &t.position, &t.scale]
                .into_iter()
                .enumerate()
            {
                formats.insert(c.format);
                let ts = times(c, a.duration);
                assert_eq!(corpus.u32()?, c.format);
                assert_eq!(corpus.u32()? as usize, c.dimension);
                assert_eq!(corpus.u32()? as usize, ts.len());
                for time in ts {
                    assert_eq!(corpus.f32()?.to_bits(), time.to_bits());
                    for actual in sample_original(c, time)? {
                        let expected = corpus.f32()?;
                        assert!(actual.is_finite() && expected.is_finite());
                        maximum[channel] = maximum[channel].max((actual - expected).abs());
                        components += 1;
                    }
                    samples += 1;
                }
            }
        }
    }
    assert_eq!(corpus.offset, corpus.bytes.len());
    assert_eq!(samples, 4098848);
    assert_eq!(components, 17103074);
    assert_eq!(formats.len(), 17);
    assert!(
        maximum[0] <= 3e-6 && maximum[1] <= 1e-6 && maximum[2] <= 1e-6,
        "Original evaluator tolerance {maximum:?}"
    );
    let run = read_animation(&mut ar, "hth_run")?;
    assert_eq!(skeleton.bones.len(), 181);
    assert_eq!(run.tracks.len(), 209);
    let mut keys = Vec::new();
    let append = |out: &mut Vec<u8>, v: &[f32]| {
        for f in v {
            out.extend(f.to_le_bytes())
        }
    };
    for b in &skeleton.bones {
        append(&mut keys, &b.inverse)
    }
    for t in &run.tracks {
        for c in [&t.orientation, &t.position, &t.scale] {
            append(&mut keys, &c.times);
            for control in &c.controls {
                append(&mut keys, control)
            }
        }
    }
    assert_eq!(keys, load(&args[4])?, "Decoded original run keys differ");
    let mut palettes = Vec::new();
    for frame in 0..30 {
        let time = frame as f32 / 60.;
        for m in pose_original(&skeleton, &run, time)?.skin {
            append(&mut palettes, &m)
        }
    }
    fs::write(
        Path::new(&args[5]).join("running-30-palettes.bin"),
        &palettes,
    )?;
    let mut rejected = 0;
    for t in [-0.01, run.duration + 0.01, f32::NAN] {
        if pose_original(&skeleton, &run, t).is_err() {
            rejected += 1
        }
    }
    assert_eq!(rejected, 3);
    let mut pose_components = 0;
    let mut pose_maximum = [0_f32; 3];
    let mut pose_cases = Vec::new();
    if let Some(path) = args.get(6) {
        let mut fixture = Corpus {
            bytes: load(path)?,
            offset: 0,
        };
        assert_eq!(fixture.take(8)?, b"D2BV1910");
        let bones = fixture.u32()? as usize;
        let _parts = fixture.u32()?;
        let count = fixture.u32()?;
        let _static = fixture.u32()?;
        assert_eq!(bones, skeleton.bones.len());
        for b in &skeleton.bones {
            assert_eq!(fixture.string()?, b.name);
            assert_eq!(fixture.u32()? as i32, b.parent);
            for v in b.inverse {
                assert_eq!(fixture.f32()?.to_bits(), v.to_bits())
            }
            for v in d2r_animation::compose(&b.local)? {
                assert_eq!(fixture.f32()?.to_bits(), v.to_bits())
            }
        }
        for _ in 0..count {
            let name = fixture.string()?;
            let time = fixture.f32()?;
            let a = read_animation(&mut ar, &name)?;
            let pose = pose_original(&skeleton, &a, time)?;
            for bone in 0..bones {
                for (channel, p) in [&pose.local, &pose.world, &pose.skin]
                    .into_iter()
                    .enumerate()
                {
                    for v in p[bone] {
                        let expected = fixture.f32()?;
                        assert!(expected.is_finite());
                        pose_maximum[channel] = pose_maximum[channel].max((v - expected).abs());
                        pose_components += 1;
                    }
                }
            }
            pose_cases.push(serde_json::json!({"clip":name,"time":time}));
        }
        // This test intentionally consumes the pose prefix, not the downstream mesh payload.
        assert_eq!(count, 4);
        assert_eq!(
            pose_maximum, [0.; 3],
            "Retained source pose matrices changed"
        );
    }
    let receipt = serde_json::json!({"stage":"rust_original_animation_cpu","platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"clips":229,"formats":formats,"evaluations":samples,"components":components,"maximum_error":maximum,"decoded_run_keys_byte_equal":true,"decoded_run_key_bytes":keys.len(),"running_poses":30,"bones":skeleton.bones.len(),"domain_rejections":rejected,"retained_pose_cases":pose_cases,"retained_pose_components":pose_components,"retained_pose_maximum_error":pose_maximum,"gpu_used":false,"runtime_cpp_exporter":false,"qualification":"Actual source decode and original evaluator corpus parity; 30 palette output requires separate retained-source hash review. No GPU/M4/full gameplay claim."});
    fs::write(
        Path::new(&args[5]).join("receipt.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    println!("{}", serde_json::to_string(&receipt)?);
    Ok(())
}
