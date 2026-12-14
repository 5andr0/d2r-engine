//! Original Warlock held-item animation graphs. A body state selects an item
//! state, never a hit, a number of copies, or a transition to the next step.

use super::{ItemRig, WeaponClass};
use d2r_assets::source::AssetSource;
use serde_json::Value;

pub(super) const SKILL: u32 = 392;
const LABELS: [&str; 2] = ["SKILL_MIRRORED_BLADES", "SKILL_MIRRORED_BLADES_2"];

fn step(state: &Value) -> Option<usize> {
    let n = usize::try_from(state["stepIndex"].as_u64()?).ok()?;
    (state["skillIndex"] == SKILL && state["_name"] == *LABELS.get(n)?).then_some(n)
}

// Item state IDs are local to the item graph. Cache only unique, explicit
// bindings of the rig's family, including when its ordinary graph has no A2.
pub(super) struct Steps {
    family: WeaponClass,
    ids: [Option<i64>; 2],
    pub(super) attachment: bool,
}

impl Steps {
    pub(super) fn read(graph: &Value, family: WeaponClass) -> Self {
        let states = graph["states"].as_array().map(Vec::as_slice).unwrap_or_default();
        let ids = std::array::from_fn(|n| {
            let mut rows = states
                .iter()
                .filter(|s| s["skillIndex"] == SKILL && s["stepIndex"].as_u64() == Some(n as u64));
            let row = rows.next()?;
            if rows.next().is_some() || step(row) != Some(n) {
                return None;
            }
            let [clip] = row["animationBindings"][family.token()].as_array()?.as_slice() else {
                return None;
            };
            let id = row["stateId"].as_i64()?;
            (!clip.as_str()?.is_empty() && states.iter().filter(|s| s["stateId"] == id).count() == 1).then_some(id)
        });
        Self {
            family,
            ids,
            attachment: false,
        }
    }

    pub(super) fn resolve(&self, body: &Value, family: WeaponClass, playing: &str) -> Option<&i64> {
        if self.family != family || playing.is_empty() {
            return None;
        }
        // Some families bind both variants in step zero. A clip suffix cannot determine the step.
        let variants = body["animationBindings"][family.token()].as_array()?;
        if !variants.iter().any(|clip| clip == playing) {
            return None;
        }
        self.ids[step(body)?].as_ref()
    }
}

fn attachment_machine(unit: &Value, parameter: u32) -> Option<&str> {
    if !(1..=4).contains(&parameter) {
        return None;
    }
    let mut rows = unit["entities"]
        .as_array()?
        .iter()
        .flat_map(|entity| entity["components"].as_array().into_iter().flatten())
        .filter(|c| c["type"] == "PlayerAttachedItemAnimationComponent")
        .flat_map(|c| c["stateMachineTable"].as_array().into_iter().flatten())
        .filter(|r| r["playerClass"] == 7 && r["attachLocation"] == 13 && r["attachLocationParam"] == parameter);
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    row["stateMachineFilename"].as_str().filter(|s| !s.is_empty())
}

impl ItemRig {
    /// Resolve an explicitly identified mirror on this equipped Warlock item.
    /// The caller supplies its original item unit and attachment parameter.
    /// Neither a cast nor a timeline's mirrorNum is an attachment assignment.
    pub fn mirrored_blades_rig(
        &self,
        source: &mut dyn AssetSource,
        unit: &[u8],
        parameter: u32,
    ) -> Result<Self, String> {
        let root: Value = serde_json::from_slice(unit).map_err(|e| e.to_string())?;
        let family = self.mirrored_steps.family;
        let parent = Self::player_state_machine(&self.model, unit, 5, 7)?;
        if parent != self.state_machine {
            return Err("Mirrored Blades requires the equipped Warlock main-hand rig".into());
        }
        let graph = attachment_machine(&root, parameter)
            .ok_or_else(|| format!("no unique Mirrored Blades attachment for parameter {parameter}"))?;
        let mut rig = Self::from_graph(
            source,
            &self.model,
            self.skeleton.clone(),
            self.meshes.clone(),
            family,
            graph,
        )?;
        if !rig
            .mirrored_steps
            .ids
            .iter()
            .flatten()
            .any(|id| rig.by_state.contains_key(id))
        {
            return Err(format!(
                "{graph}: no bound Mirrored Blades state for {}",
                family.token()
            ));
        }
        rig.mirrored_steps.attachment = true;
        Ok(rig)
    }
}

#[cfg(all(test, feature = "map-viewer"))]
mod attack_roles;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn installed(path: &str) -> Value {
        serde_json::from_slice(&d2r_assets::gamefiles::require().read(path).unwrap()).unwrap()
    }

    fn body_graph() -> Value {
        installed("data/hd/character/player/warlock/warlock_state_machine.json")
    }

    fn body(graph: &Value, n: u64) -> &Value {
        graph["states"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["skillIndex"] == SKILL && s["stepIndex"] == n)
            .unwrap()
    }

    #[test]
    fn installed_steps_do_not_supply_hit_or_transition_events() {
        let hero = body_graph();
        let timelines = installed("data/hd/character/player/warlock/animation/combined.timelines");
        let (mut clips, mut properties, mut releases) = (0, 0, 0);
        for n in 0..=1 {
            let state = body(&hero, n);
            assert_eq!(step(state), Some(n as usize));
            assert_eq!(state["enableVfxAttributes"], false);
            assert_eq!(state["loopCount"], 1);
            for (family, variants) in state["animationBindings"].as_object().unwrap() {
                for clip in variants.as_array().unwrap() {
                    let name = clip.as_str().unwrap();
                    clips += 1;
                    if n == 1 {
                        assert!(matches!(family.as_str(), "1hs" | "stf" | "2ht"));
                    }
                    let timeline = &timelines["timelines"][name];
                    if timeline.is_null() {
                        assert_eq!(name, "xbw_skill3_A2");
                        continue;
                    }
                    for event in timeline["animationEvents"].as_array().unwrap() {
                        let params = event["eventParams"].as_array().unwrap();
                        let value = |key: &str| &params.iter().find(|p| p["parameterName"] == key).unwrap()["value"];
                        match event["type"].as_str().unwrap() {
                            "AnimateMirroredAttachmentProperty" => {
                                properties += 1;
                                assert_eq!(value("mirrorNum").as_u64(), Some(0));
                                assert_eq!(value("property").as_u64(), Some(0));
                            }
                            "AnimationReleasePoint" => {
                                releases += 1;
                                assert!(matches!(family.as_str(), "bow" | "xbw"));
                                assert_eq!(value("boneName").as_str(), Some("L_weapon_attach"));
                            }
                            other => panic!("review new event {other} on {name}"),
                        }
                    }
                }
            }
        }
        assert_eq!((clips, properties, releases), (14, 23, 3));
        let exit = &body(&hero, 0)["exitEvents"][0];
        assert_eq!(exit["type"], "AnimateMirroredAttachmentProperty");
        assert_eq!(exit["duration"].as_f64(), Some(0.));
        let reset = exit["eventParams"].as_array().unwrap();
        for key in ["startValue", "endValue"] {
            assert_eq!(
                reset.iter().find(|p| p["parameterName"] == key).unwrap()["value"].as_f64(),
                Some(0.)
            );
        }
    }

    #[test]
    fn ambiguous_and_unrelated_attachments_are_withheld() {
        let row =
            json!({"playerClass":7, "attachLocation":13, "attachLocationParam":2, "stateMachineFilename":"second"});
        let table = |rows: Value| {
            json!({"entities":[{"components":[{
                "type":"PlayerAttachedItemAnimationComponent", "stateMachineTable":rows
            }]}]})
        };
        assert_eq!(attachment_machine(&table(json!([row])), 2), Some("second"));
        assert_eq!(attachment_machine(&table(json!([row, row])), 2), None);
        for (field, value) in [("playerClass", 4), ("attachLocation", 0), ("attachLocationParam", 1)] {
            let mut wrong = row.clone();
            wrong[field] = json!(value);
            assert_eq!(attachment_machine(&table(json!([wrong])), 2), None);
        }
        let state = json!({"skillIndex":392, "_name":LABELS[0], "stepIndex":0, "stateId":1, "animationBindings":{"bow":["item"]}});
        let family = WeaponClass::Bow;
        assert_eq!(Steps::read(&json!({"states":[state,state]}), family).ids, [None, None]);
        let mut conflicting = state.clone();
        conflicting["skillIndex"] = json!(391);
        assert_eq!(
            Steps::read(&json!({"states":[state,conflicting]}), family).ids,
            [None, None]
        );
    }

    #[test]
    fn installed_mirror_graphs_require_exact_slot_and_body_step() {
        use WeaponClass::*;
        let hero = body_graph();
        let mut count = 0;
        for (item, family) in [
            ("mace/flail", OneHs),
            ("mace/khalim_flail", OneHs),
            ("mace/super_khalim_flail", OneHs),
            ("spear/razortine", TwoHt),
            ("staff/skullcollector", Stf),
            ("staff/war_staff", Stf),
            ("wand/yew_wand", OneHs),
        ] {
            let unit = installed(&format!("data/hd/items/weapon/{item}.json"));
            for param in 0..=5 {
                let graph = attachment_machine(&unit, param);
                // Skullcollector has three ha filenames under location 0.
                if !(1..=4).contains(&param) || (item == "staff/skullcollector" && param > 1) {
                    assert!(graph.is_none(), "{item} {param}");
                    continue;
                }
                let graph = installed(graph.unwrap());
                let steps = Steps::read(&graph, family);
                for n in 0..=1 {
                    let state = body(&hero, n);
                    let clip = state["animationBindings"][family.token()][0].as_str().unwrap();
                    let id = steps.resolve(state, family, clip).copied();
                    assert!(id.is_some());
                    assert_eq!(id, body(&graph, n)["stateId"].as_i64());
                    assert_eq!(steps.resolve(body(&hero, 1 - n), family, clip), None);
                    assert_eq!(steps.resolve(state, Bow, clip), None);
                }
                count += 1;
            }
        }
        assert_eq!(count, 25);
    }

    #[test]
    fn installed_body_variants_keep_their_item_graph_and_clock() {
        let game = d2r_assets::gamefiles::require();
        let mut src = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
        let hero = body_graph();
        let bow = WeaponClass::Bow;
        let path = "data/hd/items/weapon/bow/short_bow.json";
        let bytes = game.read(path).unwrap();
        let rig = ItemRig::load_for_player(
            &mut src,
            path,
            &bytes,
            "data/hd/items/weapon/bow/short_bow/short_bow_lod0.model",
            bow,
            6,
            7,
        )
        .unwrap()
        .unwrap();
        let state = body(&hero, 0)["stateId"].as_i64();
        for clip in ["bow_skill3_A1", "bow_skill3_A2"] {
            let (item, t, ambiguous, id) = rig.active_item_clip(&hero, bow, state, clip, 0.125).unwrap();
            assert_eq!(item, "bow_attack1_short_bow");
            assert_eq!(t, 0.125);
            assert!(!ambiguous);
            assert_eq!(id, Some(35));
        }
        assert!(rig.active_item_clip(&hero, bow, state, "bow_attack1", 0.).is_none());
        assert!(rig.mirrored_blades_rig(&mut src, &bytes, 1).is_err());
    }

    #[test]
    fn installed_flail_uses_separate_original_mirror_clips_on_shared_meshes() {
        let game = d2r_assets::gamefiles::require();
        let mut src = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
        let hero = body_graph();
        let family = WeaponClass::OneHs;
        let path = "data/hd/items/weapon/mace/flail.json";
        let bytes = game.read(path).unwrap();
        let rig = ItemRig::load_for_player(
            &mut src,
            path,
            &bytes,
            "data/hd/items/weapon/mace/flail/flail_lod0.model",
            family,
            5,
            7,
        )
        .unwrap()
        .unwrap();
        assert_eq!(rig.mirrored_steps.ids, [None, None]);
        for param in 1..=4 {
            let mirror = rig.mirrored_blades_rig(&mut src, &bytes, param).unwrap();
            let unrelated = json!({"states":[{"stateId":1, "skillIndex":-1, "animationBindings":{"1hs":["idle"]}}]});
            assert!(
                mirror
                    .active_item_clip(&unrelated, family, Some(1), "idle", 0.)
                    .is_none()
            );
            assert!(mirror.item_clip(&unrelated, family, "idle", 0.).is_none());
            assert!(Arc::ptr_eq(&rig.meshes, &mirror.meshes));
            assert!(Arc::ptr_eq(&rig.skeleton, &mirror.skeleton));
            for n in 0..=1 {
                let state = body(&hero, n)["stateId"].as_i64();
                let clip = format!("1hs_MirroredBlades_A{}", n + 1);
                assert!(rig.active_item_clip(&hero, family, state, &clip, 0.).is_none());
                let (item, t, _, _) = mirror.active_item_clip(&hero, family, state, &clip, 0.125).unwrap();
                assert_eq!(item, format!("{clip}_working_flail_{param}"));
                assert!(!mirror.rows(&item, t).unwrap().is_empty());
            }
        }
    }
}
