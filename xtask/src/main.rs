//! Storytold-style enforced repository quality gates (`cargo xtask layers|parity|wasm|ci`).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "ci".to_string());
    let ok = match cmd.as_str() {
        "layers" => check_layers(),
        "parity" => check_parity(),
        "wasm" => run_cmd("cargo", &["check", "-p", "revcraft-wasm", "--target", "wasm32-unknown-unknown"]),
        "ci" => {
            check_layers()
                && check_parity()
                && run_cmd("cargo", &["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"])
                && run_cmd("cargo", &["test", "--workspace"])
                && run_cmd("cargo", &["check", "-p", "revcraft-wasm", "--target", "wasm32-unknown-unknown"])
        }
        other => {
            eprintln!("unknown xtask command: {other} (use: layers | parity | wasm | ci)");
            false
        }
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_cmd(bin: &str, args: &[&str]) -> bool {
    println!(">> {bin} {}", args.join(" "));
    Command::new(bin)
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

/// Enforces strict downward-only layered crate DAG (Storytold `xtask/src/layers.rs` pattern).
fn check_layers() -> bool {
    println!(">> checking 6-layer workspace DAG...");
    let layer_map: BTreeMap<&str, u8> = BTreeMap::from([
        ("revcraft-geom", 0),
        ("revcraft-bim", 1),
        ("revcraft-formats", 2),
        ("revcraft-engine", 3),
        ("revcraft-lang", 4),
        ("revcraft-cli", 5),
        ("revcraft-mcp", 5),
        ("revcraft-wasm", 5),
    ]);

    let Ok(out) = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
    else {
        eprintln!("failed to execute cargo metadata");
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let Ok(meta) = serde_json::from_slice::<Value>(&out.stdout) else {
        eprintln!("failed to parse cargo metadata JSON");
        return false;
    };
    let mut violations = 0usize;
    if let Some(pkgs) = meta.get("packages").and_then(Value::as_array) {
        for pkg in pkgs {
            let name = pkg.get("name").and_then(Value::as_str).unwrap_or("");
            let Some(&src_layer) = layer_map.get(name) else {
                continue;
            };
            if let Some(deps) = pkg.get("dependencies").and_then(Value::as_array) {
                for dep in deps {
                    let dep_name = dep.get("name").and_then(Value::as_str).unwrap_or("");
                    if let Some(&dst_layer) = layer_map.get(dep_name)
                        && dst_layer >= src_layer
                    {
                        eprintln!(
                            "LAYER VIOLATION: {name} (L{src_layer}) -> {dep_name} (L{dst_layer})"
                        );
                        violations += 1;
                    }
                }
            }
        }
    }
    if violations == 0 {
        println!("OK: 0 layer violations across {} workspace crates.", layer_map.len());
        true
    } else {
        eprintln!("FAIL: {violations} layer violations.");
        false
    }
}

/// Validates `parity/revit-features.toml` schema & prints parity ledger counts.
fn check_parity() -> bool {
    println!(">> checking parity/revit-features.toml...");
    let Ok(text) = std::fs::read_to_string("parity/revit-features.toml") else {
        eprintln!("missing parity/revit-features.toml");
        return false;
    };
    let mut ids = BTreeSet::new();
    let mut shipped = 0usize;
    let mut partial = 0usize;
    let mut planned = 0usize;
    let mut cur_id = String::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(val) = l.strip_prefix("id = ") {
            cur_id = val.trim_matches('"').to_string();
            if !ids.insert(cur_id.clone()) {
                eprintln!("DUPLICATE PARITY ID: {cur_id}");
                return false;
            }
        } else if let Some(val) = l.strip_prefix("status = ") {
            match val.trim_matches('"') {
                "shipped" => shipped += 1,
                "partial" => partial += 1,
                "planned" => planned += 1,
                other => {
                    eprintln!("INVALID STATUS '{other}' on {cur_id}");
                    return false;
                }
            }
        }
    }
    let total = shipped + partial + planned;
    if total == 0 {
        eprintln!("parity ledger is empty");
        return false;
    }
    println!(
        "OK: parity ledger verified — {total} Revit features tracked ({shipped} shipped, {partial} partial, {planned} planned)."
    );
    true
}
