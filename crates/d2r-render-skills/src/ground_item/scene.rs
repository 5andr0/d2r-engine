use super::{GroundItem, ItemHandle, ItemKind, WORLD, appearance::Appearance, loot::Tables, pick};
use crate::map_actor::TerrainWindows;
use crate::map_standard::{StandardPipeline, StandardWindow};
use crate::map_terrain::BankRing;
use crate::map_units::{
    D2Seed, HD_PER_SUBTILE, UnitClass, UnitEventKind, UnitRegistry,
    with_units,
};
use crate::map_viewer::{M4, mul};
use d2r_assets::source::{AssetSource, ExtractedFolder};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

struct Catalogue {
    tables: Tables,
    assets: serde_json::Value,
}

impl Catalogue {
    fn load(src: &mut dyn AssetSource) -> Result<Self, String> {
        let tables = Tables::load(src)?;
        let json = src
            .read(crate::weaponcast::ITEMS_JSON)
            .map_err(|e| e.to_string())?;
        let assets = serde_json::from_slice(json.bytes()).map_err(|e| e.to_string())?;
        Ok(Self { tables, assets })
    }
    fn entity(&self, item: &GroundItem) -> Option<String> {
        let asset = self
            .assets
            .as_array()?
            .iter()
            .find_map(|e| e.get(&item.code))?["asset"]
            .as_str()?;
        let dir = match item.base.kind {
            ItemKind::Weapon => "weapon",
            ItemKind::Armor => "armor",
        };
        Some(format!("data/hd/items/{dir}/{asset}.json"))
    }
}

#[derive(Default)]
struct Deaths {
    cursor: u64,
    rolled: BTreeSet<u64>,
}

impl Deaths {
    fn take(&mut self, units: &UnitRegistry) -> Vec<(String, [f32; 3], D2Seed)> {
        units
            .events_since(&mut self.cursor)
            .into_iter()
            .filter_map(|event| {
                if matches!(event.kind, UnitEventKind::Removed) {
                    self.rolled.remove(&event.id);
                    return None;
                }
                if !matches!(event.kind, UnitEventKind::Died { .. })
                    || event.class != UnitClass::Normal
                    || !self.rolled.insert(event.id)
                {
                    return None;
                }
                Some((
                    event.monstats,
                    event.world,
                    units.unit(event.id)?.corpse_seed,
                ))
            })
            .collect()
    }
}

pub struct GroundItems {
    root: PathBuf,
    deaths: Deaths,
    catalogue: Option<Result<Catalogue, String>>,
    models: BTreeMap<String, Result<Appearance, String>>,
    poses: BTreeMap<(String, String), M4>,
    shown: BTreeMap<String, Vec<(ItemHandle, M4)>>,
}

impl GroundItems {
    pub fn new(root: &Path) -> Self {
        WORLD
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .clear();
        let mut deaths = Deaths::default();
        with_units(|units| {
            units.events_since(&mut deaths.cursor);
        });
        Self {
            root: root.join(".local/extracted"),
            deaths,
            catalogue: None,
            models: BTreeMap::new(),
            poses: BTreeMap::new(),
            shown: BTreeMap::new(),
        }
    }
    pub fn tick(
        &mut self,
        walkable: impl Fn(f32, f32) -> bool,
        floor: &dyn Fn(f32, f32) -> Option<f32>,
    ) {
        let events = with_units(|units| self.deaths.take(units));
        self.drop_items(events, walkable, floor);
    }
    fn drop_items(
        &mut self,
        events: Vec<(String, [f32; 3], D2Seed)>,
        walkable: impl Fn(f32, f32) -> bool,
        floor: &dyn Fn(f32, f32) -> Option<f32>,
    ) {
        if events.is_empty() {
            return;
        }
        let source = || ExtractedFolder::new(&self.root).map_err(|e| e.to_string());
        let Ok(cat) = self.catalogue.get_or_insert_with(|| {
            source()
                .and_then(|mut src| Catalogue::load(&mut src))
                .inspect_err(|e| eprintln!("ground-item tables: {e}"))
        }) else {
            return;
        };
        for (mon, pos, mut seed) in events {
            let Some(mut item) = cat.tables.roll(&mon, pos, &mut seed) else {
                continue;
            };
            let [x, y, z] = pos;
            let (dx, dz) = (x + 2. * HD_PER_SUBTILE, z + 3. * HD_PER_SUBTILE);
            if walkable(dx, dz)
                && let Some(height) = floor(dx, dz)
            {
                item.pos = [dx, height, dz]
            } else if !walkable(x, z) || !y.is_finite() {
                continue;
            }
            let model = self.models.entry(item.code.clone()).or_insert_with(|| {
                let unit = cat
                    .entity(&item)
                    .ok_or_else(|| format!("{} missing HD entity", item.code))?;
                Appearance::load(&mut source()?, &unit, &mut self.poses)
                    .map_err(|e| e.to_string())
                    .inspect_err(|e| eprintln!("ground-item {unit}: {e}"))
            });
            if model.is_ok() {
                WORLD.lock().unwrap_or_else(|e| e.into_inner()).insert(item);
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipeline: &StandardPipeline,
        ring: &mut BankRing,
        view: crate::map_cows::view::View,
        bank: &dyn Fn(&[u8]) -> crate::Result<Vec<u8>>,
        windows: &BTreeMap<String, StandardWindow>,
        terrain: &TerrainWindows,
    ) -> crate::Result<()> {
        self.shown.clear();
        {
            let world = WORLD.lock().unwrap_or_else(|e| e.into_inner());
            for (&id, item) in &world.items {
                let Some(Ok(model)) = self.models.get(&item.code) else {
                    continue;
                };
                if !view.sees(item.pos, model.half_extent) {
                    continue;
                }
                self.shown
                    .entry(item.code.clone())
                    .or_default()
                    .push((id, model.world(item.pos)));
            }
        }
        for (code, items) in &mut self.shown {
            let model = self.models.get_mut(code).unwrap().as_mut().unwrap();
            let worlds: Vec<_> = items
                .iter()
                .flat_map(|(_, world)| (0..model.count).map(move |i| (i, *world)))
                .collect();
            if let Err(e) = model.models.stage_terrain(
                device, queue, pipeline, ring, bank, windows, terrain, &worlds,
            ) {
                self.shown.clear();
                return Err(e);
            }
            if model.models.drawn_last_frame != worlds.len() {
                let complete = model.models.drawn_last_frame / model.count;
                model.models.retain_complete_instances(complete);
                items.truncate(complete);
            }
        }
        Ok(())
    }
    pub fn record(&self, pass: &mut wgpu::RenderPass<'_>) {
        for (code, items) in &self.shown {
            if !items.is_empty() {
                self.models[code].as_ref().unwrap().models.record(pass)
            }
        }
    }
    pub fn at(&self, vp: &M4, pixel: [i32; 2], size: [f32; 2]) -> Option<ItemHandle> {
        let ndc = [
            2. * (pixel[0] as f32 + 0.5) / size[0] - 1.,
            1. - 2. * (pixel[1] as f32 + 0.5) / size[1],
        ];
        if !ndc.iter().all(|v| v.abs() <= 1.) {
            return None;
        }
        let mut front = None;
        for (code, items) in &self.shown {
            let model = self.models[code].as_ref().ok()?;
            for &(id, world) in items {
                let mvp = mul(&world, vp);
                for i in 0..model.count {
                    if let Some(depth) = pick::nearest(model.models.drawable_meshes(i), &mvp, ndc)
                        && front.is_none_or(|(old, _)| depth < old)
                    {
                        front = Some((depth, id))
                    }
                }
            }
        }
        front.map(|(_, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground_item::{aim, consume_if, pressed, resolve, with_press};
    use crate::map_units::UnitKind;
    use d2r_map::caster_bounds::raw20_position;

    #[test]
    #[ignore = "requires installed D2R data"]
    fn installed_normal_death_to_ground_mesh_pick_and_transaction() {
        d2r_assets::gamefiles::init_from_env().unwrap();
        let extracted = PathBuf::from(std::env::var("D2R_EXTRACTED").unwrap());
        let mut src = ExtractedFolder::new(&extracted).unwrap();
        let tables = Tables::load(&mut src).unwrap();
        let mut reg = UnitRegistry::new();
        let mut kind = UnitKind::hell_bovine();
        kind.monstats = "fallen1".into();
        let kind = reg.add_kind(kind);
        let id = reg.spawn(kind, [0.; 3], 0.);
        let mut scene = GroundItems::new(extracted.parent().unwrap().parent().unwrap());
        let (seed, expected) = (0..100000)
            .find_map(|n| {
                let seed = D2Seed::for_unit(n, id);
                let item = tables.roll("fallen1", [4., 0., 6.], &mut seed.clone())?;
                (item.code == "ssd").then_some((seed, item))
            })
            .expect("Act 1 H2H A -> Act 1 Equip A -> weap3 -> short sword");
        let mut wood = (0..100000)
            .find_map(|n| {
                let item = tables.roll("fallen1", [0.; 3], &mut D2Seed::for_unit(n, id))?;
                (item.code == "clb").then_some(item)
            })
            .expect("installed club roll");
        assert_eq!(wood.bitfield1, 1);
        assert!(!wood.eligible());
        wood.bitfield1 = expected.bitfield1;
        wood.identified = false;
        assert!(!wood.eligible());
        assert!(expected.eligible());
        assert_eq!(
            (expected.stats["mindamage"], expected.stats["maxdamage"]),
            (2, 7)
        );
        reg.unit_mut(id).unwrap().corpse_seed = seed;
        reg.damage(id, 9000, "Attack", None);
        let events = scene.deaths.take(&reg);
        assert_eq!(events.len(), 1);
        assert!(scene.deaths.take(&reg).is_empty());
        scene.drop_items(events, |_, _| true, &|_, _| Some(0.));
        let (handle, item) = {
            let world = WORLD.lock().unwrap();
            assert_eq!(world.items.len(), 1);
            let (&handle, item) = world.items.first_key_value().unwrap();
            (handle, item.clone())
        };
        assert_eq!(item, expected);
        let model = scene.models["ssd"].as_ref().unwrap();
        let mesh = model
            .models
            .drawable_meshes(0)
            .iter()
            .find(|m| !m.groups.is_empty())
            .unwrap();
        let world = model.world(expected.pos);
        let mut camera = d2r_animation::identity();
        let mut centre = None;
        for tri in mesh.indices.chunks_exact(3) {
            let p: [_; 3] = std::array::from_fn(|i| {
                let off = tri[i] as usize * 20;
                let [x, y, z] = raw20_position(&mesh.raw20[off..off + 20]);
                crate::map_viewer::transform([x, y, z, 1.], &world)
            });
            if ((p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
                - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]))
                .abs()
                > 1e-5
            {
                centre = Some([
                    (p[0][0] + p[1][0] + p[2][0]) / 3.,
                    (p[0][1] + p[1][1] + p[2][1]) / 3.,
                ]);
                break;
            }
        }
        let [x, y] = centre.unwrap();
        camera[12] = -x;
        camera[13] = -y;
        camera[10] = 0.;
        camera[14] = 0.5;
        scene.shown.insert("ssd".into(), vec![(handle, world)]);
        assert_eq!(scene.at(&camera, [50, 50], [101., 101.]), Some(handle));
        camera[12] += 100.;
        assert_eq!(scene.at(&camera, [50, 50], [101., 101.]), None);
        assert_eq!(aim(90, handle), Some(expected.pos));
        with_press(Some(handle), || {
            assert_eq!(pressed(90), Some(handle));
            assert_eq!(pressed(91), None);
            assert!(!consume_if(handle, |_| false));
        });
        assert_eq!(pressed(90), None);
        assert_eq!(resolve(handle), Some(expected.clone()));
        let mut transferred = None;
        assert!(consume_if(handle, |item| {
            transferred = Some(item.clone());
            true
        }));
        assert_eq!(transferred.as_ref(), Some(&expected));
        assert!(!consume_if(handle, |_| panic!(
            "consumed roll admitted twice"
        )));
        assert_eq!(aim(90, handle), None);
        let refreshed = WORLD.lock().unwrap().insert(expected.clone());
        let _new_scene = GroundItems::new(extracted.parent().unwrap().parent().unwrap());
        let next = WORLD.lock().unwrap().insert(expected.clone());
        assert_ne!(refreshed, next);
        assert!(!consume_if(refreshed, |_| panic!("reused stale item")));
        let barrier = std::sync::Barrier::new(2);
        let claim = || {
            barrier.wait();
            consume_if(next, |item| *item == expected)
        };
        let accepted = std::thread::scope(|scope| {
            let other = scope.spawn(claim);
            usize::from(claim()) + usize::from(other.join().unwrap())
        });
        assert_eq!(accepted, 1);
        println!(
            "ordinary {mon} -> {code} level {level}, position {pos:?}, stats {stats:?}, seed {lo:08x}:{hi:08x}; Ground mesh pick, rollback, reset and double claim checked",
            mon = "fallen1",
            code = expected.code,
            level = expected.level,
            pos = expected.pos,
            stats = expected.stats,
            lo = seed.lo,
            hi = seed.hi
        );
    }
}
