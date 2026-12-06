# Notices and attribution

This project is a Rust port of the data-format layer of **WT-Offline**:

- Upstream: <https://github.com/10086-chinesemove/WT-Offline>
- Upstream license: **GNU Affero General Public License v3.0 or later**
- Copyright belongs to the WT-Offline authors and contributors.

The port keeps the same license (AGPL-3.0-or-later). See `LICENSE`.

The local server's registration page under `crates/wt-server/src/assets` is ported from
`apps/server/src/web-ui/web` of the same upstream project.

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
