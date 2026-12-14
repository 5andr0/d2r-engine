# Iridia phase 0 corpus diagnostics

This standalone tool inventories original source programs and existing caller
contracts. It does not admit shaders to the runtime, modify production caches,
load a native compiler, or create a GPU device. Root owns baseline adoption.

The frozen baseline is MAIN `69d9662d37f7758edb9a090470bf56f3f0d50b12`.
Evidence is local and ignored under
`artifacts/rust-migration192/iridia50/baseline54`; original bytes remain in the
existing ignored corpus42 source directory. Do not commit those payloads.

## Denominators

| Scope | Count | Qualification |
| --- | ---: | --- |
| Installed named shader resources | 162 | All rehashed; unnamed CASC completeness is unproved |
| Unique full original DXBC containers | 6,938 | 10,847 occurrences; 6,918 unique token streams |
| Unique stages | 2,350 VS / 4,564 PS / 22 CS / 1 HS / 1 DS | Program identity uses the full container hash |
| Historical published baseline | 24 programs / 28 profile-stage cases | Preserved as historical evidence |
| Current source constructors | 24 programs / 30 profile-stage cases | Mixed35 adds two caller stages beyond the old header |
| Extended source candidates | 30 distinct programs | Adds Terrain's four and Foliage's two; does not register them |

Water base, Waves26 and Mixed35 are three caller profiles sharing original VS/PS
programs. Rock base and UNIT are two sharing their programs. Instance witnesses
do not add programs. Terrain's three pixel caller profiles share one pixel
program. Production profiles, outputs, permutations, fixtures and draw instances
are separate counts.

## Evidence and classifications

`TRIAL_VERIFIED01.json` authenticates retained trial hashes, all 6,938 slices and
the exact corpus/result join. The retained trial reported 6,706 CPU-valid WGSL,
230 pixel validation failures and two tessellation-stage emission refusals.
Its early failures omitted notes and interface metadata.

`CONSTRUCTORS01.json` comes from pure metadata constructors in `src/main.rs`.
`PROFILE_SOURCE_AUTH04.json` authenticates the exact resource hash, slice hash,
container bounds and actual token stage at all 30 constructor offsets plus the
six separate Terrain/Foliage offsets. These 36 source cases share 30 programs;
the canonical corpus representative need not use the same duplicate offset.
`CALLER_CONTRACTS01.json` joins all 30 current cases to 32 distinct retained
canonical metadata identities across 43 receipts. Reflected minimum CB sizes
are not automatically actual bound CB extents.

`CB_EXTENTS_SUPPLEMENT02.json` separately authenticates Resource52's later
source-enforced retained host extents for all 30 caller stages / 97 CBs. This
closes that specific metadata gap without altering the earlier frozen baseline.
It does not establish current device uploads or new compiler readiness.

`BASELINE_INVENTORY01.json` pins all 162 original resources, 31 existing transform
modules, exact source/profile/caller identities, renderer48 contracts, and
separate Terrain/Foliage evidence. It records root adoption as pending. Legacy
Ice/Terrain GPU fixtures remain reference evidence; they do not validate Iridia,
Metal, live-game data, or Bevy integration. Terrain's retained full GPU fixture
uses the earlier light/glow input, not the later no-waypoint/current-world input.

`SAMPLING_REGRESSION01.json` records the complete frozen Sampling51 pass:

- 6,936 CPU-valid WGSL and explicit HS/DS emission refusals.
- All 6,706 formerly passing WGSL hashes unchanged.
- Exactly 230 formerly failing pixel programs repaired at 2,300 sites, each with
  source-evidenced positive-zero exact LOD on an ordinary depth-array sample.
- All 30 current caller stages / 24 programs CPU-valid.
- Notes now visible on 3,007 programs; typed-buffer, storage-format and device
  requirements need explicit contracts and can overlap.

CPU-valid output is diagnostic evidence. It is not `Ready`, source-fidelity
approval, a resource contract, or a device result. HS/DS require explicit family
composition. No absent view, format, CB extent, sampler, provider, base-instance
value or host behavior may be invented to force a pass.

## Tools

- `verify_trial.py`: retained trial, corpus and original slice authentication.
- `verify_profile_sources.py`: exact profile-specific slice and token-stage checks.
- `collect_contracts.py`: exact retained legacy caller metadata collection.
- `build_inventory.py`: tiered baseline and transform inventory.
- `compare_sampling.py`: complete old/new hash comparison and repair evidence.
- `compare_adapter.py`: every integrated result/inventory hash, original source
  reauthentication and comparison with the completed sampling pass.
- `run_batches.py`: bounded JSONL probe batches; immutable run identity.
- `run_adapter_cases.py`: bounded single-case core adapter protocol; exclusive
  output writer lock, exact source identity checking, resumable results and
  per-case source inventory/result hashes.
- `test_batches.py`: timeout and incomplete-run controls.
- `test_adapter.py`: boundary-stop and immutable-resume controls.

The Sampling51 run is frozen at `regression-sampling51-run01`, with `RUN_PLAN01`
and its pinned sources. The initial debug adapter run has `CORE_RUN_PLAN01`,
its immutable core11 executable and `core-run-source01`; it was checkpointed
incomplete after 175 recorded cases and one naturally completed child.
`CORE_RELEASE_RUN_PLAN03` separately pins the optimized build from the exact same
frozen core11 source and dependencies, a new runner identity and a fresh output
directory. The debug results were not resumed under the release identity.
Only one child runs at a time. Each child has a finite timeout; failed outputs
and stderr are retained. A single-case run has a 512 MiB metadata budget, with
the existing baseline build accounted separately under a planned 1 GiB total.
No OS process-memory cap is claimed. Preserve the writer lock after a crash and
verify its PID is dead before manual recovery. Resume requires the exact same
cases, executable, runner, helpers, pins and bounds. Corrupt partial JSONL fails
closed. Missing child results remain explicit failures and cannot count as a
complete diagnostic run.

The v2 single-case runner checks `STOP_REQUESTED.json` at a case boundary, after
recording the running child's natural completion. A requested stop is incomplete,
not a shader failure. The original debug core11 run was checkpointed for an
exact-source optimized replacement; it must not be reported as a full run.

The constructor build is standalone, locked, offline and uses Rust 1.99.1:

```text
cargo +1.99.1 build --manifest-path tools/iridia-corpus/Cargo.toml --locked --offline --jobs 2
```

Use an exclusive build target. Build/source freezes and command
receipts live in baseline54. GPL approval and distribution obligations are
recorded in `docs/rust/IRIDIA_LICENSE_DECISION.md`.
