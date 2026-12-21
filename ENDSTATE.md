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

- **Wave 3 (v0.3.0)**:
  - Analytic BVH-accelerated 2D Hidden-Line Removal (HLR) sections & elevations (`section-aa`, `section-bb`, `elev-north/south/east/west`) on Vector PDF 1.7 sheets with cut-loop poché, hidden-line dashed projection, and ISO 128 line weights.
  - Curved arc (3-point + bulge) and cubic Bézier walls across all 6 layers (16-pt Gauss-Legendre arc-length quadrature, watertight B-Rep with curved openings, curved floor-plan PDF/SVG/DXF `LWPOLYLINE` bulge + IFC4X3 `IFCTRIMMEDCURVE(IFCCIRCLE)` / `IFCBSPLINECURVEWITHKNOTS`).
  - BS 8666:2020 Bar Bending Schedules (`revcraft bbs`, Table 2 mandrel lookup, Table 3 shape codes `00`/`11`/`21`/`51`/`63`/`99` + seismic 135° links) and Nemetschek SAF v2.1.0 structural analytical export (`revcraft saf`, 3D spatial-hash node snapping + 7-sheet CSV/JSON/Markdown bundle).
  - Git-native CRDT BIM worksharing (`refs/revcraft/worksets/*`, Hybrid Logical Clock, provably commutative/associative/idempotent LWW-Element-Map, CAS `git update-ref`, `revcraft workset claim|relinquish|status|sync`).

- **Wave 4 (v0.4.0)**:
  - Sloped glazing curtain systems (`sloped_glazing`/`curtain_system`) with continuous mullions, trimmed inner-face transoms, IGU panels, and IFC4X3 `IFCCURTAINWALL` / `IFCROOF(.USERDEFINED.)` `'SLOPEDGLAZING'` aggregation; plus multi-story `Straight`/`LShape`/`UShape` stairs with intermediate landings and IBC 2024 guard/handrails.
  - Native pure-Rust OOXML binary `.xlsx` SAF v2.1.0 writer (8 sheets, DEFLATE + CRC-32, zero external Excel crates) and Eurocode 2 (EN 1992-1-1) + ACI 318-19 ULS/SLS structural design checks (`revcraft design`, MCP `inspect(design=...)`, WASM `eval_design_json` + `eval_to_saf_xlsx`).
  - Clean-room `.rvt`/`.rfa` `BasicFileInfoDetails` decoding (`is_saved_in_later_version`), `RevitPreview*` prefix detection, and `.rfa` `PartAtom`/`Partitions/*` `FamilyGeometrySummary`.
  - CRDT causal stability barrier tombstone GC (`compact_stable_tombstones`, `delta_since`, `revcraft workset compact`) and zero-dependency browser `@revcraft/wasm` WebGL2 viewer (`web/viewer/index.html`, `web/viewer/viewer.js`).
  - 3 new domain skills authored and indexed in `.agents/skills/` and `AGENTS.md` (21 total repo-local skills).

- **Wave 5 (v0.5.0)**:
  - Direct-stiffness 3D frame matrix FEA solver on SAF models (`revcraft_formats::fea`) with 12×12 Euler-Bernoulli elements, support reactions, internal force/moment envelopes, and automated Eurocode 2 (EN 1992-1-1) + ACI 318-19 ULS rebar/stirrup detailing (`revcraft fea`, MCP `inspect(fea=...)`, WASM `eval_fea_json`).
  - Clean-room `.rfa` extrusion/sweep/revolve/blend solid primitive decoding (`decode_rfa_primitives`, `rfa_primitives_to_meshes`) with watertight B-Rep output and explicit recovery diagnostics.
  - Interactive 2D Floor Plan (SVG) & Analytic HLR Section A-A (SVG) viewport tabs, WebGL2 offscreen color-ID framebuffer click-to-inspect BIM property drawer, and live 3D FEA readout in `web/viewer/`.

- **Wave 6 (v0.6.0)**:
  - Automatic SAF intermediate node splitting (`saf::split_curve_members_and_surfaces`) so continuous multi-story columns, multi-bay beams, and floor/wall surface boundaries split cleanly at intermediate intersections (fixing `examples/two_story_office.rcp` out of the box).
  - Sparse Reverse Cuthill-McKee (RCM) + Bathe `COLSOL` Skyline `LDL^T` solver (`12,000` native / `4,800` wasm32 DOFs) + 18×18 flat-shell (`CST` + Batoz `DKT` + stabilized drilling DOF) slab/shear-wall plate FEA verified against Navier's analytical simply-supported square plate benchmark.
  - Clean-room binary `.rvt` `Global/ElemTable` (strict 12/28/40-byte strides + owner edges), `Formats/Latest` & `Global/PartitionTable` text-line extractors, `EPIS`-prefixed `Global/History` (MS-DTYP mixed-endian episode GUIDs + lossless `UniqueId` synthesis), `Partitions/*` `GStep` marker counting, RFC 1950 zlib + `total_in()` zip-bomb guard, and semantic stream-coverage grading.
  - 2 new repo-local domain skills authored and indexed in `.agents/skills/` and `AGENTS.md` (`fea-structural-solver`, `rvt-binary-forensics` — 23 total repo-local skills).

- **Wave 7 (v0.7.0)**:
  - P-Delta second-order geometric stiffness $K_G(N, L)$, buckling instability detection, pure-Rust lumped-mass Subspace Iteration modal seismic analysis ($\omega_i, f_i, T_i, \Gamma_i, M_{\text{eff}}$), and ASCE 7 §12.8.7 / EC8 §4.4.2.2 inter-story drift & stability $\theta$ checks (`revcraft fea --p-delta --modes N --lateral-x-kn F`, MCP `inspect`, WASM `eval_fea_advanced_json`).
  - Todini–Pilati Global Gradient Algorithm (GGA) pressurized pipe network hydraulics (3-regime Darcy–Weisbach, parabolic pumps, SPD Cholesky) and ASHRAE Handbook Ch. 21 equal-friction HVAC duct sizing (Altshul–Tsal, Huebscher $D_e$, velocity caps, critical index run, fan static pressure) (`revcraft mep`, MCP `inspect(mep=...)`, WASM `eval_mep_json`).
  - ISO 16739-1:2024 `IFC4X3_ADD2` georeferencing (`IFCPROJECTEDCRS` + `IFCMAPCONVERSION`), horizontal/vertical alignments (`IFCALIGNMENT` + `IFCRELNESTS` + zero-length terminators + Fresnel clothoids), `IFCLINEARPLACEMENT`, and 14-slot `IFCREINFORCINGBAR` lossless round-trip.
  - 3 new repo-local domain skills authored and indexed in `.agents/skills/` and `AGENTS.md` (`mep-network-hardy-cross`, `ifc43-alignment-infra`, `bim-4d5d-cost-schedule` — 26 total repo-local skills).

- **Wave 8 (v0.8.0)**:
  - 4D/5D PDM CPM construction scheduling (`FS`/`SS`/`FF`/`SF` + signed lags, Kahn's + 3-color DFS cycle detection, Total/Free Float, daily S-curve cashflow, PMI/EIA-748 EVM) + ISO 16739-1:2024 IFC4X3 `IFCTASK` / `IFCTASKTIME` / `IFCRELSEQUENCE` / `IFCLAGTIME` / `IFCRELASSIGNSTOPROCESS` export (`revcraft schedule`, MCP `inspect(schedule4d=...)`, WASM `eval_schedule4d_json`).
  - Building Energy Modeling (`revcraft_bim::bem`): ISO 13790/52016 monthly/annual heat balance & EUI, NYCECC 2020 Table 5.5-4 / ASHRAE 90.1 Zone 4A envelope compliance, and BRE/CIBSE split-flux Daylight Factor screening (`revcraft bem`, MCP `inspect(bem=...)`, WASM `eval_bem_json`).
  - Clean-room Scan-to-BIM point-cloud engine (`revcraft_formats::pointcloud`): ASPRS LAS 1.2/1.4 binary + ASCII XYZ/PTS parsing, deterministic `BTreeMap` voxel downsampling, `SplitMix64` RANSAC + 3×3 Jacobi PCA plane refit, USIBD LOA 10–50 deviation audit, and candidate `RevCraft-Pipe` DSL generation (`revcraft scan`, WASM `eval_scan_las_json`).
  - 3 new repo-local domain skills authored and indexed in `.agents/skills/` and `AGENTS.md` (`bem-daylight-thermal`, `pointcloud-scan-to-bim`, `acoustic-rt60-raytrace` — 29 total repo-local skills).

## Wave 9+ Targets
- Room acoustics RT60 (Sabine/Eyring) & BVH geometric ray-tracing reverberation / STI engine (`acoustic-rt60-raytrace`).
- Embodied carbon LCA (EN 15978 A1–C4 / EC3) & whole-life carbon reporting (`embodied-carbon-lca-en15978`).
- Fire egress agent-based crowd simulation & NFPA 101 / IBC travel-distance verification (`fire-egress-agent-sim`).
- Live WebRTC / Git-remote CRDT peer sync inside the browser `@revcraft/wasm` viewer.
