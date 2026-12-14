//! Explicit no-device worker/transport proof. No CPAL API is referenced.
#[cfg(not(all(feature="steam-audio",not(target_arch="wasm32"))))]
fn main(){eprintln!("requires native --features steam-audio");std::process::exit(2);}
#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
fn main(){if let Err(e)=run(){eprintln!("{e}");std::process::exit(1);}}
#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
fn run()->Result<(),Box<dyn std::error::Error>>{
 use d2r_audio::{steam::{*,transport::*},decode,prepare::{Clip,PitchPolicy},voice::{Authority,Guard}};
 use std::{path::PathBuf,sync::Arc,time::{Instant,Duration},thread};
 use sha2::{Digest,Sha256};
 #[derive(serde::Deserialize)]struct Config{library:PathBuf,library_sha256:String,native_abi:PathBuf,source:PathBuf,source_sha256:String,source_gain:f32,source_gain_provenance:String,spatial_gain:f32,spatial_gain_provenance:String,host_master:f32,pitch:u32,voices:usize,block_frames:usize,physical_budget:usize,wall_limit_seconds:u64}
 let args:Vec<_>=std::env::args_os().skip(1).collect();if args.len()!=2{return Err("steam_worker CONFIG FRESH_OUTPUT; no device".into());}
 let c:Config=serde_json::from_slice(&std::fs::read(&args[0])?)?;let output=PathBuf::from(&args[1]);
 if output.exists()||!(1..=200).contains(&c.voices)||!(1..=180).contains(&c.wall_limit_seconds){return Err("fresh bounded worker proof required".into());}
 let start=Instant::now();let pcm=decode::decode(std::fs::read(c.source)?,&c.source_sha256)?;let clip=Clip::prepare(pcm,c.pitch,if c.pitch==100{PitchPolicy::ExactRateOnly}else{PitchPolicy::RetainedHostLinear})?;
 let frame=Frame{session:9,publication:7,tick:1,actor_generation:1,frame_hash:[9;32]};let authority=Arc::new(Authority::default());
 let (worker,mut endpoint)=Worker::spawn(WorkerConfig{library:c.library,library_sha256:c.library_sha256,native_abi:serde_json::from_slice(&std::fs::read(c.native_abi)?)?,dsp:DspConfig{rate:clip.rate(),block_frames:c.block_frames,logical_capacity:256,mode:OutputMode::Speakers(Layout::Surround71)},initial_frame:frame,physical_budget:c.physical_budget,host_master:c.host_master,buffered_blocks:4})?;
 let health=worker.health();let mut accepted=0;let mut started=0;let mut ended=0;let mut ready=false;let mut submitted=false;let mut running=false;let mut bytes=Sha256::new();let mut out=vec![0.0;c.block_frames*8];let mut completed_cursors=0;
 while ended<c.voices{
  if start.elapsed().as_secs()>c.wall_limit_seconds{return Err("worker proof cooperative deadline".into());}health.check()?;
  while let Some(r)=worker.poll(){match r{Response::Ready=>ready=true,Response::Accepted{voice:Some(_),..}=>accepted+=1,Response::Accepted{..}=>{},Response::Rejected{..}=>return Err("unexpected worker command rejection".into()),Response::Lifecycle(n)=>match n.kind{NoticeKind::Started=>started+=1,NoticeKind::Natural=>{ended+=1;if n.source_cursor==clip.frames(){completed_cursors+=1;}},_=>return Err("unexpected terminal".into())}}
  }
  if ready&&!submitted{for i in 0..c.voices{
   let a=i as f32/c.voices as f32*std::f32::consts::TAU;
   let request=Request{clip:clip.clone(),member:Member{id:i as u64+1,generation:1,guard:Guard{authority:authority.clone(),generation:1}},frame,source_gain:c.source_gain,gain_provenance:c.source_gain_provenance.clone(),spatial_gain:c.spatial_gain,spatial_provenance:c.spatial_gain_provenance.clone(),priority:-(i as i32),route:SourceRoute::Points{directions:[[a.sin(),0.0,-a.cos()],[(a+0.12).sin(),0.0,-(a+0.12).cos()]]}};
   worker.submit(Command::Start{ticket:i as u64+1,request}).map_err(|_|"command capacity")?;
  }submitted=true;}
  if accepted==c.voices&&!running{worker.submit(Command::Run{ticket:1000}).map_err(|_|"run command capacity")?;running=true;}
  if health.ready_blocks()>0{endpoint.fill(&mut out);for x in &out{bytes.update(x.to_le_bytes());}}else{thread::sleep(Duration::from_micros(200));}
 }
 let summary=worker.close(endpoint.quiesce())?;health.check()?;
 assert_eq!(started,c.voices);assert_eq!(ended,c.voices);assert_eq!(completed_cursors,c.voices);assert_eq!(Arc::strong_count(&clip),1);assert!(summary.failure.is_none());assert!(summary.final_notices.is_empty());assert!(summary.pending_responses.is_empty());
 std::fs::create_dir_all(&output)?;
 let receipt=serde_json::json!({"status":"PASS","scope":"offline worker consumes only ready blocks; not realtime device deadline proof","deviceCalls":0,"voices":c.voices,"accepted":accepted,"started":started,"natural":ended,"completeSourceCursors":completed_cursors,"clipStrongCountAfterClose":Arc::strong_count(&clip),"underruns":health.underruns(),"closed":health.closed(),"stickyHealthFailed":health.failed(),"busSHA256":format!("{:x}",bytes.finalize()),"summary":summary,"wallSeconds":start.elapsed().as_secs_f64()});
 std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;println!("{}",receipt);Ok(())
}
