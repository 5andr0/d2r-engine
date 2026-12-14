//! Explicit CPU/SDK qualification. No CPAL host, device, stream or playback.
#[cfg(not(all(feature="steam-audio",not(target_arch="wasm32"))))]
fn main(){eprintln!("requires native --features steam-audio");std::process::exit(2);}
#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
fn main(){if let Err(e)=proof::run(){eprintln!("{e}");std::process::exit(1);}}

#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
mod proof {
 use d2r_audio::{decode,prepare::{Clip,PitchPolicy},steam::{*,transport},voice::{Authority,Guard}};
 use serde_json::{Value,json};
 use sha2::{Digest,Sha256};
 use std::{path::PathBuf,sync::Arc,time::Instant};
 type Result<T> = std::result::Result<T,Box<dyn std::error::Error>>;
 #[derive(serde::Deserialize)]
 struct Config {
  library:PathBuf,library_sha256:String,native_abi:PathBuf,source:PathBuf,source_sha256:String,
  source_gain:f32,source_gain_provenance:String,spatial_gain:f32,spatial_gain_provenance:String,
  host_master:f32,pitch:u32,block_frames:usize,wall_limit_seconds:u64,
  kind:String,mode:String,voices:usize,physical_budget:usize,precise_channels:usize,
  warm_cohorts:usize,measured_cohorts:usize,
 }
 struct Proof {cfg:Config,abi:Value,clip:Arc<Clip>,begin:Instant}
 fn frame()->Frame{Frame{session:21,publication:1,tick:1,actor_generation:1,frame_hash:[21;32]}}
 fn route(angle:f32)->SourceRoute{SourceRoute::Points{directions:[[angle.sin(),0.0,-angle.cos()],[(angle+0.12).sin(),0.0,-(angle+0.12).cos()]]}}
 impl Proof {
  fn limit(&self)->Result<()>{if self.begin.elapsed().as_secs()>self.cfg.wall_limit_seconds{Err("cooperative deadline exceeded; parent bound required for vendor calls".into())}else{Ok(())}}
  fn mode(&self)->Result<OutputMode>{Ok(match self.cfg.mode.as_str(){"5.1"=>OutputMode::Speakers(Layout::Surround51Back),"7.1"=>OutputMode::Speakers(Layout::Surround71),"headphones"=>OutputMode::Headphones{bed:Layout::Surround71,precise_channels:self.cfg.precise_channels},_=>return Err("explicit qualification mode".into())})}
  fn config(&self,mode:OutputMode)->DspConfig{DspConfig{rate:self.clip.rate(),block_frames:self.cfg.block_frames,logical_capacity:256,mode}}
  fn engine(&self,mode:OutputMode,budget:usize)->Result<Engine>{self.limit()?;Ok(Engine::new(Dsp::open(&self.cfg.library,&self.cfg.library_sha256,&self.abi,self.config(mode))?,frame(),budget,self.cfg.host_master)?)}
  fn request(&self,id:u64,authority:Arc<Authority>,priority:i32,angle:f32)->Request{
   Request{clip:self.clip.clone(),member:Member{id,generation:1,guard:Guard{authority,generation:1}},frame:frame(),source_gain:self.cfg.source_gain,gain_provenance:self.cfg.source_gain_provenance.clone(),spatial_gain:self.cfg.spatial_gain,spatial_provenance:self.cfg.spatial_gain_provenance.clone(),priority,route:route(angle)}
  }
  fn block(&self,e:&mut Engine,out:&mut[f32],notices:&mut Vec<Notice>)->Result<()>{self.limit()?;e.render(out)?;e.acknowledge(e.stats().rendered_frames)?;while let Some(n)=e.poll(){notices.push(n);}Ok(())}
  fn finish(&self,e:&mut Engine,out:&mut[f32],notices:&mut Vec<Notice>)->Result<()>{while e.pending()>0{self.block(e,out,notices)?;}Ok(())}
 }
 fn count(notes:&[Notice],key:VoiceKey,kind:NoticeKind)->usize{notes.iter().filter(|n|n.voice==key&&n.kind==kind).count()}
 fn cursor(notes:&[Notice],key:VoiceKey,kind:NoticeKind)->usize{notes.iter().find(|n|n.voice==key&&n.kind==kind).unwrap().source_cursor}

 fn lifecycle(p:&Proof)->Result<Value>{
  let n=p.cfg.block_frames;let speakers=OutputMode::Speakers(Layout::Surround71);let mut checks=Vec::<&str>::new();let mut all_notes=Vec::new();
  // Two genuine source voices. Revoke A after committing block0, while B must
  // match a separate B-only engine exactly in every subsequent source frame.
  let a=Arc::new(Authority::default());let b=Arc::new(Authority::default());
  let mut mixed=p.engine(speakers,2)?;let mut reference=p.engine(speakers,1)?;
  let ka=mixed.start(p.request(1,a.clone(),2,-1.0))?;let kb=mixed.start(p.request(2,b.clone(),1,1.0))?;
  let kr=reference.start(p.request(2,b.clone(),1,1.0))?;
  let(mut producer,mut endpoint,health)=transport::blocks(n,8,4)?;
  let mut bus=vec![0.0;n*8];let mut oracle=bus.clone();let mut notes=Vec::new();let mut refnotes=Vec::new();
  assert!(producer.pump(&mut mixed)?);let committed=mixed.last_commit().unwrap();assert_eq!(committed.advanced_source_frames,n*2);
  reference.render(&mut oracle)?;reference.acknowledge(reference.stats().rendered_frames)?;while let Some(x)=reference.poll(){refnotes.push(x);}
  a.revoke();endpoint.fill(&mut bus);health.check()?;assert_eq!(health.consumed(),n as u64);mixed.acknowledge(producer.retired())?;
  while let Some(x)=mixed.poll(){notes.push(x);}
  let mut equal_blocks=0;
  while mixed.pending()>0{
   p.limit()?;assert!(producer.pump(&mut mixed)?);endpoint.fill(&mut bus);health.check()?;
   mixed.acknowledge(producer.retired())?;while let Some(x)=mixed.poll(){notes.push(x);}
   p.block(&mut reference,&mut oracle,&mut refnotes)?;
   assert!(bus.iter().zip(&oracle).all(|(x,y)|x.to_bits()==y.to_bits()));equal_blocks+=1;
  }
  assert_eq!(count(&notes,ka,NoticeKind::Started),1);assert_eq!(count(&notes,ka,NoticeKind::Revoked),1);assert_eq!(cursor(&notes,ka,NoticeKind::Revoked),n);
  assert_eq!(count(&notes,kb,NoticeKind::Natural),1);assert_eq!(cursor(&notes,kb,NoticeKind::Natural),p.clip.frames());assert_eq!(count(&refnotes,kr,NoticeKind::Natural),1);assert!(!health.failed());
  let presented=health.consumed();let retired=health.retired();drop(endpoint.quiesce());drop(producer);drop(health);mixed.close_after_output_quiesced();reference.close_after_output_quiesced();drop(mixed);drop(reference);
  checks.push("A post-commit revoke preserves committed range; B subsequent PCM/cursor bit-identical to B-only oracle");all_notes.extend(notes);

  // Pending revoke never starts, stale tick is rejected, cancellation does not
  // grant a replacement authority or change the source selection.
  let mut e=p.engine(speakers,2)?;let invalid=Arc::new(Authority::default());let k=e.start(p.request(3,invalid.clone(),0,0.0))?;invalid.revoke();
  let mut notes=Vec::new();p.block(&mut e,&mut bus,&mut notes)?;assert_eq!(count(&notes,k,NoticeKind::Started),0);assert_eq!(count(&notes,k,NoticeKind::Revoked),1);assert_eq!(cursor(&notes,k,NoticeKind::Revoked),0);assert!(bus.iter().all(|x|*x==0.0));
  assert!(e.start(p.request(3,invalid,0,0.0)).is_err());checks.push("revoked queued voice never starts and stale source cannot be reused");all_notes.extend(notes);
  let live=Arc::new(Authority::default());let k=e.start(p.request(4,live.clone(),0,-1.0))?;let mut notes=Vec::new();p.block(&mut e,&mut bus,&mut notes)?;
  let before=e.voice_state(k).unwrap().cursor;let next=Frame{publication:2,tick:2,..frame()};e.publish(next)?;
  assert!(e.position(k,frame(),route(1.0)).is_err());e.position(k,next,route(1.0))?;e.priority(k,next,99)?;
  p.block(&mut e,&mut bus,&mut notes)?;assert_eq!(e.voice_state(k).unwrap().cursor,before+n);assert_eq!(count(&notes,k,NoticeKind::Started),1);
  e.stop(k)?;e.stop(k)?;assert!(e.position(k,next,route(0.0)).is_err());p.finish(&mut e,&mut bus,&mut notes)?;assert_eq!(count(&notes,k,NoticeKind::Stopped),1);assert_eq!(cursor(&notes,k,NoticeKind::Stopped),before+n);assert!(e.stop(k).is_err());
  checks.push("real direction change plus stale-frame rejection preserves cursor; duplicate stop yields one terminal");all_notes.extend(notes);e.close_after_output_quiesced();drop(e);
  let mut e=p.engine(speakers,1)?;let k=e.start(p.request(11,Arc::new(Authority::default()),0,0.0))?;let changed=Frame{publication:2,tick:2,actor_generation:2,..frame()};e.publish(changed)?;
  assert!(e.start(p.request(12,Arc::new(Authority::default()),0,0.0)).is_err());let mut notes=Vec::new();p.finish(&mut e,&mut bus,&mut notes)?;
  assert_eq!(count(&notes,k,NoticeKind::Started),0);assert_eq!(count(&notes,k,NoticeKind::Revoked),1);assert_eq!(cursor(&notes,k,NoticeKind::Revoked),0);checks.push("actor-generation replacement revokes pending voice without new source authority");all_notes.extend(notes);drop(e);
  let mut e=p.engine(speakers,1)?;let k=e.start(p.request(13,Arc::new(Authority::default()),0,0.0))?;e.stop(k)?;let mut notes=Vec::new();p.finish(&mut e,&mut bus,&mut notes)?;assert_eq!(count(&notes,k,NoticeKind::Started),0);assert_eq!(count(&notes,k,NoticeKind::Stopped),1);assert_eq!(cursor(&notes,k,NoticeKind::Stopped),0);checks.push("pending explicit stop produces no Started or source read");all_notes.extend(notes);drop(e);

  // Stable priority reranking changes physical work but never rewinds a virtual
  // source. This is an explicit host policy, not source-event selection.
  let mut e=p.engine(speakers,1)?;let a=Arc::new(Authority::default());let k1=e.start(p.request(5,a.clone(),10,-0.5))?;let k2=e.start(p.request(6,a,0,0.5))?;let mut notes=Vec::new();
  p.block(&mut e,&mut bus,&mut notes)?;assert!(e.voice_state(k1).unwrap().physical);assert!(!e.voice_state(k2).unwrap().physical);
  e.priority(k2,frame(),20)?;p.block(&mut e,&mut bus,&mut notes)?;assert!(!e.voice_state(k1).unwrap().physical);assert!(e.voice_state(k2).unwrap().physical);assert_eq!(e.voice_state(k1).unwrap().cursor,n*2);assert_eq!(e.voice_state(k2).unwrap().cursor,n*2);
  e.priority(k1,frame(),30)?;p.block(&mut e,&mut bus,&mut notes)?;assert!(e.voice_state(k1).unwrap().physical);assert_eq!(e.voice_state(k1).unwrap().cursor,n*3);e.stop(k1)?;e.stop(k2)?;p.finish(&mut e,&mut bus,&mut notes)?;
  assert_eq!(count(&notes,k1,NoticeKind::Started),1);assert_eq!(count(&notes,k2,NoticeKind::Started),1);checks.push("priority churn/virtualization resumes at advanced cursor without replay or reselection");all_notes.extend(notes);drop(e);

  // Precise-slot starvation is intentionally exposed, not hidden by a passing
  // 200-voice count. Lower-priority existing history owns slots until retirement.
  let headphones=OutputMode::Headphones{bed:Layout::Surround71,precise_channels:2};let mut e=p.engine(headphones,2)?;let a=Arc::new(Authority::default());let k1=e.start(p.request(7,a.clone(),0,-0.5))?;let mut stereo=vec![0.0;n*2];let mut notes=Vec::new();p.block(&mut e,&mut stereo,&mut notes)?;
  assert_eq!(e.voice_state(k1).unwrap().precise_channels,2);let k2=e.start(p.request(8,a,100,0.5))?;p.block(&mut e,&mut stereo,&mut notes)?;
  assert_eq!(e.voice_state(k2).unwrap().precise_channels,0);assert_eq!(e.voice_state(k1).unwrap().precise_channels,2);let stopped_cursor=e.voice_state(k1).unwrap().cursor;e.stop(k1)?;
  let stop_frame=e.stats().rendered_frames;while count(&notes,k1,NoticeKind::Stopped)==0{p.block(&mut e,&mut stereo,&mut notes)?;}
  assert_eq!(cursor(&notes,k1,NoticeKind::Stopped),stopped_cursor);p.block(&mut e,&mut stereo,&mut notes)?;assert_eq!(e.voice_state(k2).unwrap().precise_channels,2);
  let tail_retirement=notes.iter().find(|x|x.voice==k1&&x.kind==NoticeKind::Stopped).unwrap().output_frame-stop_frame;
  e.stop(k2)?;p.finish(&mut e,&mut stereo,&mut notes)?;assert_eq!(count(&notes,k1,NoticeKind::Stopped),1);assert_eq!(count(&notes,k2,NoticeKind::Stopped),1);
  checks.push("precise starvation measured until consumed tail retirement; later promotion does not reset source cursor (no crossfade claim)");all_notes.extend(notes);drop(e);

  // One full original source exercises natural SDK tail and once-only end;
  // close separately retires a partial accepted source without replay.
  let mut e=p.engine(headphones,1)?;let k=e.start(p.request(9,Arc::new(Authority::default()),0,0.0))?;let mut notes=Vec::new();p.finish(&mut e,&mut stereo,&mut notes)?;
  assert_eq!(count(&notes,k,NoticeKind::Started),1);assert_eq!(count(&notes,k,NoticeKind::Natural),1);assert_eq!(cursor(&notes,k,NoticeKind::Natural),p.clip.frames());let natural_output=e.stats().rendered_frames;
  let k=e.start(p.request(10,Arc::new(Authority::default()),0,0.0))?;e.render(&mut stereo)?;assert!(e.poll().is_some());e.close_after_output_quiesced();let terminal=e.poll().unwrap();assert_eq!(terminal.voice,k);assert_eq!(terminal.kind,NoticeKind::Closed);assert_eq!(terminal.source_cursor,n);assert!(e.poll().is_none());notes.push(terminal);all_notes.extend(notes);drop(e);
  checks.push("full-source natural SDK tail and explicit quiesced close keep distinct once-only terminal causes");
  // Explicit synthetic named-channel ABI/order controls, not game source data.
  let mut dsp=Dsp::open(&p.cfg.library,&p.cfg.library_sha256,&p.abi,p.config(speakers))?;let mut impulse=vec![0.0;n];impulse[0]=0.25;
  for(index,label)in Layout::Surround71.channels().iter().enumerate(){dsp.begin();dsp.bed_channel(&impulse,*label)?;dsp.finish(&mut bus)?;for(i,x)in bus.iter().enumerate(){assert_eq!(*x,if i==index{0.25}else{0.0});}}
  drop(dsp);checks.push("all eight explicitly authored bed labels preserve exact output order, including authored LFE");
  let mut dsp=Dsp::open(&p.cfg.library,&p.cfg.library_sha256,&p.abi,p.config(OutputMode::Headphones{bed:Layout::Surround71,precise_channels:0}))?;let mut lfe_energy=[0.0f64;2];
  for block in 0..32{p.limit()?;dsp.begin();if block==0{dsp.bed_channel(&impulse,Channel::Lfe)?;}dsp.finish(&mut stereo)?;for(i,x)in stereo.iter().enumerate(){lfe_energy[i%2]+=f64::from(*x)*f64::from(*x);}}
  assert!(lfe_energy.iter().all(|x|x.is_finite()&&*x>0.0));drop(dsp);checks.push("built-in 7.1 authored LFE is actually processed by virtual-surround HRTF; no assumed zero-vector skip");
  assert_eq!(Arc::strong_count(&p.clip),1);
  Ok(json!({"checks":checks,"unrelatedOracleEqualBlocks":equal_blocks,"presentedFrames":presented,"retiredFrames":retired,"stoppedHistoryRetirementFrames":tail_retirement,"fullNaturalOutputFrames":natural_output,"sourceFrames":p.clip.frames(),"clipStrongCountAfterClose":Arc::strong_count(&p.clip),"syntheticAuthoredLfeHeadphoneEnergy":lfe_energy,"notices":all_notes,"precisePolicyLimitation":"no preemption; high priority may starve until existing history/terminal retires; promotion has no crossfade or continuity guarantee"}))
 }

 fn benchmark(p:&Proof)->Result<Value>{
  let mode=p.mode()?;let mut e=p.engine(mode,p.cfg.physical_budget)?;let mut out=vec![0.0;p.cfg.block_frames*e.config().output_channels()];
  let mut timings=Vec::<f64>::new();let mut measured_frames=0u64;let mut warm_frames=0u64;let mut deadline_misses=0usize;let mut peak=0.0f32;let mut energies=vec![0.0f64;e.config().output_channels()];let mut hash=Sha256::new();let mut started=0;let mut natural=0;let mut direction_updates=0;let mut priority_updates=0;let mut peak_precise=0;let mut peak_virtual=0;
  let deadline=1e6*p.cfg.block_frames as f64/p.clip.rate()as f64;
  for cohort in 0..p.cfg.warm_cohorts+p.cfg.measured_cohorts{
   // Every cohort is a new explicit diagnostic request group after all prior
   // natural terminals. This is not source-loop or original admission logic.
   let mut keys=Vec::with_capacity(p.cfg.voices);let a=Arc::new(Authority::default());
   for i in 0..p.cfg.voices{keys.push(e.start(p.request((cohort*256+i+1)as u64,a.clone(),-(i as i32),i as f32/p.cfg.voices as f32*std::f32::consts::TAU))?);}
   let mut block_index=0usize;let measured=cohort>=p.cfg.warm_cohorts;
   while e.pending()>0{
    p.limit()?;
    if block_index>0&&block_index%86==0{
     for(i,k)in keys.iter().enumerate(){if e.voice_state(*k).is_some_and(|v|v.terminal.is_none()){
      let angle=i as f32/p.cfg.voices as f32*std::f32::consts::TAU+block_index as f32*0.005;
      e.position(*k,frame(),route(angle))?;direction_updates+=1;
      e.priority(*k,frame(),-(((i+block_index/86)%p.cfg.voices)as i32))?;priority_updates+=1;
     }}
    }
    let t=Instant::now();e.render(&mut out)?;let micros=t.elapsed().as_secs_f64()*1e6;
    if measured{timings.push(micros);measured_frames+=p.cfg.block_frames as u64;if micros>deadline{deadline_misses+=1;}
     for(i,x)in out.iter().enumerate(){assert!(x.is_finite());peak=peak.max(x.abs());energies[i%e.config().output_channels()]+=f64::from(*x)*f64::from(*x);hash.update(x.to_le_bytes());}
    }else{warm_frames+=p.cfg.block_frames as u64;}
    let stats=e.stats();peak_precise=peak_precise.max(stats.precise_channels);peak_virtual=peak_virtual.max(stats.virtualized);e.acknowledge(stats.rendered_frames)?;
    while let Some(note)=e.poll(){match note.kind{NoticeKind::Started=>started+=1,NoticeKind::Natural=>{assert_eq!(note.source_cursor,p.clip.frames());natural+=1;},_=>return Err("unexpected benchmark terminal".into())}}
    block_index+=1;
   }
  }
  let expected=p.cfg.voices*(p.cfg.warm_cohorts+p.cfg.measured_cohorts);assert_eq!(started,expected);assert_eq!(natural,expected);e.close_after_output_quiesced();assert!(e.poll().is_none());drop(e);assert_eq!(Arc::strong_count(&p.clip),1);
  timings.sort_by(f64::total_cmp);let percentile=|q:f64|timings[((timings.len()-1)as f64*q)as usize];
  if energies.len()>=6{assert_eq!(energies[3],0.0);}
  Ok(json!({"mode":mode,"voicesPerExplicitCohort":p.cfg.voices,"warmCohorts":p.cfg.warm_cohorts,"measuredCohorts":p.cfg.measured_cohorts,"warmFrames":warm_frames,"measuredFrames":measured_frames,"started":started,"natural":natural,"directionUpdates":direction_updates,"priorityUpdates":priority_updates,"peakPreciseChannels":peak_precise,"peakVirtualVoices":peak_virtual,"peak":peak,"normalization":false,"clipping":false,"channelEnergy":energies,"busSHA256":format!("{:x}",hash.finalize()),"renderBlockMicros":{"p50":percentile(0.5),"p95":percentile(0.95),"p99":percentile(0.99),"max":timings.last()},"blockDeadlineMicros":deadline,"deadlineMisses":deadline_misses,"totalMeasuredBlocks":timings.len(),"deviceReady":false,"limitations":"offline warmed render timings, no device/OS scheduling; no source-loop claim, voice preemption or crossfade; channel/order is offline declared profile"}))
 }
 fn worker_churn(p:&Proof)->Result<Value>{
  use transport::{Worker,WorkerConfig,Command,Response};use std::{thread,time::Duration};
  let(worker,mut endpoint)=Worker::spawn(WorkerConfig{library:p.cfg.library.clone(),library_sha256:p.cfg.library_sha256.clone(),native_abi:p.abi.clone(),dsp:p.config(OutputMode::Speakers(Layout::Surround71)),initial_frame:frame(),physical_budget:128,host_master:p.cfg.host_master,buffered_blocks:4})?;
  let health=worker.health();let authorities:Vec<_>=(0..200).map(|_|Arc::new(Authority::default())).collect();let mut keys=vec![None;200];let mut submitted=false;let mut ready=false;let mut running=false;let mut changed=false;let mut flushed=false;
  let mut notes=Vec::new();let mut accepted_control=0;let mut out=vec![0.0;p.cfg.block_frames*8];let mut hash=Sha256::new();let mut revoke_wall_micros=0.0;
  loop{
   p.limit()?;health.check()?;
   while let Some(response)=worker.poll(){match response{
    Response::Ready=>ready=true,
    Response::Accepted{ticket,voice:Some(key)}=>{assert!((1..=200).contains(&ticket));assert!(keys[ticket as usize-1].replace(key).is_none());},
    Response::Accepted{ticket,voice:None}=>{if ticket>=1001{accepted_control+=1;}},
    Response::Rejected{..}=>return Err("unexpected churn command rejection".into()),
    Response::Lifecycle(note)=>notes.push(note),
   }}
   if ready&&!submitted{for(i,a)in authorities.iter().enumerate(){worker.submit(Command::Start{ticket:i as u64+1,request:p.request(i as u64+1,a.clone(),-(i as i32),i as f32*0.03)}).map_err(|_|"start queue full")?;}submitted=true;}
   if !running&&keys.iter().all(Option::is_some){worker.submit(Command::Run{ticket:1000}).map_err(|_|"run queue full")?;running=true;}
   if !changed&&notes.iter().filter(|n|n.kind==NoticeKind::Started).count()==200{
    let t=Instant::now();authorities[0].revoke();revoke_wall_micros=t.elapsed().as_secs_f64()*1e6;
    worker.submit(Command::Stop{ticket:1001,key:keys[1].unwrap()}).map_err(|_|"stop queue full")?;
    worker.submit(Command::Position{ticket:1002,key:keys[2].unwrap(),frame:frame(),route:route(1.7)}).map_err(|_|"position queue full")?;
    worker.submit(Command::Priority{ticket:1003,key:keys[2].unwrap(),frame:frame(),priority:1000}).map_err(|_|"priority queue full")?;changed=true;
   }
   if changed&&!flushed&&health.ready_blocks()>0{assert_eq!(worker.flush()?,2);flushed=true;}
   if notes.iter().filter(|n|n.kind!=NoticeKind::Started).count()==200{break;}
   if health.ready_blocks()>0{endpoint.fill(&mut out);for x in &out{hash.update(x.to_le_bytes());}}else{thread::sleep(Duration::from_micros(200));}
  }
  let summary=worker.close(endpoint.quiesce())?;health.check()?;assert!(summary.failure.is_none());assert!(summary.pending_responses.is_empty());assert!(summary.final_notices.is_empty());assert!(changed&&flushed);assert_eq!(accepted_control,3);
  for(i,k)in keys.iter().enumerate(){let k=k.unwrap();assert_eq!(count(&notes,k,NoticeKind::Started),1);let kind=if i==0{NoticeKind::Revoked}else if i==1{NoticeKind::Stopped}else{NoticeKind::Natural};assert_eq!(count(&notes,k,kind),1);if i>=2{assert_eq!(cursor(&notes,k,kind),p.clip.frames());}else{assert!(cursor(&notes,k,kind)>0&&cursor(&notes,k,kind)<p.clip.frames());}}
  assert_eq!(notes.len(),400);assert_eq!(summary.consumed_frames+summary.discarded_frames,summary.rendered_frames);assert_eq!(summary.retired_frames,summary.rendered_frames);assert!(summary.discarded_frames>0);assert_eq!(Arc::strong_count(&p.clip),1);
  Ok(json!({"voices":200,"started":200,"natural":198,"revoked":1,"stopped":1,"acceptedControls":accepted_control,"flushGeneration":2,"revokeGateWallMicros":revoke_wall_micros,"maximumSoftwareQueueFrames":512,"maximumSoftwareQueueMillis":512000.0/p.clip.rate()as f64,"OSLatency":"not tested/no device","underruns":health.underruns(),"clipStrongCountAfterClose":Arc::strong_count(&p.clip),"busSHA256":format!("{:x}",hash.finalize()),"summary":summary,"notices":notes,"timingQualification":"consumer waits for ready blocks; not realtime deadline or playback proof"}))
 }
 pub fn run()->Result<()>{
  let args:Vec<_>=std::env::args_os().skip(1).collect();if args.len()!=2{return Err("steam_qualification CONFIG FRESH_OUTPUT; offline only".into());}
  let cfg:Config=serde_json::from_slice(&std::fs::read(&args[0])?)?;let output=PathBuf::from(&args[1]);
  if output.exists()||!(1..=180).contains(&cfg.wall_limit_seconds)||cfg.block_frames!=128||cfg.voices!=200||cfg.warm_cohorts!=1||cfg.measured_cohorts!=4{return Err("fresh fixed bounded qualification required".into());}
  let begin=Instant::now();let abi:Value=serde_json::from_slice(&std::fs::read(&cfg.native_abi)?)?;if abi!=abi_description(){return Err("native ABI differs before SDK loading".into());}
  let pcm=decode::decode(std::fs::read(&cfg.source)?,&cfg.source_sha256)?;let clip=Clip::prepare(pcm,cfg.pitch,if cfg.pitch==100{PitchPolicy::ExactRateOnly}else{PitchPolicy::RetainedHostLinear})?;
  let p=Proof{cfg,abi,clip,begin};let result=match p.cfg.kind.as_str(){"lifecycle"=>lifecycle(&p)?,"benchmark"=>benchmark(&p)?,"worker_churn"=>worker_churn(&p)?,_=>return Err("explicit lifecycle/benchmark/worker_churn kind".into())};
  let receipt=json!({"status":"PASS_SCOPED_CPU_CONTROLS","deviceCalls":0,"scope":"HOST block-commit source/queue lifetime and explicit original-sample spatial fixtures, not original game admission or middleware","sourceSHA256":p.cfg.source_sha256,"sourceFrames":p.clip.source().frames(),"preparedFrames":p.clip.frames(),"sourceChannels":p.clip.channels(),"sourceGain":p.cfg.source_gain,"gainProvenance":p.cfg.source_gain_provenance,"spatialGain":p.cfg.spatial_gain,"spatialProvenance":p.cfg.spatial_gain_provenance,"hostMaster":p.cfg.host_master,"pitch":p.cfg.pitch,"wallSeconds":p.begin.elapsed().as_secs_f64(),"result":result});
  std::fs::create_dir_all(&output)?;std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;println!("{}",json!({"status":"PASS_SCOPED_CPU_CONTROLS","output":output,"deviceCalls":0}));Ok(())
 }
}
