//! Exact reviewed Apply2 neutral-bit transport. No shared float/resource type or
//! original numeric operation changes. Only the complete indexed profile and
//! exact translated bytes are admitted by the display entrypoint.
use crate::{ShaderError, sha256};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const REVISION: &str = "accepted177-apply2-neutral-private-bits-output-identity-v1";
pub const SOURCE: &str = "73454a851b5e85d1353cdb03ab47c41d98ae72b469017a6e56c1dbd85aac4ee6";
pub const OUTPUT: &str = "77f9bc12f11d30be516931bc52a149afcd7482a9f60ad97ef9035ed8095abe50";
pub const REPORT_FINGERPRINT: &str =
    "597e5169a9c3ddff5a79407152fc73437c50ac7474fd03241667b32d9158206c";
#[derive(Clone, Debug)]
struct Inst {
    op: u16,
    a: Vec<u32>,
}
impl Inst {
    fn emit(&self, w: &mut Vec<u32>) {
        w.push((((self.a.len() + 1) as u32) << 16) | self.op as u32);
        w.extend(&self.a)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cast {
    pub source_instruction: usize,
    pub operand: usize,
    pub original_id: u32,
    pub result_id: u32,
    pub from: u32,
    pub to: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub revision: String,
    pub original_sha: String,
    pub candidate_sha: String,
    pub private_variables: Vec<u32>,
    pub cloned_types: Vec<(u32, u32)>,
    pub casts: Vec<Cast>,
    pub protected_operations: Vec<(usize, u16, u32)>,
    pub output_rgb_stores: Vec<(u32, u32, u32, u32)>,
    pub skipped_self_writeback: Option<(u32, u32)>,
    pub original_private_storage_class: u32,
    pub source_numeric_operations_unchanged: bool,
}
impl Report {
    pub fn validate(&self) -> Result<(), ShaderError> {
        let encoded = serde_json::to_vec(self).map_err(|e| ShaderError::Invalid(e.to_string()))?;
        if sha256(&encoded) != REPORT_FINGERPRINT {
            return Err(ShaderError::Invalid(
                "exact Apply2 authored lowering report fingerprint".into(),
            ));
        }
        Ok(())
    }
}
struct State {
    next: u32,
    orig: BTreeMap<u32, Inst>,
    types: BTreeMap<u32, u32>,
    actual: BTreeMap<u32, u32>,
    neutral: BTreeMap<u32, u32>,
    private: BTreeSet<u32>,
    roots: BTreeMap<u32, u32>,
    cloned: Vec<(u32, u32)>,
    casts: Vec<Cast>,
    out: Vec<u32>,
}
impl State {
    fn emit(&mut self, op: u16, a: Vec<u32>) {
        Inst { op, a }.emit(&mut self.out)
    }
    fn alloc(&mut self) -> u32 {
        let v = self.next;
        self.next += 1;
        v
    }
    fn neutral_type(&self, t: u32) -> Result<u32, ShaderError> {
        self.neutral
            .get(&t)
            .copied()
            .ok_or_else(|| bad("neutral type unavailable"))
    }
    fn is_float(&self, t: u32) -> bool {
        match self.orig.get(&t) {
            Some(i) if i.op == 22 => true,
            Some(i) if i.op == 23 => self.is_float(i.a[1]),
            _ => false,
        }
    }
    fn cast(&mut self, id: u32, to: u32, n: usize, at: usize) -> Result<u32, ShaderError> {
        let from = *self
            .actual
            .get(&id)
            .ok_or_else(|| bad("actual operand type unavailable"))?;
        if from == to {
            return Ok(id);
        }
        let v = self.alloc();
        self.emit(124, vec![to, v, id]);
        self.actual.insert(v, to);
        self.casts.push(Cast {
            source_instruction: n,
            operand: at,
            original_id: id,
            result_id: v,
            from,
            to,
        });
        Ok(v)
    }
    fn bits(&mut self, id: u32, n: usize, at: usize) -> Result<u32, ShaderError> {
        let original = *self
            .types
            .get(&id)
            .ok_or_else(|| bad("source operand type unavailable"))?;
        let to = if self.is_float(original) {
            self.neutral_type(original)?
        } else {
            original
        };
        self.cast(id, to, n, at)
    }
    fn float(&mut self, id: u32, n: usize, at: usize) -> Result<u32, ShaderError> {
        let to = *self
            .types
            .get(&id)
            .ok_or_else(|| bad("source float operand type unavailable"))?;
        if !self.is_float(to) {
            return Err(bad("nonfloat numerical consumer"));
        }
        self.cast(id, to, n, at)
    }
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact Apply2 register-bit transport: {s}"))
}
pub fn transform(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    if sha256(bytes) != SOURCE {
        return Err(bad("exact original Apply2 profile required"));
    }
    let w: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let mut ins = Vec::new();
    let mut p = 5;
    while p < w.len() {
        let c = (w[p] >> 16) as usize;
        if c == 0 || p + c > w.len() {
            return Err(bad("instruction extent"));
        }
        ins.push(Inst {
            op: w[p] as u16,
            a: w[p + 1..p + c].to_vec(),
        });
        p += c
    }
    if ins.len() != 326 {
        return Err(bad("source instruction count"));
    }
    // This exact output epilogue has no volatile operands, pointer escape or
    // intervening instruction: old Output33.W is only written back to itself.
    // Its later, original alpha-one store remains intact. No value is inferred
    // for the uninitialized old W. These checks complement the full byte hash.
    for (n, op, a) in [
        (316, 61, vec![6, 190, 8]),
        (317, 61, vec![6, 191, 33]),
        (318, 79, vec![6, 192, 191, 190, 4, 5, 6, 3]),
        (319, 62, vec![33, 192]),
        (320, 8, vec![1, 43, 0]),
        (321, 66, vec![194, 195, 33, 45]),
        (322, 62, vec![195, 193]),
    ] {
        if ins[n].op != op || ins[n].a != a {
            return Err(bad("exact output identity/order proof"));
        }
    }
    if !ins.iter().any(|i| i.op == 59 && i.a == [32, 33, 3])
        || !ins.iter().any(|i| i.op == 32 && i.a == [32, 3, 6])
        || !ins.iter().any(|i| i.op == 32 && i.a == [194, 3, 5])
    {
        return Err(bad("original output pointer/storage identity"));
    }
    let allowed: BTreeSet<u16> = [
        17, 11, 14, 15, 16, 7, 3, 5, 71, 72, 19, 33, 22, 23, 32, 59, 21, 43, 28, 30, 26, 25, 44,
        20, 27, 54, 8, 248, 65, 66, 62, 249, 246, 61, 124, 177, 169, 171, 247, 250, 128, 111, 79,
        12, 86, 88, 132, 253, 56,
    ]
    .into();
    if ins.iter().any(|i| !allowed.contains(&i.op)) {
        return Err(bad("unknown operation"));
    }
    let mut orig = BTreeMap::new();
    for i in &ins {
        if (19..=39).contains(&i.op) {
            orig.insert(i.a[0], i.clone());
        }
    }
    let uint = orig
        .values()
        .find(|i| i.op == 21 && i.a[1..] == [32, 0])
        .ok_or_else(|| bad("u32 type"))?
        .a[0];
    let mut types = BTreeMap::new();
    let results: BTreeSet<u16> = [
        43, 44, 59, 61, 65, 66, 124, 177, 169, 171, 128, 111, 79, 12, 86, 88, 132,
    ]
    .into();
    for i in &ins {
        if results.contains(&i.op) {
            types.insert(i.a[1], i.a[0]);
        }
    }
    let mut private = BTreeSet::new();
    let mut roots = BTreeMap::new();
    for i in &ins {
        if i.op == 59 && i.a[2] == 6 {
            if i.a.len() != 3 {
                return Err(bad("private initializer"));
            }
            private.insert(i.a[1]);
            roots.insert(i.a[1], i.a[1]);
        }
    }
    if private.len() != 5 {
        return Err(bad("private register set"));
    }
    for i in &ins {
        if matches!(i.op, 65 | 66) {
            if let Some(&r) = roots.get(&i.a[2]) {
                roots.insert(i.a[1], r);
            }
        }
    }
    // Every source pointer use is an exact access/load/store. No private escape,
    // copy-memory, parameters, atomics, unknown call or resource alias is admitted.
    for i in &ins {
        for (at, &v) in i.a.iter().enumerate() {
            if matches!(i.op, 3 | 7) {
                break;
            }
            if i.op == 8 && at > 0 {
                continue;
            }
            if i.op == 43 && at >= 2 {
                continue;
            }
            if i.op == 12 && at == 3 {
                continue;
            }
            if i.op == 71 && at > 0 && matches!(i.a[1], 2 | 6 | 11 | 30 | 33 | 34) {
                continue;
            }
            if !roots.contains_key(&v) {
                continue;
            }
            if i.op == 5 && at == 0 {
                continue;
            }
            if i.op == 5 {
                break;
            }
            let ok = (i.op == 59 && at == 1)
                || (matches!(i.op, 65 | 66) && matches!(at, 1 | 2))
                || (i.op == 61 && at == 2)
                || (i.op == 62 && at == 0);
            if !ok {
                return Err(ShaderError::Unsupported(format!(
                    "prototype private pointer candidate opcode{} operand{at} id{v}",
                    i.op
                )));
            }
        }
    }
    let mut st = State {
        next: w[3],
        orig,
        types: types.clone(),
        actual: types,
        neutral: BTreeMap::new(),
        private,
        roots,
        cloned: Vec::new(),
        casts: Vec::new(),
        out: Vec::new(),
    };
    let mut protected = Vec::new();
    let mut output_rgb_stores = Vec::new();
    let mut function = false;
    let mut uint_emitted = false;
    for (n, i) in ins.iter().enumerate() {
        if i.op == 19 && !uint_emitted {
            st.emit(21, vec![uint, 32, 0]);
            uint_emitted = true;
        }
        if i.op == 21 && i.a[0] == uint {
            continue;
        }
        if i.op == 54 {
            function = true;
        }
        if !function {
            if i.op == 22 {
                if i.a[1] != 32 {
                    return Err(bad("float width"));
                }
                st.neutral.insert(i.a[0], uint);
            }
            if i.op == 23 && st.is_float(i.a[1]) {
                let new = st.alloc();
                st.neutral.insert(i.a[0], new);
                st.cloned.push((i.a[0], new));
                i.emit(&mut st.out);
                st.emit(23, vec![new, uint, i.a[2]]);
                continue;
            }
            if i.op == 28 && i.a[0] == 25 {
                let inner = st.neutral_type(i.a[1])?;
                let new = st.alloc();
                st.neutral.insert(i.a[0], new);
                st.cloned.push((i.a[0], new));
                i.emit(&mut st.out);
                st.emit(28, vec![new, inner, i.a[2]]);
                continue;
            }
            if i.op == 32 && i.a[1] == 6 {
                let inner = st.neutral_type(i.a[2])?;
                let new = st.alloc();
                st.neutral.insert(i.a[0], new);
                st.cloned.push((i.a[0], new));
                i.emit(&mut st.out);
                st.emit(32, vec![new, 6, inner]);
                continue;
            }
            if (i.op == 43 || i.op == 44) && st.is_float(i.a[0]) {
                let mut a = i.a.clone();
                a[0] = st.neutral_type(a[0])?;
                st.actual.insert(a[1], a[0]);
                st.emit(i.op, a);
                continue;
            }
            if i.op == 59 && st.private.contains(&i.a[1]) {
                let mut a = i.a.clone();
                a[0] = st.neutral_type(a[0])?;
                st.actual.insert(a[1], a[0]);
                st.emit(59, a);
                continue;
            }
            i.emit(&mut st.out);
            continue;
        }
        // Fully dead source self-load/shuffle after removal of only the W identity.
        // Source RGB is the unmodified register8 load190, not the old output.
        if n == 317 || n == 318 {
            continue;
        }
        if n == 319 {
            for (lane, index) in [35, 40, 13].into_iter().enumerate() {
                let bits = st.alloc();
                st.emit(81, vec![uint, bits, 190, lane as u32]);
                st.actual.insert(bits, uint);
                let value = st.cast(bits, 5, n, 1)?;
                let pointer = st.alloc();
                st.emit(66, vec![194, pointer, 33, index]);
                st.actual.insert(pointer, 194);
                st.emit(62, vec![pointer, value]);
                output_rgb_stores.push((lane as u32, bits, value, pointer));
            }
            continue;
        }
        let mut a = i.a.clone();
        match i.op {
            65 | 66 => {
                if st.roots.contains_key(&a[1]) {
                    a[0] = st.neutral_type(a[0])?;
                    st.actual.insert(a[1], a[0]);
                }
                st.emit(i.op, a)
            }
            61 => {
                if st.roots.contains_key(&a[2]) {
                    a[0] = st.neutral_type(a[0])?;
                    st.actual.insert(a[1], a[0]);
                }
                st.emit(61, a)
            }
            62 => {
                if st.roots.contains_key(&a[0]) {
                    a[1] = st.bits(a[1], n, 1)?
                } else {
                    let ptrtype = *st
                        .actual
                        .get(&a[0])
                        .ok_or_else(|| bad("store pointer type"))?;
                    let t = st
                        .orig
                        .get(&ptrtype)
                        .ok_or_else(|| bad("store pointer definition"))?;
                    if t.op != 32 || t.a[1] != 3 {
                        return Err(bad("unknown nonprivate store"));
                    }
                    a[1] = st.float(a[1], n, 1)?;
                }
                st.emit(62, a)
            }
            79 => {
                a[0] = st.neutral_type(a[0])?;
                a[2] = st.bits(a[2], n, 2)?;
                a[3] = st.bits(a[3], n, 3)?;
                st.actual.insert(a[1], a[0]);
                st.emit(79, a)
            }
            124 => {
                let old = a[0];
                if st.is_float(old) {
                    a[0] = st.neutral_type(old)?;
                }
                let actual = *st.actual.get(&a[2]).ok_or_else(|| bad("bitcast operand"))?;
                if actual == a[0] {
                    st.emit(83, vec![a[0], a[1], a[2]])
                } else {
                    st.emit(124, a.clone())
                }
                st.actual.insert(a[1], a[0]);
            }
            12 => {
                if a[3] != 50 || a.len() != 7 {
                    return Err(bad("unknown float intrinsic"));
                }
                for at in 4..7 {
                    a[at] = st.float(a[at], n, at)?;
                }
                protected.push((n, i.op, a[1]));
                st.emit(12, a)
            }
            88 => {
                if a.len() != 6 || a[4] != 2 {
                    return Err(bad("sample operand form"));
                }
                a[3] = st.float(a[3], n, 3)?;
                a[5] = st.float(a[5], n, 5)?;
                protected.push((n, i.op, a[1]));
                st.emit(88, a)
            }
            111 => {
                protected.push((n, i.op, a[1]));
                st.emit(111, a)
            }
            _ => i.emit(&mut st.out),
        }
    }
    let mut header = w[..5].to_vec();
    header[3] = st.next;
    header.extend(st.out);
    let candidate: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    if sha256(&candidate) != OUTPUT {
        return Err(bad("reviewed complete output identity"));
    }
    let report = Report {
        revision: REVISION.into(),
        original_sha: sha256(bytes),
        candidate_sha: sha256(&candidate),
        private_variables: st.private.into_iter().collect(),
        cloned_types: st.cloned,
        casts: st.casts,
        protected_operations: protected,
        output_rgb_stores,
        skipped_self_writeback: Some((33, 3)),
        original_private_storage_class: 6,
        source_numeric_operations_unchanged: true,
    };
    report.validate()?;
    Ok((candidate, report))
}
