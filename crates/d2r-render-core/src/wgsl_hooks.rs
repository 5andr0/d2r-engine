//! Named WGSL shader slot resolution through `d2r-mod`'s `shader.resolve_wgsl` hook.
//!
//! When no hooks are registered, [`resolve_wgsl`] short-circuits via a single relaxed atomic load
//! (`d2r_mod::has_global_hooks()`) and returns [`Cow::Borrowed`] with zero allocations.
//! Original translated SPIR-V/IR shaders are never intercepted here; only named WGSL shader slots
//! pass through this seam.

use std::borrow::Cow;

use d2r_mod::{HookPoint, HookRegistry, ShaderResolveWgsl, ShaderResolveWgslPayload};

/// Resolves WGSL source for named `slot` through the process-wide `shader.resolve_wgsl` hook.
///
/// Returns `Cow::Borrowed(default_wgsl)` immediately when unmodded or when no callback modified
/// the shader source.
#[inline]
pub fn resolve_wgsl<'a>(slot: &str, default_wgsl: &'a str) -> Cow<'a, str> {
    if slot.is_empty() || !d2r_mod::has_global_hooks() {
        return Cow::Borrowed(default_wgsl);
    }
    resolve_wgsl_with(d2r_mod::global_hooks(), slot, default_wgsl)
}

/// Resolves WGSL source for named `slot` against an explicit [`HookRegistry`].
pub fn resolve_wgsl_with<'a>(
    hooks: &HookRegistry,
    slot: &str,
    default_wgsl: &'a str,
) -> Cow<'a, str> {
    if slot.is_empty() || !hooks.has_hooks(ShaderResolveWgsl::ID) {
        return Cow::Borrowed(default_wgsl);
    }
    let mut payload = ShaderResolveWgslPayload {
        slot: slot.to_owned(),
        wgsl: default_wgsl.to_owned(),
    };
    let report = hooks.dispatch::<ShaderResolveWgsl>(&mut payload);
    if report.invoked > 0 && payload.wgsl != default_wgsl {
        Cow::Owned(payload.wgsl)
    } else {
        Cow::Borrowed(default_wgsl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use d2r_mod::{HookFlow, ModManager, ModManifest, Phase};

    #[test]
    fn unmodded_slot_returns_borrowed_without_allocation() {
        let hooks = HookRegistry::new();
        let src = "@vertex fn main() -> @builtin(position) vec4f { return vec4f(0.0); }";
        let resolved = resolve_wgsl_with(&hooks, "world/terrain", src);
        assert!(matches!(resolved, Cow::Borrowed(_)));
        assert_eq!(resolved.as_ref(), src);
    }

    #[test]
    fn manifest_shader_override_and_rust_after_hook_compose_and_clean_up() {
        let hooks = Arc::new(HookRegistry::new());
        let mut manager = ModManager::new(Arc::clone(&hooks));
        let manifest = ModManifest::parse_toml(
            r#"
id = "custom-terrain-wgsl"
name = "Custom Terrain WGSL"
load_order = 10

[[shader_overrides]]
slot = "world/terrain"
wgsl = "// modded terrain shader"
"#,
        )
        .expect("parse manifest");
        manager
            .register_manifest(manifest, None)
            .expect("register manifest");
        manager.enable_all().expect("enable manifest");

        let after_handle = hooks.register::<ShaderResolveWgsl, _>(
            "shader-decorator",
            Phase::After,
            0,
            |payload| {
                if payload.slot == "world/terrain" {
                    payload.wgsl.push_str("\n// after-hook");
                }
                HookFlow::Continue
            },
        );

        let default_src = "// default terrain";
        let resolved = resolve_wgsl_with(&hooks, "world/terrain", default_src);
        assert!(matches!(resolved, Cow::Owned(_)));
        assert_eq!(resolved.as_ref(), "// modded terrain shader\n// after-hook");

        // Unrelated slot stays borrowed and unmodified.
        let other = resolve_wgsl_with(&hooks, "world/sky", "// default sky");
        assert!(matches!(other, Cow::Borrowed(_)));
        assert_eq!(other.as_ref(), "// default sky");

        // Clean teardown restores zero-overhead borrowed bypass.
        assert_eq!(manager.disable_mod("custom-terrain-wgsl").unwrap(), 1);
        assert!(hooks.deregister(after_handle));
        assert!(!hooks.has_any_hooks());
        let after_disable = resolve_wgsl_with(&hooks, "world/terrain", default_src);
        assert!(matches!(after_disable, Cow::Borrowed(_)));
        assert_eq!(after_disable.as_ref(), default_src);
    }

    #[test]
    fn wasm_plugin_rewrites_named_wgsl_slot_and_tears_down_cleanly() {
        use d2r_mod::{PluginMetadata, WasmLimits, WasmPlugin};

        fn push_uleb(out: &mut Vec<u8>, mut val: u32) {
            loop {
                let mut byte = (val & 0x7F) as u8;
                val >>= 7;
                if val != 0 {
                    byte |= 0x80;
                }
                out.push(byte);
                if val == 0 {
                    break;
                }
            }
        }
        fn push_sleb_i32(out: &mut Vec<u8>, mut val: i32) {
            loop {
                let byte = (val & 0x7F) as u8;
                val >>= 7;
                let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
                out.push(if done { byte } else { byte | 0x80 });
                if done {
                    break;
                }
            }
        }
        fn push_sleb_i64(out: &mut Vec<u8>, mut val: i64) {
            loop {
                let byte = (val & 0x7F) as u8;
                val >>= 7;
                let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
                out.push(if done { byte } else { byte | 0x80 });
                if done {
                    break;
                }
            }
        }
        fn push_name(out: &mut Vec<u8>, s: &str) {
            push_uleb(out, s.len() as u32);
            out.extend_from_slice(s.as_bytes());
        }
        fn push_section(module: &mut Vec<u8>, id: u8, payload: &[u8]) {
            module.push(id);
            push_uleb(module, payload.len() as u32);
            module.extend_from_slice(payload);
        }
        fn encode_func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
            let mut b = vec![0x60];
            push_uleb(&mut b, params.len() as u32);
            b.extend_from_slice(params);
            push_uleb(&mut b, results.len() as u32);
            b.extend_from_slice(results);
            b
        }
        fn encode_code_body(locals: &[(u32, u8)], body: &[u8]) -> Vec<u8> {
            let mut inner = Vec::new();
            push_uleb(&mut inner, locals.len() as u32);
            for &(count, ty) in locals {
                push_uleb(&mut inner, count);
                inner.push(ty);
            }
            inner.extend_from_slice(body);
            inner.push(0x0B);
            let mut out = Vec::new();
            push_uleb(&mut out, inner.len() as u32);
            out.extend_from_slice(&inner);
            out
        }

        // Real Core Wasm module that registers on `shader.resolve_wgsl` and returns a fixed
        // replacement JSON payload for slot `"world/water"`.
        let hook_name = b"shader.resolve_wgsl";
        let response_json = br#"{"slot":"world/water","wgsl":"// wasm water shader"}"#;
        let off_hook = 0i32;
        let off_resp = 64i32;

        let mut wasm = vec![0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
        let mut sec = Vec::new();
        push_uleb(&mut sec, 4);
        sec.extend_from_slice(&encode_func_type(&[0x7F; 5], &[0x7E])); // register_hook
        sec.extend_from_slice(&encode_func_type(&[0x7F], &[0x7F])); // alloc
        sec.extend_from_slice(&encode_func_type(&[], &[])); // init
        sec.extend_from_slice(&encode_func_type(&[0x7F; 3], &[0x7E])); // invoke
        push_section(&mut wasm, 1, &sec);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 1);
        push_name(&mut sec, "d2r_host");
        push_name(&mut sec, "register_hook");
        sec.push(0x00);
        push_uleb(&mut sec, 0);
        push_section(&mut wasm, 2, &sec);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 3);
        push_uleb(&mut sec, 1);
        push_uleb(&mut sec, 2);
        push_uleb(&mut sec, 3);
        push_section(&mut wasm, 3, &sec);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 1);
        sec.push(0x00);
        push_uleb(&mut sec, 2);
        push_section(&mut wasm, 5, &sec);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 4);
        push_name(&mut sec, "memory");
        sec.push(0x02);
        push_uleb(&mut sec, 0);
        for (name, idx) in [("d2r_mod_alloc", 1u32), ("d2r_mod_init", 2), ("d2r_mod_invoke", 3)] {
            push_name(&mut sec, name);
            sec.push(0x00);
            push_uleb(&mut sec, idx);
        }
        push_section(&mut wasm, 7, &sec);

        let mut body_alloc = vec![0x41];
        push_sleb_i32(&mut body_alloc, 1024);
        let code_alloc = encode_code_body(&[], &body_alloc);

        let mut body_init = Vec::new();
        for v in [off_hook, hook_name.len() as i32, 1, 0, 1] {
            body_init.push(0x41);
            push_sleb_i32(&mut body_init, v);
        }
        body_init.extend_from_slice(&[0x10, 0x00, 0x1A]);
        let code_init = encode_code_body(&[], &body_init);

        let packed = ((off_resp as u64) << 32) | (response_json.len() as u64);
        let mut body_invoke = vec![0x42];
        push_sleb_i64(&mut body_invoke, packed as i64);
        let code_invoke = encode_code_body(&[], &body_invoke);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 3);
        sec.extend_from_slice(&code_alloc);
        sec.extend_from_slice(&code_init);
        sec.extend_from_slice(&code_invoke);
        push_section(&mut wasm, 10, &sec);

        let mut sec = Vec::new();
        push_uleb(&mut sec, 2);
        for (off, bytes) in [(off_hook, hook_name.as_slice()), (off_resp, response_json.as_slice())] {
            sec.push(0x00);
            sec.push(0x41);
            push_sleb_i32(&mut sec, off);
            sec.push(0x0B);
            push_uleb(&mut sec, bytes.len() as u32);
            sec.extend_from_slice(bytes);
        }
        push_section(&mut wasm, 11, &sec);

        let hooks = Arc::new(HookRegistry::new());
        let mut manager = ModManager::new(Arc::clone(&hooks));
        manager
            .register_plugin(Box::new(WasmPlugin::from_bytes(
                PluginMetadata::new("wasm-water-shader", "Wasm Water Shader", "1.0.0"),
                wasm,
                WasmLimits::default(),
            )))
            .unwrap();
        manager.enable_all().unwrap();

        let resolved = resolve_wgsl_with(&hooks, "world/water", "// default water");
        assert_eq!(resolved.as_ref(), "// wasm water shader");

        assert_eq!(manager.disable_mod("wasm-water-shader").unwrap(), 1);
        assert!(!hooks.has_any_hooks());
        let restored = resolve_wgsl_with(&hooks, "world/water", "// default water");
        assert!(matches!(restored, Cow::Borrowed(_)));
    }
}
