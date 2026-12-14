//! parts CPU check: for the 28-byte (skinned) camp env meshes, is the rest-pose skin palette
//! (inverse bind x rest joint world) the identity? If yes, the bone streams can be stripped and the
//! rows drawn at bind pose with vs_models_v key 0 (host policy); if not, the rest pose must be baked.
//! Reads the installed game (CASC) or the gamefiles mirror; prints one line per model.
use d2r_assets::{gr2::Reader, model::read_model, skeleton::read_skeleton, source::AssetSource};

const MODELS: &[&str] = &[
    "act1/town/act1_town_tents/act1_town_tent01_canvas_b/tent01_canvas_b",
    "act1/town/act1_town_tents/act1_town_tent01_canvas_d/tent01_canvas_d",
    "act1/town/act1_town_tents/act1_town_tent02_canvas_a/tent02_canvas_a",
    "act1/town/act1_town_tents/act1_town_tent02_canvas_b/tent02_canvas_b",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut casc = d2r_assets::casc::CascSource::locate()?;
    let mut list: Vec<String> = MODELS.iter().map(|m| format!("data/hd/env/model/{m}_lod0.model")).collect();
    if let Ok(extra) = std::env::var("D2R_REST_MODELS") {
        list = extra.split(',').map(str::to_string).collect();
    }
    for path in &list {
        let asset = match AssetSource::read(&mut casc, path) {
            Ok(a) => a,
            Err(e) => {
                println!("REST {path}: read error {e:?}");
                continue;
            }
        };
        let model = read_model(&mut Reader::new(asset.bytes())?)?;
        let skeleton = read_skeleton(&mut Reader::new(asset.bytes())?);
        let skinned: Vec<_> = model.meshes.iter().filter(|m| m.skinned).collect();
        let sk = match skeleton {
            Ok(s) => s,
            Err(e) => {
                println!("REST {path}: skinned meshes {} no skeleton in the model ({e:?})", skinned.len());
                continue;
            }
        };
        let parents: Vec<i32> = sk.bones.iter().map(|b| b.parent).collect();
        let inverse: Vec<[f32; 16]> = sk.bones.iter().map(|b| b.inverse).collect();
        let mut local = vec![];
        for b in &sk.bones {
            local.push(d2r_animation::compose(&b.local)?);
        }
        let pose = d2r_animation::build_pose(&parents, &inverse, &local)?;
        let mut worst = 0f32;
        let mut worst_bone = String::new();
        for (i, s) in pose.skin.iter().enumerate() {
            let id = d2r_animation::identity();
            let e = s.iter().zip(id.iter()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            if e > worst {
                worst = e;
                worst_bone = sk.bones[i].name.clone();
            }
        }
        for m in &skinned {
            let pal = d2r_assets::actor::bone_palette(m, &sk)?;
            let mut mw = 0f32;
            for &j in &pal {
                let id = d2r_animation::identity();
                let e = pose.skin[j as usize].iter().zip(id.iter()).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                mw = mw.max(e);
            }
            println!(
                "REST {path} mesh {} stride {} verts {} bones {} palette max|skin-I| {mw:.3e} {}",
                m.name,
                m.raw_vertices.stride(),
                m.vertices.len(),
                pal.len(),
                if mw < 1e-4 { "IDENTITY" } else { "NOT-IDENTITY" }
            );
        }
        println!("REST {path}: skeleton {} bones {} skinned meshes {} skeleton max|skin-I| {worst:.3e} at {worst_bone}", sk.name, sk.bones.len(), skinned.len());
    }
    Ok(())
}
