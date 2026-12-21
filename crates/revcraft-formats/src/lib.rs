//! Layer 2: Pure-Rust BIM Interchange Formats (`.rvt`/`.rfa` OLE2 CFB, IFC4.3 STEP,
//! glTF/GLB, OBJ, DXF, SVG architectural floor plans, headless PNG 3D rendering, CSV/JSON).

pub mod dxf;
pub mod fea;
pub mod glb;
pub mod ifc;
pub mod pdf;
pub mod png_render;
pub mod pointcloud;
pub mod rvt_cfb;
pub mod saf;
pub mod saf_xlsx;
pub mod step;
pub mod svg;

use revcraft_bim::BimModel;

/// Exports a schedule to RFC 4180 CSV text.
pub fn export_schedule_csv(model: &BimModel, kind: &str) -> String {
    let (headers, rows) = model.generate_schedule(kind);
    let mut out = String::new();
    out.push_str(&csv_row(&headers));
    for r in rows {
        out.push_str(&csv_row(&r));
    }
    out
}

fn csv_row(cols: &[String]) -> String {
    let escaped: Vec<String> = cols
        .iter()
        .map(|c| {
            if c.contains(',') || c.contains('"') || c.contains('\n') {
                format!("\"{}\"", c.replace('"', "\"\""))
            } else {
                c.clone()
            }
        })
        .collect();
    format!("{}\n", escaped.join(","))
}
