# RevCraft Endstate Architecture & Roadmap

RevCraft is a pure-Rust, zero-bloat, AI-agent-native BIM engine targeting **110% Autodesk Revit parity** at **100× lighter footprint and 100× faster execution**.

## Architectural Invariants (Mechanically Enforced in `xtask`)
1. **Strict 6-Layer Acyclic Crate DAG**: `L0 revcraft-geom` → `L1 revcraft-bim` → `L2 revcraft-formats` → `L3 revcraft-engine` → `L4 revcraft-lang` → `L5 {revcraft-cli, revcraft-mcp, revcraft-wasm}`.
2. **Zero `unsafe` in Core**: `[workspace.lints.rust] unsafe_code = "forbid"` enforced by `cargo xtask safety`.
3. **Zero Panics in Production Paths**: `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented` denied workspace-wide.
4. **Machine-Checked Parity Ledger**: Every shipped capability in `parity/revit-features.toml` maps to a real automated test.
5. **Real Non-Stub WASM**: `cargo xtask wasm` verifies a compiled `wasm-bindgen` artifact (`> 16 KiB`).

## Shipped Milestones
- **Wave 1 (v0.1.0)**: 6-layer workspace, watertight B-Rep kernel, multi-discipline BIM data model, `RevCraft-Pipe` DSL + GBNF, IFC4X3/GLB/OBJ/DXF/SVG/PNG exporters, O(1) CoW transactions, sub-800-token 4-tool stdio MCP.
- **Wave 2 (v0.2.0)**:
  - Clean-room `.rvt`/`.rfa` 65,249-byte page stripping, `Partitions/*` multi-member gzip + Revit 2024+ `u64` ElementRecord decoding, `PartAtom` XML parsing.
  - Full ISO 10303-21 STEP tokenizer, `StepGraph`, and `IfcLocalPlacement` transform chain importer.
  - Mitered L/T/X wall corner joins, ISO 6946 compound wall thermal properties, AISC W-shape steel profiles, 3D concrete rebar cages, Darcy-Weisbach/Huebscher MEP sizing, 15-axis 3D OBB/SAT Hard & Clearance clash detection.
  - Pure-Rust Vector PDF 1.7 architectural sheet plotter (`ANSI D`, `ARCH D`, `A1`, `A3`).
  - `wasm-bindgen` zero-WASI WebAssembly package (`@revcraft/wasm`).
  - 110% Beyond Revit: Git-native semantic BIM diff (`revcraft diff`), IBC 2024 / ADA 2010 / ACI 318-19 compliance + SARIF 2.1.0 (`revcraft check`), CSI MasterFormat QTO & AACE Class 5 cost estimation (`revcraft qto`).

## Wave 3 Targets
- Analytic Hidden-Line Removal (HLR) sections & elevations on PDF sheets.
- Structural Analytical Format (SAF) & BS 8666 bar bending schedule export.
- Curved arc/spline walls and sloped glazing curtain systems.
- Multi-user CRDT worksharing over Git refs.
