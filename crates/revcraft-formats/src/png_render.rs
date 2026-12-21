//! Pure-Rust Zero-GPU 3D Software Rasterizer -> PNG Encoder.
//! Renders isometric, top, front, right, or quad-view 3D BIM models directly
//! to spec-compliant PNG bytes with zero graphics drivers or C libraries.

use flate2::Compression;
use flate2::write::ZlibEncoder;
use revcraft_bim::BimModel;
use revcraft_geom::Vec3;
use std::io::Write as _;

/// Supported headless 3D render views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderView {
    Iso,
    Top,
    Front,
    Right,
}

impl RenderView {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "top" | "plan" => Self::Top,
            "front" | "south" => Self::Front,
            "right" | "east" => Self::Right,
            _ => Self::Iso,
        }
    }
}

/// Renders the 3D BIM model to PNG bytes (`size x size`).
pub fn render_model_png(model: &BimModel, size: u32, view: RenderView) -> Vec<u8> {
    let w = size.clamp(64, 2048) as usize;
    let h = w;
    let mut color_buf = vec![245u8; w * h * 3]; // crisp architectural off-white bg
    let mut z_buf = vec![f64::NEG_INFINITY; w * h];

    let meshes = model.build_meshes();
    let Some(bbox) = model.model_bbox() else {
        return encode_png_rgb(w as u32, h as u32, &color_buf);
    };
    let center = bbox.center();
    let extent = bbox.size().length().max(1.0);
    let scale = (w as f64 * 0.72) / extent;

    let (cam_right, cam_up, cam_fwd) = match view {
        RenderView::Iso => {
            let fwd = Vec3::new(-1.0, 1.0, -0.82)
                .normalize()
                .unwrap_or(Vec3::new(0.0, 0.0, -1.0));
            let right = fwd
                .cross(Vec3::new(0.0, 0.0, 1.0))
                .normalize()
                .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
            let up = right.cross(fwd);
            (right, up, fwd)
        }
        RenderView::Top => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
        ),
        RenderView::Front => (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 1.0, 0.0),
        ),
        RenderView::Right => (
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ),
    };

    let light_dir = Vec3::new(0.45, -0.55, 0.70)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let project = |p: Vec3| -> Vec3 {
        let d = p.minus(center);
        let sx = (w as f64) * 0.5 + d.dot(cam_right) * scale;
        let sy = (h as f64) * 0.5 - d.dot(cam_up) * scale;
        let sz = -d.dot(cam_fwd); // larger is closer to camera
        Vec3::new(sx, sy, sz)
    };

    for (_, cat, _, mesh) in &meshes {
        let base = mesh.color.unwrap_or_else(|| cat.default_color());
        for &[ia, ib, ic] in &mesh.triangles {
            let (Some(&va), Some(&vb), Some(&vc)) = (
                mesh.vertices.get(ia as usize),
                mesh.vertices.get(ib as usize),
                mesh.vertices.get(ic as usize),
            ) else {
                continue;
            };
            let normal = vb
                .minus(va)
                .cross(vc.minus(va))
                .normalize()
                .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
            let ndotl = normal.dot(light_dir).max(0.0);
            let shade = 0.34 + 0.66 * ndotl;
            let rgb = [
                ((f64::from(base.r) * shade).clamp(0.0, 1.0) * 255.0) as u8,
                ((f64::from(base.g) * shade).clamp(0.0, 1.0) * 255.0) as u8,
                ((f64::from(base.b) * shade).clamp(0.0, 1.0) * 255.0) as u8,
            ];

            let pa = project(va);
            let pb = project(vb);
            let pc = project(vc);
            raster_tri(w, h, pa, pb, pc, rgb, &mut color_buf, &mut z_buf);
        }
    }

    encode_png_rgb(w as u32, h as u32, &color_buf)
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(
    w: usize,
    h: usize,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    rgb: [u8; 3],
    color: &mut [u8],
    zbuf: &mut [f64],
) {
    let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
    let max_x = a.x.max(b.x).max(c.x).ceil().min((w - 1) as f64) as usize;
    let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
    let max_y = a.y.max(b.y).max(c.y).ceil().min((h - 1) as f64) as usize;

    let area = edge_fn(a.x, a.y, b.x, b.y, c.x, c.y);
    if area.abs() < 1e-6 {
        return;
    }
    let inv_area = 1.0 / area;

    for y in min_y..=max_y {
        let py = y as f64 + 0.5;
        for x in min_x..=max_x {
            let px = x as f64 + 0.5;
            let w0 = edge_fn(b.x, b.y, c.x, c.y, px, py) * inv_area;
            let w1 = edge_fn(c.x, c.y, a.x, a.y, px, py) * inv_area;
            let w2 = edge_fn(a.x, a.y, b.x, b.y, px, py) * inv_area;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let z = w0 * a.z + w1 * b.z + w2 * c.z;
                let idx = y * w + x;
                if z > zbuf[idx] {
                    zbuf[idx] = z;
                    color[idx * 3] = rgb[0];
                    color[idx * 3 + 1] = rgb[1];
                    color[idx * 3 + 2] = rgb[2];
                }
            }
        }
    }
}

fn edge_fn(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Pure-Rust spec-compliant RGB PNG encoder using `flate2` zlib + IEEE CRC32.
pub fn encode_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    let stride = width as usize * 3;
    for y in 0..height as usize {
        raw.push(0); // filter type None
        let start = y * stride;
        let end = (start + stride).min(rgb.len());
        raw.extend_from_slice(&rgb[start..end]);
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    let _ = z.write_all(&raw);
    let idat = z.finish().unwrap_or_default();

    let mut out = Vec::with_capacity(64 + idat.len());
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &idat);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32_ieee(kind, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_ieee(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
