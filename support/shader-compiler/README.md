# Replaceable shader compiler source dependency

This is a compiler-only build of pinned Wine vkd3d **2.1**. It builds a dynamic
`vkd3d_shader10` library and a native public-C-ABI probe. It does not build the
old C++ pool driver, renderer, audio, V8 or any game application. Bevy/wgpu remains
the renderer; validated WGSL reaches wgpu Metal.

**Restricted DXBC_TPF module:** 19 unchanged upstream C files plus the retained
guard source. Three unbuilt HLSL/preprocessor paths explicitly abort. Only
reviewed clients that validate exact original shader/profile hashes may use
this module. This is not the complete upstream HLSL compiler. The native ABI
probe opens no device and consumes no game input.

Unmodified upstream files are **build dependencies, not committed project
source**. `AcquireSources.cmake` obtains the official Wine source archive and
uses the official Khronos submodule at `upstream/SPIRV-Headers`, with fixed commit
and SHA-256 checks. A fresh Git clone initializes that registered submodule
automatically during online preparation. Source ZIPs without Git metadata use
three hash-pinned raw files from the same official commit. Downloads use TLS
verification, fetch source only, never executables, and execute no upstream
scripts. By default preparation uses a separate build-local dependency root
under `_deps/shader-compiler-source`. That root contains `vendor/vkd3d-2.1`
(all 483 release files) and `vendor/SPIRV-Headers` (two headers and full license).
All 483 Wine release files remain unchanged. Khronos staging contains pristine
LF Git blobs. The three exact previously retained CRLF checkout digests are also
recognized as local inputs and restored to LF **only in staging**; arbitrary
changed content is rejected. Existing checkouts/caches are not edited. This is
an explicit correction to the earlier CRLF inventory, not a semantic header
patch. Authored config/guards remain under `module/`.

Wine's official Git release is `vkd3d-2.1`, peeled commit
`fb7f9ff3c1f8d972ee6f1b8c6a92caf6c8ba1e10`. Its release archive includes generated
headers directly required by the restricted build. Acquiring that archive avoids
adding WIDL, Perl/JSON, Flex, Bison or Autotools to this build's prerequisites;
a plain Git checkout alone is not the release's 483-file source inventory.

The compiler is LGPL-2.1-or-later. Acquired source retains its copyright notices,
AUTHORS, COPYING and LICENSE. Keep the exact upstream source, notices, this
restricted-build description and authored glue with any required source delivery;
an acquisition URL by itself is not a completed distribution/source-offer plan.
The shared library remains separately rebuildable and replaceable; the probe
loads an explicit absolute module path rather than statically linking it.

`SOURCE_PROVENANCE.json` identifies the official archive and header pin.
`VENDOR_SHA256SUMS` retains the exact 486-file dependency inventory; its `vendor/`
paths are relative to the selected dependency root. CMake verifies every hash,
rejects extra/missing files and symbolic links, and reuses valid existing roots
without changing them. Archive names/types are checked before extraction into a
new staging directory. Invalid existing inputs are preserved and fail instead of
being replaced. `SOURCE_MANIFEST.json` separates tracked glue/notices/pins from
the acquired dependency inventory; upstream paths are not files to commit.
Original game resources,
DXBC/SPIR-V/WGSL fixtures/caches and compiled binaries are excluded.

Use `--offline --source-dir /absolute/verified-dependency-root` with the Mac helper
to reuse previously acquired source without network access. For local archive
and header-cache preparation, use the CMake script command in the build guide.
Source acquisition is a build-preparation step; the game never fetches a compiler
or source at runtime. The submodule is pinned to
`6efe5ae6b7c6ad29da3f2cc3f164b9c3d72b78b1`; existing different commits or changed
files fail without reset/repair. Offline mode never initializes a submodule or
downloads. No Python dependency was added.

For the source-build command, prerequisites and verified scope, read
[`SHADER_COMPILER_BUILD.md`](../../docs/rust/SHADER_COMPILER_BUILD.md).
Native Apple Silicon compiler execution remains unverified.
