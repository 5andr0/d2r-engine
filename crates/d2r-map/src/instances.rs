//! Lane 933: the runtime window instance list.
//!
//! What a visible window needs in memory besides the shared assets: its key, the clipped
//! terrain triangles and one record per object placement (game asset path, transform,
//! render-layer mask, shadow mask). Assets (model parts, raw vertices, textures, materials)
//! are resolved by game path from the original files through a shared, reference-counted
//! cache; terrain cache and grass inputs are derived per window on the GPU. Nothing camera-
//! dependent is stored: view rows and `normal @ view` are computed per frame.
//!
//! The list is rebuilt from the piece seed when a window comes into view (generator front
//! half) and dropped when it leaves view. The binary encoding below (`D2WI0001`) is the
//! cross-lane handoff form (producer -> renderer) and the on-disk form of fixtures; it is
//! a few KB per window plus the terrain patch.
use std::fmt;

pub const MAGIC: [u8; 8] = *b"D2WI0001";

/// One object placement owned by the window, in scene order.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Index into [`WindowInstances::assets`] (game model path).
    pub asset: u32,
    /// Index into [`WindowInstances::entities`] (receipt label: last transform-chain entity).
    pub entity: u32,
    /// Placement render-layer mask (`part.renderLayer & visible` selects parts).
    pub visible: u32,
    /// Placement `model.shadowMask` (None for room ground).
    pub shadow_mask: Option<u32>,
    /// Row-major world matrix (row 3 = translation), float64 as the generator computes it.
    pub world: [[f64; 4]; 4],
}

/// Instance list of one window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInstances {
    /// Window key in tiles (16 x 16 tiles = 160 HD units).
    pub key: [i32; 2],
    /// Game model paths referenced by `instances` (interned per window).
    pub assets: Vec<String>,
    /// Receipt labels referenced by `instances`.
    pub entities: Vec<String>,
    pub instances: Vec<Instance>,
    /// Clipped terrain triangles `[x, y, z, 0, nx, ny, nz]`.
    pub terrain_vertices: Vec<[f32; 7]>,
    pub terrain_indices: Vec<u32>,
}

#[derive(Debug)]
pub struct DecodeError(pub &'static str);
impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window instances: {}", self.0)
    }
}
impl std::error::Error for DecodeError {}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], DecodeError> {
        let e = self.at.checked_add(n).filter(|e| *e <= self.b.len()).ok_or(DecodeError("truncated"))?;
        let s = &self.b[self.at..e];
        self.at = e;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, DecodeError> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, max: u32) -> Result<usize, DecodeError> {
        let n = self.u32()?;
        if n > max {
            return Err(DecodeError("count bound"));
        }
        Ok(n as usize)
    }
    fn strings(&mut self) -> Result<Vec<String>, DecodeError> {
        let n = self.count(1 << 20)?;
        (0..n)
            .map(|_| {
                let len = self.count(1 << 16)?;
                String::from_utf8(self.take(len)?.to_vec()).map_err(|_| DecodeError("utf-8"))
            })
            .collect()
    }
}

impl WindowInstances {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(self.encoded_len());
        o.extend_from_slice(&MAGIC);
        for k in self.key {
            o.extend_from_slice(&k.to_le_bytes());
        }
        let strings = |o: &mut Vec<u8>, v: &[String]| {
            o.extend_from_slice(&(v.len() as u32).to_le_bytes());
            for s in v {
                o.extend_from_slice(&(s.len() as u32).to_le_bytes());
                o.extend_from_slice(s.as_bytes());
            }
        };
        strings(&mut o, &self.assets);
        strings(&mut o, &self.entities);
        o.extend_from_slice(&(self.instances.len() as u32).to_le_bytes());
        for i in &self.instances {
            for v in [i.asset, i.entity, i.visible, i.shadow_mask.is_some() as u32, i.shadow_mask.unwrap_or(0)] {
                o.extend_from_slice(&v.to_le_bytes());
            }
            for r in &i.world {
                for v in r {
                    o.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        o.extend_from_slice(&(self.terrain_vertices.len() as u32).to_le_bytes());
        for v in &self.terrain_vertices {
            for x in v {
                o.extend_from_slice(&x.to_le_bytes());
            }
        }
        o.extend_from_slice(&(self.terrain_indices.len() as u32).to_le_bytes());
        for i in &self.terrain_indices {
            o.extend_from_slice(&i.to_le_bytes());
        }
        o
    }
    pub fn encoded_len(&self) -> usize {
        let s = |v: &[String]| 4 + v.iter().map(|x| 4 + x.len()).sum::<usize>();
        8 + 8 + s(&self.assets) + s(&self.entities) + 4 + self.instances.len() * (20 + 128) + 4 + self.terrain_vertices.len() * 28 + 4 + self.terrain_indices.len() * 4
    }
    pub fn decode(b: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader { b, at: 0 };
        if r.take(8)? != MAGIC {
            return Err(DecodeError("magic"));
        }
        let key = [r.u32()? as i32, r.u32()? as i32];
        let assets = r.strings()?;
        let entities = r.strings()?;
        let n = r.count(1 << 20)?;
        let mut instances = Vec::with_capacity(n);
        for _ in 0..n {
            let (asset, entity, visible, has, mask) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
            if asset as usize >= assets.len() || entity as usize >= entities.len() || has > 1 {
                return Err(DecodeError("instance reference"));
            }
            let mut world = [[0f64; 4]; 4];
            for row in &mut world {
                for v in row.iter_mut() {
                    *v = r.f64()?;
                }
            }
            instances.push(Instance { asset, entity, visible, shadow_mask: (has == 1).then_some(mask), world });
        }
        let nv = r.count(4_000_000)?;
        let mut terrain_vertices = Vec::with_capacity(nv);
        for _ in 0..nv {
            let mut v = [0f32; 7];
            for x in &mut v {
                *x = r.f32()?;
            }
            terrain_vertices.push(v);
        }
        let ni = r.count(12_000_000)?;
        let terrain_indices = (0..ni).map(|_| r.u32()).collect::<Result<Vec<_>, _>>()?;
        if terrain_indices.len() % 3 != 0 || terrain_indices.iter().any(|i| *i as usize >= nv) {
            return Err(DecodeError("terrain indices"));
        }
        if r.at != b.len() {
            return Err(DecodeError("trailing bytes"));
        }
        Ok(Self { key, assets, entities, instances, terrain_vertices, terrain_indices })
    }
    /// Heap bytes held by this list (accounting).
    pub fn heap_bytes(&self) -> usize {
        let s = |v: &[String]| v.iter().map(|x| x.capacity() + std::mem::size_of::<String>()).sum::<usize>();
        s(&self.assets) + s(&self.entities) + self.instances.capacity() * std::mem::size_of::<Instance>() + self.terrain_vertices.capacity() * 28 + self.terrain_indices.capacity() * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let w = WindowInstances {
            key: [-16, 32],
            assets: vec!["data/hd/env/model/a.model".into()],
            entities: vec!["e".into()],
            instances: vec![Instance { asset: 0, entity: 0, visible: 3, shadow_mask: Some(7), world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [2272.5, 0.0, 262.1, 1.0]] }],
            terrain_vertices: vec![[0.0; 7]; 3],
            terrain_indices: vec![0, 1, 2],
        };
        let b = w.encode();
        assert_eq!(b.len(), w.encoded_len());
        assert_eq!(WindowInstances::decode(&b).unwrap(), w);
        assert!(WindowInstances::decode(&b[..b.len() - 1]).is_err());
    }
}
