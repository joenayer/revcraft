//! Git-native semantic BIM diff (`revcraft diff a.rcp b.rcp`).
//! Compares two `BimModel` instances at the BIM element & parameter level,
//! computing added, removed, and modified elements plus quantity/cost deltas.

use revcraft_bim::BimModel;
use revcraft_bim::analysis::compute_qto;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A single parameter-level change on a modified element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldDelta {
    pub field: String,
    pub before: String,
    pub after: String,
}

/// Kind of element-level semantic change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

/// One element diff entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementChange {
    pub category: String,
    pub name: String,
    pub kind: ChangeKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldDelta>,
}

/// Aggregate semantic diff between two BIM models.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDiff {
    pub added: usize,
    pub removed: usize,
    pub modified: usize,
    pub element_delta: isize,
    pub cost_delta_usd: f64,
    pub base_total_usd: f64,
    pub target_total_usd: f64,
    pub changes: Vec<ElementChange>,
}

/// Computes a deterministic semantic diff between `base` and `target`.
pub fn diff_models(base: &BimModel, target: &BimModel) -> ModelDiff {
    let mut changes = Vec::new();

    diff_map(
        &base.levels,
        &target.levels,
        "Level",
        &mut changes,
        |a, b| {
            let mut d = Vec::new();
            cmp_f64(&mut d, "elevation_m", a.elevation_m, b.elevation_m);
            d
        },
    );

    diff_map(&base.grids, &target.grids, "Grid", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_f64(&mut d, "start.x", a.start.x, b.start.x);
        cmp_f64(&mut d, "start.y", a.start.y, b.start.y);
        cmp_f64(&mut d, "end.x", a.end.x, b.end.x);
        cmp_f64(&mut d, "end.y", a.end.y, b.end.y);
        d
    });

    diff_map(&base.walls, &target.walls, "Wall", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_str(&mut d, "assembly_type", &a.assembly_type, &b.assembly_type);
        cmp_f64(&mut d, "start.x", a.start.x, b.start.x);
        cmp_f64(&mut d, "start.y", a.start.y, b.start.y);
        cmp_f64(&mut d, "end.x", a.end.x, b.end.x);
        cmp_f64(&mut d, "end.y", a.end.y, b.end.y);
        cmp_f64(&mut d, "height_m", a.height_m, b.height_m);
        cmp_f64(&mut d, "thickness_m", a.thickness_m, b.thickness_m);
        if a.structural != b.structural {
            d.push(FieldDelta {
                field: "structural".to_string(),
                before: a.structural.to_string(),
                after: b.structural.to_string(),
            });
        }
        d
    });

    diff_map(&base.doors, &target.doors, "Door", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "host_wall", &a.host_wall, &b.host_wall);
        cmp_f64(
            &mut d,
            "offset_m",
            a.offset_along_wall_m,
            b.offset_along_wall_m,
        );
        cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
        cmp_f64(&mut d, "height_m", a.height_m, b.height_m);
        cmp_str(&mut d, "mark", &a.mark, &b.mark);
        d
    });

    diff_map(
        &base.windows,
        &target.windows,
        "Window",
        &mut changes,
        |a, b| {
            let mut d = Vec::new();
            cmp_str(&mut d, "host_wall", &a.host_wall, &b.host_wall);
            cmp_f64(
                &mut d,
                "offset_m",
                a.offset_along_wall_m,
                b.offset_along_wall_m,
            );
            cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
            cmp_f64(&mut d, "height_m", a.height_m, b.height_m);
            cmp_f64(&mut d, "sill_m", a.sill_m, b.sill_m);
            d
        },
    );

    diff_map(
        &base.floors,
        &target.floors,
        "Floor",
        &mut changes,
        |a, b| {
            let mut d = Vec::new();
            cmp_str(&mut d, "level", &a.level, &b.level);
            cmp_f64(&mut d, "thickness_m", a.thickness_m, b.thickness_m);
            cmp_f64(&mut d, "area_m2", a.area_m2(), b.area_m2());
            d
        },
    );

    diff_map(&base.roofs, &target.roofs, "Roof", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_f64(&mut d, "thickness_m", a.thickness_m, b.thickness_m);
        cmp_f64(&mut d, "slope_deg", a.slope_deg, b.slope_deg);
        d
    });

    diff_map(
        &base.stairs,
        &target.stairs,
        "Stair",
        &mut changes,
        |a, b| {
            let mut d = Vec::new();
            cmp_str(&mut d, "base_level", &a.base_level, &b.base_level);
            cmp_str(&mut d, "top_level", &a.top_level, &b.top_level);
            cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
            if a.risers != b.risers {
                d.push(FieldDelta {
                    field: "risers".to_string(),
                    before: a.risers.to_string(),
                    after: b.risers.to_string(),
                });
            }
            d
        },
    );

    diff_map(&base.rooms, &target.rooms, "Room", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_str(&mut d, "number", &a.number, &b.number);
        cmp_f64(&mut d, "area_m2", a.area_m2(), b.area_m2());
        d
    });

    diff_map(
        &base.columns,
        &target.columns,
        "Column",
        &mut changes,
        |a, b| {
            let mut d = Vec::new();
            cmp_str(&mut d, "base_level", &a.base_level, &b.base_level);
            cmp_str(
                &mut d,
                "top_level",
                a.top_level.as_deref().unwrap_or(""),
                b.top_level.as_deref().unwrap_or(""),
            );
            cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
            cmp_f64(&mut d, "depth_m", a.depth_m, b.depth_m);
            d
        },
    );

    diff_map(&base.beams, &target.beams, "Beam", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
        cmp_f64(&mut d, "depth_m", a.depth_m, b.depth_m);
        d
    });

    diff_map(&base.ducts, &target.ducts, "Duct", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_f64(&mut d, "width_m", a.width_m, b.width_m);
        cmp_f64(&mut d, "height_m", a.height_m, b.height_m);
        cmp_f64(&mut d, "start.z", a.start.z, b.start.z);
        cmp_f64(&mut d, "end.z", a.end.z, b.end.z);
        d
    });

    diff_map(&base.pipes, &target.pipes, "Pipe", &mut changes, |a, b| {
        let mut d = Vec::new();
        cmp_str(&mut d, "level", &a.level, &b.level);
        cmp_f64(&mut d, "diameter_m", a.diameter_m, b.diameter_m);
        cmp_f64(&mut d, "start.z", a.start.z, b.start.z);
        cmp_f64(&mut d, "end.z", a.end.z, b.end.z);
        d
    });

    let added = changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Added)
        .count();
    let removed = changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Removed)
        .count();
    let modified = changes
        .iter()
        .filter(|c| c.kind == ChangeKind::Modified)
        .count();

    let q_base = compute_qto(base, 1.0);
    let q_target = compute_qto(target, 1.0);

    ModelDiff {
        added,
        removed,
        modified,
        element_delta: target.total_elements() as isize - base.total_elements() as isize,
        cost_delta_usd: q_target.direct_total_usd - q_base.direct_total_usd,
        base_total_usd: q_base.direct_total_usd,
        target_total_usd: q_target.direct_total_usd,
        changes,
    }
}

/// Formats a `ModelDiff` as clean Git-diff-friendly Markdown.
pub fn diff_to_markdown(diff: &ModelDiff) -> String {
    let mut out = format!(
        "# RevCraft Semantic BIM Diff\n\n\
         - **Added**: {}\n\
         - **Removed**: {}\n\
         - **Modified**: {}\n\
         - **Element Delta**: {:+}\n\
         - **ROM Cost Delta (AACE Class 5)**: {:+.2} USD (${:.2} -> ${:.2})\n\n",
        diff.added,
        diff.removed,
        diff.modified,
        diff.element_delta,
        diff.cost_delta_usd,
        diff.base_total_usd,
        diff.target_total_usd
    );

    if diff.changes.is_empty() {
        out.push_str("_No semantic BIM changes detected._\n");
        return out;
    }

    for c in &diff.changes {
        let prefix = match c.kind {
            ChangeKind::Added => "+",
            ChangeKind::Removed => "-",
            ChangeKind::Modified => "~",
        };
        out.push_str(&format!("- `{prefix}` **{}**: `{}`", c.category, c.name));
        if !c.fields.is_empty() {
            let parts: Vec<String> = c
                .fields
                .iter()
                .map(|f| format!("`{}`: {} -> {}", f.field, f.before, f.after))
                .collect();
            out.push_str(&format!(" ({})", parts.join(", ")));
        }
        out.push('\n');
    }
    out
}

fn diff_map<T, F>(
    base: &BTreeMap<String, T>,
    target: &BTreeMap<String, T>,
    category: &str,
    out: &mut Vec<ElementChange>,
    cmp: F,
) where
    F: Fn(&T, &T) -> Vec<FieldDelta>,
{
    let mut keys: BTreeSet<&String> = BTreeSet::new();
    keys.extend(base.keys());
    keys.extend(target.keys());

    for k in keys {
        match (base.get(k), target.get(k)) {
            (None, Some(_)) => out.push(ElementChange {
                category: category.to_string(),
                name: k.clone(),
                kind: ChangeKind::Added,
                fields: Vec::new(),
            }),
            (Some(_), None) => out.push(ElementChange {
                category: category.to_string(),
                name: k.clone(),
                kind: ChangeKind::Removed,
                fields: Vec::new(),
            }),
            (Some(a), Some(b)) => {
                let fields = cmp(a, b);
                if !fields.is_empty() {
                    out.push(ElementChange {
                        category: category.to_string(),
                        name: k.clone(),
                        kind: ChangeKind::Modified,
                        fields,
                    });
                }
            }
            (None, None) => {}
        }
    }
}

fn cmp_f64(out: &mut Vec<FieldDelta>, field: &str, a: f64, b: f64) {
    if (a - b).abs() > 1e-4 {
        let norm = |v: f64| if v.abs() < 0.5e-4 { 0.0 } else { v };
        out.push(FieldDelta {
            field: field.to_string(),
            before: format!("{:.4}", norm(a)),
            after: format!("{:.4}", norm(b)),
        });
    }
}

fn cmp_str(out: &mut Vec<FieldDelta>, field: &str, a: &str, b: &str) {
    if a != b {
        out.push(FieldDelta {
            field: field.to_string(),
            before: a.to_string(),
            after: b.to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use revcraft_bim::{Level, Wall};
    use revcraft_geom::Vec2;

    fn mk_wall(id: u64, name: &str, a: Vec2, b: Vec2, h: f64, t: f64) -> Wall {
        Wall {
            id,
            name: name.to_string(),
            mark: name.to_string(),
            level: "L1".to_string(),
            top_level: None,
            start: a,
            end: b,
            curve: revcraft_geom::WallCurve::Line,
            height_m: h,
            thickness_m: t,
            assembly_type: "Exterior_300mm".to_string(),
            is_curtain: false,
            structural: true,
            phase: "New Construction".to_string(),
            workset: "Architecture".to_string(),
            params: BTreeMap::new(),
        }
    }

    #[test]
    fn semantic_diff_tracks_added_removed_modified_and_cost() {
        let mut a = BimModel::default();
        a.levels.insert(
            "L1".into(),
            Level {
                id: 1,
                name: "L1".into(),
                elevation_m: 0.0,
            },
        );
        a.walls.insert(
            "W1".into(),
            mk_wall(2, "W1", Vec2::new(0.0, 0.0), Vec2::new(6.0, 0.0), 3.0, 0.2),
        );
        a.walls.insert(
            "W_OLD".into(),
            mk_wall(
                3,
                "W_OLD",
                Vec2::new(0.0, 0.0),
                Vec2::new(0.0, 4.0),
                3.0,
                0.2,
            ),
        );

        let mut b = a.clone();
        b.walls.remove("W_OLD");
        if let Some(w1) = b.walls.get_mut("W1") {
            w1.height_m = 3.6;
        }
        b.walls.insert(
            "W_NEW".into(),
            mk_wall(
                4,
                "W_NEW",
                Vec2::new(6.0, 0.0),
                Vec2::new(6.0, 4.0),
                3.6,
                0.25,
            ),
        );

        let d = diff_models(&a, &b);
        assert_eq!(d.added, 1);
        assert_eq!(d.removed, 1);
        assert_eq!(d.modified, 1);
        assert!(diff_to_markdown(&d).contains("height_m"));
    }
}
