//! bank_template CPU tests: produced setter rows against the three retained capture files.
//! `<root>` = `$D2R_ROOT`, else the repository of this crate (the retained files are outside git: the
//! test is ignored); the game data comes from the installed game files.
use super::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    std::env::var_os("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}
const RETAINED: [&str; 3] = [
    "artifacts/synchronous-water/ambient38/source-shader-rows.bin",
    "artifacts/synchronous-water/ibl40/day-profile.bin",
    "artifacts/synchronous-water/moon36/camera.bin",
];
fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i).collect()
}

#[test]
#[ignore = "reads the retained setter row captures outside git (D2R_ROOT)"]
fn produced_rows_equal_the_retained_files_where_the_setter_reads() {
    let r = root();
    d2r_assets::gamefiles::require();
    let files: Vec<Vec<u8>> = RETAINED.iter().map(|p| std::fs::read(r.join(p)).unwrap_or_else(|e| panic!("{p}: {e} (set D2R_ROOT)"))).collect();
    let [sh, day, exposure]: [Vec<u8>; 3] = files.try_into().unwrap();
    let p = installed(&r).unwrap();
    assert_eq!((sh.len(), day.len(), exposure.len()), (144, 80, 1568));
    let d_sh = differing(&p.sh, &sh);
    let d_day = differing(&p.day, &day);
    let d_exp = differing(&p.exposure, &exposure);
    eprintln!(
        "SH {}/144 equal; day {}/80 equal (differing {:?}..{:?}); exposure container {}/1568 equal, float {} vs {}",
        144 - d_sh.len(),
        80 - d_day.len(),
        d_day.first(),
        d_day.last(),
        1568 - d_exp.len(),
        f32::from_le_bytes(p.exposure[EXPOSURE_READ].try_into().unwrap()),
        f32::from_le_bytes(exposure[EXPOSURE_READ].try_into().unwrap()),
    );
    // Every byte the setter reads is equal.
    assert!(d_sh.is_empty(), "SH differs at {d_sh:?}");
    assert_eq!(p.day[DAY_READ], day[DAY_READ]);
    assert_eq!(p.exposure[EXPOSURE_READ], exposure[EXPOSURE_READ]);
    // Bytes the setter never reads: day row 4 (overwritten by its fixed vector) and the
    // camera-bank remainder of moon36/camera.bin.
    assert!(d_day.iter().all(|i| *i >= DAY_READ.end), "day differs inside the read rows: {d_day:?}");
    assert!(d_exp.iter().all(|i| !EXPOSURE_READ.contains(i)));
    assert_eq!(p.day[DAY_READ.end..], [0u8; 16]);
}

#[test]
fn clock_moves_the_rows() {
    d2r_assets::gamefiles::require();
    let mut read = env::file_reader(PathBuf::new());
    let day = rows_at(&mut read, GameClock::at(TimeOfDay::Day, 0.5)).unwrap();
    let night = rows_at(&mut read, GameClock::at(TimeOfDay::Night, 0.5)).unwrap();
    assert_eq!(day.sh, night.sh, "SH is the biome's, not the clock's");
    assert_ne!(day.day[DAY_READ], night.day[DAY_READ], "day rows follow the clock");
}
