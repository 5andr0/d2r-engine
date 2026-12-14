//! Selection and mounting of installed equipment on the active hero rig.

use super::{attachment_for_class, default_transforms, Avatars, Held, HeldItem, ItemRig, EquipmentLayer, ShieldLayer, SORCERESS_CLASS, SORCERESS_ENTITY};
use crate::classes::{hero_classes, HeroClass};
use crate::map_actor::PlayerActor;
use d2r_assets::source::{AssetSource, ExtractedFolder};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Installed item codes for the selected hero skill and its animation binding family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroEquipment {
    pub main_hand: Option<String>,
    pub off_hand: Option<String>,
    pub family: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountedWeaponStats {
    pub code: String,
    pub item_type: String,
    pub family: String,
    pub damage: [i32; 2],
    pub str_bonus: i32,
    pub dex_bonus: i32,
    pub range_adder: i32,
}

impl MountedWeaponStats {
    pub(crate) fn from_row(row: &BTreeMap<String, String>, family: &str) -> Option<Self> {
        let number = |key: &str| row.get(key).and_then(|s| if s.is_empty() {Some(0)} else {s.parse().ok()});
        Some(Self {
            code: row.get("code")?.clone(), item_type: row.get("type")?.clone(), family: family.to_owned(),
            damage: [number("mindam")?, number("maxdam")?],
            str_bonus: number("StrBonus")?, dex_bonus: number("DexBonus")?, range_adder: number("rangeadder")?,
        })
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub class: String,
    pub equipment: Option<HeroEquipment>,
    pub generation: u64,
    pub ready: bool,
    main_stats: Option<MountedWeaponStats>,
}

pub(super) static SELECTION: Mutex<Selection> = Mutex::new(Selection {
    class: String::new(),
    equipment: None,
    generation: 0,
    ready: false,
    main_stats: None,
});

pub fn request_hero_equipment(class: &str, equipment: Option<&HeroEquipment>) {
    let mut selection = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
    if selection.class != class || selection.equipment.as_ref() != equipment {
        selection.class = class.to_owned();
        selection.equipment = equipment.cloned();
        selection.generation += 1;
        selection.ready = false;
        selection.main_stats = None;
    }
}

pub fn hero_equipment_ready(class: &str, equipment: &HeroEquipment) -> bool {
    let selection = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
    selection.ready && selection.class == class && selection.equipment.as_ref() == Some(equipment)
}

/// Only the exact equipped selection that has reached the draw pass may supply attack stats.
pub fn ready_main_hand(class: &str, equipment: &HeroEquipment) -> Option<MountedWeaponStats> {
    let selection = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
    if !selection.ready || selection.class != class || selection.equipment.as_ref() != Some(equipment) { return None; }
    selection.main_stats.clone()
}

struct BodySource {
    defaults: BTreeMap<u32, [f32; 16]>,
    states: Value,
    shield: Option<ShieldLayer>,
}

impl BodySource {
    fn load(src: &mut dyn AssetSource, class: &HeroClass, state_path: &str) -> Result<Self, String> {
        let read_json = |src: &mut dyn AssetSource, path: &str| -> Result<Value, String> {
            serde_json::from_slice(src.read(path).map_err(|e| e.to_string())?.bytes()).map_err(|e| format!("{path}: {e}"))
        };
        let bytes = src.read(&class.entity()).map_err(|e| e.to_string())?;
        let defaults = default_transforms(bytes.bytes())?;
        let entity: Value = serde_json::from_slice(bytes.bytes()).map_err(|e| e.to_string())?;
        let states = read_json(src, state_path)?;
        let has_layer = entity["entities"].as_array().into_iter().flatten()
            .flat_map(|e| e["components"].as_array().into_iter().flatten())
            .filter(|c| c["type"] == "EquipmentAnimationLayersComponent")
            .flat_map(|c| c["equipmentLayers"].as_array().into_iter().flatten())
            .any(|layer| layer["layerName"] == "ShieldEquipLayer");
        let shield = if has_layer {
            Some(ShieldLayer::from_source(&entity, &states, &read_json(src, &class.timelines())?)?)
        } else { None };
        Ok(Self { defaults, states, shield })
    }
}

#[derive(Clone)]
pub(super) struct Mount {
    pub socket: usize,
    pub local: [f32; 16],
}

#[derive(Default)]
pub(super) struct ActiveHero {
    pub holy_shield: crate::classfx::holy_shield::visual::ShieldPart,
    classes: BTreeMap<String, (u32, HeroClass)>,
    sources: BTreeMap<String, Arc<BodySource>>,
    pub generation: u64,
    pub entity: String,
    pub mounts: BTreeMap<String, Vec<Mount>>,
    pub prepared: bool,
    pub drawn: bool,
    last_pose: Option<(String, bool)>,
    source: Option<Arc<BodySource>>,
}

impl ActiveHero {
    pub fn visible_mounts(&self) -> impl Iterator<Item = &str> {
        self.mounts.keys().map(String::as_str).filter(|code| !self.holy_shield.replaces(code))
    }
    pub fn new(src: &mut dyn AssetSource) -> Self {
        let classes = hero_classes(src).unwrap_or_else(|e| { println!("906 weaponcast hero class lookup unavailable: {e}"); vec![] }).into_iter().enumerate()
            .map(|(i, c)| (c.code.clone(), (i as u32, c))).collect();
        Self { classes, ..Default::default() }
    }

    pub fn is_player(&self) -> bool {
        self.entity.starts_with("data/hd/character/player/")
    }

    pub fn matches(&self, entity: &str) -> bool {
        self.prepared && self.entity == entity && self.generation == SELECTION.lock().unwrap_or_else(|e| e.into_inner()).generation
    }

    pub fn states(&self) -> Option<&Value> {
        self.source.as_ref().map(|source| &source.states)
    }

    pub fn note_pose(&mut self, clip: &str, moving_cast: bool, instances: usize) {
        if self.last_pose.as_ref().is_none_or(|(last, moving)| last != clip || *moving != moving_cast) {
            println!("906 weaponcast hero staged {} generation {} clip {clip} moving_cast {moving_cast} item_instances {instances}", self.entity, self.generation);
            self.last_pose = Some((clip.to_owned(), moving_cast));
        }
    }

    pub fn publish(&self, drawn: bool) {
        let mut selection = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
        if selection.generation == self.generation && selection.equipment.is_some() {
            if drawn && !selection.ready {
                println!("906 weaponcast hero drawn {} {:?} generation {}", selection.class, selection.equipment, self.generation);
            }
            selection.ready = drawn;
        }
    }
}

impl HeldItem {
    fn switch_rig(&mut self, src: &mut dyn AssetSource, id: u32) -> Result<(), String> {
        if self.rig_player == id || self.rigs.is_empty() { return Ok(()); }
        let next = match self.other_rigs.remove(&id) {
            Some(rigs) => rigs,
            None => {
                let class = self.row.class.ok_or("articulated item has no weapon class")?;
                let mut next = Vec::new();
                for rig in &self.rigs {
                    let graph = ItemRig::player_state_machine(&self.row.unit, &self.unit, self.row.component, id)?;
                    next.push(ItemRig::from_graph(src, &rig.model, rig.skeleton.clone(), rig.meshes.clone(), class, &graph)?);
                }
                next
            }
        };
        self.other_rigs.insert(self.rig_player, std::mem::replace(&mut self.rigs, next));
        self.rig_player = id;
        Ok(())
    }
}

impl Held {
    pub(super) fn sync_hero(&mut self, avatars: &mut Avatars) {
        let actor = avatars.active_actor_mut();
        let entity = &actor.set().entity;
        let (generation, class, equipment) = {
            let s = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
            if self.hero.generation == s.generation && self.hero.entity == *entity { return; }
            (s.generation, s.class.clone(), s.equipment.clone())
        };
        let returning = !self.hero.entity.is_empty() && self.hero.entity != SORCERESS_ENTITY;
        if !self.hero.mounts.is_empty() {
            println!("906 weaponcast hero retired {} generation {} items {:?}", self.hero.entity, self.hero.generation, self.hero.mounts.keys());
        }
        self.hero.last_pose = None;
        self.hero.generation = generation;
        self.hero.entity.clone_from(entity);
        self.hero.mounts.clear();
        self.hero.source = None;
        self.hero.prepared = false;
        self.hero.drawn = false;
        self.hero.publish(false);
        if entity == SORCERESS_ENTITY {
            if returning {
                let (_, right, shield) = self.set_at(self.current);
                for code in [right.as_deref(), shield.as_deref()].into_iter().flatten() {
                    if let Err(e) = self.restore_manual_item(code) {
                        self.loaded.insert(code.to_owned(), Err(e));
                    }
                }
            }
            return;
        }
        actor.equipment_layer = None;
        let Some((id, hero)) = self.hero.classes.get(&class) else { return };
        if hero.entity() != actor.set().entity { return; }
        let Some(equipment) = equipment else { return };
        let (id, hero) = (*id, hero.clone());
        let outcome = self.prepare_hero(actor, id, &hero, &equipment);
        match outcome {
            Ok(()) => {
                self.hero.prepared = true;
                let stats = equipment.main_hand.as_ref().and_then(|code| {
                    let row = self.weapons.iter().find(|r| r.get("code") == Some(code))?;
                    MountedWeaponStats::from_row(row, &equipment.family)
                });
                let mut selection = SELECTION.lock().unwrap_or_else(|e| e.into_inner());
                if selection.generation == self.hero.generation { selection.main_stats = stats; }
            }
            Err(e) => {
                self.hero.mounts.clear();
                actor.equipment_layer = None;
                println!("906 weaponcast hero {class} {equipment:?} WITHHELD ({e})");
            }
        }
    }

    fn prepare_hero(&mut self, actor: &mut PlayerActor, id: u32, class: &HeroClass, equipment: &HeroEquipment) -> Result<(), String> {
        if equipment.main_hand.is_none() && equipment.off_hand.is_none() { return Ok(()); }
        let mut src = ExtractedFolder::new(self.root.join(".local/extracted")).map_err(|e| e.to_string())?;
        let source = match self.hero.sources.get(&class.code) {
            Some(source) => source.clone(),
            None => {
                let source = Arc::new(BodySource::load(&mut src, class, &actor.set().state_machine)?);
                self.hero.sources.insert(class.code.clone(), source.clone());
                source
            }
        };
        self.hero.source = Some(source.clone());
        for (offhand, code) in [(false, &equipment.main_hand), (true, &equipment.off_hand)] {
            let Some(code) = code else { continue };
            if !self.loaded.get(code).is_some_and(Result::is_ok) {
                let item = self.load_item_for(code, id, &source.defaults)?;
                self.loaded.insert(code.clone(), Ok(item));
            }
            let item = self.loaded.get_mut(code).and_then(|r| r.as_mut().ok()).ok_or("missing loaded item")?;
            item.switch_rig(&mut src, id)?;
            for rig in &mut item.rigs { rig.reset_fade(); }
            let (slot, socket) = if offhand && item.row.component == 5 {
                (6, "L_weapon_attach")
            } else { (item.row.component, item.row.socket) };
            let (local, placement) = attachment_for_class(&source.defaults, &item.unit, slot, id)?;
            let index = actor.set().bone_index(socket).ok_or_else(|| format!("{} lacks socket {socket}", class.name))?;
            self.hero.mounts.entry(code.clone()).or_default().push(Mount { socket: index, local });
            if let Some((name, weight)) = item.layer_enable.as_ref().filter(|_| super::layer_enabled()) {
                if let Some(layer) = source.shield.as_ref().filter(|layer| layer.layer == *name) {
                    let clip = layer.clips.get(&equipment.family).ok_or_else(|| format!("{} lacks {} binding for {}", name, equipment.family, class.name))?;
                    let duration = actor.set().duration(clip).map_err(|e| e.to_string())?;
                    actor.equipment_layer = Some(EquipmentLayer::new(clip, duration, *weight, Arc::new(layer.events.clone())));
                }
            }
            println!("906 weaponcast hero mount {} {code} {} slot {slot} {socket} bone {index} {placement} models {:?}", class.code, equipment.family, item.paths);
        }
        Ok(())
    }

    pub(super) fn restore_manual_item(&mut self, code: &str) -> Result<(), String> {
        let Some(Ok(item)) = self.loaded.get_mut(code) else { return Ok(()) };
        let mut src = ExtractedFolder::new(self.root.join(".local/extracted")).map_err(|e| e.to_string())?;
        item.switch_rig(&mut src, SORCERESS_CLASS)?;
        item.local = attachment_for_class(&self.defaults, &item.unit, item.row.component, SORCERESS_CLASS)?.0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_actor::ActorSet;
    use crate::weaponcast::WeaponClass;

    #[test]
    fn retired_draw_cannot_acknowledge_a_new_selection() {
        let _guard = crate::weaponcast::class_test_lock();
        let bow = HeroEquipment { main_hand: Some("sbw".into()), off_hand: None, family: "bow".into() };
        request_hero_equipment("ama", Some(&bow));
        let mount = ActiveHero { generation: SELECTION.lock().unwrap().generation, ..Default::default() };
        assert!(!hero_equipment_ready("ama", &bow));
        mount.publish(true);
        request_hero_equipment("ama", Some(&bow));
        assert!(hero_equipment_ready("ama", &bow));
        request_hero_equipment("pal", None);
        request_hero_equipment("ama", Some(&bow));
        mount.publish(true);
        assert!(!hero_equipment_ready("ama", &bow));
        request_hero_equipment("sor", None);
    }

    #[test]
    #[ignore = "loads installed hero rigs, equipment and animations (D2R_GAME_FILES)"]
    fn installed_hero_equipment_mounts_and_reuses_items() {
        let mut src = super::super::tests::source();
        let mut held = Held::load(d2r_assets::gamefiles::require().mirror()).unwrap();
        let cases = [
            ("ama", "bow", "sbw", None, "bow_neutral", "bow_run", "bow_attack1"),
            ("ama", "1ht", "jav", None, "1ht_neutral", "1ht_run", "1ht_throw"),
            ("ama", "2ht", "spr", None, "2ht_neutral", "2ht_run", "2ht_attack1"),
            ("pal", "1hs", "ssd", Some("buc"), "1hs_neutral", "1hs_run", "1hs_shield_additive"),
            ("nec", "1ht", "dgr", None, "1ht_neutral", "1ht_run", "1ht_attack1"),
        ];
        let mut actors = BTreeMap::new();
        for (code, family, main, off, idle, run, extra) in cases {
            let (id, class) = held.hero.classes[code].clone();
            let actor = actors.entry(code).or_insert_with(|| {
                let clips: Vec<_> = cases.iter().filter(|case| case.0 == code)
                    .flat_map(|case| [case.4, case.5, case.6]).collect();
                let set = ActorSet::load(&mut src, &class.entity(), "lit", &clips, 0).unwrap();
                PlayerActor::new(set, idle, run).unwrap()
            });
            let equipment = HeroEquipment { main_hand: Some(main.into()), off_hand: off.map(String::from), family: family.into() };
            held.hero.mounts.clear();
            held.prepare_hero(actor, id, &class, &equipment).unwrap();
            let source_assets = held.loaded.len();
            let item_ptr = held.loaded[main].as_ref().unwrap().unit.clone();
            held.hero.mounts.clear();
            held.prepare_hero(actor, id, &class, &equipment).unwrap();
            assert_eq!(held.loaded.len(), source_assets);
            assert!(Arc::ptr_eq(&item_ptr, &held.loaded[main].as_ref().unwrap().unit));
            assert_eq!(held.hero.mounts.len(), 1 + usize::from(off.is_some()));
            for (item, socket, scale) in match main {
                "sbw" => vec![("sbw", "L_weapon_attach", 1.0)],
                "jav" => vec![("jav", "R_weapon_attach", 1.05)],
                "spr" => vec![("spr", "R_weapon_attach", 0.95)],
                "dgr" => {
                    let row = held.weapons.iter().find(|r| r.get("code").is_some_and(|c| c == main)).unwrap();
                    let stats = MountedWeaponStats::from_row(row, family).unwrap();
                    assert_eq!((stats.item_type.as_str(), stats.damage, stats.str_bonus, stats.dex_bonus, stats.range_adder), ("knif", [1,4],75,75,0));
                    let mount = &held.hero.mounts["dgr"][0];
                    assert!((mount.local[0] - 0.97).abs() < 1e-5 && (mount.local[10] - 1.02).abs() < 1e-5);
                    let set = actor.set();
                    for clip in [idle, run, extra] {
                        let t = set.duration(clip).unwrap() * 0.5;
                        assert!(set.pose_matrices(clip,t).unwrap().world[mount.socket].iter().all(|n| n.is_finite()));
                    }
                    vec![("dgr", "R_weapon_attach", 1.02)]
                }
                "ssd" => vec![("ssd", "R_weapon_attach", 1.0), ("buc", "shield_attach", 1.1)],
                _ => unreachable!(),
            } {
                let mount = &held.hero.mounts[item][0];
                assert_eq!(Some(mount.socket), actor.set().bone_index(socket));
                assert!((mount.local[5] - scale).abs() < 1e-5);
                if item == "buc" {
                    assert_eq!(mount.local[14], -0.08);
                    assert!(mount.local[2] > 0.13 && mount.local[8] < -0.13);
                    assert_eq!(actor.equipment_layer.as_ref().unwrap().clip, "1hs_shield_additive");
                }
            }
            if main == "sbw" {
                let rig = &held.loaded[main].as_ref().unwrap().rigs[0];
                assert!(rig.state_machine.ends_with("short_bow_amazon_state_machine.json"));
                for (state, body_clip, expected) in [(1,idle,"bow_neutral_short_bow"), (3,run,"bow_neutral_short_bow"),
                        (7,extra,"bow_attack1_short_bow"), (8,extra,"bow_attack2_short_bow"), (44,extra,"bow_attack1_short_bow")] {
                    let (clip, t, _, _) = rig.active_item_clip(held.hero.states().unwrap(), WeaponClass::Bow, Some(state), body_clip, 0.2).unwrap();
                    assert_eq!(clip, expected);
                    assert!(!rig.rows(&clip, t).unwrap().is_empty());
                }
            }
        }
        let geometry = held.loaded["sbw"].as_ref().unwrap().rigs[0].meshes.clone();
        held.restore_manual_item("sbw").unwrap();
        let bow = held.loaded.get_mut("sbw").unwrap().as_mut().unwrap();
        assert!(bow.rigs[0].state_machine.ends_with("short_bow_sorceress_state_machine.json"));
        bow.switch_rig(&mut src, 0).unwrap();
        assert!(bow.rigs[0].state_machine.ends_with("short_bow_amazon_state_machine.json"));
        assert!(Arc::ptr_eq(&geometry, &bow.rigs[0].meshes));
    }
}
