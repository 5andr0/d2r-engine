//! Exact selected source profile. The return value is a partial execution receipt, never a full effect.
use crate::{
    Error, Result,
    bytecode::{Instruction, decode},
    context::{Axis, Curve, CurveContext, Registry},
    fail, pkb,
    vm::{Value, Vm},
};
use d2r_assets::source::AssetBytes;
pub const ICE_BOLT_PATH: &str =
    "data/hd/vfx/particles/missiles/ice_bolt/fx_ice_projectile_bolt_fr_a.particles";
pub const ICE_BOLT_SHA256: &str =
    "b804cafd440f21e1b98bf4e6d1f0e40dc3f9e0ed39be47e917a04a37658e6322";
pub struct IceBoltPrefix {
    init: Vec<Instruction>,
    code: Vec<Instruction>,
    init_constants: Vec<u8>,
    constants: Vec<u8>,
    curve: Curve,
    register_counts: [usize; 4],
}
#[derive(Debug, serde::Serialize)]
pub struct PrefixReceipt {
    pub age_bits: u32,
    pub curve_bits: u32,
    pub rotation_bits: [u32; 4],
    pub forward_up_bits: Option<[[u32; 3]; 2]>,
    pub orientation_bits: Option<[u32; 4]>,
    pub instructions_traversed: usize,
    pub next_unsupported_offset: usize,
    pub complete_evolution: bool,
}
/// Explicit permission for the two preserved, isolated host-input slices only.
#[derive(Clone, Copy)]
pub struct SliceCapability {
    pub exact_original_profile: bool,
}
#[derive(Clone, Copy)]
pub struct EmptyTransformContext {
    pub payload_absent: bool,
    pub owner_handle_stream_absent: bool,
}
impl IceBoltPrefix {
    fn slice_vm(&self) -> Vm {
        let mut vm = Vm::new(self.constants.clone(), self.register_counts);
        for slot in 0..23 {
            vm.externals.insert(slot, Value::default());
        }
        for (raw, canonical) in [
            (0, 12),
            (1, 13),
            (2, 14),
            (3, 15),
            (4, 16),
            (5, 17),
            (6, 18),
            (7, 19),
            (8, 20),
            (9, 21),
            (10, 22),
            (11, 10),
            (13, 11),
        ] {
            vm.external_slots.insert(raw, canonical);
        }
        vm
    }
    /// Host controls this Boolean. No original visibility policy is recovered.
    pub fn visibility_slice(
        &self,
        capability: SliceCapability,
        input: Option<bool>,
    ) -> Result<u32> {
        if !capability.exact_original_profile || input.is_none() {
            return fail("explicit visibility capability/input required");
        }
        let mut vm = self.slice_vm();
        let call = self
            .code
            .iter()
            .find(|i| i.offset == 509)
            .ok_or_else(|| Error("visibility call absent".into()))?;
        let store = self
            .code
            .iter()
            .find(|i| i.offset == 525)
            .ok_or_else(|| Error("visibility store absent".into()))?;
        let bits = if input.unwrap() { u32::MAX } else { 0 };
        vm.write(
            call.operands[4],
            Value {
                words: [bits, 0, 0, 0],
                bank: 2,
                count: 1,
            },
        )?;
        vm.step(store)?;
        let actual = vm
            .externals
            .get(&19)
            .ok_or_else(|| Error("visibility destination absent".into()))?;
        if actual.bank != 2 || actual.words[0] != bits {
            return fail("visibility typed result differs");
        }
        Ok(actual.words[0])
    }
    /// The original source constant is copied only in the proved absent-context family.
    pub fn empty_transform_slice(
        &self,
        capability: SliceCapability,
        context: Option<EmptyTransformContext>,
    ) -> Result<[u32; 3]> {
        if !capability.exact_original_profile {
            return fail("explicit transform capability required");
        }
        let context = context.ok_or_else(|| Error("explicit transform context required".into()))?;
        if !context.payload_absent || !context.owner_handle_stream_absent {
            return fail("nonempty transform context unsupported");
        }
        let mut vm = self.slice_vm();
        let call = self
            .code
            .iter()
            .find(|i| i.offset == 355)
            .ok_or_else(|| Error("transform call absent".into()))?;
        let store = self
            .code
            .iter()
            .find(|i| i.offset == 381)
            .ok_or_else(|| Error("transform store absent".into()))?;
        let input = vm.read(call.extra[1])?;
        let mask = vm.read(call.extra[3])?;
        if mask.words != [17; 4] || input.bank != 0x22 {
            return fail("unknown transform mask/type");
        }
        vm.externals.insert(
            16,
            Value {
                words: [0xa5a5a5a5; 4],
                bank: 0x22,
                count: 3,
            },
        );
        vm.write(call.operands[4], input)?;
        vm.step(store)?;
        let actual = vm
            .externals
            .get(&16)
            .ok_or_else(|| Error("transform destination absent".into()))?;
        if actual.words[..3] != input.words[..3] {
            return fail("transform store differs");
        }
        Ok(actual.words[..3].try_into().unwrap())
    }
    pub fn read(source: &AssetBytes) -> Result<Self> {
        if source.original_path() != ICE_BOLT_PATH || source.sha256_hex() != ICE_BOLT_SHA256 {
            return fail("unsupported original particle identity");
        }
        let model = pkb::read(source.bytes())?;
        let layer = model.object(0x23)?;
        let mut init = None;
        let mut prefix = None;
        let mut register_counts = [0usize; 4];
        for uid in layer.field("BlobCache_Backends")?.words()? {
            let p = model.program(uid)?;
            for (index, count) in register_counts.iter_mut().enumerate() {
                *count = (*count).max(p.register_counts[index + 1] as usize);
            }
            if p.code.len() == 6 {
                if init.is_some() {
                    return fail("duplicate init");
                }
                init = Some(p);
            } else if p.code.len() == 547 && p.identifier == Some(4) {
                prefix = Some(p);
            }
        }
        // Identifier must be read from the original field, never selected by a default.
        let p = prefix.ok_or_else(|| Error("exact time-fixed scope absent".into()))?;
        let init = init.ok_or_else(|| Error("exact init absent".into()))?;
        let expected = [
            (0, "__a_Fade"),
            (1, "ParticleContextI"),
            (2, "__sampler_0"),
            (3, "ParticleContextS"),
            (4, "9"),
            (5, "A"),
            (6, "B"),
            (7, "C"),
            (8, "__e_Value"),
            (9, "RandContext"),
            (10, "effect.dt"),
            (11, "8"),
            (13, "EffectID"),
        ];
        for (slot, name) in expected {
            if !p.externals.iter().any(|e| e.slot == slot && e.name == name) {
                return fail("source external association differs");
            }
        }
        if p.functions.get(13) != Some(&"samplerCurve1:sample_float")
            || p.functions.get(5) != Some(&"scene.orientation_fu_norm_float3_float3")
        {
            return fail("source callback association differs");
        }
        let c = model.object(0x39)?;
        let times = c.field("Times")?.words()?;
        let values = c.field("FloatValues")?.words()?;
        if times.len() != 2
            || values.len() != 2
            || c.word("Interpolator")? != 1
            || c.fields
                .as_ref()
                .unwrap()
                .iter()
                .any(|f| f.name == "FloatTangents")
        {
            return fail("unsupported original curve");
        }
        let curve = Curve {
            times: [f32::from_bits(times[0]), f32::from_bits(times[1])],
            values: [f32::from_bits(values[0]), f32::from_bits(values[1])],
            interpolator: 1,
            tangents_present: false,
        };
        Ok(Self {
            init: decode(init.code)?,
            code: decode(p.code)?,
            init_constants: init.constants.to_vec(),
            constants: p.constants.to_vec(),
            curve,
            register_counts,
        })
    }
    pub fn execute(
        &self,
        dt: f32,
        curve_context: CurveContext,
        emitter: Option<(&Registry, u32, u32)>,
    ) -> Result<PrefixReceipt> {
        if !dt.is_finite() {
            return fail("nonfinite explicit dt");
        }
        let mut vm = Vm::new(self.init_constants.clone(), self.register_counts);
        for slot in 0..23 {
            vm.externals.insert(slot, Value::default());
        }
        // Frozen exact-profile raw9 -> binding name8 -> canonical10, not raw9 clearing9.
        vm.external_slots.insert(9, 10);
        if self.init.len() != 3
            || self.init[0].opcode != 0x7c
            || self.init[1].opcode != 0x6b
            || self.init[1].operands != [9]
            || self.init[2].opcode != 0x7d
        {
            return fail("unsupported init");
        }
        for i in &self.init {
            vm.step(i)?;
        }
        vm.constants = self.constants.clone();
        vm.external_slots.clear();
        for (raw, canonical) in [
            (0, 12),
            (1, 13),
            (2, 14),
            (3, 15),
            (4, 16),
            (5, 17),
            (6, 18),
            (7, 19),
            (8, 20),
            (9, 21),
            (10, 22),
            (11, 10),
            (13, 11),
        ] {
            vm.external_slots.insert(raw, canonical);
        }
        vm.externals.insert(22, Value::scalar(dt));
        if let Some((registry, ticket, _)) = emitter {
            registry.acquire(ticket)?;
            vm.externals.insert(
                13,
                Value {
                    words: [ticket, 0, 0, 0],
                    bank: 0,
                    count: 1,
                },
            );
        }
        let mut receipt = PrefixReceipt {
            age_bits: 0,
            curve_bits: 0,
            rotation_bits: [0; 4],
            forward_up_bits: None,
            orientation_bits: None,
            instructions_traversed: 0,
            next_unsupported_offset: 157,
            complete_evolution: false,
        };
        let mut axes = [[0; 3]; 2];
        for i in self.code.iter().take_while(|i| i.offset < 217) {
            if i.offset >= 157 && emitter.is_none() {
                break;
            }
            match i.offset {
                36 => {
                    let argument = vm.read(i.extra[1])?;
                    if argument.count != 1 || argument.bank != 0x20 {
                        return fail("curve argument type");
                    }
                    receipt.age_bits = argument.words[0];
                    let value = self.curve.sample(argument.f(0), curve_context)?;
                    receipt.curve_bits = value.to_bits();
                    vm.write(i.operands[4], Value::scalar(value))?;
                }
                164 | 180 => {
                    let (registry, ticket, owner) = emitter.unwrap();
                    let argument = vm.read(i.extra[1])?;
                    if argument.bank != 0 || argument.count != 1 || argument.words[0] != ticket {
                        return fail("context ticket ABI");
                    }
                    let frame = registry.acquire(ticket)?;
                    let index = usize::from(i.offset == 180);
                    let axis =
                        frame.evaluate(owner, if index == 0 { Axis::Forward } else { Axis::Up })?;
                    axes[index] = axis.map(f32::to_bits);
                    vm.write(i.operands[4], Value::floats(0x22, &axis))?;
                    if index == 1 {
                        receipt.forward_up_bits = Some(axes);
                        receipt.next_unsupported_offset = 196;
                    }
                }
                196 => {
                    let (registry, ticket, _) = emitter.unwrap();
                    let f = vm.read(i.extra[1])?;
                    let u = vm.read(i.extra[3])?;
                    let selector = registry
                        .acquire(ticket)?
                        .selector
                        .ok_or_else(|| Error("selector absent".into()))?;
                    match crate::context::orientation_forward_up(
                        selector,
                        [f.f(0), f.f(1), f.f(2)],
                        [u.f(0), u.f(1), u.f(2)],
                    ) {
                        Ok(q) => {
                            receipt.orientation_bits = Some(q.map(f32::to_bits));
                            receipt.next_unsupported_offset = 217;
                            vm.write(i.operands[4], Value::floats(0x25, &q))?;
                        }
                        Err(_) => break,
                    }
                }
                _ => vm.step(i)?,
            }
            receipt.instructions_traversed += 1;
        }
        receipt.rotation_bits = vm.read(0x23600000)?.words;
        Ok(receipt)
    }
}
