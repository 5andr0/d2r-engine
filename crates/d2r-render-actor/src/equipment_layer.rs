//! Equipment animation layer: weight state and the additive layer pose.
use std::collections::BTreeMap;
use std::sync::Arc;

/// One `ChangeEquipmentLayerWeight` timeline event of a body clip (SOURCE fields).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerEvent {
    pub time: f32,
    /// None = the event's `duration` -1 (the rest of the clip).
    pub duration: Option<f32>,
    pub weight: f32,
    pub blend_in: f32,
    pub blend_out: f32,
}

/// At or below this weight a layer is inactive: no clock step, no sample, no add (SOURCE constant).
pub const LAYER_ACTIVE: f32 = 0.001;
/// At or above this weight the additive delta is applied without the identity blend (SOURCE constant).
pub const LAYER_FULL: f32 = 0.999;
/// |blend time| at or below this is an instant weight change (SOURCE constant).
const LAYER_INSTANT: f32 = 1e-15;

pub type Tf = d2r_animation::Transform;
/// 3x3 matrices are row-major arrays of the column-vector maths form (`L p`).
fn m3mul(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    let mut r = [0f32; 9];
    for i in 0..3 {
        for j in 0..3 {
            r[i * 3 + j] = (0..3).map(|k| a[i * 3 + k] * b[k * 3 + j]).sum();
        }
    }
    r
}
fn m3t(a: &[f32; 9]) -> [f32; 9] {
    [a[0], a[3], a[6], a[1], a[4], a[7], a[2], a[5], a[8]]
}
fn m3v(a: &[f32; 9], v: &[f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| (0..3).map(|k| a[i * 3 + k] * v[k]).sum())
}
fn m3inv(a: &[f32; 9]) -> std::result::Result<[f32; 9], String> {
    let c = [a[4] * a[8] - a[5] * a[7], a[5] * a[6] - a[3] * a[8], a[3] * a[7] - a[4] * a[6]];
    let det = a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
    if !(det.abs() > 1e-30) || !det.is_finite() {
        return Err(format!("singular scale-shear (det {det})"));
    }
    let k = 1. / det;
    Ok([
        c[0] * k,
        (a[2] * a[7] - a[1] * a[8]) * k,
        (a[1] * a[5] - a[2] * a[4]) * k,
        c[1] * k,
        (a[0] * a[8] - a[2] * a[6]) * k,
        (a[2] * a[3] - a[0] * a[5]) * k,
        c[2] * k,
        (a[1] * a[6] - a[0] * a[7]) * k,
        (a[0] * a[4] - a[1] * a[3]) * k,
    ])
}
/// Rotation of quaternion `[x, y, z, w]` (any length, as `d2r_animation::compose`), column-vector form.
fn qrot(q: &[f32; 4]) -> [f32; 9] {
    let [x, y, z, w] = *q;
    let n = x * x + y * y + z * z + w * w;
    let k = if n > 0. { 2. / n } else { 0. };
    [
        1. - k * (y * y + z * z),
        k * (x * y - z * w),
        k * (x * z + y * w),
        k * (x * y + z * w),
        1. - k * (x * x + z * z),
        k * (y * z - x * w),
        k * (x * z - y * w),
        k * (y * z + x * w),
        1. - k * (x * x + y * y),
    ]
}
/// Hamilton product `a b` of `[x, y, z, w]` quaternions.
fn qmul(a: &[f32; 4], b: &[f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = *a;
    let [bx, by, bz, bw] = *b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}
/// The stored 9 scale-shear floats are the transpose of the column-vector form (`compose` builds the
/// row-vector matrix `S R^T`).
fn ss_of(t: &Tf) -> [f32; 9] {
    m3t(&t.scale)
}
/// Granny transform Multiply(A, B) = A o B (B first): position A.P + R_A SS_A B.P, orientation
/// Q_A Q_B, scale-shear R_B^T SS_A R_B SS_B, flags A | B (STATIC).
/// `compose(multiply(a, b)) = compose(b) x compose(a)` (row vectors; CPU test).
pub fn granny_multiply(a: &Tf, b: &Tf) -> Tf {
    let (ra, rb) = (qrot(&a.rotation), qrot(&b.rotation));
    let (sa, sb) = (ss_of(a), ss_of(b));
    let pb = m3v(&m3mul(&ra, &sa), &b.translation);
    let ss = m3mul(&m3mul(&m3mul(&m3t(&rb), &sa), &rb), &sb);
    Tf { flags: a.flags | b.flags, translation: [0, 1, 2].map(|i| a.translation[i] + pb[i]), rotation: qmul(&a.rotation, &b.rotation), scale: m3t(&ss) }
}
/// Granny BuildInverse: orientation conjugate, scale-shear R SS^-1 R^T, position -(SS^-1 R^T) P.
pub fn granny_inverse(a: &Tf) -> std::result::Result<Tf, String> {
    let r = qrot(&a.rotation);
    let si = m3inv(&ss_of(a))?;
    let ss = m3mul(&m3mul(&r, &si), &m3t(&r));
    let p = m3v(&m3mul(&si, &m3t(&r)), &a.translation);
    let [x, y, z, w] = a.rotation;
    Ok(Tf { flags: a.flags, translation: p.map(|v| -v), rotation: [-x, -y, -z, w], scale: m3t(&ss) })
}
/// Granny LinearBlend(identity, d, w) as the game's routine does it: flags of d;
/// position w P (flag 1, else 0); orientation (1 - w) I + (+/-w) Q with the hemisphere sign of dot(I, Q),
/// normalised (flag 2, else identity); scale-shear (1 - w) I + w SS (flag 4, else identity).
pub fn granny_blend_identity(d: &Tf, w: f32) -> Tf {
    let mut out = Tf { flags: d.flags, translation: [0.; 3], rotation: [0., 0., 0., 1.], scale: [1., 0., 0., 0., 1., 0., 0., 0., 1.] };
    if d.flags & 1 != 0 {
        out.translation = d.translation.map(|v| w * v);
    }
    if d.flags & 2 != 0 {
        let wb = if d.rotation[3] >= 0. { w } else { -w };
        let mut q = d.rotation.map(|v| wb * v);
        q[3] += 1. - w;
        let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
        if n > 0. {
            q = q.map(|v| v / n);
        }
        out.rotation = q;
    }
    if d.flags & 4 != 0 {
        let id = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
        out.scale = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|i| (1. - w) * id[i] + w * d.scale[i]);
    }
    out
}
/// The additive equipment layer on a local pose (SOURCE formula, live read for the reference): per bone
/// `base = base o lerp(identity, reference^-1 o layer, w)`, nothing at w <= 0.001, no lerp at w >= 0.999.
/// The reference pose is the layer clip's frame 0 (LIVE READ of the game's layer instance).
pub fn apply_layer(base: &mut [Tf], frame0: &[Tf], layer: &[Tf], w: f32) -> std::result::Result<(), String> {
    if !(w > LAYER_ACTIVE) {
        return Ok(());
    }
    if base.len() != frame0.len() || base.len() != layer.len() {
        return Err(format!("layer pose bones {} / {} / {}", base.len(), frame0.len(), layer.len()));
    }
    for ((b, r), l) in base.iter_mut().zip(frame0).zip(layer) {
        let mut d = granny_multiply(&granny_inverse(r)?, l);
        if w < LAYER_FULL {
            d = granny_blend_identity(&d, w);
        }
        *b = granny_multiply(b, &d);
    }
    Ok(())
}
/// Local transforms of `a` at `time` over `s` (bones without a track keep their rest local), as
/// `d2r_animation::sample_locals` before its compose.
pub fn sample_local_transforms(s: &d2r_assets::skeleton::Skeleton, a: &d2r_animation::Animation, time: f32) -> std::result::Result<Vec<Tf>, String> {
    if !(time.is_finite() && time >= 0. && time <= a.duration) {
        return Err(format!("clip time {time} outside 0..{}", a.duration));
    }
    let tracks: BTreeMap<&str, &d2r_animation::Track> = a.tracks.iter().map(|t| (t.name.as_str(), t)).collect();
    s.bones
        .iter()
        .map(|b| {
            let mut l = b.local.clone();
            if let Some(t) = tracks.get(b.name.as_str()) {
                if !(t.position.dimension == 3 && t.orientation.dimension == 4 && t.scale.dimension == 9) {
                    return Err(format!("{}: pose curve channel mismatch", b.name));
                }
                let pos = d2r_animation::sample_original(&t.position, time).map_err(|x| x.to_string())?;
                let rot = d2r_animation::sample_original(&t.orientation, time).map_err(|x| x.to_string())?;
                let sc = d2r_animation::sample_original(&t.scale, time).map_err(|x| x.to_string())?;
                l.translation.copy_from_slice(&pos);
                l.rotation.copy_from_slice(&rot);
                l.scale.copy_from_slice(&sc);
            }
            Ok(l)
        })
        .collect()
}
/// The equipment layer `(clip, t, w)` on a built base pose (plain, crossfade or runcast's run + cast):
/// per bone `local' = compose(D) x local` with `D = lerp(identity, frame0^-1 o layer(t), w)` (D = the full delta at
/// w >= 0.999), i.e. `local o D` as [`apply_layer`] does on transforms (row-vector matrices: compose(a o b) =
/// compose(b) x compose(a)); then the world build again. Nothing changes at w <= 0.001.
pub fn layer_pose(skeleton: &d2r_assets::skeleton::Skeleton, clips: &[(String, d2r_animation::Animation)], base: d2r_animation::Pose, l: &(String, f32, f32)) -> std::result::Result<d2r_animation::Pose, String> {
    let (lc, lt, w) = l;
    if !(*w > LAYER_ACTIVE) {
        return Ok(base);
    }
    let a = clips.iter().find(|(c, _)| c == lc).map(|(_, a)| a).ok_or(format!("equipment layer clip {lc} not loaded"))?;
    let frame0 = sample_local_transforms(skeleton, a, 0.)?;
    let layer = sample_local_transforms(skeleton, a, lt.clamp(0., a.duration))?;
    if base.local.len() != frame0.len() {
        return Err(format!("layer pose bones {} / {}", base.local.len(), frame0.len()));
    }
    let mut local = Vec::with_capacity(base.local.len());
    for ((m, r), x) in base.local.iter().zip(&frame0).zip(&layer) {
        let mut d = granny_multiply(&granny_inverse(r)?, x);
        if *w < LAYER_FULL {
            d = granny_blend_identity(&d, *w);
        }
        local.push(d2r_animation::multiply(&d2r_animation::compose(&d).map_err(|e| e.to_string())?, m));
    }
    let parents: Vec<i32> = skeleton.bones.iter().map(|b| b.parent).collect();
    let inverse: Vec<d2r_animation::Matrix> = skeleton.bones.iter().map(|b| b.inverse).collect();
    d2r_animation::build_pose(&parents, &inverse, &local).map_err(|e| e.to_string())
}

/// One equipment layer instance of the drawn actor: weight, target, rate, its own clock and the active event.
/// SOURCE (static read): the item's apply sets current = target = defaultEnabledWeight, rate 0; an event start
/// sets target = weight, rate = 1/blendIn (instant if 0); an event end sets target = the default weight, rate =
/// 1/blendOut (instant if 0); per frame current moves linearly by dt x rate, clamped at the target; the layer
/// clock advances only while current > 0.001. HYPOTHESIS: the end runs when the body leaves the event's
/// interval (time + duration, -1 = to the clip end, or the clip changes); the events act after the frame's
/// weight and clock step; the 1/30 s clip (loopCount 1) holds its end pose after its end.
#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentLayer {
    pub clip: String,
    pub duration: f32,
    pub default: f32,
    pub current: f32,
    pub target: f32,
    pub rate: f32,
    pub t: f32,
    pub events: Arc<BTreeMap<String, Vec<LayerEvent>>>,
    active: Option<(String, usize)>,
}
impl EquipmentLayer {
    pub fn new(clip: &str, duration: f32, default: f32, events: Arc<BTreeMap<String, Vec<LayerEvent>>>) -> Self {
        Self { clip: clip.into(), duration, default, current: default, target: default, rate: 0., t: 0., events, active: None }
    }
    /// One frame: weight step, clock step, then the events at body clip time `t` of `clip`.
    pub fn step(&mut self, clip: &str, t: f32, dt: f32) {
        let dt = dt.max(0.);
        if self.current < self.target {
            self.current = (self.current + dt * self.rate).min(self.target);
        } else if self.current > self.target {
            self.current = (self.current - dt * self.rate).max(self.target);
        }
        if self.current > LAYER_ACTIVE {
            self.t += dt;
        }
        let now = self.events.get(clip).and_then(|v| v.iter().enumerate().rev().find(|(_, e)| t >= e.time && e.duration.is_none_or(|d| t < e.time + d)).map(|(i, _)| (clip.to_string(), i)));
        if now == self.active {
            return;
        }
        if let Some((c, i)) = self.active.take() {
            let out = self.events[&c][i].blend_out;
            self.set_target(self.default, out);
        }
        if let Some((c, i)) = &now {
            let e = self.events[c][*i].clone();
            self.set_target(e.weight, e.blend_in);
        }
        self.active = now;
    }
    fn set_target(&mut self, target: f32, seconds: f32) {
        self.target = target;
        if seconds.abs() > LAYER_INSTANT {
            self.rate = 1. / seconds.abs();
        } else {
            self.rate = 0.;
            self.current = target;
        }
    }
    /// The pose key part: (layer clip, layer time clamped to the clip, weight) while active.
    pub fn key(&self) -> Option<(String, f32, f32)> {
        (self.current > LAYER_ACTIVE).then(|| (self.clip.clone(), self.t.min(self.duration), self.current))
    }
}
