# Changelog

## [0.6.0] - 2026-12-21
### Added
- **Automatic SAF Intermediate Node Splitting (`revcraft_formats::saf`)**: 3-pass intersection & subdivision engine (`split_curve_members_and_surfaces`) that detects interior 3D member-member crossings, deterministically splits continuous multi-story columns and multi-bay beams (`Name#1`, `Name#2`, deterministic `SPLIT:...` UUIDs), and inserts collinear interior nodes along `SafSurfaceMember` edges so multi-story models (including `examples/two_story_office.rcp`) solve out of the box.
- **Sparse RCM Skyline `LDL^T` Solver & 2D/3D Flat-Shell Plate/Shear-Wall FEA (`revcraft_formats::fea`)**: Replaced dense $O(n^2)$ matrix assembly with Reverse Cuthill-McKee (RCM) node reordering + Bathe `COLSOL` in-place `LDL^T` skyline factorization (`MAX_SOLVER_DOFS` = `12_000` native / `4_800` wasm32) and 18×18 flat-shell elements (`CST` membrane + 3-point Hammer Batoz `DKT` bending + zero-rigid-body-mode drilling DOF), ear-clipping polygon triangulation, `--slab-kpa` CLI support, and Navier square-plate verification (`< 3%` error on 8×8 mesh).
- **Clean-Room Binary `.rvt` Stream Forensics (`revcraft_formats::rvt_cfb`)**: Added RFC 1950 zlib + truncated-gzip bounded decompression with `total_in()` zip-bomb cap (`RvtCfbError::StreamTooLarge`), strict `Global/ElemTable` 12/28/40-byte stride detection + owner/partition edges, clean-room text-line `Formats/Latest` class schema & `Global/PartitionTable` workset extraction, `EPIS`-prefixed `Global/History` MS-DTYP mixed-endian episode GUIDs + lossless `UniqueId` synthesis, `Partitions/*` `GStep`/`GNode`/`GElem` marker counting, and semantic per-stream coverage grading (`Full`/`Partial`/`Detected`/`None`).
- **2 New Repo-Local Domain Skills (23 Total)**: Authored `.agents/skills/fea-structural-solver/SKILL.md` and `.agents/skills/rvt-binary-forensics/SKILL.md`, indexed in `.agents/skills/README.md` and `AGENTS.md`.

## [0.5.0] - 2026-12-21
### Added
- **Direct-Stiffness 3D Matrix FEA Solver & Automated ULS Rebar Detailing (`revcraft_formats::fea`)**: Pure-Rust 12×12 Euler-Bernoulli 3D frame element stiffness matrix, 3D direction-cosine transformation, consistent gravity/UDL nodal load vectors, Dirichlet boundary-condition partitioning, partial-pivoting linear solver with singularity guard, nodal displacements, support reactions, member end/midspan envelopes (`N, Vy, Vz, T, My, Mz`), and automated Eurocode 2 (EN 1992-1-1) + ACI 318-19 discrete rebar & stirrup callouts (`revcraft fea`, MCP `inspect(fea=...)`, WASM `eval_fea_json`).
- **Clean-Room `.rfa` Extrusion/Sweep/Revolve/Blend Geometry Decoding (`revcraft_formats::rvt_cfb`)**: Decodes `RfaSolidKind::{Extrusion, Sweep, Revolve, Blend}` primitives (with void tagging, unit conversion, and bounding-box partition fallback diagnostics) and generates watertight `PolyMesh` solids via `rfa_primitives_to_meshes`.
- **Interactive 2D Plan/Section Viewports & Click-to-Inspect BIM Properties (`web/viewer/` + `@revcraft/wasm`)**: WebGL2 offscreen color-ID framebuffer `readPixels` object picking, selection highlight, BIM Property Inspector panel, interactive **2D Floor Plan (SVG)** (`eval_to_svg`) and **Section A-A (HLR SVG)** (`eval_to_section_svg` via `svg::draw_hlr_section_svg`) viewport tabs with hidden-line toggle, and one-click **3D FEA & Rebar** analysis in the browser.

## [0.4.0] - 2026-12-21
### Added
- **Sloped Glazing & Curtain Wall Systems**: Tilted 3D plane-frame B-Rep builder (`revcraft_geom::curtain_stair`) with continuous mullions, trimmed inner-face transoms, inset IGU glazing panels, `sloped_glazing(...)` / `curtain_system(...)` DSL commands, and IFC4X3 `IFCCURTAINWALL` / `IFCROOF(..., .USERDEFINED.)` `'SLOPEDGLAZING'` + `IFCRELAGGREGATES` decomposition (`IFCMEMBER` + `IFCPLATE`).
- **Multi-Story Stairs & IBC 2024 Railings**: Straight, L-shape (`l_winder`), and U-shape (`u_return`) multi-story stair generator with intermediate landings, closed guard/handrail balusters meeting IBC 2024 §§1011/1014/1015, and IFC4X3 `IFCSTAIR` -> `IFCSTAIRFLIGHT` + `IFCSLAB(.LANDING.)` + `IFCRAILING(.GUARDRAIL.)`.
- **Eurocode 2 (EN 1992-1-1) & ACI 318-19 Structural Design Engine**: Deterministic ULS flexure, ULS shear (with and without stirrups), short tied column axial capacity & slenderness, and SLS span-to-depth deflection checks (`revcraft design --code ec2|aci318|both`, MCP `inspect(design=...)`, WASM `eval_design_json`).
- **Native Pure-Rust OOXML `.xlsx` SAF v2.1.0 Writer**: Zero-external-XLSX-crate binary OOXML ZIP + DEFLATE + IEEE 802.3 CRC-32 generator (`revcraft_formats::saf_xlsx`) emitting 8 compliant SAF sheets (including row-oriented `Model` sheet) via `revcraft saf --xlsx`, `revcraft eval --out model.xlsx`, MCP `export`, and WASM `eval_to_saf_xlsx`.
- **Clean-Room `.rvt`/`.rfa` `BasicFileInfo` & Family Geometry**: Structured `BasicFileInfoDetails` decoding (`format_year`, `build`, `locale`, `worksharing`, `central_model_path`, `is_saved_in_later_version`), `RevitPreview*` prefix matching, and `.rfa` `PartAtom` / `Partitions/*` `FamilyGeometrySummary`.
- **CRDT Causal Stability Barrier GC & Delta Extraction**: `ack_vector`, `record_ack`, `compact_stable_tombstones`, `delta_since`, and `revcraft workset compact`.
- **Browser `@revcraft/wasm` WebGL2 Viewer**: Zero-dependency vanilla ES2022 + WebGL2 viewer (`web/viewer/index.html`, `web/viewer/viewer.js`) with `dFdx`/`dFdy` flat-shaded B-Rep lighting, live `RevCraft-Pipe` evaluation, EC2/ACI 318 readout, and one-click `.ifc`/`.xlsx`/`.glb`/`.pdf` client-side exports.
- **3 New Repo-Local BIM Domain Skills**: `structural-fea-code-design`, `arch-hlr-curtain-wall-detailing`, and `distributed-crdt-git-sync` under `.agents/skills/` (indexed in `AGENTS.md`).

## [0.3.0] - 2026-12-21
### Added
- **Analytic HLR Sections & Elevations on Vector PDF 1.7**: BVH-accelerated 2D Cyrus-Beck segment-interval hidden-line removal (`revcraft_geom::hlr`) with section-plane cut-loop poché, orthographic view presets (`north`, `south`, `east`, `west`, `section-aa`), optional dashed hidden lines (`--hidden-lines`), and level datum tags.
- **Curved Arc & Cubic Bézier Walls**: Parametric `WallCurve::{Line, Arc { mid }, CubicBezier { c1, c2 }}` across all 6 layers — 3-point circle center/radius resolution, DXF bulge (`42`) round-trip, 16-pt Gauss-Legendre arc-length quadrature, watertight curved wall solids with hosted doors/windows, IFC4X3 `IFCTRIMMEDCURVE(IFCCIRCLE)` & `IFCBSPLINECURVEWITHKNOTS`, SVG footprints, and `arc_wall(...)` / `arc_mid` / `bulge` / `bezier` DSL syntax.
- **BS 8666:2020 Bar Bending Schedules & Nemetschek SAF v2.1.0 Export**: Exact Table 2 mandrel/radius lookup (`4d`/`7d`, `r = 87 mm` for `25 mm`), Table 3 shape codes (`00`, `11`, `21`, `51`, `63`, `99` + strict seismic 135° warning), 25 mm cut-length rounding, `revcraft bbs`, plus spatial-hash node-snapping `revcraft saf` JSON + 7-sheet CSV + Markdown export.
- **Git-Native CRDT BIM Worksharing**: Pure-Rust state-based CvRDT (`revcraft_engine::crdt`) with Hybrid Logical Clock (`Hlc`), monotonic LWW-Element-Map + tombstones (provably commutative, associative, idempotent), non-blocking advisory workset soft-locks, and CAS `git update-ref` persistence under `refs/revcraft/worksets/<peer>` (`revcraft workset claim|relinquish|status|sync`).
- **Expanded MCP & WASM**: `revcraft-mcp` `inspect(bbs, saf)` and `export(section, hidden_lines)`; `@revcraft/wasm` `eval_to_section_pdf`, `eval_bbs_json`, and `eval_saf_json`.

## [0.2.0] - 2026-12-21
### Added
- **Clean-room `.rvt`/`.rfa` decoding**: 65,249-byte ECC page stripping, `Partitions/*` multi-member gzip scanning, Revit 2024+ `u64` ElementRecord category/bbox decoding, and `PartAtom` XML type extraction.
- **Full IFC4/IFC4X3 STEP round-trip importer**: ISO 10303-21 tokenizer, `StepGraph`, and `IfcLocalPlacement` 4×4 transform resolver.
- **BIM Geometry & Engineering Parity**: Mitered L/T/X wall corner joins, ISO 6946 thermal R/U calculations, AISC W-shape steel extrusions, 3D concrete rebar cages, Darcy-Weisbach / Swamee-Jain / Huebscher MEP sizing, and 15-axis 3D OBB/SAT Hard & Clearance clash detection.
- **Pure-Rust Vector PDF 1.7 Sheet Plotter**: Zero-external-PDF-crate architectural sheet exporter (`ANSI D`, `ARCH D`, `A1`, `A3`) with wall poché, Bézier door swings, grids, room tags, dimension chains, title blocks, and schedules.
- **Real `wasm-bindgen` WebAssembly Package**: `@revcraft/wasm` exporting `eval_to_ifc`, `eval_to_svg`, `eval_to_pdf`, `eval_to_glb`, `check_code_sarif`, and `compute_qto_json`.
- **110% Beyond Revit**:
  - `revcraft diff` — Git-native semantic BIM diff with element, field, and AACE Class 5 cost deltas.
  - `revcraft check` — IBC 2024 / ADA 2010 / ACI 318-19 building code engine with SARIF 2.1.0 output.
  - `revcraft qto` — CSI MasterFormat 2020 quantity takeoff & AACE Class 5 cost bands (`md`, `csv`, `json`).
- **Mechanical Guardrails & OSS Infra**: `xtask safety` (`forbid(unsafe_code)`), `xtask wasm` (non-stub verification), `.github/workflows/{ci,release}.yml`, `deny.toml`, `ENDSTATE.md`, `CONTRIBUTING.md`, `SECURITY.md`.

## [0.1.0] - 2026-12-21
### Added
- Initial 6-layer pure-Rust RevCraft workspace (`revcraft-geom` through `revcraft-cli`, `revcraft-mcp`, `revcraft-wasm`, `xtask`).
