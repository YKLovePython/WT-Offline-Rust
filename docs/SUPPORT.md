# Support matrix

This document states exactly what the Rust port supports and what it deliberately leaves
out. The repository ships tooling and format/protocol implementations only: no game files,
no patch definitions, no executable patches and no resolved addresses.

## Playable loop

| Step | Supported | Notes |
|---|---|---|
| Build offline copy from the stock game | ✅ | `wtools patch-apply` rewrites packs, applies a user-supplied patch set (`exe/`, `gui/`, `native/`), writes `win64/wto_ws.dll` and `wto_ws.cfg`; hard links by default, temporary files removed before write, Steam-library confirmation required |
| Network redirection / LocalMP | ✅ | `native/wto-net` (`wto_ws.dll`, upstream C hook + MinHook); host names resolve to `127.0.0.2`, connections go to `127.0.0.1:<port>`, IPv6/outbound fails; local battle modules use addresses resolved from the stock `aces.exe` into `wto_ws.cfg` |
| Local server / TLS | ✅ | One loopback port: TLS→HTTP, first byte `1`→matching, IRC handshake→IRC, else HTTP; self-signed certificate kept in the data folder |
| Accounts, registration, sign-in | ✅ | `accounts.json` with scrypt, local registration page, yuplay2 session token + HS256 JWT, matching `mlogin.login` with RSA session-key unwrap and JWT check |
| Profile and saves | ✅ | Per-account binary BLK profile based on the stock `config/default_user.blk`; cloud settings (4 actions, PBBD batches) stored per account |
| Hangar / research / economy | ✅ | Research targets and conversion, vehicle/slot purchase, crew training/skills/specialization, modifications/weapons/spares/presets, unlocks/decorations, classic items/boosters/discounts/wagers, player card/showcase, price table (`cln_get_price_ex`), free repair over time and item expiry |
| Chat | ✅ | IRC server: handshake, channels, topics, names/list/who/whois, private messages, notices, mode, XTJOIN/XTMETA, multi-session broadcast and discussion threads |
| Matchmaking / queue | ✅ | Game modes from the user's `mis.vromfs.bin` (19 playable modes), `wtmm_static.calc_ranks`, `match.enqueue`/`leave_queue`/`check_reconnect`, mode/mission/coalition/bot/extra-slot selection, encrypted `mrpc.generic_notify` `wto_battle.launch` with mission settings wire tree |
| Battle live facts | ✅ | `wto_battle.fact` records events/lives/kills/nuclear strikes and returns newly completed award streaks |
| Battle settlement | ✅ | `cln_wto_finish_battle`: boosters, wagers, premium/talisman rewards, RP investment with cross-branch redirection, module research, crew XP, vehicle damage/repair, expense compensation, award/result logs, debriefing, idempotent re-settlement |
| Launcher | ✅ minimal CLI | `wtools launch` (build if needed/`--rebuild`, start server, run `aces.exe` with offline args, stop server on exit) and `wtools diagnose` (copy files, hook settings vs. executable, port, accounts) |
| CDN data (`dldata`) | ✅ minimal | CDN hosts answer 404 so the offline client does not fetch online content |

## Patch-set requirements

- `--patches` must point at a patch set written for **your** game build. Patches are
  version-specific signature/text edits; when an essential patch (`A-Offline startup`,
  `A-Isolation from the official game`, `A-No Gaijin connections`) is unavailable,
  `patch-apply` refuses to write anything.
- `native/` module definitions are resolved against the stock `aces.exe`; a module with a
  missing site is reported unavailable, and modules depending on it are disabled too. No
  addresses or patch definitions are bundled with this repository.
- `wto_ws.dll` is shipped in the Windows release next to `wtools.exe`; from a clone build it
  with `powershell -File native\wto-net\build.ps1` (MSVC or MinGW-w64 gcc).

## Explicitly out of scope

- **Squadrons / clans**: no clan state, clan research or clan chat semantics beyond plain
  IRC channels.
- **Marketplace / Gaijin Market**: not implemented; no item trading or sales.
- **Web store / payments**: no store purchases, loot boxes, entitlement purchases or
  web-shop simulation. The local store page URL is redirected only so the client stays
  local; unsupported requests receive empty/default responses.
- **Trophies / inventory**: trophy/box opening and inventory consumption beyond classic
  items are not ported; unported char actions return an empty BLK so the client can
  continue.
- **Hangar miscellaneous actions**: not needed for the playable loop; these also return an
  empty BLK.
- **Online play / anti-cheat**: no connection to Gaijin services and no anti-cheat bypass.
  The hook refuses outbound non-loopback connections.
- **Game client / renderer**: unchanged closed-source Dagor engine.
- **GUI launcher**: the minimal launcher is the `wtools` CLI; a Tauri GUI and save-manager
  UI are not implemented.
- **In-game replay/spectator extras and event-only flows** beyond the upstream patch set's
  coverage of the local battle loop.

## Verification status

Automated tests cover every crate, including opt-in tests against a real game install
(`WT_GAME_DIR`) for pack rewriting, GUI patches, matching enqueue/notification and battle
settlement. A full interactive client run requires a Windows machine with the game client
and a patch set matching that exact build; the repository cannot include either.
