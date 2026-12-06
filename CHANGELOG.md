# Changelog

## 0.1.0 — unreleased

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
