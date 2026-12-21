//! Pure-Rust ASCII DXF (R2000) 2D Architectural & MEP CAD exporter.

use revcraft_bim::BimModel;
use std::fmt::Write as _;

/// Exports a 2D floor plan of `model` to layered ASCII DXF.
pub fn export_dxf(model: &BimModel, level_filter: Option<&str>) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n6\n0\nENDSEC");
    let _ = writeln!(out, "0\nSECTION\n2\nENTITIES");

    // Grids
    for g in model.grids.values() {
        write_line(&mut out, "S-GRID", g.start.x, g.start.y, g.end.x, g.end.y);
    }

    // Walls (parallel face lines for straight walls, LWPOLYLINE bulge=42 for arcs / sampled Bezier)
    for w in model.walls.values() {
        if let Some(lf) = level_filter
            && w.level != lf
        {
            continue;
        }
        if let Some(arc) = w.curve.resolve_arc(w.start, w.end) {
            let b = arc.bulge();
            let _ = write!(
                out,
                "0\nLWPOLYLINE\n8\nA-WALL\n90\n2\n70\n0\n10\n{:.4}\n20\n{:.4}\n42\n{:.6}\n10\n{:.4}\n20\n{:.4}\n42\n0.0\n",
                w.start.x, w.start.y, b, w.end.x, w.end.y
            );
        } else if w.curve.is_curved() {
            let (left, right) = w
                .curve
                .sample_plan_faces(w.start, w.end, w.thickness_m, 0.005);
            for poly in [&left, &right] {
                for seg in poly.windows(2) {
                    write_line(&mut out, "A-WALL", seg[0].x, seg[0].y, seg[1].x, seg[1].y);
                }
            }
        } else if let Some(dir) = w.end.minus(w.start).normalize() {
            let n = dir.perp_left().scale(w.thickness_m * 0.5);
            let a0 = w.start.minus(n);
            let b0 = w.end.minus(n);
            let a1 = w.start.plus(n);
            let b1 = w.end.plus(n);
            write_line(&mut out, "A-WALL", a0.x, a0.y, b0.x, b0.y);
            write_line(&mut out, "A-WALL", a1.x, a1.y, b1.x, b1.y);
            write_line(&mut out, "A-WALL", a0.x, a0.y, a1.x, a1.y);
            write_line(&mut out, "A-WALL", b0.x, b0.y, b1.x, b1.y);
        }
    }

    // Columns
    for c in model.columns.values() {
        if let Some(lf) = level_filter
            && c.base_level != lf
        {
            continue;
        }
        let hw = c.width_m * 0.5;
        let hd = c.depth_m * 0.5;
        let (x, y) = (c.position.x, c.position.y);
        write_line(&mut out, "S-COLS", x - hw, y - hd, x + hw, y - hd);
        write_line(&mut out, "S-COLS", x + hw, y - hd, x + hw, y + hd);
        write_line(&mut out, "S-COLS", x + hw, y + hd, x - hw, y + hd);
        write_line(&mut out, "S-COLS", x - hw, y + hd, x - hw, y - hd);
    }

    // MEP Ducts & Pipes
    for d in model.ducts.values() {
        write_line(&mut out, "M-DUCT", d.start.x, d.start.y, d.end.x, d.end.y);
    }
    for p in model.pipes.values() {
        write_line(&mut out, "P-PIPE", p.start.x, p.start.y, p.end.x, p.end.y);
    }

    let _ = writeln!(out, "0\nENDSEC\n0\nEOF");
    out
}

fn write_line(out: &mut String, layer: &str, x0: f64, y0: f64, x1: f64, y1: f64) {
    let _ = write!(
        out,
        "0\nLINE\n8\n{layer}\n10\n{x0:.4}\n20\n{y0:.4}\n30\n0.0\n11\n{x1:.4}\n21\n{y1:.4}\n31\n0.0\n"
    );
}
