//! Bounds-checked original IR/CBEM reader. Normalized opcode numbers match the frozen decoder.
use crate::{Error, Result};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: usize,
    pub opcode: u8,
    pub operands: Vec<u32>,
    pub extra: Vec<u32>,
}
struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}
impl Cursor<'_> {
    fn read(&mut self, count: usize) -> Result<u32> {
        let end = self
            .offset
            .checked_add(count)
            .ok_or_else(|| Error("bytecode overflow".into()))?;
        let bytes = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| Error(format!("truncated bytecode at {}", self.offset)))?;
        let mut word = [0; 4];
        word[..count].copy_from_slice(bytes);
        self.offset = end;
        Ok(u32::from_le_bytes(word))
    }
}
pub fn decode(bytes: &[u8]) -> Result<Vec<Instruction>> {
    let mut c = Cursor { bytes, offset: 0 };
    let mut out = Vec::new();
    while c.offset < bytes.len() {
        let offset = c.offset;
        let raw = c.read(1)? as u8;
        let opcode = match raw {
            0x69 => 0x43,
            0x6a => 0x44,
            0x6c => 0x4b,
            0x6d => 0x4c,
            0x6e => 0x4d,
            0x77 => 0x4f,
            0x78 => 0x50,
            0x79 => 0x51,
            0x7a => 0x52,
            0x7b => 0x53,
            x => x,
        };
        let mut i = Instruction {
            offset,
            opcode,
            operands: Vec::new(),
            extra: Vec::new(),
        };
        let n = match opcode {
            0x42 | 0x7d => 0,
            0x7c => {
                c.read(1)?;
                0
            }
            0x43 | 0x44 => {
                i.operands.push(c.read(4)?);
                i.operands.push(c.read(2)?);
                0
            }
            0x6b => {
                i.operands.push(c.read(2)?);
                0
            }
            0x4a | 0x4b | 0x6f => 2,
            0x71..=0x74 => 3,
            0x52 | 0x75 => 4,
            0x76 => 5,
            0x4e | 0x50 | 0x70 => {
                i.operands.push(c.read(1)?);
                3
            }
            0x4f => {
                i.operands.push(c.read(1)?);
                2
            }
            0x51 => {
                i.operands.push(c.read(1)?);
                4
            }
            0x4d => {
                i.operands.push(c.read(3)?);
                2
            }
            0x4c => {
                let argc = c.read(1)?;
                i.operands.extend([argc, c.read(4)?]);
                for _ in 0..=argc {
                    i.extra.push(c.read(4)?);
                }
                0
            }
            0x53 => {
                let flags = c.read(1)?;
                let object = (c.read(2)? as i16 as i32) as u32;
                let function = c.read(2)?;
                let argc = c.read(1)?;
                let ret = c.read(4)?;
                i.operands.extend([flags, object, function, argc, ret]);
                for _ in 0..argc {
                    i.extra.extend([c.read(1)?, c.read(4)?]);
                }
                0
            }
            _ => return Err(Error(format!("unsupported opcode {raw:#x} at {offset}"))),
        };
        for _ in 0..n {
            i.operands.push(c.read(4)?);
        }
        out.push(i);
    }
    Ok(out)
}
