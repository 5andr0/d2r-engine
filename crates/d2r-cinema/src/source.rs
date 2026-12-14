//! Installed game files for the cinema screens. Movies and their sounds are streamed out of the installed CASC
//! storage once into a cache keyed by the game build and read from there (never held whole in memory); small files
//! come from GameFiles when active, else the storage (`CascSource::locate`). Tests may point `D2R_CINEMA_DIR` at a
//! folder holding `data/...`.

use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// Where a file's bytes come from.
#[derive(Clone, Debug)]
pub enum Bytes {
    /// a file on disk (the GameFiles mirror or a test folder)
    File(PathBuf),
    /// the whole file in memory (read from the CASC storage)
    Memory(Arc<[u8]>),
}

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

impl Bytes {
    pub fn reader(&self) -> Result<Box<dyn ReadSeek>, String> {
        Ok(match self {
            Bytes::File(p) => Box::new(std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?)),
            Bytes::Memory(b) => Box::new(std::io::Cursor::new(b.clone())),
        })
    }
    pub fn read_all(&self) -> Result<Vec<u8>, String> {
        match self {
            Bytes::File(p) => std::fs::read(p).map_err(|e| format!("{}: {e}", p.display())),
            Bytes::Memory(b) => Ok(b.to_vec()),
        }
    }
}

/// The movie cache: `<GameFiles cache>/media1300` beside the GameFiles mirror (`<cache>/game`), else
/// `<D2RES cache>/media1300` (`%LOCALAPPDATA%\D2RES\cache\media1300`, `~/Library/Caches/D2RES/media1300`,
/// or `$XDG_CACHE_HOME/d2res/media1300`). `D2R_CINEMA_CACHE` overrides it.
pub fn media_cache() -> PathBuf {
    if let Some(d) = std::env::var_os("D2R_CINEMA_CACHE").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    if let Some(parent) = d2r_assets::gamefiles::active().and_then(|g| g.mirror().parent().map(PathBuf::from)) {
        return parent.join("media1300");
    }
    d2r_assets::app_paths::media_cache_dir()
}

/// True for the files [`locate`] always streams into [`media_cache`]: the movies and their sounds (24 to 534 MB).
pub fn is_media(rel: &str) -> bool {
    let r = rel.to_ascii_lowercase();
    r.ends_with(".webm") || r.ends_with(".flac")
}

/// The installation's build key: the first 8 bytes of the `.build.info` SHA-256 in hex (`CascSource::build_key`).
/// Computed once per process.
pub fn build_key() -> Result<&'static str, String> {
    static K: OnceLock<Result<String, String>> = OnceLock::new();
    K.get_or_init(|| {
        let game = d2r_assets::casc::CascSource::locate_game();
        d2r_assets::casc::CascSource::build_key(&game).map(|k| k[..8].iter().map(|b| format!("{b:02x}")).collect()).map_err(|e| e.0)
    })
    .as_ref()
    .map(|s| s.as_str())
    .map_err(|e| e.clone())
}

/// Where [`locate`] keeps extracted media file `rel`: `<media_cache>/<build key>/<rel>`. A game patch changes the
/// build key, so a patched movie is extracted again (and the other builds' folders are removed then).
pub fn cached_path(rel: &str) -> Result<PathBuf, String> {
    Ok(media_cache().join(build_key()?).join(rel))
}

/// The bytes of installed file `rel` (`data/...`). Blocks while a file is extracted: call it off the frame thread for
/// movies and sounds.
///
/// Media ([`is_media`]) are extracted once through `CascSource::open_media` and `extract_to` into
/// [`cached_path`]: streamed chunk by chunk (at most a few MiB in memory), written as `.part~` and renamed only after
/// the storage reader verified every chunk checksum and the full content key; then streamed from that file. Other
/// (small) files come from GameFiles (its mirror) or the installed storage in memory.
pub fn locate(rel: &str) -> Result<Bytes, String> {
    if let Some(dir) = std::env::var_os("D2R_CINEMA_DIR") {
        let p = PathBuf::from(dir).join(rel);
        return if p.is_file() { Ok(Bytes::File(p)) } else { Err(format!("{rel}: not in D2R_CINEMA_DIR")) };
    }
    if is_media(rel) {
        let cached = cached_path(rel)?;
        if cached.is_file() {
            return Ok(Bytes::File(cached));
        }
        return extract_media(rel, &cached).map_err(|e| format!("{rel}: media extraction: {e}"));
    }
    match d2r_assets::gamefiles::active() {
        Some(g) => g.read(rel).map(|b| Bytes::Memory(b.into())).map_err(|e| format!("{rel}: {e}")),
        None => {
            let mut c = media().lock().map_err(|_| "casc lock".to_string())?;
            match storage(&mut c) {
                Ok(s) => s.read_raw(rel).map(|b| Bytes::Memory(b.into())).map_err(|e| e.0),
                Err(e) => Err(format!("{rel}: no game file source ({e})")),
            }
        }
    }
}

type Storage = Option<Result<d2r_assets::casc::CascSource, String>>;

/// The one installed storage of this module (`CascSource::open_media`: the movies' admissions; small files read
/// as with the prototype limits).
fn media() -> &'static Mutex<Storage> {
    static C: OnceLock<Mutex<Storage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn storage(c: &mut Storage) -> Result<&mut d2r_assets::casc::CascSource, String> {
    if c.is_none() {
        let game = d2r_assets::casc::CascSource::locate_game();
        *c = Some(d2r_assets::casc::CascSource::open_media(&game).map_err(|e| e.0));
        // the first open of this process removes the other builds' extracted media
        if let Ok(build) = build_key() {
            prune(build);
        }
    }
    c.as_mut().unwrap().as_mut().map_err(|e| e.clone())
}

/// Removes what is not the current build's folder from [`media_cache`]: other builds' folders and the files of the
/// first, unkeyed layout (`<media_cache>/data`). Only this module writes there.
fn prune(build: &str) {
    let root = media_cache();
    let Ok(rows) = std::fs::read_dir(&root) else { return };
    for row in rows.flatten() {
        let name = row.file_name().to_string_lossy().to_string();
        let old_build = name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit()) && name != build;
        if (old_build || name == "data") && row.path().is_dir() {
            let _ = std::fs::remove_dir_all(row.path());
        }
    }
}

fn extract_media(rel: &str, dst: &std::path::Path) -> Result<Bytes, String> {
    let mut c = media().lock().map_err(|_| "media lock".to_string())?;
    // another thread may have extracted it while this one waited
    if dst.is_file() {
        return Ok(Bytes::File(dst.to_path_buf()));
    }
    let s = storage(&mut c)?;
    if let Some(d) = dst.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = dst.with_extension("part~");
    let written = (|| {
        let f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        s.extract_to(rel, &mut w).map_err(|e| e.0)?;
        let f = w.into_inner().map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.sync_all().map_err(|e| format!("{}: {e}", tmp.display()))?;
        drop(f);
        std::fs::rename(&tmp, dst).map_err(|e| format!("{}: {e}", dst.display()))
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(Bytes::File(dst.to_path_buf()))
}

/// Whole file `rel`.
pub fn read(rel: &str) -> Result<Vec<u8>, String> {
    locate(rel)?.read_all()
}
