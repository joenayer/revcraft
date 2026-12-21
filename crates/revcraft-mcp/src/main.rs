//! `revcraft-mcp`: Zero-dep stdio JSON-RPC 2.0 MCP Server (< 800 o200k tokens).
//! Exposes 4 core tools (`eval`, `inspect`, `tx`, `export`) with O(1) CoW
//! transactions, IBC 2024/ADA compliance, CSI MasterFormat QTO, Vector PDF 1.7 plotting,
//! `--root` filesystem sandboxing, and `catch_unwind` isolation.

use revcraft_bim::analysis::{
    check_building_code, code_report_to_sarif, compute_qto, qto_to_markdown,
};
use revcraft_bim::bbs::{RoundingMode, bbs_to_csv, bbs_to_markdown, generate_bbs_for_model};
use revcraft_bim::bem::{EnvelopePreset, analyze_model_bem, bem_report_to_markdown};
use revcraft_bim::mep_network::{analyze_model_mep, mep_report_to_markdown};
use revcraft_bim::schedule4d::{schedule_report_to_markdown, synthesize_schedule_from_model};
use revcraft_bim::structural_code::{
    DesignCode, check_model_structural_codes, structural_report_to_markdown,
};
use revcraft_engine::Session;
use revcraft_formats::fea::{FeaLoadOptions, fea_report_to_markdown, solve_saf_fea};
use revcraft_formats::pdf::ViewPreset;
use revcraft_formats::{export_schedule_csv, saf};
use revcraft_lang::{SPEC_CORE, eval_script, topic_doc};
use serde_json::{Value, json};
use std::io::{BufRead as _, Write as _};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--root"
            && let Some(dir) = args.get(i + 1)
        {
            roots.push(PathBuf::from(dir));
            i += 2;
            continue;
        }
        i += 1;
    }

    let mut session = Session::new();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = stdin.lock();
    let mut line = String::new();

    loop {
        line.clear();
        let Ok(n) = reader.read_line(&mut line) else {
            break;
        };
        if n == 0 {
            break;
        }
        if line.len() > MAX_LINE_BYTES {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32600, "message": "request exceeds 16 MiB limit" }
            });
            let mut out = stdout.lock();
            let _ = writeln!(out, "{err}");
            let _ = out.flush();
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {e}") }
                });
                let mut out = stdout.lock();
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "revcraft-mcp", "version": env!("CARGO_PKG_VERSION") }
                }
            })),
            "notifications/initialized" => None,
            "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools_schema() }
            })),
            "tools/call" => {
                let call_res = catch_unwind(AssertUnwindSafe(|| {
                    handle_tool_call(&mut session, &params, &roots)
                }));
                let result = match call_res {
                    Ok(v) => v,
                    Err(_) => json!({
                        "isError": true,
                        "content": [{ "type": "text", "text": "internal panic caught safely; session preserved" }]
                    }),
                };
                Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {method}") }
            })),
        };

        if let Some(msg) = resp {
            let mut out = stdout.lock();
            let _ = writeln!(out, "{msg}");
            let _ = out.flush();
        }
    }
}

/// Compact 4-tool MCP schema strictly under 800 o200k tokens.
pub fn tools_schema() -> Value {
    json!([
        {
            "name": "eval",
            "description": SPEC_CORE,
            "inputSchema": {
                "type": "object",
                "required": ["code"],
                "properties": {
                    "code": { "type": "string" },
                    "strict": { "type": "boolean" },
                    "out": { "type": "array", "items": { "type": "string" } },
                    "sheet": { "type": "string", "enum": ["ansi-d", "arch-d", "a1", "a3"] },
                    "view": { "type": "string", "enum": ["iso", "top", "front", "right"] },
                    "size": { "type": "integer" }
                }
            }
        },
        {
            "name": "inspect",
            "description": "Query BIM docs (topic), elements (select), schedules, lint/clashes, IBC/ADA code_check, or CSI qto.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topic": { "type": "string", "enum": ["arch", "struct", "mep", "families", "views", "formats", "invariants"] },
                    "select": { "type": "string" },
                    "schedule": { "type": "string", "enum": ["walls", "doors", "windows", "rooms", "mep", "boq"] },
                    "lint": { "type": "boolean" },
                    "code_check": { "type": "string", "enum": ["summary", "sarif"] },
                    "qto": { "type": "boolean" },
                    "cci": { "type": "number" },
                    "bbs": { "type": "string", "enum": ["md", "csv", "json"] },
                    "saf": { "type": "string", "enum": ["md", "json"] },
                    "design": { "type": "string", "enum": ["ec2", "aci318", "both", "json"] },
                    "fea": { "type": "string", "enum": ["md", "json"] },
                    "udl_kn_m": { "type": "number" },
                    "p_delta": { "type": "boolean" },
                    "modes": { "type": "integer" },
                    "lateral_x_kn": { "type": "number" },
                    "mep": { "type": "string", "enum": ["md", "json"] },
                    "schedule4d": { "type": "string", "enum": ["md", "json"] },
                    "bem": { "type": "string", "enum": ["md", "json"] }
                }
            }
        },
        {
            "name": "tx",
            "description": "O(1) Copy-on-Write transaction control.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["checkpoint", "rollback", "undo", "reset"] },
                    "tag": { "type": "string" }
                }
            }
        },
        {
            "name": "export",
            "description": "Export model to .ifc, .glb, .obj, .dxf, .svg, .pdf, .png, .saf, .xlsx, .csv, or .json.",
            "inputSchema": {
                "type": "object",
                "required": ["paths"],
                "properties": {
                    "paths": { "type": "array", "items": { "type": "string" } },
                    "level": { "type": "string" },
                    "sheet": { "type": "string", "enum": ["ansi-d", "arch-d", "a1", "a3"] },
                    "section": { "type": "string", "enum": ["north", "south", "east", "west", "section-aa"] },
                    "hidden_lines": { "type": "boolean" },
                    "view": { "type": "string" },
                    "size": { "type": "integer" }
                }
            }
        }
    ])
}

fn handle_tool_call(session: &mut Session, params: &Value, roots: &[PathBuf]) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match name {
        "eval" => {
            let code = args.get("code").and_then(Value::as_str).unwrap_or("");
            let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(true);
            let view = args.get("view").and_then(Value::as_str).unwrap_or("iso");
            let sheet = args
                .get("sheet")
                .and_then(Value::as_str)
                .unwrap_or("arch-d");
            let size = args.get("size").and_then(Value::as_u64).unwrap_or(512) as u32;
            match eval_script(session, code, strict) {
                Ok(obs) => {
                    let mut text = obs.text.clone();
                    let mut export_err = false;
                    if obs.ok
                        && let Some(outs) = args.get("out").and_then(Value::as_array)
                    {
                        for item in outs {
                            if let Some(p) = item.as_str() {
                                match session.export_to_path_with_sheet(
                                    &PathBuf::from(p),
                                    roots,
                                    None,
                                    size,
                                    view,
                                    sheet,
                                ) {
                                    Ok(bytes) => text.push_str(&format!(
                                        "\nexported: {p} ({} bytes)",
                                        bytes.len()
                                    )),
                                    Err(e) => {
                                        export_err = true;
                                        text.push_str(&format!("\nexport error ({p}): {e}"));
                                    }
                                }
                            }
                        }
                    }
                    json!({ "isError": !obs.ok || export_err, "content": [{ "type": "text", "text": text }] })
                }
                Err(e) => {
                    json!({ "isError": true, "content": [{ "type": "text", "text": format!("error: {e}") }] })
                }
            }
        }
        "inspect" => {
            let mut lines = Vec::new();
            if let Some(topic) = args.get("topic").and_then(Value::as_str) {
                lines.push(topic_doc(topic).to_string());
            }
            if let Some(sel) = args.get("select").and_then(Value::as_str) {
                let hits = session.select(sel);
                lines.push(format!("select({sel}): {}", hits.join(", ")));
            }
            if let Some(sched) = args.get("schedule").and_then(Value::as_str) {
                lines.push(export_schedule_csv(session.model(), sched));
            }
            if let Some(mode) = args.get("code_check").and_then(Value::as_str) {
                let rep = check_building_code(session.model(), false);
                if mode == "sarif" {
                    lines.push(
                        serde_json::to_string_pretty(&code_report_to_sarif(&rep))
                            .unwrap_or_default(),
                    );
                } else {
                    let mut s = format!(
                        "IBC 2024 / ADA 2010: {} passed, {} errors, {} warnings ({} checks)",
                        rep.passed_count,
                        rep.failed_errors,
                        rep.warnings,
                        rep.findings.len()
                    );
                    for f in rep.findings.iter().filter(|f| !f.passed) {
                        s.push_str(&format!(
                            "\n- [{:?}] {} ({}) [{}]: {}",
                            f.severity, f.rule_id, f.element, f.code_ref, f.message
                        ));
                    }
                    lines.push(s);
                }
            }
            if args.get("qto").and_then(Value::as_bool).unwrap_or(false) {
                let cci = args.get("cci").and_then(Value::as_f64).unwrap_or(1.0);
                let qto = compute_qto(session.model(), cci);
                lines.push(qto_to_markdown(&qto));
            }
            if let Some(bbs_fmt) = args.get("bbs").and_then(Value::as_str) {
                let sched = generate_bbs_for_model(session.model(), RoundingMode::Ceil25, true);
                let txt = match bbs_fmt {
                    "csv" => bbs_to_csv(&sched),
                    "json" => serde_json::to_string_pretty(&sched).unwrap_or_default(),
                    _ => bbs_to_markdown(&sched),
                };
                lines.push(txt);
            }
            if let Some(saf_fmt) = args.get("saf").and_then(Value::as_str) {
                let saf_m = saf::extract_saf_model(session.model(), 0.010, "fixed");
                let txt = if saf_fmt == "json" {
                    serde_json::to_string_pretty(&saf_m).unwrap_or_default()
                } else {
                    saf::saf_to_markdown(&saf_m)
                };
                lines.push(txt);
            }
            if let Some(design_mode) = args.get("design").and_then(Value::as_str) {
                let code = if design_mode == "json" {
                    DesignCode::Both
                } else {
                    DesignCode::parse(design_mode)
                };
                let rep = check_model_structural_codes(session.model(), code);
                let txt = if design_mode == "json" {
                    serde_json::to_string_pretty(&rep).unwrap_or_default()
                } else {
                    structural_report_to_markdown(&rep)
                };
                lines.push(txt);
            }
            if let Some(fea_fmt) = args.get("fea").and_then(Value::as_str) {
                let udl = args.get("udl_kn_m").and_then(Value::as_f64).unwrap_or(25.0);
                let p_delta = args
                    .get("p_delta")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let modal_modes = args.get("modes").and_then(Value::as_u64).unwrap_or(0) as usize;
                let lateral_x_kn = args
                    .get("lateral_x_kn")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let saf_m = saf::extract_saf_model(session.model(), 0.025, "fixed");
                let opts = FeaLoadOptions {
                    beam_udl_kn_m: udl,
                    p_delta,
                    modal_modes,
                    lateral_x_kn,
                    ..FeaLoadOptions::default()
                };
                match solve_saf_fea(&saf_m, &opts) {
                    Ok(rep) => {
                        let txt = if fea_fmt == "json" {
                            serde_json::to_string_pretty(&rep).unwrap_or_default()
                        } else {
                            fea_report_to_markdown(&rep)
                        };
                        lines.push(txt);
                    }
                    Err(e) => {
                        return json!({
                            "isError": true,
                            "content": [{ "type": "text", "text": format!("fea error: {e}") }]
                        });
                    }
                }
            }
            if let Some(mep_fmt) = args.get("mep").and_then(Value::as_str) {
                match analyze_model_mep(session.model(), 40.0, 0.8) {
                    Ok(bundle) => {
                        let txt = if mep_fmt == "json" {
                            serde_json::to_string_pretty(&bundle).unwrap_or_default()
                        } else {
                            mep_report_to_markdown(&bundle)
                        };
                        lines.push(txt);
                    }
                    Err(e) => {
                        return json!({
                            "isError": true,
                            "content": [{ "type": "text", "text": format!("mep error: {e}") }]
                        });
                    }
                }
            }
            if let Some(sched_fmt) = args.get("schedule4d").and_then(Value::as_str) {
                let cci = args.get("cci").and_then(Value::as_f64).unwrap_or(1.0);
                match synthesize_schedule_from_model(session.model(), cci) {
                    Ok(rep) => {
                        let txt = if sched_fmt == "json" {
                            serde_json::to_string_pretty(&rep).unwrap_or_default()
                        } else {
                            schedule_report_to_markdown(&rep)
                        };
                        lines.push(txt);
                    }
                    Err(e) => {
                        return json!({
                            "isError": true,
                            "content": [{ "type": "text", "text": format!("schedule4d error: {e}") }]
                        });
                    }
                }
            }
            if let Some(bem_fmt) = args.get("bem").and_then(Value::as_str) {
                let rep = analyze_model_bem(session.model(), EnvelopePreset::Nycecc2020Zone4A);
                let txt = if bem_fmt == "json" {
                    serde_json::to_string_pretty(&rep).unwrap_or_default()
                } else {
                    bem_report_to_markdown(&rep)
                };
                lines.push(txt);
            }
            if args.get("lint").and_then(Value::as_bool).unwrap_or(false) || lines.is_empty() {
                let obs = session.observe(0.0, true);
                lines.push(obs.text);
            }
            json!({ "content": [{ "type": "text", "text": lines.join("\n") }] })
        }
        "tx" => {
            let action = args.get("action").and_then(Value::as_str).unwrap_or("");
            let tag = args.get("tag").and_then(Value::as_str).unwrap_or("default");
            let res = match action {
                "checkpoint" => {
                    session.checkpoint(tag);
                    Ok(format!(
                        "checkpoint '{tag}' saved at rev=r{}",
                        session.revision
                    ))
                }
                "rollback" => session
                    .rollback(tag)
                    .map(|()| format!("rolled back to '{tag}'")),
                "undo" => session
                    .undo()
                    .map(|()| format!("undid to rev=r{}", session.revision)),
                "reset" => {
                    session.reset();
                    Ok("session reset".to_string())
                }
                other => Err(revcraft_engine::EngineError::UnsupportedFormat(
                    other.to_string(),
                )),
            };
            match res {
                Ok(msg) => json!({ "content": [{ "type": "text", "text": msg }] }),
                Err(e) => {
                    json!({ "isError": true, "content": [{ "type": "text", "text": format!("tx error: {e}") }] })
                }
            }
        }
        "export" => {
            let level = args.get("level").and_then(Value::as_str);
            let view = args.get("view").and_then(Value::as_str).unwrap_or("iso");
            let sheet = args
                .get("sheet")
                .and_then(Value::as_str)
                .unwrap_or("arch-d");
            let section = args
                .get("section")
                .and_then(Value::as_str)
                .and_then(ViewPreset::parse);
            let hidden = args
                .get("hidden_lines")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let size = args.get("size").and_then(Value::as_u64).unwrap_or(512) as u32;
            let mut summary = Vec::new();
            let mut is_err = false;
            if let Some(paths) = args.get("paths").and_then(Value::as_array) {
                for p in paths {
                    if let Some(ps) = p.as_str() {
                        match session.export_to_path_full(
                            &PathBuf::from(ps),
                            roots,
                            level,
                            size,
                            view,
                            sheet,
                            section,
                            hidden,
                        ) {
                            Ok(bytes) => summary.push(format!("{ps}: {} bytes", bytes.len())),
                            Err(e) => {
                                is_err = true;
                                summary.push(format!("{ps}: ERROR {e}"));
                            }
                        }
                    }
                }
            }
            json!({ "isError": is_err, "content": [{ "type": "text", "text": summary.join("\n") }] })
        }
        other => {
            json!({ "isError": true, "content": [{ "type": "text", "text": format!("unknown tool: {other}") }] })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_schema_is_compact_and_eval_flags_sandbox_error() {
        let schema_str = tools_schema().to_string();
        assert!(
            schema_str.len() < 3200,
            "MCP tool schema too large ({} bytes)",
            schema_str.len()
        );
        let mut s = Session::new();
        let root = std::env::temp_dir().join("revcraft_mcp_unit_root");
        let _ = std::fs::create_dir_all(&root);
        let res = handle_tool_call(
            &mut s,
            &json!({
                "name": "eval",
                "arguments": {
                    "code": "level(\"L1\", 0.0)\nwall(\"W1\", (0,0), (4,0), level=\"L1\", h=3.0, t=0.2)",
                    "out": ["/etc/revcraft_forbidden.pdf"]
                }
            }),
            std::slice::from_ref(&root),
        );
        assert_eq!(res.get("isError").and_then(Value::as_bool), Some(true));
        let _ = std::fs::remove_dir_all(&root);
    }
}
