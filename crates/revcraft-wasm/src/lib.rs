//! Zero-WASI `wasm-bindgen` WebAssembly bindings (`wasm32-unknown-unknown`)
//! for browser, Cloudflare Workers, and edge runtimes.

use revcraft_bim::analysis::{check_building_code, code_report_to_sarif, compute_qto};
use revcraft_engine::Session;
use revcraft_formats::{glb, ifc, pdf, svg};
use revcraft_lang::eval_script;
use wasm_bindgen::prelude::*;

/// Evaluates a `RevCraft-Pipe` script and returns an IFC4X3 STEP document.
#[wasm_bindgen]
pub fn eval_to_ifc(script: &str) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    Ok(ifc::export_ifc4(session.model()))
}

/// Evaluates a `RevCraft-Pipe` script and returns a 2D architectural floor plan SVG.
#[wasm_bindgen]
pub fn eval_to_svg(script: &str, level_filter: Option<String>) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    Ok(svg::draw_floor_plan_svg(
        session.model(),
        level_filter.as_deref(),
    ))
}

/// Evaluates a `RevCraft-Pipe` script and returns a pure-Rust Vector PDF 1.7 sheet.
#[wasm_bindgen]
pub fn eval_to_pdf(
    script: &str,
    level_filter: Option<String>,
    sheet_size: Option<String>,
) -> Result<Vec<u8>, JsValue> {
    let session = eval_strict(script)?;
    let sheet = pdf::SheetSize::parse(sheet_size.as_deref().unwrap_or("arch-d"));
    Ok(pdf::export_sheet_pdf(
        session.model(),
        level_filter.as_deref(),
        sheet,
    ))
}

/// Evaluates a `RevCraft-Pipe` script and returns a binary glTF 2.0 (`.glb`) buffer.
#[wasm_bindgen]
pub fn eval_to_glb(script: &str) -> Result<Vec<u8>, JsValue> {
    let session = eval_strict(script)?;
    Ok(glb::export_glb(session.model()))
}

/// Runs IBC 2024 / ADA 2010 building-code compliance and returns SARIF 2.1.0 JSON.
#[wasm_bindgen]
pub fn check_code_sarif(script: &str, strict_metric_815mm: bool) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let report = check_building_code(session.model(), strict_metric_815mm);
    let sarif = code_report_to_sarif(&report);
    serde_json::to_string_pretty(&sarif).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Computes a CSI MasterFormat quantity takeoff & AACE Class 5 cost report as JSON.
#[wasm_bindgen]
pub fn compute_qto_json(script: &str, cci: f64) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let qto = compute_qto(session.model(), cci);
    serde_json::to_string_pretty(&qto).map_err(|e| JsValue::from_str(&e.to_string()))
}

fn eval_strict(script: &str) -> Result<Session, JsValue> {
    let mut session = Session::new();
    let obs =
        eval_script(&mut session, script, true).map_err(|e| JsValue::from_str(&e.to_string()))?;
    if !obs.ok {
        return Err(JsValue::from_str(&obs.text));
    }
    Ok(session)
}
