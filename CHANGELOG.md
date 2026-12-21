# Shared engine changelog

## Unreleased

- Native Apple Silicon / macOS world rendering uses the Metal wgpu backend. The precise-stage owner opens a Metal device; original precise MSL remains unresolved because naga refuses arithmetic controls. Linux stays on Vulkan and Windows stays on DX12.
- The world and realm GPU gates accept `IntegratedGpu` on macOS, where Apple Silicon reports unified-memory GPUs that way. Windows and Linux still require a discrete GPU.
- The C++ baseline (`baseline/`) moved out of the repository to a local-only copy.
  Kept: the pinned vkd3d source build (`support/shader-compiler`, SPIRV-Headers submodule at its designed path),
  `tools/ngx-nr`, `THIRD_PARTY.md` (pruned to code still built). New `NOTICE.md` holds the full
  D2MOO and Redivivus MIT texts (the D2MOO text was only in the baseline).

## 0.1.0 baseline

- The engine workspace provides the shared original asset, map, game, animation, audio, rendering, shader and UI libraries.
- Exposes the scene host for the Evil Survivors viewer and the optional gameplay client world renderer.

[Component release process](../d2r-es/scripts/d2res_release/BUILD.md)
