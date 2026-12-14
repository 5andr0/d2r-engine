use super::{Advance, Catalogue, Cell, Frontier, Placement, Planner, Side, Spec, Start};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicU64, Ordering},
};

/// Persistent sparse piece index. One small commit file makes a whole motif
/// visible, including both fork descendants. The renderer's caches can evict
/// older geometry without retaining its placement metadata in memory.
pub struct Journal {
    path: PathBuf,
    _writer: File,
    access: Mutex<()>,
    publication: RwLock<()>,
    revision: AtomicU64,
    catalogue: Arc<Catalogue>,
    start: Start,
    roots: BTreeMap<Cell, Vec<Frontier>>,
    seed: u64,
}

impl Journal {
    pub fn open(path: &Path, spec: &Spec, catalogue: Arc<Catalogue>) -> Result<Self, String> {
        let start = Start::validate(spec, &catalogue)?;
        let mut roots = BTreeMap::<Cell, Vec<Frontier>>::new();
        for root in Planner::new(&catalogue, spec.seed).roots(&start)? {
            let cell = root.next.neighbour(root.forward.opposite())?;
            roots.entry(cell).or_default().push(root);
        }
        fs::create_dir_all(path).map_err(|err| err.to_string())?;
        let writer = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.join("writer.lock"))
            .map_err(|err| err.to_string())?;
        writer
            .try_lock()
            .map_err(|err| format!("journal already has a writer or lock failed: {err}"))?;
        let mut digest = Sha256::new();
        digest.update(b"d2r-hybrid1264-journal-v1");
        digest.update(serde_json::to_vec(spec).map_err(|err| err.to_string())?);
        for mask in 0..16 {
            for id in catalogue.variants_for(mask) {
                digest.update(
                    serde_json::to_vec(catalogue.variant(id).unwrap())
                        .map_err(|err| err.to_string())?,
                );
            }
        }
        let identity = digest.finalize();
        let header = path.join("identity");
        if let Some(saved) = read_file(&header)? {
            if saved.as_slice() != &identity[..] {
                return Err(
                    "hybrid journal belongs to a different spec, seed or catalogue".to_owned(),
                );
            }
        } else {
            write_atomic(&header, &identity)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            _writer: writer,
            access: Mutex::new(()),
            publication: RwLock::new(()),
            revision: AtomicU64::new(0),
            catalogue,
            start,
            roots,
            seed: spec.seed,
        })
    }

    pub fn start(&self) -> Cell {
        self.start.position()
    }

    pub(super) fn is_authored(&self, cell: Cell) -> bool {
        self.start.source_at(cell).is_some()
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn lookup(&self, cell: Cell) -> Result<Option<Placement>, String> {
        let _published = self.publication.read().map_err(|err| err.to_string())?;
        self.lookup_inner(cell)
    }

    pub(crate) fn lookup_neighbours(&self, centre: Cell) -> Result<Vec<Option<Placement>>, String> {
        let _published = self.publication.read().map_err(|err| err.to_string())?;
        (0..9)
            .map(|i| self.lookup_inner(super::neighbour_at(centre, i)))
            .collect()
    }

    pub fn frontiers(&self, cell: Cell) -> Result<Vec<Frontier>, String> {
        let _published = self.publication.read().map_err(|err| err.to_string())?;
        let mut result = Vec::new();
        if let Some(roots) = self.roots.get(&cell) {
            for root in roots {
                if self.lookup_inner(root.next)?.is_none() {
                    result.push(root.clone());
                }
            }
        } else if let Some(entry) = self.lookup_inner(cell)? {
            if let Some(exit) = entry.exit {
                if self.lookup_inner(exit.next)?.is_none() {
                    result.push(exit);
                }
            }
        }
        Ok(result)
    }

    /// Prepare the deterministic proposal without changing the world. The
    /// returned value can drive bounded background terrain and collision work.
    pub fn plan(&self, from: &Frontier) -> Result<Advance, String> {
        Planner::new(&self.catalogue, self.seed).advance(from, false)
    }

    /// Publish only if this request still has the same demand generation and
    /// exposed predecessor. Returns false for stale or duplicate work.
    pub fn commit(
        &self,
        advance: &Advance,
        prepared_generation: u64,
        current_generation: u64,
    ) -> Result<bool, String> {
        if prepared_generation != current_generation {
            return Ok(false);
        }
        self.commit_guarded(advance, || Some(()))
    }

    pub(crate) fn commit_guarded<G>(
        &self,
        advance: &Advance,
        permit: impl FnOnce() -> Option<G>,
    ) -> Result<bool, String> {
        let _access = self.access.lock().map_err(|err| err.to_string())?;
        let from = &advance.from;
        if self.lookup_inner(from.next)?.is_some() {
            return Ok(false);
        }
        let previous = from.next.neighbour(from.forward.opposite())?;
        let generated = self.lookup_inner(previous)?.and_then(|p| p.exit).as_ref() == Some(from);
        let authored = self
            .roots
            .get(&previous)
            .is_some_and(|roots| roots.contains(from));
        if !generated && !authored {
            return Ok(false);
        }
        if *advance != self.plan(from)? {
            return Err("proposal differs from the deterministic source plan".to_owned());
        }
        self.check_seams(advance)?;
        let txn = self.index_path("commits", from.next);
        if txn.exists() {
            return Err("committed advance is missing its index reference".to_owned());
        }
        for placement in &advance.placements {
            write_atomic(
                &self.index_path("cells", placement.cell),
                &encode_cell(from.next),
            )?;
        }
        let bytes = serde_json::to_vec(advance).map_err(|err| err.to_string())?;
        let temporary = write_stage(&txn, &bytes)?;
        let Some(_permit) = permit() else {
            return Ok(false);
        };
        let _published = self.publication.write().map_err(|err| err.to_string())?;
        fs::rename(temporary, &txn).map_err(|err| format!("{}: {err}", txn.display()))?;
        self.revision.fetch_add(1, Ordering::Release);
        Ok(true)
    }

    fn lookup_inner(&self, cell: Cell) -> Result<Option<Placement>, String> {
        if let Some(variant) = self.start.source_at(cell) {
            return Ok(Some(Placement {
                cell,
                variant: variant.to_owned(),
                exit: None,
            }));
        }
        let Some(pointer) = read_file(&self.index_path("cells", cell))? else {
            return Ok(None);
        };
        let key = decode_cell(&pointer).ok_or("invalid hybrid journal pointer")?;
        let Some(bytes) = read_file(&self.index_path("commits", key))? else {
            return Ok(None);
        };
        let txn: Advance = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
        if txn.from.next != key {
            return Err("hybrid journal commit identity mismatch".to_owned());
        }
        let found = txn
            .placements
            .into_iter()
            .find(|p| p.cell == cell)
            .ok_or("hybrid journal pointer missing from commit")?;
        Ok(Some(found))
    }

    fn check_seams(&self, advance: &Advance) -> Result<(), String> {
        for placement in &advance.placements {
            let cell = placement.cell;
            if self.lookup_inner(cell)?.is_some() {
                return Err(format!("overlapping continuation at {cell:?}"));
            }
            let variant = self
                .catalogue
                .variant(&placement.variant)
                .ok_or("unknown continuation source")?;
            for side in Side::ALL {
                let adjacent = cell.neighbour(side)?;
                let edge = variant.edge(side);
                let within = advance.placements.iter().find(|p| p.cell == adjacent);
                let existing = if within.is_none() {
                    self.lookup_inner(adjacent)?
                } else {
                    None
                };
                if let Some(other) = within.or(existing.as_ref()) {
                    let other = self
                        .catalogue
                        .variant(&other.variant)
                        .ok_or("unknown adjoining source")?;
                    if edge != other.edge(side.opposite()) {
                        return Err(format!(
                            "incompatible continuation seam at {cell:?} {side:?}"
                        ));
                    }
                } else if !edge.walking.is_empty()
                    && !placement
                        .exit
                        .as_ref()
                        .is_some_and(|exit| exit.forward == side && exit.next == adjacent)
                {
                    return Err(format!("unreserved source opening at {cell:?} {side:?}"));
                }
            }
        }
        Ok(())
    }

    fn index_path(&self, kind: &str, Cell([x, z]): Cell) -> PathBuf {
        self.path
            .join(kind)
            .join(format!("{:x}", x.div_euclid(64)))
            .join(format!("{:x}", z.div_euclid(64)))
            .join(format!("{x:x}-{z:x}"))
    }
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = write_stage(path, bytes)?;
    fs::rename(temp, path).map_err(|err| format!("{}: {err}", path.display()))
}

fn write_stage(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let write = || -> io::Result<PathBuf> {
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension("writing");
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(temp)
    };
    write().map_err(|err| format!("{}: {err}", path.display()))
}

fn encode_cell(Cell([x, z]): Cell) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&x.to_le_bytes());
    bytes[8..].copy_from_slice(&z.to_le_bytes());
    bytes
}

fn decode_cell(bytes: &[u8]) -> Option<Cell> {
    if bytes.len() != 16 {
        return None;
    }
    Some(Cell([
        i64::from_le_bytes(bytes[..8].try_into().unwrap()),
        i64::from_le_bytes(bytes[8..].try_into().unwrap()),
    ]))
}
