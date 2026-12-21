# AGENTS.md — RevCraft Contributor & Agent Rules

1. **Zero Unsafe & Zero Panics**: `#![forbid(unsafe_code)]` workspace-wide; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `wildcard_imports`, `dbg_macro` are denied in non-test crates.
2. **Strict 6-Layer DAG**: Never introduce upward or sideways crate dependencies; verify with `cargo run -p xtask -- layers`.
3. **Zero Heavy Runtime Bloat**: No `tokio`, `clap`, `wgpu`, or C++ geometry kernels (`OCCT`) in `default-members`. Keep native release binaries ~1–2 MB and MCP schema `< 800` tokens.
4. **Machine-Checked Parity**: Every new Revit capability must be registered in `parity/revit-features.toml` and verified by `cargo run -p xtask -- parity`.
5. **Clean-Room REA**: `.rvt`/`.rfa` support uses clean-room OLE2/CFB binary inspection only — zero disassembly of proprietary binaries and zero GPL code linked.
6. **Single Gate Before Commit**: `cargo run -p xtask -- ci` must pass 100%.
