//! CPU-only compilation of an authored observational shader. No graphics device.
use crate::{Result, need};
use sha2::{Digest, Sha256};
use windows::{
    Win32::Graphics::Direct3D::Fxc::*,
    core::{Interface, s, w},
};
pub const SOURCE: &str = include_str!("domain_probe.hlsl");
// This curated diagnostic is pinned to the independently frozen CPU compiler
// result. A changed compiler/probe requires a new reviewed source epoch.
pub const EXPECTED_PROBE_SHA: &str =
    "3d023e0c62fd97da78ca69491998fee4a4bcc727534cc3a4cc1558493145df14";
pub fn compile() -> Result<(Vec<u8>, serde_json::Value)> {
    unsafe {
        let mut code = None;
        let mut errors = None;
        let flags = D3DCOMPILE_ENABLE_STRICTNESS
            | D3DCOMPILE_OPTIMIZATION_LEVEL0
            | D3DCOMPILE_WARNINGS_ARE_ERRORS;
        let result = D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("authored-terrain45-domain-observation.hlsl"),
            None,
            None,
            s!("main"),
            s!("ds_5_0"),
            flags,
            0,
            &mut code,
            Some(&mut errors),
        );
        let messages = errors
            .as_ref()
            .map(|b| {
                String::from_utf8_lossy(std::slice::from_raw_parts(
                    b.GetBufferPointer().cast(),
                    b.GetBufferSize(),
                ))
                .trim_end_matches('\0')
                .to_string()
            })
            .unwrap_or_default();
        if let Err(error) = result {
            return Err(format!("Observational DS CPU compilation: {error}: {messages}").into());
        }
        let code = code.ok_or("Missing observational DS compiled bytes")?;
        let bytes: Vec<u8> =
            std::slice::from_raw_parts(code.GetBufferPointer().cast(), code.GetBufferSize())
                .to_vec();
        need(
            crate::terrain::hash(&bytes) == EXPECTED_PROBE_SHA,
            "Authored observational probe DXBC differs from frozen CPU identity; no device may be created",
        )?;
        use windows::Win32::Graphics::Direct3D12::{D3D12_SHADER_DESC, ID3D12ShaderReflection};
        let mut reflection = std::ptr::null_mut();
        D3DReflect(
            bytes.as_ptr().cast(),
            bytes.len(),
            &ID3D12ShaderReflection::IID,
            &mut reflection,
        )?;
        let reflection = ID3D12ShaderReflection::from_raw(reflection);
        let mut reflected = D3D12_SHADER_DESC::default();
        reflection.GetDesc(&mut reflected)?;
        need(
            reflected.Version >> 16 == 4
                && reflected.TessellatorDomain.0 == 2
                && reflected.BoundResources == 0,
            "Authored probe must be resource-free tri-domain shader",
        )?;
        let mut input_signature = vec![];
        for i in 0..reflected.InputParameters {
            let mut desc =
                windows::Win32::Graphics::Direct3D12::D3D12_SIGNATURE_PARAMETER_DESC::default();
            reflection.GetInputParameterDesc(i, &mut desc)?;
            input_signature.push(serde_json::json!({"semantic":desc.SemanticName.to_string()?,"semantic_index":desc.SemanticIndex,"register":desc.Register,"mask":desc.Mask,"component_type":desc.ComponentType.0}));
        }
        let reflection_receipt = serde_json::json!({"input_signature":input_signature,"version":reflected.Version,"control_points":reflected.cControlPoints,"input_parameters":reflected.InputParameters,"output_parameters":reflected.OutputParameters,"patch_constant_parameters":reflected.PatchConstantParameters,"bound_resources":reflected.BoundResources,"tessellator_domain":reflected.TessellatorDomain.0});
        let module =
            windows::Win32::System::LibraryLoader::GetModuleHandleW(w!("d3dcompiler_47.dll"))?;
        let mut path = vec![0u16; 32768];
        let count =
            windows::Win32::System::LibraryLoader::GetModuleFileNameW(Some(module), &mut path)
                as usize;
        need(
            count > 0 && count < path.len(),
            "FXC loaded module filename",
        )?;
        let path = String::from_utf16(&path[..count])?;
        let hash = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
        Ok((
            bytes.clone(),
            serde_json::json!({"authored_observational_probe":true,"expected_bytecode_sha256":EXPECTED_PROBE_SHA,"pre_device_bytecode_hash_checked":true,"reflection":reflection_receipt,"original_game_shader":false,"production_substitution_allowed":false,"shader_model":"ds_5_0","entrypoint":"main","compiler":"Fxc D3DCompile","compiler_flags":flags,"loaded_module":path,"loaded_module_sha256":hash(&std::fs::read(&path)?),"source_sha256":hash(SOURCE.as_bytes()),"bytecode_sha256":hash(&bytes),"messages":messages,"GPU_used":false}),
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn authored_probe_compiles_and_reflects_without_a_device() {
        let (bytes, receipt) = super::compile().unwrap();
        assert_eq!(&bytes[..4], b"DXBC");
        assert_eq!(receipt["reflection"]["bound_resources"], 0);
        assert_eq!(receipt["reflection"]["tessellator_domain"], 2);
        assert_eq!(receipt["reflection"]["control_points"], 3);
        println!("{}", receipt["reflection"]);
    }
}
