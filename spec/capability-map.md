# Capability Map: RevCraft (Pure-Rust Revit-Parity BIM Engine)

| Module id | Crate | Layer | Responsibility | Depends on |
|---|---|---|---|---|
| `geom` | `revcraft-geom` | L0 | `f64` 2D/3D kernel, watertight meshes, wall-opening boolean subdivision, ear-clipping polygons, topological invariants | — |
| `bim` | `revcraft-bim` | L1 | Clean-room `Autodesk.Revit.DB` domain model (Datum, Arch, Struct, MEP, Families, Formula solver, Schedules, Views, Sheets) | `geom` |
| `formats` | `revcraft-formats` | L2 | Clean-room `.rvt`/`.rfa` OLE2/CFB parser, IFC4X3 STEP export/import, glTF/GLB, OBJ, DXF, SVG architectural drafter, headless 3D PNG rasterizer | `geom`, `bim` |
| `engine` | `revcraft-engine` | L3 | O(1) Copy-on-Write `Arc<BimModel>` transactions, strict BIM invariant & 3D clash detector, semantic selectors, sandbox guard, compact observations | `geom`, `bim`, `formats` |
| `lang` | `revcraft-lang` | L4 | `RevCraft-Pipe` BIM DSL, GBNF constrained-decoding grammar, progressive-disclosure topic docs | `geom`, `bim`, `engine` |
| `cli` | `revcraft-cli` | L5 | `revcraft` CLI (`eval`, `rvt-inspect`, `ifc-import`, `spec`), exit codes `0/1/2/3` | `bim`, `formats`, `engine`, `lang` |
| `mcp` | `revcraft-mcp` | L5 | Zero-dep stdio JSON-RPC 2.0 MCP server (4 tools, `< 800` o200k tokens, `--root` sandbox, `catch_unwind`) | `formats`, `engine`, `lang` |
| `wasm` | `revcraft-wasm` | L5 | Opt-in zero-WASI `wasm32-unknown-unknown` library | `formats`, `engine`, `lang` |

Build order: `geom` -> `bim` -> `formats` -> `engine` -> `lang` -> `cli`, `mcp`, `wasm` (enforced mechanically by `cargo xtask layers`).
