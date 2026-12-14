//! Minimal tab-separated reader for original `data/global/excel/*.txt` tables.
//!
//! Matches the generator scripts' `csv.DictReader(delimiter='\t')` usage: the first line
//! is the header; every following non-empty line maps header names to raw string fields.

use std::collections::HashMap;

pub(crate) struct ExcelTable {
    pub rows: Vec<HashMap<String, String>>,
}

impl ExcelTable {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let header: Vec<String> = lines
            .next()
            .ok_or("empty excel table")?
            .split('\t')
            .map(str::to_owned)
            .collect();
        let mut rows = Vec::new();
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let mut row = HashMap::new();
            for (k, v) in header.iter().zip(line.split('\t')) {
                row.insert(k.clone(), v.to_owned());
            }
            rows.push(row);
        }
        Ok(Self { rows })
    }
}

pub(crate) fn field<'a>(row: &'a HashMap<String, String>, name: &str) -> &'a str {
    row.get(name).map(String::as_str).unwrap_or("")
}

pub(crate) fn int_field(row: &HashMap<String, String>, name: &str) -> Result<i32, String> {
    let v = field(row, name);
    v.trim()
        .parse::<i32>()
        .map_err(|e| format!("excel field {name}={v:?}: {e}"))
}
