//! Explicit offline proof runner. It never enumerates or opens an audio device.
#[cfg(not(all(feature="steam-audio",not(target_arch="wasm32"))))]
fn main(){eprintln!("requires native --features steam-audio; offline only");std::process::exit(2);}
#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
fn main(){if let Err(e)=run(){eprintln!("{e}");std::process::exit(1);}}
#[cfg(all(feature="steam-audio",not(target_arch="wasm32")))]
fn run()->Result<(),Box<dyn std::error::Error>>{
 use d2r_audio::{steam::*,decode,prepare::{Clip,PitchPolicy},voice::{Authority,Guard}};
 use std::{path::PathBuf,sync::Arc,io::Write,time::Instant};
 #[derive(serde::Deserialize)] struct Config{library:PathBuf,library_sha256:String,native_abi:PathBuf,source:PathBuf,source_sha256:String,source_gain:f32,source_gain_provenance:String,spatial_gain:f32,spatial_gain_provenance:String,host_master:f32,pitch:u32,voices:usize,block_frames:usize,mode:String,physical_budget:usize,precise_channels:usize,wall_limit_seconds:u64}
 let args:Vec<_>=std::env::args_os().skip(1).collect();
 if args.len()==1&&args[0]=="--abi"{println!("{}",serde_json::to_string_pretty(&abi_description())?);return Ok(());}
 if args.len()!=2{return Err("usage: steam_offline --abi | CONFIG.json FRESH_OUTPUT (offline/no device)".into());}
 let cfg:Config=serde_json::from_slice(&std::fs::read(&args[0])?)?;let output=PathBuf::from(&args[1]);
 if output.exists()||cfg.voices==0||cfg.voices>200||!(1..=180).contains(&cfg.wall_limit_seconds){return Err("fresh output and bounded proof required".into());}
 let begin=Instant::now();let abi:serde_json::Value=serde_json::from_slice(&std::fs::read(&cfg.native_abi)?)?;
 if abi!=abi_description(){return Err("C/Rust native ABI mismatch".into());}
 let pcm=decode::decode(std::fs::read(&cfg.source)?,&cfg.source_sha256)?;
 let clip=Clip::prepare(pcm.clone(),cfg.pitch,if cfg.pitch==100{PitchPolicy::ExactRateOnly}else{PitchPolicy::RetainedHostLinear})?;
 let mode=match cfg.mode.as_str(){"stereo"=>OutputMode::Speakers(Layout::Stereo),"5.1"=>OutputMode::Speakers(Layout::Surround51Back),"7.1"=>OutputMode::Speakers(Layout::Surround71),"headphones"=>OutputMode::Headphones{bed:Layout::Surround71,precise_channels:cfg.precise_channels},_=>return Err("explicit output mode".into())};
 let dsp_config=DspConfig{rate:clip.rate(),block_frames:cfg.block_frames,logical_capacity:256,mode};
 let dsp=Dsp::open(&cfg.library,&cfg.library_sha256,&abi,dsp_config)?;
 let frame=Frame{session:1,publication:1,tick:1,actor_generation:1,frame_hash:[1;32]};
 let mut engine=Engine::new(dsp,frame,cfg.physical_budget,cfg.host_master)?;
 let mut block=vec![0.0;cfg.block_frames*dsp_config.output_channels()];
 engine.render(&mut block)?;assert!(block.iter().all(|x|*x==0.0));engine.acknowledge(engine.stats().rendered_frames)?;assert!(engine.poll().is_none());
 let authority=Arc::new(Authority::default());let mut keys=Vec::with_capacity(cfg.voices);let mut routes=Vec::with_capacity(cfg.voices);
 for i in 0..cfg.voices{
  // Explicit supplied host circle, not game movement/admission or source spread.
  let a=(i as f32/cfg.voices as f32)*std::f32::consts::TAU;
  let dirs=[[a.sin(),0.0,-a.cos()],[(a+0.12).sin(),0.0,-(a+0.12).cos()]];let route=SourceRoute::Points{directions:dirs};routes.push(route);
  keys.push(engine.start(Request{clip:clip.clone(),member:Member{id:i as u64+1,generation:1,guard:Guard{authority:authority.clone(),generation:1}},frame,source_gain:cfg.source_gain,gain_provenance:cfg.source_gain_provenance.clone(),spatial_gain:cfg.spatial_gain,spatial_provenance:cfg.spatial_gain_provenance.clone(),priority:-(i as i32),route})?);
 }
 std::fs::create_dir_all(&output)?;let wav_path=output.join("speaker-capture.wav");let mut wav=std::io::BufWriter::new(std::fs::File::create(&wav_path)?);
 // Reserve WAV_EXTENSIBLE header; exact channel labels/mask, no assets bundled.
 wav.write_all(&[0u8;68])?;
 let mut samples=0usize;let mut notices=Vec::with_capacity(cfg.voices*2);let mut block_us=Vec::new();let mut peak=0.0f32;let mut lfe_nonzero=0usize;let mut peak_physical=0;let mut peak_precise=0;let mut changed=false;
 while engine.pending()!=0{
  if begin.elapsed().as_secs()>cfg.wall_limit_seconds{return Err("cooperative offline wall limit exceeded (vendor calls may block)".into());}
  if !changed&&engine.stats().rendered_frames>clip.frames()as u64/2{
   let next=Frame{publication:2,tick:2,..frame};engine.publish(next)?;
   for(i,key)in keys.iter().enumerate(){engine.position(*key,next,routes[i])?;}changed=true;
  }
  let t=Instant::now();engine.render(&mut block)?;block_us.push(t.elapsed().as_secs_f64()*1e6);
  let stats=engine.stats();peak_physical=peak_physical.max(stats.physical);peak_precise=peak_precise.max(stats.precise_channels);
  for(f,x)in block.iter().enumerate(){peak=peak.max(x.abs());if dsp_config.output_channels()>=6&&f%dsp_config.output_channels()==3&&*x!=0.0{lfe_nonzero+=1;}wav.write_all(&x.to_le_bytes())?;}
  samples+=block.len();engine.acknowledge(stats.rendered_frames)?;
  while let Some(n)=engine.poll(){notices.push(n);}
 }
 let started=notices.iter().filter(|x|x.kind==NoticeKind::Started).count();let natural=notices.iter().filter(|x|x.kind==NoticeKind::Natural).count();
 if started!=cfg.voices||natural!=cfg.voices||notices.len()!=cfg.voices*2||notices.iter().filter(|x|x.kind==NoticeKind::Natural).any(|x|x.source_cursor!=clip.frames())||lfe_nonzero!=0{return Err("lifecycle/cursor/LFE gate failed".into());}
 let channels=dsp_config.output_channels()as u16;let mask=match channels{2=>3,6=>0x3f,8=>0x63f,_=>unreachable!()};let bytes=(samples*4)as u32;
 use std::io::{Seek,SeekFrom};wav.seek(SeekFrom::Start(0))?;
 let mut header=Vec::new();header.extend_from_slice(b"RIFF");header.extend_from_slice(&(bytes+60).to_le_bytes());header.extend_from_slice(b"WAVEfmt ");header.extend_from_slice(&40u32.to_le_bytes());header.extend_from_slice(&0xfffeu16.to_le_bytes());header.extend_from_slice(&channels.to_le_bytes());header.extend_from_slice(&pcm.rate().to_le_bytes());header.extend_from_slice(&(pcm.rate()*channels as u32*4).to_le_bytes());header.extend_from_slice(&(channels*4).to_le_bytes());header.extend_from_slice(&32u16.to_le_bytes());header.extend_from_slice(&22u16.to_le_bytes());header.extend_from_slice(&32u16.to_le_bytes());header.extend_from_slice(&(mask as u32).to_le_bytes());header.extend_from_slice(&[3,0,0,0,0,0,16,0,128,0,0,170,0,56,155,113]);header.extend_from_slice(b"data");header.extend_from_slice(&bytes.to_le_bytes());assert_eq!(header.len(),68);wav.write_all(&header)?;wav.flush()?;wav.get_ref().sync_all()?;drop(wav);
 let stats=engine.stats();engine.close_after_output_quiesced();assert!(engine.poll().is_none());drop(engine);
 let mut sorted=block_us.clone();sorted.sort_by(f64::total_cmp);let percentile=|p:f64|sorted[((sorted.len()-1)as f64*p)as usize];
 let receipt=serde_json::json!({"status":"PASS","scope":"offline explicit host spatial fixture; no game admission/current world/device proof","deviceCalls":0,"sourceHash":pcm.source_sha256(),"sourceFrames":pcm.frames(),"preparedFrames":clip.frames(),"sourceChannels":pcm.channels(),"sourceRate":pcm.rate(),"pitch":cfg.pitch,"sourceGain":cfg.source_gain,"sourceGainProvenance":cfg.source_gain_provenance,"spatialGain":cfg.spatial_gain,"spatialGainProvenance":cfg.spatial_gain_provenance,"hostMaster":cfg.host_master,"directions":"supplied host circle with independent stereo channel direction; not recovered original spread","mode":mode,"voices":cfg.voices,"started":started,"natural":natural,"peakPhysical":peak_physical,"peakPreciseChannels":peak_precise,"lfeNonzero":lfe_nonzero,"peak":peak,"normalization":false,"clippingApplied":false,"outputFrames":samples/channels as usize,"stats":stats,"blockMicros":{"p50":percentile(0.5),"p95":percentile(0.95),"p99":percentile(0.99),"max":sorted.last()},"blockDeadlineMicros":1e6*cfg.block_frames as f64/pcm.rate()as f64,"wallSeconds":begin.elapsed().as_secs_f64(),"wavSHA256":decode::hash(&std::fs::read(&wav_path)?),"notices":notices});
 std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&receipt)?)?;println!("{}",serde_json::json!({"status":"PASS","output":output,"voices":cfg.voices,"deviceCalls":0}));Ok(())
}
