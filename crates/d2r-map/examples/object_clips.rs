//! The mode clips of an object's `combined.animations` bundle.
//!
//! An object's AnimationStateMachine (e.g. `rogue_bonfire_state_machine.json`) binds each
//! state (modeId) to a clip name. For every clip in the bundle this prints the duration and,
//! per transform track (bone), the position and scale diagonal sampled at the clip's start,
//! middle and end (`d2r_animation::sample_original`). A bone whose scale is 0 in a clip hides
//! the rigid mesh bound to it in that mode.
//!
//! An argument ending in `.model` prints that model's meshes instead (name, render layer,
//! skinned, bones, groups with their Albedo map): the layers a timeline's
//! `SetSingleMeshLayerVisibility` events address.
//!
//! Usage: object_clips data/hd/objects/env_wood/rogue_bonfire/animation/combined.animations
//! Env: D2R_GAME_FILES, D2R_CASCLIB.
use d2r_assets::gr2::Reader;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    for rel in std::env::args().skip(1) {
        let bytes = g.read(&rel).map_err(|e| e.0)?;
        if rel.ends_with(".model") {
            let model = d2r_assets::model::read_model(&mut Reader::new(&bytes)?)?;
            for m in &model.meshes {
                let maps: Vec<Option<&String>> = m.groups.iter().map(|g| g.texture_maps.get("Albedo").or_else(|| g.texture_maps.values().next())).collect();
                println!("{rel}: mesh {} render layer {} skinned {} bones {} vertices {} groups {} maps {maps:?}", m.name, m.render_layer, m.skinned, m.bone_names.len(), m.vertices.len(), m.groups.len());
            }
            continue;
        }
        let mut r = Reader::new(&bytes)?;
        let root = r.root();
        let f = r.find(root, "Animations")?;
        let mut names = vec![];
        for a in r.array(f)? {
            let nf = r.find(a, "Name")?;
            names.push(r.string(nf)?);
        }
        println!("{rel}: clips {names:?}");
        for name in &names {
            let a = d2r_animation::decode::read_animation(&mut Reader::new(&bytes)?, name)?;
            println!("  clip {name}: duration {:.3} s, time step {:.4}, tracks {}", a.duration, a.time_step, a.tracks.len());
            for t in &a.tracks {
                let mut cols = vec![];
                for time in [0., a.duration * 0.5, a.duration] {
                    let p = d2r_animation::sample_original(&t.position, time)?;
                    let s = d2r_animation::sample_original(&t.scale, time)?;
                    let q = d2r_animation::sample_original(&t.orientation, time)?;
                    cols.push(format!("t {time:.2}: pos [{:.3}, {:.3}, {:.3}] rot [{:.3}, {:.3}, {:.3}, {:.3}] scale [{:.3}, {:.3}, {:.3}]", p[0], p[1], p[2], q[0], q[1], q[2], q[3], s[0], s[4], s[8]));
                }
                println!(
                    "    track {:?} (position knots {}, scale knots {}, scale identity {}): {}",
                    t.name,
                    t.position.times.len(),
                    t.scale.times.len(),
                    t.scale.identity,
                    cols.join(" | ")
                );
            }
        }
    }
    Ok(())
}
