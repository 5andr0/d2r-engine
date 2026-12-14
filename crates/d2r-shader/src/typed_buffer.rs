//! Explicit source-view lowering for multiple raw-u32 / typed-float4 buffers.
//! Source SRV slices are rebound as exact standalone storage views by the host.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ViewFormat {
    RawUintX,
    Float4,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageView {
    pub group: u32,
    pub binding: u32,
    pub original_register: String,
    pub format: ViewFormat,
    pub source_first_element: u64,
    pub source_num_elements: u64,
    pub source_stride_bytes: u64,
    pub source_resource_bytes: u64,
}
impl StorageView {
    pub fn range(&self) -> Result<std::ops::Range<usize>, ShaderError> {
        let step = match self.format {
            ViewFormat::RawUintX => 4,
            ViewFormat::Float4 => 16,
        };
        if self.source_stride_bytes == 0
            || self.source_stride_bytes % step != 0
            || self.source_num_elements == 0
        {
            return Err(ShaderError::Invalid("typed view stride/count".into()));
        }
        if self.format == ViewFormat::Float4 && self.source_stride_bytes != 16 {
            return Err(ShaderError::Unsupported(
                "float4 view stride must be16".into(),
            ));
        }
        let begin = self
            .source_first_element
            .checked_mul(self.source_stride_bytes)
            .ok_or_else(|| ShaderError::Invalid("typed view base overflow".into()))?;
        let length = self
            .source_num_elements
            .checked_mul(self.source_stride_bytes)
            .ok_or_else(|| ShaderError::Invalid("typed view size overflow".into()))?;
        let end = begin
            .checked_add(length)
            .ok_or_else(|| ShaderError::Invalid("typed view end overflow".into()))?;
        if end > self.source_resource_bytes
            || end > usize::MAX as u64
            || length / step > u32::MAX as u64
        {
            return Err(ShaderError::Invalid(
                "typed view outside source extent".into(),
            ));
        }
        Ok(begin as usize..end as usize)
    }
    /// No synthesized padding. The renderer must upload these exact bytes as a
    /// view-keyed storage resource, bound at offset0 with this exact byte length.
    pub fn bytes<'a>(&self, resource: &'a [u8]) -> Result<&'a [u8], ShaderError> {
        if resource.len() as u64 != self.source_resource_bytes {
            return Err(ShaderError::Invalid(
                "typed view source length mismatch".into(),
            ));
        }
        Ok(&resource[self.range()?])
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BufferHelper {
    pub view: StorageView,
    pub array_stride: u32,
    pub fetches: usize,
    pub helper_words: Vec<u32>,
    pub buffer_id: u32,
    pub parameter_id: u32,
    pub zero_id: u32,
    pub zero_scalar_id: u32,
    pub signed_coordinate_bitcasts: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TypedBufferReport {
    pub views: Vec<BufferHelper>,
    pub exact_view_rebase_required: bool,
    pub oob_zero_explicit: bool,
}
fn unsupported(message: &str) -> ShaderError {
    ShaderError::Unsupported(message.into())
}
pub fn lower(
    bytes: &[u8],
    views: &[StorageView],
) -> Result<(Vec<u8>, TypedBufferReport), ShaderError> {
    let (mut header, ins) = parse(bytes)?;
    for v in views {
        v.range()?;
    }
    let image_types: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 25 && i.args[2] == 5)
        .map(|i| (i.args[0], i.args.clone()))
        .collect();
    if image_types.is_empty() {
        return Err(unsupported(
            "explicit typed views without buffer-image declarations",
        ));
    }
    let pointers: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 32 && i.args[1] == 0 && image_types.contains_key(&i.args[2]))
        .map(|i| (i.args[0], i.args[2]))
        .collect();
    let vars: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 59 && i.args[2] == 0 && pointers.contains_key(&i.args[0]))
        .map(|i| (i.args[1], pointers[&i.args[0]]))
        .collect();
    if vars.len() != views.len() {
        return Err(unsupported(
            "one exact source-view contract per buffer variable is required",
        ));
    }
    let mut next = header[3];
    let mut new_id = || {
        let x = next;
        next += 1;
        x
    };
    let uint = ins
        .iter()
        .find(|i| i.op == 21 && i.args[1..] == [32, 0])
        .map(|i| i.args[0])
        .ok_or_else(|| unsupported("u32 type absent"))?;
    let bool_ty = ins
        .iter()
        .find(|i| i.op == 20)
        .map(|i| i.args[0])
        .ok_or_else(|| unsupported("bool type absent"))?;
    let type_ids: BTreeSet<_> = ins
        .iter()
        .filter(|i| matches!(i.op, 19..=39))
        .map(|i| i.args[0])
        .collect();
    let value_types: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.args.len() > 1 && !matches!(i.op, 19..=39) && type_ids.contains(&i.args[0]))
        .map(|i| (i.args[1], i.args[0]))
        .collect();
    let mut annotations = Vec::new();
    let mut declarations = Vec::new();
    let mut functions = Vec::new();
    let mut replace = BTreeMap::new();
    let mut remove = BTreeSet::new();
    let mut report = TypedBufferReport {
        views: Vec::new(),
        exact_view_rebase_required: true,
        oob_zero_explicit: true,
    };
    let mut element_pointers: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 32 && i.args[1] == 2)
        .map(|i| (i.args[2], i.args[0]))
        .collect();
    let mut function_types: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 33 && i.args.len() == 3 && i.args[2] == uint)
        .map(|i| (i.args[1], i.args[0]))
        .collect();
    for (&var, &image) in &vars {
        let declaration = &image_types[&image];
        if declaration.len() != 8 || declaration[2..] != [5, 2, 0, 0, 1, 0] {
            return Err(unsupported("typed buffer image parameters"));
        }
        let deco = |kind| {
            ins.iter()
                .find(|i| i.op == 71 && i.args.len() == 3 && i.args[0] == var && i.args[1] == kind)
                .map(|i| i.args[2])
        };
        let group = deco(34).ok_or_else(|| unsupported("typed view group absent"))?;
        let binding = deco(33).ok_or_else(|| unsupported("typed view binding absent"))?;
        let contracts: Vec<_> = views
            .iter()
            .filter(|v| v.group == group && v.binding == binding)
            .collect();
        if contracts.len() != 1 {
            return Err(unsupported("typed view contract absent/duplicate"));
        }
        let view = contracts[0];
        let scalar = declaration[1];
        match view.format {
            ViewFormat::RawUintX => {
                if scalar != uint {
                    return Err(unsupported("raw unsigned source type mismatch"));
                }
            }
            ViewFormat::Float4 => {
                if !ins.iter().any(|i| i.op == 22 && i.args == [scalar, 32]) {
                    return Err(unsupported("float4 source type mismatch"));
                }
            }
        }
        let vector = ins
            .iter()
            .find(|i| i.op == 23 && i.args[1..] == [scalar, 4])
            .map(|i| i.args[0])
            .ok_or_else(|| unsupported("buffer result vector type absent"))?;
        let element = if view.format == ViewFormat::RawUintX {
            uint
        } else {
            vector
        };
        let stride = if view.format == ViewFormat::RawUintX {
            4
        } else {
            16
        };
        let loads: BTreeSet<_> = ins
            .iter()
            .filter(|i| i.op == 61 && i.args.len() == 3 && i.args[0] == image && i.args[2] == var)
            .map(|i| i.args[1])
            .collect();
        if loads.is_empty() {
            return Err(unsupported("typed buffer has no recognized load"));
        }
        remove.extend(loads.iter().copied());
        let fetches: BTreeMap<_, _> = ins
            .iter()
            .filter(|i| i.op == 95 && i.args.len() >= 4 && loads.contains(&i.args[2]))
            .map(|i| (i.args[1], i))
            .collect();
        if fetches.is_empty() {
            return Err(unsupported("typed buffer has no recognized fetch"));
        }
        let mut calls = Vec::new();
        for (&result, fetch) in &fetches {
            if fetch.args.len() != 4 || fetch.args[0] != vector {
                return Err(unsupported("typed fetch result/operand extent"));
            }
            if view.format == ViewFormat::RawUintX {
                let extracts: Vec<_> = ins
                    .iter()
                    .filter(|i| i.op == 81 && i.args.get(2) == Some(&result))
                    .collect();
                if extracts.is_empty() {
                    return Err(unsupported("raw fetch has no scalar x consumer"));
                }
                for extract in extracts {
                    if extract.args.len() != 4 || extract.args[0] != uint || extract.args[3] != 0 {
                        return Err(unsupported("raw fetch non-x consumer"));
                    }
                    calls.push((extract.args[1], fetch.args[3], element));
                }
                remove.insert(result);
            } else {
                calls.push((result, fetch.args[3], element));
            }
        }
        let mut in_function = false;
        for instruction in &ins {
            if instruction.op == 54 {
                in_function = true;
            }
            if in_function && instruction.op != 8 {
                for (at, id) in instruction.args.iter().enumerate() {
                    if loads.contains(id)
                        && !((instruction.op == 61 && at == 1) || (instruction.op == 95 && at == 2))
                    {
                        return Err(unsupported("buffer image handle additional use"));
                    }
                    if view.format == ViewFormat::RawUintX
                        && fetches.contains_key(id)
                        && !((instruction.op == 95 && at == 1) || (instruction.op == 81 && at == 2))
                    {
                        return Err(unsupported("raw fetch whole-vector use"));
                    }
                }
            }
            if instruction.op == 56 {
                in_function = false;
            }
        }
        let array = new_id();
        let structure = new_id();
        let ptr_structure = new_id();
        let ptr_element = if let Some(&pointer) = element_pointers.get(&element) {
            pointer
        } else {
            let pointer = new_id();
            element_pointers.insert(element, pointer);
            declarations.push(Instruction::new(32, vec![pointer, 2, element]));
            pointer
        };
        let fn_type = if let Some(&function) = function_types.get(&element) {
            function
        } else {
            let function = new_id();
            function_types.insert(element, function);
            declarations.push(Instruction::new(33, vec![function, element, uint]));
            function
        };
        let zero_scalar = new_id();
        let zero = if element == uint {
            zero_scalar
        } else {
            new_id()
        };
        let helper = new_id();
        let parameter = new_id();
        let entry = new_id();
        let length = new_id();
        let valid = new_id();
        let yes = new_id();
        let no = new_id();
        let merge = new_id();
        let access = new_id();
        let value = new_id();
        let result = new_id();
        annotations.extend([
            Instruction::new(71, vec![array, 6, stride]),
            Instruction::new(71, vec![structure, 3]),
            Instruction::new(72, vec![structure, 0, 35, 0]),
            Instruction::new(72, vec![structure, 0, 24]),
        ]);
        declarations.extend([
            Instruction::new(29, vec![array, element]),
            Instruction::new(30, vec![structure, array]),
            Instruction::new(32, vec![ptr_structure, 2, structure]),
            Instruction::new(43, vec![uint, zero_scalar, 0]),
        ]);
        if element != uint {
            let float_zero = new_id();
            declarations.push(Instruction::new(43, vec![scalar, float_zero, 0]));
            declarations.push(Instruction::new(
                44,
                vec![vector, zero, float_zero, float_zero, float_zero, float_zero],
            ));
        }
        declarations.push(Instruction::new(59, vec![ptr_structure, var, 2]));
        let code = vec![
            Instruction::new(54, vec![element, helper, 0, fn_type]),
            Instruction::new(55, vec![uint, parameter]),
            Instruction::new(248, vec![entry]),
            Instruction::new(68, vec![uint, length, var, 0]),
            Instruction::new(176, vec![bool_ty, valid, parameter, length]),
            Instruction::new(247, vec![merge, 0]),
            Instruction::new(250, vec![valid, yes, no]),
            Instruction::new(248, vec![yes]),
            Instruction::new(65, vec![ptr_element, access, var, zero_scalar, parameter]),
            Instruction::new(61, vec![element, value, access]),
            Instruction::new(249, vec![merge]),
            Instruction::new(248, vec![no]),
            Instruction::new(249, vec![merge]),
            Instruction::new(248, vec![merge]),
            Instruction::new(245, vec![element, result, value, yes, zero, no]),
            Instruction::new(254, vec![result]),
            Instruction::new(56, vec![]),
        ];
        let mut helper_words = Vec::new();
        for i in &code {
            i.emit(&mut helper_words);
        }
        functions.extend(code);
        let mut casts = 0;
        for (result, coord, ty) in calls {
            let coord_ty = value_types
                .get(&coord)
                .copied()
                .ok_or_else(|| unsupported("typed coordinate definition absent"))?;
            let mut replacement = Vec::new();
            let coord = if coord_ty == uint {
                coord
            } else {
                if !ins
                    .iter()
                    .any(|i| i.op == 21 && i.args == [coord_ty, 32, 1])
                {
                    return Err(unsupported("typed coordinate must be i32/u32"));
                }
                let cast = new_id();
                replacement.push(Instruction::new(124, vec![uint, cast, coord]));
                casts += 1;
                cast
            };
            replacement.push(Instruction::new(57, vec![ty, result, helper, coord]));
            replace.insert(result, replacement);
        }
        report.views.push(BufferHelper {
            view: view.clone(),
            array_stride: stride,
            fetches: fetches.len(),
            helper_words,
            buffer_id: var,
            parameter_id: parameter,
            zero_id: zero,
            zero_scalar_id: zero_scalar,
            signed_coordinate_bitcasts: casts,
        });
    }
    let mut output = Vec::new();
    let (mut annotated, mut declared) = (false, false);
    for instruction in &ins {
        if !annotated && matches!(instruction.op, 19..=39) {
            for i in &annotations {
                i.emit(&mut output);
            }
            annotated = true;
        }
        if !declared && instruction.op == 54 {
            for i in &declarations {
                i.emit(&mut output);
            }
            for i in &functions {
                i.emit(&mut output);
            }
            declared = true;
        }
        if instruction.op == 17 && instruction.args == [46]
            || instruction.op == 25 && image_types.contains_key(&instruction.args[0])
            || instruction.op == 32 && pointers.contains_key(&instruction.args[0])
            || instruction.op == 59 && vars.contains_key(&instruction.args[1])
        {
            continue;
        }
        if instruction.args.len() > 1 && matches!(instruction.op, 61 | 95 | 81) {
            let id = instruction.args[1];
            if let Some(code) = replace.get(&id) {
                for i in code {
                    i.emit(&mut output);
                }
                continue;
            }
            if remove.contains(&id) {
                continue;
            }
        }
        instruction.emit(&mut output);
    }
    if !annotated || !declared {
        return Err(unsupported("typed buffer module section order"));
    }
    header[3] = next;
    header.extend(output);
    Ok((
        header.into_iter().flat_map(u32::to_le_bytes).collect(),
        report,
    ))
}
