//! 1135 CPU tests of the NR runtime search use generated fixtures by default.
//! Opt-in Windows integrations inspect explicitly supplied signed files.
use super::*;
use std::fs;

/// Fixture inspector: a file whose bytes are `NVIDIA <a.b.c.d>` is "signed by NVIDIA" with that
/// version, `OTHER <v>` is signed by someone else, anything else is unsigned.
struct Fake;
impl Inspector for Fake {
    fn inspect(&self, dll: &Path) -> Result<(FileVersion, String), String> {
        let s = fs::read_to_string(dll).map_err(|e| e.to_string())?;
        match s.split_once(' ') {
            Some(("NVIDIA", v)) => Ok((v.trim().parse()?, SIGNER.into())),
            Some(("OTHER", _)) => Err("signed by \"Someone Else\", not \"NVIDIA Corporation\"".into()),
            _ => Err("no valid Authenticode signature (fixture)".into()),
        }
    }
}

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("d2r-nr-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

/// Steam root with a second library (libraryfolders.vdf), three games:
/// - lib2/Hogwarts Legacy: known Streamline path, 310.9.16.0
/// - root/Newer Game: 6 folders deep (found by the walk), 310.10.2.0
/// - root/Unsigned Game: unsigned copy (rejected)
fn library(t: &Tmp) -> PathBuf {
    let steam = t.0.join("Steam");
    let lib2 = t.0.join("Library2");
    let vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\" {{ \"1\" \"2\" }}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
        steam.display().to_string().replace('\\', "\\\\"),
        lib2.display().to_string().replace('\\', "\\\\")
    );
    put(&steam.join(r"steamapps\libraryfolders.vdf"), &vdf);
    put(&lib2.join(r"steamapps\common\Hogwarts Legacy\Engine\Plugins\Runtime\Nvidia\StreamlineCore\Binaries\ThirdParty\Win64").join(DLL), "NVIDIA 310.9.16.0");
    put(&steam.join(r"steamapps\common\Newer Game\a\b\c\d\e\f").join(DLL), "NVIDIA 310.10.2.0");
    put(&steam.join(r"steamapps\common\Unsigned Game\bin").join(DLL), "MZ not signed");
    fs::create_dir_all(steam.join(r"steamapps\common\Empty Game\Content")).unwrap();
    steam
}

#[test]
fn vdf_current_and_old_formats() {
    let cur = "\"libraryfolders\" { \"0\" { \"path\" \"C:\\\\Program Files (x86)\\\\Steam\" \"label\" \"\" } \"1\" { \"path\" \"D:\\\\SteamLibrary\" } }";
    assert_eq!(vdf_library_paths(cur), vec![r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]);
    let old = "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\t\"1600000000\"\n\t\"ContentStatsID\"\t\t\"-123\"\n\t\"1\"\t\t\"E:\\\\Games\\\\Steam\"\n}\n// comment \"path\" \"X\"\n";
    assert_eq!(vdf_library_paths(old), vec![r"E:\Games\Steam"]);
}

#[test]
fn installed_highest_signed_version_wins_unsigned_rejected() {
    let t = Tmp::new("order");
    let steam = library(&t);
    let rep = search(&Sources { steam_roots: vec![steam], full_walk: true, ..Sources::default() }, &Fake);
    let sel = rep.selected.as_ref().expect("selected");
    assert_eq!(sel.version.to_string(), "310.10.2.0");
    assert!(sel.path.ends_with(format!(r"Newer Game\a\b\c\d\e\f\{DLL}")), "{}", sel.path.display());
    assert!(sel.source.contains("(Newer Game)"), "{}", sel.source);
    assert_eq!(rep.installed_roots, 4);
    assert_eq!(rep.rejected.len(), 1);
    assert!(rep.rejected[0].0.to_string_lossy().contains("Unsigned Game") && rep.rejected[0].2.contains("no valid Authenticode"), "{:?}", rep.rejected);
    let line = rep.line();
    assert!(line.starts_with("921 DLSS NR runtime: ") && line.contains("version 310.10.2.0 (found in Steam library "), "{line}");
}

#[test]
fn foreign_signer_rejected_and_older_version_kept() {
    let t = Tmp::new("signer");
    let steam = library(&t);
    put(&steam.join(r"steamapps\common\Newer Game\a\b\c\d\e\f").join(DLL), "OTHER 400.0.0.0");
    let rep = search(&Sources { steam_roots: vec![steam], full_walk: true, ..Sources::default() }, &Fake);
    assert_eq!(rep.selected.unwrap().version.to_string(), "310.9.16.0");
    assert!(rep.rejected.iter().any(|r| r.2.contains("not \"NVIDIA Corporation\"")), "{:?}", rep.rejected);
}

#[test]
fn version_order_is_numeric() {
    let a: FileVersion = "310.9.16.0".parse().unwrap();
    let b: FileVersion = "310.10.0.0".parse().unwrap();
    let c: FileVersion = "99.99.99.99".parse().unwrap();
    assert!(b > a && a > c);
    assert_eq!("310,9,16,0".parse::<FileVersion>().unwrap(), a);
}

#[test]
fn fixed_locations_precede_installed_and_explicit_has_no_fallback() {
    let t = Tmp::new("fixed");
    let steam = library(&t);
    let exe = t.0.join("exe");
    put(&exe.join(DLL), "NVIDIA 310.9.16.0");
    let rep = search(&Sources { exe_dir: Some(exe.clone()), steam_roots: vec![steam.clone()], ..Sources::default() }, &Fake);
    assert_eq!(rep.selected.as_ref().unwrap().source, "exe folder");
    assert_eq!(rep.installed_roots, 0, "installed roots are not searched once a fixed location is valid");

    // An unsigned exe-folder copy is skipped; the SDK cache is next.
    put(&exe.join(DLL), "unsigned");
    let sdk = t.0.join("sdk");
    put(&sdk.join(DLL), "NVIDIA 310.9.16.0");
    let rep = search(&Sources { exe_dir: Some(exe.clone()), sdk_cache: Some(sdk), steam_roots: vec![steam.clone()], ..Sources::default() }, &Fake);
    assert_eq!(rep.selected.as_ref().unwrap().source, "907 SDK cache");
    assert_eq!(rep.rejected.len(), 1);

    // Explicit folder without a valid DLL: unavailable, nothing else tried.
    let rep = search(&Sources { explicit: Some((exe.clone(), "--nr-runtime".into())), steam_roots: vec![steam.clone()], ..Sources::default() }, &Fake);
    assert!(rep.selected.is_none());
    assert!(rep.explicit_error.as_deref().unwrap().starts_with("--nr-runtime "), "{:?}", rep.explicit_error);
    assert!(rep.line().contains("none (--nr-runtime"), "{}", rep.line());
    // Explicit DLL path (not only a folder) is accepted.
    let dll = steam.join(r"steamapps\common\Newer Game\a\b\c\d\e\f").join(DLL);
    let rep = search(&Sources { explicit: Some((dll.clone(), "D2R_DLSS_NR_RUNTIME".into())), ..Sources::default() }, &Fake);
    assert_eq!(rep.selected.unwrap().path, dll);
}

#[test]
fn depth_bound_and_no_drive_or_system_roots() {
    let t = Tmp::new("depth");
    let steam = t.0.join("Steam");
    put(&steam.join(r"steamapps\common\Deep Game\1\2\3\4\5\6\7\8\9\10\11").join(DLL), "NVIDIA 310.9.16.0");
    let rep = search(&Sources { steam_roots: vec![steam.clone()], ..Sources::default() }, &Fake);
    assert!(rep.selected.is_none(), "a copy 11 folders below the game root is beyond the bound");
    put(&steam.join(r"steamapps\common\Deep Game\1\2\3\4\5\6\7\8\9\10").join(DLL), "NVIDIA 310.9.16.0");
    assert!(search(&Sources { steam_roots: vec![steam], ..Sources::default() }, &Fake).selected.is_some());
    for broad in [r"C:\", r"C:\Program Files", r"c:\program files (x86)", r"C:\Users", r"C:\Users\Default", r"D:\"] {
        assert!(too_broad(Path::new(broad)), "{broad}");
    }
    for ok in [r"D:\Diablo II Resurrected", r"C:\Program Files (x86)\Steam\steamapps\common\Hogwarts Legacy", r"C:\Games\X"] {
        assert!(!too_broad(Path::new(ok)), "{ok}");
    }
}

#[test]
fn epic_uninstall_and_ngx_sources() {
    let t = Tmp::new("epic");
    let epic_game = t.0.join(r"Epic Games\Some Game");
    put(&epic_game.join(r"Binaries\Win64").join(DLL), "NVIDIA 310.9.17.0");
    let manifests = t.0.join("Manifests");
    put(&manifests.join("ABC.item"), &serde_json::to_string(&json!({"DisplayName": "Some Game", "InstallLocation": epic_game})).unwrap());
    let bnet = t.0.join(r"BNet\Some BNet Game");
    put(&bnet.join(r"x64").join(DLL), "NVIDIA 310.9.18.0");
    let ngx = t.0.join(r"NGX\models");
    put(&ngx.join(r"dlssnr\versions\1\files").join(DLL), "NVIDIA 310.9.19.0");
    put(&ngx.join(r"dlss\versions\1\files\160_ABC.bin"), "NVIDIA 999.0.0.0");
    let src = Sources { epic_manifests: Some(manifests), installed: vec![("Some BNet Game".into(), bnet)], ngx_models: Some(ngx.clone()), ..Sources::default() };
    let rep = search(&src, &Fake);
    assert_eq!(rep.installed_roots, 3);
    let sel = rep.selected.unwrap();
    assert_eq!((sel.version.to_string(), sel.source.as_str()), ("310.9.19.0".into(), "NVIDIA NGX models"), "a .bin OTA file is never a candidate");
    // Without the NGX copy the higher of Epic/uninstall wins.
    fs::remove_dir_all(ngx.join("dlssnr")).unwrap();
    let sel = search(&src, &Fake).selected.unwrap();
    assert_eq!(sel.version.to_string(), "310.9.18.0");
    assert!(sel.source.starts_with("installed app Some BNet Game"), "{}", sel.source);
}

#[test]
fn cache_hit_revalidation_and_root_change() {
    let t = Tmp::new("cache");
    let steam = library(&t);
    let cache = t.0.join(r"LocalAppData\D2RVS\cache\ngx-runtime.json");
    let src = Sources { steam_roots: vec![steam.clone()], cache_file: Some(cache.clone()), full_walk: true, ..Sources::default() };
    let first = search(&src, &Fake);
    assert!(first.cache.ends_with("written"), "{}", first.cache);
    assert!(first.dirs_visited > 0);
    let second = search(&src, &Fake);
    assert_eq!(second.cache, "hit", "an unchanged cache is not rewritten");
    assert_eq!(second.dirs_visited, 0, "a cache hit does not walk");
    let sel = second.selected.unwrap();
    assert_eq!(sel.version.to_string(), "310.10.2.0");
    assert!(sel.source.ends_with(", cached"));
    // The selected file changes size: re-scan.
    put(&sel.path, "NVIDIA 310.10.3.0\n\n\n");
    let third = search(&src, &Fake);
    assert!(third.cache.starts_with("miss (") && third.cache.contains("changed"), "{}", third.cache);
    assert_eq!(third.selected.unwrap().version.to_string(), "310.10.3.0");
    // A new game folder changes the root set: re-scan finds it.
    put(&steam.join(r"steamapps\common\Brand New\bin").join(DLL), "NVIDIA 311.0.0.0");
    let fourth = search(&src, &Fake);
    assert!(fourth.cache.contains("installed roots changed"), "{}", fourth.cache);
    assert_eq!(fourth.selected.unwrap().version.to_string(), "311.0.0.0");
    // Rescan request bypasses a valid cache.
    let fifth = search(&Sources { rescan: true, ..src.clone() }, &Fake);
    assert!(fifth.cache.starts_with("miss (rescan requested)"), "{}", fifth.cache);
    // A negative result is cached too.
    let t2 = Tmp::new("cache-none");
    let empty = t2.0.join("Steam");
    fs::create_dir_all(empty.join(r"steamapps\common\Nothing Here")).unwrap();
    let src2 = Sources { steam_roots: vec![empty], cache_file: Some(t2.0.join("c.json")), ..Sources::default() };
    assert!(search(&src2, &Fake).selected.is_none());
    let again = search(&src2, &Fake);
    assert!(again.selected.is_none() && again.cache == "hit");
}

#[cfg(windows)]
#[test]
fn system_inspector_rejects_unsigned_file() {
    let t = Tmp::new("unsigned");
    let dll = t.0.join(DLL);
    fs::write(&dll, b"MZ this is not a signed NVIDIA DLL").unwrap();
    let err = SystemInspector.inspect(&dll).unwrap_err();
    assert!(err.starts_with("no valid Authenticode signature"), "{err}");
    // Through search: an installed unsigned copy is reported and never selected.
    let steam = t.0.join("Steam");
    put(&steam.join(r"steamapps\common\Fake Game\bin").join(DLL), "MZ unsigned");
    let rep = search(&Sources { steam_roots: vec![steam], ..Sources::default() }, &SystemInspector);
    assert!(rep.selected.is_none() && rep.rejected.len() == 1, "{:?}", rep.rejected);
}

#[cfg(windows)]
fn required_signature_fixture(var: &str) -> PathBuf {
    let path = std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {var} to the absolute path of the signed fixture"));
    assert!(path.is_absolute() && path.is_file(), "{var} must name an existing file by absolute path");
    path
}

/// The signed 907 runtime is accepted and its version resource is read.
#[cfg(windows)]
#[test]
#[ignore = "requires D2R_NR_TEST_SIGNED_RUNTIME pointing to NVIDIA-signed nvngx_dlssnr.dll 310.9.16.0"]
fn system_inspector_accepts_signed_nvidia_runtime() {
    let p = required_signature_fixture("D2R_NR_TEST_SIGNED_RUNTIME");
    assert!(p.file_name().is_some_and(|name| name.eq_ignore_ascii_case(DLL)), "expected {DLL}");
    let t0 = Instant::now();
    let (v, signer) = SystemInspector.inspect(&p).expect("signed NVIDIA runtime");
    eprintln!("{} version {v} signer {signer:?} verified in {:.0} ms", p.display(), t0.elapsed().as_secs_f64() * 1e3);
    assert_eq!(signer, SIGNER);
    assert_eq!(v.to_string(), "310.9.16.0");
}

/// A validly signed file by another publisher is refused by the signer check.
#[cfg(windows)]
#[test]
#[ignore = "requires D2R_NR_TEST_OTHER_PUBLISHER pointing to a valid Authenticode file signed by a non-NVIDIA publisher"]
fn system_inspector_rejects_other_publishers() {
    let p = required_signature_fixture("D2R_NR_TEST_OTHER_PUBLISHER");
    let signer = sys::authenticode_signer(&p).expect("fixture must have a valid Authenticode signature");
    assert_ne!(signer, SIGNER, "fixture must be signed by a different publisher");
    let err = SystemInspector.inspect(&p).unwrap_err();
    assert!(err.contains("not \"NVIDIA Corporation\""), "{}: {err}", p.display());
}

/// Signature verdicts are reused for an unchanged file (path, size, mtime) and redone after a change.
#[test]
fn verified_signatures_are_cached_by_path_size_mtime() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counting(AtomicUsize);
    impl Inspector for Counting {
        fn inspect(&self, dll: &Path) -> Result<(FileVersion, String), String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Fake.inspect(dll)
        }
    }
    let t = Tmp::new("verified");
    let sdk = t.0.join("sdk");
    put(&sdk.join(DLL), "NVIDIA 310.9.16.0");
    let src = Sources { sdk_cache: Some(sdk.clone()), cache_file: Some(t.0.join("c.json")), ..Sources::default() };
    let insp = Counting(AtomicUsize::new(0));
    assert_eq!(search(&src, &insp).selected.unwrap().source, "907 SDK cache");
    assert_eq!(search(&src, &insp).selected.unwrap().version.to_string(), "310.9.16.0");
    assert_eq!(insp.0.load(Ordering::SeqCst), 1, "second run reuses the verdict");
    put(&sdk.join(DLL), "NVIDIA 310.9.16.0\n\n");
    search(&src, &insp);
    assert_eq!(insp.0.load(Ordering::SeqCst), 2, "a changed file is verified again");
    // The same path turning unsigned (different size) is rejected.
    put(&sdk.join(DLL), "unsigned!!!!!!!!!!!!!!!!!!!!");
    assert!(search(&src, &insp).selected.is_none());
}

// ---- nrfallback (B11) ----

/// Known locations first: a valid DLL at a known game path ends the search without a folder walk;
/// a full walk still finds every candidate, highest version first.
#[test]
fn known_locations_first_then_full_walk_lists_every_candidate() {
    let t = Tmp::new("known");
    let steam = library(&t);
    let rep = search(&Sources { steam_roots: vec![steam.clone()], ..Sources::default() }, &Fake);
    assert_eq!(rep.walk, "known locations");
    assert_eq!(rep.dirs_visited, 0, "no folder walk when a known location holds a valid DLL");
    assert_eq!(rep.selected.as_ref().unwrap().version.to_string(), "310.9.16.0");
    assert_eq!(rep.candidates.len(), 1);
    let full = search(&Sources { steam_roots: vec![steam], full_walk: true, ..Sources::default() }, &Fake);
    assert_eq!(full.walk, "full walk");
    let v: Vec<String> = full.candidates.iter().map(|c| c.version.to_string()).collect();
    assert_eq!(v, ["310.10.2.0", "310.9.16.0"], "every valid candidate, highest first");
    assert!(full.slow_roots.len() <= 8 && !full.slow_roots.is_empty());
    assert!(full.cost_line().contains("walk full walk, 2 candidate(s)"), "{}", full.cost_line());
}

/// The display driver's own store is a phase-A source (checked directly, never walked).
#[test]
fn driver_store_is_a_known_location() {
    let t = Tmp::new("store");
    let store = t.0.join(r"DriverStore\FileRepository\nv_dispig.inf_amd64_0123");
    put(&store.join(DLL), "NVIDIA 310.9.20.0");
    let rep = search(&Sources { driver_store: vec![store.clone(), t.0.join("nv_dispi.inf_empty")], ..Sources::default() }, &Fake);
    assert_eq!(rep.driver_store_checked, 2);
    let sel = rep.selected.unwrap();
    assert!(sel.source.starts_with("NVIDIA driver store "), "{}", sel.source);
    assert_eq!((sel.version.to_string(), rep.walk.as_str()), ("310.9.20.0".into(), "known locations"));
}

/// A cached full walk answers later searches with all its candidates; a cached known-locations
/// result does not answer a full-walk request.
#[test]
fn cache_keeps_candidates_and_walk_kind() {
    let t = Tmp::new("cache-cands");
    let steam = library(&t);
    let cache = t.0.join("c.json");
    let quick = Sources { steam_roots: vec![steam.clone()], cache_file: Some(cache.clone()), ..Sources::default() };
    assert_eq!(search(&quick, &Fake).walk, "known locations");
    let full = Sources { full_walk: true, ..quick.clone() };
    let rep = search(&full, &Fake);
    assert!(rep.cache.starts_with("miss (full walk requested)"), "{}", rep.cache);
    assert_eq!(rep.candidates.len(), 2);
    let hit = search(&quick, &Fake);
    assert_eq!((hit.cache.as_str(), hit.walk.as_str()), ("hit", "cached (full walk)"));
    let v: Vec<String> = hit.candidates.iter().map(|c| c.version.to_string()).collect();
    assert_eq!(v, ["310.10.2.0", "310.9.16.0"]);
    assert!(hit.candidates.iter().all(|c| c.source.ends_with(", cached")));
}

fn cand(name: &str, version: &str, size: u64) -> Candidate {
    Candidate { path: PathBuf::from(format!(r"C:\Games\{name}\{DLL}")), source: name.into(), version: version.parse().unwrap(), signer: SIGNER.into(), size, mtime: 1 }
}

/// B11 candidate order: highest first; the one that worked with this driver first; one refused as
/// out of date with this driver skipped (same file only); after an out-of-date refusal the next
/// lower version comes first, then higher ones.
#[test]
fn fallback_candidate_order() {
    let (a, b, c, d) = (cand("A", "311.0.0.0", 10), cand("B", "310.10.2.0", 10), cand("C", "310.9.16.0", 10), cand("D", "300.0.0.0", 10));
    let all = vec![a.clone(), b.clone(), c.clone(), d.clone()];
    let names = |v: &[Candidate]| v.iter().map(|c| c.source.clone()).collect::<Vec<_>>().join("");
    let (order, skipped) = try_order(&all, &[], "32.0.16.1088", GPU);
    assert_eq!((names(&order).as_str(), skipped.len()), ("ABCD", 0));

    let r = |x: &Candidate, driver: &str, code: u32| CreateResult { path: x.path.clone(), size: x.size, mtime: x.mtime, driver: driver.into(), code, arch: None };
    let results = vec![r(&a, "32.0.16.1088", NGX_OUT_OF_DATE), r(&c, "32.0.16.1088", NGX_SUCCESS)];
    let (order, skipped) = try_order(&all, &results, "32.0.16.1088", GPU);
    assert_eq!(names(&order), "CBD", "worked first, refused skipped");
    assert_eq!(skipped, vec![(a.clone(), NGX_OUT_OF_DATE, None)]);
    // Another driver: nothing remembered for it.
    assert_eq!(names(&try_order(&all, &results, "32.0.16.2114", GPU).0), "ABCD");
    // The refused file changed (an update of that game): tried again.
    let a2 = Candidate { size: 11, ..a.clone() };
    let (order, skipped) = try_order(&[a2, b.clone(), c.clone(), d.clone()], &results, "32.0.16.1088", GPU);
    assert_eq!((names(&order).as_str(), skipped.len()), ("CABD", 0));

    // Out of date at C (310.9.16): the next lower (D) first, then the higher ones.
    assert_eq!(names(&after_out_of_date(vec![a.clone(), b.clone(), d.clone()], c.version)), "DAB");
    // Out of date at the top (A): plain descending order.
    assert_eq!(names(&after_out_of_date(vec![d.clone(), b.clone(), c.clone()], a.version)), "BCD");
    assert!(after_out_of_date(vec![], a.version).is_empty());
}

/// The verdict cache file: recorded per (file, driver), replaced on a new verdict, other keys kept.
#[test]
fn create_results_round_trip() {
    let t = Tmp::new("verdicts");
    let file = t.0.join(r"cache\ngx-runtime.json");
    assert!(create_results(&file).is_empty());
    put(&file, r#"{"schema": 1, "fingerprint": "keep me"}"#);
    let c = cand("C", "310.9.16.0", 10);
    record_create(&file, &c, "32.0.16.1088", NGX_OUT_OF_DATE).unwrap();
    record_create(&file, &c, "32.0.16.2114", NGX_SUCCESS).unwrap();
    record_create(&file, &c, "32.0.16.1088", NGX_OUT_OF_DATE).unwrap();
    let rows = create_results(&file);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows.iter().find(|r| r.driver == "32.0.16.2114").unwrap().code, NGX_SUCCESS);
    let body: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(body["fingerprint"], "keep me");
    record_create(&file, &c, "32.0.16.1088", NGX_SUCCESS).unwrap();
    assert_eq!(create_results(&file).iter().find(|r| r.driver == "32.0.16.1088").unwrap().code, NGX_SUCCESS, "a new verdict replaces the old one");
}

const GPU: &str = "10de:2204 NVIDIA GeForce RTX 3090";

/// B12: NGX's GPU-architecture refusal is remembered per (file, adapter, driver) and skips the file
/// on later starts; another driver, another adapter or a changed file is tried again.
#[test]
fn arch_verdict_remembered() {
    assert_eq!(adapter_key(0x10de, 0x2204, " NVIDIA GeForce RTX 3090 "), GPU);
    let t = Tmp::new("archverdict");
    let file = t.0.join(r"cache\ngx-runtime.json");
    let (a, b) = (cand("A", "310.9.16.0", 10), cand("B", "310.8.0.0", 10));
    let v = ArchVerdict { adapter: GPU.into(), need: 0x1B0, have: 0x170 };
    record_create_arch(&file, &a, "32.0.16.2114", NGX_UNABLE_TO_INITIALIZE, Some(&v)).unwrap();
    record_create(&file, &b, "32.0.16.2114", NGX_OUT_OF_DATE).unwrap();
    let rows = create_results(&file);
    assert_eq!(rows.iter().find(|r| r.path == a.path).unwrap().arch.as_ref(), Some(&v), "{rows:?}");
    assert_eq!(rows.iter().find(|r| r.path == b.path).unwrap().arch, None);

    let all = vec![a.clone(), b.clone()];
    let (order, skipped) = try_order(&all, &rows, "32.0.16.2114", GPU);
    assert!(order.is_empty(), "{order:?}");
    assert_eq!(skipped, vec![(a.clone(), NGX_UNABLE_TO_INITIALIZE, Some(v.clone())), (b.clone(), NGX_OUT_OF_DATE, None)]);
    // A driver update drops the verdict: both are tried again.
    assert_eq!(try_order(&all, &rows, "32.0.16.2200", GPU).0.len(), 2);
    // Another card: the architecture verdict does not apply (a plain 0xBAD0000B is retried).
    let (order, skipped) = try_order(&all, &rows, "32.0.16.2114", "10de:2c02 NVIDIA GeForce RTX 5080");
    assert_eq!((order, skipped.len()), (vec![a.clone()], 1));
    // The file changed: tried again.
    let a2 = Candidate { mtime: 2, ..a.clone() };
    assert_eq!(try_order(&[a2.clone(), b.clone()], &rows, "32.0.16.2114", GPU).0, vec![a2]);
}

#[test]
fn nvidia_driver_version_from_windows_version() {
    assert_eq!(nvidia_driver_version("32.0.16.1088").as_deref(), Some("610.88"));
    assert_eq!(nvidia_driver_version("32.0.16.2114").as_deref(), Some("621.14"));
    assert_eq!(nvidia_driver_version("32.0.15.6094").as_deref(), Some("560.94"));
    assert_eq!(nvidia_driver_version("31.0.15.3623").as_deref(), Some("536.23"));
    assert_eq!(nvidia_driver_version(""), None);
    assert_eq!(nvidia_driver_version("NVIDIA 621.14"), None);
}

/// The 0xBAD0000C the user saw is NGX's out-of-date result (nvsdk_ngx_defs.h: Fail | 12).
#[test]
fn out_of_date_code_matches_the_sdk_header() {
    assert_eq!(NGX_OUT_OF_DATE, 0xBAD0_0000 | 12);
    assert_eq!(NGX_OUT_OF_DATE, 0xBAD0_000C);
}

/// NGX's GPU-architecture refusal is attributed to the feature named before it (another
/// feature's refusal in the same log is ignored); FeatureInitResult and result words.
#[test]
fn arch_refusal_and_result_words() {
    let log = "\
[level 1 feature 32765] [t] [NGXContextDenyListData::IsFeatureDenied:679] Feature dlssg, denial value 0 for Cms ID 1\n\
[level 1 feature 32765] [t] [NGXValidateSnippetMetaData:1499] error: snippet is using newer GPU arch 190 > 170\n\
[level 1 feature 32765] [t] [NGXSecureLoadFeature:1608] Selected feature module (best choice) is disqualified. Feature is not available.\n\
[level 1 feature 32765] [t] [NGXSecureLoadFeature:1621] app 1 feature dlssd snippet: x/nvngx_dlssd.dll version: 310.9.0\n\
[level 1 feature 32765] [t] [NGXContextDenyListData::IsFeatureDenied:679] Feature dlssnr, denial value 0 for Cms ID 1\n\
[level 1 feature 32765] [t] [NGXValidateSnippetMetaData:1499] error: snippet is using newer GPU arch 1B0 > 170\n\
[level 1 feature 32765] [t] [NGXSecureLoadFeature:1444] Feature dlssnr failed to load (cmsid 2) from cache\n";
    assert_eq!(arch_refusal(log, "dlssnr"), Some((0x1B0, 0x170)));
    assert_eq!(arch_refusal(log, "dlssg"), Some((0x190, 0x170)));
    assert_eq!(arch_refusal(log, "dlssd"), None);
    assert_eq!(arch_refusal("Feature dlssnr, denial value 0\n", "dlssnr"), None);
    assert_eq!(feature_init_result("Init=0x1\nquery DLSSNR.FeatureInitResult=-1160773631 (get=0x1)\n"), Some(NGX_NOT_SUPPORTED));
    assert_eq!(feature_init_result("query DLSSNR.Available=1 (get=0x1)\n"), None);
    assert_eq!(NGX_UNABLE_TO_INITIALIZE, 0xBAD0_0000 | 11);
    assert_eq!(NGX_NOT_SUPPORTED, 0xBAD0_0000 | 1);
    assert!(ngx_result_words(NGX_UNABLE_TO_INITIALIZE).unwrap().contains("could not be used"));
    assert!(ngx_result_words(0xBAD0_00FF).is_none());
}

/// A15: the requirements query line round-trips through nr.log; only a successful query with AdapterUnsupported
/// is NGX's adapter verdict; words and NvAPI architecture names.
#[test]
fn requirements_line_and_adapter_verdict() {
    let r = Requirements { result: NGX_SUCCESS, feature_supported: NGX_SUPPORT_ADAPTER_UNSUPPORTED, min_arch: 0x1B0, min_os: "10.0.19041".into() };
    let log = format!("Init=0x1\n{}\nquery DLSSNR.Available=0 (get=0x1)\n", r.log_line());
    assert_eq!(Requirements::from_log(&log), Some(r.clone()));
    assert!(r.adapter_unsupported());
    assert!(!Requirements { result: 0xBAD0_0001, ..r.clone() }.adapter_unsupported());
    assert!(!Requirements { feature_supported: 0, ..r.clone() }.adapter_unsupported());
    assert!(!Requirements { feature_supported: NGX_SUPPORT_NOT_IMPLEMENTED, ..r.clone() }.adapter_unsupported());
    let empty = Requirements { min_os: String::new(), ..r.clone() };
    assert_eq!(Requirements::from_log(&empty.log_line()), Some(empty));
    assert_eq!(Requirements::from_log("query DLSSNR.Available=1 (get=0x1)\n"), None);
    assert_eq!(support_words(0), "supported");
    assert_eq!(support_words(NGX_SUPPORT_ADAPTER_UNSUPPORTED | NGX_SUPPORT_DRIVER_UNSUPPORTED), "driver version unsupported, graphics card unsupported");
    assert_eq!(support_words(0x40), "other bits 0x40");
    assert_eq!(gpu_arch_text(0x1B0), "0x1B0 (Blackwell, GB200 family)");
    assert_eq!(gpu_arch_text(0x170), "0x170 (Ampere, GA100 family)");
    assert_eq!(gpu_arch_text(0x160), "0x160");
    assert_eq!(gpu_arch_text(0), "not reported");
    // The refusal both backends return before Init (D3D12 and Vulkan), in words.
    let e = crate::NrError::Unsupported { feature_supported: NGX_SUPPORT_ADAPTER_UNSUPPORTED, min_arch: 0x1B0, min_os: String::new() }.to_string();
    assert!(e.contains("graphics card unsupported") && e.contains("0x1B0 (Blackwell, GB200 family) or newer"), "{e}");
}

/// Alpha users put their own signed `nvngx_dlssnr.dll` next to map-viewer.exe (folder bin):
/// the exe folder is selected and the console line names it; an unsigned copy there is refused
/// with its reason and the console line says what was searched.
#[test]
fn exe_folder_source_named_in_console_line() {
    let t = Tmp::new("exeline");
    let exe = t.0.join("bin");
    put(&exe.join(DLL), "NVIDIA 310.9.16.0");
    let rep = search(&Sources { exe_dir: Some(exe.clone()), ..Sources::default() }, &Fake);
    assert_eq!(rep.selected.as_ref().unwrap().source, "exe folder");
    assert!(rep.line().ends_with("version 310.9.16.0 (found in exe folder)"), "{}", rep.line());
    put(&exe.join(DLL), "MZ not signed");
    let rep = search(&Sources { exe_dir: Some(exe.clone()), ..Sources::default() }, &Fake);
    assert!(rep.selected.is_none());
    assert_eq!(rep.rejected.len(), 1);
    assert!(rep.rejected[0].1 == "exe folder" && rep.rejected[0].2.contains("no valid Authenticode"), "{:?}", rep.rejected);
    assert!(rep.line().contains("exe folder"), "{}", rep.line());
}
