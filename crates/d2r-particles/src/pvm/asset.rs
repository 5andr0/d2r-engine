//! PKB 2.9.5 object model with every v29 handler decoded (owned, immutable).
//! Same field-id/size rules as the frozen reader (`pkb_reader.cpp`) and `crate::pkb`.
use super::schema29;
use crate::{Error, Result, fail};
use std::borrow::{Borrow, Cow};
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// Inline-first byte storage for PKB field payloads: scalars up to 16 bytes (including all
/// `bool`/`int`/`uint`/`float`/`link`/`*2..*4`) stay inline with zero heap allocation.
#[derive(Clone)]
pub enum FieldBytes {
    Inline { len: u8, data: [u8; 16] },
    Heap(Box<[u8]>),
}

impl FieldBytes {
    #[inline]
    pub fn from_slice(bytes: &[u8]) -> Self {
        if bytes.len() <= 16 {
            let mut data = [0u8; 16];
            data[..bytes.len()].copy_from_slice(bytes);
            Self::Inline { len: bytes.len() as u8, data }
        } else {
            Self::Heap(bytes.into())
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { len, data } => &data[..*len as usize],
            Self::Heap(b) => b,
        }
    }

    pub fn push(&mut self, byte: u8) {
        let mut v = self.as_slice().to_vec();
        v.push(byte);
        *self = Self::from_slice(&v);
    }

    pub fn pop(&mut self) -> Option<u8> {
        let s = self.as_slice();
        let last = *s.last()?;
        *self = Self::from_slice(&s[..s.len() - 1]);
        Some(last)
    }
}

impl Default for FieldBytes {
    #[inline]
    fn default() -> Self {
        Self::Inline { len: 0, data: [0; 16] }
    }
}

impl Deref for FieldBytes {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for FieldBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Borrow<[u8]> for FieldBytes {
    #[inline]
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for FieldBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl PartialEq for FieldBytes {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for FieldBytes {}

impl PartialEq<[u8]> for FieldBytes {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for FieldBytes {
    #[inline]
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<Vec<u8>> for FieldBytes {
    #[inline]
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl From<&[u8]> for FieldBytes {
    #[inline]
    fn from(bytes: &[u8]) -> Self {
        Self::from_slice(bytes)
    }
}

impl From<Vec<u8>> for FieldBytes {
    #[inline]
    fn from(bytes: Vec<u8>) -> Self {
        if bytes.len() <= 16 {
            Self::from_slice(&bytes)
        } else {
            Self::Heap(bytes.into_boxed_slice())
        }
    }
}

/// Shared string field storage (`None` for empty strings; shares the PKB string table `Arc<str>`).
#[derive(Clone, Default)]
pub struct FieldString(Option<Arc<str>>);

impl FieldString {
    #[inline]
    pub fn from_arc(text: Option<Arc<str>>) -> Self {
        Self(text.filter(|s| !s.is_empty()))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        self.0.as_deref().unwrap_or("")
    }
}

impl Deref for FieldString {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for FieldString {
    #[inline]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for FieldString {
    #[inline]
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for FieldString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for FieldString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl PartialEq for FieldString {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}
impl Eq for FieldString {}

impl PartialEq<str> for FieldString {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for FieldString {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for FieldString {
    #[inline]
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl From<&str> for FieldString {
    fn from(s: &str) -> Self {
        if s.is_empty() { Self(None) } else { Self(Some(Arc::from(s))) }
    }
}

impl From<String> for FieldString {
    fn from(s: String) -> Self {
        if s.is_empty() { Self(None) } else { Self(Some(Arc::from(s))) }
    }
}

/// Compact string-list field storage (`None` when empty so non-list fields pay 8 bytes and zero heap allocs).
#[derive(Clone, Default)]
pub struct FieldStrings(Option<Box<Box<[String]>>>);

impl FieldStrings {
    #[inline]
    pub fn as_slice(&self) -> &[String] {
        self.0.as_deref().map_or(&[], |b| b.as_ref())
    }
}

impl Deref for FieldStrings {
    type Target = [String];
    #[inline]
    fn deref(&self) -> &[String] {
        self.as_slice()
    }
}

impl AsRef<[String]> for FieldStrings {
    #[inline]
    fn as_ref(&self) -> &[String] {
        self.as_slice()
    }
}

impl fmt::Debug for FieldStrings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl PartialEq for FieldStrings {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for FieldStrings {}

impl From<Vec<String>> for FieldStrings {
    fn from(v: Vec<String>) -> Self {
        if v.is_empty() { Self(None) } else { Self(Some(Box::new(v.into_boxed_slice()))) }
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Field {
    pub name: &'static str,
    pub kind: &'static str,
    pub bytes: FieldBytes,
    pub string: FieldString,
    pub strings: FieldStrings,
}

const _: () = assert!(std::mem::size_of::<Field>() == 80);

impl Field {
    pub fn new(name: &'static str, kind: &'static str, bytes: &[u8], string: &str, strings: Vec<String>) -> Self {
        Self {
            name,
            kind,
            bytes: FieldBytes::from_slice(bytes),
            string: FieldString::from(string),
            strings: FieldStrings::from(strings),
        }
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Object {
    /// 1-based object index (the link value).
    pub uid: u32,
    pub kind: Cow<'static, str>,
    pub fields: Vec<Field>,
}
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Model {
    pub version: (u8, u8, u8),
    pub revision: u32,
    pub objects: Vec<Object>,
}
/// shape_sampler: `D2R_SHAPE_V29=1` decodes Shape samplers with the previous v29 reference order (off switch for the
/// native registration order). prep HOOK packkey: public, so pack entry keys name the order in effect
/// (`packaging::pvm_params`).
pub fn shape_v29() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| shape_v29_from(std::env::var(SHAPE_V29_ENV).ok().as_deref()))
}
/// The switch of [`shape_v29`].
pub const SHAPE_V29_ENV: &str = "D2R_SHAPE_V29";
/// The decision of [`shape_v29`] for a `D2R_SHAPE_V29` value (`None` = unset): on only for exactly `1`.
pub fn shape_v29_from(value: Option<&str>) -> bool {
    value == Some("1")
}
/// mem-footprint 1212: each object's field list is allocated at its exact length (the field count is in the object
/// header) instead of growing by doubling. A `Field` is 104 bytes and a bound program keeps its whole `Model`
/// (`EffectProgram::model`); the camp census (Druid 1080p) had about 0.9 GB of the heap in blocks of 257 B to 1 KiB,
/// most of them these lists. Same fields, same order. `D2R_PKB_EXACT=0` grows them as before (read once).
pub fn exact_fields() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| exact_fields_from(std::env::var(EXACT_FIELDS_ENV).ok().as_deref()))
}
/// The switch of [`exact_fields`].
pub const EXACT_FIELDS_ENV: &str = "D2R_PKB_EXACT";
/// The decision of [`exact_fields`] for a `D2R_PKB_EXACT` value (`None` = unset): off only for `0`.
pub fn exact_fields_from(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}
fn u32le(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).ok_or_else(|| Error("PKB word truncated".into()))?.try_into().unwrap()))
}
fn u16le(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(i..i + 2).ok_or_else(|| Error("PKB half-word truncated".into()))?.try_into().unwrap()))
}
fn width(kind: &str) -> Result<usize> {
    match kind {
        "bool" => Ok(1),
        "int" | "uint" | "float" | "link" | "string" | "string_unicode" | "unknown" => Ok(4),
        _ => {
            let (prefix, last) = kind.split_at(kind.len().saturating_sub(1));
            let n = match last {
                "2" => 2,
                "3" => 3,
                "4" => 4,
                _ => return fail(&format!("unsupported PKB field type {kind}")),
            };
            match prefix {
                "bool" => Ok(n),
                "int" | "uint" | "float" => Ok(n * 4),
                _ => fail(&format!("unsupported PKB field type {kind}")),
            }
        }
    }
}
fn field_size(kind: &str, b: &[u8], start: usize) -> Result<usize> {
    if let Some(base) = kind.strip_suffix("[]") {
        let count = u32le(b, start)? as usize;
        if base == "string_localized" {
            let mut offset = start + 4;
            for _ in 0..count {
                offset += field_size(base, b, offset)?;
            }
            return Ok(offset - start);
        }
        return Ok(count * width(base)? + 4);
    }
    if kind == "string_localized" {
        return Ok(u32le(b, start)? as usize * 8 + 4);
    }
    width(kind)
}
impl Model {
    pub fn read(bytes: &[u8]) -> Result<Model> {
        Self::read_with_capacity_policy(bytes, exact_fields())
    }

    fn read_with_capacity_policy(bytes: &[u8], exact: bool) -> Result<Model> {
        if bytes.len() < 28 || bytes[..4] != [0x11, 0x0b, 0, 0xca] || bytes[4..7] != [2, 9, 5] || bytes[7] > 1 {
            return fail("unsupported PKB header/version/generator (2.9.5 only)");
        }
        let count = u32le(bytes, 12)? as usize;
        let type_count = u32le(bytes, 16)? as usize;
        let string_offset = u32le(bytes, 20)? as usize;
        let object_start = 28 + type_count * 8;
        if object_start > string_offset || string_offset >= bytes.len() {
            return fail("PKB table/object bounds");
        }
        let string_count = u32le(bytes, string_offset)? as usize;
        let mut offset = string_offset + 4;
        let mut strings: Vec<Option<Arc<str>>> = Vec::with_capacity(string_count);
        for _ in 0..string_count {
            let first = *bytes.get(offset).ok_or_else(|| Error("PKB string truncated".into()))?;
            offset += 1;
            let size = if first & 128 == 0 {
                first as usize
            } else {
                let second = *bytes.get(offset).ok_or_else(|| Error("PKB string header truncated".into()))?;
                offset += 1;
                ((first as usize & 127) << 8) | second as usize
            };
            let s = bytes.get(offset..offset + size).ok_or_else(|| Error("PKB string bytes truncated".into()))?;
            if s.is_empty() {
                strings.push(None);
            } else {
                strings.push(Some(Arc::from(String::from_utf8_lossy(s).as_ref())));
            }
            offset += size;
        }
        let mut types: Vec<Cow<'static, str>> = Vec::with_capacity(type_count);
        for i in 0..type_count {
            let sid = u32le(bytes, 28 + i * 8)? as usize;
            let s = strings.get(sid).ok_or_else(|| Error("PKB type string".into()))?;
            types.push(schema29::intern_kind(s.as_deref().unwrap_or("")));
        }
        let text_arc = |w: u32| -> Option<Arc<str>> {
            if w == u32::MAX {
                None
            } else {
                strings.get(w as usize).and_then(|s| s.as_ref().map(Arc::clone))
            }
        };
        let text_owned = |w: u32| -> String {
            if w == u32::MAX {
                String::new()
            } else {
                strings.get(w as usize).and_then(|s| s.as_deref()).unwrap_or("").to_owned()
            }
        };
        offset = object_start;
        let mut objects = Vec::with_capacity(count);
        for index in 0..count {
            let length = u32le(bytes, offset)? as usize;
            offset += 4;
            let end = offset + length;
            if end > string_offset || length < 7 {
                return fail("PKB object bounds");
            }
            let body = &bytes[offset..end];
            let kind = types.get(u32le(body, 1)? as usize).cloned().ok_or_else(|| Error("PKB handler".into()))?;
            // D2R_SOURCE_TURBULENCE is part of the live_particles flag set: D2R registration for turbulence.
            let schema = if kind == "CParticleNodeSamplerData_Turbulence" {
                Some(schema29::D2R_TURBULENCE)
            } else if kind == "CParticleNodeSamplerData_Shape" && shape_v29() {
                Some(schema29::V29_SHAPE)
            } else {
                schema29::schema(&kind)
            };
            let mut fields = Vec::new();
            if let Some(schema) = schema {
                let mut cursor = 7;
                let n = u16le(body, 5)?;
                if exact {
                    fields.reserve_exact(n as usize);
                }
                for _ in 0..n {
                    let id = u16le(body, cursor)? as usize;
                    cursor += 2;
                    let &(name, fkind) = schema.get(id).ok_or_else(|| Error(format!("PKB field id {id} out of schema {kind}")))?;
                    let size = field_size(fkind, body, cursor)?;
                    let slice = body.get(cursor..cursor + size).ok_or_else(|| Error("PKB field truncated".into()))?;
                    let string = if fkind == "string" || fkind == "string_unicode" {
                        FieldString::from_arc(text_arc(u32le(slice, 0)?))
                    } else {
                        FieldString::default()
                    };
                    let strings = if fkind == "string[]" || fkind == "string_unicode[]" {
                        let n = u32le(slice, 0)? as usize;
                        FieldStrings::from((0..n).map(|e| u32le(slice, 4 + e * 4).map(text_owned)).collect::<Result<Vec<_>>>()?)
                    } else {
                        FieldStrings::default()
                    };
                    fields.push(Field { name, kind: fkind, bytes: FieldBytes::from_slice(slice), string, strings });
                    cursor += size;
                }
                if cursor != body.len() {
                    return fail("PKB decoded object has trailing bytes");
                }
            }
            objects.push(Object { uid: index as u32 + 1, kind, fields });
            offset = end;
        }
        Ok(Model { version: (bytes[4], bytes[5], bytes[6]), revision: u32le(bytes, 8)?, objects })
    }
    /// Drop compiled bytecode/external symbol arrays from `CCompilerBlobCache` objects and parsed
    /// particle-input fields from `CLayerCompileCacheRendererParticleInput` objects once
    /// `EffectProgram::bind` has decoded them into `LayerProgram`. Preserves object indices, kinds,
    /// and `ClassName`/`Identifier` on backend caches.
    pub(crate) fn strip_decoded_blobs(&mut self) {
        for obj in &mut self.objects {
            if obj.kind == "CCompilerBlobCache" {
                obj.fields.retain(|f| matches!(f.name, "ClassName" | "Identifier"));
                obj.fields.shrink_to_fit();
            } else if obj.kind == "CLayerCompileCacheRendererParticleInput" {
                obj.fields = Vec::new();
            }
        }
    }
    /// `findObjectByUid`: 0 and 0xFFFFFFFF are null.
    pub fn object(&self, uid: u32) -> Option<&Object> {
        if uid == 0 || uid == u32::MAX {
            return None;
        }
        self.objects.get(uid as usize - 1)
    }
}
fn scalar<const N: usize>(b: &[u8]) -> Option<[u8; N]> {
    b.get(..N).map(|s| s.try_into().unwrap())
}
fn array_words(f: &Field) -> Vec<u32> {
    let bytes = f.bytes.as_slice();
    if bytes.len() < 4 {
        return Vec::new();
    }
    let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    if n == 0 || 4 + n * 4 > bytes.len() {
        return Vec::new();
    }
    (0..n).map(|i| u32::from_le_bytes(bytes[4 + i * 4..8 + i * 4].try_into().unwrap())).collect()
}
/// The frozen `object_accessors.cpp` helpers (type-checked, optional).
impl Object {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
    pub fn bool_(&self, name: &str) -> Option<bool> {
        self.field(name).filter(|f| f.kind == "bool" && !f.bytes.is_empty()).map(|f| f.bytes[0] != 0)
    }
    pub fn int(&self, name: &str) -> Option<i32> {
        self.field(name).filter(|f| f.kind == "int").and_then(|f| scalar::<4>(&f.bytes)).map(i32::from_le_bytes)
    }
    pub fn uint(&self, name: &str) -> Option<u32> {
        self.field(name).filter(|f| f.kind == "uint").and_then(|f| scalar::<4>(&f.bytes)).map(u32::from_le_bytes)
    }
    pub fn float(&self, name: &str) -> Option<f32> {
        self.field(name).filter(|f| f.kind == "float").and_then(|f| scalar::<4>(&f.bytes)).map(f32::from_le_bytes)
    }
    pub fn link(&self, name: &str) -> Option<u32> {
        self.field(name).filter(|f| f.kind == "link").and_then(|f| scalar::<4>(&f.bytes)).map(u32::from_le_bytes).filter(|v| *v != 0 && *v != u32::MAX)
    }
    pub fn links(&self, name: &str) -> Vec<u32> {
        self.field(name).filter(|f| f.kind == "link[]").map(array_words).unwrap_or_default()
    }
    pub fn floats(&self, name: &str) -> Vec<f32> {
        self.field(name).filter(|f| f.kind == "float[]").map(|f| array_words(f).into_iter().map(f32::from_bits).collect()).unwrap_or_default()
    }
    pub fn uints(&self, name: &str) -> Vec<u32> {
        self.field(name).filter(|f| matches!(f.kind, "uint[]" | "int[]" | "u32[]" | "link[]" | "unknown[]")).map(array_words).unwrap_or_default()
    }
    pub fn string(&self, name: &str) -> &str {
        self.field(name).filter(|f| f.kind == "string" || f.kind == "string_unicode").map(|f| f.string.as_str()).unwrap_or("")
    }
    pub fn strings(&self, name: &str) -> &[String] {
        self.field(name).filter(|f| f.kind == "string[]" || f.kind == "string_unicode[]").map(|f| f.strings.as_slice()).unwrap_or(&[])
    }
    pub fn bytes(&self, name: &str) -> &[u8] {
        self.field(name).map(|f| f.bytes.as_slice()).unwrap_or(&[])
    }
    /// `$%08X` uid string used by captures and the layer `sourceUid`.
    pub fn uid_string(&self) -> String {
        format!("${:08X}", self.uid)
    }
    /// Whether `s` is this object's [`Self::uid_string`], without building the string (loadperf: the loaders
    /// search the object list per layer, and formatting every object's uid was a third of the effect load).
    pub fn uid_is(&self, s: &str) -> bool {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut text = [b'$'; 9];
        for (i, c) in text[1..].iter_mut().enumerate() {
            *c = HEX[(self.uid >> (28 - 4 * i) & 15) as usize];
        }
        s.as_bytes() == text
    }
}

#[cfg(test)]
mod exact_fields_tests {
    #[test]
    fn switch_values() {
        assert!(super::exact_fields_from(None));
        assert!(super::exact_fields_from(Some("1")));
        assert!(!super::exact_fields_from(Some("0")));
    }

    #[test]
    fn compact_field_size_and_blob_strip() {
        assert_eq!(std::mem::size_of::<super::Field>(), 80);
        let inline = super::Field::new("Identifier", "uint", &5u32.to_le_bytes(), "", Vec::new());
        assert_eq!(inline.name, "Identifier");
        assert_eq!(inline.kind, "uint");
        assert_eq!(inline.bytes.as_slice(), &5u32.to_le_bytes());
        assert!(matches!(inline.bytes, super::FieldBytes::Inline { .. }));

        let mut model = super::Model {
            version: (2, 9, 5),
            revision: 0,
            objects: vec![
                super::Object {
                    uid: 1,
                    kind: std::borrow::Cow::Borrowed("CCompilerBlobCache"),
                    fields: vec![
                        super::Field::new("ClassName", "string", &0u32.to_le_bytes(), "CCompilerBlobCache", Vec::new()),
                        super::Field::new("Identifier", "uint", &5u32.to_le_bytes(), "", Vec::new()),
                        super::Field::new("Blob", "unknown[]", &[0u8; 256], "", Vec::new()),
                        super::Field::new("RuntimeExternalNames", "string[]", &0u32.to_le_bytes(), "", vec!["a".into()]),
                    ],
                },
                super::Object {
                    uid: 2,
                    kind: std::borrow::Cow::Borrowed("CLayerCompileCacheRendererParticleInput"),
                    fields: vec![
                        super::Field::new("Semantic", "uint", &1u32.to_le_bytes(), "", Vec::new()),
                    ],
                },
            ],
        };
        model.strip_decoded_blobs();
        let obj = &model.objects[0];
        assert_eq!(obj.uint("Identifier"), Some(5));
        assert_eq!(obj.string("ClassName"), "CCompilerBlobCache");
        assert!(obj.field("Blob").is_none());
        assert!(obj.field("RuntimeExternalNames").is_none());
        assert_eq!(obj.fields.capacity(), obj.fields.len());
        assert_eq!(model.objects[1].kind, "CLayerCompileCacheRendererParticleInput");
        assert!(model.objects[1].fields.is_empty());
        assert_eq!(model.objects[1].fields.capacity(), 0);
    }

    /// On the installed game files (`D2R_GAME_FILES`), every original `.particles` program: with the switch in its
    /// default every object's field list is exactly as long as its fields, and the fields are those of the growing
    /// path (same names, kinds and bytes; the reader is the same loop).
    #[test]
    fn field_lists_are_exact() {
        let gf = d2r_assets::gamefiles::require();
        let paths: Vec<String> = gf.paths().filter(|p| p.ends_with(".particles")).map(|p| p.to_string()).collect();
        assert!(paths.len() > 100, "{} programs", paths.len());
        let (mut objects, mut fields, mut reserved, mut grown, mut decoded) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for rel in &paths {
            let bytes = gf.read_io(rel).unwrap();
            let exact = super::Model::read_with_capacity_policy(&bytes, true);
            let baseline = super::Model::read_with_capacity_policy(&bytes, false);
            assert!(exact == baseline, "{rel}: field capacity policy changed the decoded model or error");
            let m = match exact {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("exact_fields: both decoders rejected {rel}: {e}");
                    continue;
                }
            };
            decoded += 1;
            let baseline = baseline.unwrap();
            for (o, old) in m.objects.iter().zip(&baseline.objects) {
                objects += 1;
                fields += o.fields.len();
                reserved += o.fields.capacity() * std::mem::size_of::<super::Field>();
                grown += old.fields.capacity() * std::mem::size_of::<super::Field>();
                assert_eq!(o.fields.capacity(), o.fields.len(), "{rel} {}", o.kind);
            }
        }
        assert!(decoded > 100 && reserved < grown, "{decoded} decoded, {reserved} exact vs {grown} growing");
        eprintln!("exact_fields: {decoded}/{} programs, {objects} objects, {fields} fields, field lists {:.1} -> {:.1} MiB",
            paths.len(), grown as f64 / 1048576.0, reserved as f64 / 1048576.0);
    }
}

#[cfg(test)]
mod uid_tests {
    use super::Object;
    use std::borrow::Cow;

    #[test]
    fn uid_is_matches_exactly_the_uid_string() {
        for uid in [0u32, 1, 9, 0xA, 0xABCDEF, 0x1234_5678, 0x9ABC_DEF0, u32::MAX] {
            let o = Object { uid, kind: Cow::Borrowed(""), fields: vec![] };
            let s = o.uid_string();
            assert!(o.uid_is(&s), "{s}");
            assert!(!o.uid_is(&s.to_lowercase()) || s == s.to_lowercase());
            assert!(!o.uid_is(&s[1..]) && !o.uid_is(&format!("{s}0")) && !o.uid_is(""));
            assert!(!Object { uid: uid ^ 0x10, kind: Cow::Borrowed(""), fields: vec![] }.uid_is(&s));
        }
    }
}
