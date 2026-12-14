//! Automatic source-window preparation driver. This is an orchestrator over the
//! existing Authority/CacheJournal/RendererPrepared capabilities, not a new map
//! generator, durable writer, GPU allocator or residency authority.
use crate::{
    authority::{Authority, SourceCapability, Ticket},
    cache::{self, CacheJournal, Outcome, ReadyWindow},
    encoded::{self, BaseOwners, LocalResolver, Reference, Resolver, WindowValidator},
    renderer_prep::{self, PreparedToken, RendererPrepared}, snapshot::Snapshot,
    streaming::{Priority, Window},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("source authority: {0}")] Authority(#[from] crate::authority::Error),
    #[error("encoded input: {0}")] Encoded(#[from] encoded::Error),
    #[error("cache transaction: {0}")] Cache(#[from] cache::Error),
    #[error("renderer preparation: {0}")] Renderer(#[from] renderer_prep::Error),
    #[error("runtime protocol: {0}")] Invalid(&'static str),
    #[error("upload/residency queue at capacity")]
    UploadCapacity,
    #[error("source worker failed: {0}")] Worker(String),
    #[error("worker synchronization poisoned")] Poisoned,
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub windows: usize,
    pub completed: usize,
    pub total_row_bytes: usize,
    /// Additional retained immutable source-fact snapshots, not a GPU pool or
    /// permission to exceed the existing physical Domain's resource budget.
    pub source_fact_cache_bytes: u64,
}
impl Limits {
    fn check(self) -> Result<()> {
        if self.windows == 0 || self.windows > 4096 || self.completed == 0
            || self.completed > self.windows || self.total_row_bytes == 0
            || self.total_row_bytes > 16 * 1024 * 1024
            || self.source_fact_cache_bytes > 256 * 1024 * 1024 {
            return Err(Error::Invalid("bounded queue/row/source-fact limits"));
        }
        Ok(())
    }
}

/// Row supplied by the existing source-window producer for the current camera
/// demand. No geometry is invented when that producer has no original row.
#[derive(Clone)]
/// bank_template: `row` is shared (`Arc`): a re-published row is a reference count, not a deep copy of
/// its JSON (generated rows carry ~45 KB of provenance), and dropping a superseded job frees nothing.
pub struct RequestedWindow { pub key: String, pub row: Arc<Value>, pub priority: Priority }
#[derive(Clone)]
struct Job { key: String, row: Arc<Value>, content: [u8;32], priority: Priority, rank: u64, ticket: Ticket, base: bool }
struct SharedState {
    stopping: bool,
    workers_online: usize,
    fatal: Option<String>,
    desired: BTreeMap<String, Job>,
    pending: BTreeMap<String, Job>,
    active: Vec<Job>,
    delivered: BTreeMap<String,[u8;32]>,
    completed: VecDeque<Event>,
}
struct Shared { state: Mutex<SharedState>, wake: Condvar }
impl Shared {
    fn lock(&self)->Result<std::sync::MutexGuard<'_, SharedState>> {
        self.state.lock().map_err(|_| Error::Poisoned)
    }
}

/// Contains only genuinely cache-ACKed, parsed renderer inputs. It is explicitly
/// NOT GPU resident. Fields cannot be authored by an application to skip append.
pub struct PreparedHandoff {
    pub(crate) window: Window,
    pub(crate) prepared: RendererPrepared,
    pub(crate) preparation_wall: Duration,
    pub(crate) journal_wall: Duration,
    pub(crate) worker: usize,
}
impl PreparedHandoff {
    pub fn window(&self)->&Window { &self.window }
    pub fn preparation_wall(&self)->Duration { self.preparation_wall }
    /// Journal/validation share of the wall time; the rest is renderer parsing.
    pub fn journal_wall(&self)->Duration { self.journal_wall }
    pub fn worker(&self)->usize { self.worker }
    pub fn inputs(&self)->Result<&RendererPrepared> { self.prepared.check()?; Ok(&self.prepared) }
    pub fn into_inputs(self)->Result<RendererPrepared> { self.prepared.check()?; Ok(self.prepared) }
}
pub enum Event {
    Prepared(PreparedHandoff),
    Stale { key: String },
    Failed { key: String, error: Error },
}

/// Reuses exact admitted immutable source snapshots on the one worker. Every
/// validator still performs its live owner/ticket/content checks. Cache keys
/// include the entire Reference; never pathname-only or SHA-name trust.
struct SourceFacts<R> {
    inner: R, entries: BTreeMap<(String,String,u64),(Snapshot,u64)>,
    bytes: u64, cap: u64, clock: u64,
}
impl<R:Resolver> Resolver for SourceFacts<R> {
    fn resolve(&mut self,r:&Reference)->encoded::Result<Snapshot> {
        self.clock=self.clock.saturating_add(1);
        let key=(r.path.clone(),r.sha256.clone(),r.bytes);
        if let Some((snapshot,age))=self.entries.get_mut(&key) {
            *age=self.clock; return Ok(snapshot.clone());
        }
        let snapshot=self.inner.resolve(r)?;
        if snapshot.len()!=r.bytes || snapshot.sha256()!=crate::authority::parse_sha(&r.sha256)? {
            return Err(encoded::Error::Invalid("source resolver reference mismatch"));
        }
        if r.bytes<=self.cap {
            while self.bytes>self.cap-r.bytes {
                let Some(old)=self.entries.iter().min_by_key(|(_,(_,age))|*age).map(|(k,_)|k.clone()) else {break};
                self.bytes-=self.entries.remove(&old).unwrap().0.len();
            }
            self.bytes+=r.bytes;self.entries.insert(key,(snapshot.clone(),self.clock));
        }
        Ok(snapshot)
    }
}

type RefKey = (String, String, u64);
enum PrefetchTask { Expand { key: String, content: [u8; 32], row: Arc<Value> }, Read { key: String, r: Reference } }
#[derive(Default, Clone, Copy, Debug)]
pub struct PrefetchStats { pub hits: u64, pub misses: u64, pub read_bytes: u64, pub cached_bytes: u64, pub peak_cached_bytes: u64, pub dropped_bytes: u64 }
struct PrefetchState {
    tasks: VecDeque<PrefetchTask>, ready: BTreeMap<RefKey, (String, Snapshot)>, inflight: BTreeMap<RefKey, String>,
    expanded: BTreeMap<String, [u8; 32]>, order: Vec<String>, bytes: u64, cap: u64, stopping: bool, stats: PrefetchStats,
    /// Withdrawn snapshots are freed by prefetch threads, never on the publisher.
    graveyard: Vec<Snapshot>,
}
/// Parallel read-and-admit of the exact source References the journal's
/// validator will request next (demand order). Snapshots are admitted (size and
/// SHA-256 verified) by `LocalResolver` on prefetch threads; the journal still
/// performs every validation. Memory is bounded by `cap` bytes.
struct Prefetch { state: Mutex<PrefetchState>, wake: Condvar }
impl Prefetch {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, PrefetchState>> { self.state.lock().map_err(|_| Error::Poisoned) }
    fn rank(order: &[String], key: &str) -> usize { order.iter().position(|k| k == key).unwrap_or(usize::MAX) }
    /// Complete ordered snapshot of undelivered demanded windows.
    fn plan(&self, jobs: Vec<(String, [u8; 32], Arc<Value>)>) -> Result<()> {
        let mut st = self.lock()?;
        let keep: BTreeMap<String, [u8; 32]> = jobs.iter().map(|(k, c, _)| (k.clone(), *c)).collect();
        st.tasks.retain(|t| match t { PrefetchTask::Expand { key, content, .. } => keep.get(key) == Some(content), PrefetchTask::Read { key, .. } => keep.contains_key(key) });
        let mut freed = 0;
        let mut dead = Vec::new();
        st.ready.retain(|_, (k, s)| { let ok = keep.contains_key(k); if !ok { freed += s.len(); dead.push(s.clone()); } ok });
        st.bytes -= freed; st.stats.dropped_bytes += freed; st.graveyard.extend(dead);
        st.expanded.retain(|k, c| keep.get(k) == Some(c));
        for (key, content, row) in jobs.iter() {
            if !st.expanded.contains_key(key) && !st.tasks.iter().any(|t| matches!(t, PrefetchTask::Expand { key: k, .. } if k == key)) {
                st.tasks.push_back(PrefetchTask::Expand { key: key.clone(), content: *content, row: row.clone() });
            }
        }
        st.order = jobs.into_iter().map(|(k, _, _)| k).collect();
        let order = st.order.clone();
        let mut v: Vec<_> = st.tasks.drain(..).collect();
        v.sort_by_key(|t| match t { PrefetchTask::Expand { key, .. } => (Self::rank(&order, key), 0), PrefetchTask::Read { key, .. } => (Self::rank(&order, key), 1) });
        st.tasks = v.into();
        self.wake.notify_all();
        Ok(())
    }
    fn release(&self, key: &str) {
        if let Ok(mut st) = self.lock() {
            let mut freed = 0;
            let mut dead = Vec::new();
            st.ready.retain(|_, (k, s)| { let ok = k != key; if !ok { freed += s.len(); dead.push(s.clone()); } ok });
            st.bytes -= freed; st.stats.dropped_bytes += freed; st.graveyard.extend(dead);
            st.tasks.retain(|t| !matches!(t, PrefetchTask::Read { key: k, .. } if k == key));
            self.wake.notify_all();
        }
    }
    fn stop(&self) { if let Ok(mut st) = self.lock() { st.stopping = true; st.tasks.clear(); self.wake.notify_all(); } }
    fn worker(self: Arc<Self>, validator: WindowValidator) {
        loop {
            let task = {
                let Ok(mut st) = self.lock() else { return };
                loop {
                    if st.stopping { return; }
                    if !st.graveyard.is_empty() {
                        let dead = std::mem::take(&mut st.graveyard);
                        drop(st);
                        drop(dead);
                        st = match self.lock() { Ok(s) => s, Err(_) => return };
                        continue;
                    }
                    let fits = !st.graveyard.is_empty() || match st.tasks.front() { Some(PrefetchTask::Read { r, .. }) => st.bytes == 0 || st.bytes + r.bytes <= st.cap, Some(_) => true, None => false };
                    if fits { break; }
                    st = match self.wake.wait(st) { Ok(s) => s, Err(_) => return };
                }
                let t = st.tasks.pop_front().unwrap();
                if let PrefetchTask::Read { key, r } = &t {
                    let k = (r.path.clone(), r.sha256.clone(), r.bytes);
                    if st.ready.contains_key(&k) || st.inflight.contains_key(&k) { continue; }
                    st.inflight.insert(k, key.clone());
                    st.bytes += r.bytes;
                    st.stats.peak_cached_bytes = st.stats.peak_cached_bytes.max(st.bytes);
                }
                t
            };
            match task {
                PrefetchTask::Expand { key, content, row } => {
                    let refs = validator.prefetch_references(&row).unwrap_or_default();
                    let Ok(mut st) = self.lock() else { return };
                    if st.order.iter().any(|k| *k == key) {
                        st.expanded.insert(key.clone(), content);
                        let at = st.tasks.iter().position(|t| { let k = match t { PrefetchTask::Expand { key, .. } | PrefetchTask::Read { key, .. } => key }; Self::rank(&st.order, k) > Self::rank(&st.order, &key) }).unwrap_or(st.tasks.len());
                        for (i, r) in refs.into_iter().enumerate() { st.tasks.insert(at + i, PrefetchTask::Read { key: key.clone(), r }); }
                    }
                    self.wake.notify_all();
                }
                PrefetchTask::Read { key, r } => {
                    let k = (r.path.clone(), r.sha256.clone(), r.bytes);
                    let result = LocalResolver.resolve(&r);
                    let Ok(mut st) = self.lock() else { return };
                    st.inflight.remove(&k);
                    match result {
                        Ok(snapshot) if st.order.iter().any(|o| *o == key) => { st.stats.read_bytes += r.bytes; st.ready.insert(k, (key, snapshot)); }
                        _ => { st.bytes -= r.bytes; }
                    }
                    self.wake.notify_all();
                }
            }
        }
    }
}
/// Journal-side resolver: consumes prefetched snapshots, waits for an in-flight
/// read of the same Reference, otherwise reads synchronously.
struct PrefetchResolver { prefetch: Arc<Prefetch> }
impl Resolver for PrefetchResolver {
    fn resolve(&mut self, r: &Reference) -> encoded::Result<Snapshot> {
        let k = (r.path.clone(), r.sha256.clone(), r.bytes);
        {
            let mut st = self.prefetch.state.lock().map_err(|_| encoded::Error::Invalid("prefetch poisoned"))?;
            loop {
                if let Some((_, s)) = st.ready.remove(&k) {
                    st.bytes -= s.len(); st.stats.hits += 1; self.prefetch.wake.notify_all();
                    return Ok(s);
                }
                if !st.inflight.contains_key(&k) { break; }
                st = self.prefetch.wake.wait(st).map_err(|_| encoded::Error::Invalid("prefetch poisoned"))?;
            }
            st.stats.misses += 1;
        }
        LocalResolver.resolve(r)
    }
}

/// A single publisher and a single journal worker. The caller owns the existing
/// Authority and all camera/MapSpec policy; the worker never changes that policy.
pub struct Driver {
    authority: Arc<Authority>, validator: WindowValidator, limits: Limits,
    sequence: u64, shared: Arc<Shared>, workers: Vec<JoinHandle<()>>,
    prefetch: Option<(Arc<Prefetch>, Vec<JoinHandle<()>>)>,
}
impl Driver {
    /// Starts background work without doing source IO or waiting for journal
    /// initialization on the caller thread. CacheJournal is constructed INSIDE
    /// the worker because its single-writer ownership is deliberately !Send.
    pub fn start<R:Resolver+Send+'static>(
        authority:Arc<Authority>, validator:WindowValidator, baseline:BaseOwners,
        config:cache::Config, resolver:R, bootstrap:bool, limits:Limits,
    )->Result<Self> {
        let mut once=Some(resolver);
        Self::spawn(authority,validator,baseline,vec![config],move||once.take().expect("one resolver"),bootstrap,limits,None)
    }
    /// One journal writer (the verified active bundle admits exactly one) fed by
    /// `readers` parallel prefetch threads that read and admit the exact source
    /// References of demanded windows in demand order, bounded by `cache_bytes`.
    pub fn start_prefetching(
        authority:Arc<Authority>, validator:WindowValidator, baseline:BaseOwners,
        config:cache::Config, bootstrap:bool, limits:Limits, readers:usize, cache_bytes:u64,
    )->Result<Self> {
        if readers==0||readers>32||cache_bytes<64*1024*1024{return Err(Error::Invalid("bounded prefetch readers/cache"));}
        let p=Arc::new(Prefetch{state:Mutex::new(PrefetchState{tasks:VecDeque::new(),ready:BTreeMap::new(),inflight:BTreeMap::new(),expanded:BTreeMap::new(),order:Vec::new(),bytes:0,cap:cache_bytes,stopping:false,stats:PrefetchStats::default(),graveyard:Vec::new()}),wake:Condvar::new()});
        let mut threads=Vec::new();
        for i in 0..readers{let p2=p.clone();let v=validator.clone();threads.push(thread::Builder::new().name(format!("d2r-map-prefetch-{i}")).spawn(move||p2.worker(v)).map_err(|e|Error::Worker(e.to_string()))?);}
        let p3=p.clone();
        Self::spawn(authority,validator,baseline,vec![config],move||PrefetchResolver{prefetch:p3.clone()},bootstrap,limits,Some((p,threads)))
    }
    pub fn prefetch_stats(&self)->Option<PrefetchStats>{self.prefetch.as_ref().and_then(|(p,_)|p.state.lock().ok().map(|s|{let mut x=s.stats;x.cached_bytes=s.bytes;x}))}
    /// N independent journal workers, each the single writer of its OWN isolated
    /// cache directory and active manifest copy (one Config per worker) over the same Authority, validator
    /// and immutable base owners. A key/content is never prepared by two workers
    /// at once; ordering is (priority, rank, key).
    pub fn start_parallel<R:Resolver+Send+'static>(
        authority:Arc<Authority>, validator:WindowValidator, baseline:BaseOwners,
        configs:Vec<cache::Config>, resolver:impl FnMut()->R, bootstrap:bool, limits:Limits,
    )->Result<Self> {
        if configs.is_empty()||configs.len()>16{return Err(Error::Invalid("bounded source worker count"));}
        Self::spawn(authority,validator,baseline,configs,resolver,bootstrap,limits,None)
    }
    fn spawn<R:Resolver+Send+'static>(
        authority:Arc<Authority>, validator:WindowValidator, baseline:BaseOwners,
        configs:Vec<cache::Config>, mut resolver:impl FnMut()->R, bootstrap:bool, limits:Limits,
        prefetch:Option<(Arc<Prefetch>,Vec<JoinHandle<()>>)>,
    )->Result<Self> {
        limits.check()?;
        if !authority.source().same_owner(validator.source()) {
            return Err(Error::Invalid("canonical authority/validator owner"));
        }
        authority.source().check()?;
        let shared=Arc::new(Shared{state:Mutex::new(SharedState{
            stopping:false,workers_online:0,fatal:None,desired:BTreeMap::new(),
            pending:BTreeMap::new(),active:Vec::new(),delivered:BTreeMap::new(),completed:VecDeque::new(),
        }),wake:Condvar::new()});
        let mut workers=Vec::new();
        for (index,config) in configs.into_iter().enumerate() {
        let s=shared.clone();let a=authority.clone();let v=validator.clone();let baseline=baseline.clone();let resolver=resolver();let pf=prefetch.as_ref().map(|(p,_)|p.clone());
        let worker=thread::Builder::new().name(format!("d2r-map-source-{index}")).spawn(move||{
            let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
                let mut journal=CacheJournal::open(config,a.clone(),v,baseline,bootstrap)?;
                let mut source=SourceFacts{inner:resolver,entries:BTreeMap::new(),bytes:0,cap:limits.source_fact_cache_bytes,clock:0};
                {let mut state=s.lock()?;state.workers_online+=1;s.wake.notify_all();}
                loop {
                    let job={
                        let mut state=s.lock()?;
                        while !state.stopping&&(state.pending.is_empty()||state.completed.len()>=limits.completed) {
                            state=s.wake.wait(state).map_err(|_|Error::Poisoned)?;
                        }
                        if state.stopping {break;}
                        let key=state.pending.values().min_by_key(|j|(j.priority,j.rank,j.key.as_str())).unwrap().key.clone();
                        let job=state.pending.remove(&key).unwrap();
                        state.active.push(job.clone());job
                    };
                    let started=Instant::now();
                    let result=prepare(&a.source(),&mut journal,&mut source,&job);
                    if let Some(p)=&pf{p.release(&job.key);}
                    let mut state=s.lock()?;
                    if let Some(i)=state.active.iter().position(|j|j.key==job.key&&j.content==job.content){state.active.swap_remove(i);}
                    let current=state.desired.get(&job.key).is_some_and(|j|j.content==job.content)
                        && a.source().check_ticket(&job.ticket).is_ok();
                    if state.stopping {break;}
                    let event=if !current {Event::Stale{key:job.key.clone()}} else {
                        match result {
                            Ok(Some((prepared,journal_wall)))=>Event::Prepared(PreparedHandoff{window:Window{key:job.key.clone(),content:job.content},prepared,preparation_wall:started.elapsed(),journal_wall,worker:index}),
                            Ok(None)=>Event::Stale{key:job.key.clone()},
                            Err(error)=>Event::Failed{key:job.key.clone(),error},
                        }
                    };
                    if current {state.delivered.insert(job.key,job.content);}
                    state.completed.push_back(event);s.wake.notify_all();
                }
                Ok::<(),Error>(())
            }));
            let failure=match result{Ok(Ok(()))=>None,Ok(Err(e))=>Some(e.to_string()),Err(_)=>Some("source worker panic; publication withheld".into())};
            if let Ok(mut state)=s.state.lock(){if state.fatal.is_none(){state.fatal=failure;}state.workers_online=state.workers_online.saturating_sub(1);s.wake.notify_all();}
        }).map_err(|e|Error::Worker(e.to_string()))?;
        workers.push(worker);
        }
        Ok(Self{authority,validator,limits,sequence:0,shared,workers,prefetch})
    }
    /// Caller supplies the existing camera footprint's complete prioritized
    /// snapshot. Expensive file acquisition, parsing, append and upload NEVER
    /// run here. Duplicate keys and oversized row metadata refuse atomically.
    pub fn publish(&mut self,sequence:u64,requests:Vec<RequestedWindow>)->Result<()> {
        self.publish_ranked(sequence,requests.into_iter().map(|r|(r,0)).collect())
    }
    /// Same complete snapshot; `rank` orders work within one priority (lower
    /// first), e.g. time-to-visible in milliseconds.
    pub fn publish_ranked(&mut self,sequence:u64,requests:Vec<(RequestedWindow,u64)>)->Result<()> {
        if sequence<=self.sequence{return Err(Error::Authority(crate::authority::Error::Stale));}
        if requests.len()>self.limits.windows{return Err(Error::Invalid("demand window bound"));}
        let mut desired=BTreeMap::new();let mut content=BTreeMap::new();let mut bytes=0usize;
        for (request,rank) in requests {
            if request.key.is_empty()||request.key.len()>512||content.contains_key(&request.key){return Err(Error::Invalid("unique bounded demand key"));}
            bytes=bytes.checked_add(serde_json::to_vec(&*request.row).map_err(encoded::Error::from)?.len()).ok_or(Error::Invalid("row metadata overflow"))?;
            if bytes>self.limits.total_row_bytes{return Err(Error::Invalid("row metadata bound"));}
            let hash=self.validator.demand_content(&request.key,&request.row)?;
            content.insert(request.key.clone(),hash);desired.insert(request.key, (request.row,request.priority,rank,hash));
        }
        let mut state=self.shared.lock()?;
        if state.stopping{return Err(Error::Invalid("driver stopping"));}
        if let Some(error)=&state.fatal{return Err(Error::Worker(error.clone()));}
        self.authority.publish(sequence,content)?;
        let mut jobs=BTreeMap::new();
        for (key,(row,priority,rank,content)) in desired {
            let ticket=self.authority.ticket(&key)?;
            let base=!self.validator.base_rows()[&key].is_null();
            jobs.insert(key.clone(),Job{key,row,priority,rank,content,ticket,base});
        }
        state.pending.retain(|key,j|jobs.get(key).is_some_and(|n|n.content==j.content));
        state.delivered.retain(|key,hash|jobs.get(key).is_some_and(|n|n.content==*hash));
        state.completed.retain(|event|match event {Event::Prepared(h)=>jobs.get(&h.window.key).is_some_and(|n|n.content==h.window.content),_=>false});
        for (key,job) in &jobs {
            let active=state.active.iter().any(|j|j.key==*key&&j.content==job.content&&self.authority.source().check_ticket(&j.ticket).is_ok());
            if !active&&!state.delivered.contains_key(key){state.pending.insert(key.clone(),job.clone());}
        }
        if let Some((p,_))=&self.prefetch{
            let mut ordered:Vec<&Job>=jobs.values().filter(|j|!state.delivered.contains_key(&j.key)).collect();
            ordered.sort_by(|a,b|(a.priority,a.rank,&a.key).cmp(&(b.priority,b.rank,&b.key)));
            p.plan(ordered.into_iter().map(|j|(j.key.clone(),j.content,j.row.clone())).collect())?;
        }
        state.desired=jobs;self.sequence=sequence;self.shared.wake.notify_all();Ok(())
    }
    /// Nonblocking render/update handoff. None also covers a momentarily busy
    /// queue gate; never wait for the source worker or a GPU fence in Update.
    pub fn poll(&mut self)->Result<Option<Event>> {
        let mut state=match self.shared.state.try_lock(){Ok(s)=>s,Err(std::sync::TryLockError::WouldBlock)=>return Ok(None),Err(_)=>return Err(Error::Poisoned)};
        let result=state.completed.pop_front();self.shared.wake.notify_all();
        if result.is_none(){if let Some(error)=&state.fatal{return Err(Error::Worker(error.clone()));}}
        Ok(result)
    }
    pub fn worker_online(&self)->Result<bool>{Ok(self.workers_online()?>0)}
    pub fn workers_online(&self)->Result<usize>{let state=self.shared.lock()?;if let Some(e)=&state.fatal{return Err(Error::Worker(e.clone()));}Ok(state.workers_online)}
    pub fn worker_count(&self)->usize{self.workers.len()}
    pub fn desired(&self)->Result<Vec<(Window,Priority)>> {Ok(self.shared.lock()?.desired.values().map(|j|(Window{key:j.key.clone(),content:j.content},j.priority)).collect())}
    /// Explicit retry after the consumer's previous CPU/upload failure/eviction;
    /// never an automatic failed-source retry loop on every frame.
    pub fn request_again(&mut self,key:&str)->Result<()> {
        let mut state=self.shared.lock()?;let job=state.desired.get(key).ok_or(Error::Invalid("not demanded"))?.clone();
        self.authority.source().check_ticket(&job.ticket)?;
        if state.active.iter().any(|j|j.key==key){return Err(Error::Invalid("already preparing"));}
        state.delivered.remove(key);state.pending.insert(key.into(),job);self.shared.wake.notify_all();Ok(())
    }
    /// Explicit blocking shutdown belongs outside the frame loop. Complete all
    /// source work before dropping its journal/leases; no forced thread kill.
    pub fn shutdown(mut self)->Result<()> {self.stop()?;Ok(())}
    fn stop(&mut self)->Result<()> {
        {let mut s=self.shared.lock()?;s.stopping=true;s.pending.clear();s.desired.clear();self.shared.wake.notify_all();}
        // Driver is the sole demand publisher. Withdrawing does not revoke the
        // externally owned source epoch or reinterpret an applied cache intent.
        if let Some(next)=self.sequence.checked_add(1){let _=self.authority.publish(next,BTreeMap::new());}
        if let Some((p,_))=&self.prefetch{p.stop();}
        for worker in std::mem::take(&mut self.workers){worker.join().map_err(|_|Error::Worker("source worker join panic".into()))?;}
        if let Some((_,threads))=self.prefetch.as_mut(){for t in std::mem::take(threads){let _=t.join();}}
        if let Some(e)=&self.shared.lock()?.fatal{return Err(Error::Worker(e.clone()));}Ok(())
    }
}
impl Drop for Driver {fn drop(&mut self){let _=self.stop();}}

fn prepare<R:Resolver>(source:&SourceCapability,journal:&mut CacheJournal,resolver:&mut R,job:&Job)->Result<Option<(RendererPrepared,Duration)>> {
    let started=Instant::now();
    source.check_ticket(&job.ticket)?;
    // An earlier cancelled append may have persisted an intent. Only the
    // existing recovery validator/writer may resolve it, never a scheduler flag.
    let _=journal.recover(resolver,&mut |_|cache::Action::Continue)?;
    source.check_ticket(&job.ticket)?;
    struct Current<'a,R>{source:&'a SourceCapability,ticket:&'a Ticket,inner:&'a mut R}
    impl<R:Resolver> Resolver for Current<'_,R>{fn resolve(&mut self,r:&Reference)->encoded::Result<Snapshot>{self.source.check_ticket(self.ticket)?;let value=self.inner.resolve(r)?;self.source.check_ticket(self.ticket)?;Ok(value)}}
    let mut current=Current{source,ticket:&job.ticket,inner:resolver};
    let ready:ReadyWindow=if job.base {journal.base_ready(&mut current,&job.key,&job.ticket)?} else {
        match journal.append(&mut current,&job.key,&job.row,&job.ticket,&mut |_|cache::Action::Continue)? {
            Outcome::Ready(ready)=>ready,Outcome::AppliedStale=>return Ok(None),Outcome::NoPending=>return Err(Error::Invalid("append returned no pending")),
        }
    };
    ready.for_demand(&job.ticket)?;
    let journal_wall=started.elapsed();
    Ok(Some((renderer_prep::prepare_renderer(ready,job.ticket.clone())?,journal_wall)))
}

/// Actual render-adapter contract, deliberately separate from cache readiness.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct QueueIdentity {pub device_generation:u64,pub queue:u64}
/// ONE shared allowance for the complete render frame, not one fresh allowance
/// per window. Actual monotonic time is checked before every bounded chunk.
/// Estimates guide admission; they cannot preempt a slow driver call.
pub struct UploadBudget {
    deadline:Instant,bytes_left:u64,initial_bytes:u64,max_chunk_bytes:u64,
}
impl UploadBudget {
    pub fn new(frame_started:Instant,upload_time:Duration,bytes:u64,max_chunk_bytes:u64)->Result<Self>{
        let now=Instant::now();
        if frame_started>now||max_chunk_bytes==0||max_chunk_bytes>16*1024*1024||bytes>1024*1024*1024{return Err(Error::Invalid("bounded frame upload allowance"));}
        let frame_deadline=frame_started.checked_add(Duration::from_nanos(crate::streaming::FRAME_NS)).ok_or(Error::Invalid("frame deadline overflow"))?;
        let upload_deadline=now.checked_add(upload_time).ok_or(Error::Invalid("upload deadline overflow"))?;
        Ok(Self{deadline:frame_deadline.min(upload_deadline),bytes_left:bytes,initial_bytes:bytes,max_chunk_bytes})
    }
    /// The allowance of a frame before the
    /// first presented frame. Nothing is presented yet, so the frame deadline does not apply; the
    /// upload time alone bounds it (the window still pumps its messages between priming frames).
    pub fn priming(upload_time:Duration,bytes:u64,max_chunk_bytes:u64)->Result<Self>{
        let now=Instant::now();
        if max_chunk_bytes==0||max_chunk_bytes>16*1024*1024||bytes>1024*1024*1024{return Err(Error::Invalid("bounded priming upload allowance"));}
        let deadline=now.checked_add(upload_time).ok_or(Error::Invalid("upload deadline overflow"))?;
        Ok(Self{deadline,bytes_left:bytes,initial_bytes:bytes,max_chunk_bytes})
    }
    pub fn has_time(&self)->bool{Instant::now()<self.deadline}
    pub fn bytes_left(&self)->u64{self.bytes_left}
    pub fn charged_bytes(&self)->u64{self.initial_bytes-self.bytes_left}
    pub fn try_chunk(&mut self,bytes:u64,estimate:Duration)->bool{
        let now=Instant::now();
        if bytes==0||bytes>self.max_chunk_bytes||bytes>self.bytes_left||estimate.is_zero()
            || now>=self.deadline||self.deadline.saturating_duration_since(now)<estimate{return false;}
        self.bytes_left-=bytes;true
    }
}
/// # Safety
/// Implementors must bind identity to the actual shared render device/queue,
/// retain ALL source/staging/GPU owners across unknown completion, and return a
/// Resident only after the same submission fence succeeds. coverage() must test
/// the supplied CURRENT camera/source coverage; it is not a caller-written flag.
/// Fault/unknown completion must retain owners, not report ready or drop pending.
/// Pending/Retiring destruction must transfer unknown in-flight ownership to a
/// safe completion custodian; dropping this wrapper cannot release it early.
/// begin/begin_retire retain ownership before any fallible submitted operation.
pub unsafe trait RenderQueue {
    type Pending;type Resident;type Retiring;
    fn identity(&self)->QueueIdentity;
    /// ONLY retain/enqueue and cheap bookkeeping. No IO/decode/hash, blocking
    /// resource creation, whole-window upload or fence wait on this call.
    fn begin(&mut self,inputs:RendererPrepared)->Result<Self::Pending>;
    /// Before EVERY bounded upload chunk call budget.try_chunk; defer on false.
    /// Share the same mutable frame budget across all windows. Nonblocking fence
    /// observation only; poll(Wait) and whole-window preparation are forbidden.
    fn poll(&mut self,pending:&mut Self::Pending,budget:&mut UploadBudget)->Result<Option<Self::Resident>>;
    fn coverage(&self,current:&[Window],resident:&[(&Window,&Self::Resident)])->Result<bool>;
    /// Reject retirement of the actual active view; retain through last draw fence.
    fn begin_retire(&mut self,window:&Window,resident:&Self::Resident)->Result<Self::Retiring>;
    fn poll_retire(&mut self,retiring:&mut Self::Retiring)->Result<bool>;
}
/// Order in which [`Uploads::pump_first`] offers the budget: the pending keys named in `first`
/// (first occurrence, in that order), then the remaining pending keys in key order.
fn pump_order<'a>(pending:impl Iterator<Item=&'a String>,first:&[String])->Vec<String>{
    let pending:std::collections::BTreeSet<&String>=pending.collect();
    let mut seen=std::collections::BTreeSet::new();
    let mut order:Vec<String>=first.iter().filter(|k|pending.contains(k)&&seen.insert(*k)).cloned().collect();
    order.extend(pending.into_iter().filter(|k|!seen.contains(*k)).cloned());
    order
}
#[cfg(test)]
mod pump_order_tests{
    use super::pump_order;
    fn s(v:&[&str])->Vec<String>{v.iter().map(|x|x.to_string()).collect()}
    /// Named pending uploads come first in the caller's order; the others follow in
    /// key order; names that are not pending and repeats are skipped.
    #[test]
    fn named_first_then_key_order(){
        let pending=s(&["16-32","48-0","64-80","80-48"]);
        assert_eq!(pump_order(pending.iter(),&s(&["80-48","99-99","64-80","80-48"])),s(&["80-48","64-80","16-32","48-0"]));
    }
    /// Without names the order is the key order `pump` always used.
    #[test]
    fn no_names_is_key_order(){
        let pending=s(&["64-80","16-32","48-0"]);
        assert_eq!(pump_order(pending.iter(),&[]),s(&["16-32","48-0","64-80"]));
    }
}
/// bank_template P3 (S6): what a resident or retiring upload keeps of its source. `Source` until
/// the caller has bound every domain of the window ([`Uploads::drop_source`]), then the
/// payload-free `Token`, which answers the same demand check.
enum Held{Source(RendererPrepared),Token(PreparedToken)}
impl Held{
    fn check(&self)->renderer_prep::Result<()>{match self{Held::Source(s)=>s.check(),Held::Token(t)=>t.check()}}
    fn source(&self)->Option<&RendererPrepared>{match self{Held::Source(s)=>Some(s),Held::Token(_)=>None}}
}
/// Maximum supported size of an upload ownership ledger.
pub const MAX_UPLOAD_WINDOWS: usize = 4096;

/// Owns submitted handles until the render adapter reports actual completion.
/// No numeric fence, GPU resource or ReadyWindow can be fabricated by this type.
pub struct Uploads<Q:RenderQueue> {
    queue:Q,identity:QueueIdentity,
    pending:BTreeMap<String,(Window,RendererPrepared,Q::Pending)>,
    resident:BTreeMap<String,(Window,Held,Q::Resident)>,
    retiring:Vec<(Held,Q::Retiring)>,
    maximum:usize,
}
impl<Q:RenderQueue> Uploads<Q> {
    pub fn new(queue:Q,maximum:usize)->Result<Self>{if maximum==0||maximum>MAX_UPLOAD_WINDOWS{return Err(Error::Invalid("upload queue bound"));}let identity=queue.identity();Ok(Self{queue,identity,pending:BTreeMap::new(),resident:BTreeMap::new(),retiring:Vec::new(),maximum})}
    fn check(&self)->Result<()>{if self.queue.identity()!=self.identity{return Err(Error::Invalid("render device/queue generation changed; retain pending owners"));}Ok(())}
    pub fn begin(&mut self,h:PreparedHandoff)->Result<()> {
        self.check()?;h.prepared.check()?;
        self.enqueue(h.window, h.prepared)
    }
    /// Re-upload a retained genuine RendererPrepared (prepared-window cache)
    /// after GPU eviction. Its live source ticket must name exactly `window`.
    pub fn begin_cached(&mut self,window:Window,prepared:RendererPrepared)->Result<()> {
        self.check()?;prepared.check()?;
        let t=prepared.ticket()?;if t.key()!=window.key||t.content()!=window.content{return Err(Error::Invalid("cached source/window ticket mismatch"));}
        self.enqueue(window, prepared)
    }
    fn enqueue(&mut self, window: Window, prepared: RendererPrepared) -> Result<()> {
        if self.pending.contains_key(&window.key)||self.resident.contains_key(&window.key){return Err(Error::Invalid("window upload already owned"));}
        if self.owned_count() >= self.maximum {
            return Err(Error::UploadCapacity);
        }
        let pending=self.queue.begin(prepared.clone())?;
        self.pending.insert(window.key.clone(),(window,prepared,pending));Ok(())
    }
    pub fn pump(&mut self,budget:&mut UploadBudget)->Result<usize>{self.pump_first(budget,&[])}
    /// `pump` with the budget offered to the pending uploads named in
    /// `first` (in that order, e.g. the caller's class/rank order) before the other pending ones
    /// (key order, as `pump`). `pump` offered it in key order only, so a visible window whose
    /// key sorts late waited behind ring windows that sort early.
    pub fn pump_first(&mut self,budget:&mut UploadBudget,first:&[String])->Result<usize>{
        self.check()?;let mut done=Vec::new();
        for key in pump_order(self.pending.keys(),first){if !budget.has_time(){break;}let(_,_,pending)=self.pending.get_mut(&key).unwrap();if let Some(resident)=self.queue.poll(pending,budget)?{done.push((key,resident));}}
        let count=done.len();for(key,resident)in done{let(w,source,_)=self.pending.remove(&key).unwrap();self.resident.insert(key,(w,Held::Source(source),resident));}
        self.poll_retiring(|| budget.has_time())?;
        Ok(count)
    }
    /// Read-only access to the actual render adapter for draw-domain factories.
    pub fn queue(&self)->&Q{&self.queue}
    /// Completed (fence-observed) upload owned by this queue, if any.
    /// bank_template P3: `None` too once [`Self::drop_source`] released the window's source; see
    /// [`Self::is_resident`] / [`Self::resident_token`] for the residency itself.
    pub fn resident(&self,key:&str)->Option<(&Window,&RendererPrepared,&Q::Resident)>{self.resident.get(key).and_then(|(w,s,r)|Some((w,s.source()?,r)))}
    /// Completed upload, with or without its source.
    pub fn is_resident(&self,key:&str)->bool{self.resident.contains_key(key)}
    /// Completed upload and the payload-free check of its source (with or without the source).
    pub fn resident_token(&self,key:&str)->Option<(&Window,PreparedToken,&Q::Resident)>{self.resident.get(key).map(|(w,s,r)|(w,match s{Held::Source(p)=>p.token(),Held::Token(t)=>t.clone()},r))}
    /// bank_template P3 (S6): the caller bound every domain of a resident window; keep only the
    /// payload-free token so the window's CPU payload can be freed. Returns whether a source was
    /// released. A window without its source cannot be bound again: retire and re-produce it.
    pub fn drop_source(&mut self,key:&str)->bool{
        let Some((_,held,_))=self.resident.get_mut(key) else{return false};
        let Held::Source(s)=held else{return false};
        let t=s.token();*held=Held::Token(t);true
    }
    /// Resident windows whose source was released by [`Self::drop_source`].
    pub fn sourceless(&self,key:&str)->bool{self.resident.get(key).is_some_and(|(_,s,_)|s.source().is_none())}
    pub fn resident_windows(&self)->Vec<Window>{self.resident.values().map(|(w,_,_)|w.clone()).collect()}
    pub fn is_owned(&self,key:&str)->bool{self.pending.contains_key(key)||self.resident.contains_key(key)}
    pub fn pending_count(&self)->usize{self.pending.len()}
    /// Read-only view of the pending uploads (key, backend pending owner) for diagnostics.
    pub fn pending_entries(&self)->impl Iterator<Item=(&String,&Q::Pending)>{self.pending.iter().map(|(k,(_,_,p))|(k,p))}
    pub fn resident_count(&self)->usize{self.resident.len()}
    pub fn retiring_count(&self)->usize{self.retiring.len()}
    /// Owners charged to the queue, including windows whose last-use fence has not completed.
    pub fn owned_count(&self) -> usize {
        self.pending_count() + self.resident_count() + self.retiring_count()
    }
    /// Reap observed retirement fences even when the frame's upload budget is exhausted.
    pub fn reap_retired(&mut self) -> Result<()> {
        self.check()?;
        self.poll_retiring(|| true)
    }
    fn poll_retiring(&mut self, has_time: impl Fn() -> bool) -> Result<()> {
        let mut i = 0;
        while i < self.retiring.len() && has_time() {
            if self.queue.poll_retire(&mut self.retiring[i].1)? {
                self.retiring.swap_remove(i);
            } else {
                i += 1;
            }
        }
        Ok(())
    }
    /// Withdraws queued/in-flight uploads whose window left the CURRENT demand.
    /// Dropping a Pending hands unknown submitted work to the backend custodian
    /// (RenderQueue safety contract); no residency or charge is released early.
    pub fn withdraw_pending(&mut self,demanded:&[Window])->Result<usize>{
        self.check()?;
        let keys:Vec<_>=self.pending.iter().filter(|(_,(w,_,_))|!demanded.contains(w)).map(|(k,_)|k.clone()).collect();
        for key in &keys{self.pending.remove(key);}
        Ok(keys.len())
    }
    /// This is the only view-adoption condition. Old coverage stays with the
    /// caller until all CURRENT inputs, completed uploads and coverage pass.
    pub fn can_adopt(&self,required:&[Window])->Result<bool>{
        self.check()?;if required.is_empty(){return Ok(false);}
        for window in required{let Some((actual,held,_))=self.resident.get(&window.key)else{return Ok(false)};if actual!=window{return Ok(false);}held.check()?;}
        let resident:Vec<_>=self.resident.values().map(|(w,_,r)|(w,r)).collect();
        self.queue.coverage(required,&resident)
    }
    /// Called only after the actual renderer has adopted another covered view.
    /// The unsafe backend still rejects active-view retirement and supplies the
    /// actual last-use fence; old ownership remains charged while retiring.
    pub fn retire_unused(&mut self,protected:&[Window])->Result<usize>{
        self.check()?;
        let keys:Vec<_>=self.resident.iter().filter(|(_, (w,_,_))|!protected.contains(w)).map(|(k,_)|k.clone()).collect();
        for key in &keys {
            self.retire_resident(key)?;
        }
        Ok(keys.len())
    }
    /// Retire a window the caller has already unbound, even if it remains in lower-priority demand.
    pub fn retire(&mut self, key: &str) -> Result<()> {
        self.check()?;
        self.retire_resident(key)
    }
    fn retire_resident(&mut self, key: &str) -> Result<()> {
        let Some((window, _, resident)) = self.resident.get(key) else {
            return Ok(());
        };
        let retiring = self.queue.begin_retire(window, resident)?;
        let (_, source, _) = self.resident.remove(key).unwrap();
        self.retiring.push((source, retiring));
        Ok(())
    }
}
