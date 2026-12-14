//! clientload shared_tsv (root 2026-11-29, report 17 decision (ii) and report 18 decision 3): one parse per table per
//! load, with shared (borrowed) rows.
//!
//! Why: every cast plan builder reads and parses its excel tables again (cast `tsv_rows`). One runtime build
//! parsed the 270 KB skills.txt about 159 times, missiles.txt 69 times and monstats.txt 38 times; on the host the
//! parses took 7.8 s of 17.6 s, and under load class plans took 10.8-20.9 s. A copying memo (report 17,
//! `tsvmemo`) gained nothing: cloning `Vec<BTreeMap<String, String>>` costs as much as parsing it.
//!
//! Now `tsv_rows` returns [`Rows`], an `Arc` of the parsed rows. While a [`Load`] scope lives (cast
//! `build_cast_state`, the prepared conversion), equal table bytes give the same `Arc`, without a parse or a copy. The key
//! is the bytes' length and hash; a hit also compares the bytes, so a changed file is parsed again. The last scope's
//! end drops the cache (the callers keep their own `Arc`s). Outside a scope every call parses, as before. Callers
//! use the rows through `Deref` (`iter`, `len`, indexing, `&rows` as `&[Row]`); a caller that needs owned rows
//! clones them.
//!
//! Owned `into_iter()` (tests, a few one-row lookups) clones the rows only while they are shared.
//!
//! `D2R_TSV_SHARE=0`: every call parses, as before. AUTHORED host policy; the rows are the same either way.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// One table row: header -> trimmed cell.
pub type Row = BTreeMap<String, String>;
/// The parsed rows of one table, shared. Reads go through `Deref` to `[Row]`; `for r in &rows` borrows; an owned
/// `into_iter()` moves the rows out when this is the only holder, else clones them (callers that keep a few rows
/// should borrow and clone those rows only).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows(Arc<Vec<Row>>);
impl Rows {
    fn new(rows: Vec<Row>) -> Self {
        Self(Arc::new(rows))
    }
    /// The same parse (one `Arc`).
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        Arc::ptr_eq(&a.0, &b.0)
    }
}
impl std::ops::Deref for Rows {
    type Target = [Row];
    fn deref(&self) -> &[Row] {
        &self.0
    }
}
impl<'a> IntoIterator for &'a Rows {
    type Item = &'a Row;
    type IntoIter = std::slice::Iter<'a, Row>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for Rows {
    type Item = Row;
    type IntoIter = std::vec::IntoIter<Row>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::try_unwrap(self.0).unwrap_or_else(|a| (*a).clone()).into_iter()
    }
}

pub const ENV: &str = "D2R_TSV_SHARE";

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).map_or(true, |v| v.trim() != "0"))
}

#[derive(Default)]
struct Cache {
    tables: HashMap<(usize, u64), Vec<(Box<[u8]>, Rows)>>,
    /// loadperf build 57: shared parsed JSON values inside a `Load` scope (e.g. `missiles.json`).
    jsons: HashMap<(usize, u64), Vec<(Box<[u8]>, serde_json::Value)>>,
    parses: usize,
    hits: usize,
}

static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<Cache>> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

/// While one lives (on any thread), equal table bytes share one parse.
pub struct Load {
    #[allow(dead_code)]
    game_tsv: d2r_game::skills::TsvScope,
}
impl Load {
    pub fn enter() -> Self {
        if ACTIVE.fetch_add(1, Ordering::SeqCst) == 0 && on() {
            *cache() = Some(Cache::default());
        }
        Self { game_tsv: d2r_game::skills::TsvScope::enter() }
    }
}
impl Drop for Load {
    fn drop(&mut self) {
        if ACTIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            if let Some(c) = cache().take() {
                let kb: usize = c.tables.values().flatten().map(|(b, _)| b.len()).sum::<usize>() / 1024;
                println!("906 tsv: {} table parses, {} shared ({} tables, {kb} KB of text); {ENV}=0: parse each call", c.parses, c.hits, c.tables.values().map(Vec::len).sum::<usize>());
            }
        }
    }
}

fn key(bytes: &[u8]) -> (usize, u64) {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    (bytes.len(), h.finish())
}

/// The rows of `bytes`: shared inside a [`Load`] scope, else `parse`d.
pub fn rows(bytes: &[u8], parse: fn(&[u8]) -> Vec<Row>) -> Rows {
    if ACTIVE.load(Ordering::SeqCst) == 0 || !on() {
        return Rows::new(parse(bytes));
    }
    let key = key(bytes);
    {
        let mut g = cache();
        let Some(c) = g.as_mut() else { return Rows::new(parse(bytes)) };
        if let Some(rows) = c.tables.get(&key).and_then(|v| v.iter().find(|(b, _)| **b == *bytes)).map(|(_, r)| r.clone()) {
            c.hits += 1;
            return rows;
        }
    }
    // Parsed outside the lock; two threads may parse the same table once each, the first insert wins.
    let rows = Rows::new(parse(bytes));
    let mut g = cache();
    let Some(c) = g.as_mut() else { return rows };
    c.parses += 1;
    let slot = c.tables.entry(key).or_default();
    if let Some((_, r)) = slot.iter().find(|(b, _)| **b == *bytes) {
        return r.clone();
    }
    slot.push((bytes.into(), rows.clone()));
    rows
}

/// loadperf build 57: `serde_json::from_slice` memoized inside a [`Load`] scope
/// (avoids re-parsing `missiles.json` / shared overlay JSONs hundreds of times per cast build).
/// Off when `D2R_CAST_PLAN_MEMO=0` or `D2R_TSV_SHARE=0`.
pub fn json(bytes: &[u8]) -> Result<serde_json::Value, serde_json::Error> {
    let on = on() && std::env::var("D2R_CAST_PLAN_MEMO").map_or(true, |v| v.trim() != "0");
    if ACTIVE.load(Ordering::SeqCst) == 0 || !on {
        return serde_json::from_slice(bytes);
    }
    let key = key(bytes);
    {
        let g = cache();
        if let Some(c) = g.as_ref()
            && let Some(v) = c.jsons.get(&key).and_then(|list| list.iter().find(|(b, _)| **b == *bytes)).map(|(_, v)| v.clone())
        {
            return Ok(v);
        }
    }
    let val: serde_json::Value = serde_json::from_slice(bytes)?;
    let mut g = cache();
    if let Some(c) = g.as_mut() {
        let slot = c.jsons.entry(key).or_default();
        if !slot.iter().any(|(b, _)| **b == *bytes) {
            slot.push((bytes.into(), val.clone()));
        }
    }
    Ok(val)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(b: &[u8]) -> Vec<Row> {
        vec![BTreeMap::from([("text".to_string(), String::from_utf8_lossy(b).into_owned())])]
    }

    /// Inside a scope equal bytes share one `Arc` and other bytes do not. (Outside a scope every call parses; that is
    /// not asserted here because other tests' builds may hold a scope at the same time.)
    #[test]
    fn tsv_shares_equal_tables_inside_a_load_only() {
        let _load = Load::enter();
        let x = rows(b"tsv1316 test a", parse);
        let y = rows(b"tsv1316 test a", parse);
        let z = rows(b"tsv1316 test b", parse);
        assert!(Rows::ptr_eq(&x, &y), "one parse per table per load");
        assert!(!Rows::ptr_eq(&x, &z));
        assert_eq!(*x, *Rows::new(parse(b"tsv1316 test a")), "the same rows");
        let owned: Vec<Row> = y.into_iter().collect();
        assert_eq!(owned, parse(b"tsv1316 test a"), "an owned iteration of shared rows clones them");
        assert_eq!(x.len(), 1, "the cache still holds the rows");
    }
}
