//! 887b original host functions (887r recipe C.1/C.2/C.4; NATIVE-EXEC vectors). Exact port of `probe_b/native_host.hpp`.
//! UNRESOLVED inputs stay explicit host inputs: owner velocity producer, object-mode mapping,
//! light hostFlag producer (host policy 0), pool constructor uid (fixture 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub t: [f32; 3],
    pub q: [f32; 4],
}
impl Default for Pose {
    fn default() -> Self {
        Pose { t: [0.0; 3], q: [0.0, 0.0, 0.0, 1.0] }
    }
}
fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x = a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1];
    let y = a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0];
    let z = a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3];
    let w = a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2];
    [x, y, z, w]
}
fn qrot(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let tx = 2.0 * (q[1] * v[2] - q[2] * v[1]);
    let ty = 2.0 * (q[2] * v[0] - q[0] * v[2]);
    let tz = 2.0 * (q[0] * v[1] - q[1] * v[0]);
    [v[0] + q[3] * tx + (q[1] * tz - q[2] * ty), v[1] + q[3] * ty + (q[2] * tx - q[0] * tz), v[2] + q[3] * tz + (q[0] * ty - q[1] * tx)]
}
/// `xform_w2w_f_masked`; `None` = mask without original evidence (refused).
pub fn w2w(mask: u32, has_owner: bool, cur: &Pose, prev: &Pose, p: [f32; 3]) -> Option<[f32; 3]> {
    let (enter, leave) = ((mask >> 3) & 3, (mask >> 5) & 3);
    let both = enter & 2 != 0 && leave & 2 != 0;
    if enter == leave || both || !has_owner {
        return Some(p);
    }
    // Mask 9 selects translation only between the previous and current owner.
    // Original Hammer calls this branch as the moving body's position evolves.
    if mask == 9 {
        return Some(std::array::from_fn(|axis| p[axis] + (cur.t[axis] - prev.t[axis])));
    }
    if mask != 11 {
        return None;
    }
    let qd = qmul(cur.q, [-prev.q[0], -prev.q[1], -prev.q[2], prev.q[3]]);
    let rt = qrot(qd, prev.t);
    let td = [cur.t[0] - rt[0], cur.t[1] - rt[1], cur.t[2] - rt[2]];
    let rp = qrot(qd, p);
    Some([rp[0] + td[0], rp[1] + td[1], rp[2] + td[2]])
}
/// `xform_w2w_d_masked`: direction-vector sibling of [`w2w`] (rotation only, no translation).
/// Mask 10 (`0b1010`: rotation-only, enter=1, leave=0) and mask 11 (`0b1011`) both apply relative rotation `qd`.
pub fn w2w_dir(mask: u32, has_owner: bool, cur: &Pose, prev: &Pose, d: [f32; 3]) -> Option<[f32; 3]> {
    let (enter, leave) = ((mask >> 3) & 3, (mask >> 5) & 3);
    let both = enter & 2 != 0 && leave & 2 != 0;
    if enter == leave || both || !has_owner {
        return Some(d);
    }
    if mask == 9 {
        return Some(d);
    }
    if mask != 10 && mask != 11 {
        return None;
    }
    let qd = qmul(cur.q, [-prev.q[0], -prev.q[1], -prev.q[2], prev.q[3]]);
    Some(qrot(qd, d))
}
/// `dxformdt_l2w_f_masked`; `None` = refused mask.
pub fn dxformdt_l2w(mask: u32, has_owner: bool, spawn_payload: bool, velocity: [f32; 3]) -> Option<[f32; 3]> {
    let (enter, leave) = ((mask >> 3) & 3, (mask >> 5) & 3);
    let (ep, lp) = (enter & 2 != 0, leave & 2 != 0);
    if enter == leave || (ep && lp) || (!ep && !lp) || spawn_payload || !has_owner {
        return Some([0.0; 3]);
    }
    if mask != 17 {
        return None;
    }
    Some(velocity)
}
fn qrot_mat(q: [f32; 4]) -> [[f32; 3]; 3] {
    let [x, y, z, w] = q;
    let xx = (x + x) * x;
    let yy = (y + y) * y;
    let zz = (z + z) * z;
    let xy = x * y;
    let xz = x * z;
    let yz = y * z;
    let xw = x * w;
    let yw = y * w;
    let zw = z * w;
    [
        [1.0 - (zz + yy), (zw + zw) + (xy + xy), (xz - yw) + (xz - yw)],
        [(xy - zw) + (xy - zw), 1.0 - (zz + xx), (yz + yz) + (xw + xw)],
        [(yw + yw) + (xz + xz), (yz - xw) + (yz - xw), 1.0 - (xx + yy)],
    ]
}
/// `dxformdt_l2w_f_masked` mask 19 (same verified rotation-derivative formula as `context::l2w::derivative19`,
/// used by `Safe_arrow.particles` for Magic Arrow 6 and Guided Arrow 22 under packaging / live_particles).
pub fn dxformdt_l2w_19(
    has_owner: bool,
    spawn_payload: bool,
    cur: &Pose,
    prev: &Pose,
    dt: f32,
    pin: [f32; 3],
    velocity: [f32; 3],
) -> [f32; 3] {
    if spawn_payload || !has_owner {
        return [0.0; 3];
    }
    let previous = qrot_mat(prev.q);
    let current = qrot_mat(cur.q);
    let reciprocal = if dt > f32::from_bits(0x2b8cbccc) { 1.0 / dt } else { 0.0 };
    let m: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| (current[i][j] - previous[i][j]) * reciprocal));
    std::array::from_fn(|i| (pin[2] * m[2][i] + pin[0] * m[0][i]) + (pin[1] * m[1][i] + velocity[i]))
}
#[derive(Clone, Copy, Debug)]
struct Record {
    uid: i32,
    slot: i32,
    effect_id: i32,
    alloc_flag: i32,
    host_flag: i32,
}
/// Light pool (C.1); also the decal pool (same helpers' rules, `alloc_with`). The original pool is one engine-wide manager; the reference probe (one effect
/// per process) and this port keep one pool per effect instance. Results differ only once 1024
/// lights are live (eviction), which the placed effects never reach.
#[derive(Clone)]
pub struct LightPool {
    owner: Vec<i32>,
    enabled: Vec<bool>,
    next_candidate: i32,
    uid_counter: i32,
    book: Vec<Record>,
}
const CAP: i32 = 1024;
impl Default for LightPool {
    fn default() -> Self {
        LightPool { owner: vec![-1; CAP as usize], enabled: vec![false; CAP as usize], next_candidate: 0, uid_counter: 0, book: Vec::new() }
    }
}
impl LightPool {
    pub fn alloc(&mut self, effect_id: i32) -> (i32, i32) {
        self.alloc_with(effect_id, false)
    }
    /// Allocation with the bookkeeping allocation flag. Lights pass false. Decals pass
    /// their `IsInfinite` input (the decal pool has the same layout and rules as this pool: grass
    /// native vectors). A full pool evicts the oldest record whose
    /// flag is false, so infinite decals are never evicted.
    pub fn alloc_with(&mut self, effect_id: i32, alloc_flag: bool) -> (i32, i32) {
        let mut slot = self.next_candidate;
        if slot >= CAP {
            if let Some(i) = self.book.iter().position(|r| r.alloc_flag == 0) {
                slot = self.book[i].slot;
                self.book.remove(i);
            }
        }
        if slot >= CAP {
            return (-1, -1);
        }
        self.enabled[slot as usize] = true;
        self.owner[slot as usize] = effect_id;
        let uid = self.uid_counter;
        self.uid_counter = self.uid_counter.wrapping_add(1);
        self.book.push(Record { uid, slot, effect_id, alloc_flag: alloc_flag as i32, host_flag: 0 });
        let mut n = self.next_candidate;
        while n < CAP && (self.enabled[n as usize] || self.owner[n as usize] != -1) {
            n += 1;
        }
        self.next_candidate = n;
        (uid, slot)
    }
    pub fn kill(&self, uid: i32, slot: i32, effect_id: i32) -> i32 {
        if self.book.iter().any(|r| r.uid == uid && r.slot == slot && r.effect_id == effect_id) { 0 } else { 1 }
    }
    pub fn update(&mut self, uid: i32, slot: i32, effect_id: i32, host_flag: i32, dead: bool) {
        if slot < 0 || slot >= CAP || self.owner[slot as usize] == -1 || self.owner[slot as usize] != effect_id {
            return;
        }
        if dead {
            self.book.retain(|r| r.uid != uid);
            self.enabled[slot as usize] = false;
            self.owner[slot as usize] = -1;
            if slot < self.next_candidate {
                self.next_candidate = slot;
            }
        } else {
            if let Some(r) = self.book.iter_mut().find(|r| r.slot == slot) {
                r.host_flag = host_flag;
            }
            self.enabled[slot as usize] = host_flag == 0;
        }
    }
    /// Live light handles (uid, slot, enabled) for a light consumer (M3.4).
    pub fn live(&self) -> impl Iterator<Item = (i32, i32, bool)> + '_ {
        self.book.iter().map(|r| (r.uid, r.slot, self.enabled[r.slot as usize]))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// 887r C.1/C.2/C.4 NATIVE-EXEC vectors (same as probe_b host_test.cpp).
    #[test]
    fn native_host_vectors() {
        let mut p = LightPool::default();
        assert_eq!(p.alloc(7), (0, 0));
        assert_eq!(p.alloc(7), (1, 1));
        assert_eq!(p.alloc(9), (2, 2));
        assert_eq!((p.kill(1, 1, 7), p.kill(1, 1, 9), p.kill(101, 1, 7)), (0, 1, 1));
        p.update(1, 1, 7, 1, false);
        assert!(!p.enabled[1]);
        p.update(1, 1, 7, 0, false);
        assert!(p.enabled[1]);
        p.update(1, 1, 9, 0, true);
        assert!(p.enabled[1] && p.owner[1] == 7 && p.kill(1, 1, 7) == 0);
        p.update(1, 1, 7, 0, true);
        assert!(!p.enabled[1] && p.owner[1] == -1 && p.kill(1, 1, 7) == 1);
        assert_eq!(p.alloc(7), (3, 1));
        p.update(-1, -1, 7, 0, true);
        assert_eq!(p.kill(-1, -1, 7), 1);
        for _ in 0..1021 {
            p.alloc(5);
        }
        assert_eq!(p.next_candidate, 1024);
        assert_eq!(p.book.len(), 1024);
        assert_eq!(p.alloc(5), (1025, 0));
        assert_eq!(p.kill(0, 0, 7), 1);
        // grass decal pool NATIVE-EXEC vectors: the light vectors plus IsInfinite.
        let mut d = LightPool::default();
        assert_eq!((d.alloc_with(7, false), d.alloc_with(7, false), d.alloc_with(9, true)), ((0, 0), (1, 1), (2, 2)));
        assert_eq!(d.book[2].alloc_flag, 1);
        assert_eq!((d.kill(1, 1, 7), d.kill(1, 1, 9), d.kill(101, 1, 7)), (0, 1, 1));
        d.update(1, 1, 7, 1, false);
        assert!(!d.enabled[1] && d.kill(1, 1, 7) == 0 && d.book[1].host_flag == 1);
        d.update(1, 1, 7, 0, false);
        assert!(d.enabled[1]);
        d.update(1, 1, 9, 0, true);
        assert!(d.enabled[1] && d.owner[1] == 7 && d.kill(1, 1, 7) == 0);
        d.update(1, 1, 7, 0, true);
        assert!(!d.enabled[1] && d.owner[1] == -1 && d.kill(1, 1, 7) == 1);
        assert_eq!(d.alloc_with(7, false), (3, 1));
        d.update(-1, -1, 7, 0, true);
        assert_eq!(d.kill(-1, -1, 7), 1);
        let mut d = LightPool::default();
        let (hi, ha) = (d.alloc_with(3, true), d.alloc_with(3, false));
        while d.next_candidate < 1024 {
            d.alloc_with(5, false);
        }
        assert_eq!(d.book.len(), 1024);
        assert_eq!(d.alloc_with(5, false), (1024, 1));
        assert_eq!((d.kill(hi.0, hi.1, 3), d.kill(ha.0, ha.1, 3), d.book.len()), (0, 1, 1024));
        let last = d.book[1023];
        assert_eq!((last.uid, last.slot, last.effect_id, last.alloc_flag), (1024, 1, 5, 0));
        let mut d = LightPool::default();
        while d.next_candidate < 1024 {
            d.alloc_with(5, true);
        }
        assert_eq!((d.alloc_with(5, false), d.book.len()), ((-1, -1), 1024));
        // w2w mask 11, moving owner
        let rot = |a: f32| [0.0, (a * 0.5).sin(), 0.0, (a * 0.5).cos()];
        let cur = Pose { t: [14.0, 26.0, 38.0], q: rot(0.7) };
        let prev = Pose { t: [10.0, 20.0, 30.0], q: rot(0.4) };
        let o = w2w(11, true, &cur, &prev, [0.0, 3.0, 2.75]).unwrap();
        for (a, b) in o.iter().zip([-3.60629f32, 9.0, 14.92228]) {
            assert!((a - b).abs() < 2e-4, "{o:?}");
        }
        assert_eq!(w2w(9, true, &cur, &prev, [0., 3., 2.75]), Some([4., 9., 10.75]));
        assert_eq!(w2w(9, true, &cur, &cur, [0., 3., 2.75]), Some([0., 3., 2.75]));
        assert_eq!(w2w(9, false, &cur, &prev, [0., 3., 2.75]), Some([0., 3., 2.75]));
        assert_eq!(w2w(8, true, &cur, &prev, [0., 3., 2.75]), None);
        assert_eq!(w2w(11, false, &cur, &prev, [1.0, 2.0, 3.0]), Some([1.0, 2.0, 3.0]));
        assert_eq!(dxformdt_l2w(17, true, false, [240.0, 360.0, 480.0]), Some([240.0, 360.0, 480.0]));
        assert_eq!(dxformdt_l2w(17, true, true, [240.0, 360.0, 480.0]), Some([0.0; 3]));
        assert_eq!(dxformdt_l2w(17, false, false, [240.0, 360.0, 480.0]), Some([0.0; 3]));
        assert_eq!(dxformdt_l2w_19(true, false, &cur, &cur, 1.0 / 60.0, [1.0, 2.0, 3.0], [10.0, 20.0, 30.0]), [10.0, 20.0, 30.0]);
        assert_eq!(dxformdt_l2w_19(true, true, &cur, &prev, 1.0 / 60.0, [1.0, 2.0, 3.0], [10.0, 20.0, 30.0]), [0.0; 3]);
        assert_eq!(dxformdt_l2w_19(false, false, &cur, &prev, 1.0 / 60.0, [1.0, 2.0, 3.0], [10.0, 20.0, 30.0]), [0.0; 3]);
        let r19 = dxformdt_l2w_19(true, false, &cur, &prev, 0.5, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert!(r19[0].is_finite() && r19[2].is_finite() && (r19[0] != 0.0 || r19[2] != 0.0), "{r19:?}");
    }
    /// Installed object fire programs (rogue_bonfire with its decal layer 4, torch, waypoint fire)
    /// bind without unported functions and run 600 frames with the camp object settings (camp_fx specs:
    /// native root word 0, slot added, owner rotation) at `__a_ObjectState` = `D2R_OBJSTATE` (default 0).
    /// Prints the live decal / light handles and the per-layer maximum live count. `D2R_FIRES` =
    /// ';'-separated `.particles` paths.
    #[test]
    #[ignore = "installed programs (D2R_FIRES)"]
    fn object_fires() {
        use crate::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
        for path in std::env::var("D2R_FIRES").unwrap().split(';') {
        println!("== {path}");
        let bytes = std::fs::read(path).unwrap();
        let program = std::sync::Arc::new(EffectProgram::bind(&bytes).unwrap());
        assert!(program.unresolved_functions.is_empty(), "{:?}", program.unresolved_functions);
        let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::ReferenceAddsSlot, owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]), object_state: Some(std::env::var("D2R_OBJSTATE").ok().and_then(|v| v.parse().ok()).unwrap_or(0)), ..Default::default() };
        let mut inst = EffectInstance::new(program.clone(), cfg).unwrap();
        let mut max = vec![0usize; program.layers.len()];
        let t = std::time::Instant::now();
        for f in 0..600 {
            inst.tick_frame(1.0 / 60.0).unwrap();
            for (m, p) in max.iter_mut().zip(&inst.pools) {
                *m = (*m).max(p.particles.iter().filter(|q| !q.is_dead()).count());
            }
            if f % 120 == 119 {
                println!("frame {f}: decals {:?} lights {}", inst.decals().live().collect::<Vec<_>>(), inst.lights().live().count());
            }
        }
        println!("600 frames in {:.1} ms; per-layer max live {max:?}", t.elapsed().as_secs_f64() * 1e3);
        println!("routes {:?}", program.routes.iter().map(|r| (r.channel.as_str(), r.target, r.global_event)).collect::<Vec<_>>());
        for (li, lp) in program.layers.iter().enumerate() {
            println!("layer {li}: kicks {:?} root_event {} max live {}", lp.kicked_events.iter().map(|k| k.channel.as_str()).collect::<Vec<_>>(), lp.root_event.len(), max[li]);
        }
        }
    }
}
