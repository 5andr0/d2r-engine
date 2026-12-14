//! shrinepair (drharro, shrines-broken "white mana shrine"): the shrine type overlay programs pack their
//! mode-0 `Default_Billboard.pkma` quads with the original default pair (`packaging::PackOptions::default_billboard_mode0`).
//!
//! Cause of the white square: `vfx_shrine_mana_regen.particles` holds six Default_Billboard renderers (BillboardingMode
//! 0, Diffuse + MonsterFade, Transparent.Type 0, `Diffuse.DiffuseMap` = sphere gradient / soft circle masks). packaging
//! gave them the Uber binding, whose texture slots have no `Diffuse.DiffuseMap`: all ten slots white, so each quad drew
//! as a full white square, on the shrine (objfx icon) and on the hero (cast clip, overlay row 66). The orb
//! native render of the same program draws these renderers with the
//! Default pair `vs_popcorn_default_v` #37 / additive `ps_popcorn_default_p` #181, the renderer's own diffuse map at
//! t10 and Diffuse.Color / MonsterFade.Fade at their original fields; that binding is ported here for mode 0.
//!
//! Scope: the ten shrine type overlay programs only (objfx icons, cast overlay clips). Other programs with
//! mode-0 Default quads keep the former binding until they are checked against their references.
//! `D2R_SHRINE_PAIR=0`: former binding (white quads). The pack tokens below rebuild cached entries.

/// The shrine type overlay programs (overlay.txt rows 59..68, `data/hd/overlays/common/shrine_<type>.json`).
pub const PROGRAMS: [&str; 10] = [
    "data/hd/vfx/particles/overlays/common/shrine_armor/vfx_shrine_armor_looping.particles",
    "data/hd/vfx/particles/overlays/common/shrine_combat/vfx_shrine_combat_looping.particles",
    "data/hd/vfx/particles/overlays/common/shrine_resist_lightning/vfx_shrine_resist_lightning.particles",
    "data/hd/vfx/particles/overlays/common/shrine_resist_fire/vfx_shrine_resist_fire.particles",
    "data/hd/vfx/particles/overlays/common/shrine_resist_cold/vfx_shrine_resist_cold_overlay.particles",
    "data/hd/vfx/particles/overlays/common/shrine_resist_poison/vfx_shrine_resist_poison_looping.particles",
    "data/hd/vfx/particles/overlays/common/shrine_skill/vfx_shrine_skill_looping.particles",
    "data/hd/vfx/particles/overlays/common/shrine_mana_regen/vfx_shrine_mana_regen.particles",
    "data/hd/vfx/particles/overlays/common/shrine_stamina/vfx_shrine_stamina_looping.particles",
    "data/hd/vfx/particles/overlays/common/shrine_experience/vfx_shrine_experience_looping.particles",
];
pub const ENV: &str = "D2R_SHRINE_PAIR";

pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).map_or(true, |v| v.trim() != "0" && v.trim() != "off"))
}

/// True when `source` packs its mode-0 Default quads with the default pair.
pub fn pair(source: &str) -> bool {
    on() && PROGRAMS.iter().any(|p| p.eq_ignore_ascii_case(source.trim()))
}

/// Pack cache token of an entry that packs the shrine overlay programs ("" when off).
pub fn params() -> &'static str {
    if on() { " shrine-default-pair" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrine_programs_only() {
        assert!(pair("data/hd/vfx/particles/overlays/common/shrine_mana_regen/vfx_shrine_mana_regen.particles"));
        assert!(pair("DATA/HD/VFX/PARTICLES/OVERLAYS/COMMON/SHRINE_STAMINA/VFX_SHRINE_STAMINA_LOOPING.PARTICLES"));
        assert!(!pair("data/hd/vfx/particles/missiles/fireball/vfx_fireball_trail.particles"));
    }

    struct Pack(bool);
    impl d2r_assets::prepared::Preparer for Pack {
        fn kind(&self) -> String {
            format!("shrinepair-test-{}", if self.0 { "pair" } else { "former" })
        }
        fn version(&self) -> u32 {
            1
        }
        fn label(&self) -> String {
            "shrinepair mana regen pack".into()
        }
        fn params(&self) -> Vec<u8> {
            format!("pair {}", self.0).into_bytes()
        }
        fn prepare(&self, input: &d2r_assets::prepared::Inputs, out: &mut d2r_assets::prepared::Outputs) -> d2r_assets::Result<()> {
            use crate::prepared::packaging::{pack_with, PackOptions, Session, EffectSpec};
            use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
            let s = Session::new(input, "shrinepair")?;
            // The objfx icon pack settings (camp object options, Neutral state, pack rotation).
            let spec = EffectSpec {
                key: "shrinepair_manaregen".into(),
                source: PROGRAMS[7].into(),
                frames: 120,
                sim: InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 0 },
                    slot_rule: SlotRule::ReferenceAddsSlot,
                    owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]),
                    object_state: Some(0),
                    ..Default::default()
                },
                soft_ps: true,
                atlas_screen_aligned: false,
                lit: true,
                withhold_capsule_quads: false,
            };
            let opt = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_billboard_mode0: self.0, ..Default::default() };
            pack_with(&s, &spec, &opt, out)?;
            s.write_textures(out)
        }
    }

    /// Installed `vfx_shrine_mana_regen.particles` (D2R_GAME_FILES): with the pair every Default_Billboard record packs
    /// the default pair #37/#181, its own diffuse map at t10, screen-aligned.d12, no axis sidecar and the marker; the
    /// former binding has the Uber pair and white textures in every slot (the white square).
    #[test]
    #[ignore = "packs the installed mana regen overlay (D2R_GAME_FILES)"]
    fn mana_regen_default_quads_take_the_pair() {
        use crate::prepared::effect_fixture::EffectFixture;
        d2r_assets::gamefiles::require();
        for pair in [false, true] {
            let fixture = EffectFixture::prepare(&Pack(pair)).unwrap();
            let (json, effect) = fixture.load("shrinepair_manaregen", PROGRAMS[7]);
            let records = json["records"].as_array().unwrap();
            let mut seen = 0;
            for r in records.iter().filter(|r| r["featureSetPath"].as_str().is_some_and(|f| f.ends_with("Default_Billboard.pkma"))) {
                let folder = r["folder"].as_str().unwrap();
                let at = effect
                    .records
                    .iter()
                    .position(|x| x.folder.ends_with(folder))
                    .expect("record loaded");
                let rec = &effect.records[at];
                let shaders: Vec<u64> = r["shaders"].as_array().unwrap().iter().map(|x| x["index"].as_u64().unwrap_or(u64::MAX)).collect();
                let t10 = &effect.textures[at][0];
                let png = std::fs::read(t10).unwrap();
                assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
                let size = u32::from_be_bytes(png[16..20].try_into().unwrap());
                println!("shrinepair pair {pair}: layer {} renderer {} shaders {shaders:?} t10 {} ({size} px wide) sidecars {:?} marker {}",
                    r["layer"], r["renderer"], t10.display(), rec.files.keys().filter(|k| k.ends_with(".d12")).collect::<Vec<_>>(), r["defaultBillboard"]);
                if pair {
                    assert_eq!(shaders, [37, 181], "default pair");
                    assert!(rec.additive && rec.files.contains_key("billboard-source.d12") && rec.files.contains_key("screen-aligned.d12"));
                    assert!(!rec.files.contains_key("axis-camera.d12") && !rec.files.contains_key("billboard-mode.d12"));
                    assert_eq!(r["defaultBillboard"].as_str(), Some(crate::prepared::packaging::DEFAULT_PAIR0));
                    assert!(size > 8, "the renderer's own diffuse map at t10, not the 8x8 white default");
                } else {
                    assert_ne!(shaders, [37, 181]);
                    assert_eq!(size, 8, "former binding: white default at t10");
                }
                seen += 1;
            }
            assert!(seen >= 6, "pair {pair}: Default_Billboard records {seen}");
        }
    }
}
