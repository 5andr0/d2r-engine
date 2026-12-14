use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A square native outdoor piece. Both coordinates can be negative.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Cell(pub [i64; 2]);

impl Cell {
    pub fn neighbour(self, side: Side) -> Result<Self, String> {
        let [dx, dz] = side.step();
        let [x, z] = self.0;
        Ok(Self([
            x.checked_add(dx).ok_or("piece X coordinate overflow")?,
            z.checked_add(dz).ok_or("piece Z coordinate overflow")?,
        ]))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Side {
    West = 0,
    North = 1,
    East = 2,
    South = 3,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::West, Self::North, Self::East, Self::South];

    pub fn step(self) -> [i64; 2] {
        match self {
            Self::West => [-1, 0],
            Self::North => [0, -1],
            Self::East => [1, 0],
            Self::South => [0, 1],
        }
    }

    pub fn opposite(self) -> Self {
        Self::ALL[(self as usize + 2) % 4]
    }

    pub fn bit(self) -> u8 {
        1 << self as u8
    }

    pub(crate) fn axis(self) -> usize {
        self as usize % 2
    }

    pub(crate) fn transverse(self) -> [Self; 2] {
        if self.axis() == 0 {
            [Self::North, Self::South]
        } else {
            [Self::West, Self::East]
        }
    }

    pub(crate) fn straight(self) -> u8 {
        self.bit() | self.opposite().bit()
    }
}

/// Half-open interval in source subtiles. Its sign is always the positive world
/// tangent, so opposite sides compare directly.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PortSpan {
    pub lo: u16,
    pub hi: u16,
}

/// Complete effective walking profile for the dry, level source family.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct EdgeProfile {
    pub walking: Vec<PortSpan>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Variant {
    pub id: String,
    pub seed: u32,
    pub source_sha256: String,
    pub edges: [EdgeProfile; 4],
}

impl Variant {
    pub(crate) fn edge(&self, side: Side) -> &EdgeProfile {
        &self.edges[side as usize]
    }

    pub fn mask(&self) -> u8 {
        Side::ALL
            .into_iter()
            .filter(|&side| !self.edge(side).walking.is_empty())
            .fold(0, |mask, side| mask | side.bit())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredPiece {
    pub id: String,
    pub variant: String,
    pub cell: Cell,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OpenSocket {
    pub id: String,
    pub piece: String,
    pub side: Side,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Fixed,
    Hybrid,
    Endless,
}

/// Native file entry for v1 outdoor layouts. Sources are catalogue names. World
/// placement is square-aligned, level and uses the source orientation.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub version: u32,
    pub mode: Mode,
    pub seed: u64,
    pub start_piece: String,
    pub pieces: Vec<AuthoredPiece>,
    #[serde(default)]
    pub open_sockets: Vec<OpenSocket>,
}

pub struct Catalogue {
    variants: BTreeMap<String, Variant>,
    by_mask: [Vec<String>; 16],
}

impl Catalogue {
    /// `variants` must be established by source qualification. This checks the
    /// shared border contract required to substitute variants without rerolling
    /// neighboring pieces.
    pub fn new(variants: Vec<Variant>) -> Result<Self, String> {
        let mut result = Self {
            variants: BTreeMap::new(),
            by_mask: Default::default(),
        };
        let mut edges: [Option<EdgeProfile>; 4] = Default::default();
        for variant in variants {
            if variant.id.is_empty() || result.variants.contains_key(&variant.id) {
                return Err(format!(
                    "empty or duplicate source variant {:?}",
                    variant.id
                ));
            }
            for side in Side::ALL {
                let profile = variant.edge(side);
                if profile.walking.is_empty() {
                    continue;
                }
                // The v1 repeatable family has one walking span per open side.
                let [port] = profile.walking.as_slice() else {
                    return Err(format!(
                        "{} {side:?}: expected one walking span",
                        variant.id
                    ));
                };
                if port.lo == 0 || port.hi >= 320 || port.hi < port.lo.saturating_add(3) {
                    return Err(format!(
                        "{} {side:?}: insufficient span clearance",
                        variant.id
                    ));
                }
                let slot = &mut edges[side as usize % 2];
                if slot.as_ref().is_some_and(|edge| edge != profile) {
                    return Err(format!(
                        "{} {side:?}: connector differs from family profile",
                        variant.id
                    ));
                }
                slot.get_or_insert_with(|| profile.clone());
            }
            let mask = variant.mask() as usize;
            result.by_mask[mask].push(variant.id.clone());
            result.variants.insert(variant.id.clone(), variant);
        }
        for group in &mut result.by_mask {
            group.sort_unstable();
        }
        Ok(result)
    }

    pub fn variant(&self, id: &str) -> Option<&Variant> {
        self.variants.get(id)
    }

    pub fn variants_for(&self, mask: u8) -> &[String] {
        self.by_mask
            .get(mask as usize)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct Start {
    pub(crate) placed: BTreeMap<Cell, String>,
    pub(crate) frontiers: BTreeMap<String, (Cell, Side)>,
    pub(crate) position: Cell,
}

impl Start {
    pub fn validate(spec: &Spec, catalogue: &Catalogue) -> Result<Self, String> {
        if spec.version != 1 {
            return Err(format!(
                "unsupported outdoor layout version {}",
                spec.version
            ));
        }
        if spec.pieces.is_empty() {
            return Err("a starting piece is required".to_owned());
        }
        let mut ids = BTreeMap::new();
        let mut placed = BTreeMap::new();
        for piece in &spec.pieces {
            if piece.id.is_empty() || ids.insert(piece.id.as_str(), piece.cell).is_some() {
                return Err(format!(
                    "empty or duplicate authored piece ID {:?}",
                    piece.id
                ));
            }
            if catalogue.variant(&piece.variant).is_none() {
                return Err(format!(
                    "{}: unsupported source variant {}",
                    piece.id, piece.variant
                ));
            }
            if placed.insert(piece.cell, piece.variant.clone()).is_some() {
                return Err(format!(
                    "{}: duplicate footprint at {:?}",
                    piece.id, piece.cell
                ));
            }
        }
        let &position = ids
            .get(spec.start_piece.as_str())
            .ok_or("unknown start_piece ID")?;
        if spec.mode != Mode::Hybrid && !spec.open_sockets.is_empty() {
            return Err("only hybrid mode takes explicitly declared open sockets".to_owned());
        }
        if spec.mode == Mode::Hybrid && spec.open_sockets.is_empty() {
            return Err("hybrid mode requires at least one open socket".to_owned());
        }
        let mut declared = BTreeSet::new();
        let mut frontiers = BTreeMap::new();
        for socket in &spec.open_sockets {
            let &cell = ids
                .get(socket.piece.as_str())
                .ok_or_else(|| format!("{}: unknown authored piece", socket.id))?;
            if socket.id.is_empty()
                || frontiers
                    .insert(socket.id.clone(), (cell, socket.side))
                    .is_some()
                || !declared.insert((cell, socket.side))
            {
                return Err(format!("duplicate or empty open socket {:?}", socket.id));
            }
            let variant = &catalogue.variants[&placed[&cell]];
            if variant.edge(socket.side).walking.is_empty()
                || placed.contains_key(&cell.neighbour(socket.side)?)
            {
                return Err(format!(
                    "{}: socket must face empty space through a source opening",
                    socket.id
                ));
            }
        }
        for (&cell, id) in &placed {
            let variant = &catalogue.variants[id];
            for side in Side::ALL {
                let next = cell.neighbour(side)?;
                let edge = variant.edge(side);
                if let Some(neighbour) = placed.get(&next) {
                    if edge != catalogue.variants[neighbour].edge(side.opposite()) {
                        return Err(format!("incompatible source seam at {cell:?} {side:?}"));
                    }
                } else if !edge.walking.is_empty() && !declared.contains(&(cell, side)) {
                    match spec.mode {
                        Mode::Endless => {
                            let name = format!("{}:{}:{side:?}", cell.0[0], cell.0[1]);
                            frontiers.insert(name, (cell, side));
                        }
                        _ => {
                            return Err(format!("undeclared open source seam at {cell:?} {side:?}"));
                        }
                    }
                }
            }
        }
        if spec.mode == Mode::Endless && frontiers.is_empty() {
            return Err("endless mode requires a source opening".to_owned());
        }
        let extents = std::array::from_fn::<_, 2, _>(|axis| {
            placed
                .keys()
                .map(|cell| cell.0[axis])
                .fold([i64::MAX, i64::MIN], |[lo, hi], v| [lo.min(v), hi.max(v)])
        });
        let mut rows = BTreeSet::new();
        for (id, &(cell, side)) in &frontiers {
            let axis = side.axis();
            let outward = usize::from(side.step()[axis] > 0);
            if cell.0[axis] != extents[axis][outward] {
                return Err(format!(
                    "{id}: no certified outward route from {cell:?} {side:?}"
                ));
            }
            let row = cell.0[1 - axis];
            if !rows.insert((side, row))
                || [-2, -1, 1, 2]
                    .into_iter()
                    .filter_map(|d| row.checked_add(d))
                    .any(|other| rows.contains(&(side, other)))
            {
                return Err(format!(
                    "{id}: outward route needs two empty rows between same-facing sockets"
                ));
            }
            if catalogue.variants_for(side.straight()).is_empty() {
                return Err(format!(
                    "{id}: missing repeatable {side:?}-facing source layout"
                ));
            }
        }
        let mut reached = BTreeSet::from([position]);
        let mut todo = vec![position];
        while let Some(cell) = todo.pop() {
            let variant = &catalogue.variants[&placed[&cell]];
            for side in Side::ALL {
                let next = cell.neighbour(side)?;
                if !variant.edge(side).walking.is_empty()
                    && placed.contains_key(&next)
                    && reached.insert(next)
                {
                    todo.push(next);
                }
            }
        }
        if reached.len() != placed.len() {
            return Err("authored source parts are disconnected from start_piece".to_owned());
        }
        Ok(Self {
            placed,
            frontiers,
            position,
        })
    }

    pub fn source_at(&self, cell: Cell) -> Option<&str> {
        self.placed.get(&cell).map(String::as_str)
    }

    pub fn position(&self) -> Cell {
        self.position
    }

    pub fn open_sockets(&self) -> impl Iterator<Item = (&str, Cell, Side)> {
        self.frontiers
            .iter()
            .map(|(id, &(cell, side))| (id.as_str(), cell, side))
    }
}
