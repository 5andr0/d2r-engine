//! Whole selected-span adapter around the existing scalar instruction kernels.
//! Generate is a span operation: representation and counts must see every lane.
//! This adapter does not infer the native outer occupied/endpoint schedule.
use super::*;
use crate::pvm::vm::Ins;
use crate::pvm::funcs::{FnKind, generate};

impl EffectInstance {
    pub(super) fn run_source_span(
        &mut self,
        lp: &LayerProgram,
        prog: &Program,
        layer: usize,
        first: usize,
        count: usize,
        host: &TickHost,
        queue: bool,
    ) -> Result<(), RuntimeError> {
        let context = self
            .context()
            .ok_or_else(|| RuntimeError("source span context missing".into()))?
            .clone();
        let phase = context
            .phase()
            .ok_or_else(|| RuntimeError("source span phase missing".into()))?
            .clone();
        let (selected, _, start, n) = phase.selection();
        if (selected, start, n) != (layer, first, count)
            || count == 0
            || !first
                .checked_add(count)
                .is_some_and(|end| end <= self.pools[layer].particles.len())
        {
            return Err(RuntimeError(
                "source execution span differs from actual phase/storage".into(),
            ));
        }
        phase
            .require_call(lp, prog)
            .map_err(|e| RuntimeError(e.0))?;
        let mut scratches: Vec<Box<Scratch>> = (0..count).map(|_| Box::default()).collect();
        // An endpoint gets fresh scratch after partitioning. Only an explicit
        // kill travels with the row. Natural expiry also has lifeRatio == 1.
        if let Some(life) = &self.lifecycle {
            let bits = life.killed.get(layer).and_then(|row| row.get(first..first + count))
                .ok_or_else(|| RuntimeError("source kill bits missing for selected span".into()))?;
            for (scratch, &bit) in scratches.iter_mut().zip(bits) {
                scratch.self_kill = bit;
            }
        }
        for ins in &prog.instructions {
            if ins.op == 0x53
                && prog
                    .functions
                    .get(ins.o[2] as usize)
                    .is_some_and(|f| f.kind == FnKind::Generate)
            {
                let key = scratches[0].scratch_counter;
                if scratches.iter().any(|s| s.scratch_counter != key) {
                    return Err(RuntimeError("source span event key divergence".into()));
                }
                let mut args = Vec::with_capacity(count);
                for (local, scratch) in scratches.iter_mut().enumerate() {
                    args.push(self.with_source_lane(
                        lp,
                        prog,
                        layer,
                        first + local,
                        host,
                        queue,
                        scratch,
                        |r| {
                            Ok([
                                r.arg(ins, 0)?,
                                r.arg(ins, 1)?,
                                r.arg(ins, 2)?,
                                r.arg(ins, 3)?,
                                r.arg(ins, 4)?,
                            ])
                        },
                    )?);
                }
                // Native key consumption precedes count/allocation failure. Successful
                // dispatch below increments each lane; on build failure retain its
                // consumed key in the actual scratch before propagating poison.
                let cache = match generate::build(
                    self.program.clone(),
                    lp,
                    prog,
                    ins,
                    phase.clone(),
                    key,
                    &args,
                ) {
                    Ok(cache) => cache,
                    Err(e) => {
                        self.scratch.scratch_counter = key.wrapping_add(1);
                        return Err(e.into());
                    }
                };
                for scratch in &mut scratches {
                    scratch.source_generated.push(cache.clone());
                }
            }
            if ins.op==0x53 && prog.functions.get(ins.o[2] as usize).is_some_and(|f|f.kind==FnKind::BuildPayloadElement) {
                let mut args=Vec::with_capacity(count);
                for (local,scratch) in scratches.iter_mut().enumerate() {
                    args.push(self.with_source_lane(lp,prog,layer,first+local,host,queue,scratch,|r|Ok([r.arg(ins,0)?,r.arg(ins,1)?,r.arg(ins,2)?,r.arg(ins,3)?]))?);
                }
                let key=args[0][0].l[2];
                if let Some(generated)=scratches[0].source_generated.iter().find(|g|g.key==key).cloned() {
                    if crate::pvm::funcs::payload::is_orientation(prog,ins) {
                        let built=match crate::pvm::funcs::payload::build(generated,lp,prog,ins,&args) {Ok(b)=>b,Err(e)=>{self.scratch=std::mem::take(&mut scratches[0]);return Err(e.into())}};
                        for scratch in &mut scratches {scratch.orientations.push(built.clone());}
                    }else{
                        let key=match generated.payload_key(){Ok(key)=>key,Err(e)=>{self.scratch=std::mem::take(&mut scratches[0]);return Err(e.into())}};
                        for scratch in &mut scratches {scratch.payload_keys.push((ins as *const Ins as usize,key));}
                    }
                }
            }
            for (local, scratch) in scratches.iter_mut().enumerate() {
                let result=self.with_source_lane(
                    lp,
                    prog,
                    layer,
                    first + local,
                    host,
                    queue,
                    scratch,
                    |r| vm::run(std::slice::from_ref(ins), r),
                );
                if let Err(error)=result {self.scratch=std::mem::take(scratch);return Err(error);}
            }
        }
        for (local, scratch) in scratches.iter().enumerate() {
            if scratch.self_kill {
                if let Some(life)=&mut self.lifecycle {life.killed[layer][first+local]=true;}
                else {self.pools[layer].particles[first + local].mark_dead();}
            }
        }
        if let Some(last) = scratches.pop() {
            self.scratch = last;
        }
        Ok(())
    }
    fn with_source_lane<T>(
        &mut self,
        lp: &LayerProgram,
        prog: &Program,
        layer: usize,
        lane: usize,
        host: &TickHost,
        queue: bool,
        scratch: &mut Scratch,
        f: impl FnOnce(&mut Run) -> Result<T, VmError>,
    ) -> Result<T, RuntimeError> {
        let Pool {
            particles,
            ext,
            ext_count,
        } = &mut self.pools[layer];
        let ec = *ext_count;
        let part = &mut particles[lane];
        let mut regs = std::mem::take(&mut part.regs);
        let occupied_b0_clear=self.actual.as_ref().and_then(|a|a.context.phase())
            .is_some_and(|phase|matches!(phase.kind(),crate::pvm::context::time::SourcePhaseKind::OccupiedPreliminary
                |crate::pvm::context::time::SourcePhaseKind::OccupiedRegular
                |crate::pvm::context::time::SourcePhaseKind::Endpoint));
        let mut run = Run {
            decals: &mut self.decals,
            models: &mut self.models,
            probe_state: None,
            in_init: std::ptr::eq(prog, &lp.init),
            update_context: UpdateContext::Off,
            lane: lane,
            source: self.source.as_ref(),
            context: self.actual.as_ref().map(|a| a.context.as_ref()),
            payload: if occupied_b0_clear {None} else {self
                .payloads
                .get(layer)
                .and_then(|p| p.get(lane))
                .and_then(Option::as_ref)},
            prog,
            layer: lp,
            regs: &mut regs,
            ext: &mut ext[lane * ec..(lane + 1) * ec],
            p: part,
            s: scratch,
            host,
            owner: &self.owner,
            lights: &mut self.lights,
            effect_id: self.cfg.effect_id,
            queue: if queue {
                Some(&mut self.queues[layer])
            } else {
                None
            },
        };
        let result = f(&mut run);
        part.regs = regs;
        if scratch.self_kill {if let Some(life)=&mut self.lifecycle {life.killed[layer][lane]=true;}}
        result.map_err(Into::into)
    }
}
