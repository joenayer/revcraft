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
    for _ in 0..22 {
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
    let _ = writeln!(out, "FILE_DESCRIPTION(('ViewDefinition [ReferenceView_V1.2]'),'2;1');");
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
    let _ = writeln!(out, "#{axis_world}=IFCAXIS2PLACEMENT3D(#{origin},#{z_dir},#{x_dir});");
    let ctx = next_id();
    let _ = writeln!(
        out,
        "#{ctx}=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-5,#{axis_world},$);"
    );
    let unit_len = next_id();
    let _ = writeln!(out, "#{unit_len}=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);");
    let unit_area = next_id();
    let _ = writeln!(out, "#{unit_area}=IFCSIUNIT(*,.AREAUNIT.,$,.SQUARE_METRE.);");
    let unit_vol = next_id();
    let _ = writeln!(out, "#{unit_vol}=IFCSIUNIT(*,.VOLUMEUNIT.,$,.CUBIC_METRE.);");
    let units = next_id();
    let _ = writeln!(out, "#{units}=IFCUNITASSIGNMENT((#{unit_len},#{unit_area},#{unit_vol}));");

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
    let _ = writeln!(out, "#{bldg_pl}=IFCLOCALPLACEMENT(#{site_pl},#{axis_world});");
    let bldg = next_id();
    let _ = writeln!(
        out,
        "#{bldg}=IFCBUILDING('{}',#{owner},'{}',$,$,#{bldg_pl},$,$,.ELEMENT.,$,$,$);",
        ifc_guid("building"),
        step_str(&model.project_name)
    );

    let r1 = next_id();
    let _ = writeln!(out, "#{r1}=IFCRELAGGREGATES('{}',#{owner},$,$,#{proj},(#{site}));", ifc_guid("agg1"));
    let r2 = next_id();
    let _ = writeln!(out, "#{r2}=IFCRELAGGREGATES('{}',#{owner},$,$,#{site},(#{bldg}));", ifc_guid("agg2"));

    // Storeys (Levels)
    let mut storey_ids: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut storey_list = Vec::new();
    for lvl in model.levels.values() {
        let pt = next_id();
        let _ = writeln!(out, "#{pt}=IFCCARTESIANPOINT((0.,0.,{:.6}));", lvl.elevation_m);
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
        let parent_pl = storey_ids
            .get(&wall.level)
            .map_or(bldg_pl, |&(_, pl)| pl);
        let pt = next_id();
        let _ = writeln!(
            out,
            "#{pt}=IFCCARTESIANPOINT(({:.6},{:.6},0.));",
            wall.start.x, wall.start.y
        );
        let d = wall.end.minus(wall.start).normalize().unwrap_or(Vec2::new(1.0, 0.0));
        let dir = next_id();
        let _ = writeln!(out, "#{dir}=IFCDIRECTION(({:.6},{:.6},0.));", d.x, d.y);
        let ax = next_id();
        let _ = writeln!(out, "#{ax}=IFCAXIS2PLACEMENT3D(#{pt},#{z_dir},#{dir});");
        let pl = next_id();
        let _ = writeln!(out, "#{pl}=IFCLOCALPLACEMENT(#{parent_pl},#{ax});");
        let wid = next_id();
        let _ = writeln!(
            out,
            "#{wid}=IFCWALL('{}',#{owner},'{}','type={};len={:.4};h={:.4};t={:.4};end=({:.4},{:.4})',$,#{pl},$,'{}',.STANDARD.);",
            ifc_guid(&format!("wall:{}", wall.name)),
            step_str(&wall.name),
            step_str(&wall.assembly_type),
            wall.length_m(),
            wall.height_m,
            wall.thickness_m,
            wall.end.x,
            wall.end.y,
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
        storey_elements.entry(fl.level.clone()).or_default().push(format!("#{sid}"));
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
        storey_elements.entry(col.base_level.clone()).or_default().push(format!("#{cid}"));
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
        storey_elements.entry(bm.level.clone()).or_default().push(format!("#{bid}"));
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
        storey_elements.entry(duct.level.clone()).or_default().push(format!("#{did}"));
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
        storey_elements.entry(pipe.level.clone()).or_default().push(format!("#{pid}"));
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
        storey_elements.entry(room.level.clone()).or_default().push(format!("#{rid}"));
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

/// Imports an ISO 10303-21 IFC4 STEP string back into a `BimModel` (levels & walls).
pub fn import_ifc4(step: &str) -> BimModel {
    let mut model = BimModel::new("Imported IFC");
    for line in step.lines() {
        let l = line.trim();
        if let Some(rest) = l.split_once("=IFCPROJECT(").map(|(_, r)| r) {
            let parts: Vec<&str> = rest.split(',').collect();
            if let Some(name) = parts.get(2) {
                model.project_name = unquote_step(name);
            }
        } else if let Some(rest) = l.split_once("=IFCBUILDINGSTOREY(").map(|(_, r)| r) {
            let parts: Vec<&str> = rest.split(',').collect();
            if let (Some(name), Some(elev_s)) = (parts.get(2), parts.get(9)) {
                let elev = elev_s
                    .trim_end_matches(");")
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(0.0);
                let lname = unquote_step(name);
                let id = model.alloc_id();
                model.levels.insert(
                    lname.clone(),
                    Level {
                        id,
                        name: lname,
                        elevation_m: elev,
                    },
                );
            }
        } else if let Some(rest) = l.split_once("=IFCWALL(").map(|(_, r)| r) {
            let parts: Vec<&str> = rest.split(',').collect();
            if let Some(name) = parts.get(2) {
                let wname = unquote_step(name);
                let desc = parts.get(3).map_or_else(String::new, |s| unquote_step(s));
                let len = parse_kv_f64(&desc, "len=").unwrap_or(5.0);
                let h = parse_kv_f64(&desc, "h=").unwrap_or(3.0);
                let t = parse_kv_f64(&desc, "t=").unwrap_or(0.25);
                let id = model.alloc_id();
                let level_name = model
                    .levels
                    .keys()
                    .next()
                    .cloned()
                    .unwrap_or_else(|| "L1".to_string());
                model.walls.insert(
                    wname.clone(),
                    Wall {
                        id,
                        name: wname.clone(),
                        mark: wname,
                        level: level_name,
                        top_level: None,
                        start: Vec2::ZERO,
                        end: Vec2::new(len, 0.0),
                        height_m: h,
                        thickness_m: t,
                        assembly_type: "Ext_Brick_300".to_string(),
                        is_curtain: false,
                        structural: false,
                        phase: "New Construction".to_string(),
                        workset: "Architecture".to_string(),
                        params: BTreeMap::new(),
                    },
                );
            }
        }
    }
    model
}

fn unquote_step(s: &str) -> String {
    s.trim().trim_matches('\'').replace("''", "'")
}

fn parse_kv_f64(desc: &str, prefix: &str) -> Option<f64> {
    let start = desc.find(prefix)? + prefix.len();
    let end = desc[start..].find(';').map_or(desc.len(), |i| start + i);
    desc[start..end].parse::<f64>().ok()
}
