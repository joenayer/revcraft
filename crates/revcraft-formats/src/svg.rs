//! Pure-Rust 2D Architectural Floor Plan & Titleblock SVG Drafter.
//! Renders cut-plane walls with hatching, door swings, window glazing, grid
//! bubbles, room area tags, structural columns, MEP overlays, and titleblock.

use revcraft_bim::BimModel;
use std::fmt::Write as _;

/// Renders a crisp architectural 2D floor plan SVG with titleblock.
pub fn draw_floor_plan_svg(model: &BimModel, level_filter: Option<&str>) -> String {
    let width_px = 1200.0_f64;
    let height_px = 860.0_f64;
    let pad = 90.0_f64;

    // Determine 2D extents
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut extend = |x: f64, y: f64| {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    };
    for w in model.walls.values() {
        extend(w.start.x, w.start.y);
        extend(w.end.x, w.end.y);
    }
    for g in model.grids.values() {
        extend(g.start.x, g.start.y);
        extend(g.end.x, g.end.y);
    }
    for fl in model.floors.values() {
        for p in &fl.boundary {
            extend(p.x, p.y);
        }
    }
    if !min_x.is_finite() {
        min_x = 0.0;
        max_x = 10.0;
        min_y = 0.0;
        max_y = 10.0;
    }
    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);
    let scale = ((width_px - 2.0 * pad) / span_x).min((height_px - 2.0 * pad - 70.0) / span_y);
    let sx = |x: f64| pad + (x - min_x) * scale;
    let sy = |y: f64| (height_px - pad - 70.0) - (y - min_y) * scale;

    let active_level = level_filter
        .map(String::from)
        .or_else(|| model.levels.keys().next().cloned())
        .unwrap_or_else(|| "ALL".to_string());

    let mut out = String::with_capacity(8192);
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width_px} {height_px}\" width=\"{width_px}\" height=\"{height_px}\">"
    );
    let _ = writeln!(
        out,
        "<defs><pattern id=\"wallHatch\" width=\"6\" height=\"6\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"6\" stroke=\"#555\" stroke-width=\"1\"/></pattern></defs>"
    );
    let _ = writeln!(
        out,
        "<rect width=\"100%\" height=\"100%\" fill=\"#FAF9F6\"/><rect x=\"16\" y=\"16\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#1E242B\" stroke-width=\"2\"/>",
        width_px - 32.0,
        height_px - 32.0
    );

    // Rooms (subtle tint + tag)
    for r in model.rooms.values() {
        if let Some(lf) = level_filter
            && r.level != lf
        {
            continue;
        }
        if r.boundary.len() >= 3 {
            let pts: Vec<String> = r
                .boundary
                .iter()
                .map(|p| format!("{:.1},{:.1}", sx(p.x), sy(p.y)))
                .collect();
            let _ = writeln!(
                out,
                "<polygon points=\"{}\" fill=\"#E6F0EC\" fill-opacity=\"0.55\" stroke=\"none\"/>",
                pts.join(" ")
            );
            let c = r.centroid();
            let _ = writeln!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"monospace\" font-size=\"12\" text-anchor=\"middle\" fill=\"#1E242B\" font-weight=\"bold\">{} {}</text>",
                sx(c.x),
                sy(c.y) - 4.0,
                r.number,
                r.name
            );
            let _ = writeln!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" font-family=\"monospace\" font-size=\"10\" text-anchor=\"middle\" fill=\"#4A5568\">{:.1} m²</text>",
                sx(c.x),
                sy(c.y) + 12.0,
                r.area_m2()
            );
        }
    }

    // Grids + Bubbles
    for g in model.grids.values() {
        let (x0, y0, x1, y1) = (sx(g.start.x), sy(g.start.y), sx(g.end.x), sy(g.end.y));
        let _ = writeln!(
            out,
            "<line x1=\"{x0:.1}\" y1=\"{y0:.1}\" x2=\"{x1:.1}\" y2=\"{y1:.1}\" stroke=\"#8A94A6\" stroke-width=\"1\" stroke-dasharray=\"8,4,2,4\"/>"
        );
        let _ = writeln!(
            out,
            "<circle cx=\"{x0:.1}\" cy=\"{y0:.1}\" r=\"12\" fill=\"#FAF9F6\" stroke=\"#1E242B\" stroke-width=\"1.2\"/><text x=\"{x0:.1}\" y=\"{:.1}\" font-family=\"monospace\" font-size=\"11\" text-anchor=\"middle\" fill=\"#1E242B\">{}</text>",
            y0 + 4.0,
            g.name
        );
    }

    // Walls (cut-plane double line + hatch)
    for w in model.walls.values() {
        if let Some(lf) = level_filter
            && w.level != lf
        {
            continue;
        }
        if let Some(dir) = w.end.minus(w.start).normalize() {
            let n = dir.perp_left().scale(w.thickness_m * 0.5);
            let pts = [
                w.start.minus(n),
                w.end.minus(n),
                w.end.plus(n),
                w.start.plus(n),
            ];
            let pstr: Vec<String> = pts
                .iter()
                .map(|p| format!("{:.1},{:.1}", sx(p.x), sy(p.y)))
                .collect();
            let fill = if w.is_curtain {
                "#BCE3FA"
            } else {
                "url(#wallHatch)"
            };
            let _ = writeln!(
                out,
                "<polygon points=\"{}\" fill=\"{fill}\" stroke=\"#1E242B\" stroke-width=\"2\"/>",
                pstr.join(" ")
            );
        }
    }

    // Doors (clear break + swing arc)
    for d in model.doors.values() {
        if let Some(w) = model.walls.get(&d.host_wall) {
            if let Some(lf) = level_filter
                && w.level != lf
            {
                continue;
            }
            if let Some(dir) = w.end.minus(w.start).normalize() {
                let p0 = w.start.plus(dir.scale(d.offset_along_wall_m));
                let p1 = w.start.plus(dir.scale(d.offset_along_wall_m + d.width_m));
                let swing_n =
                    dir.perp_left()
                        .scale(if d.swing_left { d.width_m } else { -d.width_m });
                let tip = p0.plus(swing_n);
                let _ = writeln!(
                    out,
                    "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#FAF9F6\" stroke-width=\"{:.1}\"/>",
                    sx(p0.x),
                    sy(p0.y),
                    sx(p1.x),
                    sy(p1.y),
                    (w.thickness_m * scale).max(4.0)
                );
                let _ = writeln!(
                    out,
                    "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#8B4513\" stroke-width=\"2\"/>",
                    sx(p0.x),
                    sy(p0.y),
                    sx(tip.x),
                    sy(tip.y)
                );
                let r_px = d.width_m * scale;
                let _ = writeln!(
                    out,
                    "<path d=\"M {:.1} {:.1} A {r_px:.1} {r_px:.1} 0 0 1 {:.1} {:.1}\" fill=\"none\" stroke=\"#8B4513\" stroke-width=\"1\" stroke-dasharray=\"3,3\"/>",
                    sx(tip.x),
                    sy(tip.y),
                    sx(p1.x),
                    sy(p1.y)
                );
            }
        }
    }

    // Windows (glazing triple line)
    for win in model.windows.values() {
        if let Some(w) = model.walls.get(&win.host_wall) {
            if let Some(lf) = level_filter
                && w.level != lf
            {
                continue;
            }
            if let Some(dir) = w.end.minus(w.start).normalize() {
                let p0 = w.start.plus(dir.scale(win.offset_along_wall_m));
                let p1 = w
                    .start
                    .plus(dir.scale(win.offset_along_wall_m + win.width_m));
                let _ = writeln!(
                    out,
                    "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#EBF8FF\" stroke-width=\"{:.1}\"/>",
                    sx(p0.x),
                    sy(p0.y),
                    sx(p1.x),
                    sy(p1.y),
                    (w.thickness_m * scale).max(4.0)
                );
                let _ = writeln!(
                    out,
                    "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#2B6CB0\" stroke-width=\"2\"/>",
                    sx(p0.x),
                    sy(p0.y),
                    sx(p1.x),
                    sy(p1.y)
                );
            }
        }
    }

    // Structural Columns
    for c in model.columns.values() {
        if let Some(lf) = level_filter
            && c.base_level != lf
        {
            continue;
        }
        let w = (c.width_m * scale).max(6.0);
        let h = (c.depth_m * scale).max(6.0);
        let _ = writeln!(
            out,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" fill=\"#2D3748\" stroke=\"#000\" stroke-width=\"1\"/>",
            sx(c.position.x) - w * 0.5,
            sy(c.position.y) - h * 0.5
        );
    }

    // MEP Ducts (cyan) & Pipes (green)
    for d in model.ducts.values() {
        let _ = writeln!(
            out,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#00A3C4\" stroke-width=\"4\" stroke-opacity=\"0.75\"/>",
            sx(d.start.x),
            sy(d.start.y),
            sx(d.end.x),
            sy(d.end.y)
        );
    }
    for p in model.pipes.values() {
        let _ = writeln!(
            out,
            "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"#2F855A\" stroke-width=\"2.5\" stroke-dasharray=\"5,3\"/>",
            sx(p.start.x),
            sy(p.start.y),
            sx(p.end.x),
            sy(p.end.y)
        );
    }

    // Titleblock bar
    let tb_y = height_px - 76.0;
    let _ = writeln!(
        out,
        "<rect x=\"16\" y=\"{tb_y}\" width=\"{}\" height=\"60\" fill=\"#F0EFEA\" stroke=\"#1E242B\" stroke-width=\"1.5\"/>",
        width_px - 32.0
    );
    let _ = writeln!(
        out,
        "<text x=\"32\" y=\"{}\" font-family=\"monospace\" font-size=\"16\" font-weight=\"bold\" fill=\"#1E242B\">{} — FLOOR PLAN ({active_level})</text>",
        tb_y + 26.0,
        model.project_name
    );
    let _ = writeln!(
        out,
        "<text x=\"32\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" fill=\"#4A5568\">PROJECT: {} | ELEMENTS: {} | ENGINE: RevCraft Pure-Rust BIM | SCALE: 1:{:.0}</text>",
        tb_y + 46.0,
        model.project_number,
        model.total_elements(),
        (1000.0 / scale.max(1.0)).round()
    );
    let _ = writeln!(out, "</svg>");
    out
}
