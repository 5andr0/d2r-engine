//! Interaction only. A missing draw is never evidence of a deliberately hidden door.
//! The five supported definitions have one authored part each. Reject a changed
//! part count before any loader can discard missing or disabled parts.

use super::{BTreeMap, M4, ModelInstances, ObjectDefinition, PresetObject, ServerObjects};
use crate::map_actor::ENTRY_HIDDEN;
use crate::map_viewer::{mul, transform};
use crate::object_pick::screen_rect;
use d2r_assets::source::AssetSource;
use d2r_map::generation::object_anim::{Draw, ObjectAnim};

pub type Row = (u64, u16, u8, [f32; 4]);

const DOORS: [(u16, &str, &str); 5] = [
    (15, "DoorWoodenLeft", "data/hd/objects/doors/door_wooden_left.json"),
    (16, "DoorWoodenRight", "data/hd/objects/doors/door_wooden_right.json"),
    (
        23,
        "DoorCourtyardDoubleLeft",
        "data/hd/objects/doors/door_courtyard_double_left.json",
    ),
    (
        24,
        "DoorCourtyardDoubleRight",
        "data/hd/objects/doors/door_courtyard_double_right.json",
    ),
    (64, "DoorWoodenLeft2", "data/hd/objects/doors/door_wooden_left_2.json"),
];

fn verified(text: &str, record: u16, class: &str) -> bool {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let Some(header) = lines.next() else { return false };
    let col = |name| header.split('\t').position(|h| h.trim() == name);
    let (Some(id), Some(name), Some(door), Some(op)) = (col("*ID"), col("Class"), col("IsDoor"), col("OperateFn")) else {
        return false;
    };
    let mut matching = lines.filter(|line| line.split('\t').nth(id).and_then(|v| v.trim().parse::<u16>().ok()) == Some(record));
    let Some(row) = matching.next() else { return false };
    let value = |i| row.split('\t').nth(i).map(str::trim);
    matching.next().is_none() && value(name) == Some(class) && value(door) == Some("1") && value(op) == Some("8")
}

#[derive(Default)]
pub(super) struct Catalog {
    entries: Option<Vec<(u16, &'static str)>>,
}

impl Catalog {
    pub(super) fn prepare(&mut self, source: &mut dyn AssetSource, record: i32) {
        if self.entries.is_some() || !DOORS.iter().any(|d| i32::from(d.0) == record) {
            return;
        }
        let entries = self.entries.insert(Vec::new());
        let Ok(table) = source.read("data/global/excel/objects.txt") else {
            return;
        };
        let text = String::from_utf8_lossy(table.bytes());
        for (rec, class, path) in DOORS {
            if verified(&text, rec, class)
                && let Ok(bytes) = source.read(path)
                && let Ok(def) = ObjectDefinition::parse(path, bytes.bytes())
                && def.hide_all_mesh_when_opened
                && def.parts.len() == 1
                && def.parts[0].visible_layers != Some(0)
            {
                entries.push((rec, path));
            }
        }
    }
}

type Box3 = [[f32; 3]; 2];

/// Resolve mode zero, never the active variant. The base meshes supply the
/// drawable group list and the unchanged rows for rigid/static meshes.
fn neutral(models: &ModelInstances, anim: &ObjectAnim, model: &str, layers: u32) -> Option<Box3> {
    let source = anim.models.get(model)?;
    let pose = anim.pose_at(0, 0.).ok()??;
    let draw = anim.draw(model, &pose).ok()?;
    let local = match &draw {
        Draw::Matrix(m) => *m,
        _ => d2r_animation::identity(),
    };
    if !local.iter().all(|v| v.is_finite()) {
        return None;
    }
    let meshes = models.drawable_meshes_on_layers(models.index(model)?, layers);
    let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    for mesh in meshes {
        let mut matching = source.iter().filter(|m| m.name == mesh.name);
        let original = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        let rows = match &draw {
            Draw::Rows(rows) if original.bind != d2r_map::generation::object_anim::Bind::Static => {
                &rows.iter().find(|r| r.0 == mesh.name)?.1
            }
            _ => &mesh.raw20,
        };
        if rows.len() != mesh.raw20.len() {
            return None;
        }
        let b = d2r_map::caster_bounds::raw20_world_aabb(rows, &local).ok()?;
        for c in 0..3 {
            bounds[0][c] = bounds[0][c].min(b[0][c]);
            bounds[1][c] = bounds[1][c].max(b[1][c]);
        }
    }
    bounds.iter().flatten().all(|v| v.is_finite()).then_some(bounds)
}

#[derive(Clone, Copy)]
struct Hidden {
    key: u64,
    preset: Option<usize>,
    mode: u8,
    record: u16,
    entry: usize,
    part: M4,
    bounds: Box3,
}

/// Cache only model-local geometry across frames. The entry and placement
/// always come from the mask decision for the current (possibly culled) list.
#[derive(Default)]
pub struct Stage {
    neutral: BTreeMap<u16, Option<Box3>>,
    rows: Vec<Hidden>,
}

impl Stage {
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hide(
        &mut self,
        entry: usize,
        key: u64,
        preset: Option<usize>,
        mode: u8,
        part: M4,
        models: &ModelInstances,
        anim: &ObjectAnim,
        model: &str,
        layers: u32,
    ) {
        let Some(&(record, _, _)) = DOORS.iter().find(|d| d.2 == anim.definition) else {
            return;
        };
        if let Some(bounds) = *self.neutral.entry(record).or_insert_with(|| neutral(models, anim, model, layers)) {
            self.rows.push(Hidden {
                key,
                preset,
                mode,
                record,
                entry,
                part,
                bounds,
            });
        }
    }

    /// These definitions have exactly one authored part. Reject any additional
    /// entry for its owner, including a dropped or partially staged instance.
    pub fn confirm<K: Eq>(&mut self, states: &[u8], owners: &[K], owner: impl Fn(u64, Option<usize>) -> Option<K>) {
        self.rows.retain(|row| {
            let Some(expected) = owner(row.key, row.preset) else { return false };
            states.len() == owners.len()
                && states.get(row.entry) == Some(&ENTRY_HIDDEN)
                && owners.get(row.entry) == Some(&expected)
                && owners.iter().filter(|o| **o == expected).count() == 1
        });
    }
}

impl Hidden {
    fn screen(&self, vp: &M4, size: [f32; 2]) -> Option<[f32; 4]> {
        let clip = mul(&self.part, vp);
        if !clip.iter().all(|v| v.is_finite()) || !size.iter().all(|v| v.is_finite() && *v > 0.) {
            return None;
        }
        // The depth convention may be forward or reversed.
        let mut above_zero = false;
        let mut below_w = false;
        for i in 0..8 {
            let p: [f32; 3] = std::array::from_fn(|c| self.bounds[(i >> c) & 1][c]);
            let xyzw = transform([p[0], p[1], p[2], 1.], &clip);
            if !xyzw.iter().all(|v| v.is_finite()) || xyzw[3] <= 0. {
                return None;
            }
            above_zero |= xyzw[2] >= 0.;
            below_w |= xyzw[2] <= xyzw[3];
        }
        if !above_zero || !below_w {
            return None;
        }
        let rect = screen_rect(&clip, self.bounds, size)?;
        super::on_screen(rect, size).then_some(rect)
    }
}

impl ServerObjects {
    /// The current owner must still resolve to exactly this instance, including
    /// the reverse direction of a preset binding and the current ground.
    pub fn hidden_doors_at(
        &self,
        regular: Option<(&[PresetObject], &BTreeMap<usize, M4>, &Stage)>,
        drawn: &[(u64, [f32; 4])],
        vp: &M4,
        size: [f32; 2],
        ground: impl Fn([f32; 2]) -> bool,
    ) -> Vec<Row> {
        let roots = regular.map(|(p, r, _)| (p, r));
        let bound = regular.into_iter().flat_map(|(_, _, stage)| &stage.rows);
        let unbound = self.kinds.values().filter(|k| k.staged_ok).flat_map(|k| &k.hidden_doors.rows);
        bound
            .chain(unbound)
            .filter_map(|row| {
                let key = row.key;
                let s = self.supplied.get(&key)?;
                if !(1..(1 << 30)).contains(&(key >> 32))
                    || i32::from(row.record) != s.record
                    || !matches!(row.mode, 2 | 4 | 5)
                    || !self
                        .door_catalog
                        .entries
                        .as_ref()?
                        .iter()
                        .any(|&(rec, path)| rec == row.record && path == s.definition)
                    || self.refused.contains_key(&key)
                    || self.binding.ambiguous.contains(&key)
                    || drawn.iter().any(|&(k, _)| k == key)
                    || !ground(s.ground_hd)
                    || self
                        .supplied
                        .iter()
                        .any(|(&other, o)| other != key && o.record == s.record && o.ground_hd == s.ground_hd)
                {
                    return None;
                }
                match row.preset {
                    Some(index) if self.binding.bound.contains(&(key, index)) => {}
                    None if self.binding.unbound.contains(&key) => {
                        let placed = self.placed.get(&key)?;
                        if placed.kind != s.definition || placed.ground_hd != s.ground_hd {
                            return None;
                        }
                    }
                    _ => return None,
                }
                self.drawn_root_at(key, s, roots, vp, size)?;
                Some((key, row.record, row.mode, row.screen(vp, size)?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_actor::ENTRY_STAGED;
    use d2r_animation::identity;

    const KEY: u64 = (3 << 32) | 7;
    const SIZE: [f32; 2] = [1920., 1080.];

    fn hidden() -> Hidden {
        Hidden {
            key: KEY,
            preset: Some(11),
            record: 16,
            mode: 2,
            entry: 0,
            bounds: [[-0.25, -0.5, 0.], [0.25, 0.5, 0.25]],
            part: identity(),
        }
    }

    #[test]
    fn hidden_door_verifies_installed_columns_and_unique_record() {
        let header = "Class\t*ID\tIsDoor\tOperateFn\n";
        let valid = "DoorWoodenRight\t16\t1\t8\n";
        let accepts = |line: &str| verified(&format!("{header}{line}"), 16, "DoorWoodenRight");
        assert!(accepts(valid));
        for bad in [
            "DoorWoodenRight\t16\t0\t8",
            "DoorWoodenRight\t16\t1\t7",
            "DoorWoodenRight\t15\t1\t8",
            "Other\t16\t1\t8",
            "DoorWoodenRight\t16\t1",
        ] {
            assert!(!accepts(bad));
        }
        assert!(!accepts(&valid.repeat(2)));
    }

    #[test]
    fn hidden_door_requires_one_matching_hidden_entry_after_culling() {
        let check = |states: &[u8], owners: &[usize]| {
            let mut s = Stage::default();
            s.rows.push(hidden());
            s.confirm(states, owners, |_, preset| preset);
            s.rows.len()
        };
        let (h, d) = (ENTRY_HIDDEN, ENTRY_STAGED);
        assert_eq!(check(&[h, d], &[11, 12]), 1);
        assert_eq!(check(&[h], &[12]), 0);
        assert_eq!(check(&[], &[]), 0);
        assert_eq!(check(&[0], &[11]), 0);
        assert_eq!(check(&[d], &[11]), 0);
        assert_eq!(check(&[h, h], &[11]), 0);
        for other in [0, h, d] {
            assert_eq!(check(&[h, other], &[11, 11]), 0);
        }
    }

    #[test]
    fn hidden_door_reprojects_neutral_geometry_and_rejects_invalid_views() {
        let mut door = hidden();
        assert_eq!(door.screen(&identity(), SIZE), Some([720., 270., 480., 540.]));
        let mut pan = identity();
        pan[12] = 0.25;
        pan[13] = -0.25;
        assert_eq!(door.screen(&pan, SIZE), Some([960., 405., 480., 540.]));
        door.part[12] = -0.25;
        assert_eq!(door.screen(&pan, SIZE), Some([720., 405., 480., 540.]));
        assert_eq!(door.screen(&pan, [0., 720.]), None);
        for (index, bad) in [(0, f32::NAN), (12, 3.), (14, -2.), (14, 2.), (15, -1.), (11, -5.)] {
            let mut view = identity();
            view[index] = bad;
            assert_eq!(door.screen(&view, SIZE), None, "index {index}");
        }
        door.part[12] = f32::INFINITY;
        assert_eq!(door.screen(&identity(), SIZE), None);
    }

    #[test]
    fn hidden_door_preset_binding_needs_a_unique_current_projected_owner() {
        let path = DOORS[1].2;
        let preset = PresetObject {
            index: 11,
            record: 16,
            hd: [0, 0],
        };
        let mut set = ServerObjects::new(1);
        set.supply(KEY, Some((16, path, [0.; 2])));
        set.binding.bound.push((KEY, 11));
        set.door_catalog.entries = Some(vec![(16, path)]);
        let mut stage = Stage::default();
        stage.rows.push(hidden());
        let roots = BTreeMap::from([(11, identity())]);
        let rows =
            |set: &ServerObjects,
             stage: &Stage,
             presets: &[PresetObject],
             roots: &BTreeMap<usize, M4>,
             drawn: &[(u64, [f32; 4])],
             loaded: bool| { set.hidden_doors_at(Some((presets, roots, stage)), drawn, &identity(), SIZE, |_| loaded) };
        let visible = |set: &ServerObjects, stage: &Stage| rows(set, stage, &[preset], &roots, &[], true);
        for mode in 0..=7 {
            stage.rows[0].mode = mode;
            if matches!(mode, 2 | 4 | 5) {
                assert_eq!(visible(&set, &stage), [(KEY, 16, mode, [720., 270., 480., 540.])]);
            } else {
                assert!(visible(&set, &stage).is_empty());
            }
        }
        stage.rows[0].mode = 5;
        assert!(rows(&set, &stage, &[preset], &roots, &[], false).is_empty());
        assert!(rows(&set, &stage, &[preset], &roots, &[(KEY, [0.; 4])], true).is_empty());
        assert!(rows(&set, &stage, &[preset, PresetObject { index: 12, ..preset }], &roots, &[], true).is_empty());
        assert!(rows(&set, &stage, &[preset], &BTreeMap::new(), &[], true).is_empty());
        let mut invalid = identity();
        invalid[12] = f32::NAN;
        assert!(rows(&set, &stage, &[preset], &BTreeMap::from([(11, invalid)]), &[], true).is_empty());
        set.refused.insert(KEY, String::new());
        assert!(visible(&set, &stage).is_empty());
        set.refused.clear();
        set.supply(KEY + 1, Some((16, path, [0.; 2])));
        assert!(visible(&set, &stage).is_empty());
        set.supply(KEY + 1, None);
        set.supply(KEY, None);
        set.supply(KEY + (1 << 32), Some((16, path, [0.; 2])));
        assert!(visible(&set, &stage).is_empty());
    }

    // CPU only. Exercise the real load path and the first already-open frame
    // without requiring a previous Neutral draw or a device.
    #[test]
    fn hidden_door_installed_neutral_geometry_for_all_five_kinds_on_both_paths() {
        let game = d2r_assets::gamefiles::require();
        let mut source = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
        let mut set = ServerObjects::new(1);
        let mut vp = identity();
        vp[0] = 0.025;
        vp[5] = 0.025;
        vp[10] = 0.025;
        vp[14] = 0.5;
        for (record, _, path) in DOORS {
            set.reset();
            set.supply(KEY, Some((i32::from(record), path, [0.; 2])));
            let refusals = set.rebind(None, &mut source);
            assert!(refusals.is_empty(), "{refusals:?}");
            set.resolve_ground(&|_, _| Some(0.));
            let root = set.placed[&KEY].root.unwrap();
            let kind = set.kinds.get_mut(path).unwrap();
            let part = super::super::part_worlds(&kind.def, &root).unwrap()[0];
            kind.hidden_doors.hide(
                0,
                KEY,
                None,
                2,
                part,
                &kind.models,
                kind.anim.as_ref().unwrap(),
                &kind.part_paths[0],
                kind.part_mode_layers[0].neutral,
            );
            kind.worlds.push((kind.part_models[0], part));
            kind.owners.push(KEY);
            kind.models.entry_states.push(ENTRY_HIDDEN);
            kind.hidden_doors
                .confirm(&kind.models.entry_states, &kind.owners, |key, _| Some(key));
            assert!(
                set.hidden_doors_at(None, &[], &vp, SIZE, |_| true).is_empty(),
                "stage not successful"
            );
            set.kinds.get_mut(path).unwrap().staged_ok = true;
            let rows = set.hidden_doors_at(None, &[], &vp, SIZE, |_| true);
            assert_eq!(rows.len(), 1, "{path}");
            assert_eq!((rows[0].0, rows[0].1, rows[0].2), (KEY, record, 2));
            assert!(rows[0].3[2] > 0. && rows[0].3[3] > 0.);
            assert!(set.drawn_bounds_at(&vp, SIZE).is_empty());
            set.resolve_ground(&|_, _| None);
            assert!(set.hidden_doors_at(None, &[], &vp, SIZE, |_| true).is_empty());
            let mut camp = Stage::default();
            let kind = set.kinds.get_mut(path).unwrap();
            kind.hidden_doors.clear();
            camp.hide(
                0,
                KEY,
                Some(11),
                2,
                part,
                &kind.models,
                kind.anim.as_ref().unwrap(),
                &kind.part_paths[0],
                kind.part_mode_layers[0].neutral,
            );
            camp.confirm(&[ENTRY_HIDDEN], &[11], |_, preset| preset);
            let presets = [PresetObject {
                index: 11,
                record: i32::from(record),
                hd: [0; 2],
            }];
            let roots = BTreeMap::from([(11, root)]);
            assert!(set.rebind(Some(&presets), &mut source).is_empty());
            assert!(!set.placed.contains_key(&KEY));
            assert_eq!(set.hidden_doors_at(Some((&presets, &roots, &camp)), &[], &vp, SIZE, |_| true), rows);
            camp.clear();
            assert!(
                set.hidden_doors_at(Some((&presets, &roots, &camp)), &[], &vp, SIZE, |_| true)
                    .is_empty()
            );
        }
    }
}
