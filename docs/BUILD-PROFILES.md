# Build profiles

Three Cargo profiles exist in the engine, client and es workspaces. They share one rule: **release is the
only profile for ZIPs, release gates, GPU gates and timing measurements.** The iteration profiles exist for the
edit, build and test loop.

| profile | use | settings over release |
|---|---|---|
| `release` | ZIPs, `release_gate.py`, GPU gates, performance measurements | the canonical profile: opt-level 3, 16 codegen units, crate-local ThinLTO, no incremental |
| `iter` | everyday edit / build / test / run loop | incremental, 256 codegen units and no crate-local ThinLTO for the path crates; dependencies keep release's 16 units |
| `fastrelease` | timing runs between canonical release measurements | incremental, 256 codegen units for the path crates; keeps crate-local ThinLTO |

All three keep opt-level 3, no debug assertions and no overflow checks, with the same features. Shader paths and
floating-point semantics are those of release; Rust never enables fast-math. `iter` code is slightly slower than
release because ThinLTO is off. Use it to check behaviour, never to measure performance.

## How Cargo applies them

- Cargo reads profiles only from the root manifest of the workspace being built. Each of the engine, client and
  es workspaces therefore defines its own `iter`. In the client and es workspaces the engine crates are not
  workspace members, so `[profile.iter.package."*"]` (16 units) would reach them. The client's profile names
  the large engine crates (`d2r-render`, the render crates below it and `d2r-map`) to give them the 256 units of the
  workspace crates. The render crates, lowest first: `d2r-render-core`, `d2r-render-map`, `d2r-render-display`,
  `d2r-render-actor`, `d2r-render-scene`, `d2r-render-skills`, then `d2r-render`.
- `incremental` only affects path crates. Registry and git dependencies never build incrementally, so sccache
  keeps caching them. sccache passes incremental compiles through uncached, so the edited crates are not cached.
  That costs little, because incremental compilation already reuses their previous work.
- The `CARGO_INCREMENTAL` environment variable overrides every profile. The VPS `env.sh` exports
  `CARGO_INCREMENTAL=0`, so before `d2-build` unset it for `iter` and `fastrelease`, VPS builds never ran
  incrementally, even with these profiles.
- Executables land in `target/<triple>/iter/` (or `fastrelease/`), not `release/`, so an iteration build
  never replaces the release exes a gate reads.

## Use

```text
cargo build --profile iter -p d2r-render --features map-viewer
cargo test  --profile iter -p d2r-render --lib --features map-viewer
cargo test  --profile iter -p d2r-render-core -p d2r-render-map -p d2r-render-display -p d2r-render-actor -p d2r-render-scene -p d2r-render-skills -p d2r-render --lib --features map-viewer   # all render tests
python tools/d2.py vps-build --profile iter --what tests      # d2r-client: VPS build with the iter profile
```

`d2.py vps-build --profile` accepts `release` (default), `iter`, `fastrelease` and `dev`. Its exes are not for
`release_gate.py` or a ZIP.

## Measurements (VPS, 8 jobs, sccache warm, 2026-12-10)

Method (`lane-timing-v4.sh`):

- Steps:
  - C: the d2r-client build, `--features world`.
  - R: `cargo test --no-run -p d2r-render --lib --features map-viewer`.
- Each incremental step adds one `pub const` to one d2r-render file, so the crate's metadata changes as after a
  real edit and its dependents rebuild. Then it rebuilds C and R and reverts the file:
  - particles: `map_particles/batch.rs`
  - worldhost: `world_host/camp_fx.rs`
  - classfx: `classfx/aura.rs`
  - cows: `map_cows/companion_bear.rs`
  - terrain: `map_terrain.rs`
  - grass: `map_grass.rs`
- The six-area run used engine main and client build/iter-profile (main plus the client `iter` profile; release is
  unchanged by it).
- Jobs: release ce-20261210T043243Z-tmain-rel, iter ce-20261210T043243Z-tmain-iter. Each started with an
  untimed warm-up build of the committed tree. The VPS was shared with other builds, so expect about ±10%.

| step | release (s) | iter (s) |
|---|---|---|
| C incr particles / worldhost / classfx / cows / terrain / grass | 211.3 / 211.7 / 222.8 / 222.3 / 214.3 / 201.7 | 26.1 / 25.7 / 25.4 / 26.9 / 24.2 / 22.0 |
| R incr particles / worldhost / classfx / cows / terrain / grass | 180.7 / 188.9 / 184.0 / 182.0 / 179.3 / 181.7 | 21.4 / 26.9 / 22.5 / 22.2 / 22.5 / 21.3 |

An edit anywhere in d2r-render costs about 215 s for the client and 183 s for the test lib in release. With `iter`
it costs about 25 s and 23 s, roughly an 8x speed-up.

The first measurement, on an earlier engine revision across five areas (release ce-20261210T013206Z-before-code, iter
ce-20261210T031616Z-iter-v1), gave the same picture: C about 210 s to 23 s, R about 185 s to 21 s. Clean builds
there took C 319.0 s (release) and 259.7 s (iter, dependencies sccache-cold for the new profile), R 225.6 s and
216.3 s.

Variant tested and rejected: `iter` with `opt-level = 1` for d2r-render (job ce-20261210T031616Z-iter-o1,
`--config profile.iter.package.d2r-render.opt-level=1`).

| step | iter, d2r-render at opt-level 1 (s) |
|---|---|
| C incr particles / worldhost / classfx / cows / terrain | 28.5 / 25.4 / 23.4 / 23.1 / 25.1 |
| R incr particles / worldhost / classfx / cows / terrain | 21.8 / 21.4 / 20.8 / 21.7 / 21.2 |

It is no faster: the incremental rebuild is dominated by work other than optimisation. It would also change the
generated code against release. `iter` keeps opt-level 3.

Tests built with `iter` pass like release builds. On the VPS, f-engine built the six-area run's revision twice
(`cargo build --workspace --features d2r-render/map-viewer --tests --examples --keep-going`) with `release`
(job ce-20261210T041845Z-mainrel, 401 s) and with `iter` (ce-20261210T041845Z-mainiter, 46 s after the
five-area revision's `iter` build). Both have 0 errors and 300 executables. The 165 test executables of each ran on the Windows
host with the same harness and translator:

| build | passed / failed / ignored |
|---|---|
| release | 3447 / 21 / 713 |
| iter | 3451 / 17 / 713 |

The `iter` failures are a subset of the release failures. The four extra release failures are the
`map_cows::companions::incoming` tests, which depend on the host and also pass or fail between release runs.
