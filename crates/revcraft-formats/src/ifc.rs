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
    s.replace('\'', "''")
}

/// Exports a `BimModel` to ISO 10303-21 IFC4X3_ADD2 STEP text.
pub fn export_ifc4(model: &BimModel) -> String {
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
        "FILE_NAME('{}.ifc','2026-12-21T00:00:00',('RevCraft'),('RevCraft Engine'),'RevCraft 0.1.0','RevCraft Pure-Rust BIM','');",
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
    let mut wall_ifc_ids: BTreeMap<String, (u64, u64)> = BTreeMap::new();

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
        let _ = writeln!(
            out,
            "#{wid}=IFCWALL('{}',#{owner},'{}','type={};len={:.4};h={:.4};t={:.4};end=({:.4},{:.4}){}',$,#{pl},$,'{}',.STANDARD.);",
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
        wall_ifc_ids.insert(wall.name.clone(), (wid, pl));
        storey_elements
            .entry(wall.level.clone())
            .or_default()
            .push(format!("#{wid}"));
    }

    // Doors (with IFCRELVOIDSELEMENT + IFCOPENINGELEMENT + IFCRELFILLSELEMENT)
    for door in model.doors.values() {
        if let Some(&(wid, wpl)) = wall_ifc_ids.get(&door.host_wall) {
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
            let opening = next_id();
            let _ = writeln!(
                out,
                "#{opening}=IFCOPENINGELEMENT('{}',#{owner},'Opening_{}',$,$,#{opl},$,$,.OPENING.);",
                ifc_guid(&format!("op:{}", door.name)),
                step_str(&door.name)
            );
            let rel_void = next_id();
            let _ = writeln!(
                out,
                "#{rel_void}=IFCRELVOIDSELEMENT('{}',#{owner},$,$,#{wid},#{opening});",
                ifc_guid(&format!("void:{}", door.name))
            );
            let did = next_id();
            let _ = writeln!(
                out,
                "#{did}=IFCDOOR('{}',#{owner},'{}','{}',$,#{opl},$,'{}',{:.4},{:.4},.DOOR.,$,$);",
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
        }
    }

    // Windows
    for win in model.windows.values() {
        if let Some(&(wid, wpl)) = wall_ifc_ids.get(&win.host_wall) {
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
            let opening = next_id();
            let _ = writeln!(
                out,
                "#{opening}=IFCOPENINGELEMENT('{}',#{owner},'Opening_{}',$,$,#{opl},$,$,.OPENING.);",
                ifc_guid(&format!("op:{}", win.name)),
                step_str(&win.name)
            );
            let rel_void = next_id();
            let _ = writeln!(
                out,
                "#{rel_void}=IFCRELVOIDSELEMENT('{}',#{owner},$,$,#{wid},#{opening});",
                ifc_guid(&format!("void:{}", win.name))
            );
            let win_id = next_id();
            let _ = writeln!(
                out,
                "#{win_id}=IFCWINDOW('{}',#{owner},'{}','{}',$,#{opl},$,'{}',{:.4},{:.4},.WINDOW.,$,$);",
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

    // Floors, Columns, Beams, Ducts, Pipes, Rooms
    for fl in model.floors.values() {
        let sid = next_id();
        let _ = writeln!(
            out,
            "#{sid}=IFCSLAB('{}',#{owner},'{}','area={:.4};t={:.4}',$,$,$,$,.FLOOR.);",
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
    for col in model.columns.values() {
        let cid = next_id();
        let _ = writeln!(
            out,
            "#{cid}=IFCCOLUMN('{}',#{owner},'{}','{}',$,$,$,'{}',.COLUMN.);",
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
        let bid = next_id();
        let _ = writeln!(
            out,
            "#{bid}=IFCBEAM('{}',#{owner},'{}','{}',$,$,$,'{}',.BEAM.);",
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
    for duct in model.ducts.values() {
        let did = next_id();
        let _ = writeln!(
            out,
            "#{did}=IFCDUCTSEGMENT('{}',#{owner},'{}','{:?}',$,$,$,$,.RIGIDSEGMENT.);",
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
        let pid = next_id();
        let _ = writeln!(
            out,
            "#{pid}=IFCPIPESEGMENT('{}',#{owner},'{}','{:?}',$,$,$,$,.RIGIDSEGMENT.);",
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
        let rid = next_id();
        let _ = writeln!(
            out,
            "#{rid}=IFCSPACE('{}',#{owner},'{}','area={:.4}',$,$,$,'{}',.ELEMENT.,.INTERNAL.,$);",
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

    model
}

fn extract_local_offset(
    graph: &crate::step::StepGraph,
    ent: &crate::step::StepEntity,
) -> (f64, f64) {
    use crate::step::StepValue;
    let Some(pl_id) = ent.args.get(5).and_then(StepValue::as_ref) else {
        return (0.0, 0.0);
    };
    let Some(pl_ent) = graph.entities.get(&pl_id) else {
        return (0.0, 0.0);
    };
    let Some(ax_id) = pl_ent.args.get(1).and_then(StepValue::as_ref) else {
        return (0.0, 0.0);
    };
    let Some(ax_ent) = graph.entities.get(&ax_id) else {
        return (0.0, 0.0);
    };
    let Some(pt_id) = ax_ent.args.first().and_then(StepValue::as_ref) else {
        return (0.0, 0.0);
    };
    let Some(pt_ent) = graph.entities.get(&pt_id) else {
        return (0.0, 0.0);
    };
    let Some(coords) = pt_ent.args.first().and_then(StepValue::as_list) else {
        return (0.0, 0.0);
    };
    let off = coords.first().and_then(StepValue::as_f64).unwrap_or(0.0);
    let sill = coords.get(2).and_then(StepValue::as_f64).unwrap_or(0.0);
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
