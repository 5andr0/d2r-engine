# Shared engine changelog

## Unreleased

- Missile, hammer and cast body models load on workers as soon as their effect is bound or their rows are registered; a first use that comes earlier waits for its own load.
- The C++ baseline (`baseline/`) moved out of the repository to a local-only copy.
  Kept: the pinned vkd3d source build (`support/shader-compiler`, SPIRV-Headers submodule at its designed path),
  `tools/ngx-nr`, `THIRD_PARTY.md` (pruned to code still built). New `NOTICE.md` holds the full
  D2MOO and Redivivus MIT texts (the D2MOO text was only in the baseline).

## 0.1.0 baseline

- The engine workspace provides the shared original asset, map, game, animation, audio, rendering, shader and UI libraries.
- Exposes the scene host for the Evil Survivors viewer and the optional gameplay client world renderer.

[Component release process](../d2r-es/scripts/d2res_release/BUILD.md)
