# Third-party provenance

Third-party code, notices and research references of d2r-engine. The earlier C++ implementation and its separate notices are archived outside this repository. No components from that archive are built or shipped.

Our licence (AGPL-3.0-or-later, `LICENSE`) covers original code only. This repository does not contain Blizzard assets or the proprietary Granny runtime as tracked files.

Local research tools and research-only checkouts, which are neither linked into nor shipped with the engine, are listed in [CREDITS.md](CREDITS.md#research-tools-and-research-only-references).

| Component | Use | License/provenance |
|---|---|---|
| [Reimagined Level Editor](https://github.com/D2R-Reimagined/reimagined-level-editor) | Referenced model, texture and animation reader projects, without WPF application | MIT; pinned `6eb89beafb7849c8f24d01891d2d8acc17413bd8`; checkout under ignored `.local/research/level-editor` |
| [LSLib](https://github.com/Norbyte/lslib) | GR2 structure and animation-curve reader (Rust adaptation in `crates/d2r-animation`) | MIT; pinned `6f5f6987d10d8485876b8368431c948e4dea4f83`; notice in `crates/d2r-animation/LICENSE.lslib` |
| [bcdec](https://github.com/iOrange/bcdec) | Rust BC1/BC3 block decoder in [`texture.rs`](crates/d2r-assets/src/texture.rs) derived from bcdec | MIT, copyright 2022 Sergii Kudlai, revision `80859ed3b7afb1c527a2a99d70c61457bea72d0c`. See [BCDEC-LICENSE](crates/d2r-assets/codec/BCDEC-LICENSE). |
| [BCnEncoder.NET](https://github.com/Nominom/BCnEncoder.NET) 2.3.0 | Decode convention of the old BC texture import, reproduced by `crates/d2r-assets` (no code incorporated) | MIT |
| [CascLib](https://github.com/ladislav-zezula/CascLib) | Local archive access (earlier through ctypes in the C++ era tools; the pure-Rust reader [casc-reader](https://github.com/5andr0/casc-reader-rs), MIT, which `crates/d2r-assets/src/casc.rs` uses, follows its documentation and source) | MIT; tested with the binary shipped in D2RExtractor v1.1.8 |
| [D2RExtractor](https://github.com/levinium/D2RExtractor) v1.1.8 | Source reference for CascLib ABI; release binary supplies CascLib | MIT project; downloaded tools stay local |
| [WhiteoutFlakes / CornFlakes](https://github.com/FernandoS27/WhiteoutFlakes) | Particle field definitions translated into the Rust schemas of `crates/d2r-particles` | BSD-3-Clause, copyright 2026 Fernando Sahmkow; pinned `d2756ce11e0bbb5dac43b97ea5cf1627d53a402b`; notice in `crates/d2r-particles/src/LICENSE.whiteout` (with `LICENSE-AI.whiteout.md`) |

Sprite header fields were cross-checked against the [public format discussion in dzik87/d2r-sprites](https://github.com/dzik87/d2r-sprites/blob/main/d2r-sprites.py), then implemented and validated against local source data. Normal-channel packing was cross-checked against [D2R-Tools' format reader](https://github.com/TheRussianX/D2R-Tools/blob/main/fmt_GR2reader136.py). Our decoders and adapter code do not embed Noesis or copy its plugin.

The Act I outdoor layout generator in `crates/d2r-map/src/generation/` (`drlg_outdoor.rs`, `drlg_tilesub.rs`, `seed.rs`, `d2moo_tables.rs`) is a Rust port of D2MOO's D2Common DRLG routines (`DrlgOutdoors.cpp`, `DrlgOutPlace.cpp`, `DrlgOutWild.cpp`, `DrlgVer.cpp`, `DrlgTileSub.cpp`, `DrlgRoomTile.cpp`, `Seed`), developed against the C++ `PieceGenerator.cpp` harness of the former baseline, at the pinned D2MOO commit `2eef3a65a7384dffa997a7ddb175774eb22671a2`. Copyright 2020–2025 The Phrozen Keep community, MIT; `NOTICE.md` retains the full notice. Only D2Common code constant tables are compiled in. Game tables (`lvlprest.txt`, `lvlsub.txt`, DS1 presets) are read from the user's local extracted data at run time. The two-neighbour endless topology is authored.

The Charged Bolt waypoint builder in [`crates/d2r-render-skills/src/map_particles/castapi/chargedbolt.rs`](crates/d2r-render-skills/src/map_particles/castapi/chargedbolt.rs) (delta class, class bearing table, 32-entry offset table, seed recurrence and direction vectors) is a Rust port of D2MOO PathMisc.cpp (`PATH_ComputePathChargedBolt`, `getChargedBoltDirOffset`, `gatDirectionToOffset`) at the same pinned commit `2eef3a65a7384dffa997a7ddb175774eb22671a2` (also the source of the former C++ baseline header `native/src/charged_bolt_data.h`). Copyright 2020-2025 The Phrozen Keep community, MIT; `NOTICE.md` retains the full notice. Its tests check it against the repository's approved Charged Bolt fixtures; missile numbers come from the user's local `skills.txt` and `missiles.txt`.

## Rust engine

Rust dependencies are pinned in the root `Cargo.lock` and built from source by
Cargo. [Cargo.toml](Cargo.toml) pins the patched forks by revision. The
[fork provenance](tools/iridia-source-bootstrap/NOTICES.md) records the upstream
releases and notices for wgpu, Naga, Iridia, primase-naga and the world client's
rusty_alloc. Retain each dependency's license and notices when packaging. The original
resource readers preserve the lslib and pybg3 notices in their crates. The
BitKnit2 decoder `d2r-engine/crates/d2r-assets/src/bitknit.rs` is a safe Rust
port of [pybg3](https://github.com/eiz/pybg3) `rans.h` (**Copyright (C) 2024
Mackenzie Straight**, MIT, pinned `3b02e59bb4484c27e49e51ee9d83e8a9d09df4ed`,
upstream file `src/rans.h`); the MIT notice is in the source header and
`crates/d2r-assets/codec/PYBG3-LICENSE`. The vendored C++ header and the
dev-only C++ test oracle were deleted on 2026-12-09 after the oracle matched the
Rust port byte for byte on every installed stream; both remain in git history.
The optional shader compiler remains a separately replaceable LGPL vkd3d module;
its pinned source build, license notices and provenance are in `support/shader-compiler`
(Wine vkd3d 2.1, LGPL-2.1-or-later, and the Khronos SPIRV-Headers submodule, MIT). V8 likewise remains an explicitly supplied
native bridge dependency; its original notices still apply. No original game
assets, generated shader outputs, model data, audio or third-party binaries are
included in the Rust source commit.
Math uses [glam](https://github.com/bitshifter/glam-rs) 0.33.12 (MIT OR Apache-2.0) directly.
Bevy (MIT OR Apache-2.0) and its patched `bevy_render` were removed on 2026-12-09; no
Bevy code or notice is part of the build any more.

Zstandard frames are read and written in pure Rust: the engine, the world
client, Evil Survivors and the patched wgpu-hal call
[structured-zstd](https://github.com/structured-world/structured-zstd) 0.4.4
(Apache-2.0; copyright Moritz Borcherding and Dmitry Prudnikov) directly, in
place of libzstd through `zstd`/`zstd-sys`. structured-zstd started from
[ruzstd](https://github.com/KillingSpark/zstd-rs) (MIT, **Copyright (c) 2019
Moritz Borcherding**). The ruzstd MIT notice is kept in structured-zstd's
repository NOTICE file, which is not part of the crates.io package, so it is
reproduced in `d2r-engine/STRUCTURED-ZSTD-NOTICE`. structured-zstd's checksum
dependency [twox-hash](https://github.com/shepmaster/twox-hash) 2.1.5 is MIT (the engine
also calls it directly for XXH3-64, below).
No C or assembler source is compiled for these crates; structured-zstd contains
`unsafe` Rust, runtime-selected SIMD kernels and inline `asm!` compiled by rustc.

The world client's process allocator is
[rusty_alloc](https://github.com/remade-with-rust/rusty_alloc) 2.7.0
(`rusty_alloc` and `rusty_alloc-api`, MIT, **Copyright (c) 2026 remade-with-rust**),
a pure-Rust remake of Microsoft's mimalloc. The crates.io packages do not
include the licence file, so it is reproduced in `d2r-client/RUSTY_ALLOC-LICENSE`
(fetched from commit 155e3c0f on 2026-12-09). It replaced the `mimalloc` /
`libmimalloc-sys` crates, which compiled the mimalloc C library. No C is
compiled for it. It contains `unsafe` Rust and inline `asm!` (thread-pointer
reads and free-path fast paths) compiled by rustc. On Windows it calls the OS
through `windows-sys` (MIT OR Apache-2.0, import libraries only).

XXH3-64 hashing (cache-build dedup keys and mesh ids; BLAKE3 is not used) is
`twox_hash::XxHash3_64` from [twox-hash](https://github.com/shepmaster/twox-hash) 2.1.5 (MIT,
**Copyright (c) 2015 Jake Goulding**), a pure-Rust implementation of Yann Collet's XXH3
([xxHash](https://github.com/Cyan4973/xxHash), BSD-2-Clause reference). The crate has no build
script, no C and no assembler; with the features used (`std`, `xxhash3_64`, and structured-zstd's
`xxhash64`) it has no dependencies. It contains `unsafe` Rust for its `std::arch` SIMD kernels
(AVX2, SSE2, NEON), selected by runtime CPU detection.
`d2r-engine/crates/d2r-map/tests/xxh3_vectors.rs` checks it against the official xxHash
XXH3-64 test vectors (`tests/sanity_test_vectors.h` of the xxHash release branch).

## NVIDIA NGX / DLSS Neural Rendering (907, optional, Windows)

`crates/d2r-ngx-nr` links the official NVIDIA NGX loader and loads the DLSS Neural Rendering runtime only when built with `D2R_NGX_SDK`. None of these files are tracked or redistributed here; `tools/ngx-nr/fetch_ngx_sdk.py` downloads and verifies them into a local cache, and `crates/d2r-ngx-nr/build.rs` re-checks SHA-256 pins before linking.

| Component | Use | License/provenance |
|---|---|---|
| [NVIDIA DLSS SDK](https://github.com/NVIDIA/DLSS) 310.9.16 | `nvsdk_ngx.h`, `nvsdk_ngx_defs.h`, `nvsdk_ngx_params.h`, static-CRT `nvsdk_ngx_s.lib` | NVIDIA RTX SDKs license (`LICENSE.txt` of the SDK, copied into the local cache); pinned commit `9981c6350dc58c0ce21f024fd65e31e851c31689`, verified by git blob SHA-1 |
| NVIDIA RTX Remix NGX DLSS Neural Rendering package `rtx-remix-ngx_sdk_dlnr@2` | `nvsdk_ngx_defs_dlssnr.h` and the NVIDIA-signed runtime `nvngx_dlssnr.dll` 310.9.16 | NVIDIA RTX SDKs license (package `LICENSE.txt`, copied into the local cache); URL from [dxvk-remix 768e682 packman-external.xml](https://github.com/NVIDIAGameWorks/dxvk-remix/blob/768e682de6449ae082d049547d6cfb28a7419d67/packman-external.xml); archive SHA-256 `4bb8651b3ac2180f23df1f39422c489810a13d445a94dc836c876c18c93ecefe` |

The Rust FFI in `crates/d2r-ngx-nr/src/ffi.rs` is an original hand-written declaration of the C-linkage entry points; parameter names are derived from the official header at build time and are not copied into the repository. Builds without `D2R_NGX_SDK`, and all non-Windows builds, contain no NVIDIA code.
