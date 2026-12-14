# Iridia Ice oracle55 implementation plan

Owner55, isolated worktree at69d9662d. The original oracle45 code/evidence and
old Bevy-preparation plan remain frozen. Root owns commits and the main source.
Only this worktree's tools/dx12-oracle is an implementation surface. No GPU
until the real candidate passes CPU checks and a new finite plan is reviewed.

First case is exactly source08/fixture02 Ice Bolt, its original two DXBC hashes,
18 physical inputs, raw76/wholeIB/particle/CB/textures/samplers and native PSO.
The independent C++ baseline and strict raw FP16/coverage gates remain unchanged.
Do not interpret generic Iridia CPU passes or old converter GPU results as new
Iridia rendering acceptance. No renderer or product fallback is implemented.

## Separate candidate boundary

Add a distinct Iridia case/receipt input. Never construct a legacy CacheIdentity
or LinkedShaderPair for the new converter. Candidate WGSL and its binding map
must be associated with the exact original source/permutation/slice identities,
actual source resource views/CB extents, consumed interface and system values.
The candidate file/receipt/source payload hashes must match before any graphics
instance/device is created; independently parse/validate stock Naga30 WGSL.

Coordinate the schema and exact Ice contract with core adapter50/resources52
through root. An opaque/unrecognized receipt or unresolved binding/note is an
explicit unsupported error. A stub or hand-authored positive WGSL cannot stand
in for the actual core artifact. Initial negative controls may be implemented
before that artifact; a real core Ice pair is required for the positive CPU gate.

Refactor only the boundary between validated programs and the retained uploader:
legacy input remains a distinct legacy route; Iridia enters through a separate
identity/receipt variant. The native reference keeps the original DXBC directly.
Use an explicit source-registerÃ¢â€ â€™WGSL binding map, validated against the exact
profile; do not infer binding numbers from textual names or mutate WGSL strings.
Keep WGSL entrypoints, linkage, first-instance/raw-buffer obligations explicit.

## CPU and original GPU gates

1. Verify fresh worktree/source and exclusive target55/toolchain/cache context.
2. Pin actual core artifacts and source ABI. Validate all candidate hashes,
   converter/case identity, original DXBC source identity, two-stage linkage,
   actual CB sizes, raw t4 semantics, image/sampler views and draw/system values.
3. Stock Naga parse/validation plus entrypoint/binding/interface reflection before
   device. Reject wrong/truncated shader, changed source hash, missing/duplicate/
   unknown contract, stale/forged legacy identity and unsupported resource notes.
4. Real core-pair positive CPU run and meaningful negative controls; old oracle
   controls must continue to pass. Source/receipt/executable/lock freeze follows.
5. New finite plan: one Rust process, explicit DX12/Fxc, same device/queue and18
   source inputs, independent native outputs, original native PSO and exact source
   values. Headless1920x1080, one90s attempt/no retry, explicit memory/resource
   budget within the root-approved approximate1GiB envelope. Count upload staging
   and readbacks as well as persistent resources. No second device/process.
6. Require both original FP16 target hashes/6217 coverage, byte equality and zero
   nonfinite/errors; retain all warnings/raw differences and failure evidence.
   D32 equality is clear/test only because source depth writes are disabled.
7. Root inspects images; independent review audits actual source/input/physical
   identities and outputs. Bevy/live-game/Metal and broader families remain
   separate. Terrain old full result remains a vkd3d reference, not Iridia proof.

No current artifact is admitted yet. The exact schema, provider paths and source
sync will be recorded after core50/resources52 deliver them. Unknown contracts
stay unsupported; there is no automatic use of the old translated WGSL.


Launcher correction before GPU: PLAN01/candidate03 were invalidated on review.
The new handle-owned helper uses bounded execution and10s cleanup confirmation,
then5s per-stream output drain after terminal proof. If the OS will not confirm
termination, the launcher records that failure and keeps the slot and original
process handle while monitoring in1s waits; it neither admits a result nor starts
another job. Release requires handle-based terminal proof, even after Kill/Wait
exceptions. Four CPU-only subprocess controls cover0/nonzero/timeout and a real
unconfirmed-kill interval with an independent locked-range probe. This exception
hold is not a second render attempt or a claim that unconfirmed GPU work ended.


Actual checkpoint: root released exact PLAN02 and the single Ice attempt passed.
RESULT05 records original+independentCpp byte-exact FP16 output, terminal/slot
proof, original18physicalinputs and five retainedwarnings. No code/input tuning
or retry occurred. Further GPU work still needs a new exact root release; this
one-case result does not authorize productiondefault or wider rendering work.
