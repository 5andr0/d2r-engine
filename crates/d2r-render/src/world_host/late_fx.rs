//! Load missing particle programs from the placements in each generated map window. For preset
//! `VfxDefinitionComponent` entities and object-attached effects absent from the initial catalogue,
//! a background worker packs the original `.particles` file. The host adds the result to the catalogue
//! and refreshes the window. Previously these placements counted as `unresolved_effects` unless a
//! per-level list (camp, lava, braziers, fortress objects) named them. Examples include the Act IV
//! fortress fog and falling rocks, mesa wind and unlisted River of Flame lava programs.
//!
//! Pack rule (the rules the per-level lists use, now applied by placement kind, not by level):
//! * environment placement: reference seed, reference slot rule, soft records, painted meshes, axial quads,
//!   screen-aligned atlas quads (`lava_fx` environment family);
//! * object placement: native seed (root word 0), the owner's own `rotationOverride` and object state of the first
//!   placement seen (`lava_fx` object families took one constant rotation for their family; HYPOTHESIS: the
//!   recording depends on the owner rotation only through the emitter frame, which the live simulation sets again).
//!
//! A program the pack refuses (for example a lit mode-5 billboard) stays WITHHELD and is reported once. Converted
//! entries live in the prepared cache (kind `prep-fx-<hash>[-lit]`), so later starts load them directly.
//! `D2R_LATE_FX=0`: off (the former unresolved count only).
use crate::map_particles::{self as mp, ParticleEffect, ObjectEffect};
use crate::prepared::packaging;
use d2r_assets::prepared::{self, Inputs, Outputs, Preparer};
use d2r_map::map_vfx::{VfxPlacement, WindowKey};
use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

pub fn on() -> bool {
    std::env::var("D2R_LATE_FX").map_or(true, |v| v.trim() != "0")
}

/// One program to pack: the original file and, for an object placement, the owner (rotation, state).
#[derive(Clone, Debug)]
struct Job {
    source: String,
    owner: Option<([f32; 4], u32)>,
    lit: bool,
}

impl Job {
    fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(self.source.as_bytes());
        if let Some((q, s)) = self.owner {
            for v in q {
                h.update(v.to_le_bytes());
            }
            h.update(s.to_le_bytes());
        }
        h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
    fn key(&self) -> String {
        format!("1205{}", self.hash())
    }
}

impl Preparer for Job {
    fn kind(&self) -> String {
        format!("prep-fx-{}{}", self.hash(), if self.lit { "-lit" } else { "" })
    }
    fn params(&self) -> Vec<u8> {
        format!("{}|{:?}|{}", self.source, self.owner, packaging::pack_rev_tag()).into_bytes()
    }
    fn version(&self) -> u32 {
        // Version 2 uses native_axes=true (selector 0, Y-up) for all late-packed map and object effects.
        2
    }
    fn label(&self) -> String {
        format!("placed particle program {}", self.source)
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let session = packaging::Session::new(input, "late-fx")?;
        let options = packaging::PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, ..Default::default() };
        let object = self.owner.is_some();
        let sim = InstanceConfig {
            seed: if object { SeedPolicy::Native { root_word: 0 } } else { SeedPolicy::Reference },
            slot_rule: SlotRule::ReferenceAddsSlot,
            owner_q: self.owner.map(|(q, _)| q),
            object_state: self.owner.map(|(_, s)| s as i32),
            native_axes: std::env::var_os("D2R_MAP_NATIVE_AXES").map_or(true, |v| v != "0"),
            ..Default::default()
        };
        let spec = packaging::EffectSpec {
            key: self.key(), source: self.source.clone(), frames: 600, sim, soft_ps: true, atlas_screen_aligned: !object, lit: self.lit,
            withhold_capsule_quads: false,
        };
        let records = packaging::pack_with(&session, &spec, &options, out)?;
        session.write_textures(out)?;
        out.put("late-fx.json", serde_json::to_vec(&json!({"source": self.source, "records": records})).map_err(|e| d2r_assets::Error(e.to_string()))?)
    }
}

type Done = (String, Result<Arc<ParticleEffect>, String>, f64);

/// Late packing state of one generated scene.
pub struct LateFx {
    root: PathBuf,
    /// Program keys asked for (packed, packing or refused): each is asked once.
    asked: BTreeSet<String>,
    /// Owner of each queued object program (first placement seen).
    queued: Vec<(String, Option<([f32; 4], u32)>)>,
    /// Windows with placements waiting for a program: every placement of the window, as the scene gave them.
    pending: BTreeMap<WindowKey, (Vec<VfxPlacement>, Vec<ObjectEffect>)>,
    jobs: Option<mpsc::Sender<Job>>,
    done: Option<mpsc::Receiver<Done>>,
    pub packed: BTreeMap<String, Value>,
}

impl LateFx {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), asked: BTreeSet::new(), queued: Vec::new(), pending: BTreeMap::new(), jobs: None, done: None, packed: BTreeMap::new() }
    }

    /// A window entered with placements the catalogue lacks (`skipped`): its full lists wait here and the missing
    /// programs are queued.
    pub fn request(&mut self, window: WindowKey, vfx: &[VfxPlacement], objects: &[ObjectEffect], catalogue: &mp::Catalogue) {
        let mut missing = false;
        for p in vfx {
            let k = p.effect_key();
            if !catalogue.effects.contains_key(&k) {
                missing = true;
                if self.asked.insert(k.clone()) {
                    self.queued.push((p.filename.clone(), None));
                }
            }
        }
        for o in objects {
            let k = o.placement.effect_key();
            if !catalogue.effects.contains_key(&k) {
                missing = true;
                if self.asked.insert(k.clone()) {
                    self.queued.push((o.placement.filename.clone(), Some((o.owner.q, o.owner.state))));
                }
            }
        }
        if missing {
            self.pending.insert(window, (vfx.to_vec(), objects.to_vec()));
        }
    }

    pub fn window_out(&mut self, window: WindowKey) {
        self.pending.remove(&window);
    }

    /// Starts queued packs and takes finished ones: each loaded program joins the catalogue and the waiting windows
    /// are set again with every placement the catalogue now holds.
    pub fn poll(&mut self, s: &mut mp::ParticleStreamer, events: &mut Vec<Value>, frame: u64, lit: bool) -> Result<(), String> {
        if !self.queued.is_empty() {
            if self.jobs.is_none() {
                let (jtx, jrx) = mpsc::channel::<Job>();
                let (dtx, drx) = mpsc::channel::<Done>();
                let root = self.root.clone();
                std::thread::Builder::new().name("late fx".into()).spawn(move || {
                    for job in jrx {
                        let t = std::time::Instant::now();
                        let r = load(&root, &job);
                        if dtx.send((job.source.to_ascii_lowercase(), r, t.elapsed().as_secs_f64())).is_err() {
                            break;
                        }
                    }
                }).map_err(|e| format!("late fx worker: {e}"))?;
                self.jobs = Some(jtx);
                self.done = Some(drx);
            }
            for (source, owner) in self.queued.drain(..) {
                eprintln!("906 LATEFX frame {frame}: packing placed program {source} ({})", if owner.is_some() { "object" } else { "environment" });
                let _ = self.jobs.as_ref().unwrap().send(Job { source, owner, lit });
            }
        }
        let Some(rx) = self.done.as_ref() else { return Ok(()) };
        let mut added = Vec::new();
        while let Ok((key, r, secs)) = rx.try_recv() {
            match r {
                Ok(effect) => {
                    eprintln!("906 LATEFX frame {frame}: {key} loaded ({} records, {secs:.2} s)", effect.records.len());
                    self.packed.insert(key.clone(), json!({"records": effect.records.len(), "s": secs}));
                    added.push((key, effect));
                }
                Err(e) => {
                    eprintln!("906 LATEFX frame {frame}: {key} WITHHELD ({e})");
                    self.packed.insert(key, json!({"withheld": e}));
                }
            }
        }
        if added.is_empty() {
            return Ok(());
        }
        let mut c = mp::Catalogue { effects: s.catalogue.effects.clone() };
        for (k, e) in added {
            c.effects.entry(k.clone()).or_insert_with(|| e.clone());
            mp::cast::enqueue_lazy_effect(k, e);
        }
        s.catalogue = Arc::new(c);
        let windows: Vec<WindowKey> = self.pending.keys().copied().collect();
        for w in windows {
            let (vfx, objects) = &self.pending[&w];
            let known = |p: &VfxPlacement| s.catalogue.effects.contains_key(&p.effect_key());
            let v: Vec<VfxPlacement> = vfx.iter().filter(|p| known(p)).cloned().collect();
            let o: Vec<ObjectEffect> = objects.iter().filter(|o| known(&o.placement)).cloned().collect();
            let waiting = vfx.len() + objects.len() - v.len() - o.len();
            let n = s.set_window(w, v, o).map_err(|e| e.to_string())?;
            events.push(json!({"frame": frame, "event": "late_fx_window", "window": d2r_map::map_vfx::window_name(w), "spawned": n, "waiting": waiting}));
            let still = vfx.iter().map(|p| p.effect_key()).chain(objects.iter().map(|o| o.placement.effect_key()))
                .any(|k| !s.catalogue.effects.contains_key(&k) && !self.packed.contains_key(&k));
            if !still {
                self.pending.remove(&w);
            }
        }
        Ok(())
    }
}

fn load(root: &Path, job: &Job) -> Result<Arc<ParticleEffect>, String> {
    if crate::prepared::packaging::direct::late_fx_direct_pvm_on() {
        if let Some(res) = super::object_fx::bind_one_direct(root, &job.source, job.lit) {
            return res;
        }
        return crate::prepared::packaging::direct::bind_late_fx_direct(root, &job.source, &job.key(), job.owner, job.lit);
    }
    let cache = prepared::Cache::from_env().map_err(|e| e.0)?.ok_or("prepared cache disabled")?;
    let source = prepared::source_or(vec![root.join(".local/extracted")]);
    let entry = cache.ensure(job, source.as_ref()).map_err(|e| e.0)?;
    let bundle = entry.dir.join("bundles").join(format!("fx-{}", job.key()));
    let effect = ParticleEffect::load(&job.source.to_ascii_lowercase(), &bundle, &entry.dir).map_err(|e| e.to_string())?;
    let refused = super::camp::fx::refused_records(&effect, &bundle);
    if !refused.is_empty() {
        return Err(format!("degenerate source axes in {}", refused.join(", ")));
    }
    Ok(effect)
}
