use super::{Dsp,Channel,direction};
use crate::{prepare::Clip,voice::{Guard,Authority},Error};
use std::sync::{Arc,atomic::{AtomicU64,Ordering}};
#[path="frame_batch.rs"]
mod frame_batch;
pub use frame_batch::{FrameBatch,FrameUpdate,FrameAction};
static INCARNATION:AtomicU64=AtomicU64::new(1);
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize)]
pub struct Frame {pub session:u64,pub publication:u64,pub tick:u64,pub actor_generation:u64,pub frame_hash:[u8;32]}
impl Frame{fn valid(self)->bool{self.session!=0&&self.publication!=0&&self.actor_generation!=0&&self.frame_hash!=[0;32]}}
#[derive(Clone)] pub struct Member {pub id:u64,pub generation:u64,pub guard:Guard}
impl Member {fn live(&self)->bool{self.id!=0&&self.generation!=0&&self.guard.authority.current(self.guard.generation)}}
#[derive(Clone,Copy,Debug,PartialEq)]
pub enum SourceRoute {
 /// Every original mono/stereo channel stays independent. Directions are explicit
 /// host/source policy; never automatically average stereo to one point.
 Points{directions:[[f32;3];2]},
 /// Authored mono/stereo bed into exact named channels; no implicit fold.
 Bed{channels:[Option<Channel>;2]},
}
impl SourceRoute {
 fn validate(self,n:usize)->Result<Self,Error>{
  if !(1..=2).contains(&n){return Err(Error::Input("prepared clip channel bound"));}
  match self{
   Self::Points{mut directions}=>{for d in &mut directions[..n]{*d=direction(*d)?;}Ok(Self::Points{directions})},
   Self::Bed{channels}=>{if channels[..n].iter().any(Option::is_none)||n==2&&channels[0]==channels[1]{return Err(Error::Input("explicit distinct authored bed labels"));}Ok(self)}
  }
 }
}
pub struct Request {pub clip:Arc<Clip>,pub member:Member,pub frame:Frame,pub source_gain:f32,pub gain_provenance:String,pub spatial_gain:f32,pub spatial_provenance:String,pub priority:i32,pub route:SourceRoute}
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize)]
pub struct VoiceKey {pub incarnation:u64,pub serial:u64}
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize)]
pub enum NoticeKind {Started,Natural,Stopped,Revoked,Closed}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub struct Notice {pub voice:VoiceKey,pub kind:NoticeKind,pub source_cursor:usize,pub output_frame:u64}
struct Voice {
 key:VoiceKey,request:Request,cursor:usize,started_pending:bool,started:bool,started_at:u64,
 terminal:Option<NoticeKind>,retire_at:Option<u64>,precise:[Option<usize>;2],physical:bool,
}
#[derive(Clone,Copy,Debug,Default,serde::Serialize)]
pub struct Stats{pub logical:usize,pub physical:usize,pub virtualized:usize,pub precise_channels:usize,pub rendered_frames:u64,pub consumed_frames:u64}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub struct BlockCommit {pub frame:Frame,pub first_frame:u64,pub end_frame:u64,pub authority_count:usize,pub advanced_source_frames:usize}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub struct VoiceState {pub cursor:usize,pub physical:bool,pub precise_channels:usize,pub terminal:Option<NoticeKind>}
/// A bounded logical-voice owner. Render and SDK resources stay on this owner;
/// original source/clip Arcs stay alive through explicit consumed-frame ACK.
pub struct Engine {
 dsp:Dsp,slots:Vec<Option<Voice>>,rank:Vec<usize>,physical_budget:usize,host_master:f32,
 precise_owner:Vec<Option<VoiceKey>>,input:Vec<f32>,frame:Frame,incarnation:u64,serial:u64,
 rendered:u64,consumed:u64,closed:bool,stats:Stats,
 commit_authorities:Vec<Arc<Authority>>,last_commit:Option<BlockCommit>,
}
impl Engine {
 pub fn new(dsp:Dsp,frame:Frame,physical_budget:usize,host_master:f32)->Result<Self,Error>{
  let c=dsp.config();if !frame.valid()||physical_budget>c.logical_capacity||!host_master.is_finite()||!(0.0..=16.0).contains(&host_master){return Err(Error::Input("explicit frame/budget/master"));}
  let incarnation=INCARNATION.try_update(Ordering::Relaxed,Ordering::Relaxed,|v|v.checked_add(1)).map_err(|_|Error::Input("incarnation exhausted"))?;
  Ok(Self{slots:(0..c.logical_capacity).map(|_|None).collect(),rank:Vec::with_capacity(c.logical_capacity),precise_owner:vec![None;c.precise()],input:vec![0.0;c.block_frames],dsp,physical_budget,host_master,frame,incarnation,serial:0,rendered:0,consumed:0,closed:false,stats:Stats::default(),commit_authorities:Vec::with_capacity(c.logical_capacity),last_commit:None})
 }
 pub fn config(&self)->super::DspConfig{self.dsp.config()}
 pub fn frame(&self)->Frame{self.frame}
 pub fn publish(&mut self,next:Frame)->Result<(),Error>{
  if self.closed||!next.valid()||next.publication<=self.frame.publication||next.tick<self.frame.tick{return Err(Error::Input("stale/closed frame publication"));}
  if next.session!=self.frame.session||next.actor_generation!=self.frame.actor_generation||next.frame_hash!=self.frame.frame_hash{
   for v in self.slots.iter_mut().flatten(){if v.terminal.is_none(){v.terminal=Some(NoticeKind::Revoked);v.retire_at=None;}}
  }
  self.frame=next;Ok(())
 }
 /// Complete, validated, one-owner frame transaction; never renders between updates.
 pub fn publish_atomic(&mut self,batch:&FrameBatch)->Result<(),Error>{
  frame_batch::apply(&mut self.frame,self.closed,&mut self.slots,batch)
 }
 /// Worker legacy publication is safe only when no nonterminal voice needs refresh.
 /// Direct publish remains a low-level synchronous API with an explicit ordering duty.
 pub(crate) fn publish_idle(&mut self,next:Frame)->Result<(),Error>{
  frame_batch::publish_idle(&mut self.frame,self.closed,&self.slots,next)
 }
 pub fn start(&mut self,mut request:Request)->Result<VoiceKey,Error>{
  if self.closed||request.frame!=self.frame||!request.member.live(){return Err(Error::Input("start authority stale"));}
  if request.clip.rate()!=self.config().rate||!request.source_gain.is_finite()||!(0.0..=16.0).contains(&request.source_gain)||request.gain_provenance.is_empty()||request.gain_provenance.len()>1024||!request.spatial_gain.is_finite()||!(0.0..=1.0).contains(&request.spatial_gain)||request.spatial_provenance.is_empty()||request.spatial_provenance.len()>1024{return Err(Error::Input("explicit source gain/rate/provenance"));}
  request.route=request.route.validate(request.clip.channels())?;
  if let SourceRoute::Bed{channels}=request.route{for ch in channels.iter().take(request.clip.channels()).flatten(){if !self.config().bed().channels().contains(ch){return Err(Error::Input("authored label not in output bed"));}}}
  let i=self.slots.iter().position(Option::is_none).ok_or(Error::Input("logical capacity; terminal must be drained"))?;
  self.serial=self.serial.checked_add(1).ok_or(Error::Input("voice serial exhausted"))?;
  let key=VoiceKey{incarnation:self.incarnation,serial:self.serial};
  for c in 0..request.clip.channels(){self.dsp.reset_channel(i*2+c);}
  self.slots[i]=Some(Voice{key,request,cursor:0,started_pending:false,started:false,started_at:0,terminal:None,retire_at:None,precise:[None;2],physical:false});Ok(key)
 }
 pub fn position(&mut self,key:VoiceKey,frame:Frame,route:SourceRoute)->Result<(),Error>{
  if self.closed||frame!=self.frame{return Err(Error::Input("position frame stale"));}
  let v=self.slots.iter_mut().flatten().find(|v|v.key==key).ok_or(Error::Input("unknown voice"))?;
  if v.terminal.is_some()||!v.request.member.live(){return Err(Error::Input("position after terminal/revocation"));}
  let route=route.validate(v.request.clip.channels())?;
  match (v.request.route,route){(SourceRoute::Points{..},SourceRoute::Points{..})=>{},(SourceRoute::Bed{channels:a},SourceRoute::Bed{channels:b}) if a==b=>{},_=>return Err(Error::Input("position cannot change source routing semantics"))}
  v.request.frame=frame;v.request.route=route;Ok(())
 }
 pub fn stop(&mut self,key:VoiceKey)->Result<(),Error>{
  let v=self.slots.iter_mut().flatten().find(|v|v.key==key).ok_or(Error::Input("unknown voice"))?;
  if v.terminal.is_none(){v.terminal=Some(NoticeKind::Stopped);}Ok(())
 }
 /// Explicit host priority policy, not recovered game selection or admission.
 pub fn priority(&mut self,key:VoiceKey,frame:Frame,priority:i32)->Result<(),Error>{
  if self.closed||frame!=self.frame{return Err(Error::Input("priority frame stale"));}
  let v=self.slots.iter_mut().flatten().find(|v|v.key==key).ok_or(Error::Input("unknown voice"))?;
  if v.terminal.is_some()||!v.request.member.live(){return Err(Error::Input("priority after terminal/revocation"));}
  v.request.priority=priority;Ok(())
 }
 pub fn voice_state(&self,key:VoiceKey)->Option<VoiceState>{self.slots.iter().flatten().find(|v|v.key==key).map(|v|VoiceState{cursor:v.cursor,physical:v.physical,precise_channels:v.precise.iter().flatten().count(),terminal:v.terminal})}
 /// ACK the monotonically retired range: consumed, saved offline, or explicitly
 /// discarded after output-generation flush/quiescence. Never call it played.
 pub fn acknowledge(&mut self,frames:u64)->Result<(),Error>{
  if frames<self.consumed||frames>self.rendered{return Err(Error::Input("invalid consumed cursor"));}self.consumed=frames;Ok(())
 }
 pub fn poll(&mut self)->Option<Notice>{
  for i in 0..self.slots.len(){
   let Some(v)=self.slots[i].as_mut() else{continue};
   if v.started_pending{v.started_pending=false;return Some(Notice{voice:v.key,kind:NoticeKind::Started,source_cursor:0,output_frame:v.started_at});}
   if let(Some(kind),Some(at))=(v.terminal,v.retire_at){if self.consumed>=at{
    let notice=Notice{voice:v.key,kind,source_cursor:v.cursor,output_frame:at};
    for p in v.precise.iter().flatten(){self.precise_owner[*p]=None;self.dsp.reset_precise(*p);}
    self.slots[i]=None;return Some(notice);
   }}
  }
  None
 }
 pub fn stats(&self)->Stats{Stats{rendered_frames:self.rendered,consumed_frames:self.consumed,..self.stats}}
 pub fn pending(&self)->usize{self.slots.iter().flatten().count()}
 pub(crate) fn capture_leases(&self,leases:&mut Vec<Arc<Clip>>){
  leases.clear();
  for v in self.slots.iter().flatten(){if v.started{leases.push(v.request.clip.clone());}}
 }
 pub fn last_commit(&self)->Option<BlockCommit>{self.last_commit}

 pub fn render(&mut self,out:&mut [f32])->Result<(),Error>{
  if self.closed{return Err(Error::Input("engine closed"));}
  let c=self.config();if out.len()!=c.block_frames*c.output_channels(){return Err(Error::Input("render block size"));}
  self.last_commit=None;
  // All participating source authorities are locked in deterministic address
  // order, deduplicated (recursive RwLock reads can deadlock behind a writer).
  // Control advance/revoke takes only one dedicated write gate, no user work.
  // These locks never reach the output callback or world/file APIs.
  self.commit_authorities.clear();
  for v in self.slots.iter().flatten(){if v.terminal.is_none(){self.commit_authorities.push(v.request.member.guard.authority.clone());}}
  self.commit_authorities.sort_unstable_by_key(Arc::as_ptr);
  self.commit_authorities.dedup_by(|a,b|Arc::ptr_eq(a,b));
  let mut gates:[Option<std::sync::RwLockReadGuard<'_,()>>;256]=std::array::from_fn(|_|None);
  for(i,a)in self.commit_authorities.iter().enumerate(){gates[i]=Some(a.lock_commit().map_err(|_|Error::Input("source commit gate poisoned"))?);}
  let first_frame=self.rendered;
  self.rank.clear();
  for(i,v)in self.slots.iter_mut().enumerate(){if let Some(v)=v{
   v.physical=false;
   if v.terminal.is_none()&&(!v.request.member.live()||v.request.frame!=self.frame){v.terminal=Some(NoticeKind::Revoked);}
   if v.terminal.is_none(){self.rank.push(i);}
  }}
  let slots=&self.slots;self.rank.sort_unstable_by(|a,b|{let a=slots[*a].as_ref().unwrap();let b=slots[*b].as_ref().unwrap();b.request.priority.cmp(&a.request.priority).then(a.key.serial.cmp(&b.key.serial))});
  for i in self.rank.iter().take(self.physical_budget){self.slots[*i].as_mut().unwrap().physical=true;}
  // Precise leases persist until the voice's DSP tail/consumed terminal. Priority
  // assigns free slots; no preemption discards a filter history mid-voice.
  for i in &self.rank {let v=self.slots[*i].as_mut().unwrap();if v.physical&&matches!(v.request.route,SourceRoute::Points{..}){
   for ch in 0..v.request.clip.channels(){if v.precise[ch].is_none(){if let Some(p)=self.precise_owner.iter().position(Option::is_none){self.precise_owner[p]=Some(v.key);v.precise[ch]=Some(p);self.dsp.reset_precise(p);}}}
  }}
  self.dsp.begin();self.stats=Stats::default();let mut advanced_source_frames=0usize;
  for(i,v)in self.slots.iter_mut().enumerate(){let Some(v)=v else{continue};self.stats.logical+=1;
   if v.terminal.is_some(){for p in v.precise.iter().flatten(){self.dsp.precise_tail(*p)?;}continue;}
   // Revalidate immediately before first source frame; queued metadata cannot start.
   if !v.request.member.live(){v.terminal=Some(NoticeKind::Revoked);continue;}
   if !v.started{v.started=true;v.started_pending=true;v.started_at=self.rendered;}
   let chs=v.request.clip.channels();let remaining=v.request.clip.frames()-v.cursor;let frames=remaining.min(c.block_frames);
   if v.physical{self.stats.physical+=1;}else{self.stats.virtualized+=1;}
   for ch in 0..chs{
    self.input.fill(0.0);
    if v.physical{for f in 0..frames{self.input[f]=v.request.clip.samples()[(v.cursor+f)*chs+ch]*v.request.source_gain*v.request.spatial_gain*self.host_master;}}
    match v.request.route{
     SourceRoute::Points{directions}=>{if v.physical||v.precise[ch].is_some(){self.dsp.point(i*2+ch,v.precise[ch],&mut self.input,directions[ch])?;}},
     SourceRoute::Bed{channels}=>{if v.physical{self.dsp.bed_channel(&self.input,channels[ch].unwrap())?;}}
    }
   }
   v.cursor+=frames;advanced_source_frames+=frames;if v.cursor==v.request.clip.frames(){v.terminal=Some(NoticeKind::Natural);}
  }
  self.dsp.finish(out)?;self.rendered=self.rendered.checked_add(c.block_frames as u64).ok_or(Error::Input("output clock overflow"))?;
  let tail=self.dsp.tail_bound()? as u64;
  for v in self.slots.iter_mut().flatten(){if v.terminal.is_some()&&v.retire_at.is_none(){v.retire_at=Some(self.rendered.checked_add(tail).ok_or(Error::Input("tail clock overflow"))?);}}
  self.stats.precise_channels=self.precise_owner.iter().flatten().count();
  // Final block-commit linearization: source validity stayed stable under the
  // gates and all original PCM is strongly owned. Later source revocation does
  // not revoke this accepted finite range; it prevents the next source read.
  self.last_commit=Some(BlockCommit{frame:self.frame,first_frame,end_frame:self.rendered,authority_count:self.commit_authorities.len(),advanced_source_frames});
  drop(gates);Ok(())
 }
 /// Must follow output quiescence. Discarding unconsumed blocks is explicit here;
 /// notices remain terminal-specific and sticky output health lives separately.
 pub fn close_after_output_quiesced(&mut self){
  self.closed=true;self.consumed=self.rendered;
  for v in self.slots.iter_mut().flatten(){if v.terminal.is_none(){v.terminal=Some(NoticeKind::Closed);}v.retire_at=Some(self.rendered);}
 }
}
