# Contributing

Thanks for helping. A few rules keep the project usable and legally clean.

## Before you start

- Read `NOTICE.md`. This is an AGPL-3.0-or-later project derived from WT-Offline.
- Do **not** commit game files, data packs, executables, captured traffic, or account data.
- Keep changes scoped: one logical change per pull request.

## Build and test

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --package wtools
```

On Windows, a linker is required (MSVC Build Tools or MinGW-w64). Most contributors use
the default MSVC toolchain; the project also builds with the GNU toolchain:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
cargo +stable-x86_64-pc-windows-gnu test
```

## Style

- `cargo fmt` is mandatory.
- Prefer small, focused modules; the existing crates mirror the upstream TypeScript
  packages on purpose, so ports are easy to review.
- Every new parser or writer needs a round-trip test.
- Do not add `unsafe` without a written safety argument in a comment.
- Avoid new dependencies unless they remove a meaningful amount of code.

## Licensing of contributions

By opening a pull request you agree that your contribution is licensed under
AGPL-3.0-or-later, the same license as the rest of the project.
