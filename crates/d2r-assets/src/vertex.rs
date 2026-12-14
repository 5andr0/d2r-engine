//! Original declared vertex rows, not reconstructed renderer vertices.
use crate::{
    Error, Result,
    gr2::{Node, Reader, half},
    require,
};
use std::{collections::BTreeSet, sync::Arc};
const MAX_BYTES: usize = 128 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawVertexField {
    pub name: String,
    /// Exact GR2 member kind, including normalization/packing distinction.
    pub original_kind: u32,
    /// Exact GR2 array value; zero denotes one scalar, as in the original format.
    pub array_len: u32,
    pub offset: u32,
    pub byte_size: u32,
}
impl RawVertexField {
    /// Original scalar kind name, when known. Unknown/nested kinds are not guessed.
    pub fn scalar_kind_name(&self) -> Option<&'static str> {
        Some(match self.original_kind {
            10 => "Real32",
            11 => "Int8",
            12 => "UInt8",
            13 => "BinormalInt8",
            14 => "NormalUInt8",
            15 => "Int16",
            16 => "UInt16",
            17 => "BinormalInt16",
            18 => "NormalUInt16",
            19 => "Int32",
            20 => "UInt32",
            21 => "Real16",
            _ => return None,
        })
    }
}
#[derive(Clone, Debug)]
pub struct RawVertexStream {
    bytes: Arc<[u8]>,
    count: u32,
    stride: u32,
    fields: Arc<[RawVertexField]>,
    source_contiguous: bool,
}
impl RawVertexStream {
    /// Checked source representation. This validates layout, not GPU declaration support.
    /// Unknown field kinds remain raw and fail the numeric accessor explicitly.
    pub fn new(
        bytes: Arc<[u8]>,
        count: u32,
        stride: u32,
        fields: Vec<RawVertexField>,
    ) -> Result<Self> {
        require(
            count > 0 && count <= 1_000_000 && stride > 0,
            "Invalid original vertex count/stride",
        )?;
        let expected = (count as usize)
            .checked_mul(stride as usize)
            .ok_or_else(|| Error("Vertex byte count overflow".into()))?;
        require(
            expected <= MAX_BYTES && bytes.len() == expected,
            "Original vertex byte count/limit mismatch",
        )?;
        require(
            !fields.is_empty() && fields.len() <= 1024,
            "Invalid original vertex field count",
        )?;
        let mut names = BTreeSet::new();
        let mut ranges = vec![];
        for f in &fields {
            require(
                !f.name.is_empty() && names.insert(f.name.as_str()),
                "Duplicate/empty original vertex field name",
            )?;
            require(
                f.array_len <= 1_000_000 && f.byte_size > 0,
                "Invalid original vertex field size/array",
            )?;
            let end = f
                .offset
                .checked_add(f.byte_size)
                .ok_or_else(|| Error("Vertex field range overflow".into()))?;
            require(end <= stride, "Original vertex field exceeds stride")?;
            if let Some(size) = scalar_size(f.original_kind) {
                let expected = (size as u64) * f.array_len.max(1) as u64;
                require(
                    expected == f.byte_size as u64,
                    "Original scalar vertex declaration size mismatch",
                )?;
            }
            ranges.push((f.offset, end));
        }
        ranges.sort_unstable();
        require(
            ranges.windows(2).all(|v| v[0].1 <= v[1].0),
            "Overlapping original vertex fields",
        )?;
        Ok(Self {
            bytes,
            count,
            stride,
            fields: fields.into(),
            source_contiguous: false,
        })
    }
    pub(crate) fn from_nodes(r: &mut Reader, nodes: &[Node]) -> Result<Self> {
        let first = *nodes
            .first()
            .ok_or_else(|| Error("Empty original vertex block".into()))?;
        let definition = r.definition(first.type_ref)?;
        let stride = definition.size;
        let length = (stride as usize)
            .checked_mul(nodes.len())
            .ok_or_else(|| Error("Original vertex byte count overflow".into()))?;
        require(
            stride > 0 && length <= MAX_BYTES,
            "Original vertex byte limit",
        )?;
        let fields = definition
            .members
            .into_iter()
            .map(|m| RawVertexField {
                name: m.name,
                original_kind: m.kind,
                array_len: m.array,
                offset: m.offset,
                byte_size: m.size,
            })
            .collect();
        let mut bytes = Vec::with_capacity(length);
        let mut contiguous = true;
        for (i, node) in nodes.iter().enumerate() {
            require(
                node.type_ref == first.type_ref,
                "Mixed original vertex type references",
            )?;
            let row = r.bytes(node.data, stride as usize)?;
            bytes.extend_from_slice(row);
            let expected = first.data.add(
                (i as u32)
                    .checked_mul(stride)
                    .ok_or_else(|| Error("Original vertex offset overflow".into()))?,
            )?;
            contiguous &= node.data == expected;
        }
        let mut stream = Self::new(bytes.into(), nodes.len() as u32, stride, fields)?;
        stream.source_contiguous = contiguous;
        Ok(stream)
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }
    pub fn count(&self) -> u32 {
        self.count
    }
    pub fn stride(&self) -> u32 {
        self.stride
    }
    pub fn fields(&self) -> &[RawVertexField] {
        &self.fields
    }
    /// False denotes source references flattened in original element order, not fabricated rows.
    pub fn source_contiguous(&self) -> bool {
        self.source_contiguous
    }
    pub fn row(&self, index: u32) -> Result<&[u8]> {
        require(index < self.count, "Original vertex index outside block")?;
        let at = index as usize * self.stride as usize;
        Ok(&self.bytes[at..at + self.stride as usize])
    }
    pub fn field(&self, name: &str) -> Result<&RawVertexField> {
        self.fields
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| Error(format!("Original vertex field missing: {name}")))
    }
    pub fn attribute_bytes(&self, index: u32, name: &str) -> Result<&[u8]> {
        let f = self.field(name)?;
        let row = self.row(index)?;
        Ok(&row[f.offset as usize..(f.offset + f.byte_size) as usize])
    }
    /// Decode every declared scalar lane using its source GR2 numeric kind. No mesh
    /// scale, normalization beyond that kind, direction normalization or handedness inference.
    pub fn attribute(&self, index: u32, name: &str) -> Result<Vec<f32>> {
        let f = self.field(name)?;
        let size = scalar_size(f.original_kind).ok_or_else(|| {
            Error(format!(
                "Unsupported numeric vertex declaration kind {} for {}",
                f.original_kind, f.name
            ))
        })?;
        let bytes = self.attribute_bytes(index, name)?;
        bytes
            .chunks_exact(size)
            .map(|b| decode_scalar(f.original_kind, b))
            .collect()
    }
}
/// Decode the first N declared lanes of a GR2 vertex attribute, padding missing lanes with zero.
pub fn attribute_lanes<const N: usize>(kind: u32, bytes: &[u8]) -> Result<[f32; N]> {
    let width = scalar_size(kind).ok_or_else(|| Error("GR2 nonnumeric field".into()))?;
    require(!bytes.is_empty() && bytes.len() % width == 0, "Invalid GR2 attribute size")?;
    let mut lanes = [0.0; N];
    for (lane, scalar) in lanes.iter_mut().zip(bytes.chunks_exact(width)) {
        *lane = decode_scalar(kind, scalar)?;
    }
    Ok(lanes)
}

fn scalar_size(kind: u32) -> Option<usize> {
    match kind {
        10 | 19 | 20 => Some(4),
        11..=14 => Some(1),
        15..=18 | 21 => Some(2),
        _ => None,
    }
}
fn decode_scalar(kind: u32, b: &[u8]) -> Result<f32> {
    let v = match kind {
        10 => f32::from_le_bytes(b.try_into().unwrap()),
        21 => half(u16::from_le_bytes(b.try_into().unwrap())),
        11 => b[0] as i8 as f32,
        12 => b[0] as f32,
        13 => (b[0] as i8 as f32 / 127.).max(-1.),
        14 => b[0] as f32 / 255.,
        15 => i16::from_le_bytes(b.try_into().unwrap()) as f32,
        16 => u16::from_le_bytes(b.try_into().unwrap()) as f32,
        17 => (i16::from_le_bytes(b.try_into().unwrap()) as f32 / 32767.).max(-1.),
        18 => u16::from_le_bytes(b.try_into().unwrap()) as f32 / 65535.,
        19 => i32::from_le_bytes(b.try_into().unwrap()) as f32,
        20 => u32::from_le_bytes(b.try_into().unwrap()) as f32,
        _ => return Err(Error("Unsupported numeric vertex declaration".into())),
    };
    require(v.is_finite(), "Nonfinite original vertex scalar")?;
    Ok(v)
}
