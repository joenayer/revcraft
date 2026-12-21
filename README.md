# RevCraft

**A pure-Rust, zero-bloat, AI-agent-native BIM engine built for 100% Autodesk Revit parity — 100× lighter and faster.**

Inspired by the agentic kernel discipline of [`wrong-nebula/sculta`](https://github.com/wrong-nebula/sculta) and the pure-Rust engine-first craft of [`storytold/pdfcraft`](https://github.com/storytold/pdfcraft).

## Quickstart

```bash
cargo build --release
./target/release/revcraft eval --strict \
  --out out/model.ifc,out/model.glb,out/plan.dxf \
  --draw out/plan.svg --render out/iso.png \
  --schedule walls examples/two_story_office.rcp
```

## AI Agent Integration (MCP & CLI)

- **MCP Server**: `revcraft-mcp --root /path/to/workspace` (4 core tools: `eval`, `inspect`, `tx`, `export`, `< 800` tokens total)
- **Constrained Decoding Grammar**: `revcraft spec --gbnf` (`grammar/revcraft_pipe.gbnf`)
- **Clean-Room `.rvt`/`.rfa` Inspector**: `revcraft rvt-inspect model.rvt`
- **Agent Guides**: See `SKILL.md`, `AGENTS.md`, `llms.txt`, and `spec/capability-map.md`.

## Quality Gates

```bash
cargo run -p xtask -- ci
```

Runs downward-only 6-layer DAG verification (`layers`), machine-checked Revit feature parity (`parity/revit-features.toml`), zero-warning Clippy (`#![forbid(unsafe_code)]`, zero `unwrap`/`expect`/`panic`), full workspace tests, and `wasm32-unknown-unknown` compilation check.
