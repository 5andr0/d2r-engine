# Terrain53: original terrain through a Rust preparation path

Candidate only; CPU qualification, resource closure and later rendering review
are separate. This tool accepts an original resource root and fresh output path.
There is no native DXBC compiler argument or fallback.

The original VS/HS/DS/PS full-resource and permutation hashes remain exact. The
existing authored source-token parser and 402-node typed composer already use
only Rust: original tokens -> typed composition -> authored SPIR-V -> stock
Naga/WGSL. `compiler::emit_final_spirv` is a pure stock-Naga helper despite its
historical module name; no `CompilerModule` is opened or called by this route.
The old crate still contains a separate native loader for development/reference
paths. This candidate does not claim that all product call sites/dependencies
have already been removed.

Iridia independently lifts and validates the original VS/HS/DS with full evidenced
1536-byte VS CB0/3 extents and records source hash, interface, function and stage
facts. HS/DS stay functions; they are never renamed as WGSL entries. The canonical
source-directed composition remains the execution algorithm, preserving every
original operation/order/literal, three VS clones and 21 DS output components.
Iridia body notes are reported, not silently interpreted as permission to change
that source-directed algorithm. The new preparation identity names Iridia and
the authored adapter; it never reuses a vkd3d compiler identity.

Supported source domain is exactly the authenticated triangle/fractional_odd,
three-to-three control-point, raw factor-one HS program. Explicit domain XYZ bits
and actual geometry/physical-buffer/range ownership remain caller requirements.
The measured Terrain45 all-1849-patch order is for one named device/fixture;
neither universal cyclic order nor Metal/native precision parity follows.

The full pixel route now consumes sampling51's source-proven exact-zero depth
LOD repair and resources52 v2's actual resource views. `SceneWitness::seal`
requires owned, validated `Arc<terrain_scene::Inputs>` and the actual consumed
PS bank predicate. All 75 original DXBC sample operations are checked in source
order against Iridia: 63 compatible NULL-result operations and eight array reads
proved unreachable under actual bit16-off banks remain separately labelled.
Only those result expressions become same-type ZeroValue; Emit ranges are split
around pre-emitted constants. Other expressions, statements, loops, branches and
original resources remain unchanged. UNOBSERVED is not a claim that a mismatched
NULL read returns zero.

The original 30 declarations remain. Fifteen require physical bindings: six
1536-byte CB views, 4/1024/160-byte original light buffers, four real source images
and two samplers. The other fifteen declarations are independently derived
unread by resources52; no fake image or buffer is supplied. Original Iridia notes
and their explicit resolution are retained. The resource pass is checked to
preserve every function body/expression. PS locations alone are linked to the
unchanged 402-core source registers, with no lane padding or shader body rewrite.
The stock Naga parser/validator independently accepts both emitted WGSL stages.

The optional third CLI argument names an authentic scene40 manifest. It performs
normal owned host/source/frame sealing from genuine retained producer payloads.
Without that argument the tool reports the unqualified raw pixel diagnostic;
that path still fails its original resource/LOD requirement and is not admission.
Prepared prefix and pixel values are source-reconstructed for validation, not
trusted from a self-rehashed cache envelope. Static program keys omit dynamic
frame/light/image bytes. Current World, physical uploads, same-device resources,
allocator lifetime, actual draw-domain observation, pipeline and rendering remain
consumer obligations; CPU preparation is not ShaderReady or native raster proof.

This tool is AGPL-3.0-or-later and links the GPL-3.0-or-later Iridia crates. Dependencies remain
pinned official Cargo packages. No unmodified upstream source tree is vendored
or committed. Owner-only local cache staging has exact archive/index checksums
and copies only already present official caches, with no network/global writes.

Tests authenticate all original stages, compare the actual canonical program
and WGSL/SPIR-V byte-exact to retained Terrain40, reject 12 changed/truncated
source identities and rehashed WGSL/graph/layout/provenance/domain mutants.
Retained original DXBC/D3D12 output is a development oracle, never a compiler
fallback. CPU results do not establish a new GPU/PS/raster/current-world result.

The final CPU epoch has 17 passed tests, no ignored tests. They include all eight
unchanged sampling51 controls, complete source/core continuity, source identity
and rehashed prepared-payload negatives, actual bank-bit16 rejection and the
written-channel-only proof for ordinary depth samples. The retained coherent
scene is the old explicit waypoint-pair diagnostic used by the original DXBC
oracle. It is not the later no-waypoint scene or a live-world permit. No new GPU
run has been performed for the Iridia pixel program.
