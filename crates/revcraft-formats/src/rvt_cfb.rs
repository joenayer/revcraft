//! Clean-room Microsoft OLE2 / Compound File Binary ([MS-CFB]) parser for
//! Autodesk Revit `.rvt` / `.rfa` files (read-only inspection).
//! Extracts directory inventory, `BasicFileInfo`, `RevitPreview4.0` PNG,
//! `TransmissionData`, `PartAtom`, `Global/ElemTable`, and truncated-gzip streams.

use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use thiserror::Error;

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const NOSTREAM: u32 = 0xFFFF_FFFF;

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
}

/// Summary of an inspected `.rvt` / `.rfa` Compound File Binary archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RvtInspection {
    pub major_version: u16,
    pub sector_size: usize,
    pub stream_count: usize,
    pub streams: Vec<RvtStreamEntry>,
    pub basic_file_info: BTreeMap<String, String>,
    pub has_preview_png: bool,
    pub preview_png_bytes: usize,
    pub elem_table_count: Option<usize>,
    pub elem_table_sample_ids: Vec<i64>,
    pub has_part_atom: bool,
    pub has_transmission_data: bool,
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
        let off = sector_offset(fat_sec, sector_size);
        if off + sector_size <= data.len() {
            for &chunk in data[off..off + sector_size].as_chunks::<4>().0 {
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

    let mini_fat: Vec<u32> = if first_mini_fat_sector != ENDOFCHAIN
        && first_mini_fat_sector != NOSTREAM
    {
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
    let mut has_part_atom = false;
    let mut has_transmission_data = false;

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
            } else if path.eq_ignore_ascii_case("RevitPreview4.0") {
                if let Some(png) = extract_embedded_png(&bytes) {
                    has_preview_png = true;
                    preview_png_bytes = png.len();
                }
            } else if path.eq_ignore_ascii_case("PartAtom") {
                has_part_atom = true;
            } else if path.eq_ignore_ascii_case("TransmissionData") {
                has_transmission_data = true;
            } else if path.eq_ignore_ascii_case("Global/ElemTable") {
                let raw = maybe_inflate_revit_stream(&bytes).unwrap_or(bytes);
                if let Some((cnt, ids)) = parse_elem_table(&raw) {
                    elem_table_count = Some(cnt);
                    elem_table_sample_ids = ids;
                }
            }
        }
    }

    Ok(RvtInspection {
        major_version,
        sector_size,
        stream_count: streams.len(),
        streams,
        basic_file_info,
        has_preview_png,
        preview_png_bytes,
        elem_table_count,
        elem_table_sample_ids,
        has_part_atom,
        has_transmission_data,
    })
}

/// Decompresses a Revit truncated-gzip stream (10-byte gzip header + raw DEFLATE) if present.
pub fn maybe_inflate_revit_stream(bytes: &[u8]) -> Result<Vec<u8>, RvtCfbError> {
    if bytes.len() > 10 && bytes[0] == 0x1F && bytes[1] == 0x8B && bytes[2] == 0x08 {
        let mut decoder = DeflateDecoder::new(&bytes[10..]);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|e| RvtCfbError::Decompress(e.to_string()))?;
        return Ok(out);
    }
    Ok(bytes.to_vec())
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

/// Parses clean-room `Global/ElemTable` (6-byte header + 40-byte records with `i64` ElementId).
pub fn parse_elem_table(bytes: &[u8]) -> Option<(usize, Vec<i64>)> {
    if bytes.len() < 6 {
        return None;
    }
    let count = i32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]).max(0) as usize;
    let mut sample = Vec::new();
    let mut off = 6usize;
    for _ in 0..count.min(16) {
        if off + 40 > bytes.len() {
            break;
        }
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
        sample.push(id);
        off += 40;
    }
    Some((count, sample))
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
    let want = entry.stream_size as usize;
    if entry.stream_size < mini_cutoff && !mini_stream.is_empty() && !mini_fat.is_empty() {
        let mut out = Vec::with_capacity(want);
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
        let off = sector_offset(sec, sector_size);
        if off >= data.len() {
            return Err(RvtCfbError::CorruptedStream);
        }
        let end = (off + sector_size).min(data.len());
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
    write_dir_entry(&mut img[dir_off..dir_off + 128], "Root Entry", 5, NOSTREAM, NOSTREAM, 1, ENDOFCHAIN, 0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_revit_cfb_container() {
        let info = "Format: 2026\nBuild: 20260412_1515(x64)\nWorksharing: Not enabled\nUsername: architect\n";
        let bytes = build_synthetic_rvt_cfb(info);
        let res = inspect_rvt_bytes(&bytes).unwrap();
        assert_eq!(res.major_version, 3);
        assert_eq!(res.stream_count, 1);
        assert_eq!(res.basic_file_info.get("Format").map(String::as_str), Some("2026"));
        assert_eq!(
            res.basic_file_info.get("Worksharing").map(String::as_str),
            Some("Not enabled")
        );
    }

    #[test]
    fn rejects_non_cfb_gracefully() {
        assert!(matches!(
            inspect_rvt_bytes(b"not a revit file"),
            Err(RvtCfbError::InvalidMagic)
        ));
    }
}
