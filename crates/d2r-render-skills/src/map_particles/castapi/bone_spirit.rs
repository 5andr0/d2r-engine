//! Original hero and Knight Bone Spirit projectile definitions.
//!
//! Resolve the current caster's release separately from the projectile. The
//! guidance predicate takes the classic remaining lifetime and the native
//! footprint distance to a currently valid, live, hostile unit lock.

use d2r_game::{missile_collision::MissileRow, skills::Tsv};

use crate::map_particles::cast::{
    Creation, MISSILES_JSON, MISSILES_TXT, MissilePlan, Read, SKILLS_TXT,
    explosion_plan, int, json_of, tsv_rows, missile_unit_plan,
};

pub const HERO_BONE_SPIRIT: u32 = 93;
pub const KNIGHT_BONE_SPIRIT: u32 = 211;

pub struct BoneSpiritSource {
    pub flight: MissilePlan,
    pub impact: MissilePlan,
    pub row: MissileRow,
    pub start_sound: String,
    /// Search radius of the server's separate hit/replacement route.
    pub server_replacement_radius_subtiles: i32,
    client_reaim_ticks: i32,
}

impl BoneSpiritSource {
    pub fn load(read: Read<'_>, id: u32) -> Result<Self, String> {
        let (name, missile, missile_id) = match id {
            HERO_BONE_SPIRIT => ("Bone Spirit", "bonespirit", 193),
            KNIGHT_BONE_SPIRIT => ("MonBoneSpirit", "monbonespirit", 329),
            _ => return Err(format!("Skill {id} has no Bone Spirit source route")),
        };
        let skills = tsv_rows(&read(SKILLS_TXT)?);
        let skill = skills
            .iter()
            .find(|row| {
                row.get("skill").is_some_and(|s| s == name) && int(row, "*Id") == Some(id as i32)
            })
            .ok_or_else(|| format!("skills.txt has no original {name}"))?;
        if int(skill, "srvdofunc") != Some(10)
            || int(skill, "cltdofunc") != Some(18)
            || ["srvmissilea", "srvmissileb", "cltmissilea"]
                .into_iter()
                .any(|key| !skill.get(key).is_some_and(|s| s == missile))
        {
            return Err(format!("{name}: original skill dispatch differs"));
        }
        let start_sound = skill
            .get("stsound")
            .filter(|cue| !cue.is_empty())
            .ok_or_else(|| format!("{name}: missing original start cue"))?
            .clone();

        let missile_bytes = read(MISSILES_TXT)?;
        let row = MissileRow::find(&Tsv::parse(&missile_bytes), missile)
            .ok_or_else(|| format!("missiles.txt has no {missile}"))?;
        if row.id != missile_id
            || (
                row.srv_do_func,
                row.clt_do_func,
                row.srv_hit_func,
                row.clt_hit_func,
            ) != (7, 7, 10, 13)
            || !row.client_col
            || !row.always_explode
            || row.explosion_missile != "bonespiritexplode"
        {
            return Err(format!(
                "{missile}: original guided missile dispatch differs"
            ));
        }
        let missiles = tsv_rows(&missile_bytes);
        let source_row = missiles
            .iter()
            .find(|row| int(row, "*ID") == Some(missile_id))
            .ok_or_else(|| format!("{missile}: no motion row"))?;
        if int(source_row, "VelLev").unwrap_or(0) != 0 {
            return Err(format!(
                "{missile}: rank-dependent motion needs a different plan"
            ));
        }
        let client_reaim_ticks = int(source_row, "CltParam1")
            .filter(|&ticks| ticks > 0)
            .unwrap_or(5);
        let server_replacement_radius_subtiles = int(source_row, "Param2")
            .filter(|&r| r > 0)
            .ok_or_else(|| format!("{missile}: missing server replacement radius"))?;

        let map = json_of(read, MISSILES_JSON)?;
        let flight = missile_unit_plan(read, &map, source_row, id, name, Creation::Single, 0)?;
        let impact = explosion_plan(read, &map, &missiles, &row.explosion_missile, id, name)?;
        Ok(Self {
            flight,
            impact,
            row,
            start_sound,
            server_replacement_radius_subtiles,
            client_reaim_ticks,
        })
    }

    /// Client missile-do 7. Its reaim occurs before the ordinary
    /// missile step. A ground cast has no unit lock and supplies None.
    pub fn client_reaim(
        &self,
        remaining_ticks: i32,
        locked_distance_subtiles: Option<i32>,
    ) -> bool {
        remaining_ticks > 0
            && remaining_ticks % self.client_reaim_ticks == 0
            && locked_distance_subtiles.is_some_and(|distance| (4..=24).contains(&distance))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the installed Bone Spirit skill, missile, HD entity and particle sources"]
    fn installed_hero_and_knight_share_original_spirit_and_child() {
        let game = d2r_assets::gamefiles::require();
        let read = |p: &str| game.read(p).map_err(|e| format!("{p}: {e}"));
        let hero = BoneSpiritSource::load(&read, HERO_BONE_SPIRIT).unwrap();
        let knight = BoneSpiritSource::load(&read, KNIGHT_BONE_SPIRIT).unwrap();
        for (source, missile, start, travel) in [
            (
                &hero,
                193,
                "necromancer_bone_cast",
                "necromancer_bonespirit_1",
            ),
            (&knight, 329, "monster_cast_fire", "monster_bonespirit"),
        ] {
            assert_eq!(
                (source.row.id, source.row.vel, source.row.range),
                (missile, 12, 128)
            );
            assert_eq!(
                (
                    source.start_sound.as_str(),
                    source.row.travel_sound.as_str()
                ),
                (start, travel)
            );
            assert_eq!(source.row.hit_sound, "paladin_holybolt_impact_1");
            assert_eq!(source.flight.offset, [0.0, 4.5, 0.0]);
            assert_eq!(source.flight.track_transition, None);
            assert_eq!(
                (source.impact.offset, source.impact.range_frames),
                ([0.0, 3.0, 0.0], 12.0)
            );
            assert_eq!(source.server_replacement_radius_subtiles, 15);
            for (ticks, distance, reaim) in [
                (128, Some(10), false),
                (125, None, false),
                (125, Some(3), false),
                (125, Some(4), true),
                (120, Some(24), true),
                (120, Some(25), false),
                (0, Some(4), false),
            ] {
                assert_eq!(source.client_reaim(ticks, distance), reaim);
            }
        }
        assert_eq!(hero.flight.program, knight.flight.program);
        assert_eq!(hero.impact.program, knight.impact.program);
        let flight =
            d2r_particles::pvm::EffectProgram::bind(&read(&hero.flight.program).unwrap()).unwrap();
        assert!(
            flight
                .layers
                .iter()
                .flat_map(|layer| &layer.renderers)
                .any(|r| r.model == Some(false))
        );
        d2r_particles::pvm::EffectProgram::bind(&read(&hero.impact.program).unwrap()).unwrap();
    }

    #[test]
    #[ignore = "reads the original missile mesh, skeleton and animation"]
    fn installed_bone_spirit_draw_model_uses_original_animated_pose() {
        use d2r_animation::{decode, pose_original, resolve_palette};
        use d2r_assets::{
            actor::diagnostic_lod_path, gr2::Reader, model::read_model, skeleton::read_skeleton,
        };
        use d2r_map::generation::object_pose::bundle_path;

        let game = d2r_assets::gamefiles::require();
        let read = |p: &str| game.read(p).map_err(|e| format!("{p}: {e}"));
        let source = BoneSpiritSource::load(&read, HERO_BONE_SPIRIT).unwrap();
        let bound = d2r_particles::pvm::EffectProgram::bind(&read(&source.flight.program).unwrap())
            .unwrap();
        let model = bound.model();
        let draw = model
            .objects
            .iter()
            .find(|o| {
                o.links("Properties")
                    .into_iter()
                    .filter_map(|u| model.object(u))
                    .any(|p| {
                        p.string("PropertyName") == "Animation.AnimationFile"
                            && !p.string("PropertyValueStr").is_empty()
                    })
            })
            .expect("original animated mesh renderer");
        let property = |name| {
            draw.links("Properties")
                .into_iter()
                .filter_map(|u| model.object(u))
                .find(|p| p.string("PropertyName") == name)
                .unwrap_or_else(|| panic!("missing animated model property {name}"))
        };
        let mesh = property("General.Mesh").string("PropertyValueStr");
        let skeleton = property("Animation.Skeleton").string("PropertyValueStr");
        let animation = property("Animation.AnimationFile").string("PropertyValueStr");
        let get = |p: &str| read(p).unwrap_or_else(|error| panic!("{error}"));
        let mesh_bytes = get(&diagnostic_lod_path(mesh, 0).unwrap());
        let skeleton_bytes = get(skeleton);
        let animation_bytes = get(&bundle_path(animation));
        let mesh = read_model(&mut Reader::new(&mesh_bytes).unwrap()).unwrap();
        let skeleton = read_skeleton(&mut Reader::new(&skeleton_bytes).unwrap()).unwrap();
        let animations =
            decode::animation_names(&mut Reader::new(&animation_bytes).unwrap()).unwrap();
        let [name] = animations.as_slice() else {
            panic!("ambiguous original Bone Spirit clip: {animations:?}")
        };
        let clip =
            decode::read_animation(&mut Reader::new(&animation_bytes).unwrap(), name).unwrap();
        let a = pose_original(&skeleton, &clip, 0.0).unwrap();
        let b = pose_original(&skeleton, &clip, clip.duration * 0.25).unwrap();
        assert!(mesh.meshes.iter().any(|part| {
            part.skinned
                && resolve_palette(&skeleton, &part.bone_names)
                    .unwrap()
                    .into_iter()
                    .any(|joint| a.skin[joint] != b.skin[joint])
        }));
        println!(
            "Bone Spirit original clip={name} duration={} step={} tracks={} speed_bytes={:?} loop_bytes={:?}",
            clip.duration,
            clip.time_step,
            clip.tracks.len(),
            property("Animation.Speed").bytes("PropertyValueNumeric"),
            property("Animation.LoopCount").bytes("PropertyValueNumeric"),
        );
    }
}
