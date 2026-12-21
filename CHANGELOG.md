# Changelog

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
