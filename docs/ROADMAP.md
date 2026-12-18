# Roadmap

The upstream project is a Node.js server, an Electron launcher, a C hook DLL, and a set of
TypeScript format packages. This port replaces them one layer at a time, bottom-up.

## Phase 0 — foundation (this repository, started)

- [x] `wt-blk`: binary BLK decode/encode, shared name map, text output, GUIDs
- [x] `wt-vromfs`: container, zstd + XOR, image table, read/write
- [x] `wt-jsonc`: JSON with comments
- [x] `wtools`: list/extract/put vromfs, BLK to text, JSONC, GUID
- [x] CI on Linux/Windows/macOS and tagged release binaries

## Phase 1 — patcher

Port `packages/patcher`, `packages/exepatch` and `packages/vromfs` usage:

- [x] address rewriting in `config/network.blk` and `config/settings.blk`
- [x] GUI script patches
- [x] offline feature flags in `config/game_settings.blk`
- [x] reveal hidden tech-tree vehicles in `config/shop.blk`
- [x] placeholder decal/skin index and store bundle GUIDs
- [x] PE image parsing and signature-based exe patches (`wt-exepatch`)
- [x] **incremental / hard-link game copy** so users do not need a second 95 GB copy
- [ ] network hook (`wto_ws.dll` equivalent) so bare Gaijin host names resolve locally

## Phase 2 — server core

Port the protocol-independent parts of `apps/server` first:

- [x] one loopback port with protocol sniffing (TLS -> HTTP; matching and IRC stubs)
- [x] TLS certificate made on first start and kept in the data folder
- [x] local accounts (`accounts.json`, scrypt password hashes, atomic writes)
- [x] yuplay2 sign-in (session token and HS256 JWT) and the registration page
- [x] read the new-account profile template and reserve vehicles from the player's char pack
- [x] per-account binary BLK profile saves with atomic writes
- [x] initial metadata, profile loading, client preference updates, EULA and first-choice actions
- [x] cloud settings sync (`cln_get_meta_blk`, `cln_get_general_blk`, `cln_set_general_blk`,
      `cln_bulk_set_gblk`, PBBD batch streams)
- [x] static data read from the player's `char.vromfs.bin`: vehicle catalogue and shop tree,
      unlock prices and vehicle unlocks, rank/era requirements, crew slot prices, crew skills,
      vehicle equipment and research efficiency
- [x] derived profile state refreshed on every read: open ranks, earned unlocks, vehicle
      statuses and research targets, modification/weapon records, modification statuses,
      initial stock and `autoRefillWeapons` top-ups
- [x] research and purchase actions: `cln_set_researchable`, `cln_reset_researchable`,
      `cln_convert_exp`, `cln_move_exp_to_unit`, `cln_move_exp_to_module`, `cln_buy_aircraft`,
      `cln_buy_slot`
- [x] crew actions: `cln_bulk_train_aircraft`, `cln_train_aircraft`, `cln_upgrade_crew`,
      `cln_purchase_skill_points`, `cln_specialize_crew`
- [x] modification, weapon and spare actions: `cln_buy_modification`,
      `cln_buy_all_modification`, `cln_buy_spare_aircrafts`, `cln_buy_weapon`,
      `cln_enable_modifications`, `cln_save_weapon_presets`
- [x] unlocks, decorations and classic items: `cln_buy_unlock`, `cln_buy_resource`,
      `cln_save_decals`, `cln_save_attachables`, `cln_buy_item`, `cln_set_current_booster`,
      `cln_set_current_personal_discount`, `cln_set_current_wager`, `cln_apply_spare_item`
- [x] player card: `cln_select_title`, `cln_save_pilot_appearance`,
      `cln_save_profile_showcase`, `cln_get_showcases`, `cln_get_users_terse_info`
- [x] `cln_get_price_ex` price table (vehicles, modifications, weapons, spares, repair,
      specialization, skins/decals/attachables, skill packs, unlocks, items)
- [x] free repair over time and expired-item cleanup on profile refresh
- [ ] remaining char actions: hangar misc actions, trophies/inventory, store entitlements
      (the local web store, marketplace and squadrons are out of scope for the playable loop)
- [ ] matching protocol, chat (IRC), battles and battle settlement

Then the rules layer (research, economy, crews, items, squadrons, battles), module by
module, behind the same interfaces.

## Phase 3 — launcher

Replace Electron with a Tauri app (or a plain native GUI):

- small binary, low RAM, fast cold start
- install wizard, patch check, save management, diagnostics

## Phase 4 — packaging

- signed release binaries
- reproducible builds
- upgrade path from the upstream launcher's save directory

## Non-goals

- Rewriting the game client or the renderer (closed source, GPU-bound).
- Online play or anti-cheat bypass.
- Bundling game data.
