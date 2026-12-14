//! Shared gameplay units, movement, and collision utilities.

pub mod missile_collision;
pub mod missile_unit_hit;
pub mod objcol;
pub mod path;
pub mod client_route; // The connected client's route to a target behind a wall
pub mod click_path; // The point a human click sends (the local player path end)
pub mod rng;
pub mod skills;
pub mod teleport_rules; // Teleport moves the caster (D2R_TELEPORT_MOVE=0 off)
pub mod units;
pub mod free_line; // The free-line test between two units (mask 0x804)
pub mod walk_step; // The server's walk along a path with its per-step collision stop
pub mod walkability;
