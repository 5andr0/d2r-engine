//! CPU oracle consumer. Corpus is generated locally by unchanged native code.
use d2r_motion::{
    Joint, Library, Matrix, SampledClip, SourceInputs, attachment_from_skin, cache::CacheLocation,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
struct R<'a> {
    b: &'a [u8],
    p: usize,
}
impl R<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let a = self.p;
        self.p += n;
        &self.b[a..self.p]
    }
    fn u(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn f(&mut self) -> f32 {
        f32::from_le_bytes(self.take(4).try_into().unwrap())
    }
    fn d(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    fn m(&mut self) -> Matrix {
        let mut x = [0.; 16];
        for a in &mut x {
            *a = self.f();
        }
        x
    }
    fn s(&mut self) -> String {
        let n = self.u() as usize;
        String::from_utf8(self.take(n).to_vec()).unwrap()
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: parity <local C++ corpus> <new output directory>".into());
    }
    let corpus = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    if out.exists() {
        return Err("evidence directory must be new".into());
    }
    fs::create_dir_all(&out)?;
    let bytes = fs::read(&corpus)?;
    let mut r = R { b: &bytes, p: 0 };
    assert_eq!(r.take(8), b"MOT192O1");
    let n = r.u();
    assert_eq!(n, 181);
    let mut joints = vec![];
    for _ in 0..n {
        joints.push(Joint {
            parent: r.u() as i32,
            inverse_bind: r.m(),
        });
    }
    let mut clips = BTreeMap::new();
    for _ in 0..r.u() {
        let name = r.s();
        let frames = r.u();
        let fps = r.f();
        let duration = r.f();
        let skin = (0..frames * 181).map(|_| r.m()).collect();
        clips.insert(
            name,
            SampledClip {
                frames,
                fps,
                duration,
                skin,
            },
        );
    }
    let inputs = SourceInputs { joints, clips };
    let source_dir = corpus.parent().unwrap().to_path_buf();
    let cache = CacheLocation::checked(
        out.join("profile.cache"),
        std::slice::from_ref(&corpus),
        &[],
    )?;
    let library = Library::initialize(&inputs, Some(&cache))?;
    assert!(!library.cache_reused);
    let cached = Library::initialize(&inputs, Some(&cache))?;
    assert!(cached.cache_reused);
    let second =
        CacheLocation::checked(out.join("second.cache"), std::slice::from_ref(&corpus), &[])?;
    let independent = Library::initialize(&inputs, Some(&second))?;
    assert_eq!(fs::read(cache.path())?, fs::read(second.path())?);
    let bone = r.u() as usize;
    let local = r.m();
    let actor = r.m();
    let count = r.u();
    let mut skin_error = 0f32;
    let mut attachment_error = 0f32;
    let mut cached_error = 0f32;
    let mut lower_error = 0f32;
    for _ in 0..count {
        let pair = r.u() as usize;
        let t = r.d();
        let start = r.d();
        let run = r.d();
        let action = r.d();
        let pose = library.sample_fixed(pair, t, start, run, action)?;
        let other = cached.sample_fixed(pair, t, start, run, action)?;
        lower_error = lower_error.max(pose.lower_global_max_error);
        for b in 0..181 {
            let expected = r.m();
            for k in 0..16 {
                skin_error = skin_error.max((pose.skin[b][k] - expected[k]).abs());
                cached_error = cached_error.max((pose.skin[b][k] - other.skin[b][k]).abs());
            }
        }
        let expected = r.m();
        let attached = library.rig().attach_rigid(bone, &local, &pose, &actor)?;
        let from_skin = attachment_from_skin(
            &local,
            &inputs.joints[bone].inverse_bind,
            &pose.skin[bone],
            &actor,
        )?;
        for k in 0..16 {
            attachment_error = attachment_error
                .max((attached[k] - expected[k]).abs())
                .max((from_skin[k] - expected[k]).abs());
        }
    }
    assert_eq!(r.p, bytes.len());
    assert_eq!(cached_error, 0.);
    assert_eq!(lower_error, 0.);
    // A changed source identity invalidates only the derived cache; no input is written.
    let mut changed = inputs.clone();
    changed.clips.get_mut("hth_cast").unwrap().duration -= 0.00001;
    let invalidated = Library::initialize(&changed, Some(&cache))?;
    assert!(!invalidated.cache_reused);
    assert_ne!(library.source_hash, invalidated.source_hash);
    let restored = Library::initialize(&inputs, Some(&cache))?;
    assert!(!restored.cache_reused);
    assert_eq!(fs::read(cache.path())?, fs::read(second.path())?);
    fs::write(cache.path(), b"corrupt previously owned cache")?;
    let repaired = Library::initialize(&inputs, Some(&cache))?;
    assert!(!repaired.cache_reused);
    assert_eq!(fs::read(cache.path())?, fs::read(second.path())?);
    let mut bad = inputs.clone();
    bad.joints[1].parent = 1;
    assert!(Library::initialize(&bad, None).is_err());
    let mut bad = inputs.clone();
    bad.clips.remove("hth_cast");
    assert!(Library::initialize(&bad, None).is_err());
    let mut bad = inputs.clone();
    bad.clips.get_mut("hth_cast").unwrap().skin[0][0] = f32::NAN;
    assert!(Library::initialize(&bad, None).is_err());
    let report = serde_json::json!({"samples":count,"pairs":6,"bone":bone,"skin_max_abs_error":skin_error,"attachment_max_abs_error":attachment_error,"cache_pose_error":cached_error,"lower_error":lower_error,"two_cache_files_identical":true,"source_invalidation":true,"owned_corruption_repaired":true,"invalid_inputs_rejected":3,"corpus_sha256":format!("{:x}",sha2::Sha256::digest(&bytes)),"profile_source_sha256":library.source_hash,"source_corpus_directory":source_dir,"scope":"accepted uniform-sample prototype, not original spline timing"});
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!("{report}");
    if skin_error > 0.001 || attachment_error > 0.002 {
        return Err("C++ oracle tolerance exceeded".into());
    }
    let _ = independent;
    Ok(())
}
use sha2::Digest;
