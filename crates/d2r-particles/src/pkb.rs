//! Selected PKB 2.9 declarations and compiled program reader. Unknown objects remain raw.
use crate::{Error, Result, bytecode, fail, schema};
#[derive(Debug)]
pub struct Field<'a> {
    pub name: &'static str,
    pub kind: &'static str,
    pub bytes: &'a [u8],
}
#[derive(Debug)]
pub struct Object<'a> {
    pub uid: u32,
    pub kind: &'a str,
    pub body: &'a [u8],
    pub fields: Option<Vec<Field<'a>>>,
}
#[derive(Debug)]
pub struct Model<'a> {
    pub revision: u32,
    pub strings: Vec<&'a str>,
    pub objects: Vec<Object<'a>>,
}
fn u32le(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(i..i + 4)
            .ok_or_else(|| Error("PKB word truncated".into()))?
            .try_into()
            .unwrap(),
    ))
}
fn u16le(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(i..i + 2)
            .ok_or_else(|| Error("PKB half-word truncated".into()))?
            .try_into()
            .unwrap(),
    ))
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
                _ => return fail("unsupported PKB field type"),
            };
            match prefix {
                "bool" => Ok(n),
                "int" | "uint" | "float" => Ok(n * 4),
                _ => fail("unsupported PKB field type"),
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
                offset = offset
                    .checked_add(field_size(base, b, offset)?)
                    .ok_or_else(|| Error("PKB array overflow".into()))?;
            }
            return Ok(offset - start);
        }
        return count
            .checked_mul(width(base)?)
            .and_then(|n| n.checked_add(4))
            .ok_or_else(|| Error("PKB array overflow".into()));
    }
    if kind == "string_localized" {
        return (u32le(b, start)? as usize)
            .checked_mul(8)
            .and_then(|n| n.checked_add(4))
            .ok_or_else(|| Error("PKB localized overflow".into()));
    }
    width(kind)
}
pub fn read(bytes: &[u8]) -> Result<Model<'_>> {
    if bytes.len() < 28
        || bytes[..4] != [0x11, 0x0b, 0, 0xca]
        || bytes[4..7] != [2, 9, 5]
        || bytes[7] > 1
    {
        return fail("unsupported PKB header/version/generator");
    }
    let count = u32le(bytes, 12)? as usize;
    let type_count = u32le(bytes, 16)? as usize;
    let string_offset = u32le(bytes, 20)? as usize;
    let object_start = 28usize
        .checked_add(
            type_count
                .checked_mul(8)
                .ok_or_else(|| Error("PKB type overflow".into()))?,
        )
        .ok_or_else(|| Error("PKB type overflow".into()))?;
    if object_start > string_offset
        || string_offset >= bytes.len()
        || count > (string_offset - object_start) / 11
    {
        return fail("PKB table/object bounds");
    }
    let string_count = u32le(bytes, string_offset)? as usize;
    let mut offset = string_offset + 4;
    if string_count > bytes.len() - offset {
        return fail("PKB string count bound");
    }
    let mut strings = Vec::with_capacity(string_count);
    for _ in 0..string_count {
        let first = *bytes
            .get(offset)
            .ok_or_else(|| Error("PKB string truncated".into()))?;
        offset += 1;
        let size = if first & 128 == 0 {
            first as usize
        } else {
            let second = *bytes
                .get(offset)
                .ok_or_else(|| Error("PKB string header truncated".into()))?;
            offset += 1;
            ((first as usize & 127) << 8) | second as usize
        };
        let end = offset
            .checked_add(size)
            .ok_or_else(|| Error("PKB string overflow".into()))?;
        strings.push(
            std::str::from_utf8(
                bytes
                    .get(offset..end)
                    .ok_or_else(|| Error("PKB string bytes truncated".into()))?,
            )
            .map_err(|e| Error(e.to_string()))?,
        );
        offset = end;
    }
    let mut types = Vec::with_capacity(type_count);
    for i in 0..type_count {
        types.push(
            *strings
                .get(u32le(bytes, 28 + i * 8)? as usize)
                .ok_or_else(|| Error("PKB type string out of bounds".into()))?,
        );
    }
    offset = object_start;
    let mut objects = Vec::with_capacity(count);
    for index in 0..count {
        let length = u32le(bytes, offset)? as usize;
        offset += 4;
        let end = offset
            .checked_add(length)
            .ok_or_else(|| Error("PKB object overflow".into()))?;
        if end > string_offset || length < 7 {
            return fail("PKB object bounds");
        }
        let body = &bytes[offset..end];
        let kind = *types
            .get(u32le(body, 1)? as usize)
            .ok_or_else(|| Error("PKB handler out of bounds".into()))?;
        let fields = if let Some(schema) = schema::schema(kind) {
            let mut fields = Vec::new();
            let mut cursor = 7;
            for _ in 0..u16le(body, 5)? {
                let id = u16le(body, cursor)? as usize;
                cursor += 2;
                let &(name, kind) = schema
                    .get(id)
                    .ok_or_else(|| Error("PKB field id out of schema".into()))?;
                let size = field_size(kind, body, cursor)?;
                let stop = cursor
                    .checked_add(size)
                    .ok_or_else(|| Error("PKB field overflow".into()))?;
                let data = body
                    .get(cursor..stop)
                    .ok_or_else(|| Error("PKB field truncated".into()))?;
                fields.push(Field {
                    name,
                    kind,
                    bytes: data,
                });
                cursor = stop;
            }
            if cursor != body.len() {
                return fail("PKB decoded object has trailing bytes");
            }
            Some(fields)
        } else {
            None
        };
        objects.push(Object {
            uid: index as u32 + 1,
            kind,
            body,
            fields,
        });
        offset = end;
    }
    if offset != string_offset {
        return fail("PKB object region has trailing bytes");
    }
    Ok(Model {
        revision: u32le(bytes, 8)?,
        strings,
        objects,
    })
}
impl<'a> Object<'a> {
    pub fn field(&self, name: &str) -> Result<&Field<'a>> {
        self.fields
            .as_ref()
            .and_then(|f| f.iter().find(|f| f.name == name))
            .ok_or_else(|| Error(format!("required original field {name} absent/unsupported")))
    }
    pub fn word(&self, name: &str) -> Result<u32> {
        let f = self.field(name)?;
        if f.bytes.len() != 4 {
            return fail("expected scalar field");
        }
        u32le(f.bytes, 0)
    }
}
impl Field<'_> {
    pub fn words(&self) -> Result<Vec<u32>> {
        if !self.kind.ends_with("[]") {
            return fail("expected array field");
        }
        let count = u32le(self.bytes, 0)? as usize;
        if count * 4 + 4 != self.bytes.len() {
            return fail("expected word array");
        }
        (0..count).map(|i| u32le(self.bytes, 4 + i * 4)).collect()
    }
}
impl<'a> Model<'a> {
    pub fn object(&self, uid: u32) -> Result<&Object<'a>> {
        uid.checked_sub(1)
            .and_then(|i| self.objects.get(i as usize))
            .ok_or_else(|| Error("PKB object link absent".into()))
    }
    pub fn text(&self, word: u32) -> Result<&'a str> {
        if word == u32::MAX {
            return Ok("");
        }
        self.strings
            .get(word as usize)
            .copied()
            .ok_or_else(|| Error("PKB string link absent".into()))
    }
    pub fn program(&self, uid: u32) -> Result<Program<'a>> {
        let o = self.object(uid)?;
        if o.kind != "CCompilerBlobCache" {
            return fail("expected original compiler blob");
        }
        let blob = o.field("Blob")?.bytes;
        let count = u32le(blob, 0)? as usize;
        if count * 4 + 4 != blob.len() {
            return fail("blob array bounds");
        }
        let body = &blob[4..];
        if body.len() < 36 {
            return fail("blob header truncated");
        }
        let code_end = 36usize
            .checked_add(u32le(body, 4)? as usize)
            .ok_or_else(|| Error("blob code overflow".into()))?;
        let const_end = code_end
            .checked_add(u32le(body, 12)? as usize)
            .ok_or_else(|| Error("blob constants overflow".into()))?;
        let code = body
            .get(36..code_end)
            .ok_or_else(|| Error("blob code truncated".into()))?;
        let constants = body
            .get(code_end..const_end)
            .ok_or_else(|| Error("blob constants truncated".into()))?;
        let names = o.field("RuntimeExternalNames")?.words()?;
        let meta = o.field("RuntimeExternalsBlob")?.words()?;
        let mut externals = Vec::new();
        for (slot, name) in names.iter().enumerate() {
            let name = self.text(*name)?;
            let values = meta
                .get(slot * 5..slot * 5 + 5)
                .ok_or_else(|| Error("external metadata truncated".into()))?;
            externals.push(External {
                name,
                slot: slot as u16,
                native_type: values[1],
                storage_size: values[2],
                access_mask: values[4],
            });
        }
        let functions = if let Some(f) = o.fields.as_ref().and_then(|fields| {
            fields
                .iter()
                .find(|f| f.name == "RuntimeExternalMangledCalls")
        }) {
            f.words()?
                .into_iter()
                .map(|id| self.text(id))
                .collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        Ok(Program {
            identifier: o
                .fields
                .as_ref()
                .and_then(|f| f.iter().find(|f| f.name == "Identifier"))
                .map(|f| u32le(f.bytes, 0))
                .transpose()?,
            code,
            constants,
            register_counts: std::array::from_fn(|i| u32le(body, 16 + i * 4).unwrap()),
            instructions: bytecode::decode(code)?,
            externals,
            functions,
        })
    }
}
#[derive(Debug)]
pub struct External<'a> {
    pub name: &'a str,
    pub slot: u16,
    pub native_type: u32,
    pub storage_size: u32,
    pub access_mask: u32,
}
#[derive(Debug)]
pub struct Program<'a> {
    pub identifier: Option<u32>,
    pub code: &'a [u8],
    pub constants: &'a [u8],
    pub register_counts: [u32; 5],
    pub instructions: Vec<bytecode::Instruction>,
    pub externals: Vec<External<'a>>,
    pub functions: Vec<&'a str>,
}
