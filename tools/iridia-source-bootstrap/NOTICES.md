# Dependency provenance and notices

The packages below are official crates.io releases. The engine builds them from the `d2r` branches of
our forks (see [README.md](README.md)): the upstream commit each archive was published from (its
`.cargo_vcs_info.json`), plus the authored edits as one commit per edit set. Until the switch the
edits were replayed from `*.edits.json` over the archives pinned below by SHA-256; the crate sources on
the `d2r` branches equal those replayed trees (exceptions in README.md). No upstream source is vendored
in this repository.

| Package | Version | Declared licence | Official archive SHA-256 |
| --- | --- | --- | --- |
| iridia | 0.5.0 | GPL-3.0-or-later | `57705f4c0ace24dd5236014c8506f368e9784275cad83596368a40138bed28f8` |
| iridia-dxbc | 0.5.0 | GPL-3.0-or-later | `43f5fdb162bf0867c740575ba085deed773bb54f2484fabeac64d97e971235b2` |
| iridia-ir | 0.5.0 | GPL-3.0-or-later | `637a77a4aa95fd797f6e80ca015e973feec7a7f0d2d6a97d0e10117f170dab14` |
| naga | 30.0.1 | MIT OR Apache-2.0 | `a616d2fb8c89516ac2723a581f69d6c18576046bed761bd6b305e5618e6ae130` |
| primase-naga | 30.0.1 | MIT OR Apache-2.0 | `64db6f77483f8d3fb74c4a7b8925b87e05b8a0a603ff4439500ec6393083d8bd` |
| wgpu | 30.0.1 | MIT OR Apache-2.0 | `527ccdf43dd5b2e8676eed9984ce00e2bbb0a1b85b70c1969dcb6cd2eb55ab9e` |
| wgpu-core | 30.0.1 | MIT OR Apache-2.0 | `14c018fce9b6270aa203c2fdd56f3cce996713534bd757e4ea58c8560b121f14` |
| wgpu-hal | 30.0.1 | MIT OR Apache-2.0 | `b6b7fb58561a792bc237628ba0792e332de418fefe145f13b5ed8201e6d52f58` |
| wgpu-types | 30.0.1 | MIT OR Apache-2.0 | `99dad6f1fbdbbdb4c278a6508b059d44688f5cebddf78d005a46a31340269286` |
| rusty_alloc | 2.7.0 | MIT | `81be9fa001e73cc4fcb616e290eeca792f2dab35bcf1bfc0b1a90f3cf1040e9e` |

Every license/notice file of these packages is unchanged on the `d2r` branches (the forks carry the upstream repository licences). The three Iridia packages declare GPL-3.0-or-later; the iridia repository's `LICENSE` is the GPL text. Naga, Primase Naga, wgpu, wgpu-core, wgpu-hal and wgpu-types retain their MIT and Apache notice files; rusty_alloc's archive has none, so its MIT text is kept as `d2r-client/RUSTY_ALLOC-LICENSE`. Original package metadata is preserved except for the authored manifest edits named in the fork commits.

Downloaded sources, build outputs, identity records and source maps stay outside the authored repository. The existing native codec header referenced by project source is a baseline build input, not a new vendored dependency delivered by this change.

## Authored edit provenance: precise-control series

The authored edits added by the prerequisite 575-830 lineage (bit-exact copies and shifts, raw
loads, selections, explicit-LOD samples) and by the 849-865 precise-control series stay authored
project changes over the pinned official archives above. No upstream source is vendored, and the
retained MIT/Apache notice files of naga and primase-naga and the GPL notice files of the Iridia
packages are unchanged. The edits are recorded in `naga-30.0.1.edits.json`,
`primase-naga-30.0.1.edits.json`, `iridia-0.5.0.edits.json` and `iridia-dxbc-0.5.0.edits.json`;
`iridia-ir` is unchanged. Measurement records behind these edits are kept outside the repository.

| Step | Control or rule |
| --- | --- |
| 849 | precise `round_ni` (`FloorF32NoRefactoringV1`) |
| 849b | float source modifiers on precise add/mul/dp |
| 849c | exact immediate move bits |
| 865a | precise `lt` (`LessF32NoRefactoringV1`) |
| 865b | precise `movc` as an uncontrolled raw conditional move |
| 865c | precise temp-to-temp `mov`; carrier rule R2 (CARRIER_RULE870) in the SPIR-V writer with its import round-trip; tolerance class `ToleranceF32NoRefactoringV1` (sincos, rsq, div) |
| 865d | precise `frc` from exhaustive D3D12 WARP measurements; carrier rules R3 (strict bitcasts) and R4 (`AddF32StrictV1`, add_sat) |
| 865e | precise `max` from D3D12 WARP measurements; WGSL diagnostic `NotRepresentableInWgsl` |
| 881 | vertex result structure laid out again when a consumer retype would overlap the next member; a retype for a consumer input that is declared but never read is no approximation note |
| 879b | test-only manifest edits of iridia and iridia-dxbc: official `iridia-dxbc`/`iridia-exec` 0.5.0 dev-dependencies the upstream tests import, and `test = false` on the ten upstream tests that need `iridia-dxil`/`iridia-mojo` |

The dp4 lowering is unchanged pending the 877 measurements.

## Authored edit provenance: D3D12 native bundles (bundles1253)

`wgpu-core-30.0.1.edits.json` and `wgpu-hal-30.0.1.edits.json` add D3D12 native bundles: a wgpu
render bundle whose commands are state, root arguments and direct draws is recorded once into a
D3D12 bundle command list through the same hal calls the replay makes, and is then executed with
one `ExecuteBundle`. `D2R_NATIVE_BUNDLE1253=0` restores the upstream replay. The wgpu-hal edits
also carry the per-call timing used by the frame timeline (`D2R_TIMELINE1253`, off by default).
These are authored project changes over the pinned official archives; no upstream source is
vendored, and the retained MIT/Apache notice files of wgpu-core and wgpu-hal are unchanged.

## Authored edit provenance: rusty_alloc thread exit

`rusty_alloc-2.7.0.edits.json` changes `src/init.rs` of rusty_alloc 2.7.0 (MIT; repository
`https://github.com/remade-with-rust/rusty_alloc`, commit `155e3c0f7ceaca074b4eadd0daa66a621cd96d33`,
path `crates/rusty_alloc`, per the archive's `.cargo_vcs_info.json`). Only the world client uses the
crate (through `rusty_alloc-api`); the engine workspace lists it in the generated block and records it
as an unused patch. On Windows the allocator's thread-exit hook is an FLS callback, which runs before
the FLS key from which std (1.98 and later) runs `thread_local!` destructors; a heap such a destructor
created stayed with the dead thread. The edit adds a final hook in the `.CRT$XLY` TLS callback (where
upstream mimalloc 2.x runs its own thread-done) that tears that heap down, clears the backing-heap
pointer in `thread_done`, and lets the FLS callback tear down only the thread's live backing heap.
Since the allocator thread-exit review the edit is, byte for byte, the `src/init.rs` change of the fix
prepared for upstream (fork `https://github.com/5andr0/rusty_alloc`, branch
`fix/thread-exit-heap-leak`): the same hook, limited to Windows builds with `std` (the single-threaded
`no_std` build keeps one process-wide backing pointer, which a thread-detach callback must not read),
with the backing pointer cleared after the last owned heap is abandoned and on Windows only. The
archive carries no separate licence file; the MIT text is kept as `d2r-client/RUSTY_ALLOC-LICENSE`.
These are authored project changes over the pinned official archive; no upstream source is vendored.
