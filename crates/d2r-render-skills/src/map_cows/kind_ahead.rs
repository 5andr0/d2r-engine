//! The monster renderer's first-use work started when its kinds are installed.
//!
//! The stage's once-only starters (furred kinds' fur programs and shared part, every kind's texture sets, the key-4
//! skin pipeline and meshes, the late-kind warm-up handles) ran at the first stage, the frame the first monsters
//! are staged. For kinds installed up front (frame bench, `D2R_CLIENT_MONSTERS_UPFRONT=1`) that frame also binds
//! them, so the workers started too late and the frame thread made the kinds' key-4 meshes itself (the pipeline
//! already existed from the player's bind, so `start_ahead` skipped them). [`Cows::prewarm_kinds`] runs
//! the same starters at the install (same work, same results, earlier and off the frame thread) and makes the
//! kinds' key-4 meshes on a worker when the pipeline exists ([`gpuskin::warm_kinds`]).
//! `D2R_KIND_AHEAD=0`: off (the starters run at the first stage only, as before).
use super::Cows;
#[cfg(feature = "map-shadow")]
use crate::map_actor::gpuskin;
use crate::map_standard::StandardPipeline;
use std::sync::Arc;

impl Cows {
    /// The stage's once-only starters now, for the kinds installed so far (none: only the late-kind handles).
    pub fn prewarm_kinds(&self, device: &wgpu::Device, pipeline: &StandardPipeline, hair: Option<(&crate::precise_stage::PreciseOwner, &std::path::Path)>) {
        #[cfg(feature = "map-shadow")]
        let on = gpuskin::kind_ahead_on();
        #[cfg(not(feature = "map-shadow"))]
        let on = false;
        if !on {
            return;
        }
        if !self.kinds.is_empty() {
            #[cfg(feature = "map-shadow")]
            if let Some((owner, root)) = hair {
                crate::fur_ready::start_once(owner, root, || self.kinds.iter().filter(|k| k.hair_note.is_empty()).map(|k| (k.monstats.clone(), k.set.clone())).collect());
            }
            #[cfg(feature = "map-shadow")]
            {
                gpuskin::start_ahead(device, pipeline, || self.kinds.iter().map(|k| k.set.clone()).collect());
                gpuskin::warm_kinds(device, || self.kinds.iter().map(|k| k.set.clone()).collect());
            }
            if let Some(ahead) = crate::views_ahead::for_device(device) {
                ahead.start_once(|| {
                    let mut jobs: Vec<_> = self.kinds.iter().map(|kind| (kind.monstats.clone(), Arc::clone(&kind.set.textures))).collect();
                    for kind in &self.kinds {
                        for weapon in &kind.weapons {
                            jobs.extend(weapon.models.texture_sets());
                        }
                    }
                    jobs
                });
            }
            println!("906 monster kind ahead: {} installed kinds' fur, textures and key-4 meshes started at the install (D2R_KIND_AHEAD=0: at the first stage)", self.kinds.len());
        }
        #[cfg(not(feature = "map-shadow"))]
        let _ = (pipeline, hair);
        self.supply_warm(device, hair);
    }
}
