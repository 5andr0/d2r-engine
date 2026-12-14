# Credits

Thank you to the authors and communities whose code and documentation made this
project's research and implementation possible. This is a local evidence-based
snapshot from **8 November 2026**, during the unfinished Rust/Bevy migration.

## The most helpful research foundations

These are our qualitative top credits, grouped by what they enabled. The order
is not a measured usefulness ranking.

| Project / contributors | What helped most | Documented reference share |
| --- | --- | --- |
| [D2MOO — The Phrozen Keep community](https://github.com/ThePhrozenKeep/D2MOO) | Classic gameplay, missile paths, timing, map construction and collision; selected behavior adapted with MIT notices | 28 files / 10.61% |
| [Reimagined Level Editor](https://github.com/D2R-Reimagined/reimagined-level-editor) and [LSLib — Norbyte](https://github.com/Norbyte/lslib) | Tested model, texture, skeleton and animation readers; GR2 layouts and compressed animation packing | 4 / 1.52% each |
| [WhiteoutFlakes / CornFlakes — Fernando Sahmkow](https://github.com/FernandoS27/WhiteoutFlakes) | Particle containers, declarations and VM research; native probes and selected Rust schemas | 15 / 5.68% |
| [pybg3 / BitKnit2](https://github.com/eiz/pybg3) | Standalone codec, ported to safe Rust for the asset decoder | 10 / 3.79% |
| [d2r-cdn](https://github.com/jaenster/d2r-cdn) | Offline resource-pool layout and parser reference | 3 / 1.14% |
| [bcdec](https://github.com/iOrange/bcdec) | BC texture decoding, derived in `crates/d2r-assets/src/texture.rs` (notice `crates/d2r-assets/codec/BCDEC-LICENSE`) | 4 / 1.52% |
| [CascLib](https://github.com/ladislav-zezula/CascLib) and [D2RExtractor](https://github.com/levinium/D2RExtractor) | Read-only installed-archive access and its ABI/provenance | 5 / 1.89%; 2 / 0.76% |

**These percentages measure documentation, not usefulness.** Each used upstream
repository receives one count per distinct surveyed prose file mentioning it,
divided by **264 file–repository pairs across 265 surveyed files**. Generated wiki
catalogs, automatic blocks, copied code, vendor trees and artifact duplicates are
excluded. Documentation frequency favors extensively documented and recent work;
it does not measure contribution, copied code, effort or legal attribution.

## Current implementation and further thanks

The Rust engine builds on [wgpu and Naga](https://github.com/gfx-rs/wgpu),
[glam](https://github.com/bitshifter/glam-rs), with
[Symphonia](https://github.com/pdeljanov/Symphonia) and optional
[CPAL](https://github.com/RustAudio/cpal) audio output. The final surround audio architecture is still under review.
The Evil Survivors scripting runtime (d2r-es) uses [rusty_v8](https://github.com/denoland/rusty_v8) and
[V8](https://chromium.googlesource.com/v8/v8); the engine does not.
Zstandard caches are read and written by
[structured-zstd](https://github.com/structured-world/structured-zstd)
(Moritz Borcherding and Dmitry Prudnikov), which grew from
[ruzstd](https://github.com/KillingSpark/zstd-rs) by Moritz Borcherding.
The world client allocates through
[rusty_alloc](https://github.com/remade-with-rust/rusty_alloc) (remade-with-rust),
a pure-Rust remake of Microsoft's [mimalloc](https://github.com/microsoft/mimalloc)
design by Daan Leijen.
XXH3-64 hashes (cache-build dedup and mesh ids) come from
[twox-hash](https://github.com/shepmaster/twox-hash) by Jake Goulding, a pure-Rust implementation of
Yann Collet's [xxHash](https://github.com/Cyan4973/xxHash) XXH3.
Earlier versions of the engine were built on [Bevy](https://github.com/bevyengine/bevy) until it
was removed on 2026-12-09; thanks to its authors for the years it carried the migration.

Further thanks go to Reimagined Mod Studio, OpenDiablo2, and the implementation
and research tools in the [verified inventory](docs/RESEARCH_CREDITS_INVENTORY.md).
It lists **48 repositories actually used**, with pinned license evidence, roles
and reference shares. It separates consulted code, incorporated code, current
dependencies and earlier tools. Merely considered projects and references without
verified permission are excluded. The earlier browser experiment used Three.js
and Vite; the local research wiki uses Quartz.

Thank you to Resurrected Trader for D2ItemToolkit. We used its source as a reference for item tooltip wording, line order, and colors. Copyright (c) 2026 Resurrected Trader. The MIT license covers the toolkit source code. The extracted Diablo II tables in its data directory belong to Blizzard Entertainment. [Project](https://github.com/ResurrectedTrader/D2ItemToolkit) · [License at the revision consulted](https://github.com/ResurrectedTrader/D2ItemToolkit/blob/029069e3c76cb8de5dddd3ccddfb641bc8af54f4/LICENSE)

## Research tools and research-only references

These tools and checkouts were used locally for research. None of them is linked into or shipped with
the engine, and no source from them was incorporated.

[Microsoft PIX 2610.28](https://devblogs.microsoft.com/pix/download/) and [RenderDoc 1.46](https://github.com/baldurk/renderdoc/releases/tag/v1.46) were downloaded locally for capture experiments. Their Microsoft and Baldur Scott Karlsson Authenticode signatures respectively validated. PIX is a proprietary external tool; RenderDoc is MIT-licensed. Neither is linked into or redistributed with our game. A local Python 3.8.10 embeddable runtime (PSF license) was downloaded for a RenderDoc binding experiment that was not adopted. These downloads remain under ignored .local/tools.

Research-only checkouts include D2R-Tools, Rusty Demon, and BlenderGR2rs. No source from those projects was incorporated into this runtime. In particular, Rusty Demon's AGPL-3.0 plus Commons Clause terms are not a permissive open-source dependency choice. The Unity D2R Scene Editor is a useful reference but is AGPL-licensed and Unity-based. Neither was used as our engine.

The PopcornFX Unreal plugin was inspected at `c0b46bb47d817679fec3b951b71ed5a386852d7b` in ignored `.local/research/popcornfx-unreal`. Its source is under the [PopcornFX Community License](https://www.popcornfx.com/popcornfx-community-license/), not MIT/BSD. No plugin source or separately downloadable SDK binaries were incorporated into this engine. Its plugin runtime terms do not establish permission for a standalone custom-engine integration; PopcornFX provides a separate custom SDK evaluation/licensing route.

[REA / rea-agents](https://github.com/morluto/rea) 6.8.0 (MIT), [Ghidra](https://github.com/NationalSecurityAgency/ghidra) 12.1.4 (Apache-2.0 and bundled dependency notices), Node.js 24.22.2 (MIT and bundled dependency notices), and Eclipse Temurin JDK 21.0.13+9 (GPLv2 with Classpath Exception and bundled notices) are installed as local research tools under the user's `./tools/rea` directory. Their distributions retain their upstream licenses. They are not linked into or redistributed with the game engine. `d3dcompiler_47.dll` is loaded from Windows System32 for offline shader inspection; the shader probe uses the installed Windows SDK and GPU driver. Extracted D2R shader bytecode and generated disassembly stay in ignored local artifact directories.

## Notices and rights

WhiteoutFlakes / CornFlakes: **Copyright (c) 2026 Fernando Sahmkow**, BSD-3-Clause.
Its retained **AI-Derived Works Notice** also applies to derived code produced
using automated/AI tools and requires retention of its copyright, license
conditions and disclaimer. D2MOO: **Copyright 2020–2025 The Phrozen Keep
community**, MIT. The full D2MOO and Redivivus texts are in [NOTICE.md](NOTICE.md); other notices remain with incorporated source.
Redivivus (https://github.com/jaenster/redivivus, a legacy code reconstruction of the 1.14d game, cited in source comments):
**Copyright (c) 2026 the Redivivus contributors**, MIT; the full notice is in [NOTICE.md](NOTICE.md).
pybg3: **Copyright (C) 2024 Mackenzie Straight**, MIT; our BitKnit2 decoder is a
Rust port of its `rans.h`. structured-zstd: Apache-2.0. It includes code from ruzstd, **Copyright (c)
2019 Moritz Borcherding**, MIT; the notice is kept in
`d2r-engine/STRUCTURED-ZSTD-NOTICE`. rusty_alloc: **Copyright (c) 2026
remade-with-rust**, MIT; the notice is kept in `d2r-client/RUSTY_ALLOC-LICENSE`.
twox-hash: **Copyright (c) 2015 Jake Goulding**, MIT.

Blizzard's original game content, Granny, and NVIDIA DLSS/NGX are proprietary;
they are separate acknowledgments, not open-source contributions. These credits
grant no rights to their assets or binaries. See [THIRD_PARTY.md](THIRD_PARTY.md)
and component notices for license/provenance details. Credits do not replace
license obligations or constitute a completed redistribution audit.
