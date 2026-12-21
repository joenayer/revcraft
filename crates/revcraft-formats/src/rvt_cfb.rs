//! Clean-room Microsoft OLE2 / Compound File Binary ([MS-CFB]) parser for
//! Autodesk Revit `.rvt` / `.rfa` files (read-only inspection).
//! Extracts directory inventory, `BasicFileInfo`, `RevitPreview4.0` PNG,
//! `TransmissionData`, `PartAtom`, `Formats/Latest`, `Global/ElemTable` (12/28/40-byte strides),
//! `Global/PartitionTable`, `Global/History` (mixed-endian episode GUIDs),
//! `Partitions/*` (`GStep` + 2024+ bounding boxes), RFC 1950 zlib + truncated-gzip streams,
//! and per-stream semantic coverage grading.

use flate2::read::{DeflateDecoder, ZlibDecoder};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use thiserror::Error;

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const NOSTREAM: u32 = 0xFFFF_FFFF;
/// Revit checksum-paged stream geometry (64,896-byte payload + 353-byte ECC trailer).
pub const REVIT_PAGE_TOTAL: usize = 65_249;
pub const REVIT_PAGE_PAYLOAD: usize = 64_896;

#[derive(Debug, Error)]
pub enum RvtCfbError {
    #[error("file too short or not a valid OLE2/CFB container")]
    InvalidMagic,
    #[error("unsupported CFB sector shift: {0}")]
    UnsupportedSectorShift(u16),
    #[error("corrupted CFB stream or out-of-bounds offset")]
    CorruptedStream,
    #[error("deflate decompression failed: {0}")]
    Decompress(String),
    #[error("compressed stream exceeded safety limit of {0} bytes")]
    StreamTooLarge(usize),
}

/// Detected `Global/ElemTable` record stride across Revit format generations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ElemTableStride {
    /// 12-byte compact/family element table records.
    Compact12,
    /// 28-byte pre-2024 project element table records (`i32` ID + trailing `u32` owner/partition ref).
    Legacy28,
    /// 40-byte Revit 2024+ project element table records (`i64` ElementId + trailing `u32` ref).
    Revit2024Plus40,
    /// Unrecognized or empty stride.
    Unknown(usize),
}

/// Decoded `Global/ElemTable` summary with stride classification and owner/partition edges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElemTableSummary {
    pub version: u8,
    pub record_count: usize,
    pub stride: ElemTableStride,
    pub sample_ids: Vec<i64>,
    pub owner_edges: Vec<(i64, u32)>,
}

/// Clean-room class schema entry extracted from `Formats/Latest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatsClassEntry {
    pub class_name: String,
    pub parent_class: Option<String>,
}

/// Semantic decoding depth per Revit stream class (never byte-percentage weighted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamCoverageGrade {
    Full,
    Partial,
    Detected,
    None,
}

/// Per-stream semantic coverage report row for clean-room RVT forensics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamCoverageEntry {
    pub stream_class: String,
    pub present: bool,
    pub grade: StreamCoverageGrade,
    pub detail: String,
}

/// Decoded Revit 2024+ `Partitions/*` element record header + bounding box (feet).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartitionElementRecord {
    pub element_id: u64,
    pub built_in_category: i64,
    pub placement_kind: u32,
    pub bbox_ft: Option<[f64; 6]>,
}

/// Structured clean-room fields parsed from Revit's UTF-16LE `BasicFileInfo` stream.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicFileInfoDetails {
    pub format_year: Option<u32>,
    pub revit_build: Option<String>,
    pub worksharing: Option<String>,
    pub username: Option<String>,
    pub central_model_path: Option<String>,
    pub last_save_path: Option<String>,
    pub locale: Option<String>,
    pub unique_document_guid: Option<String>,
}

impl BasicFileInfoDetails {
    /// Returns true when the file was saved in a newer Revit release than `target_year`.
    pub fn is_saved_in_later_version(&self, target_year: u32) -> bool {
        self.format_year.is_some_and(|y| y > target_year)
    }
}

/// Clean-room `.rfa` family metadata & bounding-box summary from `PartAtom` + `Partitions/*`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FamilyGeometrySummary {
    pub is_family_file: bool,
    pub family_title: Option<String>,
    pub category: Option<String>,
    pub parameter_names: Vec<String>,
    pub partition_bbox_count: usize,
    pub union_bbox_ft: Option<[f64; 6]>,
}

/// Clean-room `.rfa` solid form kind decoded from family streams (`PartAtom` / `Partitions/*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RfaSolidKind {
    Extrusion,
    Sweep,
    Revolve,
    Blend,
}

/// Decoded clean-room `.rfa` parametric solid primitive (converted to SI meters).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RfaSolidPrimitive {
    pub id: String,
    pub kind: RfaSolidKind,
    pub is_void: bool,
    /// 2D profile loop in meters (`(x, y)`), closed implicitly.
    pub profile_2d_m: Vec<[f64; 2]>,
    /// Extrusion / blend height in meters (or sweep path length / revolve radius).
    pub depth_m: f64,
    /// Optional 3D sweep path polyline in meters (for `Sweep`).
    pub sweep_path_m: Vec<[f64; 3]>,
    /// Sweep angle in degrees (for `Revolve`, e.g. `360.0`).
    pub revolve_deg: Option<f64>,
    /// Axis-aligned bounding box in meters `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    pub bbox_m: [f64; 6],
    /// True if recovered from explicit profile/path tokens; false if synthesized from partition bbox.
    pub exact_profile_recovered: bool,
}

/// Clean-room `.rfa` geometry recovery report with explicit diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RfaGeometryReport {
    pub primitives: Vec<RfaSolidPrimitive>,
    pub exact_count: usize,
    pub bbox_fallback_count: usize,
    pub diagnostics: Vec<String>,
}

/// Summary of an inspected `.rvt` / `.rfa` Compound File Binary archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RvtInspection {
    pub major_version: u16,
    pub sector_size: usize,
    pub stream_count: usize,
    pub streams: Vec<RvtStreamEntry>,
    pub basic_file_info: BTreeMap<String, String>,
    pub basic_file_info_details: BasicFileInfoDetails,
    pub has_preview_png: bool,
    pub preview_png_bytes: usize,
    pub elem_table_count: Option<usize>,
    pub elem_table_sample_ids: Vec<i64>,
    pub elem_table_summary: Option<ElemTableSummary>,
    pub formats_latest_classes: Vec<FormatsClassEntry>,
    pub partition_table_names: Vec<String>,
    pub history_episode_guids: Vec<String>,
    pub sample_unique_ids: Vec<String>,
    pub has_part_atom: bool,
    pub part_atom_types: Vec<String>,
    pub family_summary: FamilyGeometrySummary,
    pub rfa_geometry: RfaGeometryReport,
    pub has_transmission_data: bool,
    pub partition_streams: usize,
    pub partition_gzip_members: usize,
    pub partition_gstep_count: usize,
    pub partition_elements_sample: Vec<PartitionElementRecord>,
    pub stream_coverage: Vec<StreamCoverageEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RvtStreamEntry {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
struct DirEntry {
    name: String,
    obj_type: u8,
    left_id: u32,
    right_id: u32,
    child_id: u32,
    start_sector: u32,
    stream_size: u64,
}

/// Parses a Revit `.rvt` or `.rfa` OLE2/CFB byte slice without external dependencies.
pub fn inspect_rvt_bytes(data: &[u8]) -> Result<RvtInspection, RvtCfbError> {
    if data.len() < 512 || data[0..8] != CFB_MAGIC {
        return Err(RvtCfbError::InvalidMagic);
    }
    let major_version = read_u16(data, 0x1A)?;
    let sector_shift = read_u16(data, 0x1E)?;
    let mini_sector_shift = read_u16(data, 0x20)?;
    if sector_shift != 9 && sector_shift != 12 {
        return Err(RvtCfbError::UnsupportedSectorShift(sector_shift));
    }
    let sector_size = 1usize << sector_shift;
    let mini_sector_size = 1usize << mini_sector_shift.min(9);
    let first_dir_sector = read_u32(data, 0x30)?;
    let mini_cutoff = read_u32(data, 0x38)? as u64;
    let first_mini_fat_sector = read_u32(data, 0x3C)?;

    // Build FAT from DIFAT entries in header (up to 109 FAT sectors)
    let mut fat: Vec<u32> = Vec::new();
    for i in 0..109usize {
        let fat_sec = read_u32(data, 0x4C + i * 4)?;
        if fat_sec == NOSTREAM || fat_sec == ENDOFCHAIN || fat_sec >= 0xFFFF_FFFC {
            continue;
        }
        if let Some(off) = checked_sector_offset(fat_sec, sector_size)
            && let Some(end) = off.checked_add(sector_size)
            && end <= data.len()
        {
            for &chunk in data[off..end].as_chunks::<4>().0 {
                fat.push(u32::from_le_bytes(chunk));
            }
        }
    }

    // Read directory stream
    let dir_bytes = read_fat_chain(data, &fat, first_dir_sector, sector_size, None)?;
    let mut entries = Vec::new();
    for chunk in dir_bytes.as_chunks::<128>().0 {
        let name_len = read_u16(chunk, 64)? as usize;
        let obj_type = chunk[66];
        let left_id = read_u32(chunk, 68)?;
        let right_id = read_u32(chunk, 72)?;
        let child_id = read_u32(chunk, 76)?;
        let start_sector = read_u32(chunk, 116)?;
        let stream_size = if major_version >= 4 {
            read_u64(chunk, 120)?
        } else {
            read_u32(chunk, 120)? as u64
        };
        let utf16_len = name_len.min(64) / 2;
        let mut units = Vec::with_capacity(utf16_len);
        for k in 0..utf16_len {
            let u = u16::from_le_bytes([chunk[k * 2], chunk[k * 2 + 1]]);
            if u != 0 {
                units.push(u);
            }
        }
        let name = String::from_utf16_lossy(&units);
        entries.push(DirEntry {
            name,
            obj_type,
            left_id,
            right_id,
            child_id,
            start_sector,
            stream_size,
        });
    }

    // Read mini-stream & mini-FAT if present
    let mini_stream = if let Some(root) = entries.first() {
        if root.start_sector != ENDOFCHAIN && root.start_sector != NOSTREAM && root.stream_size > 0
        {
            read_fat_chain(
                data,
                &fat,
                root.start_sector,
                sector_size,
                Some(root.stream_size as usize),
            )
            .unwrap_or_default()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let mini_fat: Vec<u32> =
        if first_mini_fat_sector != ENDOFCHAIN && first_mini_fat_sector != NOSTREAM {
            let raw = read_fat_chain(data, &fat, first_mini_fat_sector, sector_size, None)
                .unwrap_or_default();
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_le_bytes(c))
                .collect()
        } else {
            Vec::new()
        };

    // Walk full directory tree preserving full paths (e.g. Global/Latest vs Formats/Latest)
    let mut path_map: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(root) = entries.first() {
        walk_tree(&entries, root.child_id, "", &mut path_map, 0);
    }

    let mut streams = Vec::new();
    let mut basic_file_info = BTreeMap::new();
    let mut has_preview_png = false;
    let mut preview_png_bytes = 0usize;
    let mut elem_table_count = None;
    let mut elem_table_sample_ids = Vec::new();
    let mut elem_table_summary: Option<ElemTableSummary> = None;
    let mut has_formats_latest = false;
    let mut formats_latest_classes = Vec::new();
    let mut has_partition_table = false;
    let mut partition_table_names = Vec::new();
    let mut has_history_stream = false;
    let mut history_episode_guids = Vec::new();
    let mut has_part_atom = false;
    let mut part_atom_types = Vec::new();
    let mut part_atom_raw: Option<Vec<u8>> = None;
    let mut has_transmission_data = false;
    let mut partition_streams = 0usize;
    let mut partition_gzip_members = 0usize;
    let mut partition_gstep_count = 0usize;
    let mut partition_elements_sample = Vec::new();

    for (path, &idx) in &path_map {
        let entry = &entries[idx];
        if entry.obj_type != 2 {
            continue;
        }
        streams.push(RvtStreamEntry {
            path: path.clone(),
            size: entry.stream_size,
        });

        let payload = read_stream(
            data,
            &fat,
            &mini_stream,
            &mini_fat,
            entry,
            sector_size,
            mini_sector_size,
            mini_cutoff,
        );
        if let Ok(bytes) = payload {
            if path.eq_ignore_ascii_case("BasicFileInfo") {
                basic_file_info = parse_basic_file_info(&bytes);
            } else if path.to_ascii_lowercase().starts_with("revitpreview") {
                if let Some(png) = extract_embedded_png(&bytes) {
                    has_preview_png = true;
                    preview_png_bytes = png.len();
                }
            } else if path.eq_ignore_ascii_case("PartAtom") {
                has_part_atom = true;
                part_atom_types = parse_part_atom_types(&bytes);
                part_atom_raw = Some(bytes);
            } else if path.eq_ignore_ascii_case("TransmissionData") {
                has_transmission_data = true;
            } else if path.eq_ignore_ascii_case("Formats/Latest") {
                has_formats_latest = true;
                formats_latest_classes = parse_formats_latest(&bytes, 256);
            } else if path.eq_ignore_ascii_case("Global/ElemTable") {
                let depaged = strip_revit_pages(&bytes);
                let raw = maybe_inflate_revit_stream(&depaged).unwrap_or(depaged);
                if let Some(summary) = parse_elem_table_detailed(&raw) {
                    elem_table_count = Some(summary.record_count);
                    elem_table_sample_ids = summary.sample_ids.clone();
                    elem_table_summary = Some(summary);
                }
            } else if path.eq_ignore_ascii_case("Global/PartitionTable") {
                has_partition_table = true;
                partition_table_names = parse_partition_table(&bytes);
            } else if path.eq_ignore_ascii_case("Global/History") {
                has_history_stream = true;
                history_episode_guids = parse_history_episodes(&bytes, 64);
            } else if path.starts_with("Partitions/") || path.starts_with("partitions/") {
                partition_streams += 1;
                let (members, gsteps, recs) = decode_partition_stream_with_gsteps(&bytes, 16);
                partition_gzip_members += members;
                partition_gstep_count += gsteps;
                if partition_elements_sample.len() < 16 {
                    let take = 16 - partition_elements_sample.len();
                    partition_elements_sample.extend(recs.into_iter().take(take));
                }
            }
        }
    }

    let basic_file_info_details = extract_basic_file_info_details(&basic_file_info);
    let family_summary = build_family_geometry_summary(
        has_part_atom,
        part_atom_raw.as_deref(),
        &partition_elements_sample,
    );
    let rfa_geometry = decode_rfa_primitives(part_atom_raw.as_deref(), &partition_elements_sample);
    let sample_unique_ids: Vec<String> = if let Some(ep) = history_episode_guids.first() {
        elem_table_sample_ids
            .iter()
            .take(8)
            .map(|&id| format_revit_unique_id(ep, id))
            .collect()
    } else {
        Vec::new()
    };
    let stream_coverage = build_stream_coverage(
        !basic_file_info.is_empty(),
        basic_file_info_details.format_year.is_some()
            || basic_file_info_details.revit_build.is_some(),
        has_preview_png,
        has_part_atom,
        &rfa_geometry,
        has_transmission_data,
        has_formats_latest,
        formats_latest_classes.len(),
        elem_table_summary.as_ref(),
        has_partition_table,
        partition_table_names.len(),
        has_history_stream,
        history_episode_guids.len(),
        partition_streams,
        partition_gzip_members,
        partition_gstep_count,
        partition_elements_sample.len(),
    );

    Ok(RvtInspection {
        major_version,
        sector_size,
        stream_count: streams.len(),
        streams,
        basic_file_info,
        basic_file_info_details,
        has_preview_png,
        preview_png_bytes,
        elem_table_count,
        elem_table_sample_ids,
        elem_table_summary,
        formats_latest_classes,
        partition_table_names,
        history_episode_guids,
        sample_unique_ids,
        has_part_atom,
        part_atom_types,
        family_summary,
        rfa_geometry,
        has_transmission_data,
        partition_streams,
        partition_gzip_members,
        partition_gstep_count,
        partition_elements_sample,
        stream_coverage,
    })
}

/// Extracts structured `BasicFileInfoDetails` from parsed UTF-16LE key-value lines.
pub fn extract_basic_file_info_details(kv: &BTreeMap<String, String>) -> BasicFileInfoDetails {
    let find = |needle: &str| -> Option<String> {
        kv.iter()
            .find(|(k, _)| k.to_ascii_lowercase().contains(needle))
            .map(|(_, v)| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let revit_build = find("revit build").or_else(|| find("build"));
    let format_year = find("format")
        .and_then(|v| {
            v.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse::<u32>()
                .ok()
        })
        .or_else(|| {
            revit_build.as_deref().and_then(|b| {
                b.split(|c: char| !c.is_ascii_digit()).find_map(|tok| {
                    let y = tok.parse::<u32>().ok()?;
                    (2008..=2040).contains(&y).then_some(y)
                })
            })
        });
    BasicFileInfoDetails {
        format_year,
        revit_build,
        worksharing: find("worksharing"),
        username: find("username"),
        central_model_path: find("central model path"),
        last_save_path: find("last save path"),
        locale: find("locale"),
        unique_document_guid: find("unique document guid"),
    }
}

/// Builds a clean-room `.rfa` family metadata & geometry bounding-box summary.
pub fn build_family_geometry_summary(
    has_part_atom: bool,
    part_atom_bytes: Option<&[u8]>,
    partition_records: &[PartitionElementRecord],
) -> FamilyGeometrySummary {
    let mut summary = FamilyGeometrySummary {
        is_family_file: has_part_atom,
        ..FamilyGeometrySummary::default()
    };
    if let Some(raw) = part_atom_bytes {
        let text = String::from_utf8_lossy(raw);
        if let Some(t) = extract_xml_tag_text(&text, "title") {
            summary.family_title = Some(t);
        }
        if let Some(c) = extract_xml_tag_text(&text, "category") {
            summary.category = Some(c);
        }
        // Extract unique <A:param displayName="..."> or <param name="..."> tokens
        let mut cursor = text.as_ref();
        while let Some(pos) = cursor.find("displayName=\"") {
            let after = &cursor[pos + 13..];
            if let Some(end) = after.find('"') {
                let name = after[..end].trim().to_string();
                if !name.is_empty() && !summary.parameter_names.contains(&name) {
                    summary.parameter_names.push(name);
                }
                cursor = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    let mut union: Option<[f64; 6]> = None;
    for rec in partition_records {
        if let Some(bb) = rec.bbox_ft {
            summary.partition_bbox_count += 1;
            union = Some(match union {
                None => bb,
                Some(u) => [
                    u[0].min(bb[0]),
                    u[1].min(bb[1]),
                    u[2].min(bb[2]),
                    u[3].max(bb[3]),
                    u[4].max(bb[4]),
                    u[5].max(bb[5]),
                ],
            });
        }
    }
    summary.union_bbox_ft = union;
    summary
}

fn extract_xml_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = xml[s..].find(&close)?;
    let val = xml[s..s + e].trim();
    (!val.is_empty()).then(|| val.to_string())
}

/// Strips Revit's 353-byte ECC trailer at the end of every 65,249-byte page.
pub fn strip_revit_pages(raw: &[u8]) -> Vec<u8> {
    if raw.len() <= REVIT_PAGE_PAYLOAD {
        return raw.to_vec();
    }
    let mut out = Vec::with_capacity(raw.len());
    for page in raw.chunks(REVIT_PAGE_TOTAL) {
        let keep = page.len().min(REVIT_PAGE_PAYLOAD);
        out.extend_from_slice(&page[..keep]);
    }
    out
}

/// Scans a `Partitions/*` stream (after stripping 353-byte page trailers) for gzip or RFC 1950
/// zlib members, inflates each member with a bounded output cap, and decodes Revit 2024+ `u64`
/// element records carrying `BuiltInCategory` and 6x`f64` bounding boxes (feet).
pub fn decode_partition_stream(
    raw: &[u8],
    max_records: usize,
) -> (usize, Vec<PartitionElementRecord>) {
    let (members, _gsteps, records) = decode_partition_stream_with_gsteps(raw, max_records);
    (members, records)
}

/// Scans a `Partitions/*` stream for compressed members (truncated-gzip or RFC 1950 zlib),
/// returning `(compressed_members, gstep_marker_count, element_records)`.
pub fn decode_partition_stream_with_gsteps(
    raw: &[u8],
    max_records: usize,
) -> (usize, usize, Vec<PartitionElementRecord>) {
    let depaged = strip_revit_pages(raw);
    let mut members = 0usize;
    let mut gsteps = 0usize;
    let mut records = Vec::new();
    let mut i = 0usize;

    const MAX_MEMBERS: usize = 128;
    const MAX_MEMBER_BYTES: usize = 2 * 1024 * 1024;
    while i + 2 < depaged.len() && members < MAX_MEMBERS {
        if i + 10 < depaged.len()
            && depaged[i] == 0x1F
            && depaged[i + 1] == 0x8B
            && depaged[i + 2] == 0x08
        {
            if let Some(inflated) = inflate_gzip_member_bounded(&depaged[i..], MAX_MEMBER_BYTES) {
                members += 1;
                gsteps = gsteps.saturating_add(count_gstep_markers(&inflated));
                if records.len() < max_records {
                    extract_2024_records(&inflated, max_records - records.len(), &mut records);
                }
            }
            i += 10;
        } else if is_rfc1950_zlib_header(&depaged[i..]) {
            if let Ok(inflated) = inflate_zlib_bounded(&depaged[i..], MAX_MEMBER_BYTES)
                && !inflated.is_empty()
            {
                members += 1;
                gsteps = gsteps.saturating_add(count_gstep_markers(&inflated));
                if records.len() < max_records {
                    extract_2024_records(&inflated, max_records - records.len(), &mut records);
                }
                i += 6;
                continue;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    if members == 0 && !depaged.is_empty() {
        gsteps = count_gstep_markers(&depaged);
        extract_2024_records(&depaged, max_records, &mut records);
    }
    (members, gsteps, records)
}

/// Counts clean-room `GStep` / `GNode` / `GElem` geometry-step markers in a partition payload
/// (both ASCII and UTF-16LE encodings).
pub fn count_gstep_markers(buf: &[u8]) -> usize {
    let mut count = 0usize;
    for needle in [
        b"GStep".as_slice(),
        b"GNode".as_slice(),
        b"GElem".as_slice(),
    ] {
        count = count.saturating_add(buf.windows(needle.len()).filter(|w| *w == needle).count());
    }
    const UTF16_GSTEP: [u8; 10] = [b'G', 0, b'S', 0, b't', 0, b'e', 0, b'p', 0];
    count = count.saturating_add(
        buf.windows(UTF16_GSTEP.len())
            .filter(|w| *w == UTF16_GSTEP)
            .count(),
    );
    count
}

fn inflate_gzip_member_bounded(slice: &[u8], max_bytes: usize) -> Option<Vec<u8>> {
    if slice.len() <= 10 || slice[0] != 0x1F || slice[1] != 0x8B || slice[2] != 0x08 {
        return None;
    }
    let out = inflate_bounded_revit_stream(slice, max_bytes).ok()?;
    if out.is_empty() { None } else { Some(out) }
}

fn extract_2024_records(buf: &[u8], limit: usize, out: &mut Vec<PartitionElementRecord>) {
    // Scan for Revit 2024+ Outline/ElementParents marker `[..][FF FF FF FF]` at +0x50 from record start
    let mut i = 0x52usize;
    while i + 0x38 <= buf.len() && out.len() < limit {
        if buf[i..i + 4] == [0xFF, 0xFF, 0xFF, 0xFF] {
            let rec_start = i - 0x52;
            if let (Ok(eid), Ok(cat_u64), Ok(kind)) = (
                read_u64(buf, rec_start),
                read_u64(buf, rec_start + 0x12),
                read_u32(buf, rec_start + 0x42),
            ) {
                let cat = cat_u64 as i64;
                // Revit BuiltInCategory IDs are negative (~ -2_000_000..-2_999_999)
                if (-3_000_000..=-1_999_000).contains(&cat) {
                    let bbox_ft = read_bbox_6f64(buf, rec_start + 0x58);
                    out.push(PartitionElementRecord {
                        element_id: eid,
                        built_in_category: cat,
                        placement_kind: kind,
                        bbox_ft,
                    });
                    i += 0x58;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn read_bbox_6f64(buf: &[u8], off: usize) -> Option<[f64; 6]> {
    let slice = buf.get(off..off + 48)?;
    let mut vals = [0.0_f64; 6];
    for (idx, chunk) in slice.as_chunks::<8>().0.iter().enumerate() {
        let v = f64::from_le_bytes(*chunk);
        if !v.is_finite() || v.abs() > 1e6 {
            return None;
        }
        vals[idx] = v;
    }
    Some(vals)
}

/// Extracts family type `<title>` entries inside `<A:part>` blocks from a `.rfa` `PartAtom` XML stream.
pub fn parse_part_atom_types(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut types = Vec::new();
    let mut rest = text.as_ref();
    while let Some(part_pos) = rest.find("<A:part") {
        rest = &rest[part_pos + 7..];
        let part_end = rest.find("</A:part>").unwrap_or(rest.len());
        let block = &rest[..part_end];
        if let Some(t_start) = block.find("<title>") {
            let after = &block[t_start + 7..];
            if let Some(t_end) = after.find("</title>") {
                let name = after[..t_end].trim();
                if !name.is_empty() {
                    types.push(name.to_string());
                }
            }
        }
        rest = if part_end < rest.len() {
            &rest[part_end + 9..]
        } else {
            ""
        };
    }
    types
}

/// Returns true if `bytes` begins with a valid RFC 1950 zlib header (`CM == 8`, `CINFO <= 7`,
/// `(CMF * 256 + FLG) % 31 == 0`, no preset dictionary).
pub const fn is_rfc1950_zlib_header(bytes: &[u8]) -> bool {
    if bytes.len() < 2 {
        return false;
    }
    let cmf = bytes[0];
    let flg = bytes[1];
    let cm = cmf & 0x0F;
    let cinfo = cmf >> 4;
    let fdict = (flg & 0x20) != 0;
    cm == 8 && cinfo <= 7 && !fdict && ((cmf as u16) * 256 + (flg as u16)).is_multiple_of(31)
}

fn inflate_zlib_bounded(bytes: &[u8], max_bytes: usize) -> Result<Vec<u8>, RvtCfbError> {
    let limit = (max_bytes as u64).saturating_add(1);
    let mut inner = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    (&mut inner)
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| RvtCfbError::Decompress(e.to_string()))?;
    let consumed = inner.total_in().max(1) as usize;
    if out.len() > max_bytes || (out.len() > 1024 * 1024 && out.len() / consumed > 100) {
        return Err(RvtCfbError::StreamTooLarge(max_bytes));
    }
    Ok(out)
}

/// Decompresses a Revit truncated-gzip (`1F 8B 08 ...`) or RFC 1950 zlib stream with an explicit
/// upper bound (`max_bytes`) and zip-bomb expansion-ratio guard using actual consumed bytes.
pub fn inflate_bounded_revit_stream(
    bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, RvtCfbError> {
    if bytes.len() > 10 && bytes[0] == 0x1F && bytes[1] == 0x8B && bytes[2] == 0x08 {
        let flg = bytes[3];
        let mut pos = 10usize;
        if (flg & 0x04) != 0 {
            if pos + 2 > bytes.len() {
                return Err(RvtCfbError::CorruptedStream);
            }
            let xlen = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
            pos = pos.saturating_add(2 + xlen);
        }
        if (flg & 0x08) != 0 {
            while pos < bytes.len() && bytes[pos] != 0 {
                pos = pos.saturating_add(1);
            }
            pos = pos.saturating_add(1);
        }
        if (flg & 0x10) != 0 {
            while pos < bytes.len() && bytes[pos] != 0 {
                pos = pos.saturating_add(1);
            }
            pos = pos.saturating_add(1);
        }
        if (flg & 0x02) != 0 {
            pos = pos.saturating_add(2);
        }
        if pos >= bytes.len() {
            return Err(RvtCfbError::CorruptedStream);
        }
        let limit = (max_bytes as u64).saturating_add(1);
        let mut inner = DeflateDecoder::new(&bytes[pos..]);
        let mut out = Vec::new();
        (&mut inner)
            .take(limit)
            .read_to_end(&mut out)
            .map_err(|e| RvtCfbError::Decompress(e.to_string()))?;
        let consumed = inner.total_in().max(1) as usize;
        if out.len() > max_bytes || (out.len() > 1024 * 1024 && out.len() / consumed > 100) {
            return Err(RvtCfbError::StreamTooLarge(max_bytes));
        }
        return Ok(out);
    }
    if is_rfc1950_zlib_header(bytes) {
        return inflate_zlib_bounded(bytes, max_bytes);
    }
    Ok(bytes.to_vec())
}

/// Decompresses a Revit truncated-gzip or RFC 1950 zlib stream if present,
/// strictly bounded to 32 MiB to prevent decompression bombs.
pub fn maybe_inflate_revit_stream(bytes: &[u8]) -> Result<Vec<u8>, RvtCfbError> {
    inflate_bounded_revit_stream(bytes, 32 * 1024 * 1024)
}

/// Parses UTF-16LE `BasicFileInfo` `Key: Value` pairs.
pub fn parse_basic_file_info(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let utf16: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let text = String::from_utf16_lossy(&utf16);
    for line in text.lines() {
        let cleaned = line.trim_matches(|c: char| c.is_control() || c.is_whitespace());
        if let Some((k, v)) = cleaned.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.is_empty() && key.len() < 64 {
                map.insert(key.to_string(), val.to_string());
            }
        }
    }
    map
}

/// Locates an embedded PNG image inside `RevitPreview4.0`.
pub fn extract_embedded_png(bytes: &[u8]) -> Option<&[u8]> {
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    bytes
        .windows(8)
        .position(|w| w == PNG_MAGIC)
        .map(|pos| &bytes[pos..])
}

/// Formats a 16-byte Microsoft mixed-endian GUID ([MS-DTYP] §2.3.4.2):
/// `Data1` (u32 LE), `Data2` (u16 LE), `Data3` (u16 LE), `Data4[0..8]` (big-endian).
pub fn format_ms_guid(raw: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let d2 = u16::from_le_bytes([raw[4], raw[5]]);
    let d3 = u16::from_le_bytes([raw[6], raw[7]]);
    format!(
        "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15]
    )
}

/// Synthesizes a Revit `UniqueId` from a `Global/History` episode GUID and an `ElemTable`
/// element ID (`<guid>-<8-hex>` for 32-bit non-negative IDs; full 64-bit / signed suffix
/// without silent truncation for 64-bit or negative Revit 2024+ IDs).
pub fn format_revit_unique_id(episode_guid: &str, element_id: i64) -> String {
    if element_id < 0 {
        format!("{episode_guid}-neg-{:016x}", element_id.unsigned_abs())
    } else if element_id <= u32::MAX as i64 {
        format!("{episode_guid}-{:08x}", element_id as u32)
    } else {
        format!("{episode_guid}-{:016x}", element_id as u64)
    }
}

/// Parses clean-room `Global/ElemTable` with strict 12/28/40-byte stride detection
/// (`payload_len % count == 0`), rejecting impossible record counts and empty-table misclassification.
pub fn parse_elem_table_detailed(bytes: &[u8]) -> Option<ElemTableSummary> {
    if bytes.len() < 6 {
        return None;
    }
    let version = bytes[0];
    let count = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
    let payload_len = bytes.len() - 6;
    if count > 0 && count > payload_len / 12 {
        return None;
    }
    let (stride_bytes, stride) = if count == 0 {
        (0usize, ElemTableStride::Unknown(0))
    } else if payload_len.is_multiple_of(count) {
        let exact = payload_len / count;
        let s = match exact {
            12 => ElemTableStride::Compact12,
            28 => ElemTableStride::Legacy28,
            40 => ElemTableStride::Revit2024Plus40,
            other => ElemTableStride::Unknown(other),
        };
        (exact, s)
    } else {
        let approx = payload_len / count;
        (approx, ElemTableStride::Unknown(approx))
    };

    let mut sample_ids = Vec::new();
    let mut owner_edges = Vec::new();
    if matches!(
        stride,
        ElemTableStride::Compact12 | ElemTableStride::Legacy28 | ElemTableStride::Revit2024Plus40
    ) {
        let mut off = 6usize;
        for _ in 0..count.min(32) {
            if off + stride_bytes > bytes.len() {
                break;
            }
            let (id, owner_ref) = match stride {
                ElemTableStride::Revit2024Plus40 => {
                    let id = i64::from_le_bytes([
                        bytes[off],
                        bytes[off + 1],
                        bytes[off + 2],
                        bytes[off + 3],
                        bytes[off + 4],
                        bytes[off + 5],
                        bytes[off + 6],
                        bytes[off + 7],
                    ]);
                    let owner = u32::from_le_bytes([
                        bytes[off + 36],
                        bytes[off + 37],
                        bytes[off + 38],
                        bytes[off + 39],
                    ]);
                    (id, owner)
                }
                ElemTableStride::Legacy28 => {
                    let id = i32::from_le_bytes([
                        bytes[off],
                        bytes[off + 1],
                        bytes[off + 2],
                        bytes[off + 3],
                    ]) as i64;
                    let owner = u32::from_le_bytes([
                        bytes[off + 24],
                        bytes[off + 25],
                        bytes[off + 26],
                        bytes[off + 27],
                    ]);
                    (id, owner)
                }
                ElemTableStride::Compact12 => {
                    let id = i32::from_le_bytes([
                        bytes[off],
                        bytes[off + 1],
                        bytes[off + 2],
                        bytes[off + 3],
                    ]) as i64;
                    let owner = u32::from_le_bytes([
                        bytes[off + 8],
                        bytes[off + 9],
                        bytes[off + 10],
                        bytes[off + 11],
                    ]);
                    (id, owner)
                }
                ElemTableStride::Unknown(_) => unreachable!(),
            };
            sample_ids.push(id);
            if owner_ref != 0 && owner_ref != NOSTREAM {
                owner_edges.push((id, owner_ref));
            }
            off += stride_bytes;
        }
    }

    Some(ElemTableSummary {
        version,
        record_count: count,
        stride,
        sample_ids,
        owner_edges,
    })
}

/// Parses clean-room `Global/ElemTable` (6-byte header + 12/28/40-byte records).
pub fn parse_elem_table(bytes: &[u8]) -> Option<(usize, Vec<i64>)> {
    let summary = parse_elem_table_detailed(bytes)?;
    Some((summary.record_count, summary.sample_ids))
}

/// Extracts class schema entries from `Formats/Latest` after depaging and bounded decompression.
pub fn parse_formats_latest(raw: &[u8], max_classes: usize) -> Vec<FormatsClassEntry> {
    let depaged = strip_revit_pages(raw);
    let data = maybe_inflate_revit_stream(&depaged).unwrap_or(depaged);
    let text = String::from_utf8_lossy(&data);
    let mut classes = Vec::new();
    let mut seen = std::collections::BTreeSet::new();

    for line in text.lines() {
        if classes.len() >= max_classes {
            break;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let (name_part, parent_part) = match rest.split_once(':') {
                Some((n, p)) => (
                    n.trim(),
                    Some(p.trim().to_string()).filter(|s| !s.is_empty()),
                ),
                None => (rest.trim(), None),
            };
            if is_valid_class_token(name_part) && seen.insert(name_part.to_string()) {
                classes.push(FormatsClassEntry {
                    class_name: name_part.to_string(),
                    parent_class: parent_part,
                });
            }
        }
    }
    classes
}

fn is_valid_class_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
}

/// Extracts workset / partition names from `Global/PartitionTable` after depaging & inflation.
pub fn parse_partition_table(raw: &[u8]) -> Vec<String> {
    let depaged = strip_revit_pages(raw);
    let data = maybe_inflate_revit_stream(&depaged).unwrap_or(depaged);
    let text = String::from_utf8_lossy(&data);
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("Workset:")
            .or_else(|| trimmed.strip_prefix("Partition:"))
        {
            let name = rest.trim();
            if !name.is_empty() && name.len() <= 128 && !names.contains(&name.to_string()) {
                names.push(name.to_string());
                if names.len() >= 256 {
                    break;
                }
            }
        }
    }
    names
}

/// Extracts 16-byte Microsoft mixed-endian episode GUIDs from `Global/History`
/// matching explicit `EPIS` 4-byte prefix markers.
pub fn parse_history_episodes(raw: &[u8], max_episodes: usize) -> Vec<String> {
    let depaged = strip_revit_pages(raw);
    let data = maybe_inflate_revit_stream(&depaged).unwrap_or(depaged);
    let mut guids = Vec::new();
    let mut i = 0usize;
    while i + 20 <= data.len() && guids.len() < max_episodes {
        if &data[i..i + 4] == b"EPIS" {
            let mut buf = [0u8; 16];
            buf.copy_from_slice(&data[i + 4..i + 20]);
            let g = format_ms_guid(&buf);
            if !guids.contains(&g) {
                guids.push(g);
            }
            i += 20;
        } else {
            i += 1;
        }
    }
    guids
}

#[allow(clippy::too_many_arguments)]
fn build_stream_coverage(
    has_bfi: bool,
    has_bfi_core_fields: bool,
    has_preview: bool,
    has_part_atom: bool,
    rfa_geom: &RfaGeometryReport,
    has_transmission: bool,
    has_formats: bool,
    formats_class_count: usize,
    elem_table: Option<&ElemTableSummary>,
    has_partition_table: bool,
    partition_table_count: usize,
    has_history: bool,
    history_guid_count: usize,
    partition_streams: usize,
    partition_members: usize,
    partition_gsteps: usize,
    partition_records: usize,
) -> Vec<StreamCoverageEntry> {
    vec![
        StreamCoverageEntry {
            stream_class: "BasicFileInfo".into(),
            present: has_bfi,
            grade: if !has_bfi {
                StreamCoverageGrade::None
            } else if has_bfi_core_fields {
                StreamCoverageGrade::Full
            } else {
                StreamCoverageGrade::Partial
            },
            detail: if !has_bfi {
                "absent".into()
            } else if has_bfi_core_fields {
                "UTF-16LE metadata & format year/build decoded".into()
            } else {
                "UTF-16LE key-value lines decoded (missing format year/build)".into()
            },
        },
        StreamCoverageEntry {
            stream_class: "RevitPreview".into(),
            present: has_preview,
            grade: if has_preview {
                StreamCoverageGrade::Full
            } else {
                StreamCoverageGrade::None
            },
            detail: if has_preview {
                "embedded PNG extracted".into()
            } else {
                "absent".into()
            },
        },
        StreamCoverageEntry {
            stream_class: "PartAtom".into(),
            present: has_part_atom,
            grade: if !has_part_atom {
                StreamCoverageGrade::None
            } else if rfa_geom.exact_count > 0 {
                StreamCoverageGrade::Full
            } else {
                StreamCoverageGrade::Partial
            },
            detail: if !has_part_atom {
                "absent".into()
            } else {
                format!("{} exact solid primitive(s)", rfa_geom.exact_count)
            },
        },
        StreamCoverageEntry {
            stream_class: "TransmissionData".into(),
            present: has_transmission,
            grade: if has_transmission {
                StreamCoverageGrade::Detected
            } else {
                StreamCoverageGrade::None
            },
            detail: if has_transmission {
                "external link manifest present".into()
            } else {
                "absent".into()
            },
        },
        StreamCoverageEntry {
            stream_class: "Formats/Latest".into(),
            present: has_formats,
            grade: if !has_formats {
                StreamCoverageGrade::None
            } else if formats_class_count > 0 {
                StreamCoverageGrade::Partial
            } else {
                StreamCoverageGrade::Detected
            },
            detail: format!("{formats_class_count} class schema(s) decoded"),
        },
        StreamCoverageEntry {
            stream_class: "Global/ElemTable".into(),
            present: elem_table.is_some(),
            grade: match elem_table {
                None => StreamCoverageGrade::None,
                Some(s)
                    if s.record_count > 0 && !matches!(s.stride, ElemTableStride::Unknown(_)) =>
                {
                    StreamCoverageGrade::Full
                }
                Some(_) => StreamCoverageGrade::Detected,
            },
            detail: match elem_table {
                None => "absent".into(),
                Some(s) => format!(
                    "{} record(s), stride={:?}, {} owner edge(s)",
                    s.record_count,
                    s.stride,
                    s.owner_edges.len()
                ),
            },
        },
        StreamCoverageEntry {
            stream_class: "Global/PartitionTable".into(),
            present: has_partition_table,
            grade: if !has_partition_table {
                StreamCoverageGrade::None
            } else if partition_table_count > 0 {
                StreamCoverageGrade::Full
            } else {
                StreamCoverageGrade::Detected
            },
            detail: format!("{partition_table_count} workset/partition name(s)"),
        },
        StreamCoverageEntry {
            stream_class: "Global/History".into(),
            present: has_history,
            grade: if !has_history {
                StreamCoverageGrade::None
            } else if history_guid_count > 0 {
                StreamCoverageGrade::Full
            } else {
                StreamCoverageGrade::Detected
            },
            detail: format!("{history_guid_count} episode GUID(s)"),
        },
        StreamCoverageEntry {
            stream_class: "Partitions/*".into(),
            present: partition_streams > 0,
            grade: if partition_streams == 0 {
                StreamCoverageGrade::None
            } else if partition_records > 0 || partition_gsteps > 0 {
                StreamCoverageGrade::Partial
            } else {
                StreamCoverageGrade::Detected
            },
            detail: format!(
                "{partition_streams} stream(s), {partition_members} compressed member(s), {partition_gsteps} GStep marker(s), {partition_records} element record(s)"
            ),
        },
    ]
}

fn walk_tree(
    entries: &[DirEntry],
    id: u32,
    prefix: &str,
    out: &mut BTreeMap<String, usize>,
    depth: usize,
) {
    if id == NOSTREAM || depth > 64 {
        return;
    }
    let Some(entry) = entries.get(id as usize) else {
        return;
    };
    walk_tree(entries, entry.left_id, prefix, out, depth + 1);
    let full = if prefix.is_empty() {
        entry.name.clone()
    } else {
        format!("{prefix}/{}", entry.name)
    };
    if entry.obj_type == 2 {
        out.insert(full.clone(), id as usize);
    } else if entry.obj_type == 1 {
        walk_tree(entries, entry.child_id, &full, out, depth + 1);
    }
    walk_tree(entries, entry.right_id, prefix, out, depth + 1);
}

#[allow(clippy::too_many_arguments)]
fn read_stream(
    data: &[u8],
    fat: &[u32],
    mini_stream: &[u8],
    mini_fat: &[u32],
    entry: &DirEntry,
    sector_size: usize,
    mini_sector_size: usize,
    mini_cutoff: u64,
) -> Result<Vec<u8>, RvtCfbError> {
    if entry.stream_size == 0 || entry.start_sector == ENDOFCHAIN || entry.start_sector == NOSTREAM
    {
        return Ok(Vec::new());
    }
    const MAX_STREAM_ALLOC: usize = 64 * 1024 * 1024;
    let want = (entry.stream_size as usize)
        .min(data.len())
        .min(MAX_STREAM_ALLOC);
    if entry.stream_size < mini_cutoff && !mini_stream.is_empty() && !mini_fat.is_empty() {
        let mut out = Vec::with_capacity(want.min(mini_stream.len()));
        let mut sec = entry.start_sector;
        let mut steps = 0usize;
        while sec != ENDOFCHAIN && sec != NOSTREAM && out.len() < want && steps < 65_536 {
            steps += 1;
            let off = (sec as usize) * mini_sector_size;
            let end = (off + mini_sector_size).min(mini_stream.len());
            if off >= mini_stream.len() {
                break;
            }
            out.extend_from_slice(&mini_stream[off..end]);
            sec = mini_fat.get(sec as usize).copied().unwrap_or(ENDOFCHAIN);
        }
        out.truncate(want);
        Ok(out)
    } else {
        read_fat_chain(data, fat, entry.start_sector, sector_size, Some(want))
    }
}

fn read_fat_chain(
    data: &[u8],
    fat: &[u32],
    start: u32,
    sector_size: usize,
    limit: Option<usize>,
) -> Result<Vec<u8>, RvtCfbError> {
    let mut out = Vec::new();
    let mut sec = start;
    let mut steps = 0usize;
    while sec != ENDOFCHAIN && sec != NOSTREAM && steps < 131_072 {
        steps += 1;
        let Some(off) = checked_sector_offset(sec, sector_size) else {
            return Err(RvtCfbError::CorruptedStream);
        };
        if off >= data.len() {
            return Err(RvtCfbError::CorruptedStream);
        }
        let end = off.saturating_add(sector_size).min(data.len());
        out.extend_from_slice(&data[off..end]);
        if let Some(max_len) = limit
            && out.len() >= max_len
        {
            out.truncate(max_len);
            break;
        }
        sec = fat.get(sec as usize).copied().unwrap_or(ENDOFCHAIN);
    }
    Ok(out)
}

const fn checked_sector_offset(sector: u32, sector_size: usize) -> Option<usize> {
    match (sector as usize).checked_mul(sector_size) {
        Some(v) => 512usize.checked_add(v),
        None => None,
    }
}

const fn sector_offset(sector: u32, sector_size: usize) -> usize {
    512 + (sector as usize) * sector_size
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, RvtCfbError> {
    let slice = data.get(off..off + 2).ok_or(RvtCfbError::CorruptedStream)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, RvtCfbError> {
    let slice = data.get(off..off + 4).ok_or(RvtCfbError::CorruptedStream)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(data: &[u8], off: usize) -> Result<u64, RvtCfbError> {
    let slice = data.get(off..off + 8).ok_or(RvtCfbError::CorruptedStream)?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Builds a minimal valid OLE2/CFB v3 binary fixture containing `BasicFileInfo`
/// for clean-room round-trip verification without proprietary `.rvt` files.
pub fn build_synthetic_rvt_cfb(basic_info_text: &str) -> Vec<u8> {
    let mut bfi_bytes = Vec::new();
    for unit in basic_info_text.encode_utf16() {
        bfi_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    // Pad to 4096 bytes so it sits in regular FAT sectors (>= mini_cutoff)
    let orig_len = bfi_bytes.len();
    let padded_len = orig_len.max(4096);
    bfi_bytes.resize(padded_len, 0);
    let bfi_sectors = padded_len.div_ceil(512);

    // Sector layout:
    // 0: FAT
    // 1: Directory
    // 2..(2 + bfi_sectors): BasicFileInfo
    let total_sectors = 2 + bfi_sectors;
    let mut img = vec![0u8; 512 + total_sectors * 512];

    // Header (512 bytes)
    img[0..8].copy_from_slice(&CFB_MAGIC);
    img[0x18..0x1A].copy_from_slice(&0x003Eu16.to_le_bytes()); // minor
    img[0x1A..0x1C].copy_from_slice(&0x0003u16.to_le_bytes()); // major v3
    img[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes()); // LE
    img[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes()); // 512-byte sectors
    img[0x20..0x22].copy_from_slice(&6u16.to_le_bytes()); // 64-byte mini sectors
    img[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes()); // 1 FAT sector
    img[0x30..0x34].copy_from_slice(&1u32.to_le_bytes()); // first dir sector = 1
    img[0x38..0x3C].copy_from_slice(&4096u32.to_le_bytes()); // mini cutoff
    img[0x3C..0x40].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    img[0x44..0x48].copy_from_slice(&ENDOFCHAIN.to_le_bytes());
    // DIFAT[0] = sector 0, rest = NOSTREAM
    img[0x4C..0x50].copy_from_slice(&0u32.to_le_bytes());
    for i in 1..109usize {
        img[0x4C + i * 4..0x50 + i * 4].copy_from_slice(&NOSTREAM.to_le_bytes());
    }

    // Sector 0: FAT
    let fat_off = sector_offset(0, 512);
    for i in 0..128usize {
        let val = if i == 0 {
            0xFFFF_FFFDu32 // FATSECT
        } else if i == 1 {
            ENDOFCHAIN // Dir
        } else if i >= 2 && i < 2 + bfi_sectors {
            if i + 1 < 2 + bfi_sectors {
                (i + 1) as u32
            } else {
                ENDOFCHAIN
            }
        } else {
            NOSTREAM
        };
        img[fat_off + i * 4..fat_off + i * 4 + 4].copy_from_slice(&val.to_le_bytes());
    }

    // Sector 1: Directory (entry 0 = Root Entry, entry 1 = BasicFileInfo)
    let dir_off = sector_offset(1, 512);
    write_dir_entry(
        &mut img[dir_off..dir_off + 128],
        "Root Entry",
        5,
        NOSTREAM,
        NOSTREAM,
        1,
        ENDOFCHAIN,
        0,
    );
    write_dir_entry(
        &mut img[dir_off + 128..dir_off + 256],
        "BasicFileInfo",
        2,
        NOSTREAM,
        NOSTREAM,
        NOSTREAM,
        2,
        padded_len as u32,
    );

    // Sector 2..: BasicFileInfo payload
    let bfi_off = sector_offset(2, 512);
    img[bfi_off..bfi_off + bfi_bytes.len()].copy_from_slice(&bfi_bytes);
    img
}

#[allow(clippy::too_many_arguments)]
fn write_dir_entry(
    slot: &mut [u8],
    name: &str,
    obj_type: u8,
    left: u32,
    right: u32,
    child: u32,
    start_sector: u32,
    size: u32,
) {
    let mut pos = 0usize;
    for unit in name.encode_utf16() {
        slot[pos..pos + 2].copy_from_slice(&unit.to_le_bytes());
        pos += 2;
    }
    let name_len = (pos + 2) as u16;
    slot[64..66].copy_from_slice(&name_len.to_le_bytes());
    slot[66] = obj_type;
    slot[67] = 1; // black
    slot[68..72].copy_from_slice(&left.to_le_bytes());
    slot[72..76].copy_from_slice(&right.to_le_bytes());
    slot[76..80].copy_from_slice(&child.to_le_bytes());
    slot[116..120].copy_from_slice(&start_sector.to_le_bytes());
    slot[120..124].copy_from_slice(&size.to_le_bytes());
}

/// Decodes clean-room `.rfa` parametric solid primitives (Extrusion, Sweep, Revolve, Blend)
/// from `PartAtom` XML geometry tokens and falls back transparently to `Partitions/*` bounding boxes.
pub fn decode_rfa_primitives(
    part_atom_bytes: Option<&[u8]>,
    partition_records: &[PartitionElementRecord],
) -> RfaGeometryReport {
    const FT_TO_M: f64 = 0.3048;
    const MAX_PRIMITIVES: usize = 256;
    let mut report = RfaGeometryReport::default();

    if let Some(raw) = part_atom_bytes {
        let text = String::from_utf8_lossy(raw);
        let tags: [(&str, RfaSolidKind); 4] = [
            ("Extrusion", RfaSolidKind::Extrusion),
            ("Sweep", RfaSolidKind::Sweep),
            ("Revolve", RfaSolidKind::Revolve),
            ("Blend", RfaSolidKind::Blend),
        ];
        for (tag, kind) in tags {
            let open = format!("<{tag}");
            let mut cursor = text.as_ref();
            let mut idx = 0usize;
            while let Some(pos) = cursor.find(&open) {
                if report.primitives.len() >= MAX_PRIMITIVES {
                    report
                        .diagnostics
                        .push("truncated .rfa primitives at 256 safety cap".into());
                    break;
                }
                let rest = &cursor[pos + open.len()..];
                // Require whitespace, '/', or '>' right after tag name so <Extrusion never matches <ExtrusionData.
                let next_ok = rest
                    .as_bytes()
                    .first()
                    .is_some_and(|&b| b.is_ascii_whitespace() || b == b'/' || b == b'>');
                if !next_ok {
                    cursor = rest;
                    continue;
                }
                let Some(gt) = rest.find('>') else {
                    break;
                };
                let attrs = &rest[..gt];
                idx += 1;
                let unit_scale = if xml_attr(attrs, "unit").as_deref() == Some("ft") {
                    FT_TO_M
                } else {
                    1.0
                };
                let id = xml_attr(attrs, "id")
                    .unwrap_or_else(|| format!("RFA_{}_{idx}", tag.to_ascii_uppercase()));
                let is_void = xml_attr(attrs, "void").as_deref() == Some("true");
                let depth_m = xml_attr(attrs, "depth")
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 1e-6)
                    .map_or(0.25, |v| v * unit_scale);
                let z0_m = xml_attr(attrs, "z0")
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .map_or(0.0, |v| v * unit_scale);
                let profile_2d_m = xml_attr(attrs, "profile")
                    .map(|p| parse_2d_points(&p, unit_scale))
                    .unwrap_or_default();
                let sweep_path_m = xml_attr(attrs, "path")
                    .map(|p| parse_3d_points(&p, unit_scale))
                    .unwrap_or_default();
                let revolve_deg = xml_attr(attrs, "angle")
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0 && *v <= 360.0);

                let valid = match kind {
                    RfaSolidKind::Extrusion | RfaSolidKind::Blend => profile_2d_m.len() >= 3,
                    RfaSolidKind::Sweep => sweep_path_m.len() >= 2,
                    RfaSolidKind::Revolve => depth_m > 1e-4,
                };
                if valid {
                    let bbox_m =
                        compute_primitive_bbox(kind, &profile_2d_m, &sweep_path_m, z0_m, depth_m);
                    report.primitives.push(RfaSolidPrimitive {
                        id,
                        kind,
                        is_void,
                        profile_2d_m,
                        depth_m,
                        sweep_path_m,
                        revolve_deg,
                        bbox_m,
                        exact_profile_recovered: true,
                    });
                    report.exact_count += 1;
                }
                cursor = &rest[gt + 1..];
            }
        }
    }

    // Fallback: synthesize bounding-box Extrusion primitives from decoded Partitions/* records
    for rec in partition_records {
        if report.primitives.len() >= MAX_PRIMITIVES {
            break;
        }
        if let Some(bb) = rec.bbox_ft {
            let min_x = bb[0] * FT_TO_M;
            let min_y = bb[1] * FT_TO_M;
            let min_z = bb[2] * FT_TO_M;
            let max_x = bb[3] * FT_TO_M;
            let max_y = bb[4] * FT_TO_M;
            let max_z = bb[5] * FT_TO_M;
            let depth_m = (max_z - min_z).max(0.05);
            if (max_x - min_x) > 1e-4 && (max_y - min_y) > 1e-4 {
                report.primitives.push(RfaSolidPrimitive {
                    id: format!("PART_ELEM_{}", rec.element_id),
                    kind: RfaSolidKind::Extrusion,
                    is_void: false,
                    profile_2d_m: vec![
                        [min_x, min_y],
                        [max_x, min_y],
                        [max_x, max_y],
                        [min_x, max_y],
                    ],
                    depth_m,
                    sweep_path_m: Vec::new(),
                    revolve_deg: None,
                    bbox_m: [min_x, min_y, min_z, max_x, max_y, min_z + depth_m],
                    exact_profile_recovered: false,
                });
                report.bbox_fallback_count += 1;
            }
        }
    }

    if report.exact_count > 0 {
        report.diagnostics.push(format!(
            "recovered {} exact .rfa solid primitive(s) (extrusion/sweep/revolve/blend)",
            report.exact_count
        ));
    }
    if report.bbox_fallback_count > 0 {
        report.diagnostics.push(format!(
            "approximated {} partition record(s) via bounding-box extrusion fallback",
            report.bbox_fallback_count
        ));
    }
    report
}

/// Converts decoded clean-room `.rfa` solid primitives into watertight `PolyMesh` solids.
pub fn rfa_primitives_to_meshes(
    report: &RfaGeometryReport,
) -> Vec<(String, revcraft_geom::PolyMesh)> {
    use revcraft_geom::{ColorRgb, PolyMesh, Vec2, Vec3};
    let mut out = Vec::new();
    for p in &report.primitives {
        if p.is_void {
            continue;
        }
        let mesh = match p.kind {
            RfaSolidKind::Extrusion | RfaSolidKind::Blend => {
                let pts: Vec<Vec2> = p
                    .profile_2d_m
                    .iter()
                    .map(|q| Vec2::new(q[0], q[1]))
                    .collect();
                if pts.len() >= 3 {
                    PolyMesh::extrude_polygon_2d(&pts, p.bbox_m[2], p.bbox_m[5], &p.id)
                        .with_color(ColorRgb::new(0.76, 0.78, 0.82))
                } else {
                    PolyMesh::box_mesh(
                        Vec3::new(p.bbox_m[0], p.bbox_m[1], p.bbox_m[2]),
                        Vec3::new(p.bbox_m[3], p.bbox_m[4], p.bbox_m[5]),
                        &p.id,
                    )
                }
            }
            RfaSolidKind::Sweep => {
                let mut merged = PolyMesh::new().with_color(ColorRgb::new(0.55, 0.65, 0.78));
                let radius = (p.depth_m * 0.5).clamp(0.01, 2.0);
                for seg in p.sweep_path_m.windows(2) {
                    let a = Vec3::new(seg[0][0], seg[0][1], seg[0][2]);
                    let b = Vec3::new(seg[1][0], seg[1][1], seg[1][2]);
                    if a.distance(b) > 1e-5 {
                        let seg_mesh = PolyMesh::cylinder_mesh(a, b, radius, 12, &p.id);
                        merged.merge(&seg_mesh);
                    }
                }
                merged
            }
            RfaSolidKind::Revolve => {
                let cx = 0.5 * (p.bbox_m[0] + p.bbox_m[3]);
                let cy = 0.5 * (p.bbox_m[1] + p.bbox_m[4]);
                let p0 = Vec3::new(cx, cy, p.bbox_m[2]);
                let p1 = Vec3::new(cx, cy, p.bbox_m[5].max(p.bbox_m[2] + 0.05));
                let radius = p.depth_m.clamp(0.01, 5.0);
                PolyMesh::cylinder_mesh(p0, p1, radius, 24, &p.id)
                    .with_color(ColorRgb::new(0.80, 0.72, 0.58))
            }
        };
        if !mesh.triangles.is_empty() {
            out.push((p.id.clone(), mesh));
        }
    }
    out
}

fn xml_attr(attrs: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let mut offset = 0usize;
    while let Some(rel) = attrs[offset..].find(&needle) {
        let pos = offset + rel;
        let boundary_ok = pos == 0 || attrs.as_bytes()[pos - 1].is_ascii_whitespace();
        if boundary_ok {
            let rest = &attrs[pos + needle.len()..];
            let end = rest.find('"')?;
            return Some(rest[..end].trim().to_string());
        }
        offset = pos + 1;
    }
    None
}

fn parse_2d_points(s: &str, scale: f64) -> Vec<[f64; 2]> {
    s.split(';')
        .take(1024)
        .filter_map(|pair| {
            let mut it = pair.split(',').map(|n| n.trim().parse::<f64>().ok());
            let x = it.next()??;
            let y = it.next()??;
            (x.is_finite() && y.is_finite()).then_some([x * scale, y * scale])
        })
        .collect()
}

fn parse_3d_points(s: &str, scale: f64) -> Vec<[f64; 3]> {
    s.split(';')
        .take(1024)
        .filter_map(|triple| {
            let mut it = triple.split(',').map(|n| n.trim().parse::<f64>().ok());
            let x = it.next()??;
            let y = it.next()??;
            let z = it.next()??;
            (x.is_finite() && y.is_finite() && z.is_finite()).then_some([
                x * scale,
                y * scale,
                z * scale,
            ])
        })
        .collect()
}

fn compute_primitive_bbox(
    kind: RfaSolidKind,
    profile_2d_m: &[[f64; 2]],
    sweep_path_m: &[[f64; 3]],
    z0_m: f64,
    depth_m: f64,
) -> [f64; 6] {
    match kind {
        RfaSolidKind::Extrusion | RfaSolidKind::Blend => {
            let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
            let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for p in profile_2d_m {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
            }
            [min_x, min_y, z0_m, max_x, max_y, z0_m + depth_m]
        }
        RfaSolidKind::Sweep => {
            let (mut min_x, mut min_y, mut min_z) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let (mut max_x, mut max_y, mut max_z) =
                (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            let r = depth_m * 0.5;
            for p in sweep_path_m {
                min_x = min_x.min(p[0] - r);
                min_y = min_y.min(p[1] - r);
                min_z = min_z.min(p[2] - r);
                max_x = max_x.max(p[0] + r);
                max_y = max_y.max(p[1] + r);
                max_z = max_z.max(p[2] + r);
            }
            [min_x, min_y, min_z, max_x, max_y, max_z]
        }
        RfaSolidKind::Revolve => [-depth_m, -depth_m, z0_m, depth_m, depth_m, z0_m + depth_m],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_revit_cfb_container() {
        let info = "Format: 2026\nBuild: 20260412_1515(x64)\nWorksharing: Not enabled\nUsername: architect\nLocale when saved: ENU\nCentral Model Path: \\\\srv\\models\\HQ.rvt\n";
        let bytes = build_synthetic_rvt_cfb(info);
        let res = inspect_rvt_bytes(&bytes).unwrap();
        assert_eq!(res.major_version, 3);
        assert_eq!(res.stream_count, 1);
        assert_eq!(
            res.basic_file_info.get("Format").map(String::as_str),
            Some("2026")
        );
        assert_eq!(
            res.basic_file_info.get("Worksharing").map(String::as_str),
            Some("Not enabled")
        );
        let details = &res.basic_file_info_details;
        assert_eq!(details.format_year, Some(2026));
        assert_eq!(details.locale.as_deref(), Some("ENU"));
        assert!(!details.is_saved_in_later_version(2026));
        assert!(details.is_saved_in_later_version(2024));
    }

    #[test]
    fn decodes_rfa_extrusion_sweep_revolve_into_watertight_meshes() {
        let part_atom = br#"<entry>
          <title>W14x90 Baseplate Family</title>
          <category>Structural Columns</category>
          <ExtrusionData id="IgnoredMeta" unit="m" depth="1.0" profile="0,0;1,0;1,1"/>
          <Extrusion id="BasePlate" unit="m" z0="0.0" depth="0.05" profile="0,0;0.6,0;0.6,0.6;0,0.6"/>
          <Sweep id="AnchorPipe" unit="m" depth="0.06" path="0.1,0.1,0.05;0.1,0.1,0.85;0.5,0.1,0.85"/>
          <Revolve id="CapCollar" unit="m" z0="0.05" depth="0.18" angle="360"/>
          <Extrusion void="true" z0="0.0" depth="0.05" profile="0.05,0.05;0.08,0.05;0.08,0.08;0.05,0.08"/>
        </entry>"#;
        let report = decode_rfa_primitives(Some(part_atom), &[]);
        assert_eq!(report.exact_count, 4);
        assert_eq!(report.bbox_fallback_count, 0);
        assert_eq!(report.primitives[0].id, "BasePlate");
        assert_eq!(report.primitives[0].kind, RfaSolidKind::Extrusion);
        assert_eq!(report.primitives[1].id, "RFA_EXTRUSION_2");
        assert!(report.primitives[1].is_void);
        assert_eq!(report.primitives[2].id, "AnchorPipe");
        assert_eq!(report.primitives[2].kind, RfaSolidKind::Sweep);
        assert_eq!(report.primitives[3].id, "CapCollar");
        assert_eq!(report.primitives[3].kind, RfaSolidKind::Revolve);

        let meshes = rfa_primitives_to_meshes(&report);
        assert_eq!(
            meshes.len(),
            3,
            "void primitive excluded from positive solids"
        );
        for (name, mesh) in &meshes {
            let inv = mesh.invariants();
            assert!(
                inv.watertight && inv.volume > 0.0,
                "mesh {name} not watertight: {inv:?}"
            );
        }
    }

    #[test]
    fn rejects_non_cfb_gracefully() {
        assert!(matches!(
            inspect_rvt_bytes(b"not a revit file"),
            Err(RvtCfbError::InvalidMagic)
        ));
    }

    #[test]
    fn rvt_decodes_elem_table_strides_zlib_formats_history_and_gsteps() {
        use flate2::Compression;
        use flate2::write::ZlibEncoder;
        use std::io::Write;

        // 1. 40-byte Revit 2024+ ElemTable (2 records, with owner edges) + RFC 1950 zlib + 65,249-byte page trailer
        let mut et40 = vec![0u8; 6 + 2 * 40];
        et40[0] = 0x10;
        et40[1] = 0x05;
        et40[2..6].copy_from_slice(&2u32.to_le_bytes());
        et40[6..14].copy_from_slice(&100_001i64.to_le_bytes());
        et40[6 + 36..6 + 40].copy_from_slice(&42u32.to_le_bytes());
        et40[46..54].copy_from_slice(&100_002i64.to_le_bytes());
        et40[46 + 36..46 + 40].copy_from_slice(&43u32.to_le_bytes());

        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&et40).unwrap();
        let et40_zlib = z.finish().unwrap();
        assert!(is_rfc1950_zlib_header(&et40_zlib));
        let inflated = maybe_inflate_revit_stream(&et40_zlib).unwrap();
        let summary40 = parse_elem_table_detailed(&inflated).unwrap();
        assert_eq!(summary40.stride, ElemTableStride::Revit2024Plus40);
        assert_eq!(summary40.record_count, 2);
        assert_eq!(summary40.sample_ids, vec![100_001, 100_002]);
        assert_eq!(summary40.owner_edges, vec![(100_001, 42), (100_002, 43)]);

        // 2. 28-byte pre-2024 Legacy ElemTable + 12-byte Compact ElemTable
        let mut et28 = vec![0u8; 6 + 28];
        et28[2..6].copy_from_slice(&1u32.to_le_bytes());
        et28[6..10].copy_from_slice(&55_001i32.to_le_bytes());
        et28[6 + 24..6 + 28].copy_from_slice(&7u32.to_le_bytes());
        let summary28 = parse_elem_table_detailed(&et28).unwrap();
        assert_eq!(summary28.stride, ElemTableStride::Legacy28);
        assert_eq!(summary28.sample_ids, vec![55_001]);
        assert_eq!(summary28.owner_edges, vec![(55_001, 7)]);

        let mut et12 = vec![0u8; 6 + 12];
        et12[2..6].copy_from_slice(&1u32.to_le_bytes());
        et12[6..10].copy_from_slice(&9_001i32.to_le_bytes());
        et12[6 + 8..6 + 12].copy_from_slice(&3u32.to_le_bytes());
        let summary12 = parse_elem_table_detailed(&et12).unwrap();
        assert_eq!(summary12.stride, ElemTableStride::Compact12);
        assert_eq!(summary12.owner_edges, vec![(9_001, 3)]);

        // 3. 65,249-byte checksum-page stripping
        let mut paged = vec![0xAAu8; REVIT_PAGE_PAYLOAD];
        paged.extend_from_slice(&vec![0xFFu8; REVIT_PAGE_TOTAL - REVIT_PAGE_PAYLOAD]);
        paged.extend_from_slice(b"TAIL");
        let stripped = strip_revit_pages(&paged);
        assert_eq!(stripped.len(), REVIT_PAGE_PAYLOAD + 4);
        assert_eq!(&stripped[REVIT_PAGE_PAYLOAD..], b"TAIL");

        // 4. Formats/Latest zlib-compressed class schema inventory
        let mut fz = ZlibEncoder::new(Vec::new(), Compression::default());
        fz.write_all(b"class Wall : HostObject\nclass FamilyInstance : Instance\n")
            .unwrap();
        let classes = parse_formats_latest(&fz.finish().unwrap(), 32);
        assert_eq!(classes.len(), 2);
        assert_eq!(classes[0].class_name, "Wall");
        assert_eq!(classes[0].parent_class.as_deref(), Some("HostObject"));

        // 5. Global/PartitionTable workset names
        let worksets = parse_partition_table(b"Workset: Structural Framing\nPartition: Core\n");
        assert_eq!(worksets, vec!["Structural Framing", "Core"]);

        // 6. Global/History mixed-endian MS-DTYP GUID + UniqueId synthesis
        let raw_guid: [u8; 16] = [
            0x78, 0x56, 0x34, 0x12, // Data1 LE = 12345678
            0x34, 0x12, // Data2 LE = 1234
            0x78, 0x56, // Data3 LE = 5678
            0x9A, 0xBC, // Data4[0..2] BE
            0xDE, 0xF0, 0x12, 0x34, 0x56, 0x78,
        ];
        let mut hist = b"EPIS".to_vec();
        hist.extend_from_slice(&raw_guid);
        let episodes = parse_history_episodes(&hist, 8);
        assert_eq!(episodes, vec!["12345678-1234-5678-9abc-def012345678"]);
        assert_eq!(
            format_revit_unique_id(&episodes[0], 0x0001_86A1),
            "12345678-1234-5678-9abc-def012345678-000186a1"
        );

        // 7. Partitions/* zlib + GStep marker counting
        let mut pz = ZlibEncoder::new(Vec::new(), Compression::default());
        pz.write_all(b"header GStep_Extrusion GNode_Solid GElem_Wall footer")
            .unwrap();
        let (members, gsteps, _recs) =
            decode_partition_stream_with_gsteps(&pz.finish().unwrap(), 8);
        assert_eq!(members, 1);
        assert_eq!(gsteps, 3);

        // 8. Zip-bomb safety cap enforcement (including trailing-bytes padding bypass check)
        let mut bomb = ZlibEncoder::new(Vec::new(), Compression::best());
        bomb.write_all(&vec![0u8; 8192]).unwrap();
        let mut bomb_bytes = bomb.finish().unwrap();
        bomb_bytes.extend_from_slice(&vec![0xCCu8; 64 * 1024]);
        assert!(matches!(
            inflate_bounded_revit_stream(&bomb_bytes, 1024),
            Err(RvtCfbError::StreamTooLarge(1024))
        ));

        // 9. Strict ElemTable validation + lossless 64-bit/negative UniqueId formatting
        let empty_et = [0x10u8, 0x05, 0, 0, 0, 0];
        let empty_summary = parse_elem_table_detailed(&empty_et).unwrap();
        assert_eq!(empty_summary.stride, ElemTableStride::Unknown(0));
        let impossible_et = [0x10u8, 0x05, 0xFF, 0xFF, 0x00, 0x00, 0, 0, 0, 0];
        assert!(parse_elem_table_detailed(&impossible_et).is_none());
        let mut bad_stride_et = vec![0u8; 6 + 30];
        bad_stride_et[2..6].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(
            parse_elem_table_detailed(&bad_stride_et).unwrap().stride,
            ElemTableStride::Unknown(30)
        );
        assert_eq!(
            format_revit_unique_id(&episodes[0], -1),
            "12345678-1234-5678-9abc-def012345678-neg-0000000000000001"
        );
        assert_eq!(
            format_revit_unique_id(&episodes[0], 0x1_0000_0005),
            "12345678-1234-5678-9abc-def012345678-0000000100000005"
        );
    }
}
