//! Conditional append only. Explicit addresses are data; Rust never dereferences them.
use crate::{Error, Result, fail};
pub struct Row {
    pub active: bool,
    pub name: u32,
    pub key: u32,
    pub data: Vec<u8>,
    pub address: u64,
}
pub struct AppendContext<'a> {
    pub wrapper_present: bool,
    pub compiled_storage_present: bool,
    pub event_count: u32,
    pub rows: &'a mut [Row],
    pub baked_name: u32,
    pub payload_name: u32,
}
pub struct AppendInput {
    pub event_index: u32,
    pub baked_key: u32,
    pub payload_key: u32,
    pub index: u32,
    pub alias: bool,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AppendResult {
    pub outer_guard_passed: bool,
    pub descriptor_written: bool,
}
fn word(b: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(offset..offset + 4)
            .ok_or_else(|| Error("explicit header truncated".into()))?
            .try_into()
            .unwrap(),
    ))
}
pub fn append(c: AppendContext<'_>, i: AppendInput, output: &mut [u8]) -> Result<AppendResult> {
    let mut result = AppendResult::default();
    if !c.wrapper_present || !c.compiled_storage_present || i.event_index >= c.event_count {
        return Ok(result);
    }
    if output.len() < 4 {
        return fail("explicit output truncated");
    }
    result.outer_guard_passed = true;
    if !i.alias {
        output[..4].copy_from_slice(&i.baked_key.to_le_bytes());
    }
    let find = |name, key| {
        c.rows
            .iter()
            .position(|r| r.active && r.name == name && r.key == key)
    };
    let Some(b) = find(c.baked_name, i.baked_key) else {
        return Ok(result);
    };
    if word(&c.rows[b].data, 4)? == 0 {
        return Ok(result);
    }
    let Some(p) = find(c.payload_name, i.payload_key) else {
        return Ok(result);
    };
    if i.index >= word(&c.rows[b].data, 0)? {
        return Ok(result);
    }
    let offset = 16usize
        .checked_add(i.index as usize * 24)
        .ok_or_else(|| Error("descriptor overflow".into()))?;
    if offset + 24 > c.rows[b].data.len() || c.rows[p].data.len() < 16 {
        return fail("explicit buffer bounds");
    }
    let pointer = c.rows[p]
        .address
        .checked_add(16)
        .ok_or_else(|| Error("address overflow".into()))?;
    let payload: [u8; 12] = c.rows[p].data[..12].try_into().unwrap();
    c.rows[b].data[offset..offset + 8].copy_from_slice(&pointer.to_le_bytes());
    c.rows[b].data[offset + 8..offset + 20].copy_from_slice(&payload);
    result.descriptor_written = true;
    Ok(result)
}
