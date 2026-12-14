//! Unbounded signed window keys. A window is 16x16 tiles = 160 HD units; the key
//! names its minimum corner in tiles as `X-Z` (decimal, optional leading `-`).
use super::{Result, invalid};
use serde_json::{Value, json};
use std::fmt;

/// Tile coordinate bound keeping HD bounds (tiles * 10) exact in JSON doubles.
const LIMIT: i64 = 1 << 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowKey {
    pub x: i64,
    pub z: i64,
}
impl WindowKey {
    pub fn new(x: i64, z: i64) -> Result<Self> {
        if x % 16 != 0 || z % 16 != 0 || x.abs() > LIMIT || z.abs() > LIMIT {
            return invalid("window key: tile multiple of 16 within bound");
        }
        Ok(Self { x, z })
    }
    /// Canonical form only (`-16-0`, `224-16`, `-16--32`); `-0`, `+16`, leading
    /// zeros and whitespace are refused so one window has exactly one key.
    pub fn parse(s: &str) -> Result<Self> {
        let split = s
            .char_indices()
            .skip(1)
            .find(|(_, c)| *c == '-')
            .map(|(i, _)| i)
            .ok_or(crate::encoded::Error::Invalid("window key separator"))?;
        let (a, b) = (&s[..split], &s[split + 1..]);
        let number = |t: &str| -> Result<i64> {
            let digits = t.strip_prefix('-').unwrap_or(t);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return invalid("window key digits");
            }
            t.parse().map_err(|_| crate::encoded::Error::Invalid("window key range"))
        };
        let key = Self::new(number(a)?, number(b)?)?;
        if key.to_string() != s {
            return invalid("noncanonical window key");
        }
        Ok(key)
    }
    /// `[x0, z0, x1, z1]` in HD units, the same convention as the pinned rows.
    pub fn bounds(&self) -> [i64; 4] {
        [self.x * 10, self.z * 10, (self.x + 16) * 10, (self.z + 16) * 10]
    }
    pub fn bounds_json(&self) -> Value {
        json!(self.bounds())
    }
}
impl fmt::Display for WindowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.x, self.z)
    }
}
