//! Source-side builders and conservative static-gate evidence for outdoor pieces.

use super::{EdgeProfile, PortSpan, Side};
use crate::generation::{collision, floors, outdoor_official as outdoor, world::ORIGIN_TILE};
use d2r_assets::source::AssetSource;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

pub const TILES: i32 = 64;
const SUBTILES: i32 = TILES * 5;
const LEVEL: i32 = 2;
const PLAYER_BLOCK_BITS: u8 = 0x09;

pub fn source_sha256(layout: &Value, gate: &collision::PieceGate) -> String {
    let mut hash = Sha256::new();
    hash.update(crate::generation::assembly::python_sha256(layout).as_bytes());
    hash.update(&gate.flags);
    hash.update(&gate.known);
    format!("{:x}", hash.finalize())
}

/// Authored adjacency for an original outdoor program. Each side uses its own
/// source preset orientation. No asset rotation or hand-drawn ground is needed.
pub fn outdoor_layout(
    src: &mut dyn AssetSource,
    tables: &outdoor::Tables,
    seed: u32,
    sides: &[Side],
) -> Result<Value, String> {
    let mut act = outdoor::act1_create(tables, 3101, 0).map_err(|err| err.to_string())?;
    act.level_seed_base = seed.wrapping_sub(LEVEL as u32);
    let [x, z] = ORIGIN_TILE.map(|n| n as i32);
    act.rect.insert(LEVEL, [x, z, TILES, TILES]);
    act.rect.insert(1, [x - TILES, z, TILES, TILES]);
    act.oflags.insert(LEVEL, 0);
    act.adj.insert(
        LEVEL,
        sides
            .iter()
            .map(|&side| {
                let [dx, dz] = side.step();
                outdoor::AdjNode {
                    nbr: 3,
                    side: side as i32,
                    preset: false,
                    rect: [x + dx as i32 * TILES, z + dz as i32 * TILES, TILES, TILES],
                }
            })
            .collect(),
    );
    let level = outdoor::generate_level(src, &act, LEVEL).map_err(|err| err.to_string())?;
    let plan = level.to_map_plan();
    let sizes = SourceSizes(tables);
    let layout = plan.to_layout(&sizes).map_err(|err| err.to_string())?;
    if layout
        .tiles
        .iter()
        .any(|tile| (26..=28).contains(&tile.def))
    {
        return Err("river preset in a dry outdoor source layout".to_owned());
    }
    let mut value = layout.to_value();
    value["scope"] =
        Value::String("original Act I outdoor source with authored hybrid adjacency".to_owned());
    Ok(value)
}

struct SourceSizes<'a>(&'a outdoor::Tables);

impl crate::placement::PieceSizes for SourceSizes<'_> {
    fn size_tiles(&self, def: u16) -> Option<[i32; 2]> {
        let p = self.0.prest(i32::from(def)).ok()?;
        Some([p.sx, p.sy])
    }
}

/// Read the same installed layer tables and conservative blocking mask as the
/// viewer. Source variants are tested in the local frame and then translated.
pub struct StaticEvidence<'a> {
    floors: floors::FloorTables,
    collisions: collision::CollisionTables,
    floor_reader: floors::FloorReader<'a>,
    collision_reader: collision::CollisionReader<'a>,
}

impl<'a> StaticEvidence<'a> {
    pub fn load(
        floor_src: &'a mut dyn AssetSource,
        collision_src: &'a mut dyn AssetSource,
    ) -> Result<Self, String> {
        let floors = floors::FloorTables::load(floor_src).map_err(|err| err.to_string())?;
        let collisions =
            collision::CollisionTables::load(collision_src).map_err(|err| err.to_string())?;
        Ok(Self {
            floors,
            collisions,
            floor_reader: floors::FloorReader::new(floor_src),
            collision_reader: collision::CollisionReader::new(collision_src),
        })
    }

    pub fn gate(&mut self, layout: &Value) -> Result<collision::PieceGate, String> {
        let floors =
            floors::piece_floors(layout, 0, ORIGIN_TILE, &self.floors, &mut self.floor_reader)
                .map_err(|err| err.to_string())?;
        let data = collision::piece_collision(
            layout,
            0,
            &floors,
            &self.collisions,
            &mut self.collision_reader,
        )
        .map_err(|err| err.to_string())?;
        data.gate
            .ok_or_else(|| "missing static collision gate".to_owned())
    }
}

/// Complete walking edge profile plus proof that the midpoint of every port
/// belongs to one connected component after eroding walkability by one subtile.
/// A closed span means impassable under the effective static gate. No water or
/// HD surface/elevation evidence is inferred by this check.
pub fn inspect_gate(
    gate: &collision::PieceGate,
    expected: &[Side],
) -> Result<[EdgeProfile; 4], String> {
    let width = SUBTILES as usize;
    let area = width * width;
    if gate.origin != [0, 0]
        || gate.width != SUBTILES as u32
        || gate.height != SUBTILES as u32
        || gate.flags.len() != area
        || gate.known.len() != area
    {
        return Err("invalid extent for local 64-tile outdoor static gate".to_owned());
    }
    let pass = |x: i32, z: i32| {
        let i = (z * SUBTILES + x) as usize;
        gate.known[i] != 0 && gate.flags[i] & PLAYER_BLOCK_BITS == 0
    };
    let edge_cell = |side, t| match side {
        Side::West => [0, t],
        Side::North => [t, 0],
        Side::East => [SUBTILES - 1, t],
        Side::South => [t, SUBTILES - 1],
    };
    let mut profiles = std::array::from_fn(|_| EdgeProfile::default());
    let mut anchors = Vec::new();
    for side in Side::ALL {
        let mut start = None;
        for t in 0..=SUBTILES {
            let [x, z] = edge_cell(side, t);
            if t < SUBTILES && pass(x, z) {
                start.get_or_insert(t);
            } else if let Some(lo) = start.take() {
                profiles[side as usize].walking.push(PortSpan {
                    lo: lo as u16,
                    hi: t as u16,
                });
                anchors.push(edge_cell(side, (lo + t) / 2));
            }
        }
        let edge = &profiles[side as usize].walking;
        if expected.contains(&side) {
            if edge.len() != 1
                || edge[0].hi - edge[0].lo < 3
                || edge[0].lo == 0
                || edge[0].hi == SUBTILES as u16
            {
                return Err(format!(
                    "{side:?} must expose one interior port with clearance, got {edge:?}"
                ));
            }
        } else if !edge.is_empty() {
            return Err(format!("undeclared {side:?} walkable edge {edge:?}"));
        }
    }
    let clear = |x: i32, z: i32| {
        (0..SUBTILES).contains(&x)
            && (0..SUBTILES).contains(&z)
            && ((x - 1).max(0)..=(x + 1).min(SUBTILES - 1))
                .all(|a| ((z - 1).max(0)..=(z + 1).min(SUBTILES - 1)).all(|b| pass(a, b)))
    };
    let Some(&first) = anchors.first() else {
        return Ok(profiles);
    };
    if !clear(first[0], first[1]) {
        return Err(format!("no clearance at port midpoint {first:?}"));
    }
    let index = |x, z| (z * SUBTILES + x) as usize;
    let mut seen = vec![false; area];
    seen[index(first[0], first[1])] = true;
    let mut queue = VecDeque::from([first]);
    while let Some([x, z]) = queue.pop_front() {
        for [a, b] in [[x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]] {
            if (0..SUBTILES).contains(&a)
                && (0..SUBTILES).contains(&b)
                && !seen[index(a, b)]
                && clear(a, b)
            {
                seen[index(a, b)] = true;
                queue.push_back([a, b]);
            }
        }
    }
    for [x, z] in anchors {
        if !seen[index(x, z)] {
            return Err(format!(
                "port midpoint [{x}, {z}] is disconnected at one-subtile clearance"
            ));
        }
    }
    Ok(profiles)
}

/// Heights immediately on either side of a possible seam are sampled from the
/// original HD mesh at subtile centres. These values are reported separately
/// from the static collision route.
pub fn seam_heights(
    ground: &crate::generation::ground::GroundSurface,
    edges: &[EdgeProfile; 4],
) -> Result<[Vec<f32>; 4], String> {
    let mut result = std::array::from_fn(|_| Vec::new());
    for side in Side::ALL {
        let samples = &mut result[side as usize];
        for edge in &edges[side as usize].walking {
            for t in edge.lo..edge.hi {
                let tangent = f32::from(t) * 2. + 1.;
                let max = (SUBTILES * 2 - 1) as f32;
                let [x, z] = match side {
                    Side::West => [1., tangent],
                    Side::North => [tangent, 1.],
                    Side::East => [max, tangent],
                    Side::South => [tangent, max],
                };
                let y = ground
                    .triangles
                    .iter()
                    .filter_map(|triangle| height_at(*triangle, x, z))
                    .reduce(f32::max)
                    .ok_or_else(|| format!("{side:?} source ground missing at [{x}, {z}]"))?;
                samples.push(y);
            }
        }
    }
    Ok(result)
}

fn height_at([a, b, c]: [[f32; 3]; 3], x: f32, z: f32) -> Option<f32> {
    let [ux, uz] = [b[0] - a[0], b[2] - a[2]];
    let [vx, vz] = [c[0] - a[0], c[2] - a[2]];
    let determinant = ux * vz - uz * vx;
    if determinant == 0. {
        return None;
    }
    let [dx, dz] = [x - a[0], z - a[2]];
    let p = (dx * vz - dz * vx) / determinant;
    let q = (ux * dz - uz * dx) / determinant;
    (p >= -1e-5 && q >= -1e-5 && p + q <= 1.00001)
        .then(|| a[1] + p * (b[1] - a[1]) + q * (c[1] - a[1]))
}
