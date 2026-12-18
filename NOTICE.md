# Notices and attribution

This project is a Rust port of the data-format layer of **WT-Offline**:

- Upstream: <https://github.com/10086-chinesemove/WT-Offline>
- Upstream license: **GNU Affero General Public License v3.0 or later**
- Copyright belongs to the WT-Offline authors and contributors.

The port keeps the same license (AGPL-3.0-or-later). See `LICENSE`.

The local server's registration page under `crates/wt-server/src/assets` is ported from
`apps/server/src/web-ui/web` of the same upstream project.

The Windows network hook library under `native/wto-net` is the upstream C implementation
(`native/wto-net` and the `local_mp_*` modules of WT-Offline), kept in C because it installs
inline hooks into the game's socket functions and internal functions at resolved addresses.
It is built by `native/wto-net/build.ps1` into `wto_ws.dll`. Its hooking engine is MinHook
(`native/third_party/minhook`, BSD-2-Clause, Copyright (c) 2009-2017 Tsuda Kageyu).

## Format knowledge

The on-disk formats are documented by the War Thunder modding community and, for BLK,
by the Dagor Engine sources:

- Dagor Engine `prog/engine/ioSys/dataBlock/` — BSD-3-Clause.
- Warthunder Open Source Foundation (WOSF) format research.

## What this repository does not contain

- No War Thunder game files, assets, executables, or data packs.
- No leaked protocol captures or account data.
- No anti-cheat bypass. The tools only read and write files the user already owns, for
  offline single-player use.

You must own a legitimate copy of War Thunder to use these tools on its files.
