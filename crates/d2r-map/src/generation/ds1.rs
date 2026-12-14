//! Minimal reader for original D2 `.ds1` room files (versions 8..=18).
//!
//! Mirrors the layer walk of `artifacts/blood-moor-map-worker/inventory_ds1.py`, which
//! produced the tables compiled into PieceGenerator.cpp: header, tile-file names, wall
//! layers (each a wall + orientation pair), floor layers, one shadow layer, an optional
//! substitution tag layer, then preset objects. Bytes after the objects are kept as the
//! trailing block that carries the substitution groups.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LayerKind {
    /// Wall layer stream; even `index` = wall, odd `index` = orientation (tile type).
    Wall,
    Floor,
    Shadow,
    Tag,
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub kind: LayerKind,
    pub index: usize,
    pub values: Vec<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct Object {
    pub kind: u32,
    pub id: u32,
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Ds1 {
    pub version: u32,
    pub width: i32,
    pub height: i32,
    /// Substitution type (`tag` in inventory_ds1.py; becomes `nSubstMethod`).
    pub tag: u32,
    pub layers: Vec<Layer>,
    pub objects: Vec<Object>,
    /// Offset of the first byte after the object list.
    pub trailing_offset: usize,
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u32(&mut self) -> Result<u32, String> {
        let s = self
            .b
            .get(self.at..self.at + 4)
            .ok_or_else(|| format!("ds1 truncated at {}", self.at))?;
        self.at += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

impl Ds1 {
    pub fn parse(b: &[u8]) -> Result<Self, String> {
        let mut c = Cursor { b, at: 0 };
        let v = c.u32()?;
        if !(8..=18).contains(&v) {
            return Err(format!("unsupported ds1 version {v}"));
        }
        let w = c.u32()? as i32 + 1;
        let h = c.u32()? as i32 + 1;
        if v >= 8 {
            c.u32()?; // act
        }
        let tag = if v >= 10 { c.u32()? } else { 0 };
        let files = c.u32()?;
        for _ in 0..files {
            let rel = b[c.at..]
                .iter()
                .position(|&x| x == 0)
                .ok_or("ds1 tile file name unterminated")?;
            c.at += rel + 1;
        }
        if (9..14).contains(&v) {
            c.at += 8;
        }
        let nw = c.u32()? as usize;
        let nf = if v >= 16 { c.u32()? as usize } else { 1 };
        let cells = (w * h) as usize;
        let mut layers = Vec::new();
        let tag_layers = usize::from(tag == 1 || tag == 2);
        for (kind, count) in [
            (LayerKind::Wall, nw * 2),
            (LayerKind::Floor, nf),
            (LayerKind::Shadow, 1),
            (LayerKind::Tag, tag_layers),
        ] {
            for index in 0..count {
                let mut values = Vec::with_capacity(cells);
                for _ in 0..cells {
                    values.push(c.u32()?);
                }
                layers.push(Layer { kind: kind.clone(), index, values });
            }
        }
        let count = c.u32()?;
        let mut objects = Vec::new();
        for _ in 0..count {
            let a = [c.u32()?, c.u32()?, c.u32()?, c.u32()?, c.u32()?];
            objects.push(Object { kind: a[0], id: a[1], x: a[2], y: a[3] });
        }
        Ok(Self {
            version: v,
            width: w,
            height: h,
            tag,
            layers,
            objects,
            trailing_offset: c.at,
        })
    }

    pub fn layer(&self, kind: LayerKind, index: usize) -> Option<&Layer> {
        self.layers.iter().find(|l| l.kind == kind && l.index == index)
    }
}
