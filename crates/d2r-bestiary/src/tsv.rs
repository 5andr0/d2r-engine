//! Tab-separated original tables (first row = column names, Latin-1 text), the same parse rule as
//! `d2r_audio::tables::Tsv`; columns are matched ignoring case (the installed headers spell some
//! slots in mixed case, `Rav` / `Lav`). Empty cells read as 0 in [`Tsv::int`] (the compiled table).
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Tsv {
    cols: HashMap<String, usize>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Tsv {
    pub fn parse(bytes: &[u8]) -> Self {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        let mut it = text.lines();
        let header: Vec<String> = it.next().map(|h| h.split('\t').map(|c| c.trim().trim_start_matches('\u{feff}').trim_start_matches("\u{ef}\u{bb}\u{bf}").to_owned()).collect()).unwrap_or_default();
        let mut cols = HashMap::new();
        for (i, c) in header.iter().enumerate() {
            cols.entry(c.to_ascii_lowercase()).or_insert(i);
        }
        let rows = it.filter(|l| !l.trim().is_empty()).map(|l| l.split('\t').map(|c| c.trim().to_owned()).collect()).collect();
        Self { cols, header, rows }
    }
    pub fn has(&self, col: &str) -> bool {
        self.cols.contains_key(&col.to_ascii_lowercase())
    }
    pub fn col(&self, col: &str) -> Option<usize> {
        self.cols.get(&col.to_ascii_lowercase()).copied()
    }
    /// Cell text ("" for a missing column or a short row).
    pub fn get(&self, row: usize, col: &str) -> &str {
        match (self.rows.get(row), self.col(col)) {
            (Some(r), Some(c)) => r.get(c).map_or("", |s| s.as_str()),
            _ => "",
        }
    }
    /// Integer cell; empty or missing = 0; unparsable = 0 (the cell text stays visible through [`Self::get`]).
    pub fn int(&self, row: usize, col: &str) -> i32 {
        let v = self.get(row, col);
        v.parse::<i32>().or_else(|_| v.parse::<f64>().map(|f| f as i32)).unwrap_or(0)
    }
    /// Integer cell, `None` for a missing column (so "unknown" can be told from 0).
    pub fn int_opt(&self, row: usize, col: &str) -> Option<i32> {
        self.has(col).then(|| self.int(row, col))
    }
    pub fn flag(&self, row: usize, col: &str) -> bool {
        let v = self.get(row, col);
        !v.is_empty() && v != "0"
    }
    /// First row whose `col` equals `value` (ignoring case).
    pub fn find(&self, col: &str, value: &str) -> Option<usize> {
        let c = self.col(col)?;
        self.rows.iter().position(|r| r.get(c).is_some_and(|v| v.eq_ignore_ascii_case(value)))
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}
