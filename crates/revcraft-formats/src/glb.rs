//! Pure-Rust binary glTF 2.0 (`.glb`) and Wavefront `.obj` exporters.
//! Converts internal Z-up meters into glTF Y-up meters with per-element PBR
//! materials and BIM `extras` metadata.

use revcraft_bim::BimModel;
use revcraft_geom::ColorRgb;
use serde_json::json;
use std::fmt::Write as _;

/// Exports all 3D geometry in `model` to a valid binary glTF 2.0 (`.glb`) buffer.
pub fn export_glb(model: &BimModel) -> Vec<u8> {
    let meshes = model.build_meshes();
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut gltf_meshes = Vec::new();
    let mut nodes = Vec::new();
    let mut materials = Vec::new();

    for (idx, (name, cat, elem_id, mesh)) in meshes.iter().enumerate() {
        if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
            continue;
        }
        let color = mesh.color.unwrap_or_else(|| cat.default_color());
        let mat_idx = materials.len();
        materials.push(json!({
            "name": format!("{:?}", cat),
            "pbrMetallicRoughness": {
                "baseColorFactor": [color.r, color.g, color.b, color.alpha],
                "metallicFactor": 0.1,
                "roughnessFactor": 0.75
            },
            "alphaMode": if color.alpha < 0.99 { "BLEND" } else { "OPAQUE" }
        }));

        // Positions (Z-up -> Y-up: (x, z, -y))
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let pos_offset = bin.len();
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        for v in &mesh.vertices {
            let p = [v.x as f32, v.z as f32, -(v.y as f32)];
            for k in 0..3 {
                min_p[k] = min_p[k].min(p[k]);
                max_p[k] = max_p[k].max(p[k]);
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        let pos_len = bin.len() - pos_offset;
        let pos_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": pos_offset,
            "byteLength": pos_len,
            "target": 34962
        }));
        let pos_acc = accessors.len();
        accessors.push(json!({
            "bufferView": pos_bv,
            "componentType": 5126,
            "count": mesh.vertices.len(),
            "type": "VEC3",
            "min": min_p,
            "max": max_p
        }));

        // Indices
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let idx_offset = bin.len();
        for &[a, b, c] in &mesh.triangles {
            bin.extend_from_slice(&a.to_le_bytes());
            bin.extend_from_slice(&b.to_le_bytes());
            bin.extend_from_slice(&c.to_le_bytes());
        }
        let idx_len = bin.len() - idx_offset;
        let idx_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": idx_offset,
            "byteLength": idx_len,
            "target": 34963
        }));
        let idx_acc = accessors.len();
        accessors.push(json!({
            "bufferView": idx_bv,
            "componentType": 5125,
            "count": mesh.triangles.len() * 3,
            "type": "SCALAR"
        }));

        let mesh_idx = gltf_meshes.len();
        gltf_meshes.push(json!({
            "name": name,
            "primitives": [{
                "attributes": { "POSITION": pos_acc },
                "indices": idx_acc,
                "material": mat_idx
            }]
        }));
        nodes.push(json!({
            "name": name,
            "mesh": mesh_idx,
            "extras": {
                "element_id": elem_id,
                "category": cat.label(),
                "index": idx
            }
        }));
    }

    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let root_nodes: Vec<usize> = (0..nodes.len()).collect();
    let gltf = json!({
        "asset": {
            "version": "2.0",
            "generator": "RevCraft 0.1.0 (Pure-Rust BIM Engine)"
        },
        "scene": 0,
        "scenes": [{ "name": model.project_name, "nodes": root_nodes }],
        "nodes": nodes,
        "meshes": gltf_meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });

    let mut json_bytes = serde_json::to_vec(&gltf).unwrap_or_default();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON chunk
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    // BIN chunk
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

/// Exports all 3D geometry in `model` to Wavefront `.obj`.
pub fn export_obj(model: &BimModel) -> String {
    let mut out = String::with_capacity(2048);
    let _ = writeln!(out, "# RevCraft 0.1.0 OBJ Export - {}", model.project_name);
    let mut v_offset: u32 = 1;
    for (name, cat, _, mesh) in model.build_meshes() {
        let _ = writeln!(out, "o {name}_{}", cat.label().replace(' ', "_"));
        for v in &mesh.vertices {
            let _ = writeln!(out, "v {:.6} {:.6} {:.6}", v.x, v.y, v.z);
        }
        for &[a, b, c] in &mesh.triangles {
            let _ = writeln!(
                out,
                "f {} {} {}",
                a + v_offset,
                b + v_offset,
                c + v_offset
            );
        }
        v_offset += mesh.vertices.len() as u32;
    }
    out
}

#[allow(dead_code)]
fn _color_unused(_: ColorRgb) {}
