//! Queue ownership for the caster, standard facts and extra facts workers of one scene.
use std::io;
use std::sync::{Arc, Mutex, RwLock, Weak, mpsc};
use std::thread::{self, JoinHandle};

type Worker = JoinHandle<Result<(), String>>;

pub struct Ingress<T> {
    gate: Arc<RwLock<()>>,
    sender: Weak<mpsc::Sender<T>>,
}

impl<T> Clone for Ingress<T> {
    fn clone(&self) -> Self {
        Self { gate: self.gate.clone(), sender: self.sender.clone() }
    }
}

impl<T> Ingress<T> {
    pub fn send(&self, item: T) -> Result<(), mpsc::SendError<T>> {
        let _admitted = self.gate.read().unwrap_or_else(|e| e.into_inner());
        match self.sender.upgrade() {
            Some(tx) => tx.send(item),
            None => Err(mpsc::SendError(item)),
        }
    }
}

// Only the owner holds strong input senders. Escaped callbacks hold revocable handles.
#[derive(Default)]
pub struct SceneWorkers {
    gate: Arc<RwLock<()>>,
    inputs: Vec<Box<dyn Send + Sync>>,
    closed: bool,
    children: Spawner,
}

#[derive(Default)]
pub struct Spawner {
    jobs: Arc<Mutex<Vec<Worker>>>,
}

impl Spawner {
    pub fn spawn(&self, name: String, work: impl FnOnce(&Spawner) -> Result<(), String> + Send + 'static) -> io::Result<()> {
        let child = Spawner { jobs: self.jobs.clone() };
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let job = thread::Builder::new().name(name).spawn(move || work(&child))?;
        jobs.push(job);
        Ok(())
    }
}

impl SceneWorkers {
    pub fn construct<T, E>(build: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E>
    where E: std::fmt::Display + From<String> {
        let mut owner = Self::default();
        match build(&mut owner) {
            Ok(value) => Ok(value), // The completed scene holds the owner.
            Err(cause) => match owner.finish() {
                Ok(()) => Err(cause),
                Err(retire) => Err(format!("{cause}; scene workers: {retire}").into()),
            },
        }
    }

    pub fn channel<T: Send + 'static>(&mut self) -> io::Result<(Ingress<T>, mpsc::Receiver<T>)> {
        if self.closed {
            return Err(io::Error::other("scene input has closed"));
        }
        let (tx, rx) = mpsc::channel();
        let owner = Arc::new(tx);
        let ingress = Ingress { gate: self.gate.clone(), sender: Arc::downgrade(&owner) };
        self.inputs.push(Box::new(owner));
        Ok((ingress, rx))
    }

    pub fn spawner(&self) -> &Spawner { &self.children }

    pub fn close_inputs(&mut self) {
        let _cut = self.gate.write().unwrap_or_else(|e| e.into_inner());
        self.closed = true;
        self.inputs.clear();
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.close_inputs();
        let mut errors = Vec::new();
        loop {
            let jobs = std::mem::take(&mut *self.children.jobs.lock().unwrap_or_else(|e| e.into_inner()));
            if jobs.is_empty() { break; }
            for job in jobs {
                let name = job.thread().name().unwrap_or("scene worker").to_owned();
                match job.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => errors.push(format!("{name}: {e}")),
                    Err(_) => errors.push(format!("{name} panicked")),
                }
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.join(", ")) }
    }
}

impl Drop for SceneWorkers {
    fn drop(&mut self) {
        if let Err(e) = self.finish() { eprintln!("scene worker retirement: {e}"); }
    }
}

/// All cleanup expressions are evaluated, even if an earlier cleanup failed.
pub fn outcomes<const N: usize>(checks: [Result<(), String>; N]) -> Result<(), String> {
    let errors: Vec<_> = checks.into_iter().filter_map(Result::err).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
}

pub fn failed(cause: impl std::fmt::Display, cleanup: Result<(), String>) -> String {
    match cleanup {
        Ok(()) => cause.to_string(),
        Err(e) => format!("{cause}; {e}"),
    }
}
