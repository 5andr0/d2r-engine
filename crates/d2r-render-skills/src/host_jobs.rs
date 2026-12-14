pub use d2r_render_scene::host_jobs::*;
#[cfg(feature = "map-viewer")]
use crate::map_particles::particle_gpu::imageshare::AppImages;
#[cfg(feature = "map-viewer")]
use crate::world_host::object_state::{Definitions, Inputs, WorldObjects};
#[cfg(feature = "map-viewer")]
use std::sync::Arc;

#[cfg(feature = "map-viewer")]
pub fn bind_app_images(images: Arc<AppImages>) -> Result<(), String> {
    bind_app_images_any(images)
}
#[cfg(feature = "map-viewer")]
pub(crate) fn app_images() -> Option<Arc<AppImages>> {
    app_images_any()?.downcast().ok()
}
#[cfg(feature = "map-viewer")]
pub fn bind_world_objects(inputs: Arc<Inputs>, definitions: Arc<Definitions>) -> Result<(), String> {
    bind_world_objects_with(|| {
        let world: Arc<dyn WorldObjectsSlot> = Arc::new(WorldObjects::new(inputs, definitions)?);
        Ok(world)
    })
}
#[cfg(feature = "map-viewer")]
pub fn world_objects() -> Option<Arc<WorldObjects>> {
    let world: Arc<dyn std::any::Any + Send + Sync> = world_objects_any()?;
    world.downcast().ok()
}
#[cfg(feature = "map-viewer")]
impl WorldObjectsSlot for WorldObjects {
    fn retire(&self) -> Result<(), String> {
        WorldObjects::retire(self)
    }
}
