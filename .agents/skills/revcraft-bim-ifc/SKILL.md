---
name: revcraft-bim-ifc
description: Pure-Rust BIM, IFC4X3 STEP, clean-room .rvt/.rfa inspection, IBC 2024/ADA compliance, and RevCraft-Pipe DSL workflows for RevCraft.
---

# RevCraft BIM & OpenBIM Agent Skill

Use this skill whenever working on `/home/joelmayer/workspace/revcraft` or authoring/auditing BIM models with `revcraft` / `revcraft-mcp`.

## Core Invariants
1. **Strict 6-Layer DAG**: `revcraft-geom (L0)` → `revcraft-bim (L1)` → `revcraft-formats (L2)` → `revcraft-engine (L3)` → `revcraft-lang (L4)` → `revcraft-cli | revcraft-mcp | revcraft-wasm (L5)`.
2. **Zero `unsafe` & Zero Panics**: `#![forbid(unsafe_code)]`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`.
3. **Clean-Room Only**: All `.rvt`/`.rfa` binary inspection (`revcraft-formats/src/rvt_cfb.rs`) must remain strictly clean-room (OLE2/CFB v3/v4, 65,249-byte ECC page strip, bounded gzip inflation, `PartAtom` XML). Never link proprietary SDKs.
4. **IFC4X3 Fidelity**:
   - Every `IfcGloballyUniqueId` must be 22 IFC-base64 chars starting with `0..=3`.
   - Use `StepGraph` (`revcraft-formats/src/step.rs`) with UTF-8-safe slicing and chained `IfcLocalPlacement` 4×4 resolution.
5. **Vector PDF 1.7 Plotting**:
   - Pure-Rust PDF 1.7 with `flate2` `/FlateDecode` only; encode WinAnsi bytes `>= 0x80` as pure-ASCII PDF octal escapes (`\262` for `²`).

## CLI & MCP Verification Workflow
```bash
cargo fmt --all -- --check
cargo run -p xtask -- ci
cargo deny check
./target/release/revcraft eval examples/two_story_office.rcp --out /tmp/plan.svg,/tmp/sheet.pdf,/tmp/model.ifc,/tmp/model.glb
./target/release/revcraft check examples/two_story_office.rcp --format sarif
./target/release/revcraft qto examples/two_story_office.rcp --format md
./target/release/revcraft diff base.rcp target.rcp
```
