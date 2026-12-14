//! ribbon: ribbon renderers (`GeometryRibbon`) through packaging and the live native_particles conversion, for the
//! Sorceress cast programs skills needs (Nova `electric_nova_missile`, Glacial Spike `fx_ice_glacial_spike`).
//! The ribbon points of these missiles span the path from the emission point to the moving effect, so the
//! simulation flies the owner (as cast `step_at` does) in both the pack and the live run.
//! Gate (CPU): both programs pack (no ribbon refusal), carry ribbon records with drawn segments, and the live
//! conversion of the same simulation (same seed rule, same probe camera) reproduces every packed sample and
//! sidecar byte, frame by frame. ribbonside: the live-only node side entries of records that draw the
//! original ribbon pair (enchant `NODES`, sorclight `ATLAS_SIDE`) are excluded from that byte
//! comparison and checked for their record, segment and layout instead.
use super::effect_fixture::EffectFixture;
use super::packaging::{self, SimulationHost, PackOptions, EffectSimulation, EffectSpec};
use crate::map_particles::native_particles::NativeEffect;
use d2r_assets::prepared::{Inputs, Outputs, Preparer};
use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

const FRAMES: usize = 240;
/// cast `pack_specs` simulation (reference seed rule and stubs, as the cast entry packs); the missile
/// lifetime is left to the program (the test compares pack and live, not a cast).
fn sim() -> InstanceConfig {
    InstanceConfig { seed: SeedPolicy::Reference, slot_rule: SlotRule::ReferenceAddsSlot, allow_reference_stubs: true, ..Default::default() }
}
/// AUTHORED test flight: +X at 20 world units per second, identity heading, no range stop.
fn fly() -> packaging::EffectFlight {
    packaging::EffectFlight { sim: sim(), velocity: [20.0, 0.0, 0.0], q: [0.0, 0.0, 0.0, 1.0], range_s: None }
}
struct Ribbons(Vec<(String, String)>);
impl Preparer for Ribbons {
    fn kind(&self) -> String {
        "ribbon-test".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "ribbon programs (test)".into()
    }
    fn params(&self) -> Vec<u8> {
        format!("{:?}", self.0).into_bytes()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let s = packaging::Session::new(input, "ribbon")?;
        // cast's options (CastSorc).
        let opt = PackOptions { host: Some(SimulationHost(Arc::new(fly()))), soft_all_records: true, painted_meshes: true, axial_quads: true, ..Default::default() };
        for (key, source) in &self.0 {
            let spec = EffectSpec { key: key.clone(), source: source.clone(), frames: FRAMES, sim: sim(), soft_ps: false, atlas_screen_aligned: false, lit: false, withhold_capsule_quads: false };
            let n = packaging::pack_with(&s, &spec, &opt, out)?;
            eprintln!("{key}: {n} records");
        }
        s.write_textures(out)
    }
}

#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); CPU only"]
fn ribbons_pack_and_live_agree() {
    let g = d2r_assets::gamefiles::require();
    let find = |stem: &str| g.paths().find(|p| p.ends_with(&format!("/{stem}.particles"))).unwrap_or_else(|| panic!("{stem}.particles not in the storage")).to_owned();
    let programs: Vec<(String, String)> = [("1137nova", "electric_nova_missile"), ("1137glacial", "fx_ice_glacial_spike")].iter().map(|(k, s)| (k.to_string(), find(s))).collect();
    let fixture = EffectFixture::prepare(&Ribbons(programs.clone())).unwrap();
    for (key, source) in &programs {
        let (j, effect) = fixture.load(key, source);
        let recs = j["records"].as_array().unwrap();
        let ribbons: Vec<&serde_json::Value> = recs.iter().filter(|x| x["ribbon"] == true).collect();
        eprintln!("{key} {source}: {} records, {} ribbon (layers {}), policies {} / {}", recs.len(), ribbons.len(), j["ribbonLayers"], j["ribbonModePolicy"], j["ribbonSlotPolicy"]);
        assert!(!ribbons.is_empty(), "{key}: no ribbon record");
        assert_eq!(j["ribbonSlotPolicy"], "live-segments-v1");
        let native = NativeEffect::load(g.mirror(), effect.clone()).unwrap();
        assert_eq!(native.ribbons.iter().filter(|m| m.is_some()).count(), ribbons.len());
        for (m, rec) in native.ribbons.iter().zip(&effect.records).filter(|(m, _)| m.is_some()) {
            eprintln!("  part {} mode {:?}", rec.part, m);
        }
        let fly = fly();
        let mut inst = fly.instance(native.program.clone()).unwrap();
        let (mut drawn, mut nodes) = (0usize, 0usize);
        for f in 0..FRAMES {
            fly.before_frame(&mut inst, f);
            inst.tick_frame(1.0 / 60.0).unwrap();
            let live = native.frames(&inst).unwrap();
            assert_eq!(live.len(), effect.records.len(), "{key} frame {f}");
            for ((rec, fr), m) in effect.records.iter().zip(&live).zip(&native.ribbons) {
                let packed = rec.store.frame(f).unwrap();
                assert_eq!(&packed.sample[..], &fr.sample[..], "{key} part {} frame {f} sample", rec.part);
                // The node side entry (enchant
                // `NODES`) and the atlas kernel entry (`ATLAS_SIDE`) are live-only by design: a recorded
                // pack frame of a node record has none and draws the former segment quad (enchant notes).
                // Every packed sidecar must equal the live one; the live-only entries appear only on node records
                // with a drawn segment, with their fixed layouts.
                let live_only = [crate::map_particles::enchant::NODES, crate::map_particles::atlasribbon::ATLAS_SIDE];
                let mut shared = fr.side.clone();
                shared.retain(|k, _| !live_only.contains(k));
                assert_eq!(packed.side, shared, "{key} part {} frame {f} sidecars (live-only node entries excluded)", rec.part);
                let segment = fr.sample[304..308] != [0; 4];
                if let Some(n) = fr.side.get(crate::map_particles::enchant::NODES) {
                    assert!(crate::map_particles::enchant::node_record(rec) && segment, "{key} part {} frame {f}: node entry on a record without a drawn node segment", rec.part);
                    assert_eq!(n.len(), 512 + 4 * 20 + 16, "{key} part {} frame {f}: node entry layout", rec.part);
                    nodes += 1;
                }
                if fr.side.contains_key(crate::map_particles::atlasribbon::ATLAS_SIDE) {
                    assert!(fr.side.contains_key(crate::map_particles::enchant::NODES), "{key} part {} frame {f}: atlas kernel entry without a node entry", rec.part);
                }
                if m.is_some() && segment {
                    drawn += 1;
                }
            }
        }
        eprintln!("  {FRAMES} frames: live == packed (live-only node entries excluded); {drawn} drawn ribbon segment samples, {nodes} live node entries");
        assert!(drawn > 0, "{key}: no drawn ribbon segment");
    }
}
