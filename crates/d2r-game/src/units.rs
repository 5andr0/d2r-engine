//! Original-game length units used by gameplay code.
//!
//! * 1 sub-tile = 2/3 yard ("each sub-tile is a 2/3 yard by 2/3 yard (2 foot by
//!   2 foot) square"; skill radii are given in yards and stored in sub-tiles):
//!   <https://www.theamazonbasin.com/wiki/index.php/Radius>.
//! * 1 sub-tile = 2 HD world units (`HDUnitsPerSubtile: 2` in
//!   `artifacts/sorc-walk-cast155/run163/speed-rate-proof163.json`; 1 tile =
//!   5 sub-tiles = 10 HD units in `wiki/Technical/Minimap overlay.md` and the
//!   BMCOL collision grids, "2 HD units per subtile" in
//!   `wiki/Technical/Blood Moor endless map assembly.md`).
//! * Therefore 1 yard = 1.5 sub-tiles = 3 HD world units.
//! * Original player run speed: Run 9 path velocity 2304 -> 0.5625 sub-tiles per
//!   tick x 2 HD units x 25 ticks/s = 28.125 HD units/s = 9.375 yd/s
//!   (`speed-rate-proof.json`, `d2r_render::map_terrain::RUN_HD_UNITS_PER_SECOND`).

/// HD world units per sub-tile (original data, see module docs).
pub const HD_UNITS_PER_SUBTILE: f32 = 2.0;
/// Yards per sub-tile (Amazon Basin "Radius" page, see module docs).
pub const YARDS_PER_SUBTILE: f32 = 2.0 / 3.0;
/// HD world units per yard: 2 / (2/3) = 3.
pub const HD_UNITS_PER_YARD: f32 = 3.0;
/// Original player run speed in HD world units per second.
pub const RUN_HD_UNITS_PER_SECOND: f32 = 28.125;

/// Converts yards to HD world units.
pub const fn yards(y: f32) -> f32 {
    y * HD_UNITS_PER_YARD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yard_conversion_matches_cited_sources() {
        assert_eq!(HD_UNITS_PER_SUBTILE / YARDS_PER_SUBTILE, HD_UNITS_PER_YARD);
        assert_eq!(yards(5.0), 15.0);
        // Run speed 28.125 HD/s = 14.0625 sub-tiles/s = 9.375 yd/s.
        assert_eq!(RUN_HD_UNITS_PER_SECOND / HD_UNITS_PER_YARD, 9.375);
    }
}
