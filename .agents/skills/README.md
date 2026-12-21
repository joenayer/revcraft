# RevCraft Local BIM/IFC & Revit-Parity Skills

Installed directly in the repository (21 skills total) because the global Gemini Skills Manager account is at the 100-skill cap.
All skills below are pure Markdown (zero executable scripts) and carry preserved MIT licenses under `licenses/`.

## RevCraft Workspace Overview Skill (1)

- `revcraft-bim-ifc` — RevCraft workspace BIM/IFC overview and index

## Core IFC Skills (12) — `Impertio-Studio/IFC-Claude-Skill-Package` (MIT)

Full `SKILL.md` plus `references/` (`methods.md`, `examples.md`, `anti-patterns.md`):

- `ifc-core-data-model` — IFC data model fundamentals
- `ifc-core-spatial-structure` — Project/Site/Building/Storey/Space containment rules (`WR41`/`WR31`)
- `ifc-core-relationships` — `IfcRel*` graph patterns (`IfcRelAggregates` vs `IfcRelContainedInSpatialStructure`)
- `ifc-core-validation` — IFC validation rules and checks
- `ifc-syntax-step-physical-file` — STEP P21 physical file syntax
- `ifc-syntax-building-elements` — Walls, doors, windows, slabs, columns, beams, roofs, stairs
- `ifc-syntax-geometry-swept-solid` — Extruded solid geometry representations
- `ifc-syntax-property-sets` — `Pset_*` property set authoring and rules
- `ifc-syntax-quantities` — `Qto_*` quantity takeoff sets
- `ifc-impl-authoring-file` — Writing valid IFC files from scratch
- `ifc-impl-reading-parsing` — Clean-room IFC parsing patterns
- `ifc-agents-file-validator` — Agentic IFC file validation checklist

License: `licenses/IFC-Claude-Skill-Package-MIT.LICENSE`

## Revit-Parity Workflow Specs (5) — `s81/Autodesk--mcp` (MIT)

> **Important:** These workflow specs were written for the Windows `AutodeskMcp` live named-pipe bridge, **not** RevCraft's 4-tool stdio MCP (`eval`, `inspect`, `tx`, `export`). Use them as Revit-parity domain workflow references (audit checklists, bulk parameter edits, QTO, schedule export, wall layout), mapping tool calls to RevCraft's native CLI/MCP surface.

- `revit-model-audit` — Read-only Revit model QA/health audit checklist
- `revit-parameter-bulk-edit` — Filtering elements and bulk parameter updates
- `revit-quantity-takeoff` — Counting and measuring elements by category, type, and level
- `revit-schedule-export` — Schedule extraction and clean CSV/table export
- `revit-walls-from-description` — Turning text descriptions/coordinates into wall segments

License: `licenses/Autodesk--mcp-MIT.LICENSE`

## RevCraft-Native Domain Skills (3) — Wave 4

- `structural-fea-code-design` — Eurocode 2 (EN 1992-1-1) & ACI 318-19 ULS/SLS structural design checks + pure-Rust OOXML `.xlsx` SAF v2.1.0 writer
- `arch-hlr-curtain-wall-detailing` — Parametric sloped glazing curtain wall topology, IBC 2024 / ADA 2010 multi-story stairs & railings, IFC4X3 mapping, and ISO 128 HLR linework
- `distributed-crdt-git-sync` — $\delta$-CRDTs, Hybrid Logical Clocks, causal stability barrier tombstone GC, atomic `git update-ref` CAS, and multi-discipline BIM conflict semantics
