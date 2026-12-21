---
name: revcraft
description: Pure-Rust AI-agent-native Revit-parity BIM modeling, clash detection, IFC4.3/GLB/DXF/SVG/PNG export, and clean-room .rvt/.rfa inspection via CLI and MCP.
---
# RevCraft Agent Skill

Use `revcraft` (CLI) or `revcraft-mcp` (stdio MCP) to author, validate, schedule, draw, render, and export parametric BIM models in milliseconds.

## Core Workflow
1. Write a `RevCraft-Pipe` script (`project`, `level`, `grid`, `wall | door | window`, `floor`, `roof`, `stair`, `room`, `column`, `beam`, `foundation`, `duct`, `pipe`, `family`, `place`).
2. Call `eval(code=..., strict=true, out=["model.ifc", "model.glb", "plan.svg", "iso.png"])` in **one turn**.
3. Use `inspect(topic="arch|struct|mep|families|views|formats|invariants")` for on-demand syntax without bloating context.
4. Use `tx(action="checkpoint|rollback|undo|reset")` for O(1) Copy-on-Write exploration.
5. Inspect legacy `.rvt`/`.rfa` files read-only via `revcraft rvt-inspect <file.rvt>`.
