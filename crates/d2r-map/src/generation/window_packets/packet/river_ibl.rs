//! One shared IBL resource for a River plan whose authored presets agree on a cube.
use super::*;

impl BasePacket {
    pub fn river_ibl<'a>(&self, biomes: impl Iterator<Item = &'a str>, read: &mut dyn FnMut(&str) -> Result<Vec<u8>>) -> Result<Self> {
        let biomes: std::collections::BTreeSet<_> = biomes.collect();
        let mut cubes = std::collections::BTreeSet::new();
        for biome in &biomes {
            cubes.insert(crate::bank_template::biome_cubemap(&read(biome)?).map_err(|e| super::super::WindowError(e.to_string()))?);
        }
        if cubes.len() != 1 {
            return err(format!("River preset IBL needs one shared cubemap, found {cubes:?}; per-biome resource transitions are not admitted"));
        }
        let cube = cubes.into_iter().next().unwrap();
        let (globals, count) = crate::bank_template::ibl_globals(&read(&cube)?, &read(crate::bank_template::SPLITSUM_DDS)?)
            .map_err(|e| super::super::WindowError(e.to_string()))?;
        eprintln!("RF6 River preset IBL: {biomes:?} -> {cube}; original t34/t37, unchanged constant template");
        Self::from_parts(self.cb.clone(), globals, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires installed original presets, level tables and IBL files"]
    fn installed_river_presets_environment_and_ibl() {
        use crate::generation::{assembly::PresetFiles, seed_pairing::UserSeed, seed_world::{SeedGenerator, PlanOptions}};
        let root = std::path::PathBuf::from(std::env::var("D2R_ROOT").expect("D2R_ROOT"));
        let game = d2r_assets::gamefiles::require();
        let mut read = |p: &str| game.read(p).map_err(|e| super::super::super::WindowError(e.to_string()));
        let presets = PresetFiles::from_lvlprest_txt(&String::from_utf8_lossy(&read("data/global/excel/lvlprest.txt").unwrap())).unwrap();
        let mut generator = SeedGenerator::open(&root).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for (seed,difficulty) in [(3101,0),(3101,1),(3101,2),(12345,0),(1,0)] {
            let plan = generator.level_plan(UserSeed::CommandLine(seed), difficulty, 107, &PlanOptions::default()).unwrap().plan;
            let mut biomes = Vec::new(); let mut entities = Vec::new();
            for p in &plan.pieces {
                let path = presets.hd_preset(i64::from(p.def), i64::from(p.file)).unwrap();
                let original: serde_json::Value = serde_json::from_slice(&read(&path).unwrap()).unwrap();
                let biome = original["biomeFilename"].as_str().unwrap(); seen.insert(biome.to_owned());
                biomes.push(serde_json::json!({"source":path,"biomeFilename":biome,"perTileBiomeOverrides":original["perTileBiomeOverrides"]}));
                entities.push(serde_json::json!({"entity":"preset extent fixture","components":[],
                    "transformChain":[{"source":path,"transform":{"position":{"x":0,"y":0,"z":0},"orientation":{"x":0,"y":0,"z":0,"w":1},"scale":{"x":1,"y":1,"z":1}}}],
                    "placement":{"kind":"preset","cell":p.cell,"originTiles":p.tile_origin(),"sizeTiles":p.size_tiles.unwrap()}}));
            }
            let assembly = serde_json::to_vec(&serde_json::json!({"biomes":biomes,"entities":entities})).unwrap();
            let index = crate::environment::AreaIndex::from_assembly(&assembly, 3, 107).unwrap();
            for p in &plan.pieces {
                let o = p.tile_origin(); let size = p.size_tiles.unwrap();
                for z in (o[1]..o[1]+size[1]).step_by(8) { for x in (o[0]..o[0]+size[0]).step_by(8) {
                    let got = index.resolve((x*10+1) as f32,(z*10+1) as f32);
                    assert!(matches!(got.source,crate::environment::BiomeSource::Preset{..}), "seed{seed} diff{difficulty} tile{x},{z}: {got:?}");
                }}
            }
            if (seed,difficulty)==(3101,0) {
                for [x,z] in [[861.,1770.],[895.,1725.],[855.,1767.]] {
                    assert_eq!(index.resolve(x,z).biome,"data/hd/env/biome/act4_lava.json");
                }
            }
            eprintln!("RF6 source plan seed{seed} diff{difficulty}: {} presets, {} covered cells",plan.pieces.len(),index.cells.len());
        }
        let base = crate::bank_template::base_packet(&mut |p| read(p).map_err(|e| crate::bank_template::Error(e.0)), crate::bank_template::ACT1_OUTDOORS_BIOME, crate::bank_template::ACT1_OUTDOORS_DAY).unwrap();
        let base = BasePacket::from_parts(base.cb,base.globals,base.count).unwrap();
        let river = base.river_ibl(seen.iter().map(String::as_str),&mut read).unwrap();
        let cube = crate::bank_template::biome_cubemap(&read("data/hd/env/biome/act4_lava.json").unwrap()).unwrap();
        let (expected,count) = crate::bank_template::ibl_globals(&read(&cube).unwrap(),&read(crate::bank_template::SPLITSUM_DDS).unwrap()).unwrap();
        assert_eq!(river.cb,base.cb,"all 43008 template bytes remain controls");
        assert_eq!(river.count,count); assert_eq!(&*river.globals,expected);
        assert_ne!(river.globals,base.globals,"original Lava differs from inherited Act I");
        let mixed = vec!["data/hd/env/biome/act4_lava.json","data/hd/env/biome/act4_mesa.json"];
        assert!(base.river_ibl(mixed.into_iter(),&mut read).is_err(),"different cubes require an explicit transition implementation");
    }
}
