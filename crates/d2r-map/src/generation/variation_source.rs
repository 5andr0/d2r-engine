//! variant: the original draw source of `ModelVariationDefinitionComponent` selection
//! (a [`VariationDrawSource`] for the coldplains seam) and of
//! `TransformVariationDefinitionComponent`.
//!
//! Original (STATIC, D2R 3.3.93847):
//!
//! - Instantiating one definition (one preset/prefab JSON: its `entities`) builds a processing
//!   context on the stack. Its generator is an MT19937 that is re-seeded with the constant `1`
//!   for every call. No map seed, room seed, time or address enters it.
//! - The definition's component storages are processed in reverse type-index order. Model
//!   variation is registered after transform variation, so every model-variation draw of the
//!   file comes before the first transform-variation draw.
//! - Inside one storage the components are visited in reverse insertion order. The loader
//!   inserts in file order, so the last entity of the file draws first.
//! - A model-variation component with an empty list draws nothing; otherwise it consumes one
//!   word. The selection arithmetic is `model_variation::select_weighted`.
//! - A transform-variation component consumes one word per axis whose step count is not 1:
//!   rotation x, y, z, then scale x, y, z. Rotation step count =
//!   `trunc(ceil((max - min) / increment)) + 1` (so `max` is included: 0..360 step 180 has the
//!   three steps 0, 180, 360), scale step count = `trunc((max - min) / increment) + 1`;
//!   step = `word % count` (unsigned remainder, not the float scale of the model pick);
//!   value = `step * increment + min` (rotation additionally limited to `max`, degrees).
//!   The rotation becomes a quaternion by [`euler_orientation`].
//!
//! Consequence: the chosen child of every slot is a fixed property of the definition file. A
//! caller may resolve a file once ([`definition_draws`]) and treat the result as plain placed
//! models.
//!
//! Grades. STATIC: everything above. CPU test: this file. Matches user screenshot: see
//! the wiki page "Model variation draw source". Hypothesis (off by default,
//! [`OriginalDraws::with_nested_prefabs`]): an entity reached through a
//! `PrefabPlacementDefinitionComponent` is drawn by a separate call for the prefab file with
//! its own fresh generator.
//!
//! The seam's visit order does not matter here: every answer comes from the file's table, so
//! the caller needs no reordering.
use super::assembly::{TransformVariationVisit, VariationDrawSource, VariationVisit};
use super::seed_world::VariationFactory;
use super::window_packets::model_variation::select_weighted;
use d2r_assets::source::AssetSource;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Recorded with every selection made through [`OriginalDraws`].
pub const LABEL: &str = "variant original draw source: per definition file MT19937 seeded 1, variation components in reverse file order (STATIC, D2R 3.3.93847)";
/// Label when nested prefab entities are drawn too (hypothesis, see the module text).
pub const LABEL_NESTED: &str = "variant original draw source: per definition file MT19937 seeded 1, variation components in reverse file order (STATIC, D2R 3.3.93847); nested prefab files drawn as separate calls (hypothesis)";

/// The constant the original re-seeds the context generator with.
pub const ORIGINAL_SEED: u32 = 1;

/// MT19937 (32-bit Mersenne Twister, the standard `init_genrand` seeding).
#[derive(Clone)]
pub struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            let p = state[i - 1];
            state[i] = 0x6c07_8965u32.wrapping_mul(p ^ (p >> 30)).wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }
    /// The generator of one original instantiate call.
    pub fn original() -> Self {
        Self::new(ORIGINAL_SEED)
    }
    pub fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for k in 0..624 {
                let y = (self.state[k] & 0x8000_0000) | (self.state[(k + 1) % 624] & 0x7fff_ffff);
                self.state[k] = self.state[(k + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

/// One resolved `ModelVariationDefinitionComponent` of a definition file.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotDraw {
    /// Index in the file's `entities`.
    pub entity_index: usize,
    pub name: String,
    pub id: Value,
    /// Position of the word in the call's generator output (0 = first word).
    pub draw_index: usize,
    pub word: u32,
    /// Candidate weights in source order as the loader reads them (absent = 0).
    pub weights: Vec<f32>,
    /// Chosen candidate; `None` when a weight is not a number.
    pub candidate: Option<usize>,
    /// `filename` of the chosen candidate as authored.
    pub filename: Option<String>,
}

/// One resolved `TransformVariationDefinitionComponent` of a definition file.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformDraw {
    pub entity_index: usize,
    pub name: String,
    pub id: Value,
    pub position: [f32; 3],
    /// Words consumed in order: rotation x, y, z, scale x, y, z (`None`: axis draws nothing).
    pub words: [Option<u32>; 6],
    /// Position of the first consumed word in the call's generator output.
    pub first_draw_index: usize,
    pub rotation_degrees: [f32; 3],
    pub scale: [f32; 3],
    /// [`euler_orientation`] of `rotation_degrees`, `[x, y, z, w]`.
    pub orientation: [f32; 4],
}

/// Everything one original instantiate call draws for a definition file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DefinitionDraws {
    /// In file order.
    pub variations: Vec<SlotDraw>,
    /// In file order.
    pub transforms: Vec<TransformDraw>,
    /// Words consumed by the call.
    pub words: usize,
    by_id: HashMap<String, Vec<usize>>,
    transform_by_id: HashMap<String, Vec<usize>>,
}

impl DefinitionDraws {
    /// The slot of the entity with this `id`; `None` when absent or ambiguous.
    pub fn slot(&self, id: &Value) -> Option<&SlotDraw> {
        match self.by_id.get(&id.to_string())?.as_slice() {
            [one] => Some(&self.variations[*one]),
            _ => None,
        }
    }
    /// The transform variation of the entity with this `id`; `None` when absent or ambiguous.
    pub fn transform(&self, id: &Value) -> Option<&TransformDraw> {
        match self.transform_by_id.get(&id.to_string())?.as_slice() {
            [one] => Some(&self.transforms[*one]),
            _ => None,
        }
    }
}

fn component<'v>(entity: &'v Value, ty: &str) -> Option<&'v Value> {
    entity["components"].as_array()?.iter().find(|c| c["type"] == ty)
}

fn vec3(v: &Value) -> [f32; 3] {
    ["x", "y", "z"].map(|a| v[a].as_f64().unwrap_or(0.0) as f32)
}

/// x86 `cvttss2si`: truncation; NaN and out-of-range give `0x8000_0000`.
fn cvtt(x: f32) -> i32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 { i32::MIN } else { x as i32 }
}

/// One axis of a transform variation: `(word, value)`.
fn axis(rng: &mut Mt19937, used: &mut usize, min: f32, max: f32, inc: f32, rotation: bool) -> (Option<u32>, f32) {
    let q = (max - min) / inc;
    // Rotation: the quotient goes through a ceiling helper first (NaN stays NaN).
    let count = cvtt(if rotation { q.ceil() } else { q }).wrapping_add(1);
    let (word, step) = if count == 1 {
        (None, 0u32)
    } else {
        let w = rng.next_u32();
        *used += 1;
        (Some(w), if count == 0 { w } else { w % count as u32 })
    };
    // The original converts the step as a signed integer.
    let value = step as i32 as f32 * inc + min;
    // Rotation only: the value is replaced by `max` unless `max > value`.
    (word, if rotation && !(max > value) { max } else { value })
}

/// Hamilton product `a * b` of quaternions `[x, y, z, w]` (the original helper's operand order).
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        b[0] * a[3] + a[0] * b[3] + b[2] * a[1] - b[1] * a[2],
        b[1] * a[3] - b[2] * a[0] + a[1] * b[3] + a[2] * b[0],
        b[2] * a[3] + b[1] * a[0] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - b[0] * a[0] - b[1] * a[1] - a[2] * b[2],
    ]
}

/// The original Euler-to-quaternion conversion of a transform variation: degrees times
/// `pi / 180`, half angles, `q = qy * qx * qz` (Hamilton), each factor
/// `(axis * sin(half), cos(half))`. The result `[x, y, z, w]` is in the same space as an
/// authored `TransformDefinitionComponent.orientation`.
pub fn euler_orientation(degrees: [f32; 3]) -> [f32; 4] {
    let half = degrees.map(|d| d * std::f32::consts::PI / 180.0 * 0.5);
    let (sx, cx) = half[0].sin_cos();
    let (sy, cy) = half[1].sin_cos();
    let (sz, cz) = half[2].sin_cos();
    quat_mul(quat_mul([0.0, sy, 0.0, cy], [sx, 0.0, 0.0, cx]), [0.0, 0.0, sz, cz])
}

/// Resolve every draw of one definition file exactly as one original instantiate call does.
pub fn definition_draws(definition: &Value) -> DefinitionDraws {
    let entities = definition["entities"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    let mut rng = Mt19937::original();
    let mut out = DefinitionDraws::default();
    for (entity_index, e) in entities.iter().enumerate().rev() {
        let Some(c) = component(e, "ModelVariationDefinitionComponent") else { continue };
        let entries = c["variations"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
        if entries.is_empty() {
            continue;
        }
        let weights: Vec<f32> = entries
            .iter()
            .map(|v| match v.get("weight") {
                None => 0.0,
                Some(n) => n.as_f64().map(|w| w as f32).unwrap_or(f32::NAN),
            })
            .collect();
        let word = rng.next_u32();
        let candidate = if weights.iter().any(|w| w.is_nan()) { None } else { select_weighted(&weights, word) };
        out.variations.push(SlotDraw {
            entity_index,
            name: e["name"].as_str().unwrap_or("").into(),
            id: e["id"].clone(),
            draw_index: out.words,
            word,
            weights,
            candidate,
            filename: candidate.and_then(|k| entries[k]["filename"].as_str()).map(Into::into),
        });
        out.words += 1;
    }
    out.variations.reverse();
    for (entity_index, e) in entities.iter().enumerate().rev() {
        let Some(c) = component(e, "TransformVariationDefinitionComponent") else { continue };
        let first_draw_index = out.words;
        let (rmin, rmax, rinc) = (vec3(&c["minRotation"]), vec3(&c["maxRotation"]), vec3(&c["rotationIncrement"]));
        let (smin, smax, sinc) = (vec3(&c["minScale"]), vec3(&c["maxScale"]), vec3(&c["scaleIncrement"]));
        let mut words = [None; 6];
        let (mut rotation_degrees, mut scale) = ([0f32; 3], [0f32; 3]);
        for a in 0..3 {
            (words[a], rotation_degrees[a]) = axis(&mut rng, &mut out.words, rmin[a], rmax[a], rinc[a], true);
        }
        for a in 0..3 {
            (words[3 + a], scale[a]) = axis(&mut rng, &mut out.words, smin[a], smax[a], sinc[a], false);
        }
        let orientation = euler_orientation(rotation_degrees);
        out.transforms.push(TransformDraw {
            entity_index,
            name: e["name"].as_str().unwrap_or("").into(),
            id: e["id"].clone(),
            position: vec3(&c["position"]),
            words,
            first_draw_index,
            rotation_degrees,
            scale,
            orientation,
        });
    }
    out.transforms.reverse();
    for (k, s) in out.variations.iter().enumerate() {
        out.by_id.entry(s.id.to_string()).or_default().push(k);
    }
    for (k, t) in out.transforms.iter().enumerate() {
        out.transform_by_id.entry(t.id.to_string()).or_default().push(k);
    }
    out
}

/// Resolved definition files shared between draw sources (definitions are immutable).
#[derive(Clone, Default)]
pub struct DrawTables(Arc<Mutex<HashMap<String, Option<Arc<DefinitionDraws>>>>>);

/// The original draw source for the assembly seam.
///
/// The seam reports visits in assembly order; the word of a visit is the one the original
/// call order gives that entity inside its definition file, so the visit order is irrelevant.
/// A visit is declined (`None`, the component stays omitted with its issue) when the file
/// cannot be read, the entity id is absent or ambiguous in it, the candidate count differs,
/// or the entity is reached through a prefab placement and nested prefabs are not enabled.
pub struct OriginalDraws {
    load: Box<dyn FnMut(&str) -> Option<Vec<u8>>>,
    tables: DrawTables,
    nested: bool,
}

impl OriginalDraws {
    /// `load` returns the bytes of a definition JSON by its lower-case original path.
    pub fn new(load: impl FnMut(&str) -> Option<Vec<u8>> + 'static) -> Self {
        Self { load: Box::new(load), tables: DrawTables::default(), nested: false }
    }
    pub fn from_source(mut source: Box<dyn AssetSource>) -> Self {
        Self::new(move |name| source.read(name).ok().map(|a| a.bytes().to_vec()))
    }
    /// Share resolved files with other sources.
    pub fn with_tables(mut self, tables: DrawTables) -> Self {
        self.tables = tables;
        self
    }
    /// Hypothesis: also draw entities of nested prefab files, each file as its own call.
    pub fn with_nested_prefabs(mut self) -> Self {
        self.nested = true;
        self
    }
    /// A factory for `seed_world::PlanOptions::variation`; `source` opens the
    /// definition files for each reader.
    pub fn factory(source: impl Fn() -> Box<dyn AssetSource> + Send + Sync + 'static) -> VariationFactory {
        let tables = DrawTables::default();
        Arc::new(move || Box::new(Self::from_source(source()).with_tables(tables.clone())))
    }
    /// The resolved draws of a definition file (`None`: unreadable or not JSON).
    pub fn table(&mut self, source: &str) -> Option<Arc<DefinitionDraws>> {
        let name = source.to_ascii_lowercase();
        if let Some(t) = self.tables.0.lock().expect("draw tables").get(&name) {
            return t.clone();
        }
        let t = (self.load)(&name)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| Arc::new(definition_draws(&v)));
        self.tables.0.lock().expect("draw tables").insert(name, t.clone());
        t
    }
}

impl VariationDrawSource for OriginalDraws {
    fn label(&self) -> &str {
        if self.nested { LABEL_NESTED } else { LABEL }
    }
    fn draw(&mut self, visit: &VariationVisit<'_>) -> Option<u32> {
        if visit.chain.len() != 1 && !self.nested {
            return None;
        }
        let table = self.table(visit.source)?;
        let slot = table.slot(visit.id)?;
        (slot.weights.len() == visit.weights.len()).then_some(slot.word)
    }
    fn warm(&mut self, source: &str, chain_len: usize) {
        if chain_len == 1 || self.nested {
            let _ = self.table(source);
        }
    }
    fn rotation(&mut self, visit: &TransformVariationVisit<'_>) -> Option<[f32; 3]> {
        self.transform_draw(visit).map(|(rotation, _)| rotation)
    }
    /// The same table entry's scale (`step x increment + min` per axis, the minimum when the
    /// axis has one step), under the same guards as [`rotation`](Self::rotation).
    fn scale(&mut self, visit: &TransformVariationVisit<'_>) -> Option<[f32; 3]> {
        self.transform_draw(visit).map(|(_, scale)| scale)
    }
}

impl OriginalDraws {
    /// `(rotation_degrees, scale)` of the visit's table entry, when the visit is a top-level
    /// one (or nested draws are enabled) and the table was resolved from the same component.
    fn transform_draw(&mut self, visit: &TransformVariationVisit<'_>) -> Option<([f32; 3], [f32; 3])> {
        if visit.chain.len() != 1 && !self.nested {
            return None;
        }
        let table = self.table(visit.source)?;
        let t = table.transform(visit.id)?;
        // The table was resolved from the same component the seam reports.
        let c = visit.component;
        let same = vec3(&c["minRotation"]) == visit.min_rotation
            && vec3(&c["maxRotation"]) == visit.max_rotation
            && vec3(&c["rotationIncrement"]) == visit.rotation_increment
            && vec3(&c["position"]) == t.position;
        same.then_some((t.rotation_degrees, t.scale))
    }
}

#[cfg(test)]
mod tests {
    use super::super::assembly::{AssemblyInputs, DefinitionReader, InstalledCatalog, PresetFiles, assemble_typed};
    use super::*;
    use d2r_assets::source::AssetBytes;
    use serde_json::json;

    #[test]
    fn mt19937_standard_vectors() {
        let mut g = Mt19937::new(5489);
        let first: Vec<u32> = (0..5).map(|_| g.next_u32()).collect();
        assert_eq!(first, [3499211612, 581869302, 3890346734, 3586334585, 545404204]);
        for _ in 5..9999 {
            g.next_u32();
        }
        assert_eq!(g.next_u32(), 4123659995, "10000th output of the default seed");
        let mut g = Mt19937::original();
        let first: Vec<u32> = (0..5).map(|_| g.next_u32()).collect();
        assert_eq!(first, [1791095845, 4282876139, 3093770124, 4005303368, 491263]);
    }

    fn slot(name: &str, id: u64, weights: &[f64]) -> Value {
        let variations: Vec<Value> =
            weights.iter().enumerate().map(|(k, w)| json!({"weight": w, "filename": format!("data/hd/m/{name}_{k}.model")})).collect();
        json!({"name": name, "id": id, "components": [
            {"type": "TransformDefinitionComponent", "position": {"x": 0.0, "y": 0.0, "z": 0.0}},
            {"type": "ModelVariationDefinitionComponent", "variations": variations}]})
    }

    fn walkway(name: &str, id: u64) -> Value {
        json!({"name": name, "id": id, "components": [
            {"type": "TransformVariationDefinitionComponent", "position": {"x": 45.0, "y": -0.23, "z": 168.5},
             "minRotation": {"x": 0.0, "y": 90.0, "z": 0.0}, "maxRotation": {"x": 0.0, "y": 450.0, "z": 0.0},
             "rotationIncrement": {"x": 0.0, "y": 180.0, "z": 0.0},
             "minScale": {"x": 1.0, "y": 1.0, "z": 1.0}, "maxScale": {"x": 1.0, "y": 1.0, "z": 1.0},
             "scaleIncrement": {"x": 1.0, "y": 1.0, "z": 1.0}},
            {"type": "ModelVariationDefinitionComponent", "variations": [
                {"weight": 1.0, "filename": "data/hd/m/w_0.model"}, {"weight": 1.0, "filename": "data/hd/m/w_1.model"}]}]})
    }

    fn sample() -> Value {
        json!({"type": "Preset", "entities": [
            slot("a", 1, &[1.0, 0.5, 0.5]),
            {"name": "plain", "id": 2, "components": [{"type": "ModelDefinitionComponent", "filename": "data/hd/m/p.model"}]},
            slot("empty", 3, &[]),
            walkway("w1", 4),
            slot("b", 5, &[1.0, 1.0]),
            walkway("w2", 6),
        ]})
    }

    #[test]
    fn reverse_file_order_one_word_per_non_empty_slot() {
        let d = definition_draws(&sample());
        let mut g = Mt19937::original();
        let w: Vec<u32> = (0..10).map(|_| g.next_u32()).collect();
        // Last entity first: w2, b, w1, a ("empty" draws nothing).
        let got: Vec<(&str, usize, u32)> = d.variations.iter().map(|s| (s.name.as_str(), s.draw_index, s.word)).collect();
        assert_eq!(got, [("a", 3, w[3]), ("w1", 2, w[2]), ("b", 1, w[1]), ("w2", 0, w[0])]);
        for s in &d.variations {
            assert_eq!(s.candidate, select_weighted(&s.weights, s.word));
            assert_eq!(s.filename.as_deref().map(|f| f.ends_with(&format!("_{}.model", s.candidate.unwrap()))), Some(true));
        }
        assert!(d.slot(&json!(3)).is_none(), "an empty list is not a slot");
        assert_eq!(d.slot(&json!(5)).map(|s| s.word), Some(w[1]));
    }

    #[test]
    fn transform_variation_draws_after_every_model_variation() {
        let d = definition_draws(&sample());
        let mut g = Mt19937::original();
        let w: Vec<u32> = (0..10).map(|_| g.next_u32()).collect();
        assert_eq!(d.words, 10, "4 slots, then 3 words for each of the 2 transform variations");
        // Reverse file order again: w2 takes words 4..7, w1 words 7..10.
        let (w1, w2) = (&d.transforms[0], &d.transforms[1]);
        assert_eq!((w1.name.as_str(), w1.first_draw_index), ("w1", 7));
        assert_eq!((w2.name.as_str(), w2.first_draw_index), ("w2", 4));
        // 0/0 on x and z: the step count is 0x8000_0001, a word is consumed, the angle stays 0.
        assert_eq!(w2.words, [Some(w[4]), Some(w[5]), Some(w[6]), None, None, None]);
        assert_eq!(w1.words, [Some(w[7]), Some(w[8]), Some(w[9]), None, None, None]);
        for (t, y) in [(w2, w[5]), (w1, w[8])] {
            assert_eq!(t.rotation_degrees, [0.0, 90.0 + 180.0 * (y % 3) as f32, 0.0]);
            assert_eq!(t.scale, [1.0, 1.0, 1.0]);
            assert_eq!(t.position, [45.0, -0.23, 168.5]);
            let q = t.orientation;
            let half = t.rotation_degrees[1].to_radians() * 0.5;
            assert!((q[1] - half.sin()).abs() < 1e-6 && (q[3] - half.cos()).abs() < 1e-6 && q[0] == 0.0 && q[2] == 0.0);
        }
    }

    #[test]
    fn transform_axis_arithmetic() {
        let mut g = Mt19937::original();
        let w0 = Mt19937::original().next_u32();
        let mut used = 0;
        // 3 steps of 180 from 90; the value never exceeds max.
        assert_eq!(axis(&mut g, &mut used, 90.0, 450.0, 180.0, true), (Some(w0), 90.0 + 180.0 * (w0 % 3) as f32));
        // One step: nothing drawn.
        assert_eq!(axis(&mut g, &mut used, 1.0, 1.0, 1.0, false), (None, 1.0));
        assert_eq!(axis(&mut g, &mut used, 5.0, 5.0, 2.0, true), (None, 5.0));
        assert_eq!(used, 1);
        // Scale 0.8..1.2 step 0.1: trunc(4.0000005) + 1 = 5 steps.
        let w1 = {
            let mut h = Mt19937::original();
            h.next_u32();
            h.next_u32()
        };
        let (word, value) = axis(&mut g, &mut used, 0.8, 1.2, 0.1, false);
        assert_eq!(word, Some(w1));
        assert_eq!(value, (w1 % 5) as f32 * 0.1 + 0.8);
        // Rotation uses the ceiling of the quotient: 0..100 step 30 has 5 steps, limited to max.
        for _ in 0..40 {
            let mut probe = g.clone();
            let w = probe.next_u32();
            let (word, value) = axis(&mut g, &mut used, 0.0, 100.0, 30.0, true);
            assert_eq!(word, Some(w));
            assert_eq!(value, [0.0, 30.0, 60.0, 90.0, 100.0][(w % 5) as usize]);
        }
        // max is included: 0..360 step 180 has the three steps 0, 180, 360.
        let mut seen = [false; 3];
        for _ in 0..40 {
            let (_, value) = axis(&mut g, &mut used, 0.0, 360.0, 180.0, true);
            seen[(value / 180.0) as usize] = true;
        }
        assert_eq!(seen, [true; 3]);
        assert_eq!(cvtt(f32::NAN), i32::MIN);
        assert_eq!(cvtt(-0.5), 0);
        assert_eq!(cvtt(2.9), 2);
    }

    #[test]
    fn euler_orientation_is_qy_qx_qz() {
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(close(euler_orientation([0.0; 3]), [0.0, 0.0, 0.0, 1.0]));
        // y only: (0, sin(y/2), 0, cos(y/2)), positive sign.
        let h = 45f32.to_radians();
        assert!(close(euler_orientation([0.0, 90.0, 0.0]), [0.0, h.sin(), 0.0, h.cos()]));
        // x and y: (sx cy, cx sy, -sx sy, cx cy), the inlined product of the original.
        let (sx, cx) = (20f32.to_radians() * 0.5).sin_cos();
        let (sy, cy) = (70f32.to_radians() * 0.5).sin_cos();
        assert!(close(euler_orientation([20.0, 70.0, 0.0]), [sx * cy, cx * sy, -sx * sy, cx * cy]));
        // z turns first: the z factor is the right operand.
        let (sz, cz) = (50f32.to_radians() * 0.5).sin_cos();
        assert!(close(euler_orientation([0.0, 70.0, 50.0]), [sy * sz, sy * cz, cy * sz, cy * cz]));
    }

    struct Mem(HashMap<String, Vec<u8>>);
    impl AssetSource for Mem {
        fn read(&mut self, name: &str) -> d2r_assets::Result<AssetBytes> {
            self.0.get(name).map(|b| AssetBytes::new(name, b.clone())).ok_or_else(|| d2r_assets::Error(format!("{name}: not found")))
        }
    }

    #[test]
    fn source_gives_each_visit_its_file_word_and_declines_nested_by_default() {
        let preset = sample();
        let files: HashMap<String, Vec<u8>> = [("data/hd/env/preset/t/p.json".to_string(), serde_json::to_vec(&preset).unwrap())].into();
        let expect = definition_draws(&preset);
        let mut src = OriginalDraws::from_source(Box::new(Mem(files.clone())));
        let chain1: super::super::assembly::Chain = Arc::from([Arc::new(json!({}))]);
        let chain2: super::super::assembly::Chain = Arc::from([Arc::new(json!({})), Arc::new(json!({}))]);
        let null = Value::Null;
        let ask = |src: &mut OriginalDraws, source: &str, id: u64, n: usize, chain: &super::super::assembly::Chain| {
            let id = json!(id);
            let weights = vec![1.0f32; n];
            src.draw(&VariationVisit {
                placement: &null,
                offset: [0; 3],
                definition: source,
                source,
                entity: &null,
                id: &id,
                chain,
                component: &null,
                weights: &weights,
            })
        };
        // Any visit order gives the same words.
        for id in [5u64, 1, 6, 4] {
            let n = expect.slot(&json!(id)).unwrap().weights.len();
            assert_eq!(ask(&mut src, "data/hd/env/preset/t/p.json", id, n, &chain1), Some(expect.slot(&json!(id)).unwrap().word));
        }
        assert_eq!(ask(&mut src, "data/hd/env/preset/t/p.json", 1, 2, &chain1), None, "candidate count differs");
        assert_eq!(ask(&mut src, "data/hd/env/preset/t/p.json", 3, 0, &chain1), None, "empty list");
        assert_eq!(ask(&mut src, "data/hd/env/preset/t/p.json", 99, 2, &chain1), None, "unknown entity");
        assert_eq!(ask(&mut src, "data/hd/env/preset/t/missing.json", 1, 3, &chain1), None);
        assert_eq!(ask(&mut src, "data/hd/env/preset/t/p.json", 5, 2, &chain2), None, "nested prefab entity: hypothesis only");
        assert_eq!(src.label(), LABEL);
        let mut nested = OriginalDraws::from_source(Box::new(Mem(files))).with_nested_prefabs();
        assert_eq!(ask(&mut nested, "data/hd/env/preset/t/p.json", 5, 2, &chain2), Some(expect.slot(&json!(5)).unwrap().word));
        assert_eq!(nested.label(), LABEL_NESTED);
    }

    /// The seam end to end: a preset placed on two cells gets, in both, the models its file
    /// table names (the same file gives the same wall wherever it is placed).
    #[test]
    fn assembly_selects_the_table_candidates_on_every_placement() {
        let preset = sample();
        let name = "data/hd/env/preset/test/var.json";
        let files: HashMap<String, Vec<u8>> = [(name.to_string(), serde_json::to_vec(&preset).unwrap())].into();
        let expect = definition_draws(&preset);
        let catalog = InstalledCatalog::from_paths(
            ["a_0", "a_1", "a_2", "b_0", "b_1", "w_0", "w_1", "p"].iter().map(|m| format!("data/hd/m/{m}.model")).chain([name.to_string()]),
        );
        let row = ["T", "1", "test/var.ds1", "", "", "", "", ""].join("\t").replace('/', "\\");
        let presets = PresetFiles::from_lvlprest_txt(&format!("{}\n{row}\n", ["Name", "Def", "File1", "File2", "File3", "File4", "File5", "File6"].join("\t"))).unwrap();
        let layout = json!({"seed": 7, "gridWidth": 2, "gridHeight": 1, "tiles": [
            {"def": 1, "fileIndex": 0, "x": 0, "y": 0}, {"def": 1, "fileIndex": 0, "x": 1, "y": 0}]});
        let mut mem = Mem(files.clone());
        let mut reader = DefinitionReader::new(&mut mem);
        reader.set_variation_draw_source(Box::new(OriginalDraws::from_source(Box::new(Mem(files)))));
        let piece = assemble_typed(&layout, [1024, 1024], &AssemblyInputs { catalog: &catalog, presets: &presets }, &mut reader).expect("assemble");
        let mut chosen: HashMap<(String, String), String> = HashMap::new();
        for p in piece.placements.iter().filter(|p| p.row.model.get("variationSelection").is_some()) {
            assert_eq!(p.row.model["variationSelection"]["drawSource"], LABEL);
            let id = p.row.model["variationSelection"]["word"].as_u64().unwrap() as u32;
            let slot = expect.variations.iter().find(|s| s.word == id).expect("a table word");
            assert_eq!(p.row.model["variationSelection"]["candidate"], slot.candidate.unwrap());
            chosen.insert((p.placement.value["cell"].to_string(), slot.name.clone()), p.row.resolved_model.to_string());
        }
        assert_eq!(chosen.len(), 2 * expect.variations.len(), "every slot on both cells");
        for cell in ["[0,0]", "[1,0]"] {
            for s in &expect.variations {
                assert_eq!(chosen.get(&(cell.to_string(), s.name.clone())).map(String::as_str), s.filename.as_deref(), "{cell} {}", s.name);
            }
        }
        // The empty list draws nothing in the original either; it stays reported, once per cell.
        let omitted: Vec<&Value> = piece.issues().filter(|i| i["reason"] == super::super::assembly::VARIATION_UNRESOLVED).collect();
        assert_eq!(omitted.len(), 2);
        assert!(omitted.iter().all(|i| i["entity"] == "empty"));
        assert!(piece.issues().all(|i| i["reason"] != super::super::assembly::TRANSFORM_VARIATION_UNRESOLVED), "every walkway turned");
        // Entities placed by their transform variation carry the table's rotation.
        let mut turned = 0;
        for p in piece.placements.iter() {
            let link = p.row.chain.last().unwrap();
            if link.get("transformVariation").is_none() {
                continue;
            }
            let t = expect.transforms.iter().find(|t| link["entity"] == t.name.as_str()).unwrap();
            let got: Vec<f32> = link["transformVariation"]["rotationDeg"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            assert_eq!(got, t.rotation_degrees);
            turned += 1;
        }
        assert_eq!(turned, 2 * expect.transforms.len());
    }

    /// A scale range reaches the assembly through the seam: a one-step range (the Frigid
    /// Highlands case, y 0.9..1.0 step 0.2: trunc(0.5) + 1 = 1) is placed at its minimum without a
    /// word; a three-step range (y 0.9..1.0 step 0.05) at the table's drawn scale. Before the
    /// seam carried the scale, both were refused ("transform variation scale range unresolved").
    #[test]
    fn assembly_places_scale_ranges_with_the_table_scale() {
        for (inc, words) in [(0.2, 0), (0.05, 1)] {
            let mut w = walkway("w1", 4);
            w["components"][0]["minScale"]["y"] = json!(0.9);
            w["components"][0]["scaleIncrement"]["y"] = json!(inc);
            let preset = json!({"type": "Preset", "entities": [w]});
            let name = "data/hd/env/preset/test/var.json";
            let files: HashMap<String, Vec<u8>> = [(name.to_string(), serde_json::to_vec(&preset).unwrap())].into();
            let expect = definition_draws(&preset);
            let t = &expect.transforms[0];
            assert_eq!(t.words[3..].iter().filter(|w| w.is_some()).count(), words, "increment {inc}");
            if words == 0 {
                assert_eq!(t.scale, [1.0, 0.9, 1.0]);
            }
            let catalog = InstalledCatalog::from_paths(["w_0", "w_1"].iter().map(|m| format!("data/hd/m/{m}.model")).chain([name.to_string()]));
            let row = ["T", "1", "test/var.ds1", "", "", "", "", ""].join("\t").replace('/', "\\");
            let presets =
                PresetFiles::from_lvlprest_txt(&format!("{}\n{row}\n", ["Name", "Def", "File1", "File2", "File3", "File4", "File5", "File6"].join("\t"))).unwrap();
            let layout = json!({"seed": 7, "gridWidth": 1, "gridHeight": 1, "tiles": [{"def": 1, "fileIndex": 0, "x": 0, "y": 0}]});
            let mut mem = Mem(files.clone());
            let mut reader = DefinitionReader::new(&mut mem);
            reader.set_variation_draw_source(Box::new(OriginalDraws::from_source(Box::new(Mem(files)))));
            let piece = assemble_typed(&layout, [1024, 1024], &AssemblyInputs { catalog: &catalog, presets: &presets }, &mut reader).expect("assemble");
            assert!(piece.issues().all(|i| i["reason"] != "transform variation scale range unresolved"), "increment {inc}");
            let link = piece.placements.iter().map(|p| p.row.chain.last().unwrap()).find(|l| l.get("transformVariation").is_some()).expect("placed");
            let s = &link["transform"]["scale"];
            let got = [s["x"].as_f64().unwrap() as f32, s["y"].as_f64().unwrap() as f32, s["z"].as_f64().unwrap() as f32];
            assert_eq!(got, t.scale, "increment {inc}");
        }
    }

    /// The installed Burial Grounds top-corner piece. The expected names come from the independent
    /// Python oracle `S/variant1126/oracle.py`.
    #[test]
    fn bord6_table_matches_the_python_oracle() {
        let bytes = d2r_assets::gamefiles::require().read_io("data/hd/env/preset/act1/outdoors/bord6.json").unwrap();
        let d = definition_draws(&serde_json::from_slice(&bytes).unwrap());
        let got: Vec<(usize, usize, String)> = d
            .variations
            .iter()
            .map(|s| {
                let f = s.filename.as_deref().unwrap();
                (s.entity_index, s.draw_index, f.rsplit('/').next().unwrap().trim_end_matches(".model").to_string())
            })
            .collect();
        let expect = [
            (2, 9, "r_wall03_ivy01"),
            (9, 8, "r_wall01"),
            (10, 7, "r_wall02_ivy01"),
            (11, 6, "r_wall03"),
            (12, 5, "r_wall02_ivy02"),
            (13, 4, "r_wall01"),
            (14, 3, "l_wall02"),
            (15, 2, "l_wall03"),
            (16, 1, "l_wall02_ivy01"),
            (17, 0, "l_wall02_ivy01"),
        ];
        assert_eq!(got.len(), expect.len());
        for (g, e) in got.iter().zip(expect) {
            assert_eq!((g.0, g.1, g.2.as_str()), e);
        }
        assert!(d.transforms.is_empty());
    }
}
