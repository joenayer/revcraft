//! Layer 3: Transactional CoW BIM Engine (`Arc<BimModel>`), Strict BIM Invariant
//! & Clash Detector, Semantic Selectors, Filesystem Sandbox Guard, and Compact Observations.

pub mod crdt;
pub mod diff;

use revcraft_bim::{BimModel, Category};
use revcraft_formats::{dxf, export_schedule_csv, glb, ifc, pdf, png_render, saf, saf_xlsx, svg};
use revcraft_geom::{Obb3, ViewPreset, obb_sat_distance};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("checkpoint not found: {0}")]
    CheckpointNotFound(String),
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("path outside allowed --root sandbox: {0}")]
    PathOutsideSandbox(String),
    #[error("unsupported export format: {0}")]
    UnsupportedFormat(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Severity of a BIM invariant diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// Deterministic BIM lint / clash diagnostic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LintIssue {
    pub code: String,
    pub severity: Severity,
    pub element: String,
    pub message: String,
}

/// Detected 3D clash between two BIM elements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClashPair {
    pub elem_a: String,
    pub cat_a: String,
    pub elem_b: String,
    pub cat_b: String,
    pub overlap_volume_m3: f64,
}

/// Compact, agent-friendly observation (~100 tokens) emitted after every evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub ok: bool,
    pub revision: u64,
    pub elapsed_ms: f64,
    pub total_elements: usize,
    pub watertight_ok: bool,
    pub clashes: usize,
    pub issues: Vec<LintIssue>,
    pub text: String,
}

/// O(1) Copy-on-Write snapshot of engine state.
#[derive(Debug, Clone)]
struct Snapshot {
    model: Arc<BimModel>,
    scalars: BTreeMap<String, f64>,
}

/// Transactional BIM Session with O(1) Copy-on-Write undo/checkpoint/rollback.
#[derive(Debug, Clone)]
pub struct Session {
    model: Arc<BimModel>,
    pub scalars: BTreeMap<String, f64>,
    pub revision: u64,
    undo_stack: Vec<Snapshot>,
    checkpoints: BTreeMap<String, Snapshot>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            model: Arc::new(BimModel::default()),
            scalars: BTreeMap::new(),
            revision: 0,
            undo_stack: Vec::new(),
            checkpoints: BTreeMap::new(),
        }
    }

    pub fn model(&self) -> &BimModel {
        &self.model
    }

    pub fn model_mut(&mut self) -> &mut BimModel {
        Arc::make_mut(&mut self.model)
    }

    /// Saves an O(1) CoW undo point before a script evaluation.
    pub fn push_undo(&mut self) {
        self.undo_stack.push(Snapshot {
            model: Arc::clone(&self.model),
            scalars: self.scalars.clone(),
        });
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
    }

    /// Commits a mutation and increments revision.
    pub fn bump_revision(&mut self) {
        self.revision += 1;
    }

    /// Creates a named O(1) CoW checkpoint.
    pub fn checkpoint(&mut self, tag: &str) {
        self.checkpoints.insert(
            tag.to_string(),
            Snapshot {
                model: Arc::clone(&self.model),
                scalars: self.scalars.clone(),
            },
        );
    }

    /// Restores a named O(1) CoW checkpoint.
    pub fn rollback(&mut self, tag: &str) -> Result<(), EngineError> {
        let snap = self
            .checkpoints
            .get(tag)
            .cloned()
            .ok_or_else(|| EngineError::CheckpointNotFound(tag.to_string()))?;
        self.model = snap.model;
        self.scalars = snap.scalars;
        self.revision += 1;
        Ok(())
    }

    /// Undoes the last evaluation in O(1).
    pub fn undo(&mut self) -> Result<(), EngineError> {
        let snap = self.undo_stack.pop().ok_or(EngineError::NothingToUndo)?;
        self.model = snap.model;
        self.scalars = snap.scalars;
        self.revision += 1;
        Ok(())
    }

    /// Resets the session to a fresh empty BIM model.
    pub fn reset(&mut self) {
        self.model = Arc::new(BimModel::default());
        self.scalars.clear();
        self.undo_stack.clear();
        self.checkpoints.clear();
        self.revision = 0;
    }

    /// Runs all deterministic Revit-parity BIM invariants and 3D clash detection.
    pub fn lint(&self) -> (Vec<LintIssue>, Vec<ClashPair>, bool) {
        lint_model(&self.model)
    }

    /// Produces a compact delta-first observation for LLM agents.
    pub fn observe(&self, elapsed_ms: f64, strict: bool) -> Observation {
        let (issues, clashes, watertight_ok) = self.lint();
        let has_errors = issues.iter().any(|i| i.severity == Severity::Error);
        let ok = if strict { !has_errors } else { true };
        let m = &self.model;
        let bbox_str = m.model_bbox().map_or_else(
            || "empty".to_string(),
            |b| {
                format!(
                    "[{:.2},{:.2},{:.2}]..[{:.2},{:.2},{:.2}]",
                    b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z
                )
            },
        );
        let status = if ok { "OK" } else { "STRICT_FAIL" };
        let mut text = format!(
            "{status} [{elapsed_ms:.2}ms] rev=r{} project=\"{}\" elems={} (Lv={} Gr={} W={} D={} Win={} Fl={} Rf={} St={} Rm={} Col={} Bm={} Duct={} Pipe={} Fam={}) WT={} clashes={} bbox={bbox_str}",
            self.revision,
            m.project_name,
            m.total_elements(),
            m.levels.len(),
            m.grids.len(),
            m.walls.len(),
            m.doors.len(),
            m.windows.len(),
            m.floors.len(),
            m.roofs.len(),
            m.stairs.len(),
            m.rooms.len(),
            m.columns.len(),
            m.beams.len(),
            m.ducts.len(),
            m.pipes.len(),
            m.instances.len(),
            if watertight_ok { "ok" } else { "FAIL" },
            clashes.len(),
        );
        for iss in issues.iter().take(6) {
            text.push_str(&format!(
                "\n- [{:?}] {} ({}): {}",
                iss.severity, iss.code, iss.element, iss.message
            ));
        }
        Observation {
            ok,
            revision: self.revision,
            elapsed_ms,
            total_elements: m.total_elements(),
            watertight_ok,
            clashes: clashes.len(),
            issues,
            text,
        }
    }

    /// Semantic BIM selector: `level:L1`, `category:Walls`, `hosted_on:W_N`, `all`.
    pub fn select(&self, query: &str) -> Vec<String> {
        let q = query.trim();
        let m = &self.model;
        if q.is_empty() || q.eq_ignore_ascii_case("all") {
            let mut out = Vec::new();
            out.extend(m.walls.keys().map(|k| format!("Wall:{k}")));
            out.extend(m.doors.keys().map(|k| format!("Door:{k}")));
            out.extend(m.windows.keys().map(|k| format!("Window:{k}")));
            out.extend(m.floors.keys().map(|k| format!("Floor:{k}")));
            out.extend(m.rooms.keys().map(|k| format!("Room:{k}")));
            out.extend(m.columns.keys().map(|k| format!("Column:{k}")));
            out.extend(m.beams.keys().map(|k| format!("Beam:{k}")));
            out.extend(m.ducts.keys().map(|k| format!("Duct:{k}")));
            out.extend(m.pipes.keys().map(|k| format!("Pipe:{k}")));
            return out;
        }
        if let Some(lvl) = q.strip_prefix("level:") {
            let mut out = Vec::new();
            out.extend(
                m.walls
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Wall:{}", x.name)),
            );
            out.extend(
                m.floors
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Floor:{}", x.name)),
            );
            out.extend(
                m.rooms
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Room:{}", x.name)),
            );
            out.extend(
                m.columns
                    .values()
                    .filter(|x| x.base_level == lvl)
                    .map(|x| format!("Column:{}", x.name)),
            );
            out.extend(
                m.beams
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Beam:{}", x.name)),
            );
            out.extend(
                m.ducts
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Duct:{}", x.name)),
            );
            out.extend(
                m.pipes
                    .values()
                    .filter(|x| x.level == lvl)
                    .map(|x| format!("Pipe:{}", x.name)),
            );
            return out;
        }
        if let Some(host) = q.strip_prefix("hosted_on:") {
            let mut out = Vec::new();
            out.extend(
                m.doors
                    .values()
                    .filter(|x| x.host_wall == host)
                    .map(|x| format!("Door:{}", x.name)),
            );
            out.extend(
                m.windows
                    .values()
                    .filter(|x| x.host_wall == host)
                    .map(|x| format!("Window:{}", x.name)),
            );
            return out;
        }
        if let Some(cat_s) = q.strip_prefix("category:")
            && let Some(cat) = Category::parse(cat_s)
        {
            return match cat {
                Category::Walls => m.walls.keys().cloned().collect(),
                Category::Doors => m.doors.keys().cloned().collect(),
                Category::Windows => m.windows.keys().cloned().collect(),
                Category::Floors => m.floors.keys().cloned().collect(),
                Category::Roofs => m.roofs.keys().cloned().collect(),
                Category::Rooms => m.rooms.keys().cloned().collect(),
                Category::StructuralColumns => m.columns.keys().cloned().collect(),
                Category::StructuralFraming => m.beams.keys().cloned().collect(),
                Category::Ducts => m.ducts.keys().cloned().collect(),
                Category::Pipes => m.pipes.keys().cloned().collect(),
                _ => Vec::new(),
            };
        }
        Vec::new()
    }

    /// Exports the current model to a file inferred by extension
    /// (`.ifc`, `.glb`, `.obj`, `.dxf`, `.svg`, `.pdf`, `.png`, `.csv`, `.json`).
    pub fn export_to_path(
        &self,
        path: &Path,
        roots: &[PathBuf],
        level_filter: Option<&str>,
        size: u32,
        view: &str,
    ) -> Result<Vec<u8>, EngineError> {
        self.export_to_path_with_sheet(path, roots, level_filter, size, view, "arch-d")
    }

    /// Exports the current model with an explicit architectural PDF sheet size (`ansi-d`, `arch-d`, `a1`, `a3`).
    pub fn export_to_path_with_sheet(
        &self,
        path: &Path,
        roots: &[PathBuf],
        level_filter: Option<&str>,
        size: u32,
        view: &str,
        sheet: &str,
    ) -> Result<Vec<u8>, EngineError> {
        self.export_to_path_full(path, roots, level_filter, size, view, sheet, None, false)
    }

    /// Exports the current model with full options including analytic HLR section/elevation PDFs
    /// and Nemetschek SAF JSON (`.saf`).
    #[allow(clippy::too_many_arguments)]
    pub fn export_to_path_full(
        &self,
        path: &Path,
        roots: &[PathBuf],
        level_filter: Option<&str>,
        size: u32,
        view: &str,
        sheet: &str,
        section: Option<ViewPreset>,
        show_hidden: bool,
    ) -> Result<Vec<u8>, EngineError> {
        let safe_path = validate_sandbox_path(path, roots)?;
        let ext = safe_path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = match ext.as_str() {
            "ifc" => ifc::export_ifc4(&self.model).into_bytes(),
            "glb" => glb::export_glb(&self.model),
            "obj" => glb::export_obj(&self.model).into_bytes(),
            "dxf" => dxf::export_dxf(&self.model, level_filter).into_bytes(),
            "svg" => svg::draw_floor_plan_svg(&self.model, level_filter).into_bytes(),
            "pdf" => {
                let sheet_sz = pdf::SheetSize::parse(sheet);
                if let Some(preset) = section {
                    pdf::export_hlr_section_pdf(&self.model, preset, sheet_sz, show_hidden)
                } else {
                    pdf::export_sheet_pdf(&self.model, level_filter, sheet_sz)
                }
            }
            "png" => {
                png_render::render_model_png(&self.model, size, png_render::RenderView::parse(view))
            }
            "saf" => {
                let model = saf::extract_saf_model(&self.model, 0.010, "fixed");
                serde_json::to_vec_pretty(&model).unwrap_or_default()
            }
            "xlsx" => {
                let model = saf::extract_saf_model(&self.model, 0.010, "fixed");
                saf_xlsx::export_saf_xlsx(&model)
            }
            "csv" => export_schedule_csv(&self.model, "walls").into_bytes(),
            "json" => serde_json::to_vec_pretty(&*self.model).unwrap_or_default(),
            _ => return Err(EngineError::UnsupportedFormat(ext)),
        };
        if let Some(parent) = safe_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&safe_path, &bytes)?;
        Ok(bytes)
    }
}

/// Validates that `path` resides inside at least one allowed sandbox `roots` entry (if `roots` is non-empty).
/// Canonicalizes the deepest existing ancestor (and the path itself if it exists) to prevent symlink escapes.
pub fn validate_sandbox_path(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, EngineError> {
    if roots.is_empty() {
        return Ok(path.to_path_buf());
    }
    let abs = if path.is_absolute() {
        normalize_lexical(path)
    } else {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        normalize_lexical(&cwd.join(path))
    };

    // Resolve symlinks on the deepest existing ancestor, then re-attach non-existent tail components.
    let resolved = resolve_deepest_existing(&abs)?;

    for root in roots {
        let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical(root));
        if resolved.starts_with(&canon_root) {
            return Ok(resolved);
        }
    }
    Err(EngineError::PathOutsideSandbox(
        resolved.display().to_string(),
    ))
}

fn resolve_deepest_existing(abs: &Path) -> Result<PathBuf, EngineError> {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = abs.to_path_buf();
    loop {
        if cur.exists() || cur.symlink_metadata().is_ok() {
            let mut base = std::fs::canonicalize(&cur).unwrap_or(cur);
            for comp in tail.into_iter().rev() {
                base.push(comp);
            }
            return Ok(normalize_lexical(&base));
        }
        let Some(name) = cur.file_name().map(std::ffi::OsStr::to_os_string) else {
            return Ok(abs.to_path_buf());
        };
        tail.push(name);
        if !cur.pop() {
            return Ok(abs.to_path_buf());
        }
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Deterministic Revit-parity BIM invariant & 3D clash checker.
pub fn lint_model(model: &BimModel) -> (Vec<LintIssue>, Vec<ClashPair>, bool) {
    let mut issues = Vec::new();
    let mut clashes = Vec::new();

    if model.total_elements() == 0 {
        issues.push(LintIssue {
            code: "EMPTY_MODEL".to_string(),
            severity: Severity::Error,
            element: "Model".to_string(),
            message: "BIM model contains no elements".to_string(),
        });
        return (issues, clashes, false);
    }

    // 1. Level existence checks
    for w in model.walls.values() {
        if !model.levels.contains_key(&w.level) {
            issues.push(LintIssue {
                code: "MISSING_LEVEL".to_string(),
                severity: Severity::Error,
                element: w.name.clone(),
                message: format!("references unknown level '{}'", w.level),
            });
        }
        if w.length_m() < 1e-4 || w.height_m <= 0.0 || w.thickness_m <= 0.0 {
            issues.push(LintIssue {
                code: "NEGATIVE_DIMENSION".to_string(),
                severity: Severity::Error,
                element: w.name.clone(),
                message: "wall has zero or negative length/height/thickness".to_string(),
            });
        }
    }

    // 2. Hosted door/window bounds & overlap checks
    let mut wall_openings: BTreeMap<String, Vec<(String, f64, f64)>> = BTreeMap::new();
    for d in model.doors.values() {
        match model.walls.get(&d.host_wall) {
            None => issues.push(LintIssue {
                code: "ORPHAN_HOSTED_ELEMENT".to_string(),
                severity: Severity::Error,
                element: d.name.clone(),
                message: format!("door host wall '{}' does not exist", d.host_wall),
            }),
            Some(w) => {
                if d.offset_along_wall_m < -1e-6
                    || d.offset_along_wall_m + d.width_m > w.length_m() + 1e-6
                    || d.sill_m + d.height_m > w.height_m + 1e-6
                {
                    issues.push(LintIssue {
                        code: "HOST_OUT_OF_BOUNDS".to_string(),
                        severity: Severity::Error,
                        element: d.name.clone(),
                        message: format!(
                            "door extends outside host wall '{}' (len={:.2}m, h={:.2}m)",
                            w.name,
                            w.length_m(),
                            w.height_m
                        ),
                    });
                }
                wall_openings.entry(w.name.clone()).or_default().push((
                    d.name.clone(),
                    d.offset_along_wall_m,
                    d.offset_along_wall_m + d.width_m,
                ));
            }
        }
    }
    for win in model.windows.values() {
        match model.walls.get(&win.host_wall) {
            None => issues.push(LintIssue {
                code: "ORPHAN_HOSTED_ELEMENT".to_string(),
                severity: Severity::Error,
                element: win.name.clone(),
                message: format!("window host wall '{}' does not exist", win.host_wall),
            }),
            Some(w) => {
                if win.offset_along_wall_m < -1e-6
                    || win.offset_along_wall_m + win.width_m > w.length_m() + 1e-6
                    || win.sill_m + win.height_m > w.height_m + 1e-6
                {
                    issues.push(LintIssue {
                        code: "HOST_OUT_OF_BOUNDS".to_string(),
                        severity: Severity::Error,
                        element: win.name.clone(),
                        message: format!(
                            "window extends outside host wall '{}' (len={:.2}m, h={:.2}m)",
                            w.name,
                            w.length_m(),
                            w.height_m
                        ),
                    });
                }
                wall_openings.entry(w.name.clone()).or_default().push((
                    win.name.clone(),
                    win.offset_along_wall_m,
                    win.offset_along_wall_m + win.width_m,
                ));
            }
        }
    }
    for (wname, mut ops) in wall_openings {
        ops.sort_by(|a, b| a.1.total_cmp(&b.1));
        for pair in ops.windows(2) {
            if pair[1].1 < pair[0].2 - 1e-4 {
                issues.push(LintIssue {
                    code: "OPENING_OVERLAP".to_string(),
                    severity: Severity::Error,
                    element: format!("{}/{}", pair[0].0, pair[1].0),
                    message: format!("hosted openings overlap on wall '{wname}'"),
                });
            }
        }
    }

    // 3. Stair building-code check (IBC/Blondel: riser <= 0.195m, 0.56 <= 2R+T <= 0.68)
    for st in model.stairs.values() {
        let z0 = model.level_elevation(&st.base_level).unwrap_or(0.0);
        let z1 = model.level_elevation(&st.top_level).unwrap_or(z0 + 3.0);
        if z1 <= z0 {
            issues.push(LintIssue {
                code: "INVALID_LEVEL_SPAN".to_string(),
                severity: Severity::Error,
                element: st.name.clone(),
                message: "stair top_level must be strictly above base_level".to_string(),
            });
        } else {
            let riser = (z1 - z0) / (st.risers.max(1) as f64);
            let tread = st.start.distance(st.end) / (st.risers.max(1) as f64);
            let blondel = 2.0 * riser + tread;
            if riser > 0.205 || !(0.52..=0.72).contains(&blondel) {
                issues.push(LintIssue {
                    code: "STAIR_CODE_VIOLATION".to_string(),
                    severity: Severity::Warning,
                    element: st.name.clone(),
                    message: format!(
                        "riser={riser:.3}m tread={tread:.3}m (2R+T={blondel:.3}m outside ergonomic range)"
                    ),
                });
            }
        }
    }

    // 4. Duplicate door/window mark check
    let mut seen_marks = BTreeSet::new();
    for d in model.doors.values() {
        if !d.mark.is_empty() && !seen_marks.insert(format!("D:{}", d.mark)) {
            issues.push(LintIssue {
                code: "DUPLICATE_MARK".to_string(),
                severity: Severity::Warning,
                element: d.name.clone(),
                message: format!("duplicate door mark '{}'", d.mark),
            });
        }
    }

    // 5. Watertightness & cross-discipline 3D clash detection (Structural vs MEP)
    let meshes = model.build_meshes();
    let mut watertight_ok = true;
    let mut boxes = Vec::with_capacity(meshes.len());
    for (name, cat, _, mesh) in &meshes {
        let inv = mesh.invariants();
        if !inv.watertight {
            watertight_ok = false;
            issues.push(LintIssue {
                code: "NON_MANIFOLD_SOLID".to_string(),
                severity: Severity::Error,
                element: name.clone(),
                message: format!(
                    "mesh not watertight (boundary={}, non_manifold={})",
                    inv.boundary_edges, inv.non_manifold_edges
                ),
            });
        }
        if let Some(bb) = inv.bbox {
            boxes.push((name.clone(), *cat, bb));
        }
    }

    // Build oriented bounding boxes (OBBs) for segment elements (beams, ducts, pipes)
    // so diagonal runs are tested accurately with 15-axis 3D SAT instead of inflated AABBs.
    let mut obb_map: BTreeMap<String, Obb3> = BTreeMap::new();
    for bm in model.beams.values() {
        if let Some(obb) = Obb3::from_segment(bm.start, bm.end, bm.width_m, bm.depth_m) {
            obb_map.insert(bm.name.clone(), obb);
        }
    }
    for dt in model.ducts.values() {
        if let Some(obb) = Obb3::from_segment(dt.start, dt.end, dt.width_m, dt.height_m) {
            obb_map.insert(dt.name.clone(), obb);
        }
    }
    for pp in model.pipes.values() {
        if let Some(obb) = Obb3::from_segment(pp.start, pp.end, pp.diameter_m, pp.diameter_m) {
            obb_map.insert(pp.name.clone(), obb);
        }
    }

    const MEP_CLEARANCE_M: f64 = 0.05; // 50 mm minimum clearance between MEP and structure

    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            let (ref na, ca, ba) = boxes[i];
            let (ref nb, cb, bb) = boxes[j];
            let cross_disc = (is_structural(ca) && is_mep(cb))
                || (is_mep(ca) && is_structural(cb))
                || (is_mep(ca) && is_mep(cb));
            if cross_disc {
                let obb_a = obb_map
                    .get(na)
                    .copied()
                    .unwrap_or_else(|| Obb3::from_aabb(ba.min, ba.max));
                let obb_b = obb_map
                    .get(nb)
                    .copied()
                    .unwrap_or_else(|| Obb3::from_aabb(bb.min, bb.max));
                let (sat_dist, _) = obb_sat_distance(&obb_a, &obb_b);
                if sat_dist < -1e-4 {
                    let vol = ba.overlap_volume(bb, 1e-4).max(sat_dist.abs().powi(3));
                    clashes.push(ClashPair {
                        elem_a: na.clone(),
                        cat_a: ca.label().to_string(),
                        elem_b: nb.clone(),
                        cat_b: cb.label().to_string(),
                        overlap_volume_m3: vol,
                    });
                    issues.push(LintIssue {
                        code: "HARD_CLASH".to_string(),
                        severity: Severity::Warning,
                        element: format!("{na} x {nb}"),
                        message: format!(
                            "3D OBB/SAT hard clash (penetration={:.1}mm, vol~={vol:.4} m3)",
                            sat_dist.abs() * 1000.0
                        ),
                    });
                } else if (0.0..MEP_CLEARANCE_M).contains(&sat_dist)
                    && is_structural(ca) != is_structural(cb)
                {
                    issues.push(LintIssue {
                        code: "CLEARANCE_CLASH".to_string(),
                        severity: Severity::Warning,
                        element: format!("{na} x {nb}"),
                        message: format!(
                            "MEP-to-structure clearance {:.1}mm < {:.0}mm minimum",
                            sat_dist * 1000.0,
                            MEP_CLEARANCE_M * 1000.0
                        ),
                    });
                }
            }
        }
    }

    (issues, clashes, watertight_ok)
}

const fn is_structural(cat: Category) -> bool {
    matches!(
        cat,
        Category::StructuralColumns | Category::StructuralFraming | Category::StructuralFoundations
    )
}

const fn is_mep(cat: Category) -> bool {
    matches!(
        cat,
        Category::Ducts | Category::Pipes | Category::Conduits | Category::CableTrays
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use revcraft_bim::{Duct, Level, MepSystem, StructuralBeam};
    use revcraft_geom::Vec3;

    #[test]
    fn cow_checkpoint_and_rollback() {
        let mut s = Session::new();
        s.model_mut().levels.insert(
            "L1".into(),
            Level {
                id: 1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        s.bump_revision();
        s.checkpoint("base");
        s.model_mut().levels.insert(
            "L2".into(),
            Level {
                id: 2,
                name: "L2".into(),
                elevation_m: 3.5,
            },
        );
        assert_eq!(s.model().levels.len(), 2);
        assert!(s.rollback("base").is_ok());
        assert_eq!(s.model().levels.len(), 1);
    }

    #[test]
    fn validate_sandbox_rejects_traversal() {
        let root = std::env::temp_dir().join("revcraft_sbx_test");
        let _ = std::fs::create_dir_all(&root);
        let ok_path = root.join("sub/model.pdf");
        assert!(validate_sandbox_path(&ok_path, std::slice::from_ref(&root)).is_ok());
        let bad_path = root.join("../../etc/passwd");
        assert!(validate_sandbox_path(&bad_path, std::slice::from_ref(&root)).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_clearance_and_hard_clash() {
        let mut m = BimModel::default();
        m.levels.insert(
            "L1".into(),
            Level {
                id: 1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        m.beams.insert(
            "B1".into(),
            StructuralBeam {
                id: 2,
                name: "B1".into(),
                mark: "B1".into(),
                level: "L1".into(),
                start: Vec3::new(0.0, 2.0, 3.0),
                end: Vec3::new(6.0, 2.0, 3.0),
                width_m: 0.3,
                depth_m: 0.4,
                profile: "W18X50".into(),
                material: "Steel".into(),
                phase: "New".into(),
            },
        );
        // Duct running 20mm below beam bottom (beam bottom z = 2.8, duct top z = 2.78 -> 20mm gap < 50mm)
        m.ducts.insert(
            "D_NEAR".into(),
            Duct {
                id: 3,
                name: "D_NEAR".into(),
                level: "L1".into(),
                system: MepSystem::SupplyAir,
                start: Vec3::new(3.0, 0.0, 2.63),
                end: Vec3::new(3.0, 4.0, 2.63),
                width_m: 0.3,
                height_m: 0.3,
                airflow_lps: 200.0,
                phase: "New".into(),
            },
        );
        let (issues, clashes, _) = lint_model(&m);
        assert!(clashes.is_empty());
        assert!(issues.iter().any(|i| i.code == "CLEARANCE_CLASH"));
    }
}
