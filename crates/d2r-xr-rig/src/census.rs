//! vrhands phase 1: census of the installed hero skeletons (arm and hand joints).

use d2r_animation::{Matrix, Skeleton};
use glam::{Mat4, Quat, Vec3};

/// The eight installed hero rigs (`data/hd/character/player/<hero>/skeleton/<hero>.skeleton`).
pub const HEROES: [&str; 8] = ["amazon", "assassin", "barbarian", "druid", "necromancer", "paladin", "sorceress", "warlock"];

pub fn skeleton_path(hero: &str) -> String {
    format!("data/hd/character/player/{hero}/skeleton/{hero}.skeleton")
}
pub fn animations_path(hero: &str) -> String {
    format!("data/hd/character/player/{hero}/animation/combined.animations")
}

/// Column-vector form of a row-vector source matrix.
pub fn mat(m: &Matrix) -> Mat4 {
    Mat4::from_cols_array(m)
}

/// World bind matrices from the inverse binds (column-vector form).
pub fn bind_world(s: &Skeleton) -> Vec<Mat4> {
    s.bones.iter().map(|b| mat(&b.inverse).inverse()).collect()
}

/// World matrices composed from local matrices (column-vector form) in parent-first order.
pub fn compose_world(parents: &[i32], local: &[Mat4]) -> Vec<Mat4> {
    let mut world: Vec<Mat4> = Vec::with_capacity(local.len());
    for (i, l) in local.iter().enumerate() {
        let p = parents[i];
        world.push(if p >= 0 { world[p as usize] * *l } else { *l });
    }
    world
}

/// A full JSON dump of a skeleton (names, parents, bind local TRS, world bind position and axes), the raw input of
/// the census tables.
pub fn dump(s: &Skeleton) -> serde_json::Value {
    let world = bind_world(s);
    let bones: Vec<serde_json::Value> = s
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let w = world[i];
            let (_, wr, wt) = w.to_scale_rotation_translation();
            serde_json::json!({
                "i": i, "name": b.name, "parent": b.parent,
                "t": b.local.translation, "r": b.local.rotation, "s": b.local.scale,
                "world_t": wt.to_array(),
                "world_r": [wr.x, wr.y, wr.z, wr.w],
                "world_x": w.x_axis.truncate().to_array(), "world_y": w.y_axis.truncate().to_array(), "world_z": w.z_axis.truncate().to_array(),
            })
        })
        .collect();
    serde_json::json!({"name": s.name, "count": s.bones.len(), "bones": bones})
}

/// Local rotations (x, y, z, w) of a sampled pose for the named bones, from the local matrices of `sample_locals`.
pub fn local_rotations(s: &Skeleton, local: &[Matrix], names: &[&str]) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    for (i, b) in s.bones.iter().enumerate() {
        if names.is_empty() || names.contains(&b.name.as_str()) {
            let (_, r, t) = mat(&local[i]).to_scale_rotation_translation();
            out.insert(b.name.clone(), serde_json::json!({"r": [r.x, r.y, r.z, r.w], "t": t.to_array()}));
        }
    }
    serde_json::Value::Object(out)
}

pub fn quat(r: [f32; 4]) -> Quat {
    Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize()
}
pub fn v3(a: [f32; 3]) -> Vec3 {
    Vec3::from_array(a)
}
