//! Zero-WASI `wasm-bindgen` WebAssembly bindings (`wasm32-unknown-unknown`)
//! for browser, Cloudflare Workers, and edge runtimes.

use revcraft_bim::analysis::{check_building_code, code_report_to_sarif, compute_qto};
use revcraft_bim::bbs::{RoundingMode, generate_bbs_for_model};
use revcraft_bim::bem::{EnvelopePreset, analyze_model_bem};
use revcraft_bim::mep_network::analyze_model_mep;
use revcraft_bim::schedule4d::synthesize_schedule_from_model;
use revcraft_bim::structural_code::{DesignCode, check_model_structural_codes};
use revcraft_engine::Session;
use revcraft_formats::fea::{FeaLoadOptions, solve_saf_fea};
use revcraft_formats::pdf::ViewPreset;
use revcraft_formats::pointcloud::{RansacOptions, analyze_point_cloud, parse_las};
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

/// Renders an analytic HLR orthographic section/elevation sheet to SVG for browser 2D viewports.
#[wasm_bindgen]
pub fn eval_to_section_svg(
    script: &str,
    section_preset: &str,
    show_hidden: bool,
) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let preset = ViewPreset::parse(section_preset)
        .ok_or_else(|| JsValue::from_str("invalid section_preset"))?;
    Ok(svg::draw_hlr_section_svg(
        session.model(),
        preset,
        show_hidden,
    ))
}

/// Runs 3D direct-stiffness matrix FEA on the extracted SAF frame with EC2/ACI 318 rebar detailing.
#[wasm_bindgen]
pub fn eval_fea_json(script: &str, udl_kn_m: f64) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let saf_m = saf::extract_saf_model(session.model(), 0.025, "fixed");
    let opts = FeaLoadOptions {
        beam_udl_kn_m: if udl_kn_m.is_finite() { udl_kn_m } else { 25.0 },
        ..FeaLoadOptions::default()
    };
    let rep = solve_saf_fea(&saf_m, &opts).map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_json::to_string_pretty(&rep).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Runs 3D FEA with optional P-Delta geometric stiffness, modal seismic extraction, and lateral drift.
#[wasm_bindgen]
pub fn eval_fea_advanced_json(
    script: &str,
    udl_kn_m: f64,
    p_delta: bool,
    modal_modes: usize,
    lateral_x_kn: f64,
) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let saf_m = saf::extract_saf_model(session.model(), 0.025, "fixed");
    let opts = FeaLoadOptions {
        beam_udl_kn_m: if udl_kn_m.is_finite() { udl_kn_m } else { 25.0 },
        p_delta,
        modal_modes,
        lateral_x_kn: if lateral_x_kn.is_finite() {
            lateral_x_kn
        } else {
            0.0
        },
        ..FeaLoadOptions::default()
    };
    let rep = solve_saf_fea(&saf_m, &opts).map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_json::to_string_pretty(&rep).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Runs Todini–Pilati GGA pipe network hydraulics & ASHRAE equal-friction duct sizing as JSON.
#[wasm_bindgen]
pub fn eval_mep_json(
    script: &str,
    reservoir_head_m: f64,
    target_friction_pa_m: f64,
) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let head = if reservoir_head_m.is_finite() {
        reservoir_head_m
    } else {
        40.0
    };
    let friction = if target_friction_pa_m.is_finite() && target_friction_pa_m > 0.0 {
        target_friction_pa_m
    } else {
        0.8
    };
    let bundle = analyze_model_mep(session.model(), head, friction)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_json::to_string_pretty(&bundle).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Synthesizes a 4D/5D PDM CPM schedule + daily S-curve cashflow from a `RevCraft-Pipe` script as JSON.
#[wasm_bindgen]
pub fn eval_schedule4d_json(script: &str, cci: f64) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let rep = synthesize_schedule_from_model(session.model(), cci)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_json::to_string_pretty(&rep).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Runs ISO 13790/52016 Building Energy Modeling + NYCECC 2020/ASHRAE 90.1 + BRE split-flux daylight as JSON.
#[wasm_bindgen]
pub fn eval_bem_json(script: &str, preset: Option<String>) -> Result<String, JsValue> {
    let session = eval_strict(script)?;
    let ep = match preset
        .as_deref()
        .unwrap_or("nycecc2020")
        .to_ascii_lowercase()
        .as_str()
    {
        "ashrae901" | "ashrae" => EnvelopePreset::Ashrae901Zone4A,
        _ => EnvelopePreset::Nycecc2020Zone4A,
    };
    let rep = analyze_model_bem(session.model(), ep);
    serde_json::to_string_pretty(&rep).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Parses an ASPRS LAS 1.2/1.4 binary buffer and runs voxel downsampling + RANSAC/PCA Scan-to-BIM extraction as JSON.
#[wasm_bindgen]
pub fn eval_scan_las_json(
    las_bytes: &[u8],
    voxel_m: f64,
    max_planes: usize,
) -> Result<String, JsValue> {
    let cloud = parse_las(las_bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let opts = RansacOptions {
        voxel_size_m: if voxel_m.is_finite() && voxel_m > 0.0 {
            voxel_m
        } else {
            0.05
        },
        max_planes: max_planes.clamp(1, 64),
        ..RansacOptions::default()
    };
    let rep = analyze_point_cloud(&cloud, &opts).map_err(|e| JsValue::from_str(&e.to_string()))?;
    serde_json::to_string_pretty(&rep).map_err(|e| JsValue::from_str(&e.to_string()))
}

/// Evaluates a `RevCraft-Pipe` script and returns a compact WebGL2-ready mesh scene JSON
/// enriched with 1-based `pick_id` and per-element BIM properties for click-to-inspect.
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
        .enumerate()
        .map(|(idx, (name, cat, id, mesh))| {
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
            let inv = mesh.invariants();
            let mb = mesh.bbox();
            let dims = mb.map_or([0.0_f64; 3], |b| {
                let s = b.size();
                [
                    (s.x * 1000.0).round() / 1000.0,
                    (s.y * 1000.0).round() / 1000.0,
                    (s.z * 1000.0).round() / 1000.0,
                ]
            });
            let props = element_properties_json(model, &name);
            json!({
                "pick_id": idx + 1,
                "id": id,
                "name": name,
                "category": format!("{cat:?}"),
                "color": mesh.color,
                "triangles": mesh.triangles.len(),
                "volume_m3": (inv.volume * 1000.0).round() / 1000.0,
                "watertight": inv.watertight,
                "dims_m": dims,
                "props": props,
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

fn element_properties_json(model: &revcraft_bim::BimModel, name: &str) -> serde_json::Value {
    if let Some(w) = model.walls.get(name) {
        return json!({
            "type": "Wall",
            "level": w.level,
            "length_m": (w.length_m() * 1000.0).round() / 1000.0,
            "height_m": w.height_m,
            "thickness_m": w.thickness_m,
            "curtain": w.is_curtain,
            "assembly": w.assembly_type,
        });
    }
    if let Some(fl) = model.floors.get(name) {
        return json!({
            "type": "Floor",
            "level": fl.level,
            "thickness_m": fl.thickness_m,
            "vertices": fl.boundary.len(),
        });
    }
    if let Some(c) = model.columns.get(name) {
        return json!({
            "type": "Column",
            "base_level": c.base_level,
            "top_level": c.top_level,
            "width_m": c.width_m,
            "depth_m": c.depth_m,
            "material": c.material,
        });
    }
    if let Some(b) = model.beams.get(name) {
        return json!({
            "type": "Beam",
            "level": b.level,
            "width_m": b.width_m,
            "depth_m": b.depth_m,
            "material": b.material,
        });
    }
    if let Some(st) = model.stairs.get(name) {
        return json!({
            "type": "Stair",
            "base_level": st.base_level,
            "top_level": st.top_level,
            "width_m": st.width_m,
            "risers": st.risers,
            "stories": st.stories,
            "topology": format!("{:?}", st.topology),
        });
    }
    if let Some(sg) = model.curtain_systems.get(name).or_else(|| {
        model
            .curtain_systems
            .iter()
            .find(|(k, _)| name.starts_with(&format!("{k}_")))
            .map(|(_, v)| v)
    }) {
        return json!({
            "type": "SlopedGlazing",
            "parent": sg.name,
            "level": sg.level,
            "height_m": sg.height_m,
            "slope_deg": sg.slope_deg,
            "u_spacing_m": sg.u_spacing_m,
            "v_spacing_m": sg.v_spacing_m,
        });
    }
    if let Some(d) = model.doors.get(name) {
        return json!({
            "type": "Door",
            "host_wall": d.host_wall,
            "width_m": d.width_m,
            "height_m": d.height_m,
            "offset_m": d.offset_along_wall_m,
        });
    }
    if let Some(win) = model.windows.get(name) {
        return json!({
            "type": "Window",
            "host_wall": win.host_wall,
            "width_m": win.width_m,
            "height_m": win.height_m,
            "sill_m": win.sill_m,
        });
    }
    if let Some(f) = model.foundations.get(name) {
        return json!({
            "type": "Foundation",
            "level": f.level,
            "width_m": f.width_m,
            "length_m": f.length_m,
            "depth_m": f.depth_m,
            "material": f.material,
        });
    }
    if let Some(rf) = model.roofs.get(name) {
        return json!({
            "type": "Roof",
            "level": rf.level,
            "thickness_m": rf.thickness_m,
            "slope_deg": rf.slope_deg,
        });
    }
    if let Some(du) = model.ducts.get(name) {
        return json!({
            "type": "Duct",
            "width_m": du.width_m,
            "height_m": du.height_m,
            "system": du.system,
        });
    }
    if let Some(pi) = model.pipes.get(name) {
        return json!({
            "type": "Pipe",
            "diameter_m": pi.diameter_m,
            "system": pi.system,
        });
    }
    json!({ "type": "Element" })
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
