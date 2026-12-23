//! Test-only builders for synthetic DDS and BA2 `DX10` binary fixtures.
//!
//! Enabled for crate unit tests and downstream crates that opt into
//! `classic-scangame-core`'s `test-support` feature from `[dev-dependencies]`.

/// Specification for one synthetic `DX10` texture entry in a test BA2 archive.
#[derive(Debug, Clone, Copy)]
pub struct SyntheticBa2Entry<'a> {
    /// Entry path stored in the BA2 string table (e.g. `textures\armor\foo.dds`).
    pub name: &'a str,
    /// Texture width in pixels.
    pub width: u16,
    /// Texture height in pixels.
    pub height: u16,
    /// Number of dummy chunk descriptors to emit for this entry.
    pub chunk_count: u8,
}

/// Builds a synthetic 128-byte (or 148-byte DX10) DDS header with the given dimensions.
#[must_use]
pub fn build_dds_header(width: u32, height: u32, dx10_extended: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; if dx10_extended { 148 } else { 128 }];
    bytes[0..4].copy_from_slice(b"DDS ");
    bytes[4..8].copy_from_slice(&124u32.to_le_bytes()); // dwSize
    bytes[8..12].copy_from_slice(&0x0000_1007u32.to_le_bytes()); // dwFlags
    bytes[12..16].copy_from_slice(&height.to_le_bytes()); // dwHeight precedes dwWidth
    bytes[16..20].copy_from_slice(&width.to_le_bytes()); // dwWidth
    bytes[76..80].copy_from_slice(&32u32.to_le_bytes()); // ddspf.dwSize
    bytes[80..84].copy_from_slice(&0x0000_0004u32.to_le_bytes()); // ddspf.dwFlags = DDPF_FOURCC
    if dx10_extended {
        bytes[84..88].copy_from_slice(b"DX10");
    } else {
        bytes[84..88].copy_from_slice(b"DXT5");
    }
    bytes
}

/// Builds a spec-compliant synthetic BA2 `DX10` archive in memory for any
/// supported BA2 version (`1`, `2`, `3`, `7`, or `8`).
///
/// # Panics
///
/// Panics if `version` is not one of the supported BA2 header versions.
#[must_use]
pub fn build_ba2_dx10(
    version: u32,
    entries: &[SyntheticBa2Entry<'_>],
    include_string_table: bool,
) -> Vec<u8> {
    let header_len: usize = match version {
        1 | 7 | 8 => 24,
        2 => 32,
        3 => 36,
        _ => panic!("unsupported test BA2 version {version}"),
    };
    let entries_len: usize = entries
        .iter()
        .map(|entry| 24 + usize::from(entry.chunk_count) * 24)
        .sum();
    let payload_offset = header_len + entries_len;
    let dummy_payload = [0x5Au8; 16];
    let string_table_offset = if include_string_table {
        (payload_offset + dummy_payload.len()) as u64
    } else {
        0u64
    };

    let mut out = Vec::new();
    out.extend_from_slice(b"BTDX");
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(b"DX10");
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&string_table_offset.to_le_bytes());
    if matches!(version, 2 | 3) {
        out.extend_from_slice(&1u64.to_le_bytes());
    }
    if version == 3 {
        out.extend_from_slice(&3u32.to_le_bytes()); // LZ4
    }
    assert_eq!(out.len(), header_len);

    for (idx, entry) in entries.iter().enumerate() {
        out.extend_from_slice(&(idx as u32 + 1).to_le_bytes()); // name_hash
        out.extend_from_slice(b"dds\0"); // ext
        out.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // dir_hash
        out.push(0u8); // unknown
        out.push(entry.chunk_count);
        out.extend_from_slice(&24u16.to_le_bytes()); // chunk_hdr_len = 0x18
        out.extend_from_slice(&entry.height.to_le_bytes()); // height precedes width
        out.extend_from_slice(&entry.width.to_le_bytes()); // width
        out.push(10u8); // mip_count
        out.push(71u8); // DXGI_FORMAT_BC1_UNORM
        out.push(0u8); // flags
        out.push(8u8); // tile_mode

        for chunk_idx in 0..entry.chunk_count {
            out.extend_from_slice(&(payload_offset as u64).to_le_bytes()); // data_offset
            out.extend_from_slice(&(dummy_payload.len() as u32).to_le_bytes()); // compressed_size
            out.extend_from_slice(&64u32.to_le_bytes()); // decompressed_size
            out.extend_from_slice(&u16::from(chunk_idx).to_le_bytes()); // mip_first
            out.extend_from_slice(&u16::from(chunk_idx).to_le_bytes()); // mip_last
            out.extend_from_slice(&0xBAAD_F00Du32.to_le_bytes()); // sentinel
        }
    }

    out.extend_from_slice(&dummy_payload);

    if include_string_table {
        assert_eq!(out.len() as u64, string_table_offset);
        for entry in entries {
            let bytes = entry.name.as_bytes();
            out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(bytes);
        }
    }

    out
}

/// Builds a synthetic non-texture BA2 header (`GNRL` or `GNMF`).
#[cfg(test)]
#[must_use]
pub(crate) fn build_ba2_non_texture(version: u32, kind: &[u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"BTDX");
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    if matches!(version, 2 | 3) {
        out.extend_from_slice(&1u64.to_le_bytes());
    }
    if version == 3 {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out
}
