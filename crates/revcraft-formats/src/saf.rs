//! Pure-Rust Nemetschek Structural Analytical Format (SAF v2.1.0) Exporter.
//!
//! Extracts a deterministic structural analytical model from `BimModel`:
//! - `StructuralPointConnection` (auto-snapped 3D nodes with spatial-hash tolerance)
//! - `StructuralMaterial` (`C30/35` concrete, `S355` steel)
//! - `StructuralCrossSection` (parametric rectangular/circular column & beam sections)
//! - `StructuralCurveMember` (columns -> vertical `Column`, beams -> horizontal `Beam`)
//! - `StructuralSurfaceMember` (floors -> `Plate`, structural walls -> `Wall`)
//! - `StructuralPointSupport` (foundations -> `Fixed` or `Hinged` `In node` supports)
//! - `StructuralLoadCase` (default `LC1` Self weight + `LC2` Variable live load)
//!
//! Exports deterministic SAF JSON, multi-table CSV bundle (exact SAF Excel column headers),
//! and Markdown summary.

use revcraft_bim::BimModel;
use revcraft_geom::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafPointConnection {
    pub id: String,
    pub name: String,
    pub x_m: f64,
    pub y_m: f64,
    pub z_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafMaterial {
    pub id: String,
    pub name: String,
    pub mat_type: String,
    pub subtype: Option<String>,
    pub quality: String,
    pub unit_mass_kg_m3: f64,
    pub e_modulus_mpa: f64,
    pub g_modulus_mpa: f64,
    pub poisson: f64,
    pub thermal_expansion_per_k: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafCrossSection {
    pub id: String,
    pub name: String,
    pub material: String,
    pub section_type: String,
    pub shape: String,
    pub parameters_mm: String,
    pub area_m2: f64,
    pub iy_m4: f64,
    pub iz_m4: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafCurveMember {
    pub id: String,
    pub name: String,
    pub member_type: String,
    pub cross_section: String,
    pub nodes: Vec<String>,
    pub segments: Vec<String>,
    pub begin_node: String,
    pub end_node: String,
    pub length_m: f64,
    pub geometrical_shape: String,
    pub lcs: String,
    pub lcs_rotation_deg: f64,
    pub lcs_vec_x: f64,
    pub lcs_vec_y: f64,
    pub lcs_vec_z: f64,
    pub system_line: String,
    pub layer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafSurfaceMember {
    pub id: String,
    pub name: String,
    pub member_type: String,
    pub material: String,
    pub thickness_type: String,
    pub thickness_mm: String,
    pub system_plane_at: String,
    pub nodes: Vec<String>,
    pub edges: Vec<String>,
    pub area_m2: f64,
    pub layer: Option<String>,
    pub lcs_type: String,
    pub lcs_vec_x: f64,
    pub lcs_vec_y: f64,
    pub lcs_vec_z: f64,
    pub lcs_rotation_deg: f64,
    pub analysis_z_ecc_mm: f64,
    pub shape: String,
    pub behavior_in_analysis: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafPointSupport {
    pub id: String,
    pub name: String,
    pub support_type: String,
    pub boundary_condition: String,
    pub node: String,
    pub ux: String,
    pub uy: String,
    pub uz: String,
    pub fix: String,
    pub fiy: String,
    pub fiz: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafLoadCase {
    pub id: String,
    pub name: String,
    pub description: String,
    pub action_type: String,
    pub load_group: String,
    pub load_type: String,
    pub duration: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafModel {
    pub schema_version: String,
    pub units: String,
    pub snap_tolerance_m: f64,
    pub snapped_merges: usize,
    pub materials: Vec<SafMaterial>,
    pub cross_sections: Vec<SafCrossSection>,
    pub point_connections: Vec<SafPointConnection>,
    pub curve_members: Vec<SafCurveMember>,
    pub surface_members: Vec<SafSurfaceMember>,
    pub point_supports: Vec<SafPointSupport>,
    pub load_cases: Vec<SafLoadCase>,
}

/// Deterministic spatial-hash node snapper merging 3D points within `tol_m`.
pub struct NodeSnapper {
    tol_m: f64,
    buckets: BTreeMap<(i64, i64, i64), Vec<usize>>,
    nodes: Vec<SafPointConnection>,
    merges: usize,
}

impl NodeSnapper {
    pub fn new(tol_m: f64) -> Self {
        let clamped = if tol_m.is_finite() {
            tol_m.clamp(1e-5, 1.0)
        } else {
            0.025
        };
        Self {
            tol_m: clamped,
            buckets: BTreeMap::new(),
            nodes: Vec::new(),
            merges: 0,
        }
    }

    fn key(&self, p: Vec3) -> (i64, i64, i64) {
        (
            (p.x / self.tol_m).round() as i64,
            (p.y / self.tol_m).round() as i64,
            (p.z / self.tol_m).round() as i64,
        )
    }

    /// Snaps `p` to an existing node within `tol_m` or inserts a new deterministic `N{k}` node.
    pub fn get_or_insert(&mut self, p: Vec3) -> String {
        let (gx, gy, gz) = self.key(p);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(list) = self.buckets.get(&(gx + dx, gy + dy, gz + dz)) {
                        for &idx in list {
                            let n = &self.nodes[idx];
                            let d = Vec3::new(n.x_m, n.y_m, n.z_m).distance(p);
                            if d <= self.tol_m && best.is_none_or(|(_, bd)| d < bd) {
                                best = Some((idx, d));
                            }
                        }
                    }
                }
            }
        }
        if let Some((idx, _)) = best {
            self.merges += 1;
            return self.nodes[idx].name.clone();
        }
        let idx = self.nodes.len();
        let name = format!("N{}", idx + 1);
        let id = deterministic_uuid(&format!("NODE:{name}:{:.4}:{:.4}:{:.4}", p.x, p.y, p.z));
        self.nodes.push(SafPointConnection {
            id,
            name: name.clone(),
            x_m: clean_zero(p.x),
            y_m: clean_zero(p.y),
            z_m: clean_zero(p.z),
        });
        self.buckets.entry((gx, gy, gz)).or_default().push(idx);
        name
    }

    pub fn into_nodes(self) -> (Vec<SafPointConnection>, usize) {
        (self.nodes, self.merges)
    }
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() < 1e-12 { 0.0 } else { v }
}

/// Deterministic FNV-1a 128-bit UUIDv5-shaped identifier (zero external deps).
fn deterministic_uuid(seed: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0xaf63_dc4c_8601_ec8c;
    for &b in seed.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b).wrapping_mul(31);
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    let bytes: [u8; 16] = {
        let mut out = [0u8; 16];
        out[..8].copy_from_slice(&h1.to_be_bytes());
        out[8..].copy_from_slice(&h2.to_be_bytes());
        out[6] = (out[6] & 0x0f) | 0x50;
        out[8] = (out[8] & 0x3f) | 0x80;
        out
    };
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// Extracts a deterministic Nemetschek SAF v2.1.0 analytical model from `model`.
pub fn extract_saf_model(model: &BimModel, snap_tol_m: f64, support_type: &str) -> SafModel {
    let mut snapper = NodeSnapper::new(snap_tol_m);
    let mut sections_map: BTreeMap<String, SafCrossSection> = BTreeMap::new();
    let mut curve_members = Vec::new();
    let mut surface_members = Vec::new();
    let mut point_supports = Vec::new();

    let materials = vec![
        SafMaterial {
            id: deterministic_uuid("MAT:CONC_C30_35"),
            name: "CONC_C30_35".into(),
            mat_type: "Concrete".into(),
            subtype: Some("Normal".into()),
            quality: "C30/35".into(),
            unit_mass_kg_m3: 2500.0,
            e_modulus_mpa: 33_000.0,
            g_modulus_mpa: 13_750.0,
            poisson: 0.2,
            thermal_expansion_per_k: 1.0e-5,
        },
        SafMaterial {
            id: deterministic_uuid("MAT:STEEL_S355"),
            name: "STEEL_S355".into(),
            mat_type: "Steel".into(),
            subtype: None,
            quality: "S355".into(),
            unit_mass_kg_m3: 7850.0,
            e_modulus_mpa: 210_000.0,
            g_modulus_mpa: 81_000.0,
            poisson: 0.3,
            thermal_expansion_per_k: 1.2e-5,
        },
    ];

    let mut register_rect_section = |w_m: f64, d_m: f64, mat: &str| -> String {
        let w_mm = (w_m * 1000.0).round() as u32;
        let d_mm = (d_m * 1000.0).round() as u32;
        let name = format!("CS_RECT_{w_mm}x{d_mm}");
        sections_map.entry(name.clone()).or_insert_with(|| {
            let area = w_m * d_m;
            let iy = w_m * d_m.powi(3) / 12.0;
            let iz = d_m * w_m.powi(3) / 12.0;
            SafCrossSection {
                id: deterministic_uuid(&format!("CS:{name}")),
                name: name.clone(),
                material: mat.into(),
                section_type: "Parametric".into(),
                shape: "Rectangle".into(),
                parameters_mm: format!("{d_mm}; {w_mm}"),
                area_m2: area,
                iy_m4: iy,
                iz_m4: iz,
            }
        });
        name
    };

    // 1. Columns -> vertical StructuralCurveMember
    for col in model.columns.values() {
        let z0 = model.level_elevation(&col.base_level).unwrap_or(0.0);
        let z1 = col
            .top_level
            .as_deref()
            .and_then(|tl| model.level_elevation(tl))
            .unwrap_or(z0 + col.height_m);
        let p0 = Vec3::new(col.position.x, col.position.y, z0);
        let p1 = Vec3::new(col.position.x, col.position.y, z1);
        let n0 = snapper.get_or_insert(p0);
        let n1 = snapper.get_or_insert(p1);
        let cs = register_rect_section(col.width_m, col.depth_m, "CONC_C30_35");
        curve_members.push(SafCurveMember {
            id: deterministic_uuid(&format!("COL:{}", col.name)),
            name: col.name.clone(),
            member_type: "Column".into(),
            cross_section: cs,
            nodes: vec![n0.clone(), n1.clone()],
            segments: vec!["Line".into()],
            begin_node: n0,
            end_node: n1,
            length_m: p0.distance(p1),
            geometrical_shape: "Line".into(),
            lcs: "y by vector".into(),
            lcs_rotation_deg: 0.0,
            lcs_vec_x: 0.0,
            lcs_vec_y: 1.0,
            lcs_vec_z: 0.0,
            system_line: "Centre".into(),
            layer: Some(col.base_level.clone()),
        });
    }

    // 2. Beams -> horizontal StructuralCurveMember
    for bm in model.beams.values() {
        let z_base = model.level_elevation(&bm.level).unwrap_or(0.0);
        let p0 = Vec3::new(bm.start.x, bm.start.y, z_base + bm.start.z);
        let p1 = Vec3::new(bm.end.x, bm.end.y, z_base + bm.end.z);
        let n0 = snapper.get_or_insert(p0);
        let n1 = snapper.get_or_insert(p1);
        let cs = register_rect_section(bm.width_m, bm.depth_m, "CONC_C30_35");
        curve_members.push(SafCurveMember {
            id: deterministic_uuid(&format!("BEAM:{}", bm.name)),
            name: bm.name.clone(),
            member_type: "Beam".into(),
            cross_section: cs,
            nodes: vec![n0.clone(), n1.clone()],
            segments: vec!["Line".into()],
            begin_node: n0,
            end_node: n1,
            length_m: p0.distance(p1),
            geometrical_shape: "Line".into(),
            lcs: "z by vector".into(),
            lcs_rotation_deg: 0.0,
            lcs_vec_x: 0.0,
            lcs_vec_y: 0.0,
            lcs_vec_z: 1.0,
            system_line: "Centre".into(),
            layer: Some(bm.level.clone()),
        });
    }

    // 3. Floors / Slabs -> StructuralSurfaceMember (Plate)
    for fl in model.floors.values() {
        if fl.boundary.len() < 3 {
            continue;
        }
        let z = model.level_elevation(&fl.level).unwrap_or(0.0);
        let nodes: Vec<String> = fl
            .boundary
            .iter()
            .map(|p| snapper.get_or_insert(Vec3::new(p.x, p.y, z)))
            .collect();
        let edges = vec!["Line".to_string(); nodes.len()];
        surface_members.push(SafSurfaceMember {
            id: deterministic_uuid(&format!("SLAB:{}", fl.name)),
            name: fl.name.clone(),
            member_type: "Plate".into(),
            material: "CONC_C30_35".into(),
            thickness_type: "Constant".into(),
            thickness_mm: format!("{:.0}", fl.thickness_m * 1000.0),
            system_plane_at: "Top".into(),
            nodes,
            edges,
            area_m2: revcraft_geom::polygon_area_2d(&fl.boundary),
            layer: Some(fl.level.clone()),
            lcs_type: "x by vector".into(),
            lcs_vec_x: 1.0,
            lcs_vec_y: 0.0,
            lcs_vec_z: 0.0,
            lcs_rotation_deg: 0.0,
            analysis_z_ecc_mm: 0.0,
            shape: "Flat".into(),
            behavior_in_analysis: "Isotropic".into(),
        });
    }

    // 4. Structural Walls -> StructuralSurfaceMember (Wall)
    for w in model.walls.values().filter(|w| w.structural) {
        let z0 = model.level_elevation(&w.level).unwrap_or(0.0);
        let z1 = w
            .top_level
            .as_deref()
            .and_then(|tl| model.level_elevation(tl))
            .unwrap_or(z0 + w.height_m);
        let n0 = snapper.get_or_insert(Vec3::new(w.start.x, w.start.y, z0));
        let n1 = snapper.get_or_insert(Vec3::new(w.end.x, w.end.y, z0));
        let n2 = snapper.get_or_insert(Vec3::new(w.end.x, w.end.y, z1));
        let n3 = snapper.get_or_insert(Vec3::new(w.start.x, w.start.y, z1));
        surface_members.push(SafSurfaceMember {
            id: deterministic_uuid(&format!("WALL:{}", w.name)),
            name: w.name.clone(),
            member_type: "Wall".into(),
            material: "CONC_C30_35".into(),
            thickness_type: "Constant".into(),
            thickness_mm: format!("{:.0}", w.thickness_m * 1000.0),
            system_plane_at: "Centre".into(),
            nodes: vec![n0, n1, n2, n3],
            edges: vec!["Line".into(); 4],
            area_m2: w.gross_area_m2(),
            layer: Some(w.level.clone()),
            lcs_type: "x by vector".into(),
            lcs_vec_x: 1.0,
            lcs_vec_y: 0.0,
            lcs_vec_z: 0.0,
            lcs_rotation_deg: 0.0,
            analysis_z_ecc_mm: 0.0,
            shape: if w.curve.is_curved() {
                "Curved"
            } else {
                "Flat"
            }
            .into(),
            behavior_in_analysis: "Isotropic".into(),
        });
    }

    // 5. Foundations -> StructuralPointSupport (In node)
    let is_hinged = support_type.eq_ignore_ascii_case("hinged");
    let sup_label = if is_hinged { "Hinged" } else { "Fixed" };
    let rot_dof = if is_hinged { "Free" } else { "Rigid" };
    for (idx, fd) in model.foundations.values().enumerate() {
        let z = model.level_elevation(&fd.level).unwrap_or(0.0);
        let node = snapper.get_or_insert(Vec3::new(fd.position.x, fd.position.y, z));
        point_supports.push(SafPointSupport {
            id: deterministic_uuid(&format!("SUP:{}", fd.name)),
            name: format!("SUP{}", idx + 1),
            support_type: sup_label.into(),
            boundary_condition: "In node".into(),
            node,
            ux: "Rigid".into(),
            uy: "Rigid".into(),
            uz: "Rigid".into(),
            fix: rot_dof.into(),
            fiy: rot_dof.into(),
            fiz: rot_dof.into(),
        });
    }

    // 6. Default Load Cases (Permanent Self weight + Variable Live)
    let load_cases = vec![
        SafLoadCase {
            id: deterministic_uuid("LC:LC1"),
            name: "LC1".into(),
            description: "Self weight (Dead Load)".into(),
            action_type: "Permanent".into(),
            load_group: "LG1".into(),
            load_type: "Self weight".into(),
            duration: None,
        },
        SafLoadCase {
            id: deterministic_uuid("LC:LC2"),
            name: "LC2".into(),
            description: "Imposed Floor Live Load".into(),
            action_type: "Variable".into(),
            load_group: "LG2".into(),
            load_type: "Standard".into(),
            duration: Some("Medium".into()),
        },
    ];

    let (point_connections, snapped_merges) = snapper.into_nodes();

    SafModel {
        schema_version: "2.1.0".into(),
        units: "SI (m, mm, kg, MPa)".into(),
        snap_tolerance_m: snap_tol_m,
        snapped_merges,
        materials,
        cross_sections: sections_map.into_values().collect(),
        point_connections,
        curve_members,
        surface_members,
        point_supports,
        load_cases,
    }
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Exports the SAF model as a deterministic multi-table CSV bundle (one CSV per SAF Excel sheet).
pub fn saf_to_csv_bundle(saf: &SafModel) -> BTreeMap<String, String> {
    let mut bundle = BTreeMap::new();

    let mut nodes_csv =
        String::from("Name,Coordinate X [m],Coordinate Y [m],Coordinate Z [m],Id\n");
    for n in &saf.point_connections {
        let _ = writeln!(
            nodes_csv,
            "{},{:.4},{:.4},{:.4},{}",
            csv_cell(&n.name),
            n.x_m,
            n.y_m,
            n.z_m,
            csv_cell(&n.id)
        );
    }
    bundle.insert("StructuralPointConnection.csv".into(), nodes_csv);

    let mut mat_csv = String::from(
        "Name,Type,Subtype,Quality,Unit mass [kg/m3],E modulus [MPa],G modulus [MPa],Poisson Coefficient,Thermal expansion [1/K],Id\n",
    );
    for m in &saf.materials {
        let _ = writeln!(
            mat_csv,
            "{},{},{},{},{:.1},{:.1},{:.1},{:.2},{:.2e},{}",
            csv_cell(&m.name),
            csv_cell(&m.mat_type),
            csv_cell(m.subtype.as_deref().unwrap_or("")),
            csv_cell(&m.quality),
            m.unit_mass_kg_m3,
            m.e_modulus_mpa,
            m.g_modulus_mpa,
            m.poisson,
            m.thermal_expansion_per_k,
            csv_cell(&m.id)
        );
    }
    bundle.insert("StructuralMaterial.csv".into(), mat_csv);

    let mut cs_csv = String::from(
        "Name,Material,Cross-section type,Shape,Parameters [mm],A [m2],Iy [m4],Iz [m4],Id\n",
    );
    for cs in &saf.cross_sections {
        let _ = writeln!(
            cs_csv,
            "{},{},{},{},{},{:.6},{:.8},{:.8},{}",
            csv_cell(&cs.name),
            csv_cell(&cs.material),
            csv_cell(&cs.section_type),
            csv_cell(&cs.shape),
            csv_cell(&cs.parameters_mm),
            cs.area_m2,
            cs.iy_m4,
            cs.iz_m4,
            csv_cell(&cs.id)
        );
    }
    bundle.insert("StructuralCrossSection.csv".into(), cs_csv);

    let mut cm_csv = String::from(
        "Name,Type,Cross section,Nodes,Segments,Begin node,End node,Length [m],Geometrical shape,LCS,LCS Rotation [deg],Coordinate X [m],Coordinate Y [m],Coordinate Z [m],System line,Layer,Id\n",
    );
    for c in &saf.curve_members {
        let _ = writeln!(
            cm_csv,
            "{},{},{},{},{},{},{},{:.4},{},{},{:.1},{:.3},{:.3},{:.3},{},{},{}",
            csv_cell(&c.name),
            csv_cell(&c.member_type),
            csv_cell(&c.cross_section),
            csv_cell(&c.nodes.join("; ")),
            csv_cell(&c.segments.join("; ")),
            csv_cell(&c.begin_node),
            csv_cell(&c.end_node),
            c.length_m,
            csv_cell(&c.geometrical_shape),
            csv_cell(&c.lcs),
            c.lcs_rotation_deg,
            c.lcs_vec_x,
            c.lcs_vec_y,
            c.lcs_vec_z,
            csv_cell(&c.system_line),
            csv_cell(c.layer.as_deref().unwrap_or("")),
            csv_cell(&c.id)
        );
    }
    bundle.insert("StructuralCurveMember.csv".into(), cm_csv);

    let mut sm_csv = String::from(
        "Name,Type,Material,Thickness type,Thickness [mm],System plane at,Nodes,Edges,Area [m2],Layer,LCS Type,Coordinate X [m],Coordinate Y [m],Coordinate Z [m],LCS Rotation [deg],Analysis Z Eccentricity [mm],Shape,Behavior in analysis,Id\n",
    );
    for s in &saf.surface_members {
        let _ = writeln!(
            sm_csv,
            "{},{},{},{},{},{},{},{},{:.4},{},{},{:.3},{:.3},{:.3},{:.1},{:.1},{},{},{}",
            csv_cell(&s.name),
            csv_cell(&s.member_type),
            csv_cell(&s.material),
            csv_cell(&s.thickness_type),
            csv_cell(&s.thickness_mm),
            csv_cell(&s.system_plane_at),
            csv_cell(&s.nodes.join("; ")),
            csv_cell(&s.edges.join("; ")),
            s.area_m2,
            csv_cell(s.layer.as_deref().unwrap_or("")),
            csv_cell(&s.lcs_type),
            s.lcs_vec_x,
            s.lcs_vec_y,
            s.lcs_vec_z,
            s.lcs_rotation_deg,
            s.analysis_z_ecc_mm,
            csv_cell(&s.shape),
            csv_cell(&s.behavior_in_analysis),
            csv_cell(&s.id)
        );
    }
    bundle.insert("StructuralSurfaceMember.csv".into(), sm_csv);

    let mut sup_csv = String::from("Name,Type,Boundary condition,Node,ux,uy,uz,fix,fiy,fiz,Id\n");
    for sup in &saf.point_supports {
        let _ = writeln!(
            sup_csv,
            "{},{},{},{},{},{},{},{},{},{},{}",
            csv_cell(&sup.name),
            csv_cell(&sup.support_type),
            csv_cell(&sup.boundary_condition),
            csv_cell(&sup.node),
            csv_cell(&sup.ux),
            csv_cell(&sup.uy),
            csv_cell(&sup.uz),
            csv_cell(&sup.fix),
            csv_cell(&sup.fiy),
            csv_cell(&sup.fiz),
            csv_cell(&sup.id)
        );
    }
    bundle.insert("StructuralPointSupport.csv".into(), sup_csv);

    let mut lc_csv =
        String::from("Name,Description,Action type,Load group,Load type,Duration,Id\n");
    for lc in &saf.load_cases {
        let _ = writeln!(
            lc_csv,
            "{},{},{},{},{},{},{}",
            csv_cell(&lc.name),
            csv_cell(&lc.description),
            csv_cell(&lc.action_type),
            csv_cell(&lc.load_group),
            csv_cell(&lc.load_type),
            csv_cell(lc.duration.as_deref().unwrap_or("")),
            csv_cell(&lc.id)
        );
    }
    bundle.insert("StructuralLoadCase.csv".into(), lc_csv);

    bundle
}

/// Formats a concise Markdown summary of the SAF analytical export.
pub fn saf_to_markdown(saf: &SafModel) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Structural Analytical Format (SAF v{})\n",
        saf.schema_version
    );
    let _ = writeln!(
        out,
        "- **Units**: {}\n- **Node Snap Tolerance**: {:.1} mm ({} snapped node merges)\n",
        saf.units,
        saf.snap_tolerance_m * 1000.0,
        saf.snapped_merges
    );
    let _ = writeln!(out, "| SAF Sheet | Count |");
    let _ = writeln!(out, "|---|---:|");
    let _ = writeln!(
        out,
        "| StructuralPointConnection | {} |",
        saf.point_connections.len()
    );
    let _ = writeln!(out, "| StructuralMaterial | {} |", saf.materials.len());
    let _ = writeln!(
        out,
        "| StructuralCrossSection | {} |",
        saf.cross_sections.len()
    );
    let _ = writeln!(
        out,
        "| StructuralCurveMember | {} |",
        saf.curve_members.len()
    );
    let _ = writeln!(
        out,
        "| StructuralSurfaceMember | {} |",
        saf.surface_members.len()
    );
    let _ = writeln!(
        out,
        "| StructuralPointSupport | {} |",
        saf.point_supports.len()
    );
    let _ = writeln!(out, "| StructuralLoadCase | {} |", saf.load_cases.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use revcraft_bim::{Floor, Foundation, Level, StructuralBeam, StructuralColumn, Wall};
    use revcraft_geom::{Vec2, WallCurve};

    #[test]
    fn saf_node_snapper_merges_within_tolerance_and_preserves_distinct_nodes() {
        let mut snapper = NodeSnapper::new(0.010);
        let a = snapper.get_or_insert(Vec3::new(0.0, 0.0, 0.0));
        let b = snapper.get_or_insert(Vec3::new(0.008, 0.0, 0.0));
        let c = snapper.get_or_insert(Vec3::new(0.015, 0.0, 0.0));
        assert_eq!(a, b);
        assert_ne!(a, c);
        let (nodes, merges) = snapper.into_nodes();
        assert_eq!(nodes.len(), 2);
        assert_eq!(merges, 1);
    }

    #[test]
    fn saf_extracts_deterministic_1_bay_structural_frame() {
        let mut m = BimModel::default();
        m.levels.insert(
            "L1".into(),
            Level {
                id: 1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        m.levels.insert(
            "L2".into(),
            Level {
                id: 2,
                name: "L2".into(),
                elevation_m: 3.5,
            },
        );
        for (i, &(x, y)) in [(0.0, 0.0), (6.0, 0.0), (6.0, 6.0), (0.0, 6.0)]
            .iter()
            .enumerate()
        {
            let cname = format!("C{}", i + 1);
            m.columns.insert(
                cname.clone(),
                StructuralColumn {
                    id: 10 + i as u64,
                    name: cname.clone(),
                    mark: cname,
                    base_level: "L1".into(),
                    top_level: Some("L2".into()),
                    position: Vec2::new(x, y),
                    width_m: 0.4,
                    depth_m: 0.4,
                    height_m: 3.5,
                    circular: false,
                    material: "Concrete".into(),
                    phase: "New Construction".into(),
                },
            );
            let fname = format!("F{}", i + 1);
            m.foundations.insert(
                fname.clone(),
                Foundation {
                    id: 20 + i as u64,
                    name: fname,
                    level: "L1".into(),
                    position: Vec2::new(x, y),
                    width_m: 1.5,
                    length_m: 1.5,
                    depth_m: 0.5,
                    material: "Concrete".into(),
                    phase: "New Construction".into(),
                },
            );
        }
        m.beams.insert(
            "B1".into(),
            StructuralBeam {
                id: 30,
                name: "B1".into(),
                mark: "B1".into(),
                level: "L2".into(),
                start: Vec3::new(0.0, 0.0, 0.0),
                end: Vec3::new(6.0, 0.0, 0.0),
                width_m: 0.3,
                depth_m: 0.5,
                profile: "300x500".into(),
                material: "Concrete".into(),
                phase: "New Construction".into(),
            },
        );
        m.floors.insert(
            "S1".into(),
            Floor {
                id: 40,
                name: "S1".into(),
                level: "L2".into(),
                boundary: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(6.0, 0.0),
                    Vec2::new(6.0, 6.0),
                    Vec2::new(0.0, 6.0),
                ],
                thickness_m: 0.2,
                assembly_type: "ConcreteSlab".into(),
                structural: true,
                phase: "New Construction".into(),
            },
        );
        m.walls.insert(
            "SW1".into(),
            Wall {
                id: 50,
                name: "SW1".into(),
                mark: "SW1".into(),
                level: "L1".into(),
                top_level: Some("L2".into()),
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(6.0, 0.0),
                curve: WallCurve::Line,
                height_m: 3.5,
                thickness_m: 0.25,
                assembly_type: "ShearWall".into(),
                is_curtain: false,
                structural: true,
                phase: "New Construction".into(),
                workset: "Structure".into(),
                params: BTreeMap::new(),
            },
        );

        let saf1 = extract_saf_model(&m, 0.010, "fixed");
        let saf2 = extract_saf_model(&m, 0.010, "fixed");
        assert_eq!(saf1, saf2);
        assert_eq!(saf1.point_connections.len(), 8);
        assert_eq!(saf1.curve_members.len(), 5);
        assert_eq!(saf1.surface_members.len(), 2);
        assert_eq!(saf1.point_supports.len(), 4);
        assert_eq!(saf1.load_cases.len(), 2);

        let csvs = saf_to_csv_bundle(&saf1);
        assert_eq!(csvs.len(), 7);
        assert!(csvs["StructuralCurveMember.csv"].contains("Column"));
        assert!(csvs["StructuralSurfaceMember.csv"].contains("Plate"));
    }
}
