# Security Policy

## Supported Versions
Security fixes are applied to the latest `0.x` release on `main`.

## Safety & Sandboxing Guarantees
- Core crates enforce `#![forbid(unsafe_code)]` and `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
- `revcraft-mcp` enforces a 16 MiB per-line JSON-RPC cap, `catch_unwind` per-tool isolation, and `--root` filesystem sandbox validation on all exports.
- Clean-room binary parsers (`rvt_cfb`, `step`) bound allocations and reject malformed headers without panicking.

## Reporting a Vulnerability
Please report security issues privately to the repository maintainers rather than opening a public issue. Include reproduction inputs and expected vs. actual behavior.
