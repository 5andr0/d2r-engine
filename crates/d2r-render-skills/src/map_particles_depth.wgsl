// Resolve the scene depth at each pixel to a view-space distance.
struct Projection {
    scale: f32,
    offset: f32,
    clear_distance: f32,
    reverse_z: f32,
}

@group(0) @binding(0) var scene: texture_depth_2d;
@group(0) @binding(1) var<uniform> camera: Projection;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corners = array<vec2f, 3>(
        vec2f(-1, -1),
        vec2f(-1,  3),
        vec2f( 3, -1),
    );
    return vec4f(corners[index], 0, 1);
}

@fragment
fn fragment(@builtin(position) pixel: vec4f) -> @location(0) f32 {
    let depth = textureLoad(scene, vec2i(pixel.xy), 0);
    let cleared = select(depth >= 1.0, depth <= 0.0, camera.reverse_z != 0.0);
    if cleared {
        return camera.clear_distance;
    }

    // depth = (scale * z + offset) / w. A negative scale denotes w = 1.
    if camera.scale < 0.0 {
        return (depth - camera.offset) / camera.scale;
    }
    // Perspective uses w = z for either depth convention.
    return camera.offset / (depth - camera.scale);
}
