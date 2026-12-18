# wto_ws.dll — Windows network hook library

This is the upstream C hook library (`native/wto-net` of WT-Offline, AGPL-3.0-or-later) that
the patched `aces.exe` loads. It is kept in C because it installs inline hooks with MinHook
directly into the game process:

- host-name resolution (`getaddrinfo`, `GetAddrInfoW`, `gethostbyname`) answers every host
  name other than `localhost` and numeric addresses with the marker address `127.0.0.2`;
- connection and datagram calls (`connect`, `WSAConnect`, `ConnectEx`, `sendto`, `WSASendTo`)
  send the marker address and any address outside loopback to `127.0.0.1:<port>`;
- the `local_mp_*` modules bridge local multiplayer battle simulation (players, loadout,
  kills, events, awards, scores, nuclear support, damage notices) using addresses and
  structure offsets resolved from the **stock** `aces.exe` by `wt-patcher` (`native.rs`) and
  written into `wto_ws.cfg` next to the DLL.

The DLL reads `wto_ws.cfg` (written by `wtools patch-apply`) and logs every decision to
`wto_ws.log` next to itself. If a `native.<site>` line is missing or the executable identity
(`exe.time_date_stamp`, `exe.size_of_image`) differs, the LocalMP modules stay disabled while
the resolver and connection hooks still work. If the hooks cannot be installed at all,
`DllMain` fails so the game refuses to start instead of silently going online.

## Build

Windows only, x64. Requires Visual Studio C++ build tools or MinGW-w64 gcc (the build
script prefers MSVC and falls back to gcc):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File native\wto-net\build.ps1
# writes build\native\wto_ws.dll
```

`wtools patch-apply --patches <patch-set>` looks for `wto_ws.dll` next to `wtools.exe` (or
takes `--hook-dll <path>`) and writes it together with `wto_ws.cfg` into `win64\` of the
offline game copy. The GitHub Release archive for Windows already contains the DLL.

## Files

- `src/` — upstream hook sources: `hook_config.c`, `redirect_rules.c`, `resolver_hooks.c`,
  `connection_hooks.c`, `dll_main.c`, and the `local_mp_*.c` modules.
- `../third_party/minhook/` — MinHook (BSD-2-Clause) used to install the hooks.
