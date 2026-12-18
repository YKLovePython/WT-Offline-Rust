# rustWT

A Rust port of the data-format layer of [WT-Offline](https://github.com/10086-chinesemove/WT-Offline),
plus `wtools`, a command-line toolkit for War Thunder's offline data files.

[简体中文](README.md) · English

[![CI](https://github.com/YKLovePython/WT-Offline-Rust/actions/workflows/ci.yml/badge.svg)](https://github.com/YKLovePython/WT-Offline-Rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/YKLovePython/WT-Offline-Rust)](https://github.com/YKLovePython/WT-Offline-Rust/releases)

> The goal is **not** to make the game client faster — `aces.exe` and the Dagor engine are
> closed source and GPU-bound. What gets faster is everything around it: the local server,
> the launcher, data unpacking, patching, and BLK parsing.

## Status

| Crate | Upstream | Status |
|---|---|---|
| `wt-blk` | `packages/blk` | ✅ binary BLK read/write, shared names, text output, GUIDs |
| `wt-vromfs` | `packages/vromfs` | ✅ container (zstd + XOR + MD5), image tables (SHA-1), read/write |
| `wt-jsonc` | `packages/jsonc` | ✅ JSON with comments |
| `wt-exepatch` | `packages/exepatch` | ✅ PE32+ parsing, signature/string-ref locating, plan and write |
| `wt-patcher` | `packages/patcher` | ✅ addresses, GUI scripts, feature flags, tech tree, decals, store bundles, hard-link copies |
| `wtools` | new CLI | ✅ list, extract, patch packs; BLK text; GUIDs; offline copy; serve |
| `wt-server` | `apps/server` | 🚧 HTTP/TLS port, accounts, sign-in and registration; char actions and saves pending |
| `wt-launcher` | `apps/launcher` | ⏳ planned as a Tauri app instead of Electron |
| `wto-net` | `native/wto-net` | ⏳ not started (C hook DLL, low priority) |

**This does not start an offline match yet.** It builds a game copy pointed at a local
server, and the server now completes registration and the sign-in handshake, but profiles,
saves and battle logic are still on the [roadmap](docs/ROADMAP.md). The repository ships no
patch definitions or game files; point `--patches` at your own patch set when you have one.

## Install

### Prebuilt binaries

Download from GitHub Releases:

- `wtools-windows-x86_64.zip`
- `wtools-linux-x86_64.tar.gz`
- `wtools-macos-arm64.tar.gz`

Unpack and put `wtools` (`wtools.exe` on Windows) on your `PATH`.

### From source

```bash
git clone https://github.com/YKLovePython/WT-Offline-Rust
cd WT-Offline-Rust
cargo install --path crates/wtools
```

Rust 1.85+. On Windows you also need a linker: Visual Studio Build Tools (MSVC) or
MinGW-w64.

## Usage

All commands operate only on files you already own. Nothing is downloaded and no game
files are bundled.

```bash
# What is inside a pack?
wtools vromfs-list "char.vromfs.bin"

# Extract everything (rejects ../, absolute paths, and backslashes)
wtools vromfs-extract "char.vromfs.bin" -o char/

# Binary BLK to readable text; pass the pack's "nm" name map
wtools blk-text char/config/network.blk --shared char/nm

# Normalise a shared-name/compressed BLK into a self-contained one
wtools blk-reencode char/config/network.blk --shared char/nm -o network.blk

# Replace one file inside a pack and write a patched copy
wtools vromfs-put "char.vromfs.bin" config/network.blk patched.bin -o char.patched.vromfs.bin

# JSONC to plain JSON
wtools jsonc tuning/default.jsonc

# Deterministic GUID for an offline entitlement
wtools guid wto_pack_mig_15
```

### Offline copy and patches

```powershell
# Read-only preview: game version, addresses that would be rewritten, patch plan
wtools patch-check "C:\Program Files (x86)\Steam\steamapps\common\War Thunder"

# Build the offline copy and rewrite server addresses in char/aces packs.
# Hard links by default, so the 95 GB is not copied again; only the rebuilt packs
# (and optionally aces.exe) become private files.
wtools patch-apply "C:\Program Files (x86)\Steam\steamapps\common\War Thunder" `
  "D:\WT-Offline" --port 47115

# With your own patch set (a folder containing exe/ and gui/), also patch aces.exe
# and the GUI scripts
wtools patch-apply "...\War Thunder" "D:\WT-Offline" --patches .\patches

# When the local server sells multi-vehicle packs, register their ids (repeatable)
wtools patch-apply "...\War Thunder" "D:\WT-Offline" --patches .\patches `
  --multi-vehicle-pack wto_pack_bundle

# Only make a hard-link copy, change nothing; use --copy across volumes
wtools game-copy "...\War Thunder" "D:\WT-Copy"
```

Besides addresses, `patch-apply` also:

- turns on the three offline feature flags in `config/game_settings.blk` (skip base
  tutorials, pay with GJN);
- removes the "research first" and "only on sale" hiding flags in `config/shop.blk` so the
  tech tree shows every vehicle;
- stores a placeholder decal/skin index by default (1598 decals pointing at the client's own
  `star` / `panther` textures); use `--no-placeholder-decals` when the player's `cache/` is
  copied;
- registers gift-vehicle `wto_pack_<vehicle>` and Premium-tier GUIDs in `config/gui.blk`
  `bundles/guid` so the shop can open their pages.

The input must be the stock game folder. An already patched copy is detected and refused
(its pack already has `dldata/downloadable_decals.blk`), so patches are never stacked twice.

Writing into a Steam library needs `--steam-library-confirmed`, which protects the online
client. Player data folders (`.game_logs`, `cache`, `replays`, `screenshots`,
`usermissions`) are skipped.

`wtools --help` lists everything.

### Local server (first step)

```powershell
# Start the server; the port must match the one patch-apply wrote into the copy
wtools serve --game "C:\Program Files (x86)\Steam\steamapps\common\War Thunder" `
  --data D:\WT-Data --port 47115

# Or create an account from the command line (reads the password from stdin without --password)
wtools account-add --data D:\WT-Data player Player
```

Open `http://127.0.0.1:47115/register` in a browser to create an account. Accounts are kept
in `D:\WT-Data\accounts.json`; the TLS certificate is made on first start under
`D:\WT-Data\tls\` and is only ever shown to the game, never installed system-wide.
`--verbose` prints every request.

The server answers the health check, registration and yuplay2 sign-in (session token plus
JWT). With `--game`, it reads Gaijin's new-player template, reserve vehicles and the static
rules data (vehicle catalogue, tech tree, unlocks, ranks, crew skills, vehicle equipment,
research efficiency, items and decorations) from the game packs. It persists each account's
profile under `saves/<userId>/profile.blk` and cloud settings under
`saves/<userId>/cloud-settings/`, and implements the initial metadata, profile loading,
client settings, EULA, first-choice, cloud settings, research and purchase, crew, vehicle
modification/weapon/spare, unlock/decoration, classic item, player card/showcase and
`cln_get_price_ex` actions. Char actions that have not been ported yet (hangar misc,
trophies/inventory, store entitlements) still answer with an empty BLK; squadrons, the
marketplace and the web store are outside the playable-loop scope. Matching, chat and
battle settlement come in later steps.

## Build and test

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p wtools
```

On Windows without Visual Studio, the GNU toolchain works too:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
# install MinGW-w64 (for example WinLibs) and put it on PATH
cargo +stable-x86_64-pc-windows-gnu test
```

CI runs formatting, Clippy, tests, and a release build on Ubuntu, Windows, and macOS.
Pushing a `v*` tag builds binaries for all three platforms and attaches them to the release.

### Validate against real data

The repository contains no game files. To test the parsers on your own install:

```powershell
$env:WT_GAME_DIR = "C:\Program Files (x86)\Steam\steamapps\common\War Thunder"
# Optional: your own patch set (with exe/ or gui/) to check it against this build
$env:WT_PATCH_DIR = "D:\wto-patches"
cargo test --workspace
```

With the variable set, `crates/wtools/tests/real_data.rs` extracts `char.vromfs.bin`,
reads `config/network.blk` through the shared name map, re-encodes it as a self-contained
BLK, reads it back, and compares every file after repacking a pack.
`crates/wt-patcher/tests/real_data.rs` additionally rewrites the real `char` and `aces`
packs and confirms a second rewrite changes no address. With `WT_PATCH_DIR` it also
applies the GUI patches to the real `gui.vromfs.bin` and checks that only the scripts an
applied patch targets change. Without the variables the tests skip, so CI needs no game
files.

## Performance expectations

| Scenario | With Rust |
|---|---|
| Game client cold start / frame rate | ❌ unchanged; the bottleneck is the closed client, asset streaming, shader compilation, and the GPU |
| Local server start-up and memory | ✅ much better — native binary, no Node/Electron |
| Unpacking, patching, BLK parsing | ✅ faster, and can be parallelised or mmap'd |
| Launcher size and memory | ✅ Tauri is an order of magnitude smaller than Electron |
| Big AI battles / result calculation | ✅ removes the single-threaded Node event loop bottleneck |

## License and legal

- This is a derivative work of WT-Offline, released under **AGPL-3.0-or-later**.
  See [`LICENSE`](LICENSE) and [`NOTICE.md`](NOTICE.md).
- The repository contains **no** game files, assets, executables, or captured traffic.
- Offline single-player research only. Do not connect to Gaijin's live services, and do
  not bypass or interfere with anti-cheat.
- You must own a legitimate copy of War Thunder to use these tools on its files.

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). Pick a module from [`docs/ROADMAP.md`](docs/ROADMAP.md);
every parser and writer needs a round-trip test.
