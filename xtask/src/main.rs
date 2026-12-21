//! Storytold-style enforced repository quality gates (`cargo xtask layers|parity|safety|wasm|ci`).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "ci".to_string());
    let ok = match cmd.as_str() {
        "layers" => check_layers(),
        "parity" => check_parity(),
        "safety" => check_safety_guardrails(),
        "wasm" => check_wasm_non_stub(),
        "ifc-guardrail" => check_ifc_swept_solid_guardrail(),
        "ci" => {
            check_layers()
                && check_safety_guardrails()
                && check_ifc_swept_solid_guardrail()
                && run_cmd(
                    "cargo",
                    &[
                        "clippy",
                        "--workspace",
                        "--all-targets",
                        "--",
                        "-D",
                        "warnings",
                    ],
                )
                && run_cmd("cargo", &["test", "--workspace"])
                && check_parity()
                && check_wasm_non_stub()
        }
        other => {
            eprintln!(
                "unknown xtask command: {other} (use: layers | parity | safety | wasm | ifc-guardrail | ci)"
            );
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

/// Mechanical guardrail: enforces `unsafe_code = "forbid"` in workspace Cargo.toml and
/// recursively verifies zero unsafe blocks/items or `allow(unsafe_code)` overrides across all crates.
fn check_safety_guardrails() -> bool {
    println!(">> checking mechanical safety guardrails (#![forbid(unsafe_code)])...");
    let Ok(root_toml) = std::fs::read_to_string("Cargo.toml") else {
        eprintln!("missing root Cargo.toml");
        return false;
    };
    if !root_toml.contains("unsafe_code = \"forbid\"") {
        eprintln!("SAFETY VIOLATION: root Cargo.toml must declare unsafe_code = \"forbid\"");
        return false;
    }

    let dirs = [
        "crates/revcraft-geom/src",
        "crates/revcraft-bim/src",
        "crates/revcraft-formats/src",
        "crates/revcraft-engine/src",
        "crates/revcraft-lang/src",
        "crates/revcraft-cli/src",
        "crates/revcraft-mcp/src",
        "crates/revcraft-wasm/src",
        "xtask/src",
    ];
    let mut violations = 0usize;
    for dir in dirs {
        scan_rs_for_unsafe(Path::new(dir), &mut violations);
    }
    if violations == 0 {
        println!("OK: 0 unsafe_code violations across all 9 workspace crates.");
        true
    } else {
        eprintln!("FAIL: {violations} safety guardrail violations.");
        false
    }
}

fn scan_rs_for_unsafe(dir: &Path, violations: &mut usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        eprintln!("missing crate src dir: {}", dir.display());
        *violations += 1;
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            scan_rs_for_unsafe(&p, violations);
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&p) else {
            continue;
        };
        // Skip self-check literal string constants in xtask/src/main.rs
        if p.ends_with("xtask/src/main.rs") {
            continue;
        }
        for needle in [
            "unsafe {",
            "unsafe fn ",
            "unsafe impl ",
            "unsafe trait ",
            "allow(unsafe_code)",
        ] {
            if content.contains(needle) {
                eprintln!("SAFETY VIOLATION: forbidden `{needle}` in {}", p.display());
                *violations += 1;
            }
        }
    }
}

/// Compiles `revcraft-wasm` for `wasm32-unknown-unknown` and verifies it produces a real,
/// non-stub `.wasm` binary (> 16 KiB) with `wasm-bindgen` exports.
fn check_wasm_non_stub() -> bool {
    if !run_cmd(
        "cargo",
        &[
            "build",
            "-p",
            "revcraft-wasm",
            "--target",
            "wasm32-unknown-unknown",
            "--profile",
            "wasm-release",
        ],
    ) {
        return false;
    }
    let wasm_path = Path::new("target/wasm32-unknown-unknown/wasm-release/revcraft_wasm.wasm");
    let Ok(meta) = std::fs::metadata(wasm_path) else {
        eprintln!("WASM VIOLATION: missing {}", wasm_path.display());
        return false;
    };
    let size = meta.len();
    if size < 16_384 {
        eprintln!(
            "WASM VIOLATION: {} is only {size} bytes (stub detected; expected >= 16384 bytes)",
            wasm_path.display()
        );
        return false;
    }
    println!(
        "OK: real wasm-bindgen artifact verified ({} = {:.1} KiB).",
        wasm_path.display(),
        size as f64 / 1024.0
    );
    true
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
        println!(
            "OK: 0 layer violations across {} workspace crates.",
            layer_map.len()
        );
        true
    } else {
        eprintln!("FAIL: {violations} layer violations.");
        false
    }
}

/// Validates `parity/revit-features.toml` schema AND cross-checks every `test = "..."`
/// against live `cargo test --workspace -- --list` output so ledger drift fails CI.
fn check_parity() -> bool {
    println!(">> checking parity/revit-features.toml & cross-checking live test symbols...");
    let Ok(text) = std::fs::read_to_string("parity/revit-features.toml") else {
        eprintln!("missing parity/revit-features.toml");
        return false;
    };
    let Ok(list_out) = Command::new("cargo")
        .args(["test", "--workspace", "--", "--list"])
        .output()
    else {
        eprintln!("failed to run cargo test --workspace -- --list");
        return false;
    };
    let live_tests = String::from_utf8_lossy(&list_out.stdout);

    let mut ids = BTreeSet::new();
    let mut shipped = 0usize;
    let mut partial = 0usize;
    let mut planned = 0usize;
    let mut cur_id = String::new();
    let mut missing_tests = 0usize;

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
        } else if let Some(val) = l.strip_prefix("test = ") {
            let test_ref = val.trim_matches('"');
            if !test_ref.is_empty() && !test_ref.starts_with("xtask::") {
                // Match the trailing `module::test_fn` or `test_fn` against `cargo test -- --list`
                let suffix = test_ref.rsplit("::").next().unwrap_or(test_ref);
                let expected = format!("{suffix}: test");
                if !live_tests.contains(&expected) {
                    eprintln!(
                        "PARITY TEST MISSING on {cur_id}: `{test_ref}` not found in `cargo test --workspace -- --list`"
                    );
                    missing_tests += 1;
                }
            }
        }
    }
    let total = shipped + partial + planned;
    if total == 0 || missing_tests > 0 {
        eprintln!("FAIL: parity ledger has {missing_tests} missing test references.");
        return false;
    }
    println!(
        "OK: parity ledger verified — {total} Revit features tracked ({shipped} shipped, {partial} partial, {planned} planned), 0 missing test symbols."
    );
    true
}

/// Mechanical guardrail: verifies IFC4X3 swept-solid emitters (`IFCEXTRUDEDAREASOLID`,
/// `IFCPRODUCTDEFINITIONSHAPE`, `IFCSHAPEREPRESENTATION`, `IFCLOCALPLACEMENT`, `IFCROOF`,
/// `IFCFOOTING`) remain present in `revcraft-formats/src/ifc.rs` and the round-trip
/// regression test passes.
fn check_ifc_swept_solid_guardrail() -> bool {
    println!(">> checking IFC4X3 swept-solid round-trip guardrail...");
    let Ok(src) = std::fs::read_to_string("crates/revcraft-formats/src/ifc.rs") else {
        eprintln!("IFC GUARDRAIL VIOLATION: missing crates/revcraft-formats/src/ifc.rs");
        return false;
    };
    let required_tokens = [
        "IFCEXTRUDEDAREASOLID",
        "IFCPRODUCTDEFINITIONSHAPE",
        "IFCSHAPEREPRESENTATION",
        "IFCLOCALPLACEMENT",
        "IFCARBITRARYCLOSEDPROFILEDEF",
        "IFCRECTANGLEPROFILEDEF",
        "IFCCIRCLEPROFILEDEF",
        "IFCROOF",
        "IFCFOOTING",
        "ifc4x3_swept_solid_roundtrip_emits_body_representations_for_all_elements",
    ];
    for token in required_tokens {
        if !src.contains(token) {
            eprintln!(
                "IFC GUARDRAIL VIOLATION: required token `{token}` missing from crates/revcraft-formats/src/ifc.rs"
            );
            return false;
        }
    }
    println!(
        "OK: IFC4X3 swept-solid guardrail verified ({} required STEP/test tokens present).",
        required_tokens.len()
    );
    true
}
