//! Exact descriptor-driven format declaration for the original display LUT UAV.
//! No pixels, image operations, arithmetic, branches or dispatch guards change.
use crate::{ShaderError, compiler::CompilerIdentity};
use serde::{Deserialize, Serialize};
pub const REVISION: &str = "accepted177-lut-combine1-rgba16float3d-write-format-v1";
pub const INPUT_SHA: &str = "982b56bfbcf677430d6a41da8fa2ae30683b7f0281e01453548e9d00c61a95ba";
pub const VIEW_PROVENANCE: &str =
    "ab877b3ecfa6277a356ee83fa299307df04eedabbd2901e5fe66b496d876e6dd";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LutStorageView {
    pub revision: String,
    pub profile: String,
    pub original_dxbc_sha256: String,
    pub translated_spirv_sha256: String,
    pub compiler_module_sha256: String,
    pub compiler_source_sha256: String,
    pub group: u32,
    pub binding: u32,
    pub format: String,
    pub dimension: String,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub mip_count: u32,
    pub provenance_sha256: String,
}
impl LutStorageView {
    pub fn validate(&self, compiler: &CompilerIdentity) -> Result<(), ShaderError> {
        let p = crate::display::compute_profile();
        if self.revision != REVISION
            || self.profile != p.identity
            || self.original_dxbc_sha256 != p.dxbc_sha256
            || self.translated_spirv_sha256 != INPUT_SHA
            || self.compiler_module_sha256 != compiler.module_sha256
            || self.compiler_source_sha256 != crate::compiler::VKD3D_SOURCE_ARCHIVE_SHA256
            || compiler.declared_upstream_archive_sha256 != self.compiler_source_sha256
            || compiler.version != "vkd3d-shader 2.1"
            || self.group != 2
            || self.binding != 100
            || self.format != "Rgba16Float"
            || self.dimension != "D3"
            || self.width != 65
            || self.height != 65
            || self.depth != 65
            || self.mip_count != 1
            || self.provenance_sha256 != VIEW_PROVENANCE
        {
            return Err(ShaderError::Unsupported(
                "exact accepted display LUT storage descriptor/compiler capability required".into(),
            ));
        }
        if compiler.module_sha256.len() != 64
            || !compiler
                .module_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(ShaderError::Invalid("compute compiler hash".into()));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StorageFormatReport {
    pub view: LutStorageView,
    pub input_sha256: String,
    pub output_sha256: String,
    pub original_instructions: usize,
    pub other_instructions_unchanged: usize,
    pub image_type_id: u32,
    pub variable_id: u32,
    pub load_id: u32,
    pub write_count: usize,
    pub image_format_from: u32,
    pub image_format_to: u32,
    pub capability_removed: u32,
    pub arithmetic_controlflow_and_bounds_unchanged: bool,
}
pub fn lower(
    bytes: &[u8],
    view: &LutStorageView,
    compiler: &CompilerIdentity,
) -> Result<(Vec<u8>, StorageFormatReport), ShaderError> {
    view.validate(compiler)?;
    if crate::sha256(bytes) != INPUT_SHA {
        return Err(ShaderError::Unsupported(
            "exact LUT compute SPIR-V required".into(),
        ));
    }
    let (header, ins) = crate::lower::parse(bytes)?;
    let bad = || {
        ShaderError::Unsupported(
            "LUT storage type/complete use graph outside reviewed source".into(),
        )
    };
    let images: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 25 && i.args[6] == 2)
        .collect();
    if images.len() != 1 {
        return Err(bad());
    }
    let image = images[0];
    let ty = image.args[0];
    if image.args.len() != 8 || image.args[2..] != [2, 2, 0, 0, 2, 0] {
        return Err(bad());
    }
    if !ins
        .iter()
        .any(|i| i.op == 22 && i.args == [image.args[1], 32])
    {
        return Err(bad());
    }
    let pointers: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 32 && i.args[1..] == [0, ty])
        .collect();
    if pointers.len() != 1 {
        return Err(bad());
    }
    let ptr = pointers[0].args[0];
    let vars: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 59 && i.args[0] == ptr)
        .collect();
    if vars.len() != 1 || vars[0].args.len() != 3 || vars[0].args[2] != 0 {
        return Err(bad());
    }
    let var = vars[0].args[1];
    for (dec, value) in [(34, 2), (33, 100)] {
        let n = ins
            .iter()
            .filter(|i| i.op == 71 && i.args == [var, dec, value])
            .count();
        if n != 1 {
            return Err(bad());
        }
    }
    if ins
        .iter()
        .filter(|i| i.op == 71 && i.args == [var, 25])
        .count()
        != 1
    {
        return Err(bad());
    }
    let loads: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 61 && i.args[0] == ty && i.args[2] == var)
        .collect();
    if loads.len() != 1 || loads[0].args.len() != 3 {
        return Err(bad());
    }
    let load = loads[0].args[1];
    let writes: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 99 && i.args[0] == load)
        .collect();
    if writes.len() != 1 || writes[0].args.len() != 3 {
        return Err(bad());
    }
    // Conservative exhaustive use check. Literal collisions reject rather than
    // admitting a pointer/handle escape; debug strings are never ID operands.
    for i in &ins {
        if matches!(i.op, 3 | 4 | 7 | 8) {
            continue;
        }
        for (at, &id) in i.args.iter().enumerate() {
            if i.op == 5 && at > 0 {
                break;
            }
            // The admitted decoration enumerants/parameters are literals,
            // including NonReadable25; none is an SSA reference.
            if i.op == 71 && at > 0 && matches!(i.args[1], 2 | 6 | 11 | 25 | 30 | 33 | 34) {
                continue;
            }
            let allowed = if id == ty {
                (i.op == 25 && at == 0) || (i.op == 32 && at == 2) || (i.op == 61 && at == 0)
            } else if id == ptr {
                (i.op == 32 && at == 0) || (i.op == 59 && at == 0)
            } else if id == var {
                (i.op == 59 && at == 1)
                    || (i.op == 61 && at == 2)
                    || (i.op == 5 && at == 0)
                    || (i.op == 71
                        && at == 0
                        && ((i.args.len() == 3 && matches!(i.args[1], 33 | 34))
                            || i.args == [var, 25]))
            } else if id == load {
                (i.op == 61 && at == 1) || (i.op == 99 && at == 0)
            } else {
                continue;
            };
            if !allowed {
                return Err(ShaderError::Unsupported(format!(
                    "LUT storage unclassified candidate opcode{} operand{at} id{id}",
                    i.op
                )));
            }
        }
    }
    let caps: Vec<_> = ins
        .iter()
        .filter(|i| i.op == 17)
        .map(|i| i.args.clone())
        .collect();
    if caps != [vec![1], vec![56]] {
        return Err(bad());
    }
    let mut words = header;
    let mut changed = 0;
    let mut removed = 0;
    for i in &ins {
        if i.op == 17 && i.args == [56] {
            removed += 1;
            continue;
        }
        let mut output = i.clone();
        if i.op == 25 && i.args[0] == ty {
            output.args[7] = 2;
            changed += 1
        }
        output.emit(&mut words);
    }
    if changed != 1 || removed != 1 {
        return Err(bad());
    }
    let output: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let report = StorageFormatReport {
        view: view.clone(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&output),
        original_instructions: ins.len(),
        other_instructions_unchanged: ins.len() - 2,
        image_type_id: ty,
        variable_id: var,
        load_id: load,
        write_count: 1,
        image_format_from: 0,
        image_format_to: 2,
        capability_removed: 56,
        arithmetic_controlflow_and_bounds_unchanged: true,
    };
    Ok((output, report))
}
