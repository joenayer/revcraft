//! Pure-Rust ISO 10303-21 STEP Physical File tokenizer, entity graph, and
//! `IfcLocalPlacement` -> `IfcAxis2Placement3D` 4x4 transform chain resolver.

use revcraft_geom::Vec3;
use std::collections::BTreeMap;

/// Typed ISO 10303-21 STEP attribute value.
#[derive(Debug, Clone, PartialEq)]
pub enum StepValue {
    Null,
    Derived,
    Ref(u64),
    Int(i64),
    Real(f64),
    String(String),
    Enum(String),
    List(Vec<StepValue>),
    Typed(String, Box<StepValue>),
}

impl StepValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::Enum(s) => Some(s.as_str()),
            Self::Typed(_, inner) => inner.as_str(),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Real(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            Self::Typed(_, inner) => inner.as_f64(),
            _ => None,
        }
    }

    pub fn as_ref(&self) -> Option<u64> {
        match self {
            Self::Ref(id) => Some(*id),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[StepValue]> {
        match self {
            Self::List(items) => Some(items.as_slice()),
            _ => None,
        }
    }
}

/// Parsed `#<id> = <TYPE_NAME>(<args...>);` entity instance.
#[derive(Debug, Clone, PartialEq)]
pub struct StepEntity {
    pub id: u64,
    pub type_name: String,
    pub args: Vec<StepValue>,
}

/// Parsed STEP entity graph keyed by `#id`.
#[derive(Debug, Clone, Default)]
pub struct StepGraph {
    pub entities: BTreeMap<u64, StepEntity>,
}

/// 4x4 rigid transform (origin + orthonormal local axes X, Y, Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement3D {
    pub origin: Vec3,
    pub x_axis: Vec3,
    pub y_axis: Vec3,
    pub z_axis: Vec3,
}

impl Default for Placement3D {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            x_axis: Vec3::new(1.0, 0.0, 0.0),
            y_axis: Vec3::new(0.0, 1.0, 0.0),
            z_axis: Vec3::new(0.0, 0.0, 1.0),
        }
    }
}

impl Placement3D {
    /// Transforms a point from this local frame into the parent/world frame.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.origin
            .plus(self.x_axis.scale(p.x))
            .plus(self.y_axis.scale(p.y))
            .plus(self.z_axis.scale(p.z))
    }

    /// Transforms a direction vector from this local frame into the parent/world frame.
    pub fn transform_dir(&self, d: Vec3) -> Vec3 {
        self.x_axis
            .scale(d.x)
            .plus(self.y_axis.scale(d.y))
            .plus(self.z_axis.scale(d.z))
    }

    /// Composes `parent * local`.
    pub fn compose(parent: Self, local: Self) -> Self {
        Self {
            origin: parent.transform_point(local.origin),
            x_axis: parent.transform_dir(local.x_axis),
            y_axis: parent.transform_dir(local.y_axis),
            z_axis: parent.transform_dir(local.z_axis),
        }
    }
}

impl StepGraph {
    /// Parses all `#id = TYPE(...);` entities from the `DATA;` section of a STEP string.
    pub fn parse(input: &str) -> Self {
        let mut graph = Self::default();
        let cleaned = strip_step_comments(input);
        let bytes = cleaned.as_bytes();
        let mut i = 0usize;

        while i < bytes.len() {
            if bytes[i] == b'#'
                && let Some((entity, next_i)) = parse_entity_stmt(&cleaned, i)
            {
                graph.entities.insert(entity.id, entity);
                i = next_i;
                continue;
            }
            i += 1;
        }
        graph
    }

    /// Resolves an `IfcLocalPlacement` chain to a world-space `Placement3D`.
    pub fn resolve_placement(&self, placement_id: u64, depth: usize) -> Placement3D {
        if depth > 32 {
            return Placement3D::default();
        }
        let Some(ent) = self.entities.get(&placement_id) else {
            return Placement3D::default();
        };
        if ent.type_name != "IFCLOCALPLACEMENT" {
            return Placement3D::default();
        }
        let parent = ent
            .args
            .first()
            .and_then(StepValue::as_ref)
            .map_or_else(Placement3D::default, |pid| {
                self.resolve_placement(pid, depth + 1)
            });
        let local = ent
            .args
            .get(1)
            .and_then(StepValue::as_ref)
            .map_or_else(Placement3D::default, |aid| {
                self.resolve_axis2_placement_3d(aid)
            });
        Placement3D::compose(parent, local)
    }

    fn resolve_axis2_placement_3d(&self, axis_id: u64) -> Placement3D {
        let Some(ent) = self.entities.get(&axis_id) else {
            return Placement3D::default();
        };
        if ent.type_name != "IFCAXIS2PLACEMENT3D" {
            return Placement3D::default();
        }
        let origin = ent
            .args
            .first()
            .and_then(StepValue::as_ref)
            .map_or(Vec3::ZERO, |id| self.resolve_vec3(id, Vec3::ZERO));
        let z_raw = ent
            .args
            .get(1)
            .and_then(StepValue::as_ref)
            .map_or(Vec3::new(0.0, 0.0, 1.0), |id| {
                self.resolve_vec3(id, Vec3::new(0.0, 0.0, 1.0))
            });
        let z_axis = z_raw.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
        let x_raw = ent
            .args
            .get(2)
            .and_then(StepValue::as_ref)
            .map_or(Vec3::new(1.0, 0.0, 0.0), |id| {
                self.resolve_vec3(id, Vec3::new(1.0, 0.0, 0.0))
            });
        // Gram-Schmidt orthonormalization per ISO 10303-42 / IFC4.3
        let proj = x_raw.minus(z_axis.scale(x_raw.dot(z_axis)));
        let x_axis = proj.normalize().unwrap_or(Vec3::new(1.0, 0.0, 0.0));
        let y_axis = z_axis.cross(x_axis);
        Placement3D {
            origin,
            x_axis,
            y_axis,
            z_axis,
        }
    }

    fn resolve_vec3(&self, id: u64, default: Vec3) -> Vec3 {
        let Some(ent) = self.entities.get(&id) else {
            return default;
        };
        let Some(list) = ent.args.first().and_then(StepValue::as_list) else {
            return default;
        };
        let x = list
            .first()
            .and_then(StepValue::as_f64)
            .unwrap_or(default.x);
        let y = list.get(1).and_then(StepValue::as_f64).unwrap_or(default.y);
        let z = list.get(2).and_then(StepValue::as_f64).unwrap_or(default.z);
        Vec3::new(x, y, z)
    }
}

fn strip_step_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut span_start = 0usize;
    let mut in_str = false;
    while i < bytes.len() {
        if !in_str && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push_str(&input[span_start..i]);
            out.push(' ');
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            span_start = i;
            continue;
        }
        if bytes[i] == b'\'' {
            if in_str && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            in_str = !in_str;
        }
        i += 1;
    }
    if span_start < bytes.len() {
        out.push_str(&input[span_start..]);
    }
    out
}

fn parse_entity_stmt(s: &str, start: usize) -> Option<(StepEntity, usize)> {
    let bytes = s.as_bytes();
    let mut i = start + 1; // skip '#'
    let id_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == id_start {
        return None;
    }
    let id = s[id_start..i].parse::<u64>().ok()?;
    skip_ws(bytes, &mut i);
    if i >= bytes.len() || bytes[i] != b'=' {
        return None;
    }
    i += 1;
    skip_ws(bytes, &mut i);
    let name_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let type_name = s[name_start..i].to_ascii_uppercase();
    skip_ws(bytes, &mut i);
    if i >= bytes.len() || bytes[i] != b'(' {
        return None;
    }
    let (args, next_i) = parse_arg_list(s, i)?;
    let mut end_i = next_i;
    skip_ws(bytes, &mut end_i);
    if end_i < bytes.len() && bytes[end_i] == b';' {
        end_i += 1;
    }
    Some((
        StepEntity {
            id,
            type_name,
            args,
        },
        end_i,
    ))
}

fn parse_arg_list(s: &str, start: usize) -> Option<(Vec<StepValue>, usize)> {
    let bytes = s.as_bytes();
    let mut i = start + 1; // skip '('
    let mut items = Vec::new();
    loop {
        skip_ws(bytes, &mut i);
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b')' {
            return Some((items, i + 1));
        }
        let (val, next_i) = parse_value(s, i)?;
        items.push(val);
        i = next_i;
        skip_ws(bytes, &mut i);
        if i < bytes.len() && bytes[i] == b',' {
            i += 1;
        }
    }
}

fn parse_value(s: &str, start: usize) -> Option<(StepValue, usize)> {
    let bytes = s.as_bytes();
    let mut i = start;
    skip_ws(bytes, &mut i);
    if i >= bytes.len() {
        return None;
    }
    match bytes[i] {
        b'$' => Some((StepValue::Null, i + 1)),
        b'*' => Some((StepValue::Derived, i + 1)),
        b'(' => {
            let (list, next) = parse_arg_list(s, i)?;
            Some((StepValue::List(list), next))
        }
        b'#' => {
            i += 1;
            let num_start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let id = s[num_start..i].parse::<u64>().ok()?;
            Some((StepValue::Ref(id), i))
        }
        b'\'' => {
            i += 1;
            let mut seg_start = i;
            let mut out = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    out.push_str(&s[seg_start..i]);
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        out.push('\'');
                        i += 2;
                        seg_start = i;
                        continue;
                    }
                    return Some((StepValue::String(out), i + 1));
                }
                i += 1;
            }
            None
        }
        b'.' => {
            i += 1;
            let e_start = i;
            while i < bytes.len() && bytes[i] != b'.' {
                i += 1;
            }
            let en = s[e_start..i].to_string();
            Some((StepValue::Enum(en), (i + 1).min(bytes.len())))
        }
        b'+' | b'-' | b'0'..=b'9' => {
            let n_start = i;
            let mut is_real = false;
            if bytes[i] == b'+' || bytes[i] == b'-' {
                i += 1;
            }
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || bytes[i] == b'.'
                    || bytes[i] == b'e'
                    || bytes[i] == b'E'
                    || ((bytes[i] == b'+' || bytes[i] == b'-')
                        && i > n_start
                        && (bytes[i - 1] == b'e' || bytes[i - 1] == b'E')))
            {
                if matches!(bytes[i], b'.' | b'e' | b'E') {
                    is_real = true;
                }
                i += 1;
            }
            let tok = &s[n_start..i];
            if is_real {
                let v = tok.parse::<f64>().ok()?;
                Some((StepValue::Real(v), i))
            } else {
                let v = tok.parse::<i64>().ok()?;
                Some((StepValue::Int(v), i))
            }
        }
        c if c.is_ascii_alphabetic() || c == b'_' => {
            let t_start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let tname = s[t_start..i].to_ascii_uppercase();
            skip_ws(bytes, &mut i);
            if i < bytes.len() && bytes[i] == b'(' {
                let (mut inner, next) = parse_arg_list(s, i)?;
                let val = if inner.len() == 1 {
                    inner.remove(0)
                } else {
                    StepValue::List(inner)
                };
                Some((StepValue::Typed(tname, Box::new(val)), next))
            } else {
                Some((StepValue::Enum(tname), i))
            }
        }
        _ => None,
    }
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_step_entities_and_resolves_placement_chain() {
        let step = "\
ISO-10303-21;
DATA;
/* sample comment */
#1=IFCCARTESIANPOINT((1.,2.,3.));
#2=IFCDIRECTION((0.,0.,1.));
#3=IFCDIRECTION((0.,1.,0.));
#4=IFCAXIS2PLACEMENT3D(#1,#2,#3);
#5=IFCLOCALPLACEMENT($,#4);
#6=IFCCARTESIANPOINT((2.,0.,0.));
#7=IFCAXIS2PLACEMENT3D(#6,$,$);
#8=IFCLOCALPLACEMENT(#5,#7);
ENDSEC;
";
        let g = StepGraph::parse(step);
        assert_eq!(g.entities.len(), 8);
        let pl = g.resolve_placement(8, 0);
        // Parent origin (1,2,3) with local X = (0,1,0), so local (2,0,0) maps to (1,4,3)
        assert!((pl.origin.x - 1.0).abs() < 1e-6);
        assert!((pl.origin.y - 4.0).abs() < 1e-6);
        assert!((pl.origin.z - 3.0).abs() < 1e-6);
    }
}
