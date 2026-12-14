//! Installed client effects at the corpse selected by Revive or Raise Skeleton.
use super::*;
use d2r_game::missile_collision::MissileRow;

pub(super) struct CorpseEffects {
    raised: MissileRow,
    revived: [MissileRow; 3],
    heights: BTreeMap<String, u8>,
    roots: BTreeMap<i32, [f32; 4]>,
    live: Vec<(
        std::sync::Arc<crate::map_monster_missile::FlightShared>,
        f32,
        f32,
    )>,
}

impl CorpseEffects {
    pub(super) fn read(read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Option<Self> {
        let excel = |name| {
            read(&format!("data/global/excel/{name}.txt"))
                .ok()
                .map(|data| Tsv::parse(&data))
        };
        let skills = excel("skills")?;
        let missiles = excel("missiles")?;
        let row = |id| skills.rows.iter().find(|row| skills.get(row, "*Id") == id);
        let skeleton = row("70")?;
        let mage = row("80")?;
        let revive = row("95")?;
        if [skeleton, mage]
            .iter()
            .any(|r| skills.get(r, "cltdofunc") != "31")
            || skills.get(skeleton, "cltmissilea") != skills.get(mage, "cltmissilea")
            || skills.get(revive, "cltstfunc") != "24"
        {
            return None;
        }
        let effect = |r: &[String], column| MissileRow::find(&missiles, skills.get(r, column));
        let raised = effect(skeleton, "cltmissilea")?;
        let revived = [
            effect(revive, "cltmissileb")?,
            effect(revive, "cltmissilea")?,
            effect(revive, "cltmissilec")?,
        ];
        let monsters = excel("monstats")?;
        let definitions = excel("monstats2")?;
        let heights: BTreeMap<_, u8> = definitions
            .rows
            .iter()
            .filter_map(|r| {
                Some((
                    definitions.get(r, "Id"),
                    definitions.get(r, "OverlayHeight").parse().ok()?,
                ))
            })
            .collect();
        let heights = monsters
            .rows
            .iter()
            .filter_map(|r| {
                let id = monsters.get(r, "Id");
                let ex = monsters.get(r, "MonStatsEx");
                Some((
                    id.to_owned(),
                    *heights.get(if ex.is_empty() { id } else { ex })?,
                ))
            })
            .collect();
        let map: serde_json::Value =
            serde_json::from_slice(&read("data/hd/missiles/missiles.json").ok()?).ok()?;
        let mut roots = BTreeMap::new();
        for row in std::iter::once(&raised).chain(&revived) {
            roots.insert(row.id, root_rotation(read, &map, &row.name)?);
        }
        Some(Self {
            raised,
            revived,
            heights,
            roots,
            live: Vec::new(),
        })
    }

    fn row(&self, skill: u32, monster: &str) -> Option<&MissileRow> {
        match skill {
            70 | 80 => Some(&self.raised),
            95 => Some(
                &self.revived[match self.heights.get(monster)? {
                    1 => 0,
                    3 => 2,
                    _ => 1,
                }],
            ),
            _ => None,
        }
    }
}

pub(super) fn root_rotation(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, map: &serde_json::Value, missile: &str) -> Option<[f32; 4]> {
    let entity = map.get(missile)?.as_str()?;
    let model: serde_json::Value =
        serde_json::from_slice(&read(&format!("data/hd/missiles/{entity}.json")).ok()?)
            .ok()?;
    let comps = model["entities"]
        .as_array()?
        .iter()
        .filter_map(|e| e["components"].as_array())
        .flatten();
    let rotation =
        &comps.clone().find(|c| c["type"] == "UnitRootComponent")?["rotationOverride"];
    if comps
        .clone()
        .filter(|c| c["type"] == "VfxDefinitionComponent")
        .any(|c| c["hardKillOnDestroy"].as_bool() != Some(false))
    {
        return None;
    }
    let [x, y, z, w] =
        ["x", "y", "z", "w"].map(|axis| rotation[axis].as_f64().map(|n| n as f32));
    let root = [x?, y?, z?, w?];
    if root[0] != 0. || root[2] != 0. {
        return None;
    }
    Some(root)
}

impl Roster {
    pub fn corpse_presentation(&mut self, skill: u32, corpse: &units::Unit) {
        if corpse.mode != Mode::Dead || corpse.corpse_death == 0 {
            return;
        }
        let Some(fx) = self.corpse_effects.as_mut() else {
            return;
        };
        let Some(row) = fx.row(skill, &corpse.monstats) else {
            return;
        };
        // This world-space particle belongs to the original, selected body. It carries no damage.
        let duration = row.range as f32 / 25.;
        let h = crate::map_particles::diablo::heading_quat([
            corpse.facing.cos(),
            0.,
            corpse.facing.sin(),
        ]);
        let [_, y, _, w] = fx.roots[&row.id];
        let root = [0., h[1] * w + h[3] * y, 0., h[3] * w - h[1] * y];
        let state = vines::stationary(
            row,
            corpse.id,
            &corpse.monstats,
            corpse.pos,
            corpse.facing,
            Some(root),
            duration,
            &mut self.next_shot,
        );
        fx.live.push((state, 0., duration));
    }
    pub(super) fn advance_corpse_effects(&mut self, dt: f32) {
        if let Some(fx) = &mut self.corpse_effects {
            fx.live.retain_mut(|(state, age, duration)| {
                *age += dt;
                if *age >= *duration {
                    state.set_end(age.min(*duration));
                    return false;
                }
                true
            });
        }
    }
    pub(super) fn clear_corpse_effects(&mut self) {
        if let Some(fx) = &mut self.corpse_effects {
            for (state, age, _) in fx.live.drain(..) {
                state.set_end(age);
            }
        }
    }
}
