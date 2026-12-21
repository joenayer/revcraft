//! Layer 4: `RevCraft-Pipe` BIM Pipeline DSL Parser, Evaluator, Embedded GBNF
//! Grammar, and Progressive-Disclosure MCP Topic Documentation.

use revcraft_bim::formula::{eval_formula, solve_formulas};
use revcraft_bim::{
    Category, Ceiling, CurtainSystem, Door, Duct, FamilyDef, FamilyInstance, Floor, Foundation,
    GridLine, Level, MepSystem, Pipe, Roof, Room, SheetDef, Stair, StructuralBeam,
    StructuralColumn, ViewDef, Wall, Window,
};
use revcraft_engine::{Observation, Session};
use revcraft_geom::{LengthUnit, StairTopology, Vec2, Vec3, WallCurve, arc_from_bulge};
use std::collections::BTreeMap;
use std::time::Instant;
use thiserror::Error;

/// Embedded GBNF grammar for constrained LLM decoding (`revcraft spec --gbnf`).
pub const GRAMMAR_GBNF: &str = include_str!("../../../grammar/revcraft_pipe.gbnf");

/// Ultra-compact MCP tool description spec (< 250 tokens).
pub const SPEC_CORE: &str = "RevCraft-Pipe BIM DSL (meters, Z-up, strict watertight & clash checks):
project(\"Name\", unit=\"m\") | level(\"L1\", 0.0) | grid(\"A\", (0,-1), (0,12))
wall(\"W1\", (0,0), (10,0), level=\"L1\", h=3.2, t=0.3, type=\"Ext_Brick_300\") | door(\"D1\", at=2.0, w=0.9, h=2.1) | window(\"Win1\", at=5.0, w=1.8, h=1.4, sill=0.9)
floor(\"F1\", [(0,0),(10,0),(10,8),(0,8)], level=\"L1\", t=0.25) | roof(...) | ceiling(...)
stair(\"ST1\", (8,1), (8,5), base=\"L1\", top=\"L2\", w=1.2, risers=16) | room(\"Lobby\", number=\"101\", level=\"L1\", poly=[...], h=3.0)
column(\"C1\", (0,0), base=\"L1\", top=\"L2\", w=0.4, d=0.4) | beam(\"B1\", (0,0,3), (10,0,3), level=\"L1\", w=0.25, d=0.45) | foundation(...)
duct(\"D1\", (1,4,2.8), (9,4,2.8), level=\"L1\", w=0.4, h=0.3, sys=\"SupplyAir\") | pipe(\"P1\", (1,2,2.6), (9,2,2.6), level=\"L1\", dia=0.1)
Use inspect(topic=\"arch|struct|mep|families|views|formats|invariants\") for full reference.";

/// Returns progressive-disclosure topic documentation for `inspect(topic=...)`.
pub fn topic_doc(topic: &str) -> &'static str {
    match topic.trim().to_ascii_lowercase().as_str() {
        "arch" => {
            "Architecture: level(name, elev), grid(name, (x0,y0), (x1,y1)), wall(name, (x0,y0), (x1,y1), level=, h=, t=, type=, mark=, curtain=false), sloped_glazing(name, (x0,y0), (x1,y1), level=, h=, slope=15, u_spacing=1.5, v_spacing=1.2) | door(name, at=, w=, h=, sill=0, swing=\"left\", fire=\"1HR\") | window(name, at=, w=, h=, sill=0.9, u=1.4), floor(name, [(x,y)...], level=, t=), roof(name, [...], level=, t=, slope=), ceiling(name, [...], level=, offset=), stair(name, (x0,y0), (x1,y1), base=, top=, w=, risers=, topology=\"straight|u_return|l_winder\", stories=1, railings=true), room(name, number=, level=, dept=, poly=[...], h=)."
        }
        "struct" => {
            "Structure: column(name, (x,y), base=, top=, w=, d=, h=, circular=false, mat=), beam(name, (x0,y0,z0), (x1,y1,z1), level=, w=, d=, profile=, mat=), foundation(name, (x,y), level=, w=, l=, d=, mat=)."
        }
        "mep" => {
            "MEP: duct(name, (x0,y0,z0), (x1,y1,z1), level=, w=, h=, sys=\"SupplyAir|ReturnAir|ExhaustAir\", flow=), pipe(name, (x0,y0,z0), (x1,y1,z1), level=, dia=, sys=\"DomesticColdWater|DomesticHotWater|Sanitary|FireProtection\", flow=). Automatic 3D clash detection runs against Structural elements."
        }
        "families" => {
            "Parametric Families: family(name, category=\"GenericModels\", Width=1.6, Depth=0.8, formula_Height=\"Width * 0.5\"), place(name, family=, level=, at=(x,y,z), rot=0). Formulas evaluate in topological order with cycle detection."
        }
        "views" => {
            "Views & Sheets: view(name, kind=\"FloorPlan|Section|3D\", level=, cut=1.2, scale=100), sheet(number, title=, size=\"ARCH D\", views=[\"L1_Plan\"])."
        }
        "formats" => {
            "Formats: .ifc (IFC4X3_ADD2 STEP), .glb (glTF 2.0 PBR + BIM extras), .obj, .dxf (AIA layered R2000), .svg (cut-plane architectural floor plan + titleblock), .pdf (Vector PDF 1.7 + analytic HLR sections), .png (headless software 3D render), .saf (SAF v2.1.0 JSON), .xlsx (native OOXML SAF v2.1.0 workbook), .csv (BOQ/Schedules), .json (model dump), .rvt/.rfa (clean-room OLE2 CFB inspection)."
        }
        "invariants" => {
            "Strict Invariants (exit code 3): EMPTY_MODEL, MISSING_LEVEL, NEGATIVE_DIMENSION, ORPHAN_HOSTED_ELEMENT, HOST_OUT_OF_BOUNDS, OPENING_OVERLAP, INVALID_LEVEL_SPAN, NON_MANIFOLD_SOLID; Warnings: STAIR_CODE_VIOLATION, DUPLICATE_MARK, HARD_CLASH."
        }
        _ => SPEC_CORE,
    }
}

#[derive(Debug, Error)]
pub enum LangError {
    #[error("line {line}: {msg}")]
    Syntax { line: usize, msg: String },
    #[error("unknown command: {0}")]
    UnknownCommand(String),
    #[error("formula error: {0}")]
    Formula(String),
    #[error("engine error: {0}")]
    Engine(#[from] revcraft_engine::EngineError),
}

#[derive(Debug, Clone)]
enum ArgVal {
    Num(f64),
    Str(String),
    Bool(bool),
    Pt2(Vec2),
    Pt3(Vec3),
    Poly(Vec<Vec2>),
    StrList(Vec<String>),
}

/// Evaluates a `RevCraft-Pipe` script transactionally on `session`.
/// On syntax error or strict invariant failure, rolls back automatically in O(1).
pub fn eval_script(
    session: &mut Session,
    script: &str,
    strict: bool,
) -> Result<Observation, LangError> {
    let t0 = Instant::now();
    session.push_undo();

    let res = run_statements(session, script);
    if let Err(err) = res {
        let _ = session.undo();
        return Err(err);
    }

    session.bump_revision();
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let obs = session.observe(elapsed_ms, strict);
    if strict && !obs.ok {
        let _ = session.undo();
    }
    Ok(obs)
}

fn run_statements(session: &mut Session, script: &str) -> Result<(), LangError> {
    for (idx, raw_line) in script.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        // Scalar assignment: `ident = expr` (not a function call)
        if !line.contains('(')
            && let Some((lhs, rhs)) = line.split_once('=')
        {
            let name = lhs.trim();
            if is_ident(name) {
                let val = eval_formula(rhs.trim(), &session.scalars)
                    .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
                session.scalars.insert(name.to_string(), val);
                continue;
            }
        }

        // Pipeline stages separated by top-level `|`
        let stages = split_top_level(line, '|');
        let mut active_wall: Option<String> = None;
        for stage in stages {
            let s = stage.trim();
            if s.is_empty() {
                continue;
            }
            if let Some(created_wall) = eval_call(session, s, active_wall.as_deref(), line_no)? {
                active_wall = Some(created_wall);
            }
        }
    }
    Ok(())
}

fn eval_call(
    session: &mut Session,
    call: &str,
    pipe_wall: Option<&str>,
    line_no: usize,
) -> Result<Option<String>, LangError> {
    let open = call.find('(').ok_or_else(|| LangError::Syntax {
        line: line_no,
        msg: format!("expected function call: {call}"),
    })?;
    let close = call.rfind(')').ok_or_else(|| LangError::Syntax {
        line: line_no,
        msg: format!("missing ')': {call}"),
    })?;
    let cmd = call[..open].trim().to_ascii_lowercase();
    let arg_str = &call[open + 1..close];
    let (pos, kw) = parse_args(arg_str, &session.scalars, line_no)?;

    let mut created_wall = None;
    match cmd.as_str() {
        "project" => {
            let name = get_str(&pos, &kw, 0, "name", "Untitled Project");
            let num = get_str(&pos, &kw, 1, "number", "RC-001");
            let unit_s = get_str(&pos, &kw, 2, "unit", "m");
            let m = session.model_mut();
            m.project_name = name;
            m.project_number = num;
            if let Some(u) = LengthUnit::parse(&unit_s) {
                m.unit = u;
            }
        }
        "level" => {
            let name = get_str(&pos, &kw, 0, "name", "L1");
            let elev = get_num(&pos, &kw, 1, "elev", 0.0);
            let m = session.model_mut();
            let id = m.alloc_id();
            m.levels.insert(
                name.clone(),
                Level {
                    id,
                    name,
                    elevation_m: elev,
                },
            );
        }
        "grid" => {
            let name = get_str(&pos, &kw, 0, "name", "A");
            let start = get_pt2(&pos, &kw, 1, "start", Vec2::ZERO);
            let end = get_pt2(&pos, &kw, 2, "end", Vec2::new(0.0, 10.0));
            let m = session.model_mut();
            let id = m.alloc_id();
            m.grids.insert(
                name.clone(),
                GridLine {
                    id,
                    name,
                    start,
                    end,
                },
            );
        }
        "wall" | "curtain_wall" | "arc_wall" => {
            let name = get_str(&pos, &kw, 0, "name", "W1");
            let start = get_pt2(&pos, &kw, 1, "start", Vec2::ZERO);
            let end = get_pt2(&pos, &kw, 2, "end", Vec2::new(5.0, 0.0));
            let level = get_str(&pos, &kw, 3, "level", "L1");
            let h = get_num(&pos, &kw, 4, "h", 3.0);
            let assembly = get_str(&pos, &kw, 5, "type", "Ext_Brick_300");
            let default_t = session
                .model()
                .assemblies
                .get(&assembly)
                .map_or(0.25, |a| a.total_thickness());
            let t = get_num(&pos, &kw, 6, "t", default_t);
            let mark = get_str(&pos, &kw, 7, "mark", &name);
            let top_level = kw.get("top").and_then(|v| match v {
                ArgVal::Str(s) => Some(s.clone()),
                _ => None,
            });
            let is_curtain = cmd == "curtain_wall" || get_bool(&kw, "curtain", false);
            let structural = get_bool(&kw, "structural", false);
            let curve = if let Some(ArgVal::Pt2(mid)) = kw.get("arc_mid").or_else(|| kw.get("mid"))
            {
                WallCurve::Arc { mid: *mid }
            } else if let Some(ArgVal::Num(bulge)) = kw.get("bulge") {
                arc_from_bulge(start, end, *bulge)
            } else if let Some(ArgVal::Poly(pts)) = kw.get("bezier")
                && pts.len() >= 2
            {
                WallCurve::CubicBezier {
                    c1: pts[0],
                    c2: pts[1],
                }
            } else if cmd == "arc_wall" {
                arc_from_bulge(start, end, 0.414_213_56)
            } else {
                WallCurve::Line
            };
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.walls.insert(
                name.clone(),
                Wall {
                    id,
                    name: name.clone(),
                    mark,
                    level,
                    top_level,
                    start,
                    end,
                    curve,
                    height_m: h,
                    thickness_m: t,
                    assembly_type: assembly,
                    is_curtain,
                    structural,
                    phase,
                    workset: "Architecture".to_string(),
                    params: BTreeMap::new(),
                },
            );
            created_wall = Some(name);
        }
        "door" => {
            let name = get_str(&pos, &kw, 0, "name", "D1");
            let host = kw
                .get("host")
                .and_then(|v| match v {
                    ArgVal::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .or_else(|| pipe_wall.map(String::from))
                .unwrap_or_else(|| "W1".to_string());
            let at = get_num(&pos, &kw, 1, "at", 1.0);
            let w = get_num(&pos, &kw, 2, "w", 0.9);
            let h = get_num(&pos, &kw, 3, "h", 2.1);
            let sill = get_num(&pos, &kw, 4, "sill", 0.0);
            let fire = get_str(&pos, &kw, 5, "fire", "NONE");
            let mark = get_str(&pos, &kw, 6, "mark", &name);
            let ftype = get_str(&pos, &kw, 7, "type", "Single-Flush 900x2100");
            let swing_left = get_str(&pos, &kw, 8, "swing", "left") != "right";
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.doors.insert(
                name.clone(),
                Door {
                    id,
                    name,
                    mark,
                    host_wall: host.clone(),
                    offset_along_wall_m: at,
                    width_m: w,
                    height_m: h,
                    sill_m: sill,
                    swing_left,
                    fire_rating: fire,
                    family_type: ftype,
                    phase,
                    params: BTreeMap::new(),
                },
            );
            created_wall = Some(host);
        }
        "window" => {
            let name = get_str(&pos, &kw, 0, "name", "Win1");
            let host = kw
                .get("host")
                .and_then(|v| match v {
                    ArgVal::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .or_else(|| pipe_wall.map(String::from))
                .unwrap_or_else(|| "W1".to_string());
            let at = get_num(&pos, &kw, 1, "at", 2.0);
            let w = get_num(&pos, &kw, 2, "w", 1.5);
            let h = get_num(&pos, &kw, 3, "h", 1.4);
            let sill = get_num(&pos, &kw, 4, "sill", 0.9);
            let u_val = get_num(&pos, &kw, 5, "u", 1.4);
            let mark = get_str(&pos, &kw, 6, "mark", &name);
            let ftype = get_str(&pos, &kw, 7, "type", "Fixed-TripleGlazed");
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.windows.insert(
                name.clone(),
                Window {
                    id,
                    name,
                    mark,
                    host_wall: host.clone(),
                    offset_along_wall_m: at,
                    width_m: w,
                    height_m: h,
                    sill_m: sill,
                    u_value: u_val,
                    family_type: ftype,
                    phase,
                    params: BTreeMap::new(),
                },
            );
            created_wall = Some(host);
        }
        "floor" => {
            let name = get_str(&pos, &kw, 0, "name", "F1");
            let boundary = get_poly(&pos, &kw, 1, "poly");
            let level = get_str(&pos, &kw, 2, "level", "L1");
            let t = get_num(&pos, &kw, 3, "t", 0.20);
            let assembly = get_str(&pos, &kw, 4, "type", "Slab_Concrete_200");
            let structural = get_bool(&kw, "structural", true);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.floors.insert(
                name.clone(),
                Floor {
                    id,
                    name,
                    level,
                    boundary,
                    thickness_m: t,
                    assembly_type: assembly,
                    structural,
                    phase,
                },
            );
        }
        "roof" => {
            let name = get_str(&pos, &kw, 0, "name", "R1");
            let boundary = get_poly(&pos, &kw, 1, "poly");
            let level = get_str(&pos, &kw, 2, "level", "L2");
            let t = get_num(&pos, &kw, 3, "t", 0.30);
            let slope = get_num(&pos, &kw, 4, "slope", 0.0);
            let overhang = get_num(&pos, &kw, 5, "overhang", 0.4);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.roofs.insert(
                name.clone(),
                Roof {
                    id,
                    name,
                    level,
                    boundary,
                    thickness_m: t,
                    slope_deg: slope,
                    overhang_m: overhang,
                    assembly_type: "Roof_Insulated_300".to_string(),
                    phase,
                },
            );
        }
        "ceiling" => {
            let name = get_str(&pos, &kw, 0, "name", "CL1");
            let boundary = get_poly(&pos, &kw, 1, "poly");
            let level = get_str(&pos, &kw, 2, "level", "L1");
            let offset = get_num(&pos, &kw, 3, "offset", 2.7);
            let t = get_num(&pos, &kw, 4, "t", 0.05);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.ceilings.insert(
                name.clone(),
                Ceiling {
                    id,
                    name,
                    level,
                    boundary,
                    height_offset_m: offset,
                    thickness_m: t,
                    phase,
                },
            );
        }
        "sloped_glazing" | "curtain_system" => {
            let name = get_str(&pos, &kw, 0, "name", "SG1");
            let start = get_pt2(&pos, &kw, 1, "start", Vec2::ZERO);
            let end = get_pt2(&pos, &kw, 2, "end", Vec2::new(6.0, 0.0));
            let level = get_str(&pos, &kw, 3, "level", "L1");
            let h = get_num(&pos, &kw, 4, "h", 3.6);
            let slope = get_num(
                &pos,
                &kw,
                5,
                "slope",
                if cmd == "sloped_glazing" { 15.0 } else { 0.0 },
            );
            let u_spacing = get_num(&pos, &kw, 6, "u_spacing", 1.5);
            let v_spacing = get_num(&pos, &kw, 7, "v_spacing", 1.2);
            let mullion_w = get_num(&pos, &kw, 8, "mullion_w", 0.06);
            let mullion_d = get_num(&pos, &kw, 9, "mullion_d", 0.14);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.curtain_systems.insert(
                name.clone(),
                CurtainSystem {
                    id,
                    name,
                    level,
                    start,
                    end,
                    height_m: h,
                    slope_deg: slope,
                    u_spacing_m: u_spacing,
                    v_spacing_m: v_spacing,
                    mullion_width_m: mullion_w,
                    mullion_depth_m: mullion_d,
                    phase,
                },
            );
        }
        "stair" => {
            let name = get_str(&pos, &kw, 0, "name", "ST1");
            let start = get_pt2(&pos, &kw, 1, "start", Vec2::ZERO);
            let end = get_pt2(&pos, &kw, 2, "end", Vec2::new(4.5, 0.0));
            let base = get_str(&pos, &kw, 3, "base", "L1");
            let top = get_str(&pos, &kw, 4, "top", "L2");
            let w = get_num(&pos, &kw, 5, "w", 1.2);
            let risers = get_num(&pos, &kw, 6, "risers", 17.0).max(1.0) as usize;
            let topo_s = get_str(&pos, &kw, 7, "topology", "straight");
            let topology = match topo_s.to_ascii_lowercase().as_str() {
                "u_return" | "u-return" | "u_shape" | "u" | "switchback" => StairTopology::UShape,
                "l_winder" | "l-winder" | "l_shape" | "l" => StairTopology::LShape,
                _ => StairTopology::Straight,
            };
            let stories = get_num(&pos, &kw, 8, "stories", 1.0).max(1.0) as usize;
            let include_railings = get_bool(&kw, "railings", true);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.stairs.insert(
                name.clone(),
                Stair {
                    id,
                    name,
                    base_level: base,
                    top_level: top,
                    start,
                    end,
                    width_m: w,
                    risers,
                    topology,
                    stories,
                    include_railings,
                    phase,
                },
            );
        }
        "room" => {
            let name = get_str(&pos, &kw, 0, "name", "Room");
            let number = get_str(&pos, &kw, 1, "number", "101");
            let level = get_str(&pos, &kw, 2, "level", "L1");
            let dept = get_str(&pos, &kw, 3, "dept", "General");
            let poly = get_poly(&pos, &kw, 4, "poly");
            let h = get_num(&pos, &kw, 5, "h", 3.0);
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.rooms.insert(
                name.clone(),
                Room {
                    id,
                    name,
                    number,
                    level,
                    department: dept,
                    boundary: poly,
                    height_m: h,
                    phase,
                },
            );
        }
        "column" => {
            let name = get_str(&pos, &kw, 0, "name", "C1");
            let position = get_pt2(&pos, &kw, 1, "at", Vec2::ZERO);
            let base = get_str(&pos, &kw, 2, "base", "L1");
            let top = kw.get("top").and_then(|v| match v {
                ArgVal::Str(s) => Some(s.clone()),
                _ => None,
            });
            let w = get_num(&pos, &kw, 3, "w", 0.4);
            let d = get_num(&pos, &kw, 4, "d", w);
            let h = get_num(&pos, &kw, 5, "h", 3.2);
            let circular = get_bool(&kw, "circular", false);
            let mat = get_str(&pos, &kw, 6, "mat", "Concrete 35MPa");
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.columns.insert(
                name.clone(),
                StructuralColumn {
                    id,
                    name: name.clone(),
                    mark: name,
                    base_level: base,
                    top_level: top,
                    position,
                    width_m: w,
                    depth_m: d,
                    height_m: h,
                    circular,
                    material: mat,
                    phase,
                },
            );
        }
        "beam" => {
            let name = get_str(&pos, &kw, 0, "name", "B1");
            let start = get_pt3(&pos, &kw, 1, "start", Vec3::new(0.0, 0.0, 3.0));
            let end = get_pt3(&pos, &kw, 2, "end", Vec3::new(6.0, 0.0, 3.0));
            let level = get_str(&pos, &kw, 3, "level", "L1");
            let w = get_num(&pos, &kw, 4, "w", 0.25);
            let d = get_num(&pos, &kw, 5, "d", 0.45);
            let profile = get_str(&pos, &kw, 6, "profile", "W18x40");
            let mat = get_str(&pos, &kw, 7, "mat", "Steel A992");
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.beams.insert(
                name.clone(),
                StructuralBeam {
                    id,
                    name: name.clone(),
                    mark: name,
                    level,
                    start,
                    end,
                    width_m: w,
                    depth_m: d,
                    profile,
                    material: mat,
                    phase,
                },
            );
        }
        "foundation" => {
            let name = get_str(&pos, &kw, 0, "name", "FD1");
            let position = get_pt2(&pos, &kw, 1, "at", Vec2::ZERO);
            let level = get_str(&pos, &kw, 2, "level", "L1");
            let w = get_num(&pos, &kw, 3, "w", 1.5);
            let l = get_num(&pos, &kw, 4, "l", w);
            let d = get_num(&pos, &kw, 5, "d", 0.6);
            let mat = get_str(&pos, &kw, 6, "mat", "Concrete 30MPa");
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.foundations.insert(
                name.clone(),
                Foundation {
                    id,
                    name,
                    level,
                    position,
                    width_m: w,
                    length_m: l,
                    depth_m: d,
                    material: mat,
                    phase,
                },
            );
        }
        "duct" => {
            let name = get_str(&pos, &kw, 0, "name", "DUCT1");
            let start = get_pt3(&pos, &kw, 1, "start", Vec3::new(0.0, 0.0, 2.8));
            let end = get_pt3(&pos, &kw, 2, "end", Vec3::new(6.0, 0.0, 2.8));
            let level = get_str(&pos, &kw, 3, "level", "L1");
            let w = get_num(&pos, &kw, 4, "w", 0.4);
            let h = get_num(&pos, &kw, 5, "h", 0.3);
            let flow = get_num(&pos, &kw, 6, "flow", 350.0);
            let sys = parse_mep_sys(&get_str(&pos, &kw, 7, "sys", "SupplyAir"));
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.ducts.insert(
                name.clone(),
                Duct {
                    id,
                    name,
                    level,
                    system: sys,
                    start,
                    end,
                    width_m: w,
                    height_m: h,
                    airflow_lps: flow,
                    phase,
                },
            );
        }
        "pipe" => {
            let name = get_str(&pos, &kw, 0, "name", "PIPE1");
            let start = get_pt3(&pos, &kw, 1, "start", Vec3::new(0.0, 0.0, 2.5));
            let end = get_pt3(&pos, &kw, 2, "end", Vec3::new(6.0, 0.0, 2.5));
            let level = get_str(&pos, &kw, 3, "level", "L1");
            let dia = get_num(&pos, &kw, 4, "dia", 0.1);
            let flow = get_num(&pos, &kw, 5, "flow", 4.0);
            let sys = parse_mep_sys(&get_str(&pos, &kw, 6, "sys", "DomesticColdWater"));
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.pipes.insert(
                name.clone(),
                Pipe {
                    id,
                    name,
                    level,
                    system: sys,
                    start,
                    end,
                    diameter_m: dia,
                    flow_lps: flow,
                    phase,
                },
            );
        }
        "family" => {
            let name = get_str(&pos, &kw, 0, "name", "CustomFamily");
            let cat = Category::parse(&get_str(&pos, &kw, 1, "category", "GenericModels"))
                .unwrap_or(Category::GenericModels);
            let mut default_params = BTreeMap::new();
            let mut formulas = BTreeMap::new();
            let mut text_params = BTreeMap::new();
            for (k, v) in &kw {
                if k == "name" || k == "category" {
                    continue;
                }
                if let Some(fname) = k.strip_prefix("formula_") {
                    if let ArgVal::Str(expr) = v {
                        formulas.insert(fname.to_string(), expr.clone());
                    }
                } else {
                    match v {
                        ArgVal::Num(n) => {
                            default_params.insert(k.clone(), *n);
                        }
                        ArgVal::Str(s) => {
                            text_params.insert(k.clone(), s.clone());
                        }
                        _ => {}
                    }
                }
            }
            session.model_mut().families.insert(
                name.clone(),
                FamilyDef {
                    name,
                    category: cat,
                    default_params,
                    formulas,
                    text_params,
                },
            );
        }
        "place" => {
            let name = get_str(&pos, &kw, 0, "name", "Inst1");
            let fam_name = get_str(&pos, &kw, 1, "family", "CustomFamily");
            let level = get_str(&pos, &kw, 2, "level", "L1");
            let position = get_pt3(&pos, &kw, 3, "at", Vec3::ZERO);
            let rot = get_num(&pos, &kw, 4, "rot", 0.0);
            let (cat, mut params, formulas) = session.model().families.get(&fam_name).map_or_else(
                || (Category::GenericModels, BTreeMap::new(), BTreeMap::new()),
                |f| (f.category, f.default_params.clone(), f.formulas.clone()),
            );
            for (k, v) in &kw {
                if let ArgVal::Num(n) = v
                    && !matches!(k.as_str(), "rot" | "at" | "level" | "family" | "name")
                {
                    params.insert(k.clone(), *n);
                }
            }
            solve_formulas(&formulas, &mut params)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            let m = session.model_mut();
            let id = m.alloc_id();
            let phase = m.active_phase.clone();
            m.instances.insert(
                name.clone(),
                FamilyInstance {
                    id,
                    name,
                    family: fam_name,
                    category: cat,
                    level,
                    position,
                    rotation_deg: rot,
                    resolved_params: params,
                    phase,
                },
            );
        }
        "view" => {
            let name = get_str(&pos, &kw, 0, "name", "L1_Plan");
            let kind = get_str(&pos, &kw, 1, "kind", "FloorPlan");
            let level = kw.get("level").and_then(|v| match v {
                ArgVal::Str(s) => Some(s.clone()),
                _ => None,
            });
            let cut = get_num(&pos, &kw, 2, "cut", 1.2);
            let scale = get_num(&pos, &kw, 3, "scale", 100.0).max(1.0) as u32;
            session.model_mut().views.insert(
                name.clone(),
                ViewDef {
                    name,
                    kind,
                    level,
                    cut_height_m: cut,
                    scale,
                },
            );
        }
        "sheet" => {
            let number = get_str(&pos, &kw, 0, "number", "A101");
            let title = get_str(&pos, &kw, 1, "title", "Floor Plan");
            let size = get_str(&pos, &kw, 2, "size", "ARCH D");
            let views = kw
                .get("views")
                .and_then(|v| match v {
                    ArgVal::StrList(list) => Some(list.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            session.model_mut().sheets.insert(
                number.clone(),
                SheetDef {
                    number,
                    title,
                    size,
                    views,
                },
            );
        }
        "checkpoint" => {
            let tag = get_str(&pos, &kw, 0, "tag", "default");
            session.checkpoint(&tag);
        }
        "rollback" => {
            let tag = get_str(&pos, &kw, 0, "tag", "default");
            session.rollback(&tag)?;
        }
        "undo" => {
            session.undo()?;
        }
        other => return Err(LangError::UnknownCommand(other.to_string())),
    }
    Ok(created_wall)
}

fn parse_mep_sys(s: &str) -> MepSystem {
    match s.trim().to_ascii_lowercase().as_str() {
        "returnair" | "return" => MepSystem::ReturnAir,
        "exhaustair" | "exhaust" => MepSystem::ExhaustAir,
        "domesticcoldwater" | "dcw" => MepSystem::DomesticColdWater,
        "domestichotwater" | "dhw" => MepSystem::DomesticHotWater,
        "sanitary" | "waste" => MepSystem::Sanitary,
        "fireprotection" | "fire" => MepSystem::FireProtection,
        "electricalpower" | "power" => MepSystem::ElectricalPower,
        "electricallighting" | "lighting" => MepSystem::ElectricalLighting,
        _ => MepSystem::SupplyAir,
    }
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    for (i, ch) in line.char_indices() {
        if ch == '"' {
            in_str = !in_str;
        } else if ch == '#' && !in_str {
            return &line[..i];
        }
    }
    line
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_top_level(input: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_paren = 0i32;
    let mut depth_brack = 0i32;
    let mut in_str = false;
    for ch in input.chars() {
        if ch == '"' {
            in_str = !in_str;
            cur.push(ch);
            continue;
        }
        if !in_str {
            match ch {
                '(' => depth_paren += 1,
                ')' => depth_paren -= 1,
                '[' => depth_brack += 1,
                ']' => depth_brack -= 1,
                c if c == delim && depth_paren == 0 && depth_brack == 0 => {
                    out.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn parse_args(
    arg_str: &str,
    scalars: &BTreeMap<String, f64>,
    line_no: usize,
) -> Result<(Vec<ArgVal>, BTreeMap<String, ArgVal>), LangError> {
    let mut pos = Vec::new();
    let mut kw = BTreeMap::new();
    for raw in split_top_level(arg_str, ',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        if let Some((k, v)) = split_kw(item) {
            kw.insert(k, parse_val(&v, scalars, line_no)?);
        } else {
            pos.push(parse_val(item, scalars, line_no)?);
        }
    }
    Ok((pos, kw))
}

fn split_kw(item: &str) -> Option<(String, String)> {
    let mut in_str = false;
    let mut depth = 0i32;
    for (i, ch) in item.char_indices() {
        if ch == '"' {
            in_str = !in_str;
        } else if !in_str {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '=' if depth == 0 => {
                    let k = item[..i].trim();
                    if is_ident(k) {
                        return Some((k.to_string(), item[i + 1..].trim().to_string()));
                    }
                    return None;
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_val(
    s: &str,
    scalars: &BTreeMap<String, f64>,
    line_no: usize,
) -> Result<ArgVal, LangError> {
    let t = s.trim();
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        return Ok(ArgVal::Str(t[1..t.len() - 1].to_string()));
    }
    if t.eq_ignore_ascii_case("true") {
        return Ok(ArgVal::Bool(true));
    }
    if t.eq_ignore_ascii_case("false") {
        return Ok(ArgVal::Bool(false));
    }
    if t.starts_with('(') && t.ends_with(')') {
        let inner = &t[1..t.len() - 1];
        let parts = split_top_level(inner, ',');
        if parts.len() == 2 {
            let x = eval_formula(parts[0].trim(), scalars)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            let y = eval_formula(parts[1].trim(), scalars)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            return Ok(ArgVal::Pt2(Vec2::new(x, y)));
        }
        if parts.len() == 3 {
            let x = eval_formula(parts[0].trim(), scalars)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            let y = eval_formula(parts[1].trim(), scalars)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            let z = eval_formula(parts[2].trim(), scalars)
                .map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
            return Ok(ArgVal::Pt3(Vec3::new(x, y, z)));
        }
    }
    if t.starts_with('[') && t.ends_with(']') {
        let inner = &t[1..t.len() - 1];
        let parts = split_top_level(inner, ',');
        let mut pts = Vec::new();
        let mut strs = Vec::new();
        for p in parts {
            let v = parse_val(&p, scalars, line_no)?;
            match v {
                ArgVal::Pt2(pt) => pts.push(pt),
                ArgVal::Str(st) => strs.push(st),
                _ => {}
            }
        }
        if !pts.is_empty() {
            return Ok(ArgVal::Poly(pts));
        }
        return Ok(ArgVal::StrList(strs));
    }
    let n =
        eval_formula(t, scalars).map_err(|e| LangError::Formula(format!("line {line_no}: {e}")))?;
    Ok(ArgVal::Num(n))
}

fn get_str(
    pos: &[ArgVal],
    kw: &BTreeMap<String, ArgVal>,
    idx: usize,
    key: &str,
    default: &str,
) -> String {
    if let Some(ArgVal::Str(s)) = kw.get(key) {
        return s.clone();
    }
    if let Some(ArgVal::Str(s)) = pos.get(idx) {
        return s.clone();
    }
    default.to_string()
}

fn get_num(
    pos: &[ArgVal],
    kw: &BTreeMap<String, ArgVal>,
    idx: usize,
    key: &str,
    default: f64,
) -> f64 {
    if let Some(ArgVal::Num(n)) = kw.get(key) {
        return *n;
    }
    if let Some(ArgVal::Num(n)) = pos.get(idx) {
        return *n;
    }
    default
}

fn get_bool(kw: &BTreeMap<String, ArgVal>, key: &str, default: bool) -> bool {
    match kw.get(key) {
        Some(ArgVal::Bool(b)) => *b,
        _ => default,
    }
}

fn get_pt2(
    pos: &[ArgVal],
    kw: &BTreeMap<String, ArgVal>,
    idx: usize,
    key: &str,
    default: Vec2,
) -> Vec2 {
    if let Some(ArgVal::Pt2(p)) = kw.get(key) {
        return *p;
    }
    if let Some(ArgVal::Pt2(p)) = pos.get(idx) {
        return *p;
    }
    default
}

fn get_pt3(
    pos: &[ArgVal],
    kw: &BTreeMap<String, ArgVal>,
    idx: usize,
    key: &str,
    default: Vec3,
) -> Vec3 {
    if let Some(ArgVal::Pt3(p)) = kw.get(key) {
        return *p;
    }
    if let Some(ArgVal::Pt3(p)) = pos.get(idx) {
        return *p;
    }
    default
}

fn get_poly(pos: &[ArgVal], kw: &BTreeMap<String, ArgVal>, idx: usize, key: &str) -> Vec<Vec2> {
    if let Some(ArgVal::Poly(p)) = kw.get(key) {
        return p.clone();
    }
    if let Some(ArgVal::Poly(p)) = pos.get(idx) {
        return p.clone();
    }
    Vec::new()
}
