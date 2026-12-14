//! PKB 2.9.5 object model with every v29 handler decoded (owned, immutable).
//! Same field-id/size rules as the frozen reader (`pkb_reader.cpp`) and `crate::pkb`.
use super::schema29;
use crate::{Error, Result, fail};

#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Field {
    pub name: &'static str,
    pub kind: &'static str,
    pub bytes: Vec<u8>,
    /// Resolved `string`/`string_unicode` value.
    pub string: String,
    /// Resolved `string[]` values.
    pub strings: Vec<String>,
}
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Object {
    /// 1-based object index (the link value).
    pub uid: u32,
    pub kind: String,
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
        let mut strings = Vec::with_capacity(string_count);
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
            strings.push(String::from_utf8_lossy(s).into_owned());
            offset += size;
        }
        let mut types = Vec::with_capacity(type_count);
        for i in 0..type_count {
            types.push(strings.get(u32le(bytes, 28 + i * 8)? as usize).cloned().ok_or_else(|| Error("PKB type string".into()))?);
        }
        let text = |w: u32| -> String { if w == u32::MAX { String::new() } else { strings.get(w as usize).cloned().unwrap_or_default() } };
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
                    let data = body.get(cursor..cursor + size).ok_or_else(|| Error("PKB field truncated".into()))?.to_vec();
                    let mut f = Field { name, kind: fkind, bytes: data, string: String::new(), strings: Vec::new() };
                    if fkind == "string" || fkind == "string_unicode" {
                        f.string = text(u32le(&f.bytes, 0)?);
                    } else if fkind == "string[]" || fkind == "string_unicode[]" {
                        let n = u32le(&f.bytes, 0)? as usize;
                        f.strings = (0..n).map(|e| u32le(&f.bytes, 4 + e * 4).map(text)).collect::<Result<_>>()?;
                    }
                    fields.push(f);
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
    if f.bytes.len() < 4 {
        return Vec::new();
    }
    let n = u32::from_le_bytes(f.bytes[..4].try_into().unwrap()) as usize;
    if n == 0 || 4 + n * 4 > f.bytes.len() {
        return Vec::new();
    }
    (0..n).map(|i| u32::from_le_bytes(f.bytes[4 + i * 4..8 + i * 4].try_into().unwrap())).collect()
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

    #[test]
    fn uid_is_matches_exactly_the_uid_string() {
        for uid in [0u32, 1, 9, 0xA, 0xABCDEF, 0x1234_5678, 0x9ABC_DEF0, u32::MAX] {
            let o = Object { uid, kind: String::new(), fields: vec![] };
            let s = o.uid_string();
            assert!(o.uid_is(&s), "{s}");
            assert!(!o.uid_is(&s.to_lowercase()) || s == s.to_lowercase());
            assert!(!o.uid_is(&s[1..]) && !o.uid_is(&format!("{s}0")) && !o.uid_is(""));
            assert!(!Object { uid: uid ^ 0x10, kind: String::new(), fields: vec![] }.uid_is(&s));
        }
    }
}
