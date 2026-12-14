//! Liquid admission for connected casts delivered after the initial catalogue.
use super::super::{ParticleEffect, liquid::AheadKeys};
use std::{collections::BTreeMap, sync::Arc};

const DRUID: u8 = 5;
const POD_DEATH: &str =
    "data/hd/vfx/particles/missiles/expansion_pod_death_1/vfx_vine_beast_death.particles";

/// The pod is a missile plan, so the initial class preload cannot see it when casts
/// arrive late. For a connected Druid, queue just its death program by catalogue key.
/// The receiver still resolves the bound effect first and claims each key only once.
pub(super) fn late_batch(
    effects: &BTreeMap<String, Arc<ParticleEffect>>,
    hero: Option<u8>,
    rest: bool,
) -> Option<AheadKeys> {
    let entry = |(key, effect): (&String, &Arc<ParticleEffect>)| {
        let direct = effect.direct_pvm.as_ref().map(|d| d.program.clone());
        (key.clone(), direct)
    };
    let programs = if rest {
        effects.iter().map(entry).collect()
    } else if hero == Some(DRUID) {
        vec![entry(effects.get_key_value(POD_DEATH)?)]
    } else {
        return None;
    };
    Some(Box::new(move || programs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::{DirectEffect, cast, liquid};
    use d2r_particles::pvm::EffectProgram;

    fn effect(key: &str, program: Option<Arc<EffectProgram>>) -> Arc<ParticleEffect> {
        Arc::new(ParticleEffect {
            key: key.into(),
            bundle: Default::default(),
            duration: 0.,
            bounds: [0.; 6],
            records: vec![],
            geometry: vec![],
            textures: vec![],
            atlas_tiles: vec![],
            direct_pvm: program.map(|program| {
                Arc::new(DirectEffect {
                    legacy: Default::default(),
                    program,
                    templates: vec![],
                })
            }),
        })
    }

    #[test]
    fn partial_deliveries_admit_only_the_druid_pod_unless_rest_is_enabled() {
        let other = "vfx_vine_beast_death.particles";
        let mut effects = BTreeMap::from([(other.into(), effect(other, None))]);
        assert!(late_batch(&effects, Some(DRUID), false).is_none());
        effects.insert(POD_DEATH.into(), effect(POD_DEATH, None));
        assert!(late_batch(&effects, None, false).is_none());
        assert!(late_batch(&effects, Some(1), false).is_none());
        let pod = late_batch(&effects, Some(DRUID), false).unwrap()();
        assert_eq!(pod.len(), 1);
        assert_eq!(pod[0].0, POD_DEATH);
        assert!(pod[0].1.is_none());
        for hero in [None, Some(1), Some(DRUID)] {
            let all = late_batch(&effects, hero, true).unwrap()();
            assert!(all.iter().map(|(key, _)| key).eq(effects.keys()));
        }
    }

    #[test]
    #[ignore = "reads the installed player classes, missile entity and vine death program"]
    fn installed_pod_admits_the_shared_direct_program_and_all_liquid_renderers() {
        let game = d2r_assets::gamefiles::require();
        let code = super::super::classpre::hero_code(game.mirror(), DRUID).unwrap();
        assert_eq!(code, "dru");
        let read = |key: &str| game.read(key).map_err(|e| e.to_string());
        let map = cast::json_of(&read, cast::MISSILES_JSON).unwrap();
        let (_, key, _, _) =
            cast::entity_program(&read, &map, "vine beast death", "vine beast death")
                .unwrap();
        let program = Arc::new(EffectProgram::bind(&read(&key).unwrap()).unwrap());
        let effects = BTreeMap::from([(key.clone(), effect(&key, Some(program.clone())))]);
        let batch = late_batch(&effects, Some(DRUID), false).unwrap()();
        let [(queued, Some(direct))] = batch.as_slice() else {
            panic!("expected exactly one direct program");
        };
        assert_eq!(queued, &key);
        assert!(Arc::ptr_eq(direct, &program));
        assert_eq!(
            liquid::liquid_renderers(direct),
            [(8, 0), (9, 0), (13, 0)]
        );
    }
}
