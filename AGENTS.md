# AGENTS.md — RevCraft Contributor & Agent Rules

1. **Zero Unsafe & Zero Panics**: `#![forbid(unsafe_code)]` workspace-wide; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `wildcard_imports`, `dbg_macro` are denied in non-test crates.
2. **Strict 6-Layer DAG**: Never introduce upward or sideways crate dependencies; verify with `cargo run -p xtask -- layers`.
3. **Zero Heavy Runtime Bloat**: No `tokio`, `clap`, `wgpu`, or C++ geometry kernels (`OCCT`) in `default-members`. Keep native release binaries ~1–2 MB and MCP schema `< 800` tokens.
4. **Machine-Checked Parity**: Every new Revit capability must be registered in `parity/revit-features.toml` and verified by `cargo run -p xtask -- parity`.
5. **Clean-Room REA**: `.rvt`/`.rfa` support uses clean-room OLE2/CFB binary inspection only — zero disassembly of proprietary binaries and zero GPL code linked.
6. **Single Gate Before Commit**: `cargo run -p xtask -- ci` must pass 100%.

## Local BIM/IFC & Revit-Parity Skills

7. **Repo-Local Skills (`.agents/skills/`)**: See [`.agents/skills/README.md`](.agents/skills/README.md) for 26 installed pure-Markdown reference skills (zero scripts, MIT licenses preserved under `.agents/skills/licenses/`):
   - **1 Core Overview Skill**: `revcraft-bim-ifc` (RevCraft workspace BIM/IFC index & conventions).
   - **12 Core IFC Skills** (`Impertio-Studio/IFC-Claude-Skill-Package`): `ifc-core-data-model`, `ifc-core-spatial-structure`, `ifc-core-relationships`, `ifc-core-validation`, `ifc-syntax-step-physical-file`, `ifc-syntax-building-elements`, `ifc-syntax-geometry-swept-solid`, `ifc-syntax-property-sets`, `ifc-syntax-quantities`, `ifc-impl-authoring-file`, `ifc-impl-reading-parsing`, `ifc-agents-file-validator` (each with `SKILL.md` + `references/`).
   - **5 Revit-Parity Workflow Specs** (`s81/Autodesk--mcp`): `revit-model-audit`, `revit-parameter-bulk-edit`, `revit-quantity-takeoff`, `revit-schedule-export`, `revit-walls-from-description` (treat as domain workflow specs mapped to RevCraft's CLI/4-tool stdio MCP, not the Windows `AutodeskMcp` live bridge).
   - **8 RevCraft-Native Domain Skills** (Waves 4, 6 & 7): `structural-fea-code-design` (EC2/ACI 318-19 ULS/SLS + OOXML `.xlsx` SAF v2.1.0), `arch-hlr-curtain-wall-detailing` (sloped glazing, mullion/transom topology, IBC 2024 multi-story stairs/railings, ISO 128 HLR), `distributed-crdt-git-sync` ($\delta$-CRDTs, HLC, causal stability barrier, atomic `git update-ref` CAS), `fea-structural-solver` (SAF intermediate node splitting, RCM + COLSOL skyline `LDL^T`, CST + Batoz DKT flat-shell plate/wall FEA, P-Delta geometric stiffness & modal seismic analysis), `rvt-binary-forensics` (clean-room MS-CFB, 65,249B page stripping, RFC 1950 zlib + truncated-gzip, 12/28/40B `ElemTable` strides, `Formats/Latest`, `Global/History` MS-DTYP GUIDs, `Partitions/*` `GStep`, semantic coverage grading), `mep-network-hardy-cross` (EPANET 2.2 Todini–Pilati GGA pressurized pipe hydraulics + ASHRAE Ch. 21 equal-friction duct sizing), `ifc43-alignment-infra` (ISO 16739-1:2024 `IFC4X3_ADD2` georeferencing, alignments, Fresnel clothoids, linear placement, 14-slot rebar), `bim-4d5d-cost-schedule` (4D CPM phasing, 5D CSI MasterFormat QTO, AACE Class 1–5, EVM).
   - Keep `joenayer/revcraft` strictly private & `PROPRIETARY`.
