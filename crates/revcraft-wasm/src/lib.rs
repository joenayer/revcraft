//! Zero-WASI `wasm-bindgen` WebAssembly bindings (`wasm32-unknown-unknown`)
//! for browser, Cloudflare Workers, and edge runtimes.

use revcraft_bim::analysis::{check_building_code, code_report_to_sarif, compute_qto};
use revcraft_bim::bbs::{RoundingMode, generate_bbs_for_model};
use revcraft_bim::structural_code::{DesignCode, check_model_structural_codes};
use revcraft_engine::Session;
use revcraft_formats::pdf::ViewPreset;
use revcraft_formats::{glb, ifc, pdf, saf, saf_xlsx, svg};
use revcraft_lang::eval_script;
use serde_json::json;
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

/// Renders an analytic HLR orthographic section/elevation sheet to Vector PDF 1.7.
#[wasm_bindgen]
pub fn eval_to_section_pdf(
    script: &str,
    section_preset: &str,
    sheet_size: Option<String>,
    show_hidden: bool,
) -> Result<Vec<u8>, JsValue> {
    let session = eval_strict(script)?;
    let preset = ViewPreset::parse(section_preset)
        .ok_or_else(|| JsValue::from_str("invalid section_preset"))?;
    let sheet = pdf::SheetSize::parse(sheet_size.as_deref().unwrap_or("arch-d"));
    Ok(pdf::export_hlr_section_pdf(
        session.model(),
        preset,
        sheet,
        show_hidden,
    ))
}

/// Generates a BS 8666:2020 Bar Bending Schedule (BBS) as JSON.
#[wasm_bindgen]
pub fn eval_bbs_json(script: &str, strict_bs8666: bool) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let sched = generate_bbs_for_model(session.model(), RoundingMode::Ceil25, strict_bs8666);
    serde_json::to_string_pretty(&sched).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Extracts a Nemetschek Structural Analytical Format (SAF v2.1.0) model as JSON.
#[wasm_bindgen]
pub fn eval_saf_json(
    script: &str,
    snap_tol_mm: f64,
    support_type: Option<String>,
) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let saf_m = saf::extract_saf_model(
        session.model(),
        snap_tol_mm * 1e-3,
        support_type.as_deref().unwrap_or("fixed"),
    );
    serde_json::to_string_pretty(&saf_m).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Exports a native OOXML binary `.xlsx` SAF v2.1.0 workbook directly in the browser.
#[wasm_bindgen]
pub fn eval_to_saf_xlsx(
    script: &str,
    snap_tol_mm: f64,
    support_type: Option<String>,
) -> Result<Vec<u8>, JsValue> {
    let session = eval_strict(script)?;
    let saf_m = saf::extract_saf_model(
        session.model(),
        snap_tol_mm * 1e-3,
        support_type.as_deref().unwrap_or("fixed"),
    );
    Ok(saf_xlsx::export_saf_xlsx(&saf_m))
}

/// Runs Eurocode 2 (EN 1992-1-1) & ACI 318-19 structural ULS/SLS design checks as JSON.
#[wasm_bindgen]
pub fn eval_design_json(script: &str, code: Option<String>) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let dc = DesignCode::parse(code.as_deref().unwrap_or("both"));
    let report = check_model_structural_codes(session.model(), dc);
    serde_json::to_string_pretty(&report).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Evaluates a `RevCraft-Pipe` script and returns a compact WebGL2-ready mesh scene JSON.
#[wasm_bindgen]
pub fn eval_to_mesh_json(script: &str) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let model = session.model();
    let built = model.build_meshes();
    let bbox = model.model_bbox();
    let (bbox_min, bbox_max) = bbox.map_or(([0.0_f32; 3], [1.0_f32; 3]), |b| {
        (
            [b.min.x as f32, b.min.y as f32, b.min.z as f32],
            [b.max.x as f32, b.max.y as f32, b.max.z as f32],
        )
    });
    let meshes: Vec<serde_json::Value> = built
        .into_iter()
        .map(|(name, cat, _id, mesh)| {
            let mut positions = Vec::with_capacity(mesh.vertices.len() * 3);
            for v in &mesh.vertices {
                positions.push(v.x as f32);
                positions.push(v.y as f32);
                positions.push(v.z as f32);
            }
            let mut indices = Vec::with_capacity(mesh.triangles.len() * 3);
            for t in &mesh.triangles {
                indices.push(t[0]);
                indices.push(t[1]);
                indices.push(t[2]);
            }
            json!({
                "name": name,
                "category": format!("{cat:?}"),
                "color": mesh.color,
                "positions": positions,
                "indices": indices,
            })
        })
        .collect();
    let scene = json!({
        "project": model.project_name,
        "elements": model.total_elements(),
        "bbox_min": bbox_min,
        "bbox_max": bbox_max,
        "meshes": meshes,
    });
    serde_json::to_string(&scene).map_err(|e| JsValue::from_str(&e.to_string()))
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
