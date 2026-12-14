//! Exact portable prefix primitives. No callback defaults, unknown math no-ops or whole-VM claim.
use crate::{Error, Result, bytecode::Instruction, fail};
use std::collections::BTreeMap;
pub fn components(bank: u8) -> usize {
    match bank {
        0x21 | 0x09 | 0x1b | 0x26 => 2,
        0x22 | 0x1c | 0x04 => 3,
        0x23 | 0x1d | 0x25 => 4,
        _ => 1,
    }
}
#[derive(Debug, Clone, Copy)]
pub struct RegisterId {
    pub bank: u8,
    pub scope: u8,
    pub index: u16,
}
impl From<u32> for RegisterId {
    fn from(raw: u32) -> Self {
        let s = (raw >> 16) as u8;
        Self {
            bank: (raw >> 24) as u8,
            scope: (if s >= 0x20 { s >> 5 } else { s }) & 3,
            index: raw as u16,
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub words: [u32; 4],
    pub bank: u8,
    pub count: usize,
}
impl Value {
    pub fn scalar(x: f32) -> Self {
        Self {
            words: [x.to_bits(), 0, 0, 0],
            bank: 0x20,
            count: 1,
        }
    }
    pub fn floats(bank: u8, x: &[f32]) -> Self {
        let mut v = Self {
            bank,
            count: components(bank),
            ..Self::default()
        };
        for (i, x) in x.iter().enumerate() {
            v.words[i] = x.to_bits();
        }
        v
    }
    pub fn f(self, i: usize) -> f32 {
        f32::from_bits(self.words[i])
    }
}
pub struct Vm {
    pub constants: Vec<u8>,
    pub registers: [Vec<Value>; 4],
    pub externals: BTreeMap<u16, Value>,
    pub external_slots: BTreeMap<u16, u16>,
}
impl Vm {
    pub fn new(constants: Vec<u8>, register_counts: [usize; 4]) -> Self {
        Self {
            constants,
            registers: register_counts.map(|n| vec![Value::default(); n]),
            externals: BTreeMap::new(),
            external_slots: BTreeMap::new(),
        }
    }
    fn const_hit(&self, id: RegisterId) -> bool {
        id.scope == 0 && (id.index as usize * 32 + 16) <= self.constants.len()
    }
    pub fn read(&self, raw: u32) -> Result<Value> {
        if raw == u32::MAX {
            return Ok(Value::scalar(0.));
        }
        let id = RegisterId::from(raw);
        if self.const_hit(id) {
            let start = id.index as usize * 32;
            let words = std::array::from_fn(|i| {
                u32::from_le_bytes(
                    self.constants[start + i * 4..start + i * 4 + 4]
                        .try_into()
                        .unwrap(),
                )
            });
            return Ok(Value {
                words,
                bank: id.bank,
                count: components(id.bank),
            });
        }
        let mut value = *self.registers[id.scope as usize]
            .get(id.index as usize)
            .ok_or_else(|| Error("register out of range".into()))?;
        if value.count == 0 {
            value.bank = id.bank;
            value.count = components(id.bank);
        }
        Ok(value)
    }
    pub fn write(&mut self, raw: u32, mut value: Value) -> Result<()> {
        let id = RegisterId::from(raw);
        if self.const_hit(id) {
            return fail("write to constant");
        }
        if value.count == 0 {
            value.count = components(id.bank);
        }
        if value.bank == 0 {
            value.bank = id.bank;
        }
        *self.registers[id.scope as usize]
            .get_mut(id.index as usize)
            .ok_or_else(|| Error("register out of range".into()))? = value;
        Ok(())
    }
    fn slot(&self, raw: u32) -> Result<u16> {
        self.external_slots
            .get(&(raw as u16))
            .copied()
            .ok_or_else(|| Error("missing explicit external binding".into()))
    }
    pub fn step(&mut self, i: &Instruction) -> Result<()> {
        let o = &i.operands;
        let at = |n: usize| {
            o.get(n)
                .copied()
                .ok_or_else(|| Error("instruction operands missing".into()))
        };
        match i.opcode {
            0x42 | 0x7c | 0x7d => Ok(()),
            0x43 => {
                let dst = at(0)?;
                let slot = self.slot(at(1)?)?;
                let mut v = *self
                    .externals
                    .get(&slot)
                    .ok_or_else(|| Error("external absent".into()))?;
                if v.count == 0 {
                    v.bank = RegisterId::from(dst).bank;
                    v.count = components(v.bank);
                }
                self.write(dst, v)
            }
            0x44 => {
                let v = self.read(at(0)?)?;
                let slot = self.slot(at(1)?)?;
                if !self.externals.contains_key(&slot) {
                    return fail("external absent");
                }
                self.externals.insert(slot, v);
                Ok(())
            }
            0x6b => {
                let slot = self.slot(at(0)?)?;
                if !self.externals.contains_key(&slot) {
                    return fail("external absent");
                }
                self.externals.insert(slot, Value::scalar(0.));
                Ok(())
            }
            0x4a => {
                let dst = at(0)?;
                let mut v = self.read(at(1)?)?;
                v.bank = RegisterId::from(dst).bank;
                v.count = components(v.bank);
                self.write(dst, v)
            }
            0x4d => {
                let mask = at(0)?;
                let dst = at(1)?;
                let src = self.read(at(2)?)?;
                let bank = RegisterId::from(dst).bank;
                let mut v = Value {
                    bank,
                    count: components(bank),
                    ..Value::default()
                };
                let packed = ((mask >> 16 & 0xf0) << 4) | (mask >> 8 & 0xff);
                for k in 0..v.count {
                    let code = packed >> (3 * k) & 7;
                    v.words[k] = match code {
                        0..=3 => src.words[code as usize],
                        4 => 0,
                        5 => match bank {
                            2 => u32::MAX,
                            8 | 9 | 0x1a..=0x1d | 0x26 => 1,
                            _ => 1f32.to_bits(),
                        },
                        _ => return fail("unsupported swizzle code"),
                    };
                }
                self.write(dst, v)
            }
            0x6f => {
                let dst = at(0)?;
                let src = self.read(at(1)?)?;
                let bank = RegisterId::from(dst).bank;
                let mut value = Value {
                    bank,
                    count: components(bank),
                    ..Value::default()
                };
                value.words[..value.count].fill(src.words[0]);
                self.write(dst, value)
            }
            0x71..=0x74 => {
                let dst = at(0)?;
                let a = self.read(at(1)?)?;
                let b = self.read(at(2)?)?;
                let bank = RegisterId::from(dst).bank;
                if !matches!(bank, 0x20..=0x23 | 0x25) {
                    return fail("integer arithmetic not yet qualified");
                }
                let mut v = Value {
                    bank,
                    count: components(bank),
                    ..Value::default()
                };
                for k in 0..v.count {
                    v.words[k] = match i.opcode {
                        0x71 => a.f(k) + b.f(k),
                        0x72 => a.f(k) - b.f(k),
                        0x73 => a.f(k) * b.f(k),
                        _ => a.f(k) / b.f(k),
                    }
                    .to_bits();
                }
                self.write(dst, v)
            }
            0x4f => {
                let function = at(0)?;
                let dst = at(1)?;
                let a = self.read(at(2)?)?;
                let bank = RegisterId::from(dst).bank;
                let mut v = Value {
                    bank,
                    count: components(bank),
                    ..Value::default()
                };
                match function {
                    1 => {
                        for k in 0..v.count {
                            v.words[k] = (1. / a.f(k).abs().sqrt()).to_bits();
                        }
                    }
                    7 => {
                        for k in 0..v.count {
                            let x = if k / 2 < a.count { a.f(k / 2) } else { 0. };
                            let (s, c) = sin_cos(x);
                            v.words[k] = if k % 2 == 0 { s } else { c }.to_bits();
                        }
                    }
                    _ => return fail("unsupported unary math"),
                };
                self.write(dst, v)
            }
            0x50 => {
                if at(0)? != 29 {
                    return fail("unsupported binary math");
                }
                let dst = at(1)?;
                let a = self.read(at(2)?)?;
                let b = self.read(at(3)?)?;
                let mut dot = 0f32;
                for k in 0..a.count {
                    dot += a.f(k) * b.f(k);
                }
                self.write(dst, Value::scalar(dot))
            }
            _ => Err(Error(format!(
                "unsupported execution opcode {:#x} at {}",
                i.opcode, i.offset
            ))),
        }
    }
}
fn trunc(x: f32) -> i32 {
    if !(-2147483648.0..2147483648.0).contains(&x) {
        i32::MIN
    } else {
        x as i32
    }
}
/// Frozen scalar polynomial/order, deliberately not the platform sin/cos functions.
pub fn sin_cos(original: f32) -> (f32, f32) {
    let f = f32::from_bits;
    let mut x = f(original.to_bits() & 0x7fffffff);
    let overflow = if x < f(0x4b000000) { u32::MAX } else { 0 };
    let mut quadrant = trunc(x * f(0x3fa2f983));
    quadrant = quadrant.wrapping_add(1) & !1;
    let y = quadrant as f32;
    x = y * f(0xbf490000) + x;
    x = y * f(0xb97da000) + x;
    x = y * f(0xb3222169) + x;
    x = f(x.to_bits() & overflow);
    let poly = quadrant & 2 != 0;
    let sin_sign = 0x80000000 & (original.to_bits() ^ (quadrant as u32).wrapping_shl(29));
    let cos_sign = 0x80000000 & !((quadrant.wrapping_sub(2) as u32).wrapping_shl(29));
    let x2 = x * x;
    let x3 = x2 * x;
    let x4 = x2 * x2;
    let cr = x2 * f(0xbf000000) + 1.;
    let mut a = f(0x37ccf5ce);
    let mut b = f(0xb94ca1f9);
    a = a * x2 + f(0xbab6061a);
    b = b * x2 + f(0x3c08839e);
    a = a * x2 + f(0x3d2aaaa5);
    b = b * x2 + f(0xbe2aaaa3);
    a = a * x4 + cr;
    b = b * x3 + x;
    let (s, c) = if poly { (a, b) } else { (b, a) };
    (f(s.to_bits() ^ sin_sign), f(c.to_bits() ^ cos_sign))
}
