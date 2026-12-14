# Terrain45 full material/raster diagnostic plan

Status: exact PLAN02 root-released and executed once, full diagnostic GPU pass.
Ice RESULT08 and
Terrain PREFIX_RESULT09 and their immutable sources/binaries remain evidence.

Use FIXTURE01, all 1849 genuine tile32-16 patches, raw28/whole original IB,
actual after-setter bank and real light uploads. All 25 files and 59 raw image
subresources are hash checked. Preserve the immutable admitted vertex/pixel WGSL;
the older worktree does not mint a production Terrain40 capability.

One Rust process owns one wgpu DX12 device and queue. All 37 original source
resources (30 geometry/CB buffers, three lights, four images) are uploaded once.
Original native DXBC borrows their exact public HAL COM resources. Audit raw
buffer bytes and all 59 compressed/float image mip bytes against the independently
pinned packet, then restore tracked read states in the same copy encoder. No
native input allocation, copy or upload. An observational authored DS and the
unchanged VS/HS measure current-device domain coordinates; the separate original
VS/HS/DS capture and unchanged 402-node compute replay remain mandatory. Reuse the
measured raw domain buffer in the canonical generated TriangleList raster path.

Native full draw uses untouched VS/HS/DS/PS with PatchList3 and the exact original
root interpretation: 28 CBVs (VS/PS b0..13), two 64-SRV tables, eight diagnostic
static samplers, raw28 plus inactive ATTR2/3 aliases. Exact typed/structured light
views and all source NULL descriptor dimensions remain explicit. All four images
retain original formats, complete mips/layers, exact views and raw payloads;
require BC compression and float32 filtering support or fail without fallback.

SourceBank45 native pass: no blend, CullNone, depth clip, sample1, D32 LessEqual
with writes, three MRTs RGBA16F/RGBA16F/RG32F. Original PS writes only the first
two. HDR clear comes from the pinned host; other color clear zero is a named
diagnostic initialization. Compare raw pre-tonemap HDR, normal/G-buffer and D32,
including coverage, finite values, numeric and byte statistics and diff images.
The acceptance gate is byte exact with meaningful nonempty depth coverage and
nonclear written color output. No broad tolerance or source/basis tuning. Save
all raw results and metrics before rejecting any mismatch. Unwritten MRT2 can
only attest clear/readback behavior and establishes no velocity result.

wgpu completes before exclusive native submissions; each native use has an
explicit same-queue fence. Native never changes source input states. Then wgpu
uses its retained state tracker. Log device/queue identities, every borrowed
resource identity/range, output nonaliasing and all validation warnings/errors.
Fence failure terminates without dropping in-flight owners. Diagnostic sampler
and host-pass provenance remain qualifications, not recovered native game state.

Logical wgpu resource cap 768 MiB, native committed output/readback cap 256 MiB;
the 203.125 MiB original texture payload alone exceeds the old Ice/prefix caps.
The peak logical bound includes a second padded mip allocation allowance for all
59 pending queue.write_texture staging buffers retained until submission.
CPU packet copies and driver/heaps are excluded and reported separately. A new
finite reviewed plan will pin all source, executable, compiler, input, program
and script hashes, one child, native 1080, 90-second deadline, no automatic retry.
That exact plan completed with finite byte-exact HDR/normal/written-depth output;
see FULL_RESULT03. Any further GPU run needs a new release. Bevy asset preparation, live original
per-model topology, current whole world and Metal remain separate unfinished work.
