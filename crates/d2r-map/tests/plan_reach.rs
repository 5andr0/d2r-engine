//! The neighbour-strip guard of `PiecePlanes::check_reach` is a corridor rule. In placement-plan mode the whole
//! plan is piece 0 without neighbours, so a plan wider than the 640 HD strip keeps its planes (own test binary: the plan
//! extent is a process-wide setting).
use d2r_map::generation::piece_reflections::PiecePlanes;
use d2r_map::generation::world::set_plan_tiles;

#[test]
fn plan_piece_zero_planes_reach_any_width() {
    let wide = |index| PiecePlanes { index, placed: vec![], x_range: Some([0.0, 2398.6194]) };
    // Corridor mode (plan extent not set yet): the guard refuses piece 0 reaching x 2398.6 (strip -640..1280).
    assert!(wide(0).check_reach().is_err());
    set_plan_tiles([400, 160]).unwrap();
    // Plan mode: piece 0 is the whole plan.
    wide(0).check_reach().unwrap();
    // Other indices keep the guard (never built in plan mode; unchanged rule).
    assert!(wide(1).check_reach().is_err());
}
