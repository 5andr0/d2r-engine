//! Fixed owned blocks, bounded queues and a copy-only single-consumer endpoint.
//! No device is opened here. The endpoint is the future CPAL callback adapter.
use super::{Dsp,DspConfig,Engine,Frame,Request,SourceRoute,VoiceKey,Notice};
use crate::Error;
use crossbeam_queue::ArrayQueue;
use std::{path::PathBuf,sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU64,AtomicUsize,Ordering}},thread::{self,JoinHandle},time::Duration};
struct Block {samples:Vec<f32>,end:u64,commit:Option<super::BlockCommit>,leases:Vec<Arc<crate::prepare::Clip>>,output_generation:u64}
struct Shared {
 free:ArrayQueue<Block>,ready:ArrayQueue<Block>,channels:usize,frames:usize,
 failed:AtomicBool,closed:AtomicBool,underruns:AtomicU64,retired:AtomicU64,presented:AtomicU64,discarded:AtomicU64,produced:AtomicU64,output_generation:AtomicU64,inflight:AtomicUsize,
}
#[derive(Clone)] pub struct Health {shared:Arc<Shared>}
impl Health {
 pub fn failed(&self)->bool{self.shared.failed.load(Ordering::Acquire)}
 pub fn check(&self)->Result<(),Error>{if self.failed()||self.underruns()!=0{Err(Error::Input("sticky Steam output failure"))}else{Ok(())}}
 pub fn underruns(&self)->u64{self.shared.underruns.load(Ordering::Relaxed)}
 pub fn consumed(&self)->u64{self.shared.presented.load(Ordering::Acquire)}
 pub fn retired(&self)->u64{self.shared.retired.load(Ordering::Acquire)}
 pub fn discarded(&self)->u64{self.shared.discarded.load(Ordering::Acquire)}
 pub fn ready_blocks(&self)->usize{self.shared.ready.len()}
 pub fn closed(&self)->bool{self.shared.closed.load(Ordering::Acquire)}
}
pub struct Producer {shared:Arc<Shared>}
/// Move into a single callback. It is not Clone; fill requires exclusive access.
/// Drop/quiesce belongs on the device owner after callback shutdown.
pub struct Endpoint {shared:Arc<Shared>,current:Option<Block>,offset:usize}
pub struct Quiesced {endpoint:Endpoint}
pub fn blocks(frames:usize,channels:usize,count:usize)->Result<(Producer,Endpoint,Health),Error>{
 if !(1..=1024).contains(&frames)||!matches!(channels,2|6|8)||!(2..=16).contains(&count){return Err(Error::Input("bounded block pool"));}
 let shared=Arc::new(Shared{free:ArrayQueue::new(count),ready:ArrayQueue::new(count),channels,frames,failed:AtomicBool::new(false),closed:AtomicBool::new(false),underruns:AtomicU64::new(0),retired:AtomicU64::new(0),presented:AtomicU64::new(0),discarded:AtomicU64::new(0),produced:AtomicU64::new(0),output_generation:AtomicU64::new(1),inflight:AtomicUsize::new(0)});
 for _ in 0..count{assert!(shared.free.push(Block{samples:vec![0.0;frames*channels],end:0,commit:None,leases:Vec::with_capacity(256),output_generation:1}).is_ok());}
 Ok((Producer{shared:shared.clone()},Endpoint{shared:shared.clone(),current:None,offset:0},Health{shared}))
}
impl Producer {
 pub fn pump(&mut self,engine:&mut Engine)->Result<bool,Error>{
  if self.shared.closed.load(Ordering::Acquire){return Err(Error::Input("transport closed"));}
  if engine.stats().rendered_frames!=self.shared.produced.load(Ordering::Acquire){return Err(Error::Input("fresh monotonic transport timeline required"));}
  let Some(mut b)=self.shared.free.pop()else{return Ok(false)};
  b.output_generation=self.shared.output_generation.load(Ordering::SeqCst);
  let result=engine.render(&mut b.samples);b.end=engine.stats().rendered_frames;
  b.commit=engine.last_commit();engine.capture_leases(&mut b.leases);
  if let Err(e)=result{self.shared.failed.store(true,Ordering::Release);let _=self.shared.free.push(b);return Err(e);}
  if b.commit.is_none(){self.shared.failed.store(true,Ordering::Release);let _=self.shared.free.push(b);return Err(Error::Input("missing source block commit"));}
  self.shared.produced.store(b.end,Ordering::Release);
  // Conservation: a free block implies a ready slot (one producer only).
  if self.shared.ready.push(b).is_err(){self.shared.failed.store(true,Ordering::Release);return Err(Error::Input("block conservation violated"));}
  Ok(true)
 }
 pub fn ready_blocks(&self)->usize{self.shared.ready.len()}
 pub fn retired(&self)->u64{self.shared.retired.load(Ordering::Acquire)}
 fn close(&mut self){
  self.shared.closed.store(true,Ordering::SeqCst);while self.shared.inflight.load(Ordering::SeqCst)!=0{thread::yield_now();}
  // Callback quiescence makes every remaining committed range an explicit
  // discard. No last PCM drops or queue destruction occur in the callback.
  let end=self.shared.produced.load(Ordering::Acquire);let retired=self.shared.retired.load(Ordering::Acquire);
  self.shared.discarded.fetch_add(end.saturating_sub(retired),Ordering::Relaxed);self.shared.retired.store(end,Ordering::Release);
  while self.shared.ready.pop().is_some(){}while self.shared.free.pop().is_some(){}
 }
}
impl Endpoint {
 pub fn failure(&self){self.shared.failed.store(true,Ordering::Release);}
 pub fn fill(&mut self,out:&mut [f32]){
  struct InFlight<'a>(&'a AtomicUsize);
  impl Drop for InFlight<'_>{fn drop(&mut self){self.0.fetch_sub(1,Ordering::SeqCst);}}
  self.shared.inflight.fetch_add(1,Ordering::SeqCst);
  let _active=InFlight(&self.shared.inflight);
  out.fill(0.0);
  if self.shared.closed.load(Ordering::SeqCst)||self.shared.failed.load(Ordering::Acquire){return;}
  if out.len()%self.shared.channels!=0{self.failure();return;}
  let mut done=0;let mut intentional_discard=false;
  while done<out.len(){
   if self.current.is_none(){self.current=self.shared.ready.pop();self.offset=0;}
   let Some(b)=self.current.as_ref()else{if !intentional_discard{self.shared.underruns.fetch_add(1,Ordering::Relaxed);}return;};
   // Source validity was consumed under the dedicated worker commit gates.
   // Only output generation/close can revoke already committed presentation.
   let valid=b.commit.is_some_and(|c|c.end_frame==b.end&&c.end_frame.checked_sub(c.first_frame)==Some(self.shared.frames as u64));
   if !valid{self.failure();return;}
   if b.output_generation!=self.shared.output_generation.load(Ordering::SeqCst){
    let remaining=(b.samples.len()-self.offset)/self.shared.channels;
    self.shared.discarded.fetch_add(remaining as u64,Ordering::Relaxed);
    self.shared.retired.store(b.end,Ordering::Release);
    let b=self.current.take().unwrap();if let Err(b)=self.shared.free.push(b){self.current=Some(b);self.failure();return;}
    self.offset=0;intentional_discard=true;continue;
   }
   let n=(b.samples.len()-self.offset).min(out.len()-done);
   out[done..done+n].copy_from_slice(&b.samples[self.offset..self.offset+n]);self.offset+=n;done+=n;
   let consumed=b.end-self.shared.frames as u64+(self.offset/self.shared.channels) as u64;
   self.shared.retired.store(consumed,Ordering::Release);self.shared.presented.fetch_add((n/self.shared.channels)as u64,Ordering::Relaxed);
   if self.offset==b.samples.len(){
    let b=self.current.take().unwrap();
    if let Err(b)=self.shared.free.push(b){self.current=Some(b);self.failure();return;}
    self.offset=0;
   }
  }
 }
 /// Ownership transfer proves no further safe calls to fill on this endpoint.
 pub fn quiesce(self)->Quiesced{Quiesced{endpoint:self}}
}
pub struct WorkerConfig {pub library:PathBuf,pub library_sha256:String,pub native_abi:serde_json::Value,pub dsp:DspConfig,pub initial_frame:Frame,pub physical_budget:usize,pub host_master:f32,pub buffered_blocks:usize}
pub enum Command {Run{ticket:u64},Start{ticket:u64,request:Request},Position{ticket:u64,key:VoiceKey,frame:Frame,route:SourceRoute},Priority{ticket:u64,key:VoiceKey,frame:Frame,priority:i32},Publish{ticket:u64,frame:Frame},PublishFrame{ticket:u64,batch:super::FrameBatch},Stop{ticket:u64,key:VoiceKey}}
impl Command {
 fn ticket(&self)->u64{match self{Self::Run{ticket}|Self::Start{ticket,..}|Self::Position{ticket,..}|Self::Priority{ticket,..}|Self::Publish{ticket,..}|Self::PublishFrame{ticket,..}|Self::Stop{ticket,..}=>*ticket}}
}
/// Control-thread admission only; never acquired by the output endpoint.
/// Closing admission linearizes before the worker's final queue drain.
pub(super) struct CommandPort {queue:ArrayQueue<Command>,open:Mutex<bool>}
impl CommandPort {
 pub(super) fn new()->Self{Self{queue:ArrayQueue::new(512),open:Mutex::new(true)}}
 pub(super) fn submit(&self,command:Command)->Result<(),Command>{self.submit_checked(command,||{})}
 // Private hook is empty in production; deterministic source-free tests pause
 // at the exact old closed-check/push race window. No public/user callback.
 fn submit_checked(&self,command:Command,checked:impl FnOnce())->Result<(),Command>{
  let Ok(open)=self.open.lock()else{return Err(command)};
  if !*open{return Err(command);}
  checked();let result=self.queue.push(command);drop(open);result
 }
 #[cfg(test)] pub(super) fn take_for_test(&self)->Option<Command>{self.queue.pop()}
 fn close(&self){let mut open=self.open.lock().unwrap_or_else(|e|e.into_inner());*open=false;}
 fn reject_pending(&self,responses:&mut Vec<Response>){
  // Only the worker consumes commands, after close has excluded new accepts.
  while let Some(command)=self.queue.pop(){responses.push(Response::Rejected{ticket:command.ticket()});}
 }
}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub enum Response {Ready,Accepted{ticket:u64,voice:Option<VoiceKey>},Rejected{ticket:u64},Lifecycle(Notice)}
#[derive(serde::Serialize)] pub struct WorkerSummary {pub failure:Option<String>,pub final_notices:Vec<Notice>,pub pending_responses:Vec<Response>,pub consumed_frames:u64,pub retired_frames:u64,pub discarded_frames:u64,pub rendered_frames:u64}
pub struct Worker {commands:Arc<CommandPort>,responses:Arc<ArrayQueue<Response>>,stop:Arc<AtomicBool>,join:Option<JoinHandle<WorkerSummary>>,health:Health}
impl Worker {
 /// Explicit SDK worker creation only, never an implicit device operation.
 pub fn spawn(config:WorkerConfig)->Result<(Self,Endpoint),Error>{
  config.dsp.validate()?;
  let(mut producer,endpoint,health)=blocks(config.dsp.block_frames,config.dsp.output_channels(),config.buffered_blocks)?;
  let commands=Arc::new(CommandPort::new());let responses=Arc::new(ArrayQueue::new(1024));let stop=Arc::new(AtomicBool::new(false));
  let cq=commands.clone();let rq=responses.clone();let quit=stop.clone();
  let join=thread::Builder::new().name("d2r-steam-dsp".into()).spawn(move||{
   let engine=Dsp::open(&config.library,&config.library_sha256,&config.native_abi,config.dsp).and_then(|d|Engine::new(d,config.initial_frame,config.physical_budget,config.host_master));
   let mut engine=match engine{Ok(e)=>e,Err(e)=>{cq.close();producer.shared.failed.store(true,Ordering::Release);producer.close();let mut pending_responses=Vec::new();cq.reject_pending(&mut pending_responses);return WorkerSummary{failure:Some(e.to_string()),final_notices:Vec::new(),pending_responses,consumed_frames:0,retired_frames:0,discarded_frames:0,rendered_frames:0}}};
   let _=rq.push(Response::Ready);let mut failure=None;let mut running=false;
   while !quit.load(Ordering::Acquire){
    if producer.shared.failed.load(Ordering::Acquire){failure=Some("output callback failure".into());break;}
    if let Err(e)=engine.acknowledge(producer.retired()){failure=Some(e.to_string());break;}
    while !rq.is_full(){let Some(n)=engine.poll()else{break};let _=rq.push(Response::Lifecycle(n));}
    // One producer of response slots. Never dequeue commands if their reply
    // cannot be retained. Processing batch is bounded to prevent render starvation.
    for _ in 0..256{if rq.is_full(){break;}let Some(cmd)=cq.queue.pop()else{break};
     let(ticket,result)=match cmd{
      Command::Run{ticket}=>{running=true;(ticket,Ok(None))},
      Command::Start{ticket,request}=>(ticket,engine.start(request).map(Some)),
      Command::Position{ticket,key,frame,route}=>(ticket,engine.position(key,frame,route).map(|_|None)),
      Command::Priority{ticket,key,frame,priority}=>(ticket,engine.priority(key,frame,priority).map(|_|None)),
      Command::Publish{ticket,frame}=>(ticket,engine.publish_idle(frame).map(|_|None)),
      Command::PublishFrame{ticket,batch}=>(ticket,engine.publish_atomic(&batch).map(|_|None)),
      Command::Stop{ticket,key}=>(ticket,engine.stop(key).map(|_|None)),
     };
     let response=match result{Ok(voice)=>Response::Accepted{ticket,voice},Err(_)=>Response::Rejected{ticket}};let _=rq.push(response);
    }
    if running&&engine.pending()>0{
     match producer.pump(&mut engine){Ok(true)=>{},Ok(false)=>thread::sleep(Duration::from_micros(200)),Err(e)=>{failure=Some(e.to_string());break;}}
    }else{thread::sleep(Duration::from_micros(200));}
   }
   cq.close();
   if failure.is_some(){producer.shared.failed.store(true,Ordering::Release);}
   producer.close();let stats=engine.stats();engine.close_after_output_quiesced();
   let mut final_notices=Vec::new();while let Some(n)=engine.poll(){final_notices.push(n);}
   // Outstanding not-yet-accepted requests are dropped on the worker, never callback.
   let mut pending_responses=Vec::new();while let Some(r)=rq.pop(){pending_responses.push(r);}
   cq.reject_pending(&mut pending_responses);
   WorkerSummary{failure,final_notices,pending_responses,consumed_frames:producer.shared.presented.load(Ordering::Acquire),retired_frames:producer.retired(),discarded_frames:producer.shared.discarded.load(Ordering::Acquire),rendered_frames:stats.rendered_frames}
  }).map_err(|e|Error::Codec(e.to_string()))?;
  Ok((Self{commands,responses,stop,join:Some(join),health},endpoint))
 }
 /// Ok means queued under the admission fence, not that playback was admitted.
 /// Even pre-Ready requests get one reply or final rejection on reported failure.
 pub fn submit(&self,command:Command)->Result<(),Command>{self.commands.submit(command)}
 pub fn poll(&self)->Option<Response>{self.responses.pop()}
 pub fn health(&self)->Health{self.health.clone()}
 /// Explicit transport flush, not source Stop. Invalidates queued old-generation
 /// blocks without source replay; callback returns them for owner retirement.
 pub fn flush(&self)->Result<u64,Error>{
  if self.health.closed()||self.health.failed(){return Err(Error::Input("flush after output failure/close"));}
  let generation=self.health.shared.output_generation.try_update(Ordering::SeqCst,Ordering::SeqCst,|x|x.checked_add(1)).map(|v|v+1).map_err(|_|Error::Input("output generation exhausted"))?;
  // Owner-side fence only. An in-flight copy finishes before this returns;
  // callbacks beginning afterwards reject every old-generation block.
  while self.health.shared.inflight.load(Ordering::SeqCst)!=0{thread::yield_now();}
  Ok(generation)
 }
 pub fn close(mut self,quiesced:Quiesced)->Result<WorkerSummary,Error>{
  if !Arc::ptr_eq(&self.health.shared,&quiesced.endpoint.shared){return Err(Error::Input("wrong endpoint incarnation"));}
  self.stop.store(true,Ordering::Release);
  let summary=self.join.take().unwrap().join().map_err(|_|Error::Input("DSP worker panic"))?;
  drop(quiesced);Ok(summary)
 }
}
impl Drop for Worker{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(j)=self.join.take(){let _=j.join();}}}
#[cfg(test)]mod tests{
 use super::*;
 fn commit(b:&mut Block,end:u64){b.end=end;b.commit=Some(super::super::BlockCommit{frame:Frame{session:1,publication:1,tick:1,actor_generation:1,frame_hash:[1;32]},first_frame:end-128,end_frame:end,authority_count:0,advanced_source_frames:0});}
 #[test]fn callback_copy_channels_cursors_and_no_allocations(){
  for channels in [2,6,8]{let(p,mut e,h)=blocks(128,channels,3).unwrap();let mut b=p.shared.free.pop().unwrap();commit(&mut b,128);for(i,x)in b.samples.iter_mut().enumerate(){*x=(i%channels)as f32;}assert!(p.shared.ready.push(b).is_ok());
   let mut out=vec![0.0;channels*128];let allocation=crate::alloc_probe::measure(||e.fill(&mut out));assert_eq!(allocation,(0,0));assert_eq!(h.consumed(),128);assert_eq!(h.retired(),128);assert_eq!(h.underruns(),0);assert_eq!(out[channels-1],(channels-1)as f32);assert_eq!(p.shared.free.len(),3);
  }
 }
 #[test]fn late_failure_sticky_after_queue_drained_and_close(){let(mut p,mut e,h)=blocks(128,2,2).unwrap();e.fill(&mut[0.0;2]);assert_eq!(h.underruns(),1);e.failure();p.close();assert!(h.failed());assert!(h.check().is_err());let q=e.quiesce();drop(q);assert!(h.failed());}
 #[test]fn committed_range_survives_later_source_revocation(){
  let(p,mut e,h)=blocks(128,2,2).unwrap();let a=Arc::new(crate::voice::Authority::default());
  let mut b=p.shared.free.pop().unwrap();{let _gate=a.lock_commit().unwrap();assert!(a.current(1));commit(&mut b,128);b.samples.fill(0.25);}a.revoke();assert!(!a.current(1));assert!(p.shared.ready.push(b).is_ok());
  let mut out=[0.0;256];let counts=crate::alloc_probe::measure(||e.fill(&mut out));assert_eq!(counts,(0,0));assert!(out.iter().all(|x|*x==0.25));assert!(!h.failed());assert_eq!(h.consumed(),128);
 }
 #[test]fn output_generation_flush_is_distinct_from_source_revoke(){
  let(p,mut e,h)=blocks(128,2,3).unwrap();for end in [128,256]{let mut b=p.shared.free.pop().unwrap();commit(&mut b,end);b.samples.fill(0.25);b.output_generation=if end==128{1}else{2};assert!(p.shared.ready.push(b).is_ok());}
  p.shared.output_generation.store(2,Ordering::SeqCst);let mut out=[0.0;256];let counts=crate::alloc_probe::measure(||e.fill(&mut out));assert_eq!(counts,(0,0));assert!(out.iter().all(|x|*x==0.25));assert_eq!(h.discarded(),128);assert_eq!(h.retired(),256);assert_eq!(h.consumed(),128);assert!(!h.failed());
 }
 #[test]fn missing_commit_never_plays(){let(p,mut e,h)=blocks(128,2,2).unwrap();let mut b=p.shared.free.pop().unwrap();b.end=128;b.samples.fill(1.0);assert!(p.shared.ready.push(b).is_ok());let mut out=[0.0;256];e.fill(&mut out);assert!(h.failed());assert!(out.iter().all(|x|*x==0.0));}
 #[test]fn partial_and_spanning_blocks_preserve_named_order(){let(p,mut e,h)=blocks(128,6,3).unwrap();for end in [128,256]{let mut b=p.shared.free.pop().unwrap();commit(&mut b,end);b.samples.fill(end as f32);assert!(p.shared.ready.push(b).is_ok());}e.fill(&mut[0.0;6*17]);assert_eq!(h.consumed(),17);let mut out=vec![0.0;6*239];e.fill(&mut out);assert_eq!(h.consumed(),256);assert_eq!(out[0],128.0);assert_eq!(out[out.len()-1],256.0);assert_eq!(h.underruns(),0);}
 #[test]fn revoke_cannot_finish_inside_atomic_source_commit(){
  let a=Arc::new(crate::voice::Authority::default());let gate=a.lock_commit().unwrap();let other=a.clone();
  let (started_tx,started_rx)=std::sync::mpsc::channel::<()>();
  let (done_tx,done_rx)=std::sync::mpsc::channel();
  let thread=std::thread::spawn(move||{started_tx.send(()).unwrap();other.revoke();done_tx.send(()).unwrap();});
  started_rx.recv().unwrap();assert!(done_rx.try_recv().is_err());assert!(a.current(1));drop(gate);
  done_rx.recv_timeout(Duration::from_secs(5)).unwrap();thread.join().unwrap();assert!(!a.current(1));
 }
 #[test]fn committed_pcm_last_drop_is_off_callback_even_after_flush(){
  let(mut p,mut e,h)=blocks(128,2,2).unwrap();
  let clip=crate::prepare::Clip::prepare(crate::decode::Pcm::fixture(vec![0.25;256]),100,crate::prepare::PitchPolicy::ExactRateOnly).unwrap();
  let weak=Arc::downgrade(&clip);let mut b=p.shared.free.pop().unwrap();commit(&mut b,128);b.leases.push(clip);assert!(p.shared.ready.push(b).is_ok());p.shared.produced.store(128,Ordering::Release);
  e.fill(&mut[0.0;34]);assert_eq!(h.consumed(),17);p.shared.output_generation.store(2,Ordering::SeqCst);
  assert_eq!(crate::alloc_probe::measure(||e.fill(&mut[0.0;256])),(0,0));assert_eq!(h.discarded(),111);assert_eq!(h.retired(),128);assert!(weak.upgrade().is_some());
  let q=e.quiesce();p.close();assert!(weak.upgrade().is_none());drop(q);assert_eq!(h.consumed()+h.discarded(),128);
 }
 #[test]fn close_explicitly_discards_partial_and_queued_commits(){
  let(mut p,mut e,h)=blocks(128,2,3).unwrap();for end in [128,256]{let mut b=p.shared.free.pop().unwrap();commit(&mut b,end);assert!(p.shared.ready.push(b).is_ok());}
  p.shared.produced.store(256,Ordering::Release);e.fill(&mut[0.0;34]);let q=e.quiesce();p.close();drop(q);
  assert_eq!(h.consumed(),17);assert_eq!(h.discarded(),239);assert_eq!(h.retired(),256);assert!(h.closed());assert!(!h.failed());
 }
 #[test]fn command_admission_and_shutdown_drain_are_atomic_at_old_race_window(){
  use std::sync::Barrier;
  let port=Arc::new(CommandPort::new());let checked=Arc::new(Barrier::new(2));let permit=Arc::new(Barrier::new(2));
  let p=port.clone();let c=checked.clone();let go=permit.clone();
  let submitter=thread::spawn(move||p.submit_checked(Command::Run{ticket:17},||{c.wait();go.wait();}).is_ok());
  checked.wait();assert!(port.open.try_lock().is_err()); // Exact check-before-push point still owns the fence.
  let attempted=Arc::new(Barrier::new(2));let started=attempted.clone();let p=port.clone();
  let closer=thread::spawn(move||{started.wait();p.close();let mut replies=Vec::new();p.reject_pending(&mut replies);replies});
  attempted.wait();permit.wait();assert!(submitter.join().unwrap());let replies=closer.join().unwrap();
  assert!(matches!(replies.as_slice(),[Response::Rejected{ticket:17}]));
  assert!(matches!(port.submit(Command::Run{ticket:18}),Err(Command::Run{ticket:18})));
  let mut again=Vec::new();port.reject_pending(&mut again);assert!(again.is_empty());
 }
 #[test]fn initialization_failure_rejects_pre_ready_start_once_and_releases_pcm_on_worker(){
  let port=Arc::new(CommandPort::new());
  let clip=crate::prepare::Clip::prepare(crate::decode::Pcm::fixture(vec![0.25;256]),100,crate::prepare::PitchPolicy::ExactRateOnly).unwrap();let weak=Arc::downgrade(&clip);
  let request=Request{clip,member:super::super::Member{id:1,generation:1,guard:crate::voice::Guard{authority:Arc::new(crate::voice::Authority::default()),generation:1}},frame:Frame{session:1,publication:1,tick:1,actor_generation:1,frame_hash:[1;32]},source_gain:1.0,gain_provenance:"synthetic queue-only fixture".into(),spatial_gain:1.0,spatial_provenance:"synthetic queue-only fixture".into(),priority:0,route:SourceRoute::Points{directions:[[0.0,0.0,-1.0];2]}};
  assert!(port.submit(Command::Start{ticket:21,request}).is_ok());assert!(port.submit(Command::Run{ticket:22}).is_ok());assert!(weak.upgrade().is_some());
  // Exact startup-error closure/drain path, without constructing/loading DSP.
  let p=port.clone();let (replies,release_thread)=thread::spawn(move||{p.close();let mut replies=Vec::new();p.reject_pending(&mut replies);(replies,thread::current().id())}).join().unwrap();
  assert_ne!(release_thread,thread::current().id());assert!(weak.upgrade().is_none());
  assert!(matches!(replies.as_slice(),[Response::Rejected{ticket:21},Response::Rejected{ticket:22}]));assert!(port.submit(Command::Run{ticket:23}).is_err());
 }
 #[test]fn queued_atomic_frame_gets_one_shutdown_rejection_without_publication(){
  let port=CommandPort::new();let old=Frame{session:1,publication:1,tick:1,actor_generation:1,frame_hash:[1;32]};
  let batch=super::super::FrameBatch::new(old,Frame{publication:2,tick:2,..old},Vec::new()).unwrap();
  assert!(port.submit(Command::PublishFrame{ticket:99,batch}).is_ok());port.close();
  let mut replies=Vec::new();port.reject_pending(&mut replies);assert!(matches!(replies.as_slice(),[Response::Rejected{ticket:99}]));
  let mut again=Vec::new();port.reject_pending(&mut again);assert!(again.is_empty());
 }
 #[test]fn full_command_queue_rejects_to_caller_and_final_drain_accounts_only_accepts(){
  let port=CommandPort::new();for ticket in 0..512{assert!(port.submit(Command::Run{ticket}).is_ok());}
  assert!(matches!(port.submit(Command::Run{ticket:512}),Err(Command::Run{ticket:512})));
  port.close();let mut replies=Vec::new();port.reject_pending(&mut replies);assert_eq!(replies.len(),512);
  for (i,r)in replies.iter().enumerate(){assert!(matches!(r,Response::Rejected{ticket} if *ticket==i as u64));}
  assert!(port.queue.is_empty());
 }
}
