# D2R Iridia shader adapter

This isolated Rust crate prepares original local DXBC using published Iridia
0.5.0, with authored external passes. Its forked Naga IR remains internal;
Bevy/wgpu consumers receive validated WGSL and owned metadata.

```sh
cargo test --manifest-path crates/d2r-shader-iridia/Cargo.toml --locked
```

Product consumers must use explicit original resource/slice identities and
caller contracts. The selected diagnostic Ice factory checks its exact retained
source identity. Generic graphics/compute mechanics require the product's single
existing source catalogue plus actual typed caller contracts; they do not create
catalogue or live-host authority. Diagnostic corpus emission is deliberately not
a rendering admission. Additional material families are under migration. No native compiler,
external process, Python or AI is required by the library's preparation path.

The dependency lock, authored pass revisions, original identities, caller,
linkage and target limits participate in the new Iridia cache identity. Cache
publication is atomic and no-overwrite. Source resources, DXBC and generated WGSL
are local game-derived data; never commit them.

The parent migration plan is `docs/rust/IRIDIA_SHADER_MIGRATION_PLAN.md`.
CPU validation, real device/resource preparation, original-program GPU numerical
comparison, and Metal acceptance are separate gates. The old converter remains
an explicit development oracle until those gates pass.

Reusable shader identities contain immutable source programs, view shapes and
formats, exact admitted source specialization predicates, linkage, target, build
and pass versions. Never add changing frame IDs, clocks, poses, actor positions
or arbitrary light-record payload hashes. Actual current-frame custody and
physical resources must be checked during acquisition/encode. UNIT's consumed
four-byte branch predicate is intentionally narrower than its whole source bank.

The nested lockfile is a standalone reference, not the actual resolved graph of
a workspace path consumer. Without `D2R_IRIDIA_BUILD_IDENTITY_FILE` plus
`D2R_IRIDIA_BUILD_IDENTITY_SHA256` the build script embeds the nested lockfile
digest (`CONSUMED_BUILD_QUALIFIED = false`); with them it verifies and embeds the
canonical consumed-closure and authored-source identity. It never invokes Cargo.
The prebuild driver that wrote those files and the `require-consumed-build`
feature were retired with the Bevy removal (nothing current used them).
Metadata identifies the resolved closure; it is not by itself a post-build
compiler-artifact attestation.

This crate is AGPL-3.0-or-later like the rest of the repository. It links the
GPL-3.0-or-later Iridia crates, which section 13 of both licences permits; keep the
third-party notices of independently sourced files and of every dependency.

The Standard668 and Background677 source factories authenticate local capture
inputs against two machine-local pin manifests (`standard_pins668.private.json`,
`background_pins677.private.json`). They name local files, so they are not in the
repository; the crate pins only their exact length and SHA-256. Put them in the
gitignored `artifacts/iridia-private-pins/` directory of the checkout, or name their directory
with `D2R_IRIDIA_PRIVATE_PINS`. Tests that need them, the local extracted original
data (`D2R_IRIDIA_EXTRACTED`) or a local capture export (`D2R_PARTICLE_EXPORT`)
are ignored by default.
