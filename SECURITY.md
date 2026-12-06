# Security policy

## Scope

`wtools` parses binary files that may come from third parties. A malformed data pack must
never write outside the output directory, execute code, or panic in a way that corrupts
unrelated files.

## Reporting

Please report suspected vulnerabilities through GitHub's **Security → Report a
vulnerability** (private advisory) instead of a public issue.

Include:

- the affected command and version,
- a minimal reproducer (a tiny synthetic file is best — never attach game assets),
- the observed and expected behaviour.

## Known boundaries

- The tools do not connect to the internet and do not bypass anti-cheat.
- Offline use only. Do not use them against live Gaijin services.
- Only operate on files you own.
