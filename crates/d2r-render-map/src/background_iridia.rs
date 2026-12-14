//! Background target contract of the shader translation (`background_target`), used by the map particle
//! preparations through the shader client.
use d2r_shader_iridia::TargetContract;
pub fn background_target() -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "dx12".into(),
        max_bind_groups: 3,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 1536,
        max_storage_buffer_binding_size: 134217728,
        compute: None,
    }
}
