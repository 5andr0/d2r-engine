# Notices

d2r-engine is licensed under the GNU Affero General Public License, version 3 or (at your option) any later
version ([LICENSE](LICENSE)). It refers to or adapts the projects below, whose licences require their notices to be
kept with copies of the work. Other third-party code keeps its notice next to it (see [THIRD_PARTY.md](THIRD_PARTY.md)
and [CREDITS.md](CREDITS.md)).

## D2MOO

Classic-game routines and tables follow D2MOO (https://github.com/ThePhrozenKeep/D2MOO, pinned
`2eef3a65a7384dffa997a7ddb175774eb22671a2`), as cited in the source comments (legacy code reconstruction). Ports
include the Act I outdoor generator in `crates/d2r-map/src/generation/` (`drlg_outdoor.rs`, `drlg_tilesub.rs`,
`seed.rs`, `d2moo_tables.rs`), the object collision of `crates/d2r-game/src/objcol.rs` and the Charged Bolt path
in [`crates/d2r-render-skills/src/map_particles/castapi/chargedbolt.rs`](crates/d2r-render-skills/src/map_particles/castapi/chargedbolt.rs).

```text
MIT License

Copyright (c) 2020-2025 The Phrozen Keep community

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Redivivus

Classic client and server behaviour cited in the source comments follows Redivivus, a legacy code
reconstruction of the 1.14d game (https://github.com/jaenster/redivivus).

```text
MIT License

Copyright (c) 2026 the Redivivus contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## DirectXMath

Matrix inverse helper in `crates/d2r-render-map/src/background_inverse.rs` retains its MIT notice
(`crates/d2r-render-map/src/background_inverse.MIT.txt`, Copyright (c) Microsoft Corporation).

## Diablo II

Diablo II and Diablo II: Resurrected game data are not part of this repository. Programs read them at run time
from a licensed installation. Diablo and Blizzard Entertainment are trademarks of Blizzard Entertainment, Inc. This
project is not affiliated with or endorsed by Blizzard.
