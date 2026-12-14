//! consts CPU tests: each producer against its retained capture at the capture's state.
//! Needs the retained captures of the main checkout (`D2R_CAPTURE_ROOT`, outside git: those tests are
//! ignored) and the installed game files (`D2R_GAME_FILES`); a missing input fails the test.
use super::*;
use crate::environment as env;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_CAPTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn capture(rel: &str) -> Vec<u8> {
    let p = root().join(rel);
    std::fs::read(&p).unwrap_or_else(|e| panic!("capture {} unreadable ({e}); set D2R_CAPTURE_ROOT to the main checkout", p.display()))
}
fn game_reader() -> impl FnMut(&str) -> env::Result<Vec<u8>> {
    d2r_assets::gamefiles::require();
    env::file_reader(PathBuf::new())
}
fn game(rel: &str) -> Vec<u8> {
    game_reader()(rel).unwrap_or_else(|e| panic!("game file {rel} unreadable ({e})"))
}
fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| i).collect()
}

const TERRAIN_CACHE_CAPTURE: &str = "artifacts/blood-moor-map-worker/region24/cache-packet.bin";
const ACT1_OUTDOORS: &str = "data/hd/env/biome/act1_outdoors.json";

#[test]
#[ignore = "reads the region24 cache packet outside git (D2R_CAPTURE_ROOT)"]
fn terrain_cb4_from_the_biome_file_equals_the_cache_capture() {
    let (cap, biome) = (capture(TERRAIN_CACHE_CAPTURE), game(ACT1_OUTDOORS));
    let header = &cap[16..16 + TERRAIN_CB4_BYTES];
    for set in [TerrainDataSet::Ultra, TerrainDataSet::High, TerrainDataSet::Med] {
        let cb4 = terrain_cb4(&biome, set).unwrap();
        assert_eq!(differing(&cb4, header), Vec::<usize>::new(), "{set:?}: computed CB4 differs from the capture");
    }
    // FINDING record: the Low set is a different data set (not the captured one).
    let low = terrain_cb4(&biome, TerrainDataSet::Low).unwrap();
    eprintln!("terrainDataLow differs from the capture in {} bytes", differing(&low, header).len());
}

#[test]
fn terrain_cb4_refuses_missing_fields_and_caps_layers() {
    let layer = r#"{"HeightBlendThreshold":0.5,"NoiseScale":1,"NoiseTilingOffset":0,"HeightBias":0,"ParallaxScale":1,"IsNoiseInverted":true,"NormalIntensity":1}"#;
    let make = |n: usize| format!(r#"{{"terrainDataUltra":{{"terrainLayers":[{}],"pathEdgeThresholdMin":0,"pathEdgeThresholdMax":0.9,"pathEdgeIndex":5,"pathSmoothingWeight":0.4}}}}"#, vec![layer; n].join(","));
    let one = terrain_cb4(make(1).as_bytes(), TerrainDataSet::Ultra).unwrap();
    assert_eq!(u32::from_le_bytes(one[20..24].try_into().unwrap()), 1, "IsNoiseInverted true -> u32 1");
    assert_eq!(u32::from_le_bytes(one[656..660].try_into().unwrap()), 1, "layer count");
    assert!(one[64..640].iter().all(|b| *b == 0), "unused layers stay zero");
    // The game's descriptor keeps the first 10 layers.
    let eleven = terrain_cb4(make(11).as_bytes(), TerrainDataSet::Ultra).unwrap();
    assert_eq!(eleven, terrain_cb4(make(10).as_bytes(), TerrainDataSet::Ultra).unwrap(), "11 layers -> the first 10");
    assert_eq!(u32::from_le_bytes(eleven[656..660].try_into().unwrap()), 10, "capped layer count");
    assert!(terrain_cb4(make(0).as_bytes(), TerrainDataSet::Ultra).is_err(), "no layer refuses");
    assert!(terrain_cb4(make(1).as_bytes(), TerrainDataSet::High).is_err(), "absent data set refuses");
    assert!(terrain_cb4(make(1).replace("\"NoiseScale\":1,", "").as_bytes(), TerrainDataSet::Ultra).is_err());
}

#[test]
#[ignore = "reads the hair sampler capture outside git (D2R_CAPTURE_ROOT)"]
fn sampler_table_quality0_equals_the_hair_capture() {
    let cap = capture("artifacts/fallen-monster153/hair153/source-samplers-quality0-11x52.bin");
    let bytes = sampler_table_bytes(&sampler_table(0).unwrap());
    assert_eq!(cap.len(), bytes.len());
    assert_eq!(differing(&bytes, &cap), Vec::<usize>::new());
}

#[test]
fn sampler_quality_changes_only_s0_and_s1() {
    let q0 = sampler_table(0).unwrap();
    for q in 1..=MAX_SAMPLER_QUALITY {
        let t = sampler_table(q).unwrap();
        assert_eq!(&t[2..], &q0[2..]);
        for s in &t[..2] {
            assert_eq!((s.filter, s.max_anisotropy), (0x55, 1 << q));
        }
    }
    assert!(sampler_table(5).is_err());
}

#[test]
#[ignore = "reads the bloom-render12 constants capture outside git (D2R_CAPTURE_ROOT)"]
fn bloom_base_from_the_act1_profiles_equals_the_render_capture() {
    let cap = capture("artifacts/synchronous-chain/bloom-render12/source-constants.bin");
    let mut read = game_reader();
    let data = env::EnvironmentData::load(&[ACT1_OUTDOORS], &mut read).unwrap_or_else(|e| panic!("act1_outdoors environment: {e}"));
    let fields: Vec<[f32; 4]> = data.profiles.values().map(|p| p.bloom).collect();
    assert_eq!(fields.len(), 6);
    assert!(fields.iter().all(|f| *f == fields[0]), "Act I outdoor profiles share one bloom tuple: {fields:?}");
    // The capture's base words 4/5 hold the 1920x1080 source reciprocals.
    let b = bloom_base(fields[0], (1920, 1080)).unwrap();
    assert_eq!(differing(&b, &cap), Vec::<usize>::new(), "computed {b:?} vs capture {cap:?}");
}

#[test]
#[ignore = "reads the moon36 camera capture outside git (D2R_CAPTURE_ROOT)"]
fn exposure_container_carries_the_day_profile_exposure_of_the_moon_capture() {
    let cap = capture("artifacts/synchronous-water/moon36/camera.bin");
    let mut read = game_reader();
    let data = env::EnvironmentData::load(&[ACT1_OUTDOORS], &mut read).unwrap_or_else(|e| panic!("act1_outdoors environment: {e}"));
    let biome = &data.biomes[ACT1_OUTDOORS];
    // The capture's own state: day cycle at fraction 0.5 (light1124 proof), no visual boxes.
    let clock = env::GameClock::at(env::TimeOfDay::Day, 0.5);
    let (cycle, frac) = clock.cycle();
    let ctx = env::time_of_day_contexts(biome, &env::time_of_day_weights(cycle, frac)).unwrap();
    let blended = env::blend(&data.profiles, &ctx, env::BoxFlags { global_lights: true, ibl: true }).unwrap();
    let c = exposure_container(env::exposure_scalar(blended.exposure_value)).unwrap();
    assert_eq!(c[EXPOSURE_AT..EXPOSURE_AT + 4], cap[EXPOSURE_AT..EXPOSURE_AT + 4], "exposure scalar (the only bytes the setter reads)");
    assert_eq!(cap.len(), EXPOSURE_CONTAINER_BYTES);
}

#[test]
fn grass_and_clutter_layers_cap_at_ten() {
    // An 11-layer block is cut to the first 10 (JSON order); 10 or fewer borrow.
    let row = |i: usize| serde_json::json!({"name": format!("l{i}")});
    let eleven = serde_json::Value::Array((0..11).map(row).collect());
    let cut = super::capped_layers(&eleven);
    assert!(matches!(cut, std::borrow::Cow::Owned(_)));
    let a = cut.as_array().unwrap();
    assert_eq!(a.len(), 10);
    assert_eq!(a[9]["name"], "l9");
    let ten = serde_json::Value::Array((0..10).map(row).collect());
    assert!(matches!(super::capped_layers(&ten), std::borrow::Cow::Borrowed(_)));
}
