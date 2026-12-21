//! Opt-in zero-WASI WebAssembly target (`wasm32-unknown-unknown`) for edge & browser runtimes.

use revcraft_engine::Session;
use revcraft_formats::{ifc, svg};
use revcraft_lang::eval_script;

/// Evaluates a `RevCraft-Pipe` script and returns an IFC4X3 STEP document.
pub fn eval_to_ifc(script: &str) -> Result<String, String> {
    let mut session = Session::new();
    let obs = eval_script(&mut session, script, true).map_err(|e| e.to_string())?;
    if !obs.ok {
        return Err(obs.text);
    }
    Ok(ifc::export_ifc4(session.model()))
}

/// Evaluates a `RevCraft-Pipe` script and returns a 2D architectural floor plan SVG.
pub fn eval_to_svg(script: &str) -> Result<String, String> {
    let mut session = Session::new();
    let obs = eval_script(&mut session, script, true).map_err(|e| e.to_string())?;
    if !obs.ok {
        return Err(obs.text);
    }
    Ok(svg::draw_floor_plan_svg(session.model(), None))
}
