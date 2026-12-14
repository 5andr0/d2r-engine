//! Three characterized native reader defaults; no generic missing-field policy.
use super::*;
use crate::pvm::asset::Object;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule { Waiting, EvolveOnDeath, BackendIdentifier }
impl Rule {
    fn descriptor(self) -> (&'static str, &'static str, &'static str, u8, usize, u32) {
        match self {
            Self::Waiting => ("CLayerCompileCache", "WaitingState_TimeVarying", "uint", 11, 4, 0x118),
            Self::EvolveOnDeath => ("CLayerCompileCache", "NeedsEvolveOnDeath", "bool", 3, 1, 0x10d),
            Self::BackendIdentifier => ("CCompilerBlobCache", "Identifier", "uint", 11, 4, 0x58),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Presence {
    ExplicitSourceValue { index: usize, bytes: Vec<u8> },
    CharacterizedOmission(Rule),
}
/// Program custody fixes the immutable asset object table. The enclosing
/// LifecycleRuntime retains the actual owner/parent/source generations.
#[derive(Clone)]
pub(super) struct SourceMetadata {
    program: Arc<EffectProgram>,
    uid: u32,
    rule: Rule,
    presence: Presence,
    value: u32,
}
impl SourceMetadata {
    pub(super) fn read(program: &Arc<EffectProgram>, object: &Object, rule: Rule) -> Result<Self, RuntimeError> {
        let (class, member, kind, _tag, width, _offset) = rule.descriptor();
        check(object.kind == class, format!("source {} {member}: expected class {class}", object.uid_string()))?;
        let mut objects = program.model.objects.iter().filter(|o| o.uid == object.uid);
        check(objects.next().is_some_and(|o| std::ptr::eq(o, object)) && objects.next().is_none(),
            format!("source {} {member}: foreign/ambiguous object owner", object.uid_string()))?;
        let mut fields = object.fields.iter().enumerate().filter(|(_, f)| f.name == member);
        let (presence, value) = if let Some((index, field)) = fields.next() {
            check(fields.next().is_none(), format!("source {} {member}: duplicate member", object.uid_string()))?;
            check(field.kind == kind && field.bytes.len() == width,
                format!("source {} {member}: expected {kind}/{width}B", object.uid_string()))?;
            let value = if kind == "bool" {
                check(field.bytes[0] <= 1, format!("source {} {member}: bool representation", object.uid_string()))?;
                u32::from(field.bytes[0])
            } else { u32::from_le_bytes(field.bytes[..4].try_into().unwrap()) };
            (Presence::ExplicitSourceValue { index, bytes: field.bytes.to_vec() }, value)
        } else {
            (Presence::CharacterizedOmission(rule), 0)
        };
        Ok(Self { program: program.clone(), uid: object.uid, rule, presence, value })
    }
    pub(super) fn value(&self) -> u32 { self.value }
    pub(super) fn require(&self, program: &Arc<EffectProgram>) -> Result<(), RuntimeError> {
        check(Arc::ptr_eq(program, &self.program), "foreign source metadata asset generation")?;
        let object = program.model.object(self.uid).ok_or_else(|| RuntimeError("source metadata object disappeared".into()))?;
        let actual = Self::read(program, object, self.rule)?;
        check(actual.presence == self.presence && actual.value == self.value,
            format!("source {} {} metadata changed", object.uid_string(), self.rule.descriptor().1))
    }
}
