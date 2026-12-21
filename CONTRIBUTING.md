# Contributing to RevCraft

## Development Setup
- Rust `1.95+` (Edition 2024) with `wasm32-unknown-unknown` target:
  ```bash
  rustup target add wasm32-unknown-unknown
  ```

## Mandatory Quality Gate
Before opening any PR, run the full local CI gate:
```bash
cargo run -p xtask -- ci
```
This enforces:
1. 6-layer DAG isolation (`cargo xtask layers`)
2. Parity ledger integrity (`cargo xtask parity`)
3. `#![forbid(unsafe_code)]` across all 7 core/CLI/MCP crates (`cargo xtask safety`)
4. `cargo clippy --workspace --all-targets -- -D warnings`
5. `cargo test --workspace`
6. Non-stub `wasm-bindgen` release build (`cargo xtask wasm`)

## Clean-Room Policy
All `.rvt`/`.rfa` binary inspection code in `revcraft-formats` must remain strictly clean-room and based exclusively on publicly documented formats and black-box file inspection. Never link proprietary SDKs or copy decompiled code.
