//! Select genuine phase publications at actual VM scopes. This module does not
//! invent the native caller's phase schedule or create endpoint/time values.
use super::*;
use crate::pvm::context::FrameContext;
use crate::pvm::context::provider::SourceOwner;
use crate::pvm::context::time::{SourcePhase, SourceScope, SourceUpdate, SourceOwnerTimeScale};
use std::sync::Weak;

pub struct SourceScopePlan {
    owner: Weak<SourceOwner>,
    frame: Arc<FrameContext>,
    update: Arc<SourceUpdate>,
    phases: Vec<Arc<SourcePhase>>,
    occupied: Option<Occupied>,
}
/// Actual CPU quality request. Varying is selected from descriptor strides,
/// rather than exposed as an interchangeable quality/physics phase label.
#[derive(Clone,Copy,Debug)]
pub enum SourceCpuQuality { High, Full }
struct Occupied {
    quality:SourceCpuQuality,
    scale:Arc<SourceOwnerTimeScale>,
    births:Vec<Vec<Option<Weak<SpawnEvent>>>>,
}
fn require(ok: bool, message: impl Into<String>) -> Result<(), RuntimeError> {
    if ok { Ok(()) } else { Err(RuntimeError(message.into())) }
}
impl SourceScopePlan {
    pub fn new(runtime: &EffectInstance, frame: Arc<FrameContext>, update: Arc<SourceUpdate>,
        phases: Vec<Arc<SourcePhase>>) -> Result<Arc<Self>, RuntimeError> {
        let owner = runtime.source.as_ref().ok_or_else(|| RuntimeError("actual source plan owner absent".into()))?.owner();
        require(!phases.is_empty(), "NeedInput: actual scope publications absent")?;
        let plan = Arc::new(Self { owner: Arc::downgrade(owner), frame, update, phases, occupied:None });
        plan.require_runtime(runtime)?;
        for (i, phase) in plan.phases.iter().enumerate() {
            phase.require_owner(owner).map_err(|e| RuntimeError(e.0))?;
            require(Arc::ptr_eq(phase.frame(), &plan.frame) && Arc::ptr_eq(phase.update(), &plan.update), "foreign source scope phase frame/update")?;
            let (layer, scope, start, count) = phase.selection();
            let lp = runtime.program.layers.get(layer).ok_or_else(|| RuntimeError(format!("source phase layer {layer} absent")))?;
            let prog = match scope { SourceScope::Init => &lp.init, SourceScope::Physics => &lp.physics,
                SourceScope::TimeFixed => &lp.time_fixed, SourceScope::TimeVarying => &lp.time_varying };
            phase.require_call(lp, prog).map_err(|e| RuntimeError(e.0))?;
            require(count > 0 && start.checked_add(count).is_some_and(|end|
                runtime.pools.get(layer).is_some_and(|pool| end <= pool.particles.len())), "source plan span outside actual pool")?;
            for old in &plan.phases[..i] {
                let (ol, os, a, n) = old.selection();
                require(layer != ol || scope != os || start >= a + n || a >= start + count,
                    format!("ambiguous source phase layer {layer} scope {scope:?} span {start}+{count}"))?;
            }
        }
        Ok(plan)
    }
    fn require_runtime(&self, runtime: &EffectInstance) -> Result<(), RuntimeError> {
        let original = self.owner.upgrade().ok_or_else(|| RuntimeError("expired source scope plan owner".into()))?;
        original.require_live().map_err(|e| RuntimeError(e.0))?;
        let current = runtime.source.as_ref().ok_or_else(|| RuntimeError("actual scope runtime provider absent".into()))?;
        let actual = runtime.actual.as_ref().ok_or_else(|| RuntimeError("actual scope runtime context absent".into()))?;
        require(!actual.poisoned, "source scope runtime poisoned")?;
        require(Arc::ptr_eq(&original, current.owner()) && Arc::ptr_eq(&actual.parent, original.parent())
            && Arc::ptr_eq(&runtime.program, original.parent().program()) && same_config(&runtime.cfg, original.parent().config()),
            "foreign source scope plan owner/program/config")?;
        self.frame.require_parent(original.parent()).map_err(|e| RuntimeError(e.0))?;
        require(self.update.clock() == self.frame.clock(), "foreign source scope plan update clock")?;
        for phase in &self.phases { phase.require_owner(&original).map_err(|e| RuntimeError(e.0))?; }
        if let Some(occupied)=&self.occupied {occupied.scale.require(runtime,&self.frame,&self.update).map_err(|e|RuntimeError(e.0))?;}
        Ok(())
    }
    /// Stage the real occupied caller. TimeScale is an explicitly active owner
    /// component, gathered into packed rows by the source per-owner constructor.
    /// The source span is published only after actual queue drain/growth.
    pub fn new_occupied(runtime:&EffectInstance,frame:Arc<FrameContext>,update:Arc<SourceUpdate>,
        quality:SourceCpuQuality,time_scale:Arc<SourceOwnerTimeScale>)->Result<Arc<Self>,RuntimeError> {
        let owner=runtime.source.as_ref().ok_or_else(||RuntimeError("actual occupied owner absent".into()))?.owner();
        time_scale.require(runtime,&frame,&update).map_err(|e|RuntimeError(e.0))?;
        let births=runtime.pools.iter().enumerate().map(|(l,p)| (0..p.particles.len()).map(|i|
            runtime.source_payload(l,i).map(Arc::downgrade)).collect()).collect();
        let plan=Arc::new(Self{owner:Arc::downgrade(owner),frame,update,phases:Vec::new(),
            occupied:Some(Occupied{quality,scale:time_scale,births})});
        plan.require_runtime(runtime)?;
        for lp in &runtime.program.layers {plan.selected_evolve(runtime,lp)?;}
        Ok(plan)
    }
    pub(super) fn selected_evolve<'a>(&self,runtime:&EffectInstance,lp:&'a LayerProgram)->Result<&'a Program,RuntimeError> {
        let Some(occupied)=&self.occupied else {return Ok(lp.evolve());};
        self.require_runtime(runtime)?;
        require(runtime.program.layers.get(lp.id as usize).is_some_and(|actual|std::ptr::eq(actual,lp)),"foreign native selected layer")?;
        let cache=runtime.program.model.objects.iter().find(|o|o.uid_is(&lp.source_uid) && o.kind=="CLayerCompileCache")
            .ok_or_else(||RuntimeError(format!("source selected cache {} absent",lp.source_uid)))?;
        // Active owner time scales have a four-byte stride even when equal,
        // so occupied rows request the time-varying backend (5).
        let scale_rows=occupied.scale.for_layer(runtime,lp.id as usize).map_err(|e|RuntimeError(e.0))?;
        let scale_view=scale_rows.view(0,runtime.pools[lp.id as usize].particles.len()).map_err(|e|RuntimeError(e.0))?;
        let timing_strided=scale_view.stride_bytes()!=0;
        let requested=if timing_strided {5} else {match occupied.quality {SourceCpuQuality::High=>3,SourceCpuQuality::Full=>4}};
        let binding=|id:u32|->Result<usize,RuntimeError>{
            let mut n=0;
            for uid in cache.links("BlobCache_Backends") {
                let blob=runtime.program.model.object(uid).ok_or_else(||RuntimeError("selected backend link missing".into()))?;
                require(blob.kind=="CCompilerBlobCache","selected backend kind invalid")?;
                if blob.uint("Identifier")==Some(id){n+=1;}
            }
            require(n<=1,"ambiguous original named CPU backend")?;Ok(n)
        };
        let selected=if binding(requested)?!=0 {requested} else {5};
        require(binding(selected)?==1,format!("source cache {} lacks selected CPU backend {selected}",lp.source_uid))?;
        let prog=match selected {3=>&lp.physics,4=>&lp.time_fixed,5=>&lp.time_varying,_=>unreachable!()};
        require(prog.has_code,format!("bound selected CPU backend {selected} has no code for {}",lp.source_uid))?;
        Ok(prog)
    }
    pub(super) fn select(&self, runtime: &EffectInstance, lp: &LayerProgram, prog: &Program,
        layer: usize, lane: usize) -> Result<Arc<SourcePhase>, RuntimeError> {
        self.require_runtime(runtime)?;
        let context = runtime.context().unwrap();
        require(Arc::ptr_eq(context.frame(), &self.frame)
            && context.phase().is_some_and(|p| Arc::ptr_eq(p.update(), &self.update)), "stale source scope plan frame/update")?;
        require(runtime.program.layers.get(layer).is_some_and(|bound| std::ptr::eq(bound, lp)), "foreign bound source plan layer")?;
        let at = lp.scopes().iter().position(|s| std::ptr::eq(*s, prog)).ok_or_else(|| RuntimeError("foreign bound source plan scope".into()))?;
        let scope = [SourceScope::Init, SourceScope::Physics, SourceScope::TimeFixed, SourceScope::TimeVarying][at];
        if scope == SourceScope::Init {
            if let Some(event) = runtime.source_payload(layer, lane) {
                let phase=self.update.initializer_from_event(runtime, self.frame.clone(), layer, lane, event).map_err(|e| RuntimeError(e.0))?;
                return if let Some(occupied)=&self.occupied {
                    self.update.attach_scale(runtime,phase,&occupied.scale).map_err(|e|RuntimeError(e.0))
                }else{Ok(phase)};
            }
        }
        if let Some(occupied)=&self.occupied {
            if scope==SourceScope::Init {
                return self.update.occupied_with_scale(runtime,self.frame.clone(),layer,scope,lane,1,&occupied.scale).map_err(|e|RuntimeError(e.0));
            }
            let selected=self.selected_evolve(runtime,lp)?;
            require(std::ptr::eq(selected,prog),"actual source call differs from native selected backend")?;
            let pool=&runtime.pools[layer];
            let end=(lane..pool.particles.len()).find(|&i|pool.particles[i].was_dead_at_frame_start).unwrap_or(pool.particles.len());
            require(end>lane,"empty actual occupied source span")?;
            for i in lane..end {
                let current=runtime.source_payload(layer,i);
                let before=occupied.births.get(layer).and_then(|v|v.get(i));
                let same=match (before,current) {
                    (Some(Some(old)),Some(current))=>Weak::ptr_eq(old,&Arc::downgrade(current)),
                    (Some(None),None)=>true,_=>false,
                };
                if !same {self.update.validate_born_row(runtime,self.frame.clone(),layer,i).map_err(|e|RuntimeError(e.0))?;}
            }
            return self.update.occupied_with_scale(runtime,self.frame.clone(),layer,scope,lane,end-lane,&occupied.scale).map_err(|e|RuntimeError(e.0));
        }
        let mut selected = self.phases.iter().filter(|phase| {
            let (l, s, first, count) = phase.selection();
            l == layer && s == scope && lane >= first && lane - first < count
        });
        let phase = selected.next().ok_or_else(|| RuntimeError(format!(
            "NeedInput: source phase layer {layer} scope {scope:?} lane {lane} missing")))?;
        require(selected.next().is_none(), "ambiguous source execution phase")?;
        phase.require_call(lp, prog).map_err(|e| RuntimeError(e.0))?;
        phase.lane(layer, lane).map_err(|e| RuntimeError(e.0))?;
        Ok(phase.clone())
    }
}
impl EffectInstance {
    /// Stage an opaque plan for the actual current/next sample. No owner claim,
    /// phase adoption or simulation occurs until the actual VM scope executes.
    pub fn set_source_scope_plan(&mut self, plan: Arc<SourceScopePlan>) -> Result<(), RuntimeError> {
        require(self.lifecycle.is_none(),"source lifecycle already owns scope publications")?;
        plan.require_runtime(self)?;
        self.scope_plan = Some(plan);
        Ok(())
    }
}
