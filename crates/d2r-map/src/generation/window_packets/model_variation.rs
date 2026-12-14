//! ModelVariation source selection and model requests for a fresh, owned context.
//!
//! Selection depends on the property layout, source order, registry traversal
//! and mapping cursor. Weights use `f32` arithmetic. Application context
//! configuration is explicit; no native seed/world parity is inferred.
//!
//! This product retains source bytes and selected properties before the ordinary
//! model-resource/LOD resolver. It is NOT a completed model owner or kind4/Ready.
//! Keep this actual context, mapping and output in the persistent entity keeper;
//! window/LRU rebuilds call output(), never process() implicitly.
use d2r_assets::source::AssetBytes;
use serde_json::Value;
use std::{
    convert::Infallible,
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

mod rng;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariationError {
    Invalid(&'static str),
    Limit(&'static str),
    Allocation,
    Foreign,
    Stale,
    Replay,
}
impl std::fmt::Display for VariationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for VariationError {}
pub type Result<T> = std::result::Result<T, VariationError>;

/// Explicit authored finite policy, not original game constants or a heap/VRAM bound.
pub struct VariationLimits {
    pub sources: usize,
    pub destinations: usize,
    pub events: usize,
    pub candidates_per_component: usize,
    pub path_bytes: usize,
    pub definition_bytes: usize,
    pub metadata_bytes: usize,
}
impl VariationLimits {
    fn validate(&self) -> Result<()> {
        for (n, max) in [
            (self.sources, 65536),
            (self.destinations, 65536),
            (self.events, 65536),
            (self.candidates_per_component, 4096),
            (self.path_bytes, 4096),
            (self.definition_bytes, 4 * 1024 * 1024),
            (self.metadata_bytes, 256 * 1024 * 1024),
        ] {
            if n == 0 || n > max {
                return Err(VariationError::Limit("explicit finite policy"));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateSnapshot {
    pub words: [u32; 624],
    pub index: u32,
    pub draws: u64,
}
pub enum RngInput {
    /// Characterized original seed builder; this seed is explicit standalone config.
    ConfiguredStandaloneSeed { seed: u32, provenance: String },
    /// Explicit configured carry-in state. Provenance is retained, not verified native parity.
    ConfiguredState {
        state: StateSnapshot,
        provenance: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RngConfigurationOrigin {
    ConfiguredStandaloneSeed(u32),
    ConfiguredState,
}
/// Actual constructor input and initial state, retained with every event/request.
/// Labels describe the explicit application input; they confer no native parity.
pub struct ContextConfigurationReceipt<'a> {
    pub lifecycle: &'a str,
    pub provenance: &'a str,
    pub history_origin: &'a str,
    pub rng_provenance: &'a str,
    pub rng_origin: RngConfigurationOrigin,
    pub initial_state: &'a StateSnapshot,
}
pub struct VariationProcessingContextConfig {
    pub lifecycle: String,
    pub provenance: String,
    pub invocation_history_origin: String,
    pub rng: RngInput,
    pub limits: VariationLimits,
}

struct Budget {
    live: AtomicUsize,
    limit: usize,
}
struct Charge {
    budget: Arc<Budget>,
    bytes: usize,
}
impl Budget {
    fn reserve(self: &Arc<Self>, bytes: usize) -> Result<Charge> {
        self.live
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                n.checked_add(bytes).filter(|n| *n <= self.limit)
            })
            .map_err(|_| VariationError::Limit("metadata custody"))?;
        Ok(Charge {
            budget: self.clone(),
            bytes,
        })
    }
}
impl Charge {
    fn cover(&mut self, actual: usize) -> Result<()> {
        if actual > self.bytes {
            let mut extra = self.budget.reserve(actual - self.bytes)?;
            self.bytes += extra.bytes;
            extra.bytes = 0;
        }
        Ok(())
    }
}
impl Drop for Charge {
    fn drop(&mut self) {
        self.budget.live.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
/// Keeps the accounting controller only, not records/resources. Fixed controller
/// overhead and caller Arc clones are outside this logical metadata counter.
#[derive(Clone)]
pub struct MetadataProbe(Arc<Budget>);
impl MetadataProbe {
    pub fn charged_bytes(&self) -> usize {
        self.0.live.load(Ordering::Acquire)
    }
}

// Data/children drop before their actual custody reservation. No mutex gate exists.
struct BoundedVec<T> {
    data: Vec<T>,
    _charge: Charge,
}
fn sized<T>(n: usize, budget: &Arc<Budget>) -> Result<BoundedVec<T>> {
    let bytes = n
        .checked_mul(size_of::<T>())
        .ok_or(VariationError::Limit("vector extent"))?;
    let mut charge = budget.reserve(bytes)?;
    let mut data = Vec::new();
    data.try_reserve_exact(n)
        .map_err(|_| VariationError::Allocation)?;
    charge.cover(
        data.capacity()
            .checked_mul(size_of::<T>())
            .ok_or(VariationError::Limit("vector capacity"))?,
    )?;
    Ok(BoundedVec {
        data,
        _charge: charge,
    })
}
fn record_charge<T>(budget: &Arc<Budget>, extra: usize) -> Result<Charge> {
    budget.reserve(
        size_of::<T>()
            .checked_add(2 * size_of::<usize>())
            .and_then(|n| n.checked_add(extra))
            .ok_or(VariationError::Limit("record extent"))?,
    )
}
fn text(s: &String) -> Result<()> {
    if s.trim().is_empty() || s.len() > 4096 || s.capacity() > 4096 || s.contains('\0') {
        return Err(VariationError::Invalid(
            "explicit event/configuration provenance",
        ));
    }
    Ok(())
}
struct Identity {
    lifecycle: String,
    provenance: String,
    history_origin: String,
    rng_provenance: String,
    rng_origin: RngConfigurationOrigin,
    initial_state: StateSnapshot,
    _charge: Charge,
}
impl Identity {
    fn configuration(&self) -> ContextConfigurationReceipt<'_> {
        ContextConfigurationReceipt {
            lifecycle: &self.lifecycle,
            provenance: &self.provenance,
            history_origin: &self.history_origin,
            rng_provenance: &self.rng_provenance,
            rng_origin: self.rng_origin,
            initial_state: &self.initial_state,
        }
    }
}
struct DefinitionOwner {
    document: Value,
    asset: AssetBytes,
    _charge: Charge,
}
#[derive(Clone, Copy)]
struct Candidate {
    weight: f32,
    properties: [u8; 20],
}
struct SourceRecord {
    candidates: Vec<Candidate>,
    definition: Arc<DefinitionOwner>,
    identity: Arc<Identity>,
    entity: usize,
    component: usize,
    id: u32,
    generation: u64,
    total: f32,
    _charge: Charge,
}
impl SourceRecord {
    fn path(&self, index: usize) -> &str {
        self.definition.document["entities"][self.entity]["components"][self.component]
            ["variations"][index]["filename"].as_str().expect("owned validated candidate")
    }
}
/// Opaque SOURCE token retains the actual registered component and original bytes.
#[derive(Clone)]
pub struct SourceToken {
    record: Arc<SourceRecord>,
    generation: u64,
}
impl SourceToken {
    pub fn id(&self) -> u32 {
        self.record.id
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn definition(&self) -> &AssetBytes {
        &self.record.definition.asset
    }
    pub fn source_indices(&self) -> (usize, usize) {
        (self.record.entity, self.record.component)
    }
    pub fn candidate_count(&self) -> usize {
        self.record.candidates.len()
    }
    pub fn total_weight(&self) -> f32 {
        self.record.total
    }
    pub fn candidate(&self, i: usize) -> Option<(&str, f32, [u8; 20])> {
        self.record
            .candidates
            .get(i)
            .map(|c| (self.record.path(i), c.weight, c.properties))
    }
}
struct DestinationEntity {
    identity: Arc<Identity>,
    id: u32,
    generation: u64,
    _charge: Charge,
}
/// Distinct opaque DEST token retains the actual freshly instantiated entity.
#[derive(Clone)]
pub struct DestinationToken {
    entity: Arc<DestinationEntity>,
    generation: u64,
}
impl DestinationToken {
    pub fn id(&self) -> u32 {
        self.entity.id
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    DefinitionLoad,
    Instantiation,
    Processing,
}
pub struct ContextEvent {
    name: String,
    sequence: u64,
    kind: EventKind,
    identity: Arc<Identity>,
    _charge: Charge,
}
impl ContextEvent {
    pub fn configuration(&self) -> ContextConfigurationReceipt<'_> {
        self.identity.configuration()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn kind(&self) -> EventKind {
        self.kind
    }
    pub fn lifecycle(&self) -> &str {
        &self.identity.lifecycle
    }
}
pub struct RegisteredDefinition {
    sources: BoundedVec<SourceToken>,
    definition: Arc<DefinitionOwner>,
    event: Arc<ContextEvent>,
}
impl RegisteredDefinition {
    pub fn sources(&self) -> &[SourceToken] {
        &self.sources.data
    }
    pub fn definition(&self) -> &AssetBytes {
        &self.definition.asset
    }
    pub fn event(&self) -> &ContextEvent {
        &self.event
    }
}
/// Literal original mapping payload; generation/owner proof is retained separately.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingRecord {
    source: u32,
    destination: u32,
}
impl MappingRecord {
    pub fn source(&self) -> u32 {
        self.source
    }
    pub fn destination(&self) -> u32 {
        self.destination
    }
    pub fn bytes(&self) -> [u8; 8] {
        let mut b = [0; 8];
        b[..4].copy_from_slice(&self.source.to_le_bytes());
        b[4..].copy_from_slice(&self.destination.to_le_bytes());
        b
    }
}
struct MappingProof {
    source: SourceToken,
    destination: DestinationToken,
}
struct Batch {
    records: BoundedVec<MappingRecord>,
    proofs: BoundedVec<MappingProof>,
    identity: Arc<Identity>,
    event: Arc<ContextEvent>,
    _charge: Charge,
}
#[derive(Clone)]
pub struct InstantiationBatch(Arc<Batch>);
impl InstantiationBatch {
    pub fn records(&self) -> &[MappingRecord] {
        &self.0.records.data
    }
    pub fn destination(&self, i: usize) -> Option<&DestinationToken> {
        self.0.proofs.data.get(i).map(|p| &p.destination)
    }
    pub fn event(&self) -> &ContextEvent {
        &self.0.event
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawReceipt {
    pub word: u32,
    pub ordinal: u64,
    pub state_index_before: u32,
    pub state_index_after: u32,
    pub threshold_bits: u32,
}
/// Actual selected source owner, exact logical request and copied properties.
/// No resource completion/kind4/LOD rewrite is represented by this type.
pub struct SelectedModelRequest {
    batch: Arc<Batch>,
    event: Arc<ContextEvent>,
    mapping: usize,
    candidate: usize,
    properties: [u8; 20],
    draw: DrawReceipt,
    _charge: Charge,
}
impl SelectedModelRequest {
    pub fn source(&self) -> &SourceToken {
        &self.batch.proofs.data[self.mapping].source
    }
    pub fn destination(&self) -> &DestinationToken {
        &self.batch.proofs.data[self.mapping].destination
    }
    pub fn definition(&self) -> &AssetBytes {
        self.source().definition()
    }
    pub fn logical_model_path(&self) -> &str {
        self.source().record.path(self.candidate)
    }
    pub fn candidate_index(&self) -> usize {
        self.candidate
    }
    pub fn properties(&self) -> &[u8; 20] {
        &self.properties
    }
    pub fn draw(&self) -> DrawReceipt {
        self.draw
    }
    pub fn event(&self) -> &ContextEvent {
        &self.event
    }
    pub fn instantiation_event(&self) -> &ContextEvent {
        &self.batch.event
    }
    /// The unrepresented native output22..23 padding is still unknown.
    pub fn native_padding_22_23_known(&self) -> bool {
        false
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visit {
    pub source: u32,
    pub cursor_before: usize,
    pub cursor_after: usize,
    pub mapping: Option<usize>,
    pub candidate: Option<usize>,
}
pub struct ProcessingResult {
    requests: BoundedVec<Arc<SelectedModelRequest>>,
    visits: BoundedVec<Visit>,
    event: Arc<ContextEvent>,
}
impl ProcessingResult {
    pub fn requests(&self) -> &[Arc<SelectedModelRequest>] {
        &self.requests.data
    }
    pub fn visits(&self) -> &[Visit] {
        &self.visits.data
    }
    pub fn event(&self) -> &ContextEvent {
        &self.event
    }
}
struct DestinationState {
    token: DestinationToken,
    output: Option<Arc<SelectedModelRequest>>,
}
struct SourceStorage {
    packed: BoundedVec<SourceToken>,
    // Actual private empty ownership, not a caller's fresh/no-subscriber claim.
    _subscribers: Vec<Infallible>,
}
pub struct ProcessingContext {
    sources: SourceStorage,
    destinations: BoundedVec<DestinationState>,
    history: BoundedVec<Arc<ContextEvent>>,
    identity: Arc<Identity>,
    rng: rng::Rng,
    limits: VariationLimits,
    budget: Arc<Budget>,
}
impl ProcessingContext {
    pub fn new(config: VariationProcessingContextConfig) -> Result<Self> {
        config.limits.validate()?;
        text(&config.lifecycle)?;
        text(&config.provenance)?;
        text(&config.invocation_history_origin)?;
        let (rng, rng_provenance, rng_origin) = rng::Rng::configured(config.rng)?;
        text(&rng_provenance)?;
        let budget = Arc::new(Budget {
            live: AtomicUsize::new(0),
            limit: config.limits.metadata_bytes,
        });
        let bytes = config.lifecycle.capacity()
            + config.provenance.capacity()
            + config.invocation_history_origin.capacity()
            + rng_provenance.capacity();
        let charge = record_charge::<Identity>(&budget, bytes)?;
        let identity = Arc::new(Identity {
            rng_origin,
            initial_state: rng.state,
            lifecycle: config.lifecycle,
            provenance: config.provenance,
            history_origin: config.invocation_history_origin,
            rng_provenance,
            _charge: charge,
        });
        let sources = SourceStorage {
            packed: sized(config.limits.sources, &budget)?,
            _subscribers: Vec::new(),
        };
        let destinations = sized(config.limits.destinations, &budget)?;
        let history = sized(config.limits.events, &budget)?;
        Ok(Self {
            sources,
            destinations,
            history,
            identity,
            rng,
            limits: config.limits,
            budget,
        })
    }
    pub fn metadata_probe(&self) -> MetadataProbe {
        MetadataProbe(self.budget.clone())
    }
    pub fn state(&self) -> StateSnapshot {
        self.rng.state
    }
    pub fn source_count(&self) -> usize {
        self.sources.packed.data.len()
    }
    pub fn destination_count(&self) -> usize {
        self.destinations.data.len()
    }
    pub fn history(&self) -> &[Arc<ContextEvent>] {
        &self.history.data
    }
    pub fn configuration_provenance(&self) -> (&str, &str, &str, &str) {
        (
            &self.identity.lifecycle,
            &self.identity.provenance,
            &self.identity.history_origin,
            &self.identity.rng_provenance,
        )
    }
    pub fn configuration(&self) -> ContextConfigurationReceipt<'_> {
        self.identity.configuration()
    }
    fn event(&self, name: String, kind: EventKind) -> Result<Arc<ContextEvent>> {
        text(&name)?;
        if self.history.data.len() >= self.limits.events {
            return Err(VariationError::Limit("event journal"));
        }
        if self.history.data.iter().any(|e| e.name == name) {
            return Err(VariationError::Replay);
        }
        let charge = record_charge::<ContextEvent>(&self.budget, name.capacity())?;
        Ok(Arc::new(ContextEvent {
            name,
            sequence: self.history.data.len() as u64,
            kind,
            identity: self.identity.clone(),
            _charge: charge,
        }))
    }
    fn check_source(&self, source: &SourceToken) -> Result<()> {
        if !Arc::ptr_eq(&source.record.identity, &self.identity) {
            return Err(VariationError::Foreign);
        }
        if source.generation != source.record.generation {
            return Err(VariationError::Stale);
        }
        if !self
            .sources
            .packed
            .data
            .get(source.id() as usize)
            .is_some_and(|s| Arc::ptr_eq(&s.record, &source.record))
        {
            return Err(VariationError::Foreign);
        }
        Ok(())
    }
    fn check_destination(&self, token: &DestinationToken) -> Result<()> {
        if !Arc::ptr_eq(&token.entity.identity, &self.identity) {
            return Err(VariationError::Foreign);
        }
        if token.generation != token.entity.generation {
            return Err(VariationError::Stale);
        }
        if !self
            .destinations
            .data
            .get(token.id() as usize)
            .is_some_and(|d| Arc::ptr_eq(&d.token.entity, &token.entity))
        {
            return Err(VariationError::Foreign);
        }
        Ok(())
    }
    pub fn load_definition(
        &mut self,
        asset: AssetBytes,
        load_event: String,
    ) -> Result<RegisteredDefinition> {
        let event = self.event(load_event, EventKind::DefinitionLoad)?;
        if asset.bytes().len() > self.limits.definition_bytes
            || asset.original_path().len() > self.limits.path_bytes
        {
            return Err(VariationError::Limit("definition bytes/path"));
        }
        d2r_assets::source::resource_path(asset.original_path())
            .map_err(|_| VariationError::Invalid("definition source path"))?;
        let work = asset
            .bytes()
            .len()
            .checked_mul(65)
            .ok_or(VariationError::Limit("definition work"))?;
        // Reservation precedes JSON allocation and follows its complete owner.
        let charge = record_charge::<DefinitionOwner>(&self.budget, work)?;
        let bytes = asset
            .bytes()
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(asset.bytes());
        let document: Value = serde_json::from_slice(bytes)
            .map_err(|_| VariationError::Invalid("definition JSON"))?;
        let entities = document
            .get("entities")
            .and_then(Value::as_array)
            .ok_or(VariationError::Invalid("entities array"))?;
        let mut count = 0usize;
        for entity in entities {
            let components = entity
                .get("components")
                .and_then(Value::as_array)
                .ok_or(VariationError::Invalid("components array"))?;
            let n = components
                .iter()
                .filter(|c| {
                    c.get("type").and_then(Value::as_str)
                        == Some("ModelVariationDefinitionComponent")
                })
                .count();
            if n > 1 {
                return Err(VariationError::Invalid(
                    "duplicate live variation registration",
                ));
            }
            count = count
                .checked_add(n)
                .ok_or(VariationError::Limit("source count"))?;
        }
        if count > self.limits.sources - self.source_count() {
            return Err(VariationError::Limit("source registry"));
        }
        let definition = Arc::new(DefinitionOwner {
            document,
            asset,
            _charge: charge,
        });
        let mut sources = sized(count, &self.budget)?;
        for (entity, e) in definition.document["entities"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            for (component, c) in e["components"].as_array().unwrap().iter().enumerate() {
                if c.get("type").and_then(Value::as_str)
                    != Some("ModelVariationDefinitionComponent")
                {
                    continue;
                }
                let array = match c.get("variations") {
                    None => &[][..],
                    Some(v) => v
                        .as_array()
                        .ok_or(VariationError::Invalid("variations array"))?
                        .as_slice(),
                };
                if array.len() > self.limits.candidates_per_component {
                    return Err(VariationError::Limit("candidate count"));
                }
                let mut charge = record_charge::<SourceRecord>(
                    &self.budget,
                    array
                        .len()
                        .checked_mul(size_of::<Candidate>())
                        .ok_or(VariationError::Limit("candidate extent"))?,
                )?;
                let mut candidates = Vec::new();
                candidates
                    .try_reserve_exact(array.len())
                    .map_err(|_| VariationError::Allocation)?;
                charge.cover(
                    size_of::<SourceRecord>()
                        + 2 * size_of::<usize>()
                        + candidates.capacity() * size_of::<Candidate>(),
                )?;
                let mut total = 0.0f32;
                for v in array {
                    if !v.is_object() {
                        return Err(VariationError::Invalid("candidate object"));
                    }
                    let path = v
                        .get("filename")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .ok_or(VariationError::Invalid("candidate filename"))?;
                    if path.len() > self.limits.path_bytes {
                        return Err(VariationError::Limit("model path"));
                    }
                    d2r_assets::source::resource_path(path)
                        .map_err(|_| VariationError::Invalid("model source path"))?;
                    let weight = match v.get("weight") {
                        None => 0.0,
                        Some(n) => n
                            .as_f64()
                            .ok_or(VariationError::Invalid("numeric weight"))?
                            as f32,
                    };
                    if !weight.is_finite() || weight < 0.0 {
                        return Err(VariationError::Invalid("finite nonnegative weight"));
                    }
                    total += weight;
                    if !total.is_finite() {
                        return Err(VariationError::Invalid("finite total weight"));
                    }
                    candidates.push(Candidate {
                        weight,
                        properties: properties(v)?,
                    });
                }
                if !candidates.is_empty() && total <= 0.0 {
                    return Err(VariationError::Invalid("positive nonempty total"));
                }
                let id = (self.source_count() + sources.data.len()) as u32;
                let generation = id as u64 + 1;
                let record = Arc::new(SourceRecord {
                    candidates,
                    definition: definition.clone(),
                    identity: self.identity.clone(),
                    entity,
                    component,
                    id,
                    generation,
                    total,
                    _charge: charge,
                });
                sources.data.push(SourceToken { record, generation });
            }
        }
        self.sources
            .packed
            .data
            .extend(sources.data.iter().cloned());
        self.history.data.push(event.clone());
        Ok(RegisteredDefinition {
            sources,
            definition,
            event,
        })
    }
    pub fn instantiate(
        &mut self,
        sources: &[SourceToken],
        instantiation_event: String,
    ) -> Result<InstantiationBatch> {
        let event = self.event(instantiation_event, EventKind::Instantiation)?;
        if sources.len() > self.limits.destinations - self.destination_count() {
            return Err(VariationError::Limit("destination registry"));
        }
        let mut seen = sized(self.source_count(), &self.budget)?;
        seen.data.resize(self.source_count(), 0u8);
        for s in sources {
            self.check_source(s)?;
            if seen.data[s.id() as usize] != 0 {
                return Err(VariationError::Invalid("duplicate mapping source"));
            }
            seen.data[s.id() as usize] = 1;
        }
        let charge = record_charge::<Batch>(&self.budget, 0)?;
        let mut records = sized(sources.len(), &self.budget)?;
        let mut proofs = sized(sources.len(), &self.budget)?;
        for source in sources {
            let id = (self.destination_count() + records.data.len()) as u32;
            let generation = id as u64 + 1;
            let entity = Arc::new(DestinationEntity {
                identity: self.identity.clone(),
                id,
                generation,
                _charge: record_charge::<DestinationEntity>(&self.budget, 0)?,
            });
            let destination = DestinationToken { entity, generation };
            records.data.push(MappingRecord {
                source: source.id(),
                destination: id,
            });
            proofs.data.push(MappingProof {
                source: source.clone(),
                destination,
            });
        }
        let batch = Arc::new(Batch {
            records,
            proofs,
            identity: self.identity.clone(),
            event: event.clone(),
            _charge: charge,
        });
        for p in &batch.proofs.data {
            self.destinations.data.push(DestinationState {
                token: p.destination.clone(),
                output: None,
            });
        }
        self.history.data.push(event);
        Ok(InstantiationBatch(batch))
    }
    /// Explicit processing event only. Every new matched nonempty visit draws.
    pub fn process(
        &mut self,
        batch: &InstantiationBatch,
        processing_event: String,
    ) -> Result<ProcessingResult> {
        if !Arc::ptr_eq(&batch.0.identity, &self.identity) {
            return Err(VariationError::Foreign);
        }
        for p in &batch.0.proofs.data {
            self.check_source(&p.source)?;
            self.check_destination(&p.destination)?;
        }
        let event = self.event(processing_event, EventKind::Processing)?;
        let draws = batch
            .0
            .proofs
            .data
            .iter()
            .filter(|p| !p.source.record.candidates.is_empty())
            .count();
        self.rng
            .state
            .draws
            .checked_add(draws as u64)
            .ok_or(VariationError::Limit("draw ordinal"))?;
        let mut requests = sized(draws, &self.budget)?;
        let mut visits = sized(self.source_count(), &self.budget)?;
        let mut retired = sized::<Option<Arc<SelectedModelRequest>>>(draws, &self.budget)?;
        let mut rng = self.rng;
        // The mapping cursor starts at the beginning of the mapping on every call.
        // The processing context retains the RNG state between calls.
        let mut cursor = 0;
        for source in self.sources.packed.data.iter().rev() {
            let before = cursor;
            let records = &batch.0.records.data;
            let found = (cursor..records.len())
                .chain(0..cursor)
                .find(|i| records[*i].source == source.id());
            let mut selected = None;
            if let Some(i) = found {
                cursor = i;
                if !source.record.candidates.is_empty() {
                    let index_before = rng.state.index;
                    let word = rng.next();
                    let (candidate, threshold) =
                        weighted(&source.record.candidates, source.record.total, word);
                    selected = Some(candidate);
                    let charge = record_charge::<SelectedModelRequest>(&self.budget, 0)?;
                    requests.data.push(Arc::new(SelectedModelRequest {
                        batch: batch.0.clone(),
                        event: event.clone(),
                        mapping: i,
                        candidate,
                        properties: source.record.candidates[candidate].properties,
                        draw: DrawReceipt {
                            word,
                            ordinal: rng.state.draws,
                            state_index_before: index_before,
                            state_index_after: rng.state.index,
                            threshold_bits: threshold.to_bits(),
                        },
                        _charge: charge,
                    }));
                }
            }
            visits.data.push(Visit {
                source: source.id(),
                cursor_before: before,
                cursor_after: cursor,
                mapping: found,
                candidate: selected,
            });
        }
        // No fallible allocation or user code remains. Whole retired owners are
        // held until all outputs/state/journal have been published. No lock gate.
        for request in &requests.data {
            let slot = request.destination().id() as usize;
            retired
                .data
                .push(self.destinations.data[slot].output.replace(request.clone()));
        }
        self.rng = rng;
        self.history.data.push(event.clone());
        drop(retired);
        Ok(ProcessingResult {
            requests,
            visits,
            event,
        })
    }
    /// Persistent reuse seam. Does not select, draw or append an event.
    pub fn output(
        &self,
        destination: &DestinationToken,
    ) -> Result<Option<Arc<SelectedModelRequest>>> {
        self.check_destination(destination)?;
        Ok(self.destinations.data[destination.id() as usize]
            .output
            .clone())
    }
}

fn integer(v: &Value) -> Result<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().map(|n| n as u64))
        .ok_or(VariationError::Invalid("integer property"))
}
fn properties(v: &Value) -> Result<[u8; 20]> {
    let mut b = [0; 20];
    b[13] = 1;
    b[14] = 0xff;
    b[15] = 0xff;
    for (name, offset) in [("visibleLayers", 0), ("lightMask", 4), ("shadowMask", 8)] {
        if let Some(n) = v.get(name) {
            b[offset..offset + 4].copy_from_slice(&(integer(n)? as u32).to_le_bytes());
        }
    }
    for (name, offset) in [("terrainBlendEnableYUpBlend", 12), ("ghostShadows", 16)] {
        if let Some(n) = v.get(name) {
            b[offset] = u8::from(
                n.as_bool()
                    .ok_or(VariationError::Invalid("boolean property"))?,
            );
        }
    }
    if let Some(n) = v.get("terrainBlendMode") {
        b[13] = integer(n)? as u8;
    }
    // The property reader ignores `floorModel`. Bytes 14, 15 and 17 through 19 keep their defaults.
    Ok(b)
}
/// Selection on bare source-order weights (coldplains, for `assembly`'s draw-source
/// seam): the f32 total is accumulated in source order like `load_definition`, then
/// [`weighted`]. Arithmetic only, like the original selection block (it also runs on a zero
/// total, see the selector controls); `None` only for an empty list, which does not draw.
pub(crate) fn select_weighted(weights: &[f32], word: u32) -> Option<usize> {
    if weights.is_empty() {
        return None;
    }
    let total = weights.iter().fold(0.0f32, |t, &w| t + w);
    let c: Vec<Candidate> = weights.iter().map(|&weight| Candidate { weight, properties: [0; 20] }).collect();
    Some(weighted(&c, total, word).0)
}
fn weighted(candidates: &[Candidate], total: f32, word: u32) -> (usize, f32) {
    let fraction = (word & 0x7f_ffff) as f32 * f32::from_bits(0x3400_0000);
    let threshold = (total - 0.0) * fraction + 0.0;
    let mut sum = 0.0f32;
    for (i, c) in candidates.iter().enumerate() {
        sum += c.weight;
        if sum >= threshold {
            return (i, threshold);
        }
    }
    (candidates.len() - 1, threshold)
}
