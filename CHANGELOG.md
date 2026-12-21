# Changelog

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
