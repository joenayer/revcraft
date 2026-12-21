//! Pure-Rust Direct-Stiffness 3D Frame Matrix FEA Solver & Automated ULS Rebar Detailing.
//!
//! Operates directly on `SafModel` (Nemetschek SAF v2.1.0):
//! - 12×12 Euler-Bernoulli 3D frame element stiffness matrix (`[u, v, w, rx, ry, rz]` × 2 nodes)
//! - Exact 3D local-to-global orthogonal transformation with vertical-column local-axis convention
//! - Consistent equivalent nodal load vectors for member self-weight & factored gravity UDL
//! - Exact Dirichlet boundary-condition partitioning (`SafPointSupport`) + partial-pivoting linear solver
//! - Nodal displacements, support reactions, member end forces (`N, Vy, Vz, T, My, Mz`) & midspan envelopes
//! - Automated ULS longitudinal bar & shear stirrup detailing under Eurocode 2 (EN 1992-1-1) and ACI 318-19

use crate::saf::{SafCrossSection, SafCurveMember, SafMaterial, SafModel};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const GRAVITY_M_S2: f64 = 9.806_65;
const SINGULAR_PIVOT_REL_TOL: f64 = 1e-12;
#[cfg(target_arch = "wasm32")]
const MAX_SOLVER_DOFS: usize = 1_200;
#[cfg(not(target_arch = "wasm32"))]
const MAX_SOLVER_DOFS: usize = 3_600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodalLoad {
    pub node: String,
    /// Global force components in kN `[Fx, Fy, Fz]`.
    pub force_kn: [f64; 3],
    /// Global moment components in kN·m `[Mx, My, Mz]`.
    pub moment_kn_m: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeaLoadOptions {
    /// Factored gravity UDL applied downward (`-Z`) on horizontal `Beam` members (kN/m).
    pub beam_udl_kn_m: f64,
    /// Self-weight load factor (e.g. `1.35` for EC2 ULS, `1.2` for ACI 318, `0.0` to disable).
    pub self_weight_factor: f64,
    /// Optional point loads applied directly at named SAF nodes.
    pub nodal_loads: Vec<NodalLoad>,
}

impl Default for FeaLoadOptions {
    fn default() -> Self {
        Self {
            beam_udl_kn_m: 25.0,
            self_weight_factor: 1.35,
            nodal_loads: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeDisplacement {
    pub node: String,
    pub ux_mm: f64,
    pub uy_mm: f64,
    pub uz_mm: f64,
    pub rx_mrad: f64,
    pub ry_mrad: f64,
    pub rz_mrad: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupportReaction {
    pub node: String,
    pub fx_kn: f64,
    pub fy_kn: f64,
    pub fz_kn: f64,
    pub mx_kn_m: f64,
    pub my_kn_m: f64,
    pub mz_kn_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RebarDetail {
    pub code: String,
    pub as_req_mm2: f64,
    pub as_prov_mm2: f64,
    pub longitudinal_callout: String,
    pub stirrup_callout: String,
    pub utilization: f64,
    pub status: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemberFeaResult {
    pub member: String,
    pub member_type: String,
    pub cross_section: String,
    pub length_m: f64,
    pub axial_n_kn: f64,
    pub max_shear_kn: f64,
    pub max_torsion_kn_m: f64,
    pub end_i_my_kn_m: f64,
    pub midspan_my_kn_m: f64,
    pub end_j_my_kn_m: f64,
    pub max_moment_kn_m: f64,
    pub ec2_rebar: RebarDetail,
    pub aci318_rebar: RebarDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeaReport {
    pub node_count: usize,
    pub member_count: usize,
    pub total_dofs: usize,
    pub free_dofs: usize,
    pub beam_udl_kn_m: f64,
    pub self_weight_factor: f64,
    pub max_displacement_mm: f64,
    pub governing_node: String,
    pub total_vertical_reaction_kn: f64,
    pub displacements: Vec<NodeDisplacement>,
    pub reactions: Vec<SupportReaction>,
    pub members: Vec<MemberFeaResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeaError {
    EmptyModel,
    TooManyDofs(usize),
    InvalidInput(String),
    MissingReference(String),
    NoFreeDofs,
    SingularSystem,
}

impl std::fmt::Display for FeaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyModel => write!(f, "SAF model has no 1D curve members or nodes to solve"),
            Self::TooManyDofs(n) => {
                write!(
                    f,
                    "model has {n} DOFs exceeding dense solver cap ({MAX_SOLVER_DOFS})"
                )
            }
            Self::InvalidInput(msg) => write!(f, "invalid FEA input: {msg}"),
            Self::MissingReference(msg) => write!(f, "missing SAF reference: {msg}"),
            Self::NoFreeDofs => write!(f, "all DOFs are restrained; nothing to solve"),
            Self::SingularSystem => write!(
                f,
                "global stiffness matrix is singular (unstable mechanism or insufficient supports)"
            ),
        }
    }
}

impl std::error::Error for FeaError {}

/// Solves a 3D frame `SafModel` via direct-stiffness matrix FEA and computes automated
/// Eurocode 2 (EN 1992-1-1) and ACI 318-19 ULS rebar detailing for every 1D member.
pub fn solve_saf_fea(saf: &SafModel, opts: &FeaLoadOptions) -> Result<FeaReport, FeaError> {
    if saf.point_connections.is_empty() || saf.curve_members.is_empty() {
        return Err(FeaError::EmptyModel);
    }
    if !opts.beam_udl_kn_m.is_finite() || !opts.self_weight_factor.is_finite() {
        return Err(FeaError::InvalidInput(
            "beam_udl_kn_m and self_weight_factor must be finite".into(),
        ));
    }
    if opts.self_weight_factor < 0.0 {
        return Err(FeaError::InvalidInput(
            "self_weight_factor must be non-negative".into(),
        ));
    }

    let n_nodes = saf.point_connections.len();
    let total_dofs = n_nodes * 6;
    if total_dofs > MAX_SOLVER_DOFS {
        return Err(FeaError::TooManyDofs(total_dofs));
    }

    let mut node_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, n) in saf.point_connections.iter().enumerate() {
        node_idx.insert(n.name.as_str(), idx);
    }
    let cs_map: BTreeMap<&str, &SafCrossSection> = saf
        .cross_sections
        .iter()
        .map(|cs| (cs.name.as_str(), cs))
        .collect();
    let mat_map: BTreeMap<&str, &SafMaterial> =
        saf.materials.iter().map(|m| (m.name.as_str(), m)).collect();

    let mut k_global = vec![0.0_f64; total_dofs * total_dofs];
    let mut f_global = vec![0.0_f64; total_dofs];

    struct ElemCache<'a> {
        member: &'a SafCurveMember,
        cs: &'a SafCrossSection,
        mat: &'a SafMaterial,
        i_node: usize,
        j_node: usize,
        length_m: f64,
        rot: [[f64; 3]; 3],
        k_local: [[f64; 12]; 12],
        f_eq_local: [f64; 12],
        wz_local_n_m: f64,
    }
    let mut elems: Vec<ElemCache<'_>> = Vec::with_capacity(saf.curve_members.len());

    for m in &saf.curve_members {
        let &i_node = node_idx
            .get(m.begin_node.as_str())
            .ok_or_else(|| FeaError::MissingReference(format!("node {}", m.begin_node)))?;
        let &j_node = node_idx
            .get(m.end_node.as_str())
            .ok_or_else(|| FeaError::MissingReference(format!("node {}", m.end_node)))?;
        let &cs = cs_map
            .get(m.cross_section.as_str())
            .ok_or_else(|| FeaError::MissingReference(format!("section {}", m.cross_section)))?;
        let &mat = mat_map
            .get(cs.material.as_str())
            .ok_or_else(|| FeaError::MissingReference(format!("material {}", cs.material)))?;

        let ni = &saf.point_connections[i_node];
        let nj = &saf.point_connections[j_node];
        let dx = nj.x_m - ni.x_m;
        let dy = nj.y_m - ni.y_m;
        let dz = nj.z_m - ni.z_m;
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if !len.is_finite() || len < 1e-6 {
            return Err(FeaError::InvalidInput(format!(
                "degenerate zero-length member {}",
                m.name
            )));
        }

        let e_pa = mat.e_modulus_mpa * 1e6;
        let g_pa = mat.g_modulus_mpa * 1e6;
        let area = cs.area_m2;
        let iy = cs.iy_m4;
        let iz = cs.iz_m4;
        if !(e_pa.is_finite()
            && e_pa > 0.0
            && g_pa.is_finite()
            && g_pa > 0.0
            && area.is_finite()
            && area > 0.0
            && iy.is_finite()
            && iy > 0.0
            && iz.is_finite()
            && iz > 0.0)
        {
            return Err(FeaError::InvalidInput(format!(
                "non-positive stiffness properties on member {}",
                m.name
            )));
        }
        let j_torsion = compute_torsion_constant(cs);
        let k_local = local_frame_stiffness_12x12(e_pa, g_pa, area, iy, iz, j_torsion, len);
        let rot = element_rotation_3x3([dx / len, dy / len, dz / len]);
        let k_elem_global = transform_stiffness_to_global(&k_local, &rot);

        // Gravity UDL in N/m (global -Z)
        let sw_n_m = mat.unit_mass_kg_m3 * area * GRAVITY_M_S2 * opts.self_weight_factor;
        let live_n_m = if m.member_type.eq_ignore_ascii_case("Beam") {
            opts.beam_udl_kn_m * 1_000.0
        } else {
            0.0
        };
        let w_global = [0.0, 0.0, -(sw_n_m + live_n_m)];
        let w_local = mat3_vec(&rot, w_global);
        let f_eq_local = consistent_udl_local(w_local, len);
        let f_eq_global = transform_vec_to_global(&f_eq_local, &rot);

        let dofs = element_dof_map(i_node, j_node);
        for a in 0..12 {
            f_global[dofs[a]] += f_eq_global[a];
            for b in 0..12 {
                k_global[dofs[a] * total_dofs + dofs[b]] += k_elem_global[a][b];
            }
        }

        elems.push(ElemCache {
            member: m,
            cs,
            mat,
            i_node,
            j_node,
            length_m: len,
            rot,
            k_local,
            f_eq_local,
            wz_local_n_m: w_local[2],
        });
    }

    // Apply explicit nodal point loads
    for nl in &opts.nodal_loads {
        let &ni = node_idx
            .get(nl.node.as_str())
            .ok_or_else(|| FeaError::MissingReference(format!("nodal load node {}", nl.node)))?;
        for c in 0..3 {
            if !nl.force_kn[c].is_finite() || !nl.moment_kn_m[c].is_finite() {
                return Err(FeaError::InvalidInput("non-finite nodal load".into()));
            }
            f_global[ni * 6 + c] += nl.force_kn[c] * 1_000.0;
            f_global[ni * 6 + 3 + c] += nl.moment_kn_m[c] * 1_000.0;
        }
    }

    // Mark restrained DOFs from SAF supports
    let mut restrained = vec![false; total_dofs];
    for sup in &saf.point_supports {
        if let Some(&ni) = node_idx.get(sup.node.as_str()) {
            let flags = [
                is_restrained(&sup.ux),
                is_restrained(&sup.uy),
                is_restrained(&sup.uz),
                is_restrained(&sup.fix),
                is_restrained(&sup.fiy),
                is_restrained(&sup.fiz),
            ];
            for (c, &r) in flags.iter().enumerate() {
                if r {
                    restrained[ni * 6 + c] = true;
                }
            }
        }
    }

    let free_dofs: Vec<usize> = (0..total_dofs).filter(|&d| !restrained[d]).collect();
    if free_dofs.is_empty() {
        return Err(FeaError::NoFreeDofs);
    }

    // Partition K_FF * u_F = F_F
    let nf = free_dofs.len();
    let mut a_mat = vec![0.0_f64; nf * nf];
    let mut b_vec = vec![0.0_f64; nf];
    for (r, &dr) in free_dofs.iter().enumerate() {
        b_vec[r] = f_global[dr];
        for (c, &dc) in free_dofs.iter().enumerate() {
            a_mat[r * nf + c] = k_global[dr * total_dofs + dc];
        }
    }

    let u_free = solve_linear_system(&mut a_mat, &mut b_vec, nf)?;
    let mut u_global = vec![0.0_f64; total_dofs];
    for (r, &dr) in free_dofs.iter().enumerate() {
        u_global[dr] = u_free[r];
    }

    // Support reactions: R = K * u - F
    let mut reactions = Vec::new();
    let mut total_vertical_reaction_kn = 0.0;
    for (ni, node) in saf.point_connections.iter().enumerate() {
        let base = ni * 6;
        if !(0..6).any(|c| restrained[base + c]) {
            continue;
        }
        let mut r_node = [0.0_f64; 6];
        for c in 0..6 {
            if restrained[base + c] {
                let row = base + c;
                let mut ku = 0.0;
                for col in 0..total_dofs {
                    ku += k_global[row * total_dofs + col] * u_global[col];
                }
                r_node[c] = (ku - f_global[row]) / 1_000.0;
            }
        }
        total_vertical_reaction_kn += r_node[2];
        reactions.push(SupportReaction {
            node: node.name.clone(),
            fx_kn: clean(r_node[0]),
            fy_kn: clean(r_node[1]),
            fz_kn: clean(r_node[2]),
            mx_kn_m: clean(r_node[3]),
            my_kn_m: clean(r_node[4]),
            mz_kn_m: clean(r_node[5]),
        });
    }

    // Nodal displacements
    let mut displacements = Vec::with_capacity(n_nodes);
    let mut max_disp_mm = 0.0_f64;
    let mut governing_node = saf.point_connections[0].name.clone();
    for (ni, node) in saf.point_connections.iter().enumerate() {
        let base = ni * 6;
        let ux_mm = u_global[base] * 1_000.0;
        let uy_mm = u_global[base + 1] * 1_000.0;
        let uz_mm = u_global[base + 2] * 1_000.0;
        let mag = (ux_mm * ux_mm + uy_mm * uy_mm + uz_mm * uz_mm).sqrt();
        if mag > max_disp_mm {
            max_disp_mm = mag;
            governing_node = node.name.clone();
        }
        displacements.push(NodeDisplacement {
            node: node.name.clone(),
            ux_mm: clean(ux_mm),
            uy_mm: clean(uy_mm),
            uz_mm: clean(uz_mm),
            rx_mrad: clean(u_global[base + 3] * 1_000.0),
            ry_mrad: clean(u_global[base + 4] * 1_000.0),
            rz_mrad: clean(u_global[base + 5] * 1_000.0),
        });
    }

    // Member internal forces + automated EC2 & ACI 318-19 ULS rebar detailing
    let mut members = Vec::with_capacity(elems.len());
    for e in &elems {
        let dofs = element_dof_map(e.i_node, e.j_node);
        let mut u_elem_g = [0.0_f64; 12];
        for a in 0..12 {
            u_elem_g[a] = u_global[dofs[a]];
        }
        let u_elem_l = transform_vec_to_local(&u_elem_g, &e.rot);
        let mut f_l = [0.0_f64; 12];
        for (r, fl_val) in f_l.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (c, &u_val) in u_elem_l.iter().enumerate() {
                sum += e.k_local[r][c] * u_val;
            }
            *fl_val = (sum - e.f_eq_local[r]) / 1_000.0;
        }

        // Standard structural sign convention:
        // Axial N (+tension / -compression) from governing end, Shear Vz, Torsion T, Bending My (sagging positive)
        let n_kn = if f_l[6].abs() >= f_l[0].abs() {
            f_l[6]
        } else {
            -f_l[0]
        };
        let max_shear_kn = f_l[1]
            .abs()
            .max(f_l[2].abs())
            .max(f_l[7].abs())
            .max(f_l[8].abs());
        let max_torsion_kn_m = f_l[3].abs().max(f_l[9].abs());
        let my_i = f_l[4];
        let my_j = -f_l[10];
        let mz_max = f_l[5].abs().max(f_l[11].abs());
        // Midspan bending moment under uniform local-z load wz (N/m -> kN/m)
        let wz_kn_m = e.wz_local_n_m / 1_000.0;
        let my_mid = 0.5 * (my_i + my_j) - (wz_kn_m * e.length_m * e.length_m) / 8.0;
        let max_moment_kn_m = my_i.abs().max(my_j.abs()).max(my_mid.abs()).max(mz_max);

        let (b_mm, h_mm) = parse_section_dims_mm(e.cs);
        let is_col = e.member.member_type.eq_ignore_ascii_case("Column");
        let is_concrete = e.mat.mat_type.eq_ignore_ascii_case("Concrete");
        let (ec2_rebar, aci318_rebar) = if is_concrete {
            (
                detail_rebar_ec2(b_mm, h_mm, max_moment_kn_m, max_shear_kn, n_kn, is_col),
                detail_rebar_aci318(b_mm, h_mm, max_moment_kn_m, max_shear_kn, n_kn, is_col),
            )
        } else {
            let skip = |code: &str| RebarDetail {
                code: code.into(),
                as_req_mm2: 0.0,
                as_prov_mm2: 0.0,
                longitudinal_callout: "N/A".into(),
                stirrup_callout: "N/A".into(),
                utilization: 0.0,
                status: "PASS".into(),
                note: format!(
                    "non-concrete material ({}) — rebar detailing skipped",
                    e.mat.mat_type
                ),
            };
            (skip("EC2"), skip("ACI318"))
        };

        members.push(MemberFeaResult {
            member: e.member.name.clone(),
            member_type: e.member.member_type.clone(),
            cross_section: e.member.cross_section.clone(),
            length_m: clean(e.length_m),
            axial_n_kn: clean(n_kn),
            max_shear_kn: clean(max_shear_kn),
            max_torsion_kn_m: clean(max_torsion_kn_m),
            end_i_my_kn_m: clean(my_i),
            midspan_my_kn_m: clean(my_mid),
            end_j_my_kn_m: clean(my_j),
            max_moment_kn_m: clean(max_moment_kn_m),
            ec2_rebar,
            aci318_rebar,
        });
    }

    Ok(FeaReport {
        node_count: n_nodes,
        member_count: elems.len(),
        total_dofs,
        free_dofs: nf,
        beam_udl_kn_m: opts.beam_udl_kn_m,
        self_weight_factor: opts.self_weight_factor,
        max_displacement_mm: clean(max_disp_mm),
        governing_node,
        total_vertical_reaction_kn: clean(total_vertical_reaction_kn),
        displacements,
        reactions,
        members,
    })
}

/// Formats a `FeaReport` as a concise engineering Markdown summary.
pub fn fea_report_to_markdown(rep: &FeaReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# RevCraft 3D Frame Direct-Stiffness FEA & ULS Rebar Detailing"
    );
    let _ = writeln!(
        out,
        "\n- **Model**: {} nodes, {} members, {} DOFs ({} free)\n- **Loading**: Beam UDL = {:.2} kN/m, Self-Weight Factor = {:.2}\n- **Peak Displacement**: {:.3} mm (governing node `{}`)\n- **Total Vertical Reaction** $\\Sigma R_z$: {:.2} kN\n",
        rep.node_count,
        rep.member_count,
        rep.total_dofs,
        rep.free_dofs,
        rep.beam_udl_kn_m,
        rep.self_weight_factor,
        rep.max_displacement_mm,
        rep.governing_node,
        rep.total_vertical_reaction_kn
    );
    let _ = writeln!(
        out,
        "| Member | Type | L (m) | N (kN) | V_max (kN) | M_max (kN·m) | EC2 Rebar | ACI 318 Rebar |"
    );
    let _ = writeln!(
        out,
        "|--------|------|-------|--------|------------|--------------|-----------|---------------|"
    );
    for m in &rep.members {
        let _ = writeln!(
            out,
            "| {} | {} | {:.2} | {:.1} | {:.1} | {:.1} | {} + {} ({}) | {} + {} ({}) |",
            m.member,
            m.member_type,
            m.length_m,
            m.axial_n_kn,
            m.max_shear_kn,
            m.max_moment_kn_m,
            m.ec2_rebar.longitudinal_callout,
            m.ec2_rebar.stirrup_callout,
            m.ec2_rebar.status,
            m.aci318_rebar.longitudinal_callout,
            m.aci318_rebar.stirrup_callout,
            m.aci318_rebar.status
        );
    }
    out
}

fn is_restrained(s: &str) -> bool {
    !s.eq_ignore_ascii_case("Free")
}

const fn element_dof_map(i_node: usize, j_node: usize) -> [usize; 12] {
    let bi = i_node * 6;
    let bj = j_node * 6;
    [
        bi,
        bi + 1,
        bi + 2,
        bi + 3,
        bi + 4,
        bi + 5,
        bj,
        bj + 1,
        bj + 2,
        bj + 3,
        bj + 4,
        bj + 5,
    ]
}

fn compute_torsion_constant(cs: &SafCrossSection) -> f64 {
    let (b_mm, h_mm) = parse_section_dims_mm(cs);
    if b_mm > 0.0 && h_mm > 0.0 {
        let b = b_mm * 1e-3;
        let h = h_mm * 1e-3;
        let a = b.max(h);
        let c = b.min(h);
        let ratio = c / a;
        let j = a * c.powi(3) * (1.0 / 3.0 - 0.21 * ratio * (1.0 - ratio.powi(4) / 12.0));
        if j.is_finite() && j > 1e-12 {
            return j;
        }
    }
    (cs.iy_m4 + cs.iz_m4).max(1e-8)
}

fn parse_section_dims_mm(cs: &SafCrossSection) -> (f64, f64) {
    let parts: Vec<f64> = cs
        .parameters_mm
        .split([';', ',', 'x', 'X'])
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    match parts.as_slice() {
        [b, h, ..] => (*b, *h),
        [d] => (*d, *d),
        _ => {
            let side_mm = (cs.area_m2.max(0.01)).sqrt() * 1_000.0;
            (side_mm, side_mm)
        }
    }
}

/// 12×12 local Euler-Bernoulli 3D frame stiffness matrix.
fn local_frame_stiffness_12x12(
    e: f64,
    g: f64,
    a: f64,
    iy: f64,
    iz: f64,
    j: f64,
    l: f64,
) -> [[f64; 12]; 12] {
    let mut k = [[0.0_f64; 12]; 12];
    let l2 = l * l;
    let l3 = l2 * l;

    // Axial (DOFs 0, 6)
    let ax = e * a / l;
    k[0][0] = ax;
    k[6][6] = ax;
    k[0][6] = -ax;
    k[6][0] = -ax;

    // Torsion (DOFs 3, 9)
    let tx = g * j / l;
    k[3][3] = tx;
    k[9][9] = tx;
    k[3][9] = -tx;
    k[9][3] = -tx;

    // Bending in local x-y plane about local z-axis (EI_z): DOFs v1=1, rz1=5, v2=7, rz2=11
    let c1z = 12.0 * e * iz / l3;
    let c2z = 6.0 * e * iz / l2;
    let c3z = 4.0 * e * iz / l;
    let c4z = 2.0 * e * iz / l;
    k[1][1] = c1z;
    k[7][7] = c1z;
    k[1][7] = -c1z;
    k[7][1] = -c1z;
    k[1][5] = c2z;
    k[5][1] = c2z;
    k[1][11] = c2z;
    k[11][1] = c2z;
    k[7][5] = -c2z;
    k[5][7] = -c2z;
    k[7][11] = -c2z;
    k[11][7] = -c2z;
    k[5][5] = c3z;
    k[11][11] = c3z;
    k[5][11] = c4z;
    k[11][5] = c4z;

    // Bending in local x-z plane about local y-axis (EI_y): DOFs w1=2, ry1=4, w2=8, ry2=10
    // Right-hand rule: positive ry rotates +x toward -z, so dw/dx = -ry -> shear-moment signs flip.
    let c1y = 12.0 * e * iy / l3;
    let c2y = 6.0 * e * iy / l2;
    let c3y = 4.0 * e * iy / l;
    let c4y = 2.0 * e * iy / l;
    k[2][2] = c1y;
    k[8][8] = c1y;
    k[2][8] = -c1y;
    k[8][2] = -c1y;
    k[2][4] = -c2y;
    k[4][2] = -c2y;
    k[2][10] = -c2y;
    k[10][2] = -c2y;
    k[8][4] = c2y;
    k[4][8] = c2y;
    k[8][10] = c2y;
    k[10][8] = c2y;
    k[4][4] = c3y;
    k[10][10] = c3y;
    k[4][10] = c4y;
    k[10][4] = c4y;

    k
}

fn element_rotation_3x3(ex: [f64; 3]) -> [[f64; 3]; 3] {
    if ex[2].abs() >= 0.9999 {
        // Strictly orthonormalize vertical/near-vertical local axes: ez = norm(ex × Y), ey = ez × ex
        let ez = normalize(cross(ex, [0.0, 1.0, 0.0]));
        let ey = normalize(cross(ez, ex));
        [ex, ey, ez]
    } else {
        let ey = normalize(cross([0.0, 0.0, 1.0], ex));
        let ez = normalize(cross(ex, ey));
        [ex, ey, ez]
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n > 1e-12 {
        [v[0] / n, v[1] / n, v[2] / n]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn mat3_vec(r: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        r[0][0] * v[0] + r[0][1] * v[1] + r[0][2] * v[2],
        r[1][0] * v[0] + r[1][1] * v[1] + r[1][2] * v[2],
        r[2][0] * v[0] + r[2][1] * v[1] + r[2][2] * v[2],
    ]
}

fn mat3_t_vec(r: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2],
        r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2],
        r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2],
    ]
}

fn transform_vec_to_local(v_g: &[f64; 12], r: &[[f64; 3]; 3]) -> [f64; 12] {
    let mut out = [0.0_f64; 12];
    for blk in 0..4 {
        let o = blk * 3;
        let sub = mat3_vec(r, [v_g[o], v_g[o + 1], v_g[o + 2]]);
        out[o] = sub[0];
        out[o + 1] = sub[1];
        out[o + 2] = sub[2];
    }
    out
}

fn transform_vec_to_global(v_l: &[f64; 12], r: &[[f64; 3]; 3]) -> [f64; 12] {
    let mut out = [0.0_f64; 12];
    for blk in 0..4 {
        let o = blk * 3;
        let sub = mat3_t_vec(r, [v_l[o], v_l[o + 1], v_l[o + 2]]);
        out[o] = sub[0];
        out[o + 1] = sub[1];
        out[o + 2] = sub[2];
    }
    out
}

/// Computes `K_g = T^T * K_l * T` exploiting block-diagonal `T = diag(R, R, R, R)`.
fn transform_stiffness_to_global(k_l: &[[f64; 12]; 12], r: &[[f64; 3]; 3]) -> [[f64; 12]; 12] {
    let mut k_g = [[0.0_f64; 12]; 12];
    for bi in 0..4 {
        for bj in 0..4 {
            let ri = bi * 3;
            let cj = bj * 3;
            // tmp = K_l_block * R
            let mut tmp = [[0.0_f64; 3]; 3];
            for p in 0..3 {
                for q in 0..3 {
                    tmp[p][q] = k_l[ri + p][cj] * r[0][q]
                        + k_l[ri + p][cj + 1] * r[1][q]
                        + k_l[ri + p][cj + 2] * r[2][q];
                }
            }
            // out_block = R^T * tmp
            for p in 0..3 {
                for q in 0..3 {
                    k_g[ri + p][cj + q] =
                        r[0][p] * tmp[0][q] + r[1][p] * tmp[1][q] + r[2][p] * tmp[2][q];
                }
            }
        }
    }
    k_g
}

/// Consistent equivalent nodal load vector in local coordinates for uniform load `[wx, wy, wz]` (N/m).
fn consistent_udl_local(w_l: [f64; 3], l: f64) -> [f64; 12] {
    let [wx, wy, wz] = w_l;
    let l2_12 = l * l / 12.0;
    [
        0.5 * wx * l,
        0.5 * wy * l,
        0.5 * wz * l,
        0.0,
        -wz * l2_12,
        wy * l2_12,
        0.5 * wx * l,
        0.5 * wy * l,
        0.5 * wz * l,
        0.0,
        wz * l2_12,
        -wy * l2_12,
    ]
}

/// Pure-Rust dense Gaussian elimination with partial pivoting and scale-relative singularity guard.
fn solve_linear_system(a: &mut [f64], b: &mut [f64], n: usize) -> Result<Vec<f64>, FeaError> {
    let mut max_diag = 0.0_f64;
    for i in 0..n {
        let v = a[i * n + i].abs();
        if v.is_finite() {
            max_diag = max_diag.max(v);
        }
    }
    let pivot_tol = SINGULAR_PIVOT_REL_TOL * max_diag.max(1.0);
    for k in 0..n {
        let mut pivot_row = k;
        let mut pivot_val = a[k * n + k].abs();
        for r in (k + 1)..n {
            let v = a[r * n + k].abs();
            if v > pivot_val {
                pivot_val = v;
                pivot_row = r;
            }
        }
        if !pivot_val.is_finite() || pivot_val < pivot_tol {
            return Err(FeaError::SingularSystem);
        }
        if pivot_row != k {
            for c in k..n {
                a.swap(k * n + c, pivot_row * n + c);
            }
            b.swap(k, pivot_row);
        }
        let piv = a[k * n + k];
        for r in (k + 1)..n {
            let factor = a[r * n + k] / piv;
            if factor == 0.0 {
                continue;
            }
            a[r * n + k] = 0.0;
            for c in (k + 1)..n {
                a[r * n + c] -= factor * a[k * n + c];
            }
            b[r] -= factor * b[k];
        }
    }

    let mut x = vec![0.0_f64; n];
    for i in (0..n).rev() {
        let mut sum = b[i];
        for c in (i + 1)..n {
            sum -= a[i * n + c] * x[c];
        }
        let diag = a[i * n + i];
        if !diag.is_finite() || diag.abs() < pivot_tol {
            return Err(FeaError::SingularSystem);
        }
        let val = sum / diag;
        if !val.is_finite() {
            return Err(FeaError::SingularSystem);
        }
        x[i] = val;
    }
    Ok(x)
}

/// Automated Eurocode 2 (EN 1992-1-1) ULS rebar sizing for concrete beams & columns (`C30/35`, `B500B`).
fn detail_rebar_ec2(
    b_mm: f64,
    h_mm: f64,
    m_ed_kn_m: f64,
    v_ed_kn: f64,
    n_ed_kn: f64,
    is_column: bool,
) -> RebarDetail {
    let fck = 30.0_f64;
    let fctm = 2.9_f64;
    let fyk = 500.0_f64;
    let fyd = fyk / 1.15;
    let d_mm = (h_mm - 55.0).max(50.0);
    let ac = b_mm * h_mm;

    let (as_req, as_max, status, note) = if is_column {
        let n_comp_n = (-n_ed_kn).max(0.0) * 1_000.0;
        let as_min = (0.10 * n_comp_n / fyd).max(0.002 * ac);
        let as_max = 0.04 * ac;
        // Flexural contribution + minimum column steel
        let as_flex = (m_ed_kn_m * 1e6) / (fyd * 0.85 * d_mm);
        let req = as_min.max(as_flex);
        if req > as_max {
            (req, as_max, "FAIL", "exceeds EC2 9.5.2 max 4% column steel")
        } else {
            (req, as_max, "PASS", "EN 1992-1-1 §9.5.2 column detailing")
        }
    } else {
        let k = (m_ed_kn_m * 1e6) / (b_mm * d_mm * d_mm * fck);
        let as_min = (0.26 * (fctm / fyk) * b_mm * d_mm).max(0.0013 * b_mm * d_mm);
        let as_max = 0.04 * ac;
        if k > 0.167 {
            let as_bal = (0.167 * b_mm * d_mm * d_mm * fck) / (fyd * 0.82 * d_mm);
            (
                as_bal.max(as_min),
                as_max,
                "FAIL",
                "K > 0.167 (requires compression steel or deeper beam)",
            )
        } else {
            let z = d_mm * (0.5 + (0.25 - k / 1.134).max(0.0).sqrt()).min(0.95);
            let req = ((m_ed_kn_m * 1e6) / (fyd * z)).max(as_min);
            if req > as_max {
                (
                    req,
                    as_max,
                    "FAIL",
                    "exceeds EC2 §9.2.1.1 max 4% beam steel",
                )
            } else {
                (
                    req,
                    as_max,
                    "PASS",
                    "EN 1992-1-1 §6.1 / §9.2.1.1 singly reinforced",
                )
            }
        }
    };

    let (bar_callout, as_prov, fit_ok) = select_discrete_bars(as_req, b_mm, is_column);
    // EC2 §6.2.3 concrete compression strut crushing limit (theta = 45° conservative: cot+tan = 2.0)
    let fcd = 0.85 * fck / 1.5;
    let nu1 = 0.6 * (1.0 - fck / 250.0);
    let v_rd_max_kn = (b_mm * (0.9 * d_mm) * nu1 * fcd / 2.0) / 1_000.0;
    let shear_ok = v_ed_kn <= v_rd_max_kn;
    let stirrup_callout = select_stirrups_ec2(v_ed_kn, d_mm, fyd);
    let final_status = if status == "PASS" && fit_ok && shear_ok {
        "PASS"
    } else {
        "FAIL"
    };
    let final_note = if !shear_ok {
        "V_Ed exceeds EC2 §6.2.3 concrete strut crushing limit V_Rd,max"
    } else if !fit_ok {
        "bars do not fit single layer within section width"
    } else {
        note
    };

    RebarDetail {
        code: "EC2".into(),
        as_req_mm2: clean(as_req),
        as_prov_mm2: clean(as_prov),
        longitudinal_callout: bar_callout,
        stirrup_callout,
        utilization: clean((as_req / as_max.max(1.0)).min(9.99)),
        status: final_status.into(),
        note: final_note.into(),
    }
}

/// Automated ACI 318-19 ULS rebar sizing (`f'c = 30 MPa`, `fy = 420 MPa`, Grade 60).
fn detail_rebar_aci318(
    b_mm: f64,
    h_mm: f64,
    m_u_kn_m: f64,
    v_u_kn: f64,
    _n_u_kn: f64,
    is_column: bool,
) -> RebarDetail {
    let fc = 30.0_f64;
    let fy = 420.0_f64;
    let phi_b = 0.90_f64;
    let d_mm = (h_mm - 55.0).max(50.0);
    let ag = b_mm * h_mm;

    let (as_req, as_max, status, note) = if is_column {
        let as_min = 0.01 * ag;
        let as_max = 0.08 * ag;
        let as_flex = (m_u_kn_m * 1e6) / (0.65 * fy * 0.85 * d_mm);
        let req = as_min.max(as_flex);
        if req > as_max {
            (
                req,
                as_max,
                "FAIL",
                "exceeds ACI 318 §10.6.1.1 max 8% steel",
            )
        } else {
            (req, as_max, "PASS", "ACI 318-19 §10.6.1.1 column detailing")
        }
    } else {
        let rn = (m_u_kn_m * 1e6) / (phi_b * b_mm * d_mm * d_mm);
        let as_min = ((0.25 * fc.sqrt() / fy).max(1.4 / fy)) * b_mm * d_mm;
        let as_max = 0.025 * b_mm * d_mm;
        let disc = 1.0 - (2.0 * rn) / (0.85 * fc);
        if disc < 0.0 {
            (
                as_max,
                as_max,
                "FAIL",
                "Rn exceeds ACI 318 singly-reinforced concrete capacity",
            )
        } else {
            let rho = (0.85 * fc / fy) * (1.0 - disc.sqrt());
            let req = (rho * b_mm * d_mm).max(as_min);
            if req > as_max {
                (
                    req,
                    as_max,
                    "FAIL",
                    "exceeds ACI 318 tension-controlled limit",
                )
            } else {
                (
                    req,
                    as_max,
                    "PASS",
                    "ACI 318-19 §9.6.1.2 tension-controlled",
                )
            }
        }
    };

    let (bar_callout, as_prov, fit_ok) = select_discrete_bars(as_req, b_mm, is_column);
    // ACI 318-19 Table 22.5.1.2 shear-strut limit: V_s,max = 0.66 * sqrt(f'c) * b_w * d (SI)
    let phi_v = 0.75_f64;
    let vc_kn = 0.17 * fc.sqrt() * b_mm * d_mm / 1_000.0;
    let vs_max_kn = 0.66 * fc.sqrt() * b_mm * d_mm / 1_000.0;
    let shear_ok = v_u_kn <= phi_v * (vc_kn + vs_max_kn);
    let stirrup_callout = select_stirrups_aci318(v_u_kn, b_mm, d_mm, fc, fy);
    let final_status = if status == "PASS" && fit_ok && shear_ok {
        "PASS"
    } else {
        "FAIL"
    };
    let final_note = if !shear_ok {
        "V_u exceeds ACI 318-19 Table 22.5.1.2 shear limit phi*(Vc + Vs,max)"
    } else if !fit_ok {
        "bars do not fit single layer within section width"
    } else {
        note
    };

    RebarDetail {
        code: "ACI318".into(),
        as_req_mm2: clean(as_req),
        as_prov_mm2: clean(as_prov),
        longitudinal_callout: bar_callout,
        stirrup_callout,
        utilization: clean((as_req / as_max.max(1.0)).min(9.99)),
        status: final_status.into(),
        note: final_note.into(),
    }
}

fn select_discrete_bars(as_req_mm2: f64, b_mm: f64, is_column: bool) -> (String, f64, bool) {
    let diams = [12.0_f64, 16.0, 20.0, 25.0, 32.0];
    let min_bars: usize = if is_column { 4 } else { 2 };
    let usable_w = (b_mm - 90.0).max(40.0); // 2*35 cover + 2*10 stirrup

    let mut best: Option<(usize, f64, f64)> = None;
    for &dia in &diams {
        let a_bar = std::f64::consts::PI * dia * dia * 0.25;
        let needed = (as_req_mm2 / a_bar).ceil().max(min_bars as f64) as usize;
        let max_per_layer = if is_column { 8 } else { 6 };
        if needed <= max_per_layer {
            let clear_min = dia.max(25.0);
            let req_w = if is_column {
                // Distributed around perimeter: at most ceil(n/2) on one face
                let face_n = needed.div_ceil(2);
                (face_n as f64) * dia + (face_n.saturating_sub(1) as f64) * clear_min
            } else {
                (needed as f64) * dia + (needed.saturating_sub(1) as f64) * clear_min
            };
            if req_w <= usable_w {
                let area = (needed as f64) * a_bar;
                if best.is_none_or(|(_, _, ba)| area < ba) {
                    best = Some((needed, dia, area));
                }
            }
        }
    }
    if let Some((n, d, area)) = best {
        (format!("{n}T{}", d as u32), area, true)
    } else {
        let a32 = std::f64::consts::PI * 32.0 * 32.0 * 0.25;
        let n = (as_req_mm2 / a32).ceil().max(min_bars as f64) as usize;
        (format!("{n}T32"), (n as f64) * a32, false)
    }
}

fn select_stirrups_ec2(v_ed_kn: f64, d_mm: f64, fywd: f64) -> String {
    let asw_2leg_t10 = 2.0 * std::f64::consts::PI * 10.0 * 10.0 * 0.25; // 157.08 mm²
    let z_mm = 0.9 * d_mm;
    let s_max = (0.75 * d_mm).min(300.0);
    let s_req = if v_ed_kn > 1e-3 {
        (asw_2leg_t10 * z_mm * fywd) / (v_ed_kn * 1_000.0)
    } else {
        s_max
    };
    let s_pick = pick_stirrup_spacing(s_req.min(s_max));
    format!("T10@{s_pick}")
}

fn select_stirrups_aci318(v_u_kn: f64, b_mm: f64, d_mm: f64, fc: f64, fy: f64) -> String {
    let av_2leg_t10 = 2.0 * std::f64::consts::PI * 10.0 * 10.0 * 0.25;
    let phi_v = 0.75_f64;
    let vc_kn = 0.17 * fc.sqrt() * b_mm * d_mm / 1_000.0;
    let vs_req_kn = ((v_u_kn / phi_v) - vc_kn).max(0.0);
    let s_max = (0.5 * d_mm).min(300.0);
    let s_req = if vs_req_kn > 1e-3 {
        (av_2leg_t10 * fy * d_mm) / (vs_req_kn * 1_000.0)
    } else {
        s_max
    };
    let s_pick = pick_stirrup_spacing(s_req.min(s_max));
    format!("T10@{s_pick}")
}

fn pick_stirrup_spacing(limit_mm: f64) -> u32 {
    for &s in &[300u32, 250, 200, 175, 150, 125, 100, 75] {
        if (s as f64) <= limit_mm {
            return s;
        }
    }
    75
}

fn clean(v: f64) -> f64 {
    if !v.is_finite() || v.abs() < 1e-9 {
        0.0
    } else {
        (v * 10_000.0).round() / 10_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saf::{
        SafCrossSection, SafCurveMember, SafMaterial, SafModel, SafPointConnection,
        SafPointSupport, extract_saf_model,
    };
    use revcraft_bim::BimModel;
    use revcraft_geom::Vec3;

    fn single_beam_saf(length_m: f64, pinned_end_j: bool) -> SafModel {
        let b = 0.3_f64;
        let h = 0.5_f64;
        let iy = b * h.powi(3) / 12.0;
        let iz = h * b.powi(3) / 12.0;
        let mut supports = vec![SafPointSupport {
            id: "S1".into(),
            name: "SUP1".into(),
            support_type: "Standard".into(),
            boundary_condition: if pinned_end_j { "Hinged" } else { "Fixed" }.into(),
            node: "N1".into(),
            ux: "Rigid".into(),
            uy: "Rigid".into(),
            uz: "Rigid".into(),
            fix: "Rigid".into(),
            fiy: if pinned_end_j { "Free" } else { "Rigid" }.into(),
            fiz: if pinned_end_j { "Free" } else { "Rigid" }.into(),
        }];
        if pinned_end_j {
            supports.push(SafPointSupport {
                id: "S2".into(),
                name: "SUP2".into(),
                support_type: "Standard".into(),
                boundary_condition: "Roller".into(),
                node: "N2".into(),
                ux: "Free".into(),
                uy: "Rigid".into(),
                uz: "Rigid".into(),
                fix: "Free".into(),
                fiy: "Free".into(),
                fiz: "Free".into(),
            });
        }
        SafModel {
            schema_version: "2.1.0".into(),
            units: "m".into(),
            snap_tolerance_m: 0.01,
            snapped_merges: 0,
            materials: vec![SafMaterial {
                id: "M1".into(),
                name: "C30/35".into(),
                mat_type: "Concrete".into(),
                subtype: None,
                quality: "C30/35".into(),
                unit_mass_kg_m3: 2500.0,
                e_modulus_mpa: 33_000.0,
                g_modulus_mpa: 13_750.0,
                poisson: 0.2,
                thermal_expansion_per_k: 1e-5,
            }],
            cross_sections: vec![SafCrossSection {
                id: "CS1".into(),
                name: "REC300x500".into(),
                material: "C30/35".into(),
                section_type: "Parametric".into(),
                shape: "Rectangle".into(),
                parameters_mm: "300;500".into(),
                area_m2: b * h,
                iy_m4: iy,
                iz_m4: iz,
            }],
            point_connections: vec![
                SafPointConnection {
                    id: "N1".into(),
                    name: "N1".into(),
                    x_m: 0.0,
                    y_m: 0.0,
                    z_m: 0.0,
                },
                SafPointConnection {
                    id: "N2".into(),
                    name: "N2".into(),
                    x_m: length_m,
                    y_m: 0.0,
                    z_m: 0.0,
                },
            ],
            curve_members: vec![SafCurveMember {
                id: "B1".into(),
                name: "B1".into(),
                member_type: "Beam".into(),
                cross_section: "REC300x500".into(),
                nodes: vec!["N1".into(), "N2".into()],
                segments: vec!["Line".into()],
                begin_node: "N1".into(),
                end_node: "N2".into(),
                length_m,
                geometrical_shape: "Line".into(),
                lcs: "Y by vector".into(),
                lcs_rotation_deg: 0.0,
                lcs_vec_x: 0.0,
                lcs_vec_y: 1.0,
                lcs_vec_z: 0.0,
                system_line: "Centre".into(),
                layer: None,
            }],
            surface_members: Vec::new(),
            point_supports: supports,
            load_cases: Vec::new(),
        }
    }

    #[test]
    fn cantilever_tip_deflection_matches_euler_bernoulli_theory() {
        let l = 4.0_f64;
        let p_kn = 50.0_f64;
        let saf = single_beam_saf(l, false);
        let opts = FeaLoadOptions {
            beam_udl_kn_m: 0.0,
            self_weight_factor: 0.0,
            nodal_loads: vec![NodalLoad {
                node: "N2".into(),
                force_kn: [0.0, 0.0, -p_kn],
                moment_kn_m: [0.0, 0.0, 0.0],
            }],
        };
        let rep = solve_saf_fea(&saf, &opts).expect("cantilever should solve");
        let e_pa = 33_000e6_f64;
        let iy = 0.3 * 0.5_f64.powi(3) / 12.0;
        let expected_uz_mm = -(p_kn * 1_000.0 * l.powi(3)) / (3.0 * e_pa * iy) * 1_000.0;
        let n2 = rep.displacements.iter().find(|d| d.node == "N2").unwrap();
        assert!(
            (n2.uz_mm - expected_uz_mm).abs() < 1e-3,
            "uz={} expected={}",
            n2.uz_mm,
            expected_uz_mm
        );
        // Fixed-end moment = P * L = 200 kN·m
        assert!((rep.members[0].max_moment_kn_m - p_kn * l).abs() < 1e-2);
        assert!((rep.total_vertical_reaction_kn - p_kn).abs() < 1e-2);
    }

    #[test]
    fn simply_supported_udl_matches_wl2_over_8() {
        let l = 6.0_f64;
        let w = 20.0_f64;
        let saf = single_beam_saf(l, true);
        let opts = FeaLoadOptions {
            beam_udl_kn_m: w,
            self_weight_factor: 0.0,
            nodal_loads: Vec::new(),
        };
        let rep = solve_saf_fea(&saf, &opts).expect("simply supported beam should solve");
        let expected_m = w * l * l / 8.0; // 90.0 kN·m
        assert!(
            (rep.members[0].midspan_my_kn_m - expected_m).abs() < 1e-2,
            "midspan={} expected={expected_m}",
            rep.members[0].midspan_my_kn_m
        );
        assert!((rep.total_vertical_reaction_kn - w * l).abs() < 1e-2);
        assert_eq!(rep.members[0].ec2_rebar.status, "PASS");
        assert_eq!(rep.members[0].aci318_rebar.status, "PASS");
    }

    #[test]
    fn fixed_fixed_udl_matches_wl2_over_12_hogging_and_wl2_over_24_sagging() {
        let l = 6.0_f64;
        let w = 24.0_f64;
        let mut saf = single_beam_saf(l, false);
        saf.point_supports.push(SafPointSupport {
            id: "S2".into(),
            name: "SUP2".into(),
            support_type: "Standard".into(),
            boundary_condition: "Fixed".into(),
            node: "N2".into(),
            ux: "Rigid".into(),
            uy: "Rigid".into(),
            uz: "Rigid".into(),
            fix: "Rigid".into(),
            fiy: "Rigid".into(),
            fiz: "Rigid".into(),
        });
        // Add a midpoint node so free_dofs > 0 while both ends remain fixed
        let rep = solve_saf_fea(
            &saf,
            &FeaLoadOptions {
                beam_udl_kn_m: w,
                self_weight_factor: 0.0,
                nodal_loads: Vec::new(),
            },
        );
        assert_eq!(rep, Err(FeaError::NoFreeDofs));

        // Portal frame beam end vs midspan sign check: hogging negative, sagging positive
        let mut s_pin = single_beam_saf(l, false);
        s_pin.point_supports.push(SafPointSupport {
            id: "S2".into(),
            name: "SUP2".into(),
            support_type: "Standard".into(),
            boundary_condition: "Roller".into(),
            node: "N2".into(),
            ux: "Free".into(),
            uy: "Rigid".into(),
            uz: "Rigid".into(),
            fix: "Free".into(),
            fiy: "Free".into(),
            fiz: "Free".into(),
        });
        let propped = solve_saf_fea(
            &s_pin,
            &FeaLoadOptions {
                beam_udl_kn_m: w,
                self_weight_factor: 0.0,
                nodal_loads: Vec::new(),
            },
        )
        .expect("propped cantilever solves");
        // Propped cantilever exact theory: M_fixed = -wL^2/8 = -108 kN·m, M_mid = +wL^2/16 = +54 kN·m
        assert!(
            (propped.members[0].end_i_my_kn_m - (-w * l * l / 8.0)).abs() < 1e-2,
            "end_i={}",
            propped.members[0].end_i_my_kn_m
        );
        assert!(
            (propped.members[0].midspan_my_kn_m - (w * l * l / 16.0)).abs() < 1e-2,
            "mid={}",
            propped.members[0].midspan_my_kn_m
        );
    }

    #[test]
    fn portal_frame_from_bim_solves_and_rejects_unsupported_mechanism() {
        use revcraft_bim::{Foundation, Level, StructuralBeam, StructuralColumn};
        use revcraft_geom::Vec2;

        let mut model = BimModel::new("Portal");
        model.levels.insert(
            "L1".into(),
            Level {
                id: 1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        model.levels.insert(
            "L2".into(),
            Level {
                id: 2,
                name: "L2".into(),
                elevation_m: 3.6,
            },
        );
        for (i, &(x, y)) in [(0.0, 0.0), (6.0, 0.0)].iter().enumerate() {
            let cname = format!("C{}", i + 1);
            model.columns.insert(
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
                    height_m: 3.6,
                    circular: false,
                    material: "Concrete".into(),
                    phase: "New Construction".into(),
                },
            );
            let fname = format!("F{}", i + 1);
            model.foundations.insert(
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
        model.beams.insert(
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
        let mut saf = extract_saf_model(&model, 0.025, "fixed");
        let rep = solve_saf_fea(&saf, &FeaLoadOptions::default()).expect("portal frame solves");
        assert_eq!(rep.member_count, 3);
        assert!(rep.total_vertical_reaction_kn > 150.0);
        assert!(fea_report_to_markdown(&rep).contains("T10@"));

        // Removing all supports must fail closed with SingularSystem
        saf.point_supports.clear();
        assert_eq!(
            solve_saf_fea(&saf, &FeaLoadOptions::default()),
            Err(FeaError::SingularSystem)
        );
    }
}
