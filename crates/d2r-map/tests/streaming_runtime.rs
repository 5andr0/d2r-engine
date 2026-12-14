//! Explicit private original-data CPU integration. No renderer/device/GPU runs.
use d2r_map::{authority::{Authority, Domain, SnapshotStore, parse_sha},cache,encoded::{self,LocalResolver,Reference,Resolver,VerifiedWorld,WindowValidator},renderer_prep::RendererPrepared,streaming::{Priority,Window},streaming_runtime::*};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},time::{Duration,Instant}};
type Any=Box<dyn std::error::Error>;
fn read(p:impl AsRef<Path>)->std::result::Result<Value,Any>{Ok(serde_json::from_slice(&std::fs::read(p)?)?)}
fn reference(p:&Path)->std::result::Result<Value,Any>{let b=std::fs::read(p)?;Ok(json!({"path":p.canonicalize()?,"bytes":b.len(),"sha256":format!("{:x}",Sha256::digest(&b))}))}
fn fresh(p:&Path,v:&Value)->std::result::Result<(),Any>{if let Some(dir)=p.parent(){std::fs::create_dir_all(dir)?;}use std::io::Write;let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(p)?;f.write_all(&serde_json::to_vec(v)?)?;Ok(())}
struct GateResolver{entered:mpsc::SyncSender<()>,release:mpsc::Receiver<()>,first:bool}
impl Resolver for GateResolver{fn resolve(&mut self,r:&Reference)->encoded::Result<d2r_map::snapshot::Snapshot>{if self.first{self.first=false;self.entered.send(()).map_err(|_|encoded::Error::Invalid("test gate receiver"))?;self.release.recv_timeout(Duration::from_secs(30)).map_err(|_|encoded::Error::Invalid("test gate timeout"))?;}LocalResolver.resolve(r)}}
fn wait(driver:&mut Driver,timeout:Duration)->std::result::Result<Event,Any>{let end=Instant::now()+timeout;loop{if let Some(e)=driver.poll()?{return Ok(e);}if Instant::now()>=end{return Err("CPU source worker result timeout".into());}std::thread::sleep(Duration::from_millis(2));}}

// Protocol-only CPU model, instantiated only with a genuinely prepared original
// source handoff. It makes NO actual GPU/fence/residency or performance claim.
struct ModelQueue{identity:QueueIdentity,complete:Arc<AtomicBool>,coverage:Arc<AtomicBool>,refuse_begin:Arc<AtomicBool>}
struct ModelPending{source:RendererPrepared,uploaded:bool}
fn upload_budget(bytes:u64)->UploadBudget{UploadBudget::new(Instant::now(),Duration::from_millis(15),bytes,16).unwrap()}
// SAFETY: this test contains no GPU resources or unsafe device operations. Tokens
// own real CPU source leases, while the model's fence is an explicit test flag.
unsafe impl RenderQueue for ModelQueue{
 type Pending=ModelPending;type Resident=RendererPrepared;type Retiring=RendererPrepared;
 fn identity(&self)->QueueIdentity{self.identity}
 fn begin(&mut self,input:RendererPrepared)->Result<Self::Pending>{input.check()?;if self.refuse_begin.load(Ordering::Acquire){return Err(Error::Worker("model backend failure".into()));}Ok(ModelPending{source:input,uploaded:false})}
 fn poll(&mut self,p:&mut Self::Pending,b:&mut UploadBudget)->Result<Option<Self::Resident>>{if !p.uploaded{if !b.try_chunk(16,Duration::from_nanos(1)){return Ok(None);}p.uploaded=true;}Ok(self.complete.load(Ordering::Acquire).then(||p.source.clone()))}
 fn coverage(&self,_:&[Window],_:&[(&Window,&Self::Resident)])->Result<bool>{Ok(self.coverage.load(Ordering::Acquire))}
 fn begin_retire(&mut self,_:&Window,r:&Self::Resident)->Result<Self::Retiring>{Ok(r.clone())}
 fn poll_retire(&mut self,_:&mut Self::Retiring)->Result<bool>{Ok(self.complete.load(Ordering::Acquire))}
}

#[test]
#[ignore="explicit original-source owner and fresh output environment required; CPU only"]
fn actual_original_cache_worker_cancel_readd_ack_and_render_handoff()->std::result::Result<(),Any>{
 let input=PathBuf::from(std::env::var_os("D2R_MAP_STREAMING_OWNER").ok_or("D2R_MAP_STREAMING_OWNER required")?);
 let output=PathBuf::from(std::env::var_os("D2R_MAP_STREAMING_OUTPUT").ok_or("D2R_MAP_STREAMING_OUTPUT required")?);
 assert!(!output.exists(),"fresh output required");std::fs::create_dir_all(&output)?;let started=Instant::now();println!("827PHASE start_original_source {:?}",started.elapsed());
 let owner=read(&input)?;let mut active=owner["active"].clone();
 let base=read(active["runtimeStorage"]["manifest"]["path"].as_str().ok_or("base path")?)?;
 let manifest=output.join("active/stream-manifest50.json");fresh(&manifest,&base)?;
 let mut transaction=read(active["runtimeStorage"]["transaction"]["path"].as_str().ok_or("transaction path")?)?;
 active["runtimeStorage"]["manifest"]=reference(&manifest)?;transaction["files"]["manifest"]=active["runtimeStorage"]["manifest"].clone();
 let txn=output.join("active/transaction50.json");fresh(&txn,&transaction)?;active["runtimeStorage"]["transaction"]=reference(&txn)?;
 let mut resolver=LocalResolver;let world=VerifiedWorld::load(&mut resolver,&active,&Reference::parse(&owner["originalCatalog"])?)?;println!("827PHASE source_world_verified {:?}",started.elapsed());
 let domain=Domain::new();let store=SnapshotStore::new(domain.clone())?;
 let authority=Arc::new(Authority::from_snapshots(domain.clone(),parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,world.facts())?);
 let store_root=PathBuf::from(base["windows"].as_object().unwrap().values().next().unwrap()["inputs"][0]["storeRoot"].as_str().unwrap());
 let validator=WindowValidator::new(authority.source(),store,store_root,PathBuf::from(owner["inputRoot"].as_str().unwrap()),world)?;
 println!("827PHASE pin_base_enter {:?}",started.elapsed());let baseline=validator.pin_base(&mut resolver)?;println!("827PHASE pin_base_exit {:?}",started.elapsed());let baseline_again=baseline.clone();let baseline_bytes=domain.stats()?.bytes;assert_eq!(baseline.len(),6);
 let base_key=base["windows"].as_object().unwrap().keys().next().unwrap().clone();let base_row=base["windows"][&base_key].clone();
 let row=read(input.parent().unwrap().join("272-16-row.json"))?;let row32=read(input.parent().unwrap().join("272-32-row.json"))?;
 let (entered_tx,entered_rx)=mpsc::sync_channel(1);let(release_tx,release_rx)=mpsc::sync_channel(1);
 let config=||cache::Config{directory:output.clone(),active:active.clone(),active_revision:owner["activeRevision"].as_u64().unwrap(),world_seed:151};
 let limits=Limits{windows:4,completed:2,total_row_bytes:1024*1024,source_fact_cache_bytes:8*1024*1024};
 let mut driver=Driver::start(authority.clone(),validator.clone(),baseline,config(),GateResolver{entered:entered_tx,release:release_rx,first:true},true,limits)?;
 let request=||RequestedWindow{key:"272-16".into(),row:row.clone().into(),priority:Priority::Current};
 driver.publish(1,vec![request()])?;entered_rx.recv_timeout(Duration::from_secs(30))?;
 let old_ticket=authority.ticket("272-16")?;
 driver.publish(2,vec![])?;assert!(authority.source().check_ticket(&old_ticket).is_err());
 driver.publish(3,vec![request()])?;release_tx.send(())?;
 let mut stale=0;let handoff=loop{match wait(&mut driver,Duration::from_secs(90))?{Event::Stale{key}=>{assert_eq!(key,"272-16");stale+=1},Event::Prepared(h)=>break h,Event::Failed{error,..}=>return Err(error.into())}};
 assert_eq!(stale,1,"withdrawn operation is not a new-ticket completion");
 assert_eq!(handoff.window().key,"272-16");assert_eq!(handoff.inputs()?.catalog_sequence(),1);
 assert_eq!(handoff.inputs()?.packet(0)?.profile(),d2r_map::renderer_prep::Profile::SourceBank);
 let source=handoff.inputs()?.source()?;let ticket=handoff.inputs()?.ticket()?;source.check_ticket(&ticket)?;
 let catalog=read(output.join("active/cache-catalog50.json"))?;assert_eq!(catalog["sequence"],1);
 let journal=read(output.join("journal/pipeline52.json"))?;let hash=active["runtimeStorage"]["manifest"]["sha256"].as_str().unwrap();assert!(journal["catalogs"][hash]["pending"].is_null());
 let required=vec![handoff.window().clone()];let complete=Arc::new(AtomicBool::new(false));let coverage=Arc::new(AtomicBool::new(false));
 let refuse_begin = Arc::new(AtomicBool::new(false));
 let mut uploads=Uploads::new(ModelQueue{identity:QueueIdentity{device_generation:7,queue:11},complete:complete.clone(),coverage:coverage.clone(),refuse_begin:refuse_begin.clone()},4)?;
 let pressure_complete = Arc::new(AtomicBool::new(false));
 let mut pressure = Uploads::new(ModelQueue {
     identity: QueueIdentity { device_generation: 7, queue: 12 },
     complete: pressure_complete.clone(),
     coverage: coverage.clone(),
     refuse_begin: refuse_begin.clone(),
 }, 1)?;
 let first_window = handoff.window().clone();
 let first_input = handoff.inputs()?.clone();
 pressure.begin_cached(first_window.clone(), first_input.clone())?;
 uploads.begin(handoff)?;assert!(!uploads.can_adopt(&required)?);assert_eq!(uploads.pump(&mut upload_budget(0))?,0);
 let base_request=||RequestedWindow{key:base_key.clone(),row:base_row.clone().into(),priority:Priority::Current};
 let catalog_before_base=std::fs::read(output.join("active/cache-catalog50.json"))?;
 driver.publish(4,vec![request(),base_request()])?;
 let base_handoff=match wait(&mut driver,Duration::from_secs(90))?{Event::Prepared(h)=>h,Event::Failed{error,..}=>return Err(error.into()),_=>return Err("base preparation stale".into())};
 assert_eq!(base_handoff.window().key,base_key);assert_eq!(base_handoff.inputs()?.catalog_sequence(),1);
 assert_eq!(std::fs::read(output.join("active/cache-catalog50.json"))?,catalog_before_base,"base must not append/ACK");
 let base_window = base_handoff.window().clone();
 let base_input = base_handoff.inputs()?.clone();
 assert!(matches!(pressure.begin(base_handoff), Err(Error::UploadCapacity)));
 assert!(matches!(pressure.begin_cached(base_window.clone(), first_input.clone()), Err(Error::Invalid("cached source/window ticket mismatch"))));
 assert!(matches!(pressure.begin_cached(first_window.clone(), first_input.clone()), Err(Error::Invalid("window upload already owned"))));
 assert_eq!((pressure.pending_count(), pressure.resident_count(), pressure.retiring_count()), (1, 0, 0));
 let mut required=required;required.push(base_window.clone());uploads.begin_cached(base_window.clone(), base_input.clone())?;
 let mut shared=upload_budget(16);assert_eq!(uploads.pump(&mut shared)?,0);assert_eq!(shared.charged_bytes(),16,"one budget shared by both windows");
 complete.store(true,Ordering::Release);assert_eq!(uploads.pump(&mut upload_budget(0))?,1);assert!(!uploads.can_adopt(&required)?);
 assert_eq!(uploads.pump(&mut upload_budget(16))?,1);assert!(!uploads.can_adopt(&required)?);
 coverage.store(true,Ordering::Release);assert!(uploads.can_adopt(&required)?);println!("827PHASE worker_and_base_ready_pass {:?}",started.elapsed());
 // Same immutable current demand survives; a malformed forecast cannot produce
 // a prepared handoff or replace the real original current window.
 let mut bad=row32.clone();bad["bounds"]=json!([0,0,1,1]);
 driver.publish(5,vec![request(),base_request(),RequestedWindow{key:"272-32".into(),row:bad.into(),priority:Priority::Forecast}])?;
 match wait(&mut driver,Duration::from_secs(30))?{Event::Failed{key,..}=>assert_eq!(key,"272-32"),_=>return Err("invalid original forecast became ready".into())};
 assert!(uploads.can_adopt(&required)?);
 let fresh_request = RequestedWindow { key: "272-32".into(), row: row32.clone().into(), priority: Priority::Current };
 driver.publish(6, vec![request(), base_request(), fresh_request])?;
 let fresh_handoff = match wait(&mut driver, Duration::from_secs(90))? {
     Event::Prepared(h) => h,
     Event::Failed {error,..} => return Err(error.into()),
     Event::Stale {..} => return Err("fresh saturation fixture became stale".into()),
 };
 assert_eq!(fresh_handoff.window().key, "272-32");
 pressure_complete.store(true, Ordering::Release);
 assert_eq!(pressure.pump(&mut upload_budget(16))?, 1);
 assert!(matches!(pressure.begin_cached(base_window.clone(), base_input.clone()), Err(Error::UploadCapacity)));
 pressure.retire(&first_window.key)?;
 pressure_complete.store(false, Ordering::Release);
 pressure.reap_retired()?;
 assert_eq!((pressure.pending_count(), pressure.resident_count(), pressure.retiring_count()), (0, 0, 1));
 assert!(matches!(pressure.begin_cached(base_window.clone(), base_input.clone()), Err(Error::UploadCapacity)));
 pressure_complete.store(true, Ordering::Release);
 pressure.reap_retired()?;
 assert_eq!(pressure.owned_count(), 0);
 pressure.begin(fresh_handoff)?;
 assert_eq!(pressure.pump(&mut upload_budget(16))?, 1);
 assert!(pressure.is_resident("272-32"));
 pressure.retire("272-32")?;
 pressure.reap_retired()?;
 refuse_begin.store(true, Ordering::Release);
 assert!(matches!(pressure.begin_cached(base_window.clone(), base_input.clone()), Err(Error::Worker(_))));
 assert_eq!(pressure.owned_count(), 0);
 refuse_begin.store(false, Ordering::Release);
 pressure.begin_cached(base_window.clone(), base_input.clone())?;
 assert_eq!(pressure.pump(&mut upload_budget(16))?, 1);
 assert!(pressure.is_resident(&base_window.key));
 assert_eq!(pressure.owned_count(), 1);
 println!("827PHASE fresh/cached pressure, fence recovery, and genuine failures passed {:?}", started.elapsed());
 driver.publish(7,vec![])?;assert!(uploads.can_adopt(&required).is_err());
 assert_eq!(uploads.retire_unused(&[])?,2);uploads.pump(&mut upload_budget(0))?;
 driver.shutdown()?;
 let journal2=cache::CacheJournal::open(config(),authority.clone(),validator.clone(),baseline_again.clone(),false)?;
 let base_content=validator.demand_content(&base_key,&base_row)?;let other_content=validator.demand_content("272-16",&row)?;
 // Driver::shutdown publishes the empty generation 8 after the test's generation 7.
 authority.publish(9,BTreeMap::from([(base_key.clone(),base_content),("272-16".into(),other_content)]))?;
 let base_ticket=authority.ticket(&base_key)?;let wrong_ticket=authority.ticket("272-16")?;
 assert!(journal2.base_ready(&mut LocalResolver,&base_key,&wrong_ticket).is_err());
 assert!(journal2.base_ready(&mut LocalResolver,"missing-key",&base_ticket).is_err());
 let mut tampered_base=base_row.clone();tampered_base["bounds"]=json!([0,0,1,1]);
 authority.publish(10,BTreeMap::from([(base_key.clone(),validator.demand_content(&base_key,&tampered_base)?)]))?;
 let tampered_ticket=authority.ticket(&base_key)?;
 assert!(journal2.base_ready(&mut LocalResolver,&base_key,&tampered_ticket).is_err());
 assert!(journal2.base_ready(&mut LocalResolver,&base_key,&base_ticket).is_err());
 authority.close();assert!(journal2.base_ready(&mut LocalResolver,&base_key,&tampered_ticket).is_err());
 drop((pressure, first_input, base_input));
 drop(journal2);drop(baseline_again);drop(uploads);assert_eq!(domain.stats()?.bytes,0,"all CPU model and cache source owners dropped");
 let results=json!({"visibility":"private","publish":false,"draft":true,"GPU":false,"actual_original_five_role_cache_append_ACK":true,"immutable_base_real_ready_without_append_ACK":true,"base_wrong_ticket_missing_tampered_stale_closed_refusals":true,"renderer_prepared_from_real_ready_window":true,"stale_cancel_readd_refusal":true,"invalid_forecast_refused":true,"CPU_only_render_fence_coverage_protocol_model":true,"one_shared_upload_frame_budget_defers_and_retains_pending":true,"actual_GPU_fence_residency_not_observed":true,"baseline_asset_bytes":baseline_bytes,"final_domain_stats":format!("{:?}",domain.stats()?)});
 println!("827PHASE finished {:?}",started.elapsed());fresh(&output.join("RESULT.private.json"),&results)?;println!("{}",serde_json::to_string(&results)?);Ok(())
}

#[test]fn frame_upload_budget_exhaustion_and_deadline(){let mut b=UploadBudget::new(Instant::now(),Duration::from_millis(15),32,16).unwrap();assert!(b.try_chunk(16,Duration::from_nanos(1)));assert!(b.try_chunk(16,Duration::from_nanos(1)));assert!(!b.try_chunk(1,Duration::from_nanos(1)));assert_eq!(b.charged_bytes(),32);let mut expired=UploadBudget::new(Instant::now()-Duration::from_millis(100),Duration::from_millis(15),32,16).unwrap();assert!(!expired.try_chunk(16,Duration::from_nanos(1)));let mut bounded=UploadBudget::new(Instant::now(),Duration::from_millis(15),32,16).unwrap();assert!(!bounded.try_chunk(17,Duration::from_nanos(1)));assert!(!bounded.try_chunk(16,Duration::from_secs(1)));assert_eq!(bounded.charged_bytes(),0);}
