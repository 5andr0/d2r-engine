//! Loads Lobby member looks from their chat class and appearance components.
//! Each installed capture view owns its actor and shares immutable sets and item units.
//! A newer request for the same view supersedes an in-flight look.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use d2r_assets::source::ExtractedFolder;

use crate::frontend_hero::FrontendHero;
use crate::frontend_hero::gfx::Items;
use crate::map_actor::{ActorSet, ModelInstances};

/// A look: (class name, the statstring's appearance components, the statstring's item colors, confirmed local items).
pub(super) type Want = (String, [u8; 11], [u8; 11], Vec<(String, String)>);

/// Where a key's hero stands: (stage index, position with the stage translation, yaw in degrees).
pub(super) type Place = (usize, [f32; 3], f32);

/// A loaded look.
pub(super) struct Look {
    pub key: String,
    pub set: Arc<ActorSet>,
    /// The set was loaded for this look (its hair state is not founded yet).
    pub new_set: bool,
    pub hero: FrontendHero,
    /// Item units loaded for the first time.
    pub items: Vec<(String, ModelInstances, usize)>,
    /// CPU rigs for newly loaded skinned held items.
    pub rigs: Vec<(String, Vec<crate::weaponcast::ItemRig>)>,
}

pub(super) struct Loaded {
    pub key: String,
    generation: u64,
    pub look: Result<Look, String>,
}

struct Request {
    key: String,
    generation: u64,
    want: Want,
}

#[derive(Default)]
struct View {
    want: Option<Want>,
    generation: u64,
    place: Option<Place>,
    /// The stage slot of this key (kept and reused when the look changes).
    slot: Option<usize>,
    /// The look the slot holds.
    shown: Option<Want>,
}

pub(super) struct Members {
    tx: Option<mpsc::Sender<Request>>,
    worker: Option<std::thread::JoinHandle<()>>,
    rx: Option<mpsc::Receiver<Loaded>>,
    views: BTreeMap<String, View>,
    generation: u64,
}

impl Members {
    /// Starts the loader thread, seeded with the looks and item units the stage holds.
    pub fn start(root: PathBuf, (sets, units): (Vec<(String, Arc<ActorSet>)>, BTreeSet<String>)) -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (done, rx) = mpsc::channel::<Loaded>();
        let spawned = std::thread::Builder::new().name("realm late looks".into()).spawn(move || run(root, requests, done, sets.into_iter().collect(), units));
        match spawned {
            Ok(worker) => Self { worker: Some(worker), tx: Some(tx), rx: Some(rx), views: BTreeMap::new(), generation: 0 },
            Err(e) => {
                println!("realm late look loader not started ({e}): late heroes stay empty");
                Self { worker: None, tx: None, rx: None, views: BTreeMap::new(), generation: 0 }
            }
        }
    }

    /// Stop accepting looks and join the producer before the stage releases its device.
    pub fn finish(&mut self) -> Result<(), String> {
        self.tx.take();
        self.rx.take();
        self.worker.take().map_or(Ok(()), |job| job.join().map_err(|_| "Lobby look worker panicked".into()))
    }

    /// `key` shows `want` at `place` (None: nothing); a new look is requested from the loader.
    pub fn want(&mut self, key: &str, want: Option<Want>, place: Place) {
        let v = self.views.entry(key.to_string()).or_default();
        v.place = Some(place);
        if v.want == want {
            return;
        }
        self.generation += 1;
        v.generation = self.generation;
        v.want = want.clone();
        if let (Some(want), Some(tx)) = (want, &self.tx)
            && v.shown.as_ref() != Some(&want)
            && tx.send(Request { key: key.to_string(), generation: v.generation, want }).is_err()
        {
            println!("realm late look loader stopped: {key} stays empty");
        }
    }

    /// Finished loads, including superseded requests whose shared assets may still be needed.
    pub fn poll(&mut self) -> Vec<Loaded> {
        let Some(rx) = &self.rx else { return vec![] };
        rx.try_iter().collect()
    }

    /// Only the current generation can update the actor in the view.
    pub fn is_current(&self, loaded: &Loaded) -> bool {
        self.views.get(&loaded.key).is_some_and(|v| v.generation == loaded.generation)
    }

    /// Where `key`'s hero stands.
    pub fn place(&self, key: &str) -> Option<Place> {
        self.views.get(key)?.place
    }

    /// The slot of `key`, if it has one.
    pub fn slot(&self, key: &str) -> Option<usize> {
        self.views.get(key)?.slot
    }

    /// `key`'s slot now holds its wanted look.
    pub fn shown(&mut self, key: &str, slot: usize) {
        if let Some(v) = self.views.get_mut(key) {
            v.slot = Some(slot);
            v.shown = v.want.clone();
        }
    }

    /// `key`'s look was refused: it stays empty until another look is wanted.
    pub fn refused(&mut self, key: &str) {
        if let Some(v) = self.views.get_mut(key) {
            v.shown = None;
        }
    }

    /// The slot showing `key`'s wanted look, if it is loaded.
    pub fn ready(&self, key: &str) -> Option<usize> {
        let v = self.views.get(key)?;
        v.want.is_some().then_some(())?;
        (v.shown == v.want).then_some(v.slot).flatten()
    }
}

impl Drop for Members {
    fn drop(&mut self) {
        if let Err(error) = self.finish() { eprintln!("{error}"); }
    }
}

fn run(root: PathBuf, requests: mpsc::Receiver<Request>, done: mpsc::Sender<Loaded>, mut sets: BTreeMap<String, Arc<ActorSet>>, mut units: BTreeSet<String>) {
    let mut setup = (|| -> Result<(ExtractedFolder, Items), String> {
        let mut source = ExtractedFolder::new(root.join(".local/extracted")).map_err(|e| e.to_string())?;
        let items = Items::load(&mut source)?;
        Ok((source, items))
    })();
    for r in requests {
        let look = match &mut setup {
            Ok((source, items)) => load(source, items, &r, &mut sets, &mut units),
            Err(e) => Err(e.clone()),
        };
        if done.send(Loaded { key: r.key, generation: r.generation, look }).is_err() {
            break;
        }
    }
}

fn load(source: &mut ExtractedFolder, items: &Items, r: &Request, sets: &mut BTreeMap<String, Arc<ActorSet>>, units: &mut BTreeSet<String>) -> Result<Look, String> {
    let (class, gfx, colors, worn) = &r.want;
    let class = super::specs::class(class)?;
    let mut heroes = super::specs::heroes(source, items, &[(r.key.clone(), class, *gfx, *colors, worn)])?;
    let hero = heroes.pop().ok_or("no hero")?;
    let (key, set, new_set) = late_set(source, &hero, sets)?;
    let mut loaded = vec![];
    let mut rigs = vec![];
    let mut new_units = BTreeSet::new();
    for item in &hero.items {
        let skin = super::fe_skin_key(&item.unit, hero.class_id, &hero.family, item.slot);
        if units.contains(&item.unit) || units.contains(&skin) || new_units.contains(&item.unit) || new_units.contains(&skin) {
            continue;
        }
        if let Some((unit_key, models, n, item_rigs)) = super::load_item(source, &hero, item)? {
            if new_units.insert(unit_key.clone()) {
                loaded.push((unit_key.clone(), models, n));
                if let Some(r) = item_rigs {
                    rigs.push((unit_key, r));
                }
            }
        }
    }
    if new_set {
        sets.insert(key.clone(), set.clone());
    }
    units.extend(new_units);
    Ok(Look { key, set, new_set, hero, items: loaded, rigs })
}

/// The key of a late look's set. A seeded look shares the look key of `base` but holds only the
/// clips of the stages it was loaded for: the create stage's Sorceress (lit parts, the create staff) has the same key
/// as a new realm character with no items (all appearance bytes 0xFF), but not the select stage's neutral clip
/// (`hth_townneutral`). Such a late look takes a copy of the seeded set with its clip added, under its own key, so
/// the seeded look keeps its own clip list and the stage slot gets its own look.
fn late_key(base: &str, seeded_has_clip: Option<bool>, clip: &str) -> String {
    match seeded_has_clip {
        Some(false) => format!("{base} +{clip}"),
        _ => base.to_string(),
    }
}

/// The set of a late look (key, set, loaded for this look): the seeded or earlier set with the hero's clip, the
/// seeded set widened by the clip ([`late_key`]), or a new set. A clip the install lacks is an error.
fn late_set(source: &mut ExtractedFolder, hero: &FrontendHero, sets: &BTreeMap<String, Arc<ActorSet>>) -> Result<(String, Arc<ActorSet>, bool), String> {
    let base = super::look_key(hero);
    let seeded = sets.get(&base);
    let key = late_key(&base, seeded.map(|s| s.has_clip(&hero.clip)), &hero.clip);
    if let Some(s) = sets.get(&key) {
        return Ok((key, s.clone(), false));
    }
    let set = match seeded {
        Some(s) => {
            let (wide, missing) = s.with_clips(source, &[hero.clip.as_str()]).map_err(|e| format!("{key}: {e}"))?;
            if let Some(e) = missing.get(&hero.clip) {
                return Err(format!("{key}: clip {}: {e}", hero.clip));
            }
            println!("realm late look {base}: the shared set lacks {}; widened copy {key}", hero.clip);
            wide
        }
        None => super::load_set(source, hero, &[hero.clip.as_str()]).map_err(|e| format!("{key}: {e}"))?,
    };
    if !set.has_clip(&hero.clip) {
        return Err(format!("{key}: clip {} not loaded", hero.clip));
    }
    Ok((key, Arc::new(set), true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Place = (2, [1., 0., 3.], 45.);

    fn idle() -> Members {
        Members { worker: None, tx: None, rx: None, views: BTreeMap::new(), generation: 0 }
    }

    fn look(class: &str, b: u8) -> Option<Want> {
        Some((class.to_string(), [b; 11], [0xFF; 11], vec![]))
    }

    #[test]
    fn a_key_shows_its_wanted_look_only() {
        let mut m = idle();
        m.want("lobby1", look("Amazon", 1), AT);
        assert_eq!(m.ready("lobby1"), None, "loading: nothing shown");
        assert_eq!(m.place("lobby1"), Some(AT));
        m.shown("lobby1", 4);
        assert_eq!(m.ready("lobby1"), Some(4));
        // another member on view 1: the old figurine is not shown while the new look loads
        m.want("lobby1", look("Paladin", 2), AT);
        assert_eq!(m.ready("lobby1"), None);
        assert_eq!(m.slot("lobby1"), Some(4), "the slot is kept for the new look");
        // back to the shown look before the new one arrived: shown again, no request
        m.want("lobby1", look("Amazon", 1), AT);
        assert_eq!(m.ready("lobby1"), Some(4));
        // nobody on the view
        m.want("lobby1", None, AT);
        assert_eq!(m.ready("lobby1"), None);
        // a refused look leaves the key empty
        m.want("select-kara", look("Druid", 3), AT);
        m.refused("select-kara");
        assert_eq!(m.ready("select-kara"), None);
    }

    #[test]
    fn an_older_generation_cannot_install_an_actor() {
        let (done, rx) = mpsc::channel();
        let mut m = Members { worker: None, tx: None, rx: Some(rx), views: BTreeMap::new(), generation: 0 };
        m.want("lobby3", look("Sorceress", 1), AT);
        let first = m.views["lobby3"].generation;
        m.want("lobby3", look("Necromancer", 2), AT);
        let second = m.views["lobby3"].generation;
        for generation in [first, second] {
            done.send(Loaded { key: "lobby3".into(), generation, look: Err("test".into()) }).unwrap();
        }
        let got = m.poll();
        assert_eq!(got.len(), 2, "both results can transfer shared assets");
        assert!(!m.is_current(&got[0]));
        assert!(m.is_current(&got[1]));
    }

    #[test]
    fn confirmed_worn_same_header_rejects_stale_loads_and_restores_shown_look() {
        let mut m = idle();
        let wanted = |code: &str| {
            let mut gfx = [0xff; 11];
            gfx[5] = 0x35;
            let worn = if code.is_empty() { vec![] } else { vec![(code.to_owned(), "rarm".into())] };
            Some(("Sorceress".to_owned(), gfx, [0xff; 11], worn))
        };
        for key in ["select-1-hero", "lobby0"] {
            m.want(key, wanted("oba"), AT);
            m.shown(key, 2);
            m.want(key, wanted("ob4"), AT);
            let stale = Loaded { key: key.into(), generation: m.views[key].generation, look: Err("test".into()) };
            assert_eq!(m.ready(key), None);
            m.want(key, wanted("oba"), AT);
            assert!(!m.is_current(&stale));
            assert_eq!(m.ready(key), Some(2));
            m.want(key, wanted(""), AT);
            assert_eq!(m.ready(key), None, "lost evidence invalidates the shown unit");
        }
    }

    #[test]
    fn installed_warlock_select_sword_follows_the_floating_pose() {
        use d2r_animation::multiply;
        let mut source = ExtractedFolder::new(d2r_assets::gamefiles::require().mirror()).unwrap();
        let items = Items::load(&mut source).unwrap();
        let worn = vec![("flc".to_owned(), "rarm".to_owned())];
        let gfx = items.worn_components(&worn).unwrap();
        let request = Request {
            key: "select-1-warlock".into(),
            generation: 1,
            want: ("Warlock".into(), gfx, [0xff; 11], worn),
        };
        let look = load(&mut source, &items, &request, &mut BTreeMap::new(), &mut BTreeSet::new()).unwrap();
        let hero = &look.hero;
        assert_eq!(hero.family, "1hs");
        assert!(hero.selected.is_none());
        let sword = hero.items.iter().find(|i| i.slot == 5).unwrap();
        assert_eq!(sword.unit, items.unit_path("flc").unwrap());
        assert!(!look.items.is_empty());
        let set = &look.set;
        let hand = set.bone_index("R_Wrist_END").unwrap();
        let socket = set.bone_index(sword.socket).unwrap();
        let world = crate::map_actor::actor_world(set.root_rotation, 0., [0.; 3]).unwrap();
        let duration = set.duration(&hero.clip).unwrap();
        for fraction in [0., 0.25, 0.5, 0.75] {
            let pose = set.pose_matrices(&hero.clip, duration * fraction).unwrap();
            let palm = multiply(&pose.world[hand], &world);
            let grip = multiply(&multiply(&sword.local, &pose.world[socket]), &world);
            assert!(grip[13] > palm[13], "{} at {fraction}: grip {:?}, hand {:?}",
                hero.clip, &grip[12..15], &palm[12..15]);
        }
    }

    #[test]
    fn installed_confirmed_worn_late_select_and_portrait() {
        let root = d2r_assets::gamefiles::require().mirror();
        let mut source = ExtractedFolder::new(root).unwrap();
        let items = Items::load(&mut source).unwrap();
        let mut sets = BTreeMap::new();
        let mut units = BTreeSet::new();
        for (class, code, body, slot, stage) in [
            ("Sorceress", "oba", "rarm", 5, 1),
            ("Sorceress", "oba", "rarm", 5, 2),
            ("Druid", "dra", "head", 0, 1),
            ("Paladin", "pa9", "larm", 7, 1),
        ] {
            let worn = vec![(code.to_string(), body.to_string())];
            let mut equipment = worn.clone();
            if slot != 5 { equipment.push(("fla".into(), "rarm".into())); }
            let gfx = items.worn_components(&equipment).unwrap();
            let colors = [0xff; 11];
            let own = items.unit_path(code).unwrap();
            let base = items.unit_path(items.component_code(gfx[slot]).unwrap().unwrap()).unwrap();
            assert_ne!(own, base);
            for key in [format!("select-{stage}-test"), "lobby0".to_string()] {
                for (evidence, expected) in [(worn.clone(), &own), (vec![], &base), (worn.clone(), &own)] {
                    let r = Request { key: key.clone(), generation: 1, want: (class.into(), gfx, colors, evidence) };
                    let look = load(&mut source, &items, &r, &mut sets, &mut units).unwrap();
                    let item = look.hero.items.iter().find(|i| i.slot == slot as u32).unwrap();
                    assert_eq!(&item.unit, expected);
                    assert!(units.contains(expected) || units.contains(&super::super::fe_skin_key(
                        expected, look.hero.class_id, &look.hero.family, item.slot,
                    )));
                }
            }
        }
    }

    #[test]
    fn a_seeded_set_without_the_clip_is_widened_under_its_own_key() {
        assert_eq!(late_key("k", None, "hth_townneutral"), "k", "no seeded look: a new set under the look key");
        assert_eq!(late_key("k", Some(true), "hth_townneutral"), "k", "the seeded set holds the clip: shared");
        assert_eq!(late_key("k", Some(false), "hth_townneutral"), "k +hth_townneutral");
    }

    /// A default Sorceress loaded after character creation shares the create stage's look key.
    /// Selection needs an extra town clip. The first request widens a copy of the create set,
    /// and the second reuses that copy without changing the original.
    #[test]
    fn installed_late_sorceress_after_create_holds_its_clip() {
        let _ = d2r_assets::gamefiles::require();
        let root = std::env::var("D2R_ROOT").map(PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let (stages, _) = super::super::specs::stage_specs(&root, false, true, None).expect("create stage");
        let create = stages.iter().find(|s| s.name == "create").expect("create stage");
        let sorc = &create.heroes.iter().find(|h| h.hero.class_id == 1).expect("create Sorceress").hero;
        let mut clips = vec![sorc.clip.clone()];
        if let Some(c) = &sorc.selected {
            clips.extend([c.intro.clone(), c.selected.clone(), c.outro.clone()]);
        }
        let mut source = ExtractedFolder::new(root.join(".local/extracted")).expect("source");
        let list: Vec<&str> = clips.iter().map(String::as_str).collect();
        let seeded = Arc::new(super::super::load_set(&mut source, sorc, &list).expect("create set"));
        let items = Items::load(&mut source).expect("items");
        let mut sets = BTreeMap::from([(super::super::look_key(sorc), seeded.clone())]);
        let mut units = BTreeSet::new();
        let r = Request { key: "select-1".into(), generation: 1, want: ("Sorceress".into(), [0xFF; 11], [0xFF; 11], vec![]) };
        let look = load(&mut source, &items, &r, &mut sets, &mut units).expect("late look");
        let base = super::super::look_key(&look.hero);
        assert_eq!(base, super::super::look_key(sorc), "the 0xFF select Sorceress shares the create Sorceress's look key");
        assert!(!seeded.has_clip(&look.hero.clip), "the create set lacks the select clip {}", look.hero.clip);
        assert_eq!(look.hero.clip, "hth_townneutral");
        assert_eq!(look.key, format!("{base} +hth_townneutral"));
        assert!(look.new_set && look.set.has_clip("hth_townneutral"));
        assert!(clips.iter().all(|c| look.set.has_clip(c)), "the widened copy keeps the create clips");
        assert!(sets.contains_key(&look.key) && Arc::ptr_eq(&sets[&base], &seeded), "the seeded look keeps its set");
        // A second late Sorceress of the same look shares the widened copy.
        let r2 = Request { key: "select-2".into(), generation: 2, want: ("Sorceress".into(), [0xFF; 11], [0xFF; 11], vec![]) };
        let again = load(&mut source, &items, &r2, &mut sets, &mut units).expect("second late look");
        assert!(!again.new_set && Arc::ptr_eq(&again.set, &look.set) && again.key == look.key);
        crate::map_actor::PlayerActor::new_shared(look.set.clone(), &look.hero.clip, &look.hero.clip).expect("an actor on the widened set");
    }
}
