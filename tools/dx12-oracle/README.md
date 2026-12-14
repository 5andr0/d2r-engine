# Original DXBC oracle45

This Windows diagnostic executes an unchanged, retained IceBolt component in one
Rust process. wgpu30 first runs the converted WGSL on Direct3D12 using explicitly selected FXC
(the official Windows system d3dcompiler_47.dll is hashed in the run plan). After its
submission completes, the diagnostic borrows the public HAL device, queue,
buffers and texture resources and submits the original DXBC through a native
Direct3D12 PSO. There are no native input allocations or input uploads. Native
attachments and readbacks are independent. This is not a production renderer.

The original 76-byte vertex stream, index stream, particle stream, five original
CB slices and sampled textures remain owned by wgpu throughout both draws.
`Device::as_hal`, `Queue::as_hal`, `Buffer::as_hal` and `Texture::as_hal` provide
public access in wgpu30. The DX12 HAL exposes `raw_device`, `as_raw` and
`raw_resource`. The official `windows=0.62.2` crate supplies native API bindings;
no SDK headers or native C++ bridge are included.

The entry point preserves the existing source-pass CLI:

```powershell
cargo build --manifest-path tools/dx12-oracle/Cargo.toml --locked --offline --jobs 2
d2r-dx12-oracle.exe --cpu-check --fixture <fixture02> --pair <linked-pair.json> --oracle <retained-original-output> --output <new-directory>
```

Omitting `--cpu-check` creates a DX12 device and requires a separately frozen,
finite GPU plan. Ordinary compilation and `--cpu-check` create no
graphics instance/device. No fallback to a different backend, device or input
copy is permitted.

The fixture manifest hash, all 21 original payloads, shader-pair provenance and
independent retained C++ output hashes are checked before device creation. Both
draws use native 1920x1080, triangle list, 1116 indices, one instance starting at
zero, two independently blended RGBA16F targets and D32 depth. Raw HDR outputs
are compared before display conversion. Empty or nonfinite targets fail.
The original native result must also match the independently retained C++
reference, preventing two equally wrong paths from passing by mutual agreement.

Synchronization is sequential: finish/poll wgpu work, borrow shared handles,
submit native commands on the same queue, signal and wait on a native fence,
release native references. Inputs are read-only. The known inactive texture
slots are transitioned from COPY_DEST to shader-resource and restored exactly;
active input states are unchanged. No wgpu submission, upload or resource
destruction can overlap native work. Receipts record resource COM identities,
GPU addresses, hashes, state handling, comparisons and validation messages.

The retained fixture is a qualified component comparison: position.w=0 is an
accepted decoded-position bridge, not a recovered native vertex buffer. Camera,
time/frame and all particle/CB bytes are frozen. No original VM, trail, complete
skill, resolve, production adoption, generic shader corpus coverage or Metal
equivalence is established. Depth writes are disabled by the retained original
pass, so the D32 comparison checks the clear/test contract, not fragment depth.

The raw-input shader test bypasses Bevy mesh preparation. A separate full-Bevy
test is required to validate asset import, stream packing, buffer allocation,
normal/tangent handling and real caller inputs. A shared process alone proves
none of these. Bevy does not impose one universal vertex format: integrations
must retain the original stream/layout or prove an exact packing adapter.

Terrain40 is the next separate fixture: preserve the original VS/HS/DS/PS patch
pipeline, root register maps, resource views, camera/frame packets and MRT/depth
state, and compare it with the composed WGSL path. Its original hull/domain
stages and larger resource contract cannot be inferred from this Ice fixture.

Source provenance: `paired.rs` adapts the retained Rust raw-input source-pass
at commit14b1cfae; `native.rs` adapts the authored source09 native fixture pass.
No original shader or game data is embedded in these source files.


## Terrain40 observed-domain prefix

The `terrain40` subcommand admits only a separately pinned authentic tile32-16
fixture: original raw28/whole5547-index clipped aggregate geometry, actual
43008-byte after-setter bank, real mixed-light data and retained image mips.
Its CPU check rederives the source-node VS/DS projection and canonical compute
transport, validates the full frozen Terrain40 PS/ABI, and compiles an explicitly
authored observational DS. The original VS/HS/DS/PS are never rewritten.

The observational shader consumes the original three-control-point/six-signature
HS interface and four tessellation patch constants, then exports only the raw
SV_DomainLocation bits and patchID. Original VS and HS are unchanged. It is not
an original DS and cannot replace that DS in a full comparison or production.
The prefix also captures all21 original DS output components separately through
stream output, including real pipeline/SO queries, an8-byte accessible counter
and trailing sentinels. It replays actual observed coordinates through the
canonical-node GPU compute body on the same device and physical raw buffers.
The new bounded diagnostic call is not a fabricated Native08 Inputs capability.

`--cpu-check` creates no graphics instance/device. `--prefix-execute` requires a
separately reviewed finite plan. No fixed corner permutation or zero signs are
inserted; missing/repeated/interior/wrong-patch observations fail. Initial CPU
compiler failures and interface corrections remain in local evidence.

Microsoft's [Direct3D functional specification](https://microsoft.github.io/DirectX-Specs/d3d/archive/D3D11_3_FunctionalSpec.htm)
sections11.5 and11.7.9 require repeatable per-device ordering without prescribing
a universal sequence. Observations and any resulting equivalence remain specific
to the actual device, tessellator configuration and frozen tile. Full original
VS/HS/DS/PS versus composed WGSL raster/MRT/depth and full Bevy preparation remain
unfinished. The prefix uploads no material textures and makes no PS/raster claim;
the full image payload requires its own budget above the Ice logical limit.


A separately released native1080-context prefix run on RTX5080 passed: every
217096 source GPU byte matched pinned CPU inputs and all116487 original post-DS
float words matched canonical GPU compute exactly. All1849 patches directly
observed domain order `(0,0,1),(1,0,0),(0,1,0)` with positive-zero bits. This is
per-device named-fixture evidence, never a universal hardcoded corner producer.
Zero validation errors and four retained D3D12 warning messages were recorded.
The full original pixel/raster/MRT/depth and Bevy integration gates remain open.

## Full Terrain40 material/raster diagnostic (actual GPU pass)

`terrain40 --full-execute` extends the same session after fresh domain/SO and
canonical compute checks. It uploads the three real light buffers and four exact
original images once, audits all 59 native-format mip/layer payloads, restores
tracked read states, then borrows all 37 source allocations in an untouched
original VS/HS/DS/PS draw. The canonical WGSL uses the same source resources and
fresh measured domain buffer. Independent outputs are raw HDR/normal RGBA16F,
unwritten RG32F and actual written D32. SourceBank45 diagnostic sampler/pass
qualification is retained; the third MRT establishes no velocity result.

See FULL_TERRAIN_PLAN.md. Exact root-released FULL_GPU_PLAN02 completed once,
PID221444 exit0 in45.987s, with no retry.
The new budget is 768 MiB logical wgpu resources and 256 MiB native committed
outputs/readbacks. Raw HDR, normal and depth acceptance requires meaningful,
finite, byte-exact output. All failed raw outputs and metrics are preserved;
there is no numeric tolerance or source/camera/domain tuning. Bevy asset
preparation and live original per-model topology remain separate tests.


FULL02 actual result: original VS/HS/DS/PS and canonical WGSL HDR16F, normal16F
and written D32 are byte exact across1816643 covered pixels, zero coverage
difference/nonfinite pairs/absolute/relative/ULP error. All37 original source
resources are physically shared; all59 raw mip payloads (212992160B), realB
lights and217096B geometry/CB uploads passed independent GPU-byte audits.
Fresh current-device domain and originalDS/402 compute comparison also passed.
Wgpu zero errors; D3D12 zero errors and ten retained warnings (four initial
buffer state, two1361 ignored ordinary-sampler comparison, three820 and one821
missing optimized-clear value). Slot released2026-11-09T13:35:09.4184652Z.

Evidence is terrain40/FULL_RESULT03.json and full-gpu02. The displayed terrain
retains the exact tests02/actual-terrain fixture lights, including its glows;
it is not the later corrected no-waypoint scene or a current-world light proof.
This is one named device/driver/configuration; Bevy asset preparation, live-game
sampler recovery, original per-model topology and Metal remain unfinished.


## Iridia oracle55, separate candidate boundary

`iridia55 --cpu-check --fixture <accepted fixture02> --candidate <core-freeze06/prepared-pair.json> --oracle <retained C++ source09 outputs> --output <fresh directory>`

Only case `d2r-oracle55-iridia-ice-core06-resources06-v1` and exact candidate
SHA d59ca88600bea1c64e7063771e79fa31f2f4aa006b08a92bf433de8a868b6e98
are admitted. The candidate retains its own Iridia converter/cache identities;
no legacy LinkedShaderPair or CacheIdentity is constructed for it. Before any
device, the loader independently checks the original resource/permutation,
actual CB/view/register/first-instance/linkage/target contracts, metadata/WGSL
hashes and stock Naga entrypoints/binding types and extents. The declared DX12
limits are checked against the actual device before pipeline creation.

The retained uploader and native DXBC PSO remain the reference: the same18
physical original inputs, original raw76/indices/particle/CB/texture bytes,
samplers, state and independent C++ FP16 output hashes. Omitting --cpu-check
requires a new exact root-released finite GPU plan; source preparation alone
is not authorization. At the CPU checkpoint no new Iridia GPU result existed; the actual result below supersedes that status.
There is no automatic old-WGSL or native-converter fallback for the candidate.

Three private-artifact tests are ignored in ordinary standalone tests; run them
explicitly with D2R_ORACLE_TEST_PAIR and D2R_ORACLE_TEST_FIXTURE pointing to
the exact real inputs, and `cargo test --locked --offline --jobs 2 -- --include-ignored`.
They exercise the real linked pair and receipt/source mutations and a rehashed
WGSL binding mutation. Synthetic positive shader stubs are not accepted.
See IRIDIA_ORACLE_PLAN.md and the source/CPU/finite-plan evidence directory.


### Actual Iridia Ice GPU02 result

The exact released PLAN02/core06 candidate completed once, PID236700 exit0 in
22.609s, no timeout/kill/retry. Terminal handle2552 was confirmed before slot
release at2026-11-09T15:12:49.9218118Z. Both complete FP16 targets are byte exact
to originalDXBC and the independent C++ hashes with6217covered pixels and zero
differences/nonfinite/absolute/relative/halfULP errors in every reported region.
Same18physicalsourceinputs and nativePSO/inputsampler/draw/pass unchanged. Wgpu
zeroerrors; D3D12zeroerrors/five retainedwarnings (2x1361,2x820,1x821). Native
committed outputs85852160B; D32exact but clear/testonly becausewritesdisabled.

Evidence: render/iridia-oracle55/RESULT05.json and gpu02. Only this exact linked
Ice profile/device/fixture is now numerically proved; no productiondefault,
Bevy-preparation, VM/trail/fullskill/liveVB, widerfamilies orMetal acceptance.
Old Bevy/renderer work remains held. Runtime code/source02 and candidate04 process
helper are unchanged after this result; only factual documentation was updated.
