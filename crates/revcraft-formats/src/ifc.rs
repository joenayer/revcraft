//! ISO 10303-21 IFC4 / IFC4.3 STEP Exporter & Round-Trip Importer.

use revcraft_bim::{BimModel, Level, Wall};
use revcraft_geom::Vec2;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Generates a deterministic 22-character IFC base64 GUID from a seed string.
fn ifc_guid(seed: &str) -> String {
    const CHARS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for b in seed.as_bytes() {
        h1 ^= u64::from(*b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3) ^ u64::from(*b);
    }
    let mut out = String::with_capacity(22);
    let mut v = ((h1 as u128) << 64) | (h2 as u128);
    // IFC4 IfcGloballyUniqueId requires the first character to be in '0'..='3' (top 2 bits of 128-bit UUID).
    out.push(CHARS[((v >> 126) & 3) as usize] as char);
    for _ in 0..21 {
        out.push(CHARS[(v & 63) as usize] as char);
        v >>= 6;
    }
    out
}

fn step_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\r' | '\n' | '\t' => out.push(' '),
            c if (c as u32) < 0x20 => {}
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("''"),
            c => out.push(c),
        }
    }
    out
}

fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

/// Emits an `IFCPRODUCTDEFINITIONSHAPE` containing a single `SweptSolid` `IFCEXTRUDEDAREASOLID`
/// from a rectangular `.AREA.` profile centered at `(cx, cy)` and extruded along `+Z` by `depth`.
#[allow(clippy::too_many_arguments)]
fn emit_rect_solid(
    out: &mut String,
    next_id: &mut impl FnMut() -> u64,
    ctx: u64,
    z_dir: u64,
    x_dir: u64,
    cx: f64,
    cy: f64,
    z_offset: f64,
    x_dim: f64,
    y_dim: f64,
    depth: f64,
) -> u64 {
    let xd = x_dim.abs().max(1e-3);
    let yd = y_dim.abs().max(1e-3);
    let d = depth.abs().max(1e-3);
    let p2 = next_id();
    let _ = writeln!(out, "#{p2}=IFCCARTESIANPOINT(({cx:.6},{cy:.6}));");
    let ax2 = next_id();
    let _ = writeln!(out, "#{ax2}=IFCAXIS2PLACEMENT2D(#{p2},$);");
    let prof = next_id();
    let _ = writeln!(
        out,
        "#{prof}=IFCRECTANGLEPROFILEDEF(.AREA.,$,#{ax2},{xd:.6},{yd:.6});"
    );
    let pos_ref = if z_offset.abs() > 1e-6 {
        let p3 = next_id();
        let _ = writeln!(out, "#{p3}=IFCCARTESIANPOINT((0.,0.,{z_offset:.6}));");
        let ax3 = next_id();
        let _ = writeln!(out, "#{ax3}=IFCAXIS2PLACEMENT3D(#{p3},#{z_dir},#{x_dir});");
        format!("#{ax3}")
    } else {
        "$".to_string()
    };
    let solid = next_id();
    let _ = writeln!(
        out,
        "#{solid}=IFCEXTRUDEDAREASOLID(#{prof},{pos_ref},#{z_dir},{d:.6});"
    );
    let rep = next_id();
    let _ = writeln!(
        out,
        "#{rep}=IFCSHAPEREPRESENTATION(#{ctx},'Body','SweptSolid',(#{solid}));"
    );
    let pds = next_id();
    let _ = writeln!(out, "#{pds}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}));");
    pds
}

/// Emits an `IFCPRODUCTDEFINITIONSHAPE` for a wall with both `'Axis'` (`Curve2D`) and `'Body'` (`SweptSolid`).
#[allow(clippy::too_many_arguments)]
fn emit_wall_shape(
    out: &mut String,
    next_id: &mut impl FnMut() -> u64,
    ctx: u64,
    z_dir: u64,
    length_m: f64,
    thickness_m: f64,
    height_m: f64,
) -> u64 {
    let l = length_m.abs().max(1e-3);
    let t = thickness_m.abs().max(1e-3);
    let h = height_m.abs().max(1e-3);
    // Axis Curve2D along local +X from (0,0) to (L,0)
    let a0 = next_id();
    let _ = writeln!(out, "#{a0}=IFCCARTESIANPOINT((0.,0.));");
    let a1 = next_id();
    let _ = writeln!(out, "#{a1}=IFCCARTESIANPOINT(({l:.6},0.));");
    let axis_poly = next_id();
    let _ = writeln!(out, "#{axis_poly}=IFCPOLYLINE((#{a0},#{a1}));");
    let axis_rep = next_id();
    let _ = writeln!(
        out,
        "#{axis_rep}=IFCSHAPEREPRESENTATION(#{ctx},'Axis','Curve2D',(#{axis_poly}));"
    );
    // Body SweptSolid rectangle centered at (L/2, 0)
    let p2 = next_id();
    let _ = writeln!(out, "#{p2}=IFCCARTESIANPOINT(({:.6},0.));", l * 0.5);
    let ax2 = next_id();
    let _ = writeln!(out, "#{ax2}=IFCAXIS2PLACEMENT2D(#{p2},$);");
    let prof = next_id();
    let _ = writeln!(
        out,
        "#{prof}=IFCRECTANGLEPROFILEDEF(.AREA.,$,#{ax2},{l:.6},{t:.6});"
    );
    let solid = next_id();
    let _ = writeln!(
        out,
        "#{solid}=IFCEXTRUDEDAREASOLID(#{prof},$,#{z_dir},{h:.6});"
    );
    let body_rep = next_id();
    let _ = writeln!(
        out,
        "#{body_rep}=IFCSHAPEREPRESENTATION(#{ctx},'Body','SweptSolid',(#{solid}));"
    );
    let pds = next_id();
    let _ = writeln!(
        out,
        "#{pds}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{axis_rep},#{body_rep}));"
    );
    pds
}

/// Emits an `IFCPRODUCTDEFINITIONSHAPE` for a circular `.AREA.` profile extruded along `+Z`.
fn emit_circle_solid(
    out: &mut String,
    next_id: &mut impl FnMut() -> u64,
    ctx: u64,
    z_dir: u64,
    radius: f64,
    depth: f64,
) -> u64 {
    let r = radius.abs().max(1e-3);
    let d = depth.abs().max(1e-3);
    let prof = next_id();
    let _ = writeln!(out, "#{prof}=IFCCIRCLEPROFILEDEF(.AREA.,$,$,{r:.6});");
    let solid = next_id();
    let _ = writeln!(
        out,
        "#{solid}=IFCEXTRUDEDAREASOLID(#{prof},$,#{z_dir},{d:.6});"
    );
    let rep = next_id();
    let _ = writeln!(
        out,
        "#{rep}=IFCSHAPEREPRESENTATION(#{ctx},'Body','SweptSolid',(#{solid}));"
    );
    let pds = next_id();
    let _ = writeln!(out, "#{pds}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}));");
    pds
}

/// Emits an `IFCPRODUCTDEFINITIONSHAPE` for a closed 2D polygon boundary extruded along `+Z`.
#[allow(clippy::too_many_arguments)]
fn emit_polygon_solid(
    out: &mut String,
    next_id: &mut impl FnMut() -> u64,
    ctx: u64,
    z_dir: u64,
    x_dir: u64,
    boundary: &[Vec2],
    z_offset: f64,
    depth: f64,
) -> Option<u64> {
    if boundary.len() < 3 || !z_offset.is_finite() || !depth.is_finite() {
        return None;
    }
    if boundary.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return None;
    }
    // Reject degenerate zero-area / collinear polygons via shoelace formula
    let mut signed_area2 = 0.0_f64;
    for i in 0..boundary.len() {
        let a = boundary[i];
        let b = boundary[(i + 1) % boundary.len()];
        signed_area2 += a.x * b.y - b.x * a.y;
    }
    if (signed_area2 * 0.5).abs() < 1e-6 {
        return None;
    }
    let d = depth.abs().max(1e-3);
    let mut pt_refs = Vec::with_capacity(boundary.len() + 1);
    let mut first_id = 0_u64;
    for (idx, p) in boundary.iter().enumerate() {
        let pid = next_id();
        let _ = writeln!(out, "#{pid}=IFCCARTESIANPOINT(({:.6},{:.6}));", p.x, p.y);
        if idx == 0 {
            first_id = pid;
        }
        pt_refs.push(format!("#{pid}"));
    }
    // Close the polyline explicitly per IFC4/4.3 IfcArbitraryClosedProfileDef using epsilon tolerance
    let closed = match (boundary.first(), boundary.last()) {
        (Some(a), Some(b)) => (a.x - b.x).hypot(a.y - b.y) < 1e-6,
        _ => false,
    };
    if !closed {
        pt_refs.push(format!("#{first_id}"));
    }
    let poly = next_id();
    let _ = writeln!(out, "#{poly}=IFCPOLYLINE(({}));", pt_refs.join(","));
    let prof = next_id();
    let _ = writeln!(
        out,
        "#{prof}=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#{poly});"
    );
    let pos_ref = if z_offset.abs() > 1e-6 {
        let p3 = next_id();
        let _ = writeln!(out, "#{p3}=IFCCARTESIANPOINT((0.,0.,{z_offset:.6}));");
        let ax3 = next_id();
        let _ = writeln!(out, "#{ax3}=IFCAXIS2PLACEMENT3D(#{p3},#{z_dir},#{x_dir});");
        format!("#{ax3}")
    } else {
        "$".to_string()
    };
    let solid = next_id();
    let _ = writeln!(
        out,
        "#{solid}=IFCEXTRUDEDAREASOLID(#{prof},{pos_ref},#{z_dir},{d:.6});"
    );
    let rep = next_id();
    let _ = writeln!(
        out,
        "#{rep}=IFCSHAPEREPRESENTATION(#{ctx},'Body','SweptSolid',(#{solid}));"
    );
    let pds = next_id();
    let _ = writeln!(out, "#{pds}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}));");
    Some(pds)
}

/// Emits an `IFCLOCALPLACEMENT` at `start` whose local `+Z` points along `end - start`,
/// returning `(placement_id, length_m)` for extruding beams, ducts, and pipes along local `+Z`.
fn emit_linear_axis_placement(
    out: &mut String,
    next_id: &mut impl FnMut() -> u64,
    parent_pl: u64,
    start: revcraft_geom::Vec3,
    end: revcraft_geom::Vec3,
) -> (u64, f64) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let dz = end.z - start.z;
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let (ax_x, ax_y, ax_z) = if len > 1e-6 {
        (dx / len, dy / len, dz / len)
    } else {
        (1.0, 0.0, 0.0)
    };
    // Choose a reference X direction perpendicular to local Z (horizontal lateral vector when possible)
    let (rx, ry, rz) = if (ax_x * ax_x + ax_y * ax_y).sqrt() > 1e-4 {
        let h = (ax_x * ax_x + ax_y * ax_y).sqrt();
        (-ax_y / h, ax_x / h, 0.0)
    } else {
        (1.0, 0.0, 0.0)
    };
    let pt = next_id();
    let _ = writeln!(
        out,
        "#{pt}=IFCCARTESIANPOINT(({:.6},{:.6},{:.6}));",
        start.x, start.y, start.z
    );
    let z_axis = next_id();
    let _ = writeln!(out, "#{z_axis}=IFCDIRECTION(({ax_x:.6},{ax_y:.6},{ax_z:.6}));");
    let x_axis = next_id();
    let _ = writeln!(out, "#{x_axis}=IFCDIRECTION(({rx:.6},{ry:.6},{rz:.6}));");
    let ax = next_id();
    let _ = writeln!(
        out,
        "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_axis},#{x_axis});"
    );
    let pl = next_id();
    let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{ax});");
    (pl, len.max(1e-3))
}

/// Formats a day offset from 2026-01-01 as an ISO-8601 `IfcDateTime` string (`YYYY-MM-DDT08:00:00`).
fn format_ifc_day(day_offset: f64) -> String {
    let whole_days = day_offset.round() as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm); 2026-01-01 is day 20454.
    let z = 20_454_i64 + whole_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T08:00:00")
}

/// Formats a duration in days as an ISO-8601 `IfcDuration` string (`P5D`, `-P1D`, or `PT0S`).
fn format_ifc_duration_days(days: f64) -> String {
    let rounded = (days * 100.0).round() / 100.0;
    if rounded.abs() < 1e-9 {
        return "PT0S".to_string();
    }
    let sign = if rounded < 0.0 { "-" } else { "" };
    let mag = rounded.abs();
    if (mag - mag.round()).abs() < 1e-6 {
        format!("{sign}P{}D", mag.round() as u64)
    } else {
        format!("{sign}P{mag:.2}D")
    }
}

/// Exports a `BimModel` to ISO 10303-21 IFC4X3_ADD2 STEP text.
pub fn export_ifc4(model: &BimModel) -> String {
    export_ifc4_with_schedule(model, None)
}

/// Exports a `BimModel` with an optional 4D/5D `Schedule4dReport` (`IFCTASK`, `IFCTASKTIME`,
/// `IFCRELSEQUENCE`, `IFCLAGTIME`, `IFCRELASSIGNSTOPROCESS`) to ISO 10303-21 IFC4X3_ADD2 STEP text.
pub fn export_ifc4_with_schedule(
    model: &BimModel,
    schedule: Option<&revcraft_bim::schedule4d::Schedule4dReport>,
) -> String {
    let mut out = String::with_capacity(4096);
    let mut id: u64 = 1;
    let mut next_id = || {
        let cur = id;
        id += 1;
        cur
    };

    let _ = writeln!(out, "ISO-10303-21;");
    let _ = writeln!(out, "HEADER;");
    let _ = writeln!(
        out,
        "FILE_DESCRIPTION(('ViewDefinition [ReferenceView_V1.2]'),'2;1');"
    );
    let _ = writeln!(
        out,
        "FILE_NAME('{}.ifc','2026-12-21T00:00:00',('RevCraft'),('RevCraft Engine'),'RevCraft 0.8.0','RevCraft Pure-Rust BIM','');",
        step_str(&model.project_name)
    );
    let _ = writeln!(out, "FILE_SCHEMA(('IFC4X3_ADD2'));");
    let _ = writeln!(out, "ENDSEC;");
    let _ = writeln!(out, "DATA;");

    let owner = next_id();
    let _ = writeln!(out, "#{owner}=IFCOWNERHISTORY($,$,$,.ADDED.,$,$,$,0);");
    let origin = next_id();
    let _ = writeln!(out, "#{origin}=IFCCARTESIANPOINT((0.,0.,0.));");
    let z_dir = next_id();
    let _ = writeln!(out, "#{z_dir}=IFCDIRECTION((0.,0.,1.));");
    let x_dir = next_id();
    let _ = writeln!(out, "#{x_dir}=IFCDIRECTION((1.,0.,0.));");
    let axis_world = next_id();
    let _ = writeln!(
        out,
        "#{axis_world}=IFCAXIS2PLACEMENT3D(#{origin},#{z_dir},#{x_dir});"
    );
    let ctx = next_id();
    let _ = writeln!(
        out,
        "#{ctx}=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-5,#{axis_world},$);"
    );
    let unit_len = next_id();
    let _ = writeln!(out, "#{unit_len}=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);");
    let unit_area = next_id();
    let _ = writeln!(
        out,
        "#{unit_area}=IFCSIUNIT(*,.AREAUNIT.,$,.SQUARE_METRE.);"
    );
    let unit_vol = next_id();
    let _ = writeln!(
        out,
        "#{unit_vol}=IFCSIUNIT(*,.VOLUMEUNIT.,$,.CUBIC_METRE.);"
    );
    let units = next_id();
    let _ = writeln!(
        out,
        "#{units}=IFCUNITASSIGNMENT((#{unit_len},#{unit_area},#{unit_vol}));"
    );

    // ISO 16739-1:2024 Georeferencing: IFCPROJECTEDCRS (7 slots) + IFCMAPCONVERSION (8 slots)
    if let Some(mc) = &model.map_conversion {
        let crs_id = next_id();
        let _ = writeln!(
            out,
            "#{crs_id}=IFCPROJECTEDCRS('{}','{}','{}','{}','{}','{}',#{unit_len});",
            step_str(&mc.crs_name),
            step_str(&format!("{} {}", mc.map_projection, mc.map_zone)),
            step_str(&mc.geodetic_datum),
            step_str(&mc.vertical_datum),
            step_str(&mc.map_projection),
            step_str(&mc.map_zone)
        );
        let map_id = next_id();
        let _ = writeln!(
            out,
            "#{map_id}=IFCMAPCONVERSION(#{ctx},#{crs_id},{:.6},{:.6},{:.6},{:.8},{:.8},{:.8});",
            mc.eastings,
            mc.northings,
            mc.orthogonal_height,
            mc.x_axis_abscissa,
            mc.x_axis_ordinate,
            mc.scale
        );
    }

    let proj = next_id();
    let _ = writeln!(
        out,
        "#{proj}=IFCPROJECT('{}',#{owner},'{}','{}',$,$,$,(#{ctx}),#{units});",
        ifc_guid(&model.project_name),
        step_str(&model.project_name),
        step_str(&model.project_number)
    );
    let site_pl = next_id();
    let _ = writeln!(out, "#{site_pl}=IFCLOCALPLACEMENT($,#{axis_world});");
    let site = next_id();
    let _ = writeln!(
        out,
        "#{site}=IFCSITE('{}',#{owner},'Default Site',$,$,#{site_pl},$,$,.ELEMENT.,$,$,$,$,$);",
        ifc_guid("site")
    );
    let bldg_pl = next_id();
    let _ = writeln!(
        out,
        "#{bldg_pl}=IFCLOCALPLACEMENT(#{site_pl},#{axis_world});"
    );
    let bldg = next_id();
    let _ = writeln!(
        out,
        "#{bldg}=IFCBUILDING('{}',#{owner},'{}',$,$,#{bldg_pl},$,$,.ELEMENT.,$,$,$);",
        ifc_guid("building"),
        step_str(&model.project_name)
    );

    let r1 = next_id();
    let _ = writeln!(
        out,
        "#{r1}=IFCRELAGGREGATES('{}',#{owner},$,$,#{proj},(#{site}));",
        ifc_guid("agg1")
    );
    let r2 = next_id();
    let _ = writeln!(
        out,
        "#{r2}=IFCRELAGGREGATES('{}',#{owner},$,$,#{site},(#{bldg}));",
        ifc_guid("agg2")
    );

    // Storeys (Levels)
    let mut storey_ids: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut storey_list = Vec::new();
    for lvl in model.levels.values() {
        let pt = next_id();
        let _ = writeln!(
            out,
            "#{pt}=IFCCARTESIANPOINT((0.,0.,{:.6}));",
            lvl.elevation_m
        );
        let ax = next_id();
        let _ = writeln!(out, "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_dir},#{x_dir});");
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{bldg_pl},#{ax});");
        let st = next_id();
        let _ = writeln!(
            out,
            "#{st}=IFCBUILDINGSTOREY('{}',#{owner},'{}',$,$,#{pl},$,$,.ELEMENT.,{:.6});",
            ifc_guid(&format!("lvl:{}", lvl.name)),
            step_str(&lvl.name),
            lvl.elevation_m
        );
        storey_ids.insert(lvl.name.clone(), (st, pl));
        storey_list.push(format!("#{st}"));
    }
    if !storey_list.is_empty() {
        let rs = next_id();
        let _ = writeln!(
            out,
            "#{rs}=IFCRELAGGREGATES('{}',#{owner},$,$,#{bldg},({}));",
            ifc_guid("agg_storeys"),
            storey_list.join(",")
        );
    }

    let mut storey_elements: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut wall_ifc_ids: BTreeMap<String, (u64, u64, f64, String)> = BTreeMap::new();

    // Walls
    for wall in model.walls.values() {
        let parent_pl = storey_ids.get(&wall.level).map_or(bldg_pl, |&(_, pl)| pl);
        let pt = next_id();
        let _ = writeln!(
            out,
            "#{pt}=IFCCARTESIANPOINT(({:.6},{:.6},0.));",
            wall.start.x, wall.start.y
        );
        let d = wall
            .end
            .minus(wall.start)
            .normalize()
            .unwrap_or(Vec2::new(1.0, 0.0));
        let dir = next_id();
        let _ = writeln!(out, "#{dir}=IFCDIRECTION(({:.6},{:.6},0.));", d.x, d.y);
        let ax = next_id();
        let _ = writeln!(out, "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_dir},#{dir});");
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{ax});");
        let wid = next_id();
        let curve_desc = match wall.curve {
            revcraft_geom::WallCurve::Line => String::new(),
            revcraft_geom::WallCurve::Arc { mid } => {
                if let Some(arc) = wall.curve.resolve_arc(wall.start, wall.end) {
                    let cpt = next_id();
                    let _ = writeln!(
                        out,
                        "#{cpt}=IFCCARTESIANPOINT(({:.6},{:.6}));",
                        arc.center.x, arc.center.y
                    );
                    let cax = next_id();
                    let _ = writeln!(out, "#{cax}=IFCAXIS2PLACEMENT2D(#{cpt},$);");
                    let circ = next_id();
                    let _ = writeln!(out, "#{circ}=IFCCIRCLE(#{cax},{:.6});", arc.radius);
                    let trim = next_id();
                    let _ = writeln!(
                        out,
                        "#{trim}=IFCTRIMMEDCURVE(#{circ},(IFCPARAMETERVALUE({:.6})),(IFCPARAMETERVALUE({:.6})),.T.,.PARAMETER.);",
                        arc.start_angle,
                        arc.start_angle + arc.sweep
                    );
                }
                format!(";arc_mid=({:.4},{:.4})", mid.x, mid.y)
            }
            revcraft_geom::WallCurve::CubicBezier { c1, c2 } => {
                let p0 = next_id();
                let p1 = next_id();
                let p2 = next_id();
                let p3 = next_id();
                let _ = writeln!(
                    out,
                    "#{p0}=IFCCARTESIANPOINT(({:.6},{:.6}));",
                    wall.start.x, wall.start.y
                );
                let _ = writeln!(out, "#{p1}=IFCCARTESIANPOINT(({:.6},{:.6}));", c1.x, c1.y);
                let _ = writeln!(out, "#{p2}=IFCCARTESIANPOINT(({:.6},{:.6}));", c2.x, c2.y);
                let _ = writeln!(
                    out,
                    "#{p3}=IFCCARTESIANPOINT(({:.6},{:.6}));",
                    wall.end.x, wall.end.y
                );
                let bsp = next_id();
                let _ = writeln!(
                    out,
                    "#{bsp}=IFCBSPLINECURVEWITHKNOTS(3,(#{p0},#{p1},#{p2},#{p3}),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.PIECEWISE_BEZIER_KNOTS.);"
                );
                format!(";bezier=({:.4},{:.4},{:.4},{:.4})", c1.x, c1.y, c2.x, c2.y)
            }
        };
        let wall_pds = emit_wall_shape(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            wall.length_m(),
            wall.thickness_m,
            wall.height_m,
        );
        let _ = writeln!(
            out,
            "#{wid}=IFCWALL('{}',#{owner},'{}','type={};len={:.4};h={:.4};t={:.4};end=({:.4},{:.4}){}',$,#{pl},#{wall_pds},'{}',.STANDARD.);",
            ifc_guid(&format!("wall:{}", wall.name)),
            step_str(&wall.name),
            step_str(&wall.assembly_type),
            wall.length_m(),
            wall.height_m,
            wall.thickness_m,
            wall.end.x,
            wall.end.y,
            curve_desc,
            step_str(&wall.mark)
        );
        wall_ifc_ids.insert(
            wall.name.clone(),
            (wid, pl, wall.thickness_m, wall.level.clone()),
        );
        storey_elements
            .entry(wall.level.clone())
            .or_default()
            .push(format!("#{wid}"));
    }

    // Doors (with IFCRELVOIDSELEMENT + IFCOPENINGELEMENT + IFCRELFILLSELEMENT + SweptSolid)
    for door in model.doors.values() {
        if let Some((wid, wpl, wall_t, wall_lvl)) = wall_ifc_ids.get(&door.host_wall).cloned() {
            let opt = next_id();
            let _ = writeln!(
                out,
                "#{opt}=IFCCARTESIANPOINT(({:.6},0.,{:.6}));",
                door.offset_along_wall_m, door.sill_m
            );
            let oax = next_id();
            let _ = writeln!(out, "#{oax}=IFCAXIS2PLACEMENT3D(#{opt},#{z_dir},#{x_dir});");
            let opl = next_id();
            let _ = writeln!(out, "#{opl}=IFCLOCALPLACEMENT(#{wpl},#{oax});");
            let open_pds = emit_rect_solid(
                &mut out,
                &mut next_id,
                ctx,
                z_dir,
                x_dir,
                door.width_m * 0.5,
                0.0,
                0.0,
                door.width_m,
                wall_t + 0.04,
                door.height_m,
            );
            let opening = next_id();
            let _ = writeln!(
                out,
                "#{opening}=IFCOPENINGELEMENT('{}',#{owner},'Opening_{}',$,$,#{opl},#{open_pds},$,.OPENING.);",
                ifc_guid(&format!("op:{}", door.name)),
                step_str(&door.name)
            );
            let rel_void = next_id();
            let _ = writeln!(
                out,
                "#{rel_void}=IFCRELVOIDSELEMENT('{}',#{owner},$,$,#{wid},#{opening});",
                ifc_guid(&format!("void:{}", door.name))
            );
            let door_pds = emit_rect_solid(
                &mut out,
                &mut next_id,
                ctx,
                z_dir,
                x_dir,
                door.width_m * 0.5,
                0.0,
                0.0,
                door.width_m,
                0.06,
                door.height_m,
            );
            let door_pl = next_id();
            let _ = writeln!(out, "#{door_pl}=IFCLOCALPLACEMENT(#{opl},#{axis_world});");
            let did = next_id();
            let _ = writeln!(
                out,
                "#{did}=IFCDOOR('{}',#{owner},'{}','{}',$,#{door_pl},#{door_pds},'{}',{:.4},{:.4},.DOOR.,$,$);",
                ifc_guid(&format!("door:{}", door.name)),
                step_str(&door.name),
                step_str(&door.family_type),
                step_str(&door.mark),
                door.height_m,
                door.width_m
            );
            let rel_fill = next_id();
            let _ = writeln!(
                out,
                "#{rel_fill}=IFCRELFILLSELEMENT('{}',#{owner},$,$,#{opening},#{did});",
                ifc_guid(&format!("fill:{}", door.name))
            );
            storey_elements
                .entry(wall_lvl)
                .or_default()
                .push(format!("#{did}"));
        }
    }

    // Windows (with IFCRELVOIDSELEMENT + IFCOPENINGELEMENT + IFCRELFILLSELEMENT + SweptSolid)
    for win in model.windows.values() {
        if let Some((wid, wpl, wall_t, wall_lvl)) = wall_ifc_ids.get(&win.host_wall).cloned() {
            let opt = next_id();
            let _ = writeln!(
                out,
                "#{opt}=IFCCARTESIANPOINT(({:.6},0.,{:.6}));",
                win.offset_along_wall_m, win.sill_m
            );
            let oax = next_id();
            let _ = writeln!(out, "#{oax}=IFCAXIS2PLACEMENT3D(#{opt},#{z_dir},#{x_dir});");
            let opl = next_id();
            let _ = writeln!(out, "#{opl}=IFCLOCALPLACEMENT(#{wpl},#{oax});");
            let open_pds = emit_rect_solid(
                &mut out,
                &mut next_id,
                ctx,
                z_dir,
                x_dir,
                win.width_m * 0.5,
                0.0,
                0.0,
                win.width_m,
                wall_t + 0.04,
                win.height_m,
            );
            let opening = next_id();
            let _ = writeln!(
                out,
                "#{opening}=IFCOPENINGELEMENT('{}',#{owner},'Opening_{}',$,$,#{opl},#{open_pds},$,.OPENING.);",
                ifc_guid(&format!("op:{}", win.name)),
                step_str(&win.name)
            );
            let rel_void = next_id();
            let _ = writeln!(
                out,
                "#{rel_void}=IFCRELVOIDSELEMENT('{}',#{owner},$,$,#{wid},#{opening});",
                ifc_guid(&format!("void:{}", win.name))
            );
            let win_pds = emit_rect_solid(
                &mut out,
                &mut next_id,
                ctx,
                z_dir,
                x_dir,
                win.width_m * 0.5,
                0.0,
                0.0,
                win.width_m,
                0.08,
                win.height_m,
            );
            let win_pl = next_id();
            let _ = writeln!(out, "#{win_pl}=IFCLOCALPLACEMENT(#{opl},#{axis_world});");
            let win_id = next_id();
            let _ = writeln!(
                out,
                "#{win_id}=IFCWINDOW('{}',#{owner},'{}','{}',$,#{win_pl},#{win_pds},'{}',{:.4},{:.4},.WINDOW.,$,$);",
                ifc_guid(&format!("win:{}", win.name)),
                step_str(&win.name),
                step_str(&win.family_type),
                step_str(&win.mark),
                win.height_m,
                win.width_m
            );
            let rel_fill = next_id();
            let _ = writeln!(
                out,
                "#{rel_fill}=IFCRELFILLSELEMENT('{}',#{owner},$,$,#{opening},#{win_id});",
                ifc_guid(&format!("fill:{}", win.name))
            );
            storey_elements
                .entry(wall_lvl)
                .or_default()
                .push(format!("#{win_id}"));
        }
    }

    // Curtain Walls & Sloped Glazing (IFC4X3: IfcCurtainWall / IfcRoof(USERDEFINED/SLOPEDGLAZING)
    // aggregating IfcMember mullions/transoms + IfcPlate CURTAIN_PANEL via IfcRelAggregates)
    for cw in model.curtain_systems.values() {
        let parent_id = next_id();
        if cw.slope_deg.abs() > 0.5 {
            let _ = writeln!(
                out,
                "#{parent_id}=IFCROOF('{}',#{owner},'{}','slope={:.1}deg','SLOPEDGLAZING',$,$,$,.USERDEFINED.);",
                ifc_guid(&format!("curtain:{}", cw.name)),
                step_str(&cw.name),
                cw.slope_deg
            );
        } else {
            let _ = writeln!(
                out,
                "#{parent_id}=IFCCURTAINWALL('{}',#{owner},'{}','u={:.2};v={:.2}',$,$,$,$,.NOTDEFINED.);",
                ifc_guid(&format!("curtain:{}", cw.name)),
                step_str(&cw.name),
                cw.u_spacing_m,
                cw.v_spacing_m
            );
        }
        let len_u = cw.end.minus(cw.start).length().max(0.1);
        let n_u = (len_u / cw.u_spacing_m.max(0.1)).ceil().max(1.0) as usize;
        let n_v = (cw.height_m / cw.v_spacing_m.max(0.1)).ceil().max(1.0) as usize;
        let mut children = Vec::new();
        for i in 0..=n_u {
            let mid = next_id();
            let ptype = if cw.slope_deg.abs() > 0.5 {
                "RAFTER"
            } else {
                "MULLION"
            };
            let _ = writeln!(
                out,
                "#{mid}=IFCMEMBER('{}',#{owner},'{}_M{i}',$,$,$,$,$,.{ptype}.);",
                ifc_guid(&format!("cw:{}:m{i}", cw.name)),
                step_str(&cw.name)
            );
            children.push(format!("#{mid}"));
        }
        for j in 0..=n_v {
            let tid = next_id();
            let _ = writeln!(
                out,
                "#{tid}=IFCMEMBER('{}',#{owner},'{}_T{j}',$,'TRANSOM',$,$,$,.USERDEFINED.);",
                ifc_guid(&format!("cw:{}:t{j}", cw.name)),
                step_str(&cw.name)
            );
            children.push(format!("#{tid}"));
        }
        for p in 0..(n_u * n_v) {
            let pid = next_id();
            let _ = writeln!(
                out,
                "#{pid}=IFCPLATE('{}',#{owner},'{}_P{p}',$,$,$,$,$,.CURTAIN_PANEL.);",
                ifc_guid(&format!("cw:{}:p{p}", cw.name)),
                step_str(&cw.name)
            );
            children.push(format!("#{pid}"));
        }
        let agg = next_id();
        let _ = writeln!(
            out,
            "#{agg}=IFCRELAGGREGATES('{}',#{owner},'CurtainComponents',$,#{parent_id},({}));",
            ifc_guid(&format!("cw_agg:{}", cw.name)),
            children.join(",")
        );
        storey_elements
            .entry(cw.level.clone())
            .or_default()
            .push(format!("#{parent_id}"));
    }

    // Multi-Story Stairs (IfcStair aggregating IfcStairFlight + IfcSlab(LANDING) + IfcRailing)
    for st in model.stairs.values() {
        let stair_id = next_id();
        let stype = match st.topology {
            revcraft_geom::StairTopology::Straight => "STRAIGHT_RUN_STAIR",
            revcraft_geom::StairTopology::LShape => "QUARTER_TURN_STAIR",
            revcraft_geom::StairTopology::UShape => "HALF_TURN_STAIR",
        };
        let _ = writeln!(
            out,
            "#{stair_id}=IFCSTAIR('{}',#{owner},'{}','stories={}',$,$,$,$,.{stype}.);",
            ifc_guid(&format!("stair:{}", st.name)),
            step_str(&st.name),
            st.stories.max(1)
        );
        let mut parts = Vec::new();
        let z0 = model
            .levels
            .get(&st.base_level)
            .map_or(0.0, |l| l.elevation_m);
        let z1 = model
            .levels
            .get(&st.top_level)
            .map_or(z0 + 3.0, |l| l.elevation_m);
        let story_h = (z1 - z0).abs().max(0.5);
        let risers_per_story = st.risers.max(2);
        let riser_h = story_h / risers_per_story as f64;
        let run_len = st.end.minus(st.start).length().max(1.0);
        let tread_d =
            (run_len / risers_per_story.saturating_sub(1).max(1) as f64).clamp(0.24, 0.35);
        let stories = st.stories.max(1);
        let flights_per_story = if st.topology == revcraft_geom::StairTopology::Straight {
            1
        } else {
            2
        };
        let mut flight_idx = 0usize;
        for s_idx in 0..stories {
            for f_sub in 0..flights_per_story {
                flight_idx += 1;
                let n_r = if flights_per_story == 2 {
                    if f_sub == 0 {
                        risers_per_story / 2
                    } else {
                        risers_per_story - risers_per_story / 2
                    }
                } else {
                    risers_per_story
                };
                let fid = next_id();
                let _ = writeln!(
                    out,
                    "#{fid}=IFCSTAIRFLIGHT('{}',#{owner},'{}_S{}_F{}',$,$,$,$,$,{},{},{:.4},{:.4},.STRAIGHT.);",
                    ifc_guid(&format!("stair:{}:f{flight_idx}", st.name)),
                    step_str(&st.name),
                    s_idx + 1,
                    f_sub + 1,
                    n_r,
                    n_r.saturating_sub(1),
                    riser_h,
                    tread_d
                );
                parts.push(format!("#{fid}"));
            }
            if st.topology != revcraft_geom::StairTopology::Straight {
                let lid = next_id();
                let _ = writeln!(
                    out,
                    "#{lid}=IFCSLAB('{}',#{owner},'{}_S{}_Landing',$,$,$,$,$,.LANDING.);",
                    ifc_guid(&format!("stair:{}:land{}", st.name, s_idx + 1)),
                    step_str(&st.name),
                    s_idx + 1
                );
                parts.push(format!("#{lid}"));
            }
        }
        if st.include_railings {
            let rid = next_id();
            let _ = writeln!(
                out,
                "#{rid}=IFCRAILING('{}',#{owner},'{}_Guard',$,$,$,$,$,.GUARDRAIL.);",
                ifc_guid(&format!("stair:{}:rail", st.name)),
                step_str(&st.name)
            );
            parts.push(format!("#{rid}"));
        }
        let agg = next_id();
        let _ = writeln!(
            out,
            "#{agg}=IFCRELAGGREGATES('{}',#{owner},'StairParts',$,#{stair_id},({}));",
            ifc_guid(&format!("stair_agg:{}", st.name)),
            parts.join(",")
        );
        storey_elements
            .entry(st.base_level.clone())
            .or_default()
            .push(format!("#{stair_id}"));
    }

    // Floors, Roofs, Columns, Beams, Foundations, Ducts, Pipes, Rooms (all with ObjectPlacement + SweptSolid)
    for fl in model.floors.values() {
        let parent_pl = storey_ids.get(&fl.level).map_or(bldg_pl, |&(_, pl)| pl);
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{axis_world});");
        let pds_ref = emit_polygon_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            &fl.boundary,
            -fl.thickness_m,
            fl.thickness_m,
        )
        .map_or_else(|| "$".to_string(), |p| format!("#{p}"));
        let sid = next_id();
        let _ = writeln!(
            out,
            "#{sid}=IFCSLAB('{}',#{owner},'{}','area={:.4};t={:.4}',$,#{pl},{pds_ref},$,.FLOOR.);",
            ifc_guid(&format!("floor:{}", fl.name)),
            step_str(&fl.name),
            fl.area_m2(),
            fl.thickness_m
        );
        storey_elements
            .entry(fl.level.clone())
            .or_default()
            .push(format!("#{sid}"));
    }
    for roof in model.roofs.values() {
        let parent_pl = storey_ids.get(&roof.level).map_or(bldg_pl, |&(_, pl)| pl);
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{axis_world});");
        let pds_ref = emit_polygon_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            &roof.boundary,
            0.0,
            roof.thickness_m,
        )
        .map_or_else(|| "$".to_string(), |p| format!("#{p}"));
        let rid = next_id();
        let ptype = if roof.slope_deg.abs() > 0.5 {
            "SHED_ROOF"
        } else {
            "FLAT_ROOF"
        };
        let _ = writeln!(
            out,
            "#{rid}=IFCROOF('{}',#{owner},'{}','slope={:.1}deg;t={:.4}',$,#{pl},{pds_ref},$,.{ptype}.);",
            ifc_guid(&format!("roof:{}", roof.name)),
            step_str(&roof.name),
            roof.slope_deg,
            roof.thickness_m
        );
        storey_elements
            .entry(roof.level.clone())
            .or_default()
            .push(format!("#{rid}"));
    }
    for col in model.columns.values() {
        let parent_pl = storey_ids
            .get(&col.base_level)
            .map_or(bldg_pl, |&(_, pl)| pl);
        let pt = next_id();
        let _ = writeln!(
            out,
            "#{pt}=IFCCARTESIANPOINT(({:.6},{:.6},0.));",
            col.position.x, col.position.y
        );
        let ax = next_id();
        let _ = writeln!(out, "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_dir},#{x_dir});");
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{ax});");
        let pds = if col.circular {
            emit_circle_solid(&mut out, &mut next_id, ctx, z_dir, col.width_m * 0.5, col.height_m)
        } else {
            emit_rect_solid(
                &mut out,
                &mut next_id,
                ctx,
                z_dir,
                x_dir,
                0.0,
                0.0,
                0.0,
                col.width_m,
                col.depth_m,
                col.height_m,
            )
        };
        let cid = next_id();
        let _ = writeln!(
            out,
            "#{cid}=IFCCOLUMN('{}',#{owner},'{}','{}',$,#{pl},#{pds},'{}',.COLUMN.);",
            ifc_guid(&format!("col:{}", col.name)),
            step_str(&col.name),
            step_str(&col.material),
            step_str(&col.mark)
        );
        storey_elements
            .entry(col.base_level.clone())
            .or_default()
            .push(format!("#{cid}"));
    }
    for bm in model.beams.values() {
        let (parent_pl, lvl_z) = storey_ids.get(&bm.level).map_or((bldg_pl, 0.0), |&(_, pl)| {
            (
                pl,
                model.levels.get(&bm.level).map_or(0.0, |l| l.elevation_m),
            )
        });
        let s_rel = revcraft_geom::Vec3::new(
            finite_or(bm.start.x, 0.0),
            finite_or(bm.start.y, 0.0),
            finite_or(bm.start.z - lvl_z, 0.0),
        );
        let e_rel = revcraft_geom::Vec3::new(
            finite_or(bm.end.x, 0.0),
            finite_or(bm.end.y, 0.0),
            finite_or(bm.end.z - lvl_z, 0.0),
        );
        let (pl, len) = emit_linear_axis_placement(&mut out, &mut next_id, parent_pl, s_rel, e_rel);
        let pds = emit_rect_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            0.0,
            0.0,
            0.0,
            bm.width_m,
            bm.depth_m,
            len,
        );
        let bid = next_id();
        let _ = writeln!(
            out,
            "#{bid}=IFCBEAM('{}',#{owner},'{}','{}',$,#{pl},#{pds},'{}',.BEAM.);",
            ifc_guid(&format!("beam:{}", bm.name)),
            step_str(&bm.name),
            step_str(&bm.profile),
            step_str(&bm.mark)
        );
        storey_elements
            .entry(bm.level.clone())
            .or_default()
            .push(format!("#{bid}"));
    }
    for ftg in model.foundations.values() {
        let parent_pl = storey_ids.get(&ftg.level).map_or(bldg_pl, |&(_, pl)| pl);
        let pt = next_id();
        let _ = writeln!(
            out,
            "#{pt}=IFCCARTESIANPOINT(({:.6},{:.6},{:.6}));",
            ftg.position.x, ftg.position.y, -ftg.depth_m
        );
        let ax = next_id();
        let _ = writeln!(out, "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_dir},#{x_dir});");
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{ax});");
        let pds = emit_rect_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            0.0,
            0.0,
            0.0,
            ftg.width_m,
            ftg.length_m,
            ftg.depth_m,
        );
        let fid = next_id();
        let _ = writeln!(
            out,
            "#{fid}=IFCFOOTING('{}',#{owner},'{}','{}',$,#{pl},#{pds},$,.PAD_FOOTING.);",
            ifc_guid(&format!("ftg:{}", ftg.name)),
            step_str(&ftg.name),
            step_str(&ftg.material)
        );
        storey_elements
            .entry(ftg.level.clone())
            .or_default()
            .push(format!("#{fid}"));
    }
    for duct in model.ducts.values() {
        let (parent_pl, lvl_z) =
            storey_ids
                .get(&duct.level)
                .map_or((bldg_pl, 0.0), |&(_, pl)| {
                    (
                        pl,
                        model.levels.get(&duct.level).map_or(0.0, |l| l.elevation_m),
                    )
                });
        let s_rel = revcraft_geom::Vec3::new(
            finite_or(duct.start.x, 0.0),
            finite_or(duct.start.y, 0.0),
            finite_or(duct.start.z - lvl_z, 0.0),
        );
        let e_rel = revcraft_geom::Vec3::new(
            finite_or(duct.end.x, 0.0),
            finite_or(duct.end.y, 0.0),
            finite_or(duct.end.z - lvl_z, 0.0),
        );
        let (pl, len) =
            emit_linear_axis_placement(&mut out, &mut next_id, parent_pl, s_rel, e_rel);
        let pds = emit_rect_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            0.0,
            0.0,
            0.0,
            duct.width_m,
            duct.height_m,
            len,
        );
        let did = next_id();
        let _ = writeln!(
            out,
            "#{did}=IFCDUCTSEGMENT('{}',#{owner},'{}','{:?}',$,#{pl},#{pds},$,.RIGIDSEGMENT.);",
            ifc_guid(&format!("duct:{}", duct.name)),
            step_str(&duct.name),
            duct.system
        );
        storey_elements
            .entry(duct.level.clone())
            .or_default()
            .push(format!("#{did}"));
    }
    for pipe in model.pipes.values() {
        let (parent_pl, lvl_z) =
            storey_ids
                .get(&pipe.level)
                .map_or((bldg_pl, 0.0), |&(_, pl)| {
                    (
                        pl,
                        model.levels.get(&pipe.level).map_or(0.0, |l| l.elevation_m),
                    )
                });
        let s_rel = revcraft_geom::Vec3::new(
            finite_or(pipe.start.x, 0.0),
            finite_or(pipe.start.y, 0.0),
            finite_or(pipe.start.z - lvl_z, 0.0),
        );
        let e_rel = revcraft_geom::Vec3::new(
            finite_or(pipe.end.x, 0.0),
            finite_or(pipe.end.y, 0.0),
            finite_or(pipe.end.z - lvl_z, 0.0),
        );
        let (pl, len) =
            emit_linear_axis_placement(&mut out, &mut next_id, parent_pl, s_rel, e_rel);
        let pds = emit_circle_solid(&mut out, &mut next_id, ctx, z_dir, pipe.diameter_m * 0.5, len);
        let pid = next_id();
        let _ = writeln!(
            out,
            "#{pid}=IFCPIPESEGMENT('{}',#{owner},'{}','{:?}',$,#{pl},#{pds},$,.RIGIDSEGMENT.);",
            ifc_guid(&format!("pipe:{}", pipe.name)),
            step_str(&pipe.name),
            pipe.system
        );
        storey_elements
            .entry(pipe.level.clone())
            .or_default()
            .push(format!("#{pid}"));
    }
    for room in model.rooms.values() {
        let parent_pl = storey_ids.get(&room.level).map_or(bldg_pl, |&(_, pl)| pl);
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{axis_world});");
        let pds_ref = emit_polygon_solid(
            &mut out,
            &mut next_id,
            ctx,
            z_dir,
            x_dir,
            &room.boundary,
            0.0,
            room.height_m,
        )
        .map_or_else(|| "$".to_string(), |p| format!("#{p}"));
        let rid = next_id();
        let _ = writeln!(
            out,
            "#{rid}=IFCSPACE('{}',#{owner},'{}','area={:.4}',$,#{pl},{pds_ref},'{}',.ELEMENT.,.INTERNAL.,$);",
            ifc_guid(&format!("room:{}", room.name)),
            step_str(&room.number),
            room.area_m2(),
            step_str(&room.name)
        );
        storey_elements
            .entry(room.level.clone())
            .or_default()
            .push(format!("#{rid}"));
    }

    // ISO 16739-1:2024 Alignments (IFCALIGNMENT -> IFCRELNESTS -> HORIZONTAL/VERTICAL -> IFCALIGNMENTSEGMENT)
    let mut alignment_basis_curves: BTreeMap<String, u64> = BTreeMap::new();
    let mut alignment_ids: Vec<String> = Vec::new();
    for align in model.alignments.values() {
        let a_id = next_id();
        let has_geom = !align.horizontal.is_empty();
        let pds_id = if has_geom { Some(next_id()) } else { None };
        let rep_ref = pds_id.map_or_else(|| "$".to_string(), |id| format!("#{id}"));
        let _ = writeln!(
            out,
            "#{a_id}=IFCALIGNMENT('{}',#{owner},'{}',$,$,#{site_pl},{rep_ref},.NOTDEFINED.);",
            ifc_guid(&format!("align:{}", align.name)),
            step_str(&align.name)
        );
        alignment_ids.push(format!("#{a_id}"));

        let mut layout_refs = Vec::new();
        let mut curve_seg_refs = Vec::new();

        if !align.horizontal.is_empty() {
            let h_id = next_id();
            let _ = writeln!(
                out,
                "#{h_id}=IFCALIGNMENTHORIZONTAL('{}',#{owner},'{}_H',$,$,$,$);",
                ifc_guid(&format!("align_h:{}", align.name)),
                step_str(&align.name)
            );
            layout_refs.push(format!("#{h_id}"));

            let mut h_seg_ids = Vec::new();
            let mut last_pt = Vec2::new(0.0, 0.0);
            let mut last_dir = 0.0_f64;
            for (idx, seg) in align.horizontal.iter().enumerate() {
                let pt_id = next_id();
                let _ = writeln!(
                    out,
                    "#{pt_id}=IFCCARTESIANPOINT(({:.6},{:.6}));",
                    seg.start_point.x, seg.start_point.y
                );
                let param_id = next_id();
                let _ = writeln!(
                    out,
                    "#{param_id}=IFCALIGNMENTHORIZONTALSEGMENT($,$,#{pt_id},{:.8},{:.6},{:.6},{:.6},$,{});",
                    seg.start_direction_rad,
                    seg.start_radius_m,
                    seg.end_radius_m,
                    seg.length_m,
                    seg.kind.step_enum()
                );
                let seg_id = next_id();
                let _ = writeln!(
                    out,
                    "#{seg_id}=IFCALIGNMENTSEGMENT('{}',#{owner},'{}_H{}',$,$,$,$,#{param_id});",
                    ifc_guid(&format!("align_hseg:{}:{idx}", align.name)),
                    step_str(&align.name),
                    idx + 1
                );
                h_seg_ids.push(format!("#{seg_id}"));

                // Emit valid ISO 16739-1:2024 IfcCurve ParentCurve in local frame of Placement (#seg_ax_id)
                let seg_len = if seg.length_m.is_finite() {
                    seg.length_m.max(0.0)
                } else {
                    0.0
                };
                let dir_id = next_id();
                let (sd, cd) = seg.start_direction_rad.sin_cos();
                let _ = writeln!(out, "#{dir_id}=IFCDIRECTION(({cd:.8},{sd:.8}));");
                let seg_ax_id = next_id();
                let _ = writeln!(out, "#{seg_ax_id}=IFCAXIS2PLACEMENT2D(#{pt_id},#{dir_id});");
                let emit_local_line = |out: &mut String, next_id: &mut dyn FnMut() -> u64| -> u64 {
                    let loc_o = next_id();
                    let _ = writeln!(out, "#{loc_o}=IFCCARTESIANPOINT((0.,0.));");
                    let loc_x = next_id();
                    let _ = writeln!(out, "#{loc_x}=IFCDIRECTION((1.,0.));");
                    let vec_id = next_id();
                    let _ = writeln!(out, "#{vec_id}=IFCVECTOR(#{loc_x},1.);");
                    let line_id = next_id();
                    let _ = writeln!(out, "#{line_id}=IFCLINE(#{loc_o},#{vec_id});");
                    line_id
                };
                let emit_local_circle = |out: &mut String,
                                         next_id: &mut dyn FnMut() -> u64,
                                         r_signed: f64|
                 -> (u64, f64) {
                    let r_abs = r_signed.abs().max(1e-6);
                    let ccw = r_signed >= 0.0;
                    let ctr_id = next_id();
                    let _ = writeln!(out, "#{ctr_id}=IFCCARTESIANPOINT((0.,{r_signed:.6}));");
                    let ref_dir_id = next_id();
                    let ry = if ccw { -1.0 } else { 1.0 };
                    let _ = writeln!(out, "#{ref_dir_id}=IFCDIRECTION((0.,{ry:.1}));");
                    let circ_ax_id = next_id();
                    let _ = writeln!(
                        out,
                        "#{circ_ax_id}=IFCAXIS2PLACEMENT2D(#{ctr_id},#{ref_dir_id});"
                    );
                    let circ_id = next_id();
                    let _ = writeln!(out, "#{circ_id}=IFCCIRCLE(#{circ_ax_id},{r_abs:.6});");
                    let signed_len = if ccw { seg_len } else { -seg_len };
                    (circ_id, signed_len)
                };
                let (parent_curve_id, seg_start_measure, seg_len_measure) = match seg.kind {
                    revcraft_bim::HorizontalSegmentKind::Line => {
                        (emit_local_line(&mut out, &mut next_id), 0.0, seg_len)
                    }
                    revcraft_bim::HorizontalSegmentKind::CircularArc => {
                        if seg.start_radius_m.is_finite() && seg.start_radius_m.abs() >= 1e-9 {
                            let (cid, slen) =
                                emit_local_circle(&mut out, &mut next_id, seg.start_radius_m);
                            (cid, 0.0, slen)
                        } else {
                            (emit_local_line(&mut out, &mut next_id), 0.0, seg_len)
                        }
                    }
                    revcraft_bim::HorizontalSegmentKind::Clothoid => {
                        let k0 =
                            if seg.start_radius_m.is_finite() && seg.start_radius_m.abs() > 1e-9 {
                                1.0 / seg.start_radius_m
                            } else {
                                0.0
                            };
                        let k1 = if seg.end_radius_m.is_finite() && seg.end_radius_m.abs() > 1e-9 {
                            1.0 / seg.end_radius_m
                        } else {
                            0.0
                        };
                        let l_eff = seg_len.max(1e-6);
                        let c_rate = (k1 - k0) / l_eff;
                        if c_rate.abs() <= 1e-12 {
                            if k0.abs() > 1e-12 {
                                let (cid, slen) =
                                    emit_local_circle(&mut out, &mut next_id, 1.0 / k0);
                                (cid, 0.0, slen)
                            } else {
                                (emit_local_line(&mut out, &mut next_id), 0.0, seg_len)
                            }
                        } else {
                            let clothoid_const = c_rate.signum() * (1.0 / c_rate.abs()).sqrt();
                            let s0 = k0 * clothoid_const * clothoid_const.abs();
                            let loc_o = next_id();
                            let _ = writeln!(out, "#{loc_o}=IFCCARTESIANPOINT((0.,0.));");
                            let loc_x = next_id();
                            let _ = writeln!(out, "#{loc_x}=IFCDIRECTION((1.,0.));");
                            let cl_ax_id = next_id();
                            let _ = writeln!(
                                out,
                                "#{cl_ax_id}=IFCAXIS2PLACEMENT2D(#{loc_o},#{loc_x});"
                            );
                            let cl_id = next_id();
                            let _ = writeln!(
                                out,
                                "#{cl_id}=IFCCLOTHOID(#{cl_ax_id},{clothoid_const:.6});"
                            );
                            (cl_id, s0, seg_len)
                        }
                    }
                };
                let cseg_id = next_id();
                let trans = if idx + 1 == align.horizontal.len() {
                    ".DISCONTINUOUS."
                } else {
                    ".CONTSAMEGRADIENT."
                };
                let _ = writeln!(
                    out,
                    "#{cseg_id}=IFCCURVESEGMENT({trans},#{seg_ax_id},IFCLENGTHMEASURE({seg_start_measure:.6}),IFCLENGTHMEASURE({seg_len_measure:.6}),#{parent_curve_id});"
                );
                curve_seg_refs.push(format!("#{cseg_id}"));
                let (ex, ey, eth) = revcraft_bim::eval_horizontal_segment(seg, seg_len);
                last_pt = Vec2::new(ex, ey);
                last_dir = eth;
            }
            // Mandatory zero-length terminating horizontal segment per IFC4X3_ADD2
            let term_pt = next_id();
            let _ = writeln!(
                out,
                "#{term_pt}=IFCCARTESIANPOINT(({:.6},{:.6}));",
                last_pt.x, last_pt.y
            );
            let term_param = next_id();
            let _ = writeln!(
                out,
                "#{term_param}=IFCALIGNMENTHORIZONTALSEGMENT($,$,#{term_pt},{:.8},0.,0.,0.,$,.LINE.);",
                last_dir
            );
            let term_seg = next_id();
            let _ = writeln!(
                out,
                "#{term_seg}=IFCALIGNMENTSEGMENT('{}',#{owner},'{}_H_END',$,$,$,$,#{term_param});",
                ifc_guid(&format!("align_hseg_end:{}", align.name)),
                step_str(&align.name)
            );
            h_seg_ids.push(format!("#{term_seg}"));

            let nest_h = next_id();
            let _ = writeln!(
                out,
                "#{nest_h}=IFCRELNESTS('{}',#{owner},$,$,#{h_id},({}));",
                ifc_guid(&format!("nest_h:{}", align.name)),
                h_seg_ids.join(",")
            );
        }

        if !align.vertical.is_empty() {
            let v_id = next_id();
            let _ = writeln!(
                out,
                "#{v_id}=IFCALIGNMENTVERTICAL('{}',#{owner},'{}_V',$,$,$,$);",
                ifc_guid(&format!("align_v:{}", align.name)),
                step_str(&align.name)
            );
            layout_refs.push(format!("#{v_id}"));

            let mut v_seg_ids = Vec::new();
            let mut end_dist = 0.0_f64;
            let mut end_height = 0.0_f64;
            let mut end_grad = 0.0_f64;
            for (idx, seg) in align.vertical.iter().enumerate() {
                let rad_str = seg
                    .radius_m
                    .map_or_else(|| "$".to_string(), |r| format!("{r:.6}"));
                let param_id = next_id();
                let _ = writeln!(
                    out,
                    "#{param_id}=IFCALIGNMENTVERTICALSEGMENT($,$,{:.6},{:.6},{:.6},{:.8},{:.8},{rad_str},{});",
                    seg.start_dist_along_m,
                    seg.horizontal_length_m,
                    seg.start_height_m,
                    seg.start_gradient,
                    seg.end_gradient,
                    seg.kind.step_enum()
                );
                let seg_id = next_id();
                let _ = writeln!(
                    out,
                    "#{seg_id}=IFCALIGNMENTSEGMENT('{}',#{owner},'{}_V{}',$,$,$,$,#{param_id});",
                    ifc_guid(&format!("align_vseg:{}:{idx}", align.name)),
                    step_str(&align.name),
                    idx + 1
                );
                v_seg_ids.push(format!("#{seg_id}"));
                end_dist = seg.start_dist_along_m + seg.horizontal_length_m;
                end_height = seg.start_height_m
                    + 0.5 * (seg.start_gradient + seg.end_gradient) * seg.horizontal_length_m;
                end_grad = seg.end_gradient;
            }
            // Mandatory zero-length terminating vertical segment per IFC4X3_ADD2
            let term_param = next_id();
            let _ = writeln!(
                out,
                "#{term_param}=IFCALIGNMENTVERTICALSEGMENT($,$,{:.6},0.,{:.6},{:.8},{:.8},$,.CONSTANTGRADIENT.);",
                end_dist, end_height, end_grad, end_grad
            );
            let term_seg = next_id();
            let _ = writeln!(
                out,
                "#{term_seg}=IFCALIGNMENTSEGMENT('{}',#{owner},'{}_V_END',$,$,$,$,#{term_param});",
                ifc_guid(&format!("align_vseg_end:{}", align.name)),
                step_str(&align.name)
            );
            v_seg_ids.push(format!("#{term_seg}"));

            let nest_v = next_id();
            let _ = writeln!(
                out,
                "#{nest_v}=IFCRELNESTS('{}',#{owner},$,$,#{v_id},({}));",
                ifc_guid(&format!("nest_v:{}", align.name)),
                v_seg_ids.join(",")
            );
        }

        if !layout_refs.is_empty() {
            let nest_a = next_id();
            let _ = writeln!(
                out,
                "#{nest_a}=IFCRELNESTS('{}',#{owner},$,$,#{a_id},({}));",
                ifc_guid(&format!("nest_a:{}", align.name)),
                layout_refs.join(",")
            );
        }

        if let Some(pds_id) = pds_id
            && !curve_seg_refs.is_empty()
        {
            let basis_id = next_id();
            let _ = writeln!(
                out,
                "#{basis_id}=IFCCOMPOSITECURVE(({}),.F.);",
                curve_seg_refs.join(",")
            );
            let sr_id = next_id();
            let _ = writeln!(
                out,
                "#{sr_id}=IFCSHAPEREPRESENTATION(#{ctx},'Axis','Curve2D',(#{basis_id}));"
            );
            let _ = writeln!(out, "#{pds_id}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{sr_id}));");
            alignment_basis_curves.insert(align.name.clone(), basis_id);
        }
    }
    if !alignment_ids.is_empty() {
        let rel_a = next_id();
        let _ = writeln!(
            out,
            "#{rel_a}=IFCRELCONTAINEDINSPATIALSTRUCTURE('{}',#{owner},$,$,({}),#{site});",
            ifc_guid("contain:alignments"),
            alignment_ids.join(",")
        );
    }

    // ISO 16739-1:2024 14-slot IFCREINFORCINGBAR (+ optional IFCLINEARPLACEMENT)
    for bar in model.rebars.values() {
        let placement_ref = if let Some(lp) = &bar.linear_placement {
            if let Some(&basis_id) = alignment_basis_curves.get(&lp.alignment_name) {
                let pde_id = next_id();
                let _ = writeln!(
                    out,
                    "#{pde_id}=IFCPOINTBYDISTANCEEXPRESSION(IFCLENGTHMEASURE({:.6}),{:.6},{:.6},{:.6},#{basis_id});",
                    lp.distance_along_m,
                    lp.offset_lateral_m,
                    lp.offset_vertical_m,
                    lp.offset_longitudinal_m
                );
                let ax_lin_id = next_id();
                let _ = writeln!(out, "#{ax_lin_id}=IFCAXIS2PLACEMENTLINEAR(#{pde_id},$,$);");
                let lin_pl_id = next_id();
                let _ = writeln!(
                    out,
                    "#{lin_pl_id}=IFCLINEARPLACEMENT(#{site_pl},#{ax_lin_id},$);"
                );
                format!("#{lin_pl_id}")
            } else {
                "$".to_string()
            }
        } else {
            "$".to_string()
        };

        let bar_id = next_id();
        let ptype_clean: String = bar
            .predefined_type
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .to_ascii_uppercase();
        let ptype = if ptype_clean.is_empty() {
            "MAIN"
        } else {
            ptype_clean.as_str()
        };
        let surf_clean: String = bar
            .bar_surface
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<String>()
            .to_ascii_uppercase();
        let surf = if surf_clean.is_empty() {
            "TEXTURED"
        } else {
            surf_clean.as_str()
        };
        let _ = writeln!(
            out,
            "#{bar_id}=IFCREINFORCINGBAR('{}',#{owner},'{}',$,$,{placement_ref},$,'{}','{}',{:.3},{:.3},{:.3},.{ptype}.,.{surf}.);",
            ifc_guid(&format!("rebar:{}", bar.name)),
            step_str(&bar.name),
            step_str(&bar.tag),
            step_str(&bar.steel_grade),
            bar.nominal_diameter_mm,
            bar.cross_section_area_mm2,
            bar.bar_length_mm
        );
        storey_elements
            .entry(bar.level.clone())
            .or_default()
            .push(format!("#{bar_id}"));
    }

    // Spatial containment per storey
    for (lvl_name, elems) in storey_elements {
        if let Some(&(st, _)) = storey_ids.get(&lvl_name)
            && !elems.is_empty()
        {
            let rc = next_id();
            let _ = writeln!(
                out,
                "#{rc}=IFCRELCONTAINEDINSPATIALSTRUCTURE('{}',#{owner},$,$,({}),#{st});",
                ifc_guid(&format!("contain:{lvl_name}")),
                elems.join(",")
            );
        }
    }

    // ISO 16739-1:2024 IFC4X3 4D/5D Construction Schedule (IFCTASK, IFCTASKTIME, IFCRELSEQUENCE, IFCLAGTIME)
    if let Some(sched) = schedule {
        let mut task_step_ids: BTreeMap<String, u64> = BTreeMap::new();
        let mut all_task_refs: Vec<String> = Vec::new();
        for act in &sched.activities {
            let tt_id = next_id();
            let is_crit = if act.is_critical { ".T." } else { ".F." };
            let _ = writeln!(
                out,
                "#{tt_id}=IFCTASKTIME('{}_TIME',$,$,.WORKTIME.,'{}','{}','{}','{}','{}','{}','{}','{}','{}',{is_crit},$,$,$,$,$,$);",
                step_str(&act.id),
                format_ifc_duration_days(act.duration_days),
                format_ifc_day(act.early_start),
                format_ifc_day(act.early_finish),
                format_ifc_day(act.early_start),
                format_ifc_day(act.early_finish),
                format_ifc_day(act.late_start),
                format_ifc_day(act.late_finish),
                format_ifc_duration_days(act.free_float),
                format_ifc_duration_days(act.total_float),
            );
            let task_id = next_id();
            let is_mile = if act.is_milestone { ".T." } else { ".F." };
            let _ = writeln!(
                out,
                "#{task_id}=IFCTASK('{}',#{owner},'{}','{}',$,'{}',$,'NOTSTARTED',$,{is_mile},$,#{tt_id},.CONSTRUCTION.);",
                ifc_guid(&format!("task:{}", act.id)),
                step_str(&act.name),
                step_str(&act.csi_code),
                step_str(&act.id),
            );
            task_step_ids.insert(act.id.clone(), task_id);
            all_task_refs.push(format!("#{task_id}"));
        }
        if !all_task_refs.is_empty() {
            let decl_id = next_id();
            let _ = writeln!(
                out,
                "#{decl_id}=IFCRELDECLARES('{}',#{owner},'4D_Schedule',$,#{proj},({}));",
                ifc_guid("rel_declares:schedule4d"),
                all_task_refs.join(",")
            );
        }
        for (idx, dep) in sched.dependencies.iter().enumerate() {
            let (Some(&pred_id), Some(&succ_id)) = (
                task_step_ids.get(&dep.predecessor),
                task_step_ids.get(&dep.successor),
            ) else {
                continue;
            };
            let lag_ref = if dep.lag_days.abs() > 1e-9 {
                let lag_id = next_id();
                let _ = writeln!(
                    out,
                    "#{lag_id}=IFCLAGTIME($,$,$,IFCDURATION('{}'),.WORKTIME.);",
                    format_ifc_duration_days(dep.lag_days)
                );
                format!("#{lag_id}")
            } else {
                "$".to_string()
            };
            let seq_id = next_id();
            let _ = writeln!(
                out,
                "#{seq_id}=IFCRELSEQUENCE('{}',#{owner},$,$,#{pred_id},#{succ_id},{lag_ref},{},$);",
                ifc_guid(&format!("seq:{idx}:{}:{}", dep.predecessor, dep.successor)),
                dep.dep_type.step_enum(),
            );
        }
        // Emit IFCRELASSIGNSTOPROCESS linking schedule tasks to building spatial container when assigned
        for act in &sched.activities {
            if !act.assigned_element_ids.is_empty()
                && let Some(&task_id) = task_step_ids.get(&act.id)
            {
                let rel_proc = next_id();
                let _ = writeln!(
                    out,
                    "#{rel_proc}=IFCRELASSIGNSTOPROCESS('{}',#{owner},'{}','{}',(#{bldg}),$,#{task_id},$);",
                    ifc_guid(&format!("assign_proc:{}", act.id)),
                    step_str(&act.id),
                    step_str(&act.assigned_element_ids.join(",")),
                );
            }
        }
    }

    let _ = writeln!(out, "ENDSEC;");
    let _ = writeln!(out, "END-ISO-10303-21;");
    out
}

/// Imports an ISO 10303-21 IFC4 / IFC4.3 STEP string back into a `BimModel` using the
/// full pure-Rust STEP entity graph, `IfcLocalPlacement` transform chains,
/// `IfcRelContainedInSpatialStructure`, and `IfcRelVoidsElement`/`IfcRelFillsElement`.
pub fn import_ifc4(step: &str) -> BimModel {
    use crate::step::{StepGraph, StepValue};
    use revcraft_bim::{
        Door, Duct, Floor, MepSystem, Pipe, Room, StructuralBeam, StructuralColumn, Window,
    };
    use revcraft_geom::Vec3;

    let graph = StepGraph::parse(step);
    let mut model = BimModel::new("Imported IFC");

    // 1. Project name
    for ent in graph.entities.values() {
        if ent.type_name == "IFCPROJECT"
            && let Some(name) = ent.args.get(2).and_then(StepValue::as_str)
            && !name.is_empty()
        {
            model.project_name = name.to_string();
        }
    }

    // 2. Storeys (Levels) keyed by STEP entity ID
    let mut storey_by_id: BTreeMap<u64, String> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name == "IFCBUILDINGSTOREY" {
            let lname = ent
                .args
                .get(2)
                .and_then(StepValue::as_str)
                .unwrap_or("L1")
                .to_string();
            let elev = ent
                .args
                .get(9)
                .and_then(StepValue::as_f64)
                .unwrap_or_else(|| {
                    ent.args
                        .get(5)
                        .and_then(StepValue::as_ref)
                        .map_or(0.0, |pid| graph.resolve_placement(pid, 0).origin.z)
                });
            let id = model.alloc_id();
            model.levels.insert(
                lname.clone(),
                Level {
                    id,
                    name: lname.clone(),
                    elevation_m: elev,
                },
            );
            storey_by_id.insert(ent.id, lname);
        }
    }

    // 3. Spatial containment map: element STEP id -> level name
    let mut elem_level: BTreeMap<u64, String> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name == "IFCRELCONTAINEDINSPATIALSTRUCTURE"
            && let (Some(list), Some(storey_ref)) = (
                ent.args.get(4).and_then(StepValue::as_list),
                ent.args.get(5).and_then(StepValue::as_ref),
            )
            && let Some(lvl_name) = storey_by_id.get(&storey_ref)
        {
            for item in list {
                if let Some(eid) = item.as_ref() {
                    elem_level.insert(eid, lvl_name.clone());
                }
            }
        }
    }

    // 4. Void/Fill host wall resolution: opening_id -> wall_id, element_id -> opening_id
    let mut opening_to_wall: BTreeMap<u64, u64> = BTreeMap::new();
    let mut elem_to_opening: BTreeMap<u64, u64> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name == "IFCRELVOIDSELEMENT"
            && let (Some(wid), Some(oid)) = (
                ent.args.get(4).and_then(StepValue::as_ref),
                ent.args.get(5).and_then(StepValue::as_ref),
            )
        {
            opening_to_wall.insert(oid, wid);
        } else if ent.type_name == "IFCRELFILLSELEMENT"
            && let (Some(oid), Some(eid)) = (
                ent.args.get(4).and_then(StepValue::as_ref),
                ent.args.get(5).and_then(StepValue::as_ref),
            )
        {
            elem_to_opening.insert(eid, oid);
        }
    }

    let default_level = model
        .levels
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "L1".to_string());

    // 5. Walls (resolve start/end via placement transform + description metadata)
    let mut wall_name_by_step_id: BTreeMap<u64, String> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name == "IFCWALL" || ent.type_name == "IFCWALLSTANDARDCASE" {
            let wname = ent
                .args
                .get(2)
                .and_then(StepValue::as_str)
                .unwrap_or("Wall")
                .to_string();
            let desc = ent.args.get(3).and_then(StepValue::as_str).unwrap_or("");
            let mark = ent
                .args
                .get(7)
                .and_then(StepValue::as_str)
                .unwrap_or(&wname)
                .to_string();
            let len = parse_kv_f64(desc, "len=").unwrap_or(5.0);
            let h = parse_kv_f64(desc, "h=").unwrap_or(3.0);
            let t = parse_kv_f64(desc, "t=").unwrap_or(0.25);
            let asm = parse_kv_str(desc, "type=").unwrap_or_else(|| "Ext_Brick_300".to_string());
            let pl = ent
                .args
                .get(5)
                .and_then(StepValue::as_ref)
                .map_or_else(Default::default, |pid| graph.resolve_placement(pid, 0));
            let start = Vec2::new(pl.origin.x, pl.origin.y);
            let end = Vec2::new(
                pl.origin.x + pl.x_axis.x * len,
                pl.origin.y + pl.x_axis.y * len,
            );
            let level = elem_level
                .get(&ent.id)
                .cloned()
                .unwrap_or_else(|| default_level.clone());
            let id = model.alloc_id();
            wall_name_by_step_id.insert(ent.id, wname.clone());
            model.walls.insert(
                wname.clone(),
                Wall {
                    id,
                    name: wname,
                    mark,
                    level,
                    top_level: None,
                    start,
                    end,
                    curve: revcraft_geom::WallCurve::Line,
                    height_m: h,
                    thickness_m: t,
                    assembly_type: asm,
                    is_curtain: false,
                    structural: false,
                    phase: "New Construction".to_string(),
                    workset: "Architecture".to_string(),
                    params: BTreeMap::new(),
                },
            );
        }
    }

    // 6. Doors, Windows, Floors, Columns, Beams, Ducts, Pipes, Rooms
    for ent in graph.entities.values() {
        let level = elem_level
            .get(&ent.id)
            .cloned()
            .unwrap_or_else(|| default_level.clone());
        match ent.type_name.as_str() {
            "IFCDOOR" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Door")
                    .to_string();
                let family_type = ent
                    .args
                    .get(3)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Single-Flush")
                    .to_string();
                let mark = ent
                    .args
                    .get(7)
                    .and_then(StepValue::as_str)
                    .unwrap_or(&name)
                    .to_string();
                let height_m = ent.args.get(8).and_then(StepValue::as_f64).unwrap_or(2.1);
                let width_m = ent.args.get(9).and_then(StepValue::as_f64).unwrap_or(0.9);
                let host_wall = elem_to_opening
                    .get(&ent.id)
                    .and_then(|oid| opening_to_wall.get(oid))
                    .and_then(|wid| wall_name_by_step_id.get(wid))
                    .cloned()
                    .unwrap_or_default();
                let (offset_m, sill_m) = extract_local_offset(&graph, ent);
                let id = model.alloc_id();
                model.doors.insert(
                    name.clone(),
                    Door {
                        id,
                        name,
                        mark,
                        host_wall,
                        offset_along_wall_m: offset_m,
                        width_m,
                        height_m,
                        sill_m,
                        swing_left: true,
                        fire_rating: String::new(),
                        family_type,
                        phase: "New Construction".to_string(),
                        params: BTreeMap::new(),
                    },
                );
            }
            "IFCWINDOW" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Window")
                    .to_string();
                let family_type = ent
                    .args
                    .get(3)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Fixed")
                    .to_string();
                let mark = ent
                    .args
                    .get(7)
                    .and_then(StepValue::as_str)
                    .unwrap_or(&name)
                    .to_string();
                let height_m = ent.args.get(8).and_then(StepValue::as_f64).unwrap_or(1.5);
                let width_m = ent.args.get(9).and_then(StepValue::as_f64).unwrap_or(1.2);
                let host_wall = elem_to_opening
                    .get(&ent.id)
                    .and_then(|oid| opening_to_wall.get(oid))
                    .and_then(|wid| wall_name_by_step_id.get(wid))
                    .cloned()
                    .unwrap_or_default();
                let (offset_m, sill_m) = extract_local_offset(&graph, ent);
                let id = model.alloc_id();
                model.windows.insert(
                    name.clone(),
                    Window {
                        id,
                        name,
                        mark,
                        host_wall,
                        offset_along_wall_m: offset_m,
                        width_m,
                        height_m,
                        sill_m,
                        u_value: 1.4,
                        family_type,
                        phase: "New Construction".to_string(),
                        params: BTreeMap::new(),
                    },
                );
            }
            "IFCSLAB" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Slab")
                    .to_string();
                let desc = ent.args.get(3).and_then(StepValue::as_str).unwrap_or("");
                let area = parse_kv_f64(desc, "area=").unwrap_or(16.0).max(0.1);
                let t = parse_kv_f64(desc, "t=").unwrap_or(0.2);
                let side = area.sqrt();
                let id = model.alloc_id();
                model.floors.insert(
                    name.clone(),
                    Floor {
                        id,
                        name,
                        level,
                        boundary: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(side, 0.0),
                            Vec2::new(side, side),
                            Vec2::new(0.0, side),
                        ],
                        thickness_m: t,
                        assembly_type: "Floor_Concrete_200".to_string(),
                        structural: true,
                        phase: "New Construction".to_string(),
                    },
                );
            }
            "IFCCOLUMN" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Col")
                    .to_string();
                let mat = ent
                    .args
                    .get(3)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Concrete")
                    .to_string();
                let mark = ent
                    .args
                    .get(7)
                    .and_then(StepValue::as_str)
                    .unwrap_or(&name)
                    .to_string();
                let id = model.alloc_id();
                model.columns.insert(
                    name.clone(),
                    StructuralColumn {
                        id,
                        name,
                        mark,
                        base_level: level,
                        top_level: None,
                        position: Vec2::ZERO,
                        width_m: 0.4,
                        depth_m: 0.4,
                        height_m: 3.5,
                        circular: false,
                        material: mat,
                        phase: "New Construction".to_string(),
                    },
                );
            }
            "IFCBEAM" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Beam")
                    .to_string();
                let prof = ent
                    .args
                    .get(3)
                    .and_then(StepValue::as_str)
                    .unwrap_or("W18x50")
                    .to_string();
                let mark = ent
                    .args
                    .get(7)
                    .and_then(StepValue::as_str)
                    .unwrap_or(&name)
                    .to_string();
                let id = model.alloc_id();
                model.beams.insert(
                    name.clone(),
                    StructuralBeam {
                        id,
                        name,
                        mark,
                        level,
                        start: Vec3::ZERO,
                        end: Vec3::new(6.0, 0.0, 0.0),
                        width_m: 0.2,
                        depth_m: 0.45,
                        profile: prof,
                        material: "Steel".to_string(),
                        phase: "New Construction".to_string(),
                    },
                );
            }
            "IFCDUCTSEGMENT" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Duct")
                    .to_string();
                let id = model.alloc_id();
                model.ducts.insert(
                    name.clone(),
                    Duct {
                        id,
                        name,
                        level,
                        system: MepSystem::SupplyAir,
                        start: Vec3::new(0.0, 0.0, 3.0),
                        end: Vec3::new(4.0, 0.0, 3.0),
                        width_m: 0.4,
                        height_m: 0.3,
                        airflow_lps: 250.0,
                        phase: "New Construction".to_string(),
                    },
                );
            }
            "IFCPIPESEGMENT" => {
                let name = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("Pipe")
                    .to_string();
                let id = model.alloc_id();
                model.pipes.insert(
                    name.clone(),
                    Pipe {
                        id,
                        name,
                        level,
                        system: MepSystem::DomesticColdWater,
                        start: Vec3::new(0.0, 0.0, 2.8),
                        end: Vec3::new(4.0, 0.0, 2.8),
                        diameter_m: 0.05,
                        flow_lps: 2.0,
                        phase: "New Construction".to_string(),
                    },
                );
            }
            "IFCSPACE" => {
                let number = ent
                    .args
                    .get(2)
                    .and_then(StepValue::as_str)
                    .unwrap_or("101")
                    .to_string();
                let desc = ent.args.get(3).and_then(StepValue::as_str).unwrap_or("");
                let name = ent
                    .args
                    .get(7)
                    .and_then(StepValue::as_str)
                    .unwrap_or(&number)
                    .to_string();
                let area = parse_kv_f64(desc, "area=").unwrap_or(16.0).max(0.1);
                let side = area.sqrt();
                let id = model.alloc_id();
                model.rooms.insert(
                    name.clone(),
                    Room {
                        id,
                        name,
                        number,
                        level,
                        department: "General".to_string(),
                        boundary: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(side, 0.0),
                            Vec2::new(side, side),
                            Vec2::new(0.0, side),
                        ],
                        height_m: 3.0,
                        phase: "New Construction".to_string(),
                    },
                );
            }
            _ => {}
        }
    }

    // 4. ISO 16739-1:2024 Georeferencing (IFCPROJECTEDCRS + IFCMAPCONVERSION)
    for ent in graph.entities.values() {
        if ent.type_name == "IFCMAPCONVERSION" {
            let mut mc = revcraft_bim::MapConversion {
                crs_name: String::new(),
                geodetic_datum: String::new(),
                vertical_datum: String::new(),
                map_projection: String::new(),
                map_zone: String::new(),
                eastings: 0.0,
                northings: 0.0,
                orthogonal_height: 0.0,
                x_axis_abscissa: 1.0,
                x_axis_ordinate: 0.0,
                scale: 1.0,
            };
            if let Some(crs_id) = ent.args.get(1).and_then(StepValue::as_ref)
                && let Some(crs) = graph.entities.get(&crs_id)
            {
                if let Some(s) = crs.args.first().and_then(StepValue::as_str) {
                    mc.crs_name = s.to_string();
                }
                if let Some(s) = crs.args.get(2).and_then(StepValue::as_str) {
                    mc.geodetic_datum = s.to_string();
                }
                if let Some(s) = crs.args.get(3).and_then(StepValue::as_str) {
                    mc.vertical_datum = s.to_string();
                }
                if let Some(s) = crs.args.get(4).and_then(StepValue::as_str) {
                    mc.map_projection = s.to_string();
                }
                if let Some(s) = crs.args.get(5).and_then(StepValue::as_str) {
                    mc.map_zone = s.to_string();
                }
            }
            if let Some(v) = ent.args.get(2).and_then(StepValue::as_f64) {
                mc.eastings = v;
            }
            if let Some(v) = ent.args.get(3).and_then(StepValue::as_f64) {
                mc.northings = v;
            }
            if let Some(v) = ent.args.get(4).and_then(StepValue::as_f64) {
                mc.orthogonal_height = v;
            }
            if let Some(v) = ent.args.get(5).and_then(StepValue::as_f64) {
                mc.x_axis_abscissa = v;
            }
            if let Some(v) = ent.args.get(6).and_then(StepValue::as_f64) {
                mc.x_axis_ordinate = v;
            }
            if let Some(v) = ent.args.get(7).and_then(StepValue::as_f64) {
                mc.scale = v;
            }
            model.map_conversion = Some(mc);
            break;
        }
    }

    // 5. ISO 16739-1:2024 Alignments via IFCRELNESTS
    let mut nested_children: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name == "IFCRELNESTS"
            && let Some(parent_id) = ent.args.get(4).and_then(StepValue::as_ref)
            && let Some(list) = ent.args.get(5).and_then(StepValue::as_list)
        {
            let kids: Vec<u64> = list.iter().filter_map(StepValue::as_ref).collect();
            nested_children.entry(parent_id).or_default().extend(kids);
        }
    }

    let mut curve_to_align_name: BTreeMap<u64, String> = BTreeMap::new();
    for ent in graph.entities.values() {
        if ent.type_name != "IFCALIGNMENT" {
            continue;
        }
        let align_name = ent
            .args
            .get(2)
            .and_then(StepValue::as_str)
            .unwrap_or("Alignment")
            .to_string();
        if let Some(pds_id) = ent.args.get(6).and_then(StepValue::as_ref)
            && let Some(pds) = graph.entities.get(&pds_id)
            && let Some(reps) = pds.args.get(2).and_then(StepValue::as_list)
        {
            for rep_val in reps {
                if let Some(sr_id) = rep_val.as_ref()
                    && let Some(sr) = graph.entities.get(&sr_id)
                    && let Some(items) = sr.args.get(3).and_then(StepValue::as_list)
                {
                    for item_val in items {
                        if let Some(curve_id) = item_val.as_ref() {
                            curve_to_align_name.insert(curve_id, align_name.clone());
                        }
                    }
                }
            }
        }
    }

    for (&eid, ent) in &graph.entities {
        if ent.type_name != "IFCALIGNMENT" {
            continue;
        }
        let name = ent
            .args
            .get(2)
            .and_then(StepValue::as_str)
            .unwrap_or("Alignment")
            .to_string();
        let mut horizontal = Vec::new();
        let mut vertical = Vec::new();
        if let Some(layouts) = nested_children.get(&eid) {
            for &lid in layouts {
                let Some(layout_ent) = graph.entities.get(&lid) else {
                    continue;
                };
                let Some(seg_ids) = nested_children.get(&lid) else {
                    continue;
                };
                for &sid in seg_ids {
                    let Some(seg_ent) = graph.entities.get(&sid) else {
                        continue;
                    };
                    let Some(param_id) = seg_ent.args.get(7).and_then(StepValue::as_ref) else {
                        continue;
                    };
                    let Some(param_ent) = graph.entities.get(&param_id) else {
                        continue;
                    };
                    if layout_ent.type_name == "IFCALIGNMENTHORIZONTAL"
                        && param_ent.type_name == "IFCALIGNMENTHORIZONTALSEGMENT"
                    {
                        let len = param_ent
                            .args
                            .get(6)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        if len <= 1e-9 {
                            continue; // Skip mandatory zero-length terminating segment
                        }
                        let mut start_pt = Vec2::new(0.0, 0.0);
                        if let Some(pt_id) = param_ent.args.get(2).and_then(StepValue::as_ref)
                            && let Some(pt_ent) = graph.entities.get(&pt_id)
                            && let Some(coords) = pt_ent.args.first().and_then(StepValue::as_list)
                        {
                            start_pt = Vec2::new(
                                coords.first().and_then(StepValue::as_f64).unwrap_or(0.0),
                                coords.get(1).and_then(StepValue::as_f64).unwrap_or(0.0),
                            );
                        }
                        let dir = param_ent
                            .args
                            .get(3)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let r0 = param_ent
                            .args
                            .get(4)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let r1 = param_ent
                            .args
                            .get(5)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let kind = param_ent
                            .args
                            .get(8)
                            .and_then(|v| match v {
                                StepValue::Enum(e) => {
                                    Some(revcraft_bim::HorizontalSegmentKind::parse_step(e))
                                }
                                _ => None,
                            })
                            .unwrap_or(revcraft_bim::HorizontalSegmentKind::Line);
                        horizontal.push(revcraft_bim::HorizontalAlignmentSegment {
                            start_point: start_pt,
                            start_direction_rad: dir,
                            start_radius_m: r0,
                            end_radius_m: r1,
                            length_m: len,
                            kind,
                        });
                    } else if layout_ent.type_name == "IFCALIGNMENTVERTICAL"
                        && param_ent.type_name == "IFCALIGNMENTVERTICALSEGMENT"
                    {
                        let hlen = param_ent
                            .args
                            .get(3)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        if hlen <= 1e-9 {
                            continue; // Skip mandatory zero-length terminating segment
                        }
                        let s_dist = param_ent
                            .args
                            .get(2)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let s_ht = param_ent
                            .args
                            .get(4)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let g0 = param_ent
                            .args
                            .get(5)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(0.0);
                        let g1 = param_ent
                            .args
                            .get(6)
                            .and_then(StepValue::as_f64)
                            .unwrap_or(g0);
                        let rad = param_ent.args.get(7).and_then(StepValue::as_f64);
                        let kind = param_ent
                            .args
                            .get(8)
                            .and_then(|v| match v {
                                StepValue::Enum(e) => {
                                    Some(revcraft_bim::VerticalSegmentKind::parse_step(e))
                                }
                                _ => None,
                            })
                            .unwrap_or(revcraft_bim::VerticalSegmentKind::ConstantGradient);
                        vertical.push(revcraft_bim::VerticalAlignmentSegment {
                            start_dist_along_m: s_dist,
                            horizontal_length_m: hlen,
                            start_height_m: s_ht,
                            start_gradient: g0,
                            end_gradient: g1,
                            radius_m: rad,
                            kind,
                        });
                    }
                }
            }
        }
        let id = model.alloc_id();
        model.alignments.insert(
            name.clone(),
            revcraft_bim::Alignment {
                id,
                name,
                horizontal,
                vertical,
            },
        );
    }

    // 6. ISO 16739-1:2024 14-slot IFCREINFORCINGBAR + IFCLINEARPLACEMENT
    for (&eid, ent) in &graph.entities {
        if ent.type_name != "IFCREINFORCINGBAR" {
            continue;
        }
        let name = ent
            .args
            .get(2)
            .and_then(StepValue::as_str)
            .unwrap_or("Bar")
            .to_string();
        let level = elem_level
            .get(&eid)
            .cloned()
            .unwrap_or_else(|| default_level.clone());
        let tag = ent
            .args
            .get(7)
            .and_then(StepValue::as_str)
            .unwrap_or("")
            .to_string();
        let steel_grade = ent
            .args
            .get(8)
            .and_then(StepValue::as_str)
            .unwrap_or("B500B")
            .to_string();
        let nominal_diameter_mm = ent.args.get(9).and_then(StepValue::as_f64).unwrap_or(16.0);
        let cross_section_area_mm2 = ent
            .args
            .get(10)
            .and_then(StepValue::as_f64)
            .unwrap_or(201.06);
        let bar_length_mm = ent
            .args
            .get(11)
            .and_then(StepValue::as_f64)
            .unwrap_or(3000.0);
        let predefined_type = ent
            .args
            .get(12)
            .and_then(|v| match v {
                StepValue::Enum(e) => Some(e.trim_matches('.').to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "MAIN".to_string());
        let bar_surface = ent
            .args
            .get(13)
            .and_then(|v| match v {
                StepValue::Enum(e) => Some(e.trim_matches('.').to_string()),
                _ => None,
            })
            .unwrap_or_else(|| "TEXTURED".to_string());

        let linear_placement = ent
            .args
            .get(5)
            .and_then(StepValue::as_ref)
            .and_then(|pl_id| graph.entities.get(&pl_id))
            .filter(|pl| pl.type_name == "IFCLINEARPLACEMENT")
            .and_then(|pl| pl.args.get(1).and_then(StepValue::as_ref))
            .and_then(|ax_id| graph.entities.get(&ax_id))
            .and_then(|ax| ax.args.first().and_then(StepValue::as_ref))
            .and_then(|pde_id| graph.entities.get(&pde_id))
            .filter(|pde| pde.type_name == "IFCPOINTBYDISTANCEEXPRESSION")
            .map(|pde| {
                let dist = match pde.args.first() {
                    Some(StepValue::Typed(_, inner)) => inner.as_f64().unwrap_or(0.0),
                    Some(other) => other.as_f64().unwrap_or(0.0),
                    None => 0.0,
                };
                let lat = pde.args.get(1).and_then(StepValue::as_f64).unwrap_or(0.0);
                let vert = pde.args.get(2).and_then(StepValue::as_f64).unwrap_or(0.0);
                let long = pde.args.get(3).and_then(StepValue::as_f64).unwrap_or(0.0);
                let align_name = pde
                    .args
                    .get(4)
                    .and_then(StepValue::as_ref)
                    .and_then(|cid| curve_to_align_name.get(&cid))
                    .cloned()
                    .unwrap_or_default();
                revcraft_bim::LinearPlacement {
                    alignment_name: align_name,
                    distance_along_m: dist,
                    offset_lateral_m: lat,
                    offset_vertical_m: vert,
                    offset_longitudinal_m: long,
                }
            });

        let id = model.alloc_id();
        model.rebars.insert(
            name.clone(),
            revcraft_bim::ReinforcingBar {
                id,
                name,
                level,
                tag,
                steel_grade,
                nominal_diameter_mm,
                cross_section_area_mm2,
                bar_length_mm,
                predefined_type,
                bar_surface,
                linear_placement,
            },
        );
    }

    model
}

fn extract_local_offset(
    graph: &crate::step::StepGraph,
    ent: &crate::step::StepEntity,
) -> (f64, f64) {
    use crate::step::StepValue;
    let read_pl = |pl_id: u64| -> Option<(f64, f64, Option<u64>)> {
        let pl_ent = graph.entities.get(&pl_id)?;
        let parent = pl_ent.args.first().and_then(StepValue::as_ref);
        let ax_id = pl_ent.args.get(1).and_then(StepValue::as_ref)?;
        let ax_ent = graph.entities.get(&ax_id)?;
        let pt_id = ax_ent.args.first().and_then(StepValue::as_ref)?;
        let pt_ent = graph.entities.get(&pt_id)?;
        let coords = pt_ent.args.first().and_then(StepValue::as_list)?;
        let off = coords.first().and_then(StepValue::as_f64).unwrap_or(0.0);
        let sill = coords.get(2).and_then(StepValue::as_f64).unwrap_or(0.0);
        Some((off, sill, parent))
    };
    let Some(pl_id) = ent.args.get(5).and_then(StepValue::as_ref) else {
        return (0.0, 0.0);
    };
    let Some((off, sill, parent)) = read_pl(pl_id) else {
        return (0.0, 0.0);
    };
    if off.abs() < 1e-9
        && sill.abs() < 1e-9
        && let Some(parent_id) = parent
        && let Some((p_off, p_sill, _)) = read_pl(parent_id)
    {
        return (p_off, p_sill);
    }
    (off, sill)
}

fn parse_kv_str(desc: &str, prefix: &str) -> Option<String> {
    let start = desc.find(prefix)? + prefix.len();
    let end = desc[start..].find(';').map_or(desc.len(), |i| start + i);
    let s = desc[start..end].trim();
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn parse_kv_f64(desc: &str, prefix: &str) -> Option<f64> {
    let start = desc.find(prefix)? + prefix.len();
    let end = desc[start..].find(';').map_or(desc.len(), |i| start + i);
    desc[start..end].parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use revcraft_bim::{
        Alignment, HorizontalAlignmentSegment, HorizontalSegmentKind, LinearPlacement,
        MapConversion, ReinforcingBar, VerticalAlignmentSegment, VerticalSegmentKind,
    };

    #[test]
    fn ifc4x3_alignment_map_conversion_and_rebar_round_trip_with_fresnel_clothoid() {
        let mut model = BimModel::new("Highway Viaduct 4X3");
        let l1_id = model.alloc_id();
        model.levels.insert(
            "L1".into(),
            Level {
                id: l1_id,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        model.map_conversion = Some(MapConversion {
            crs_name: "EPSG:32618".into(),
            geodetic_datum: "WGS84".into(),
            vertical_datum: "NAVD88".into(),
            map_projection: "UTM".into(),
            map_zone: "18N".into(),
            eastings: 583_960.25,
            northings: 4_507_523.75,
            orthogonal_height: 12.5,
            x_axis_abscissa: 0.999_847_7,
            x_axis_ordinate: 0.017_452_4,
            scale: 0.999_6,
        });

        let align_id = model.alloc_id();
        model.alignments.insert(
            "Centerline_A".into(),
            Alignment {
                id: align_id,
                name: "Centerline_A".into(),
                horizontal: vec![
                    HorizontalAlignmentSegment {
                        start_point: Vec2::new(0.0, 0.0),
                        start_direction_rad: 0.0,
                        start_radius_m: 0.0,
                        end_radius_m: 0.0,
                        length_m: 100.0,
                        kind: HorizontalSegmentKind::Line,
                    },
                    HorizontalAlignmentSegment {
                        start_point: Vec2::new(100.0, 0.0),
                        start_direction_rad: 0.0,
                        start_radius_m: 0.0,
                        end_radius_m: 200.0,
                        length_m: 60.0,
                        kind: HorizontalSegmentKind::Clothoid,
                    },
                ],
                vertical: vec![
                    VerticalAlignmentSegment {
                        start_dist_along_m: 0.0,
                        horizontal_length_m: 100.0,
                        start_height_m: 10.0,
                        start_gradient: 0.02,
                        end_gradient: 0.02,
                        radius_m: None,
                        kind: VerticalSegmentKind::ConstantGradient,
                    },
                    VerticalAlignmentSegment {
                        start_dist_along_m: 100.0,
                        horizontal_length_m: 60.0,
                        start_height_m: 12.0,
                        start_gradient: 0.02,
                        end_gradient: -0.01,
                        radius_m: Some(-2000.0),
                        kind: VerticalSegmentKind::ParabolicArc,
                    },
                ],
            },
        );

        let bar_id = model.alloc_id();
        model.rebars.insert(
            "Pier1_Main_T25".into(),
            ReinforcingBar {
                id: bar_id,
                name: "Pier1_Main_T25".into(),
                level: "L1".into(),
                tag: "RB-01".into(),
                steel_grade: "B500B".into(),
                nominal_diameter_mm: 25.0,
                cross_section_area_mm2: 490.874,
                bar_length_mm: 6000.0,
                predefined_type: "MAIN".into(),
                bar_surface: "TEXTURED".into(),
                linear_placement: Some(LinearPlacement {
                    alignment_name: "Centerline_A".into(),
                    distance_along_m: 130.0,
                    offset_lateral_m: 1.25,
                    offset_vertical_m: -0.45,
                    offset_longitudinal_m: 0.0,
                }),
            },
        );

        let step = export_ifc4(&model);
        assert!(step.contains("FILE_SCHEMA(('IFC4X3_ADD2'));"));
        assert!(step.contains("IFCPROJECTEDCRS("));
        assert!(step.contains("IFCMAPCONVERSION("));
        assert!(step.contains("IFCALIGNMENT("));
        assert!(step.contains("IFCALIGNMENTHORIZONTALSEGMENT("));
        assert!(step.contains(".CLOTHOID."));
        assert!(step.contains("IFCALIGNMENTVERTICALSEGMENT("));
        assert!(step.contains(".PARABOLICARC."));
        assert!(step.contains("IFCLINEARPLACEMENT("));
        assert!(step.contains("IFCPOINTBYDISTANCEEXPRESSION(IFCLENGTHMEASURE(130.000000)"));
        assert!(step.contains("IFCREINFORCINGBAR("));

        let imported = import_ifc4(&step);
        let mc = imported
            .map_conversion
            .as_ref()
            .unwrap_or_else(|| unreachable!("MapConversion must round-trip"));
        assert_eq!(mc.crs_name, "EPSG:32618");
        assert!((mc.eastings - 583_960.25).abs() < 1e-3);
        assert!((mc.northings - 4_507_523.75).abs() < 1e-3);

        let al = imported
            .alignments
            .get("Centerline_A")
            .unwrap_or_else(|| unreachable!("Alignment must round-trip"));
        assert_eq!(al.horizontal.len(), 2);
        assert_eq!(al.horizontal[1].kind, HorizontalSegmentKind::Clothoid);
        assert_eq!(al.vertical.len(), 2);
        assert_eq!(al.vertical[1].kind, VerticalSegmentKind::ParabolicArc);

        // Verify clothoid Fresnel evaluation at end of s=60m spiral (R=200m, L=60m -> theta = L/(2R) = 0.15 rad)
        let (pos, tan) = al
            .evaluate_station(160.0)
            .unwrap_or_else(|| unreachable!("station 160m must evaluate"));
        // Exact clothoid: x ≈ L*(1 - theta^2/10) = 60*(1 - 0.00225) = 59.865 -> X ≈ 159.865
        // y ≈ L*(theta/3) = 60*0.05 = 3.00 -> Y ≈ 2.997
        assert!((pos.x - 159.865).abs() < 0.05, "X={}", pos.x);
        assert!((pos.y - 2.997).abs() < 0.05, "Y={}", pos.y);
        // Parabolic vertical at s=160 (ds=60): z = 12 + 0.02*60 + 0.5*(-0.03/60)*3600 = 12.30 m
        assert!((pos.z - 12.30).abs() < 1e-3, "Z={}", pos.z);
        assert!((tan.x * tan.x + tan.y * tan.y + tan.z * tan.z - 1.0).abs() < 1e-9);

        let bar = imported
            .rebars
            .get("Pier1_Main_T25")
            .unwrap_or_else(|| unreachable!("IFCREINFORCINGBAR must round-trip"));
        assert_eq!(bar.tag, "RB-01");
        assert_eq!(bar.steel_grade, "B500B");
        assert!((bar.nominal_diameter_mm - 25.0).abs() < 1e-3);
        assert_eq!(bar.predefined_type, "MAIN");
        assert_eq!(bar.bar_surface, "TEXTURED");
        let lp = bar
            .linear_placement
            .as_ref()
            .unwrap_or_else(|| unreachable!("IFCLINEARPLACEMENT must round-trip"));
        assert_eq!(lp.alignment_name, "Centerline_A");
        assert!((lp.distance_along_m - 130.0).abs() < 1e-4);
        assert!((lp.offset_lateral_m - 1.25).abs() < 1e-4);
    }

    #[test]
    fn ifc4x3_curve_segments_use_local_parent_curves_signed_arcs_and_empty_horizontal_guard() {
        use revcraft_bim::{
            Alignment, HorizontalAlignmentSegment, HorizontalSegmentKind, VerticalAlignmentSegment,
            VerticalSegmentKind,
        };
        use revcraft_geom::Vec2;

        let mut model = BimModel::new("LocalCurveTest");
        let mixed_id = model.alloc_id();
        model.alignments.insert(
            "Mixed_Curves".into(),
            Alignment {
                id: mixed_id,
                name: "Mixed_Curves".into(),
                horizontal: vec![
                    // CW circular arc (R = -150 m, L = 40 m -> local center (0, -150), RefDir (0, 1), SegmentLength -40)
                    HorizontalAlignmentSegment {
                        start_point: Vec2::new(10.0, 20.0),
                        start_direction_rad: 0.25,
                        start_radius_m: -150.0,
                        end_radius_m: -150.0,
                        length_m: 40.0,
                        kind: HorizontalSegmentKind::CircularArc,
                    },
                    // Exit clothoid with non-zero k0 = 1/200, k1 = 0, L = 50 -> c_rate = -1e-4, A = -100, s0 = -50
                    HorizontalAlignmentSegment {
                        start_point: Vec2::new(50.0, 20.0),
                        start_direction_rad: 0.0,
                        start_radius_m: 200.0,
                        end_radius_m: 0.0,
                        length_m: 50.0,
                        kind: HorizontalSegmentKind::Clothoid,
                    },
                    // Degenerate clothoid (k0 == k1 == 1/300 -> must emit IFCCIRCLE, not bogus IFCCLOTHOID)
                    HorizontalAlignmentSegment {
                        start_point: Vec2::new(100.0, 20.0),
                        start_direction_rad: 0.0,
                        start_radius_m: 300.0,
                        end_radius_m: 300.0,
                        length_m: 30.0,
                        kind: HorizontalSegmentKind::Clothoid,
                    },
                ],
                vertical: vec![],
            },
        );
        // Empty-horizontal (vertical-only) alignment must emit $ Representation and zero IFCCOMPOSITECURVE for it
        let vert_id = model.alloc_id();
        model.alignments.insert(
            "Vertical_Only".into(),
            Alignment {
                id: vert_id,
                name: "Vertical_Only".into(),
                horizontal: vec![],
                vertical: vec![VerticalAlignmentSegment {
                    start_dist_along_m: 0.0,
                    horizontal_length_m: 50.0,
                    start_height_m: 5.0,
                    start_gradient: 0.01,
                    end_gradient: 0.01,
                    radius_m: None,
                    kind: VerticalSegmentKind::ConstantGradient,
                }],
            },
        );

        let step = export_ifc4(&model);
        // CW circular arc: local center (0., -150.000000), RefDir (0., 1.0), signed SegmentLength -40.000000
        assert!(step.contains("IFCCARTESIANPOINT((0.,-150.000000));"));
        assert!(step.contains("IFCDIRECTION((0.,1.0));"));
        assert!(step.contains("IFCLENGTHMEASURE(-40.000000)"));
        // Exit clothoid with k0 = 1/200, k1 = 0, L = 50 -> A = -100, s0 = -50.000000
        assert!(step.contains("IFCCLOTHOID(#"));
        assert!(step.contains(",-100.000000);"));
        assert!(step.contains("IFCLENGTHMEASURE(-50.000000),IFCLENGTHMEASURE(50.000000)"));
        // Degenerate constant-curvature clothoid emits IFCCIRCLE at local center (0., 300.000000)
        assert!(step.contains("IFCCARTESIANPOINT((0.,300.000000));"));
        assert!(step.contains("IFCDIRECTION((0.,-1.0));"));
        // Vertical_Only alignment has $ for Representation (no dangling pds_id)
        let v_only_line = step
            .lines()
            .find(|l| l.contains("IFCALIGNMENT(") && l.contains("'Vertical_Only'"))
            .unwrap_or("");
        assert!(
            v_only_line.ends_with(",$,.NOTDEFINED.);"),
            "Vertical_Only must have $ Representation, got: {v_only_line}"
        );
        // Only 1 IFCCOMPOSITECURVE emitted (for Mixed_Curves, not Vertical_Only)
        assert_eq!(step.matches("IFCCOMPOSITECURVE(").count(), 1);
    }

    #[test]
    fn ifc4x3_schedule4d_emits_valid_task_sequence_and_lag_entities() {
        use revcraft_bim::schedule4d::synthesize_schedule_from_model;
        use revcraft_geom::WallCurve;

        let mut model = BimModel::new("Schedule4DTest");
        let lvl_id = model.alloc_id();
        model.levels.insert(
            "L1".into(),
            Level {
                id: lvl_id,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        let wall_id = model.alloc_id();
        model.walls.insert(
            "W1".into(),
            Wall {
                id: wall_id,
                name: "W1".into(),
                mark: "W1".into(),
                level: "L1".into(),
                top_level: None,
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(6.0, 0.0),
                curve: WallCurve::Line,
                height_m: 3.0,
                thickness_m: 0.25,
                assembly_type: "Basic Wall".into(),
                is_curtain: false,
                structural: false,
                phase: "New Construction".into(),
                workset: "Architecture".into(),
                params: BTreeMap::new(),
            },
        );
        let sched = synthesize_schedule_from_model(&model, 1.0)
            .unwrap_or_else(|e| unreachable!("schedule synthesis must succeed: {e}"));
        let step = export_ifc4_with_schedule(&model, Some(&sched));
        assert!(step.contains("IFCTASK("));
        assert!(step.contains("IFCTASKTIME("));
        assert!(step.contains("IFCRELSEQUENCE("));
        assert!(step.contains("IFCRELDECLARES("));
        assert!(step.contains("IFCRELASSIGNSTOPROCESS("));
        assert!(step.contains(".CONSTRUCTION.);"));
        assert!(step.contains(".FINISH_START."));
    }

    #[test]
    fn ifc4x3_swept_solid_roundtrip_emits_body_representations_for_all_elements() {
        use revcraft_bim::{
            Door, Duct, Floor, Foundation, MepSystem, Pipe, Roof, Room, StructuralBeam,
            StructuralColumn, Window,
        };
        use revcraft_geom::{Vec3, WallCurve};

        let mut model = BimModel::new("SweptSolid\nRoundTrip");
        let l1 = model.alloc_id();
        model.levels.insert(
            "L1".into(),
            Level {
                id: l1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        let wid = model.alloc_id();
        model.walls.insert(
            "W1".into(),
            Wall {
                id: wid,
                name: "W1".into(),
                mark: "W1".into(),
                level: "L1".into(),
                top_level: None,
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(6.0, 0.0),
                curve: WallCurve::Line,
                height_m: 3.2,
                thickness_m: 0.30,
                assembly_type: "Ext_Brick_300".into(),
                is_curtain: false,
                structural: true,
                phase: "New Construction".into(),
                workset: "Architecture".into(),
                params: BTreeMap::new(),
            },
        );
        let did = model.alloc_id();
        model.doors.insert(
            "D1".into(),
            Door {
                id: did,
                name: "D1".into(),
                mark: "D1".into(),
                host_wall: "W1".into(),
                offset_along_wall_m: 1.0,
                width_m: 1.0,
                height_m: 2.1,
                sill_m: 0.0,
                swing_left: true,
                fire_rating: "1HR".into(),
                family_type: "Single".into(),
                phase: "New Construction".into(),
                params: BTreeMap::new(),
            },
        );
        let win_id = model.alloc_id();
        model.windows.insert(
            "Win1".into(),
            Window {
                id: win_id,
                name: "Win1".into(),
                mark: "Win1".into(),
                host_wall: "W1".into(),
                offset_along_wall_m: 3.5,
                width_m: 1.5,
                height_m: 1.2,
                sill_m: 0.9,
                u_value: 1.4,
                family_type: "Fixed".into(),
                phase: "New Construction".into(),
                params: BTreeMap::new(),
            },
        );
        let fl_id = model.alloc_id();
        model.floors.insert(
            "F1".into(),
            Floor {
                id: fl_id,
                name: "F1".into(),
                level: "L1".into(),
                boundary: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(6.0, 0.0),
                    Vec2::new(6.0, 4.0),
                    Vec2::new(0.0, 4.0),
                ],
                thickness_m: 0.25,
                assembly_type: "Slab".into(),
                structural: true,
                phase: "New Construction".into(),
            },
        );
        let rf_id = model.alloc_id();
        model.roofs.insert(
            "R1".into(),
            Roof {
                id: rf_id,
                name: "R1".into(),
                level: "L1".into(),
                boundary: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(6.0, 0.0),
                    Vec2::new(6.0, 4.0),
                    Vec2::new(0.0, 4.0),
                ],
                thickness_m: 0.30,
                slope_deg: 0.0,
                overhang_m: 0.0,
                assembly_type: "Roof".into(),
                phase: "New Construction".into(),
            },
        );
        let col_id = model.alloc_id();
        model.columns.insert(
            "C1".into(),
            StructuralColumn {
                id: col_id,
                name: "C1".into(),
                mark: "C1".into(),
                base_level: "L1".into(),
                top_level: None,
                position: Vec2::new(0.0, 0.0),
                width_m: 0.4,
                depth_m: 0.4,
                height_m: 3.2,
                circular: false,
                material: "Concrete".into(),
                phase: "New Construction".into(),
            },
        );
        let bm_id = model.alloc_id();
        model.beams.insert(
            "B1".into(),
            StructuralBeam {
                id: bm_id,
                name: "B1".into(),
                mark: "B1".into(),
                level: "L1".into(),
                start: Vec3::new(0.0, 0.0, 3.2),
                end: Vec3::new(6.0, 0.0, 3.2),
                width_m: 0.25,
                depth_m: 0.40,
                profile: "W18x40".into(),
                material: "Steel".into(),
                phase: "New Construction".into(),
            },
        );
        let ftg_id = model.alloc_id();
        model.foundations.insert(
            "Ftg1".into(),
            Foundation {
                id: ftg_id,
                name: "Ftg1".into(),
                level: "L1".into(),
                position: Vec2::new(0.0, 0.0),
                width_m: 1.5,
                length_m: 1.5,
                depth_m: 0.5,
                material: "Concrete".into(),
                phase: "New Construction".into(),
            },
        );
        let duct_id = model.alloc_id();
        model.ducts.insert(
            "Duct1".into(),
            Duct {
                id: duct_id,
                name: "Duct1".into(),
                level: "L1".into(),
                system: MepSystem::SupplyAir,
                start: Vec3::new(0.5, 2.0, 2.5),
                end: Vec3::new(5.5, 2.0, 2.5),
                width_m: 0.4,
                height_m: 0.3,
                airflow_lps: 250.0,
                phase: "New Construction".into(),
            },
        );
        let pipe_id = model.alloc_id();
        model.pipes.insert(
            "Pipe1".into(),
            Pipe {
                id: pipe_id,
                name: "Pipe1".into(),
                level: "L1".into(),
                system: MepSystem::DomesticColdWater,
                start: Vec3::new(0.5, 3.0, 2.4),
                end: Vec3::new(5.5, 3.0, 2.4),
                diameter_m: 0.1,
                flow_lps: 4.0,
                phase: "New Construction".into(),
            },
        );
        let rm_id = model.alloc_id();
        model.rooms.insert(
            "Rm1".into(),
            Room {
                id: rm_id,
                name: "Lobby".into(),
                number: "101".into(),
                level: "L1".into(),
                department: "Public".into(),
                boundary: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(6.0, 0.0),
                    Vec2::new(6.0, 4.0),
                    Vec2::new(0.0, 4.0),
                ],
                height_m: 3.0,
                phase: "New Construction".into(),
            },
        );

        let step = export_ifc4(&model);
        // Project name newline must be sanitized in STEP header/data
        assert!(step.contains("'SweptSolid RoundTrip'"));
        // Every element category has an IFCEXTRUDEDAREASOLID + SweptSolid + IFCPRODUCTDEFINITIONSHAPE
        assert!(step.matches("IFCEXTRUDEDAREASOLID(").count() >= 13);
        assert!(step.matches("IFCSHAPEREPRESENTATION(").count() >= 14);
        assert!(step.contains("IFCRECTANGLEPROFILEDEF(.AREA.,"));
        assert!(step.contains("IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,"));
        assert!(step.contains("IFCCIRCLEPROFILEDEF(.AREA.,"));
        assert!(step.contains("IFCROOF("));
        assert!(step.contains("IFCFOOTING("));
        // No physical element line should have `$,$` for (ObjectPlacement, Representation)
        for prefix in [
            "=IFCWALL(",
            "=IFCDOOR(",
            "=IFCWINDOW(",
            "=IFCOPENINGELEMENT(",
            "=IFCSLAB(",
            "=IFCROOF(",
            "=IFCCOLUMN(",
            "=IFCBEAM(",
            "=IFCFOOTING(",
            "=IFCDUCTSEGMENT(",
            "=IFCPIPESEGMENT(",
            "=IFCSPACE(",
        ] {
            let line = step
                .lines()
                .find(|l| l.contains(prefix))
                .unwrap_or_else(|| unreachable!("missing {prefix}"));
            let args_part = line
                .split_once('(')
                .and_then(|(_, rest)| rest.rsplit_once(')'))
                .map(|(a, _)| a)
                .unwrap_or("");
            // Quote-aware top-level comma split so commas inside STEP strings don't shift slot indices
            let mut slots = Vec::new();
            let mut in_str = false;
            let mut start = 0usize;
            let bytes = args_part.as_bytes();
            for (i, &b) in bytes.iter().enumerate() {
                if b == b'\'' {
                    in_str = !in_str;
                } else if b == b',' && !in_str {
                    slots.push(&args_part[start..i]);
                    start = i + 1;
                }
            }
            slots.push(&args_part[start..]);
            assert!(
                slots.len() >= 7
                    && slots[5].starts_with('#')
                    && slots[6].starts_with('#'),
                "element must have #ref in slot 5 (ObjectPlacement) and slot 6 (Representation): {line}"
            );
        }
    }
}
