//! clientmove batch (`bin/client-walk`): the drawn local hero's feet, for the foot-slide measurement.

impl super::WorldScene {
    /// Foot bone world positions (plan HD) of the resident Sorceress avatar in the pose drawn by the last frame, and
    /// its (moving, standing) clips and loop clock rate; None before the avatar is resident.
    pub fn hero_feet(&mut self) -> Option<(Vec<(String, [f32; 3])>, String, String, f32)> {
        let a = self.scene.avatars()?.active_actor();
        let (moving, standing, rate) = a.locomotion();
        Some((a.feet_world().ok()?, moving.to_string(), standing.to_string(), rate))
    }

    /// A fixed frame time (seconds) for the following frames instead of the real one (a capture-rate sequence);
    /// None: the real frame time.
    pub fn set_fixed_dt(&mut self, dt: Option<f32>) {
        if dt.is_none() {
            self.scene.finish_bench_pass_trace();
        }
        self.fixed_dt = dt;
    }

    /// The drawn pose key's clip of the avatar (the loop or an action).
    pub fn hero_clip(&mut self) -> Option<String> {
        Some(self.scene.avatars()?.active_actor().pose_key_now().ok()?.clip)
    }

    /// clientmove batch (`bin/client-other-players`): the drawn clip of other player `id` (the loop or an action), its
    /// (moving, standing) loop clips and loop clock rate, and its yaw; None while it is not drawn.
    pub fn other_clip(&self, id: u32) -> Option<(String, String, String, f32, f32)> {
        let a = self.scene.others.as_ref()?.actor(id)?;
        let (moving, standing, rate) = a.locomotion();
        Some((a.pose_key_now().ok()?.clip, moving.to_string(), standing.to_string(), rate, a.yaw()))
    }

    /// drharro batch (`bin/client-harrogath`): the drawn root (feet) of other player `id`, plan HD.
    pub fn other_foot(&self, id: u32) -> Option<[f32; 3]> {
        Some(self.scene.others.as_ref()?.actor(id)?.at())
    }

    /// Whether other players `a` and `b` draw from one shared model set.
    pub fn others_share(&self, a: u32, b: u32) -> Option<bool> {
        self.scene.others.as_ref()?.shares_set(a, b)
    }

    /// Every given other player's look finished loading (drawn or withheld), and the (actors, item units) staged in
    /// the last frame.
    pub fn others_state(&self) -> (bool, [usize; 2]) {
        self.scene.others.as_ref().map_or((false, [0; 2]), |o| (o.settled(), o.drawn))
    }

    /// Installs an other-player tracker made before the world opened (its looks requested early with
    /// `Others::prewarm`, so they load while the world opens).
    pub fn install_others(&mut self, others: crate::world_host::others::Others) {
        self.scene.others = Some(others);
    }

    /// The batch's exit diagnosis: drops the world one part at a time and names each part first (the other players
    /// part by part, the connected player, the monsters waiting, the units, the source, then the scene).
    pub fn teardown(self, mark: &mut dyn FnMut(&str)) {
        let mut me = self;
        if let Some(o) = me.scene.others.take() {
            o.teardown(mark);
        }
        let super::WorldScene { scene, src, units, unit_stage, cows_waiting, objects_source, player, .. } = me;
        mark("world player");
        drop(player);
        mark("world cows_waiting");
        drop(cows_waiting);
        mark("world units");
        drop((units, unit_stage));
        mark("world objects_source");
        drop(objects_source);
        mark("world src");
        drop(src);
        mark("world scene");
        drop(scene);
        mark("world rest");
    }
}
