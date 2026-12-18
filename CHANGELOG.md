# Changelog

## Unreleased — patcher and server core

### Added

- `wt-exepatch`: PE32+ section and RVA/file-offset mapping, function ranges from the
  exception directory, wildcard byte patterns, `signature` / `string_ref` / `within`
  locating, captures and rel32 fixups, variant selection, verified patch plans, and
  writing into a copy. Also reads the executable's `major.minor.build.revision` version.
- `wt-patcher`: rewrite server addresses in `config/network.blk` and the `network` block of
  `config/settings.blk`; edit BLK documents inside a data pack while keeping every other
  file byte for byte; apply GUI script patches to `gui.vromfs.bin` from a patch folder the
  user supplies (CRLF-insensitive matching, one variant per patch, no half-applied patch);
  turn on the offline feature flags in `config/game_settings.blk`, reveal the hidden
  tech-tree vehicles in `config/shop.blk`, add a placeholder decal/skin index, and register
  gift-vehicle and Premium store bundle GUIDs in `config/gui.blk`; hard-link or byte-copy a
  game folder, skipping player data folders; remove a target before writing so a
  hard-linked stock file is never changed.
- `wtools`: `game-copy`, `patch-check`, `patch-apply`. Patch definitions are not bundled;
  `--patches` points at a patch set the user supplies, with `exe/` and/or `gui/`.
- `wt-server`: one loopback port that speaks plain HTTP and TLS (self-signed certificate
  made on first start), local accounts in `accounts.json` with scrypt hashes and atomic
  writes, yuplay2 sign-in answers (session token plus HS256 JWT), the local registration
  page and endpoint, and a char service that answers unknown actions with an empty BLK.
  Runs on `ring` + `rustls`, so the Windows GNU build needs no OpenSSL.
- `wtools`: `serve` starts the local server, `account-add` creates an account from the
  command line.
- `wt-patcher::native` and `wt-exepatch::parse_site_spec`: resolve the network hook's
  `patches/native/<module>.jsonc` sites against the stock executable with the same
  `signature` / `string_ref` / `within` locating and captures as exe patches, respect module
  dependencies, produce `exe.time_date_stamp`, `exe.size_of_image` and `native.<site>[.<capture>]`
  lines for `wto_ws.cfg`, and report unavailable modules as patch failures for essential
  feature blocking. `build_game_copy` writes `win64/wto_ws.dll` and `win64/wto_ws.cfg` when
  given a hook input.
- `native/wto-net`: the Windows network hook library (`wto_ws.dll`, upstream C sources with
  MinHook) and `build.ps1` (MSVC, falling back to MinGW-w64 gcc); CI and the Windows release
  archive build and ship the DLL next to `wtools.exe`. `patch-apply` refuses to build when
  native modules exist but the DLL is missing (`--hook-dll` selects it).
- `wtools launch` builds the offline copy on first run (or `--rebuild`), starts the local
  server, launches `win64/aces.exe` with the offline arguments and stops the server when the
  game exits; `wtools diagnose` checks the copy files, hook settings against the executable
  identity, port, native value count and accounts.
- `wt-server`: reads the new-account template, tech-tree branches and reserve vehicles from
  the player's `char.vromfs.bin`; creates each player's profile with starting balances and
  saves it as a binary BLK; handles initial metadata, profile loading, client preference
  updates, EULA acceptance and first-choice unlock/crew assignments. Cloud settings
  (`cln_get_meta_blk`, `cln_get_general_blk`, `cln_set_general_blk`, `cln_bulk_set_gblk`)
  are stored per player under `saves/<userId>/cloud-settings/`, with zstd/zlib/gzip
  decompression and PBBD batch uploads. The rules layer extracts the vehicle catalogue, shop
  tree, unlocks, rank requirements, crew skills, vehicle equipment and research efficiency
  from the player's char pack. Every profile read brings its derived state up to date (open
  ranks, earned unlocks, vehicle statuses and research targets, modification records and
  statuses, initial stock and `autoRefillWeapons` refills). Research, purchase and crew
  actions (`cln_set_researchable`, `cln_reset_researchable`, `cln_convert_exp`,
  `cln_move_exp_to_unit`, `cln_move_exp_to_module`, `cln_buy_aircraft`, `cln_buy_slot`,
  `cln_bulk_train_aircraft`, `cln_train_aircraft`, `cln_upgrade_crew`,
  `cln_purchase_skill_points`, `cln_specialize_crew`) are implemented, together with
  modification/weapon/spare purchases and presets (`cln_buy_modification`,
  `cln_buy_all_modification`, `cln_buy_spare_aircrafts`, `cln_buy_weapon`,
  `cln_enable_modifications`, `cln_save_weapon_presets`), unlocks and decorations
  (`cln_buy_unlock`, `cln_buy_resource`, `cln_save_decals`, `cln_save_attachables`), classic
  items (`cln_buy_item`, `cln_set_current_booster`, `cln_set_current_personal_discount`,
  `cln_set_current_wager`, `cln_apply_spare_item`), the player card and showcase
  (`cln_select_title`, `cln_save_pilot_appearance`, `cln_save_profile_showcase`,
  `cln_get_showcases`, `cln_get_users_terse_info`) and the `cln_get_price_ex` price table.
  Profile refresh also expires old items and repairs damaged vehicles over time. Other char
  actions still receive an empty BLK until their rules are ported.
- Synthetic PE tests for locating, captures, fixups and verified writes, plus opt-in
  real-data tests that rewrite the stock `char` and `aces` packs. Server tests cover the
  HTTP parser, account store, sign-in, registration checks and a full TLS request.

- `wt-server` matching: LZ4 packets, AES-128-CBC envelopes, RSA session-key unwrap and
  AES-GCM JWT check, `mlogin.login` bound to an account, clusters/settings/game-mode
  requests, `wtmm_static.calc_ranks`, `match.enqueue`/`leave_queue`/`check_reconnect`,
  `mrooms.leave_room`, encrypted `mrpc.generic_notify` push and `wto_battle.fact`.
- `wt-server` battle system: game modes loaded lazily from `mis.vromfs.bin`, matchmaker
  (mode/mission choice, coalitions, bot pools with lazily parsed loadouts, extra battle
  slots, spawn score, mission settings wire tree, launch notification), live log and streak
  awards, and `cln_wto_finish_battle` settlement (economy rewards, boosters, wagers,
  premium/talisman, RP investment and module research, crew XP, damage/repair, expense
  compensation, award/result logs, debriefing, idempotent re-settlement). Profile refresh
  grants support-plane modifications and trims user logs to 80.
- `wt-server` chat: IRC server with CAP/NICK/USER/PING/JOIN/PART/PRIVMSG/NOTICE/NAMES/LIST/
  TOPIC/MODE/WHO/WHOIS/XTJOIN/XTMETA/QUIT, broadcasts, private chat and discussion threads;
  dldata CDN hosts answer 404.

### Security

- `patch-apply` refuses essential-patch failures, refuses the stock folder as output (or a
  folder containing it), and refuses a Steam library without explicit confirmation.

## 0.1.0 — 2026-12-07

First public foundation release.

### Added

- `wt-blk`: binary BLK decode/encode for all Dagor value types, shared name maps,
  deterministic bundle GUIDs, and text output.
- `wt-vromfs`: `.vromfs.bin` container (zstd, XOR obfuscation, MD5) and image
  (name/data tables, optional SHA-1 digests) read/write.
- `wt-jsonc`: JSON with line and block comments.
- `wtools` CLI: `vromfs-list`, `vromfs-extract`, `vromfs-put`, `blk-text`, `blk-reencode`,
  `jsonc`, `guid`.
- Round-trip tests for every parser and writer, plus a `vromfs-extract` blocklist for
  absolute paths, `..`, and backslashes.
- Opt-in `WT_GAME_DIR` smoke test that validates both directions against real game data.
- GitHub Actions CI on Linux, Windows and macOS, plus tagged release binaries.

### Security

- `vromfs-extract` rejects absolute paths, `..`, and backslashes.
