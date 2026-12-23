//! Cross-platform texture dimension compliance scanner for unpacked `.dds`
//! textures and Bethesda BA2 `DX10` archives.
//!
//! Pure-Rust implementation with zero native/C++ or Windows-only dependencies.

use crate::game_setup_intake::{GameSetupCheck, GameSetupCheckKind, GameSetupCheckState};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const DDS_MAGIC: &[u8; 4] = b"DDS ";
const DDS_MIN_HEADER_LEN: usize = 128;
const DDS_DX10_MIN_HEADER_LEN: usize = 148;
const DDS_HEADER_SIZE: u32 = 124;
const DDS_PIXELFORMAT_SIZE: u32 = 32;
const DDPF_FOURCC: u32 = 0x0000_0004;
const FOURCC_DX10: &[u8; 4] = b"DX10";

const BA2_MAGIC: &[u8; 4] = b"BTDX";
const BA2_TYPE_DX10: &[u8; 4] = b"DX10";
const BA2_TYPE_GNRL: &[u8; 4] = b"GNRL";
const BA2_TYPE_GNMF: &[u8; 4] = b"GNMF";
const BA2_BASE_HEADER_LEN: u64 = 24;
const BA2_HEADER_LEN_V2: u64 = 32;
const BA2_HEADER_LEN_V3: u64 = 36;
const BA2_DX10_FILE_HEADER_LEN: usize = 24;
const BA2_DX10_CHUNK_HEADER_LEN: usize = 24;
const BA2_DX10_CHUNK_HEADER_LEN_U16: u16 = 24;
const BA2_CHUNK_SENTINEL: u32 = 0xBAAD_F00D;

/// Observed pixel dimensions of a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextureDimensions {
    /// Width in pixels.
    width: u32,
    /// Height in pixels.
    height: u32,
}

impl TextureDimensions {
    /// Creates a new [`TextureDimensions`] value.
    #[must_use]
    const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Returns `true` when both dimensions are non-zero multiples of 4.
    ///
    /// Textures are not required to be square.
    #[must_use]
    const fn is_compliant(self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width.is_multiple_of(4)
            && self.height.is_multiple_of(4)
    }
}

impl fmt::Display for TextureDimensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// Errors encountered while reading a `.dds` or `.ba2` texture header.
#[derive(Debug, thiserror::Error)]
enum TextureHeaderError {
    /// Underlying filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// DDS file did not start with the 4-byte `"DDS "` signature.
    #[error("invalid DDS magic bytes")]
    InvalidDdsMagic,
    /// DDS file was shorter than the required header length.
    #[error("truncated DDS header ({actual} bytes, expected at least {expected})")]
    TruncatedDdsHeader {
        /// Bytes actually present.
        actual: usize,
        /// Minimum header bytes required.
        expected: usize,
    },
    /// DDS header `dwSize` field did not equal 124 bytes.
    #[error("invalid DDS header size {actual} (expected 124)")]
    InvalidDdsHeaderSize {
        /// Observed `dwSize` field value.
        actual: u32,
    },
    /// DDS pixel-format `ddspf.dwSize` field did not equal 32 bytes.
    #[error("invalid DDS pixel format size {actual} (expected 32)")]
    InvalidDdsPixelFormatSize {
        /// Observed `ddspf.dwSize` field value.
        actual: u32,
    },
    /// BA2 archive did not start with the 4-byte `"BTDX"` signature.
    #[error("invalid BA2 magic bytes")]
    InvalidBa2Magic,
    /// BA2 archive header version is not supported.
    #[error("unsupported BA2 version {version}")]
    UnsupportedBa2Version {
        /// Observed header version integer.
        version: u32,
    },
    /// BA2 archive type FourCC was not `DX10`, `GNRL`, or `GNMF`.
    #[error("invalid BA2 archive type {kind:?}")]
    InvalidBa2ArchiveType {
        /// Observed 4-byte archive type tag.
        kind: [u8; 4],
    },
    /// BA2 archive header, entry table, chunk descriptor, or string table is corrupt or truncated.
    #[error("corrupt BA2 archive: {0}")]
    CorruptBa2Archive(String),
}

/// One texture entry decoded from a BA2 `DX10` archive header.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ba2TextureEntry {
    /// Entry path from the archive string table (forward-slash normalized), or a
    /// deterministic fallback identifier when the archive omits a string table.
    name: String,
    /// Observed width and height from the entry's `DX10` header.
    dimensions: TextureDimensions,
}

/// Outcome of inspecting a `.ba2` archive header.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ba2Inspection {
    /// Non-texture archive (`GNRL` or `GNMF`); skipped without error.
    NonTextureArchive {
        /// FourCC archive kind (`"GNRL"` or `"GNMF"`).
        kind: &'static str,
    },
    /// `DX10` texture archive with all texture entry headers decoded.
    Dx10Textures {
        /// BA2 header version (`1`, `2`, `3`, `7`, or `8`).
        version: u32,
        /// All texture entries in archive order.
        entries: Vec<Ba2TextureEntry>,
    },
}

/// Location of a texture, archive, or directory that produced a compliance finding.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum TextureSource {
    /// Loose `.dds` file under the game installation's `Data/Textures` tree.
    UnpackedDds {
        /// Path relative to the game root (forward-slash normalized).
        relative_path: String,
    },
    /// Texture entry inside a `DX10` `.ba2` archive under `Data/`.
    Ba2Entry {
        /// Archive path relative to the game root (forward-slash normalized).
        archive_relative_path: String,
        /// Entry path inside the archive (forward-slash normalized).
        entry_path: String,
    },
    /// `.ba2` archive under `Data/` whose header could not be parsed or read.
    Ba2Archive {
        /// Archive path relative to the game root (forward-slash normalized).
        archive_relative_path: String,
    },
    /// Directory (`game_root`, `Data/`, or a subfolder) that could not be enumerated.
    Directory {
        /// Path relative to the game root (or the root path itself when unreadable).
        relative_path: String,
    },
}

/// Specific compliance or header-parsing failure for one texture or archive.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TextureComplianceIssueKind {
    /// At least one dimension is non-zero, but width and/or height is not a multiple of 4.
    NotMultipleOfFour {
        /// Observed non-compliant dimensions.
        dimensions: TextureDimensions,
    },
    /// Width and/or height is zero.
    ZeroDimension {
        /// Observed dimensions with a zero axis.
        dimensions: TextureDimensions,
    },
    /// The `.dds` or `.ba2` header is corrupt, truncated, or uses an unsupported format.
    CorruptHeader {
        /// Human-readable parse failure detail.
        reason: String,
    },
    /// Reading the texture file, archive, or directory from disk failed.
    ReadError {
        /// Human-readable filesystem error detail.
        reason: String,
    },
}

/// One non-compliant texture or corrupt/unreadable texture header.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TextureComplianceFinding {
    /// Source location of the texture or archive.
    source: TextureSource,
    /// Compliance or header error detail.
    kind: TextureComplianceIssueKind,
}

impl TextureComplianceFinding {
    /// Formats this finding as one concise report line naming the texture/archive
    /// path and observed `WxH` dimensions or header error.
    #[must_use]
    fn format_report_line(&self) -> String {
        let source_label = match &self.source {
            TextureSource::UnpackedDds { relative_path } => {
                format!("Unpacked DDS: {relative_path}")
            }
            TextureSource::Ba2Entry {
                archive_relative_path,
                entry_path,
            } => format!("BA2 DX10: {archive_relative_path} :: {entry_path}"),
            TextureSource::Ba2Archive {
                archive_relative_path,
            } => format!("BA2 Archive: {archive_relative_path}"),
            TextureSource::Directory { relative_path } => format!("Directory: {relative_path}"),
        };

        let detail = match &self.kind {
            TextureComplianceIssueKind::NotMultipleOfFour { dimensions }
            | TextureComplianceIssueKind::ZeroDimension { dimensions } => {
                format!("{dimensions} - {}", non_compliant_axis_message(*dimensions))
            }
            TextureComplianceIssueKind::CorruptHeader { reason } => {
                format!("corrupt header: {reason}")
            }
            TextureComplianceIssueKind::ReadError { reason } => {
                format!("read error: {reason}")
            }
        };

        format!("{source_label} ({detail})")
    }
}

/// Aggregate result of scanning a local game installation for texture dimension
/// compliance across unpacked `.dds` files and `DX10` `.ba2` archives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TextureComplianceReport {
    /// Number of unpacked `.dds` files inspected under `Data/Textures`.
    unpacked_scanned: usize,
    /// Number of `DX10` (or corrupt/unreadable) `.ba2` archives inspected under `Data`.
    ba2_archives_scanned: usize,
    /// Number of non-texture `.ba2` archives (`GNRL`/`GNMF`) skipped under `Data`.
    ba2_non_texture_skipped: usize,
    /// Total `DX10` texture entries inspected across scanned `.ba2` archives.
    ba2_entries_scanned: usize,
    /// Every non-compliant unpacked texture, BA2 entry, and corrupt/unreadable header,
    /// sorted deterministically by source.
    findings: Vec<TextureComplianceFinding>,
}

impl TextureComplianceReport {
    /// Returns `true` when at least one non-compliant texture or corrupt/unreadable
    /// header was detected.
    #[must_use]
    fn has_findings(&self) -> bool {
        !self.findings.is_empty()
    }

    /// Returns the count of findings originating from unpacked `.dds` files.
    #[must_use]
    fn unpacked_finding_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| matches!(finding.source, TextureSource::UnpackedDds { .. }))
            .count()
    }

    /// Returns the count of findings originating from `.ba2` archives or entries.
    #[must_use]
    fn ba2_finding_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|finding| {
                matches!(
                    finding.source,
                    TextureSource::Ba2Entry { .. } | TextureSource::Ba2Archive { .. }
                )
            })
            .count()
    }

    /// Converts this report into a typed [`GameSetupCheck`] listing every
    /// non-compliant unpacked texture, BA2 `DX10` entry, and corrupt/unreadable
    /// header without truncating detail lines.
    #[must_use]
    pub(crate) fn to_game_setup_check(&self) -> GameSetupCheck {
        let unpacked_summary = plural(
            self.unpacked_scanned,
            "unpacked DDS file",
            "unpacked DDS files",
        );
        let ba2_entries_summary = plural(
            self.ba2_entries_scanned,
            "BA2 DX10 entry",
            "BA2 DX10 entries",
        );
        let ba2_archives_summary = plural(self.ba2_archives_scanned, "archive", "archives");

        if self.has_findings() {
            let total = self.findings.len();
            let unpacked_issues = self.unpacked_finding_count();
            let ba2_issues = self.ba2_finding_count();
            let dir_issues = total.saturating_sub(unpacked_issues + ba2_issues);
            let breakdown = if dir_issues == 0 {
                format!("{unpacked_issues} unpacked DDS, {ba2_issues} BA2 DX10")
            } else {
                format!(
                    "{unpacked_issues} unpacked DDS, {ba2_issues} BA2 DX10, {}",
                    plural(dir_issues, "directory read error", "directory read errors")
                )
            };
            let message = format!(
                "Found {} ({breakdown}) across {unpacked_summary} and {ba2_entries_summary} in {ba2_archives_summary}.",
                plural(
                    total,
                    "texture dimension compliance issue",
                    "texture dimension compliance issues",
                ),
            );
            let details = self
                .findings
                .iter()
                .map(TextureComplianceFinding::format_report_line)
                .collect();
            return GameSetupCheck::with_details(
                GameSetupCheckKind::TextureDimensions,
                GameSetupCheckState::Failed,
                message,
                details,
            );
        }

        if self.unpacked_scanned == 0 && self.ba2_entries_scanned == 0 {
            return GameSetupCheck::new(
                GameSetupCheckKind::TextureDimensions,
                GameSetupCheckState::Passed,
                "No unpacked DDS or BA2 DX10 textures were found under Data.",
            );
        }

        let message = format!(
            "Checked {unpacked_summary} and {ba2_entries_summary} across {ba2_archives_summary}; all texture dimensions are non-zero multiples of 4.",
        );
        GameSetupCheck::new(
            GameSetupCheckKind::TextureDimensions,
            GameSetupCheckState::Passed,
            message,
        )
    }
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// Scans a local game installation (`<game_root>/Data/Textures/**/*.dds` and
/// `<game_root>/Data/*.ba2`) for texture dimension compliance.
///
/// Both `width` and `height` must be non-zero multiples of 4; textures do not
/// need to be square. Non-texture BA2 archives (`GNRL`, `GNMF`) are skipped.
/// Symlinked texture files and subdirectories under `Data/Textures` are
/// followed so symlink-based mod deployments (such as Vortex or Proton setups)
/// are scanned while symlink cycles are surfaced as read errors.
#[must_use]
pub(crate) fn scan_game_textures(game_root: &Path) -> TextureComplianceReport {
    let mut report = TextureComplianceReport::default();
    let data_dirs = match find_child_dirs_case_insensitive(game_root, "data") {
        Ok(dirs) => dirs,
        Err(err) => {
            report.findings.push(TextureComplianceFinding {
                source: TextureSource::Directory {
                    relative_path: game_root.to_string_lossy().replace('\\', "/"),
                },
                kind: TextureComplianceIssueKind::ReadError {
                    reason: err.to_string(),
                },
            });
            return report;
        }
    };

    for data_dir in data_dirs {
        let textures_dirs = scan_data_dir(game_root, &data_dir, &mut report);
        for textures_dir in textures_dirs {
            scan_unpacked_textures_dir(game_root, &textures_dir, &mut report);
        }
    }

    report.findings.sort_by(|a, b| a.source.cmp(&b.source));
    log::debug!(
        "Scanned texture compliance under {}: {} unpacked DDS, {} BA2 DX10 archives ({} entries, {} non-texture skipped), {} findings",
        game_root.display(),
        report.unpacked_scanned,
        report.ba2_archives_scanned,
        report.ba2_entries_scanned,
        report.ba2_non_texture_skipped,
        report.findings.len(),
    );
    report
}

fn scan_data_dir(
    game_root: &Path,
    data_dir: &Path,
    report: &mut TextureComplianceReport,
) -> Vec<PathBuf> {
    let entries = match fs::read_dir(data_dir) {
        Ok(entries) => entries,
        Err(err) => {
            report.findings.push(TextureComplianceFinding {
                source: TextureSource::Directory {
                    relative_path: relative_display_path(game_root, data_dir),
                },
                kind: TextureComplianceIssueKind::ReadError {
                    reason: err.to_string(),
                },
            });
            return Vec::new();
        }
    };

    let mut ba2_paths = Vec::new();
    let mut textures_dirs = Vec::new();
    for entry_result in entries {
        match entry_result {
            Ok(entry) => {
                let path = entry.path();
                if path.is_dir()
                    && entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| name.eq_ignore_ascii_case("textures"))
                {
                    textures_dirs.push(path);
                } else if path.is_file() && has_extension_ignore_ascii_case(&path, "ba2") {
                    ba2_paths.push(path);
                }
            }
            Err(err) => {
                report.findings.push(TextureComplianceFinding {
                    source: TextureSource::Directory {
                        relative_path: relative_display_path(game_root, data_dir),
                    },
                    kind: TextureComplianceIssueKind::ReadError {
                        reason: err.to_string(),
                    },
                });
            }
        }
    }
    ba2_paths.sort();
    textures_dirs.sort();

    for archive_path in ba2_paths {
        let archive_rel = relative_display_path(game_root, &archive_path);
        match read_ba2_dx10_entries(&archive_path) {
            Ok(Ba2Inspection::NonTextureArchive { kind }) => {
                log::trace!("Skipping non-texture BA2 archive ({kind}): {archive_rel}");
                report.ba2_non_texture_skipped += 1;
            }
            Ok(Ba2Inspection::Dx10Textures { version, entries }) => {
                log::trace!(
                    "Scanned BA2 DX10 v{version} archive ({} entries): {archive_rel}",
                    entries.len(),
                );
                report.ba2_archives_scanned += 1;
                report.ba2_entries_scanned += entries.len();
                for entry in entries {
                    if let Some(kind) = classify_non_compliant_dimensions(entry.dimensions) {
                        report.findings.push(TextureComplianceFinding {
                            source: TextureSource::Ba2Entry {
                                archive_relative_path: archive_rel.clone(),
                                entry_path: entry.name,
                            },
                            kind,
                        });
                    }
                }
            }
            Err(err) => {
                report.ba2_archives_scanned += 1;
                report.findings.push(TextureComplianceFinding {
                    source: TextureSource::Ba2Archive {
                        archive_relative_path: archive_rel,
                    },
                    kind: header_error_to_issue_kind(err),
                });
            }
        }
    }

    textures_dirs
}

fn scan_unpacked_textures_dir(
    game_root: &Path,
    textures_dir: &Path,
    report: &mut TextureComplianceReport,
) {
    for entry_result in WalkDir::new(textures_dir)
        .follow_links(true)
        .sort_by_file_name()
    {
        match entry_result {
            Ok(entry) => {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                if !has_extension_ignore_ascii_case(path, "dds") {
                    continue;
                }
                report.unpacked_scanned += 1;
                let rel = relative_display_path(game_root, path);
                match read_dds_dimensions(path) {
                    Ok(dims) => {
                        if let Some(kind) = classify_non_compliant_dimensions(dims) {
                            report.findings.push(TextureComplianceFinding {
                                source: TextureSource::UnpackedDds { relative_path: rel },
                                kind,
                            });
                        }
                    }
                    Err(err) => {
                        report.findings.push(TextureComplianceFinding {
                            source: TextureSource::UnpackedDds { relative_path: rel },
                            kind: header_error_to_issue_kind(err),
                        });
                    }
                }
            }
            Err(err) => {
                let path = err.path().unwrap_or(textures_dir);
                report.findings.push(TextureComplianceFinding {
                    source: TextureSource::Directory {
                        relative_path: relative_display_path(game_root, path),
                    },
                    kind: TextureComplianceIssueKind::ReadError {
                        reason: err.to_string(),
                    },
                });
            }
        }
    }
}

fn header_error_to_issue_kind(err: TextureHeaderError) -> TextureComplianceIssueKind {
    match err {
        TextureHeaderError::Io(io_err) => TextureComplianceIssueKind::ReadError {
            reason: io_err.to_string(),
        },
        other => TextureComplianceIssueKind::CorruptHeader {
            reason: other.to_string(),
        },
    }
}

fn classify_non_compliant_dimensions(
    dimensions: TextureDimensions,
) -> Option<TextureComplianceIssueKind> {
    if dimensions.is_compliant() {
        return None;
    }
    if dimensions.width == 0 || dimensions.height == 0 {
        Some(TextureComplianceIssueKind::ZeroDimension { dimensions })
    } else {
        Some(TextureComplianceIssueKind::NotMultipleOfFour { dimensions })
    }
}

fn non_compliant_axis_message(dimensions: TextureDimensions) -> &'static str {
    let width_ok = dimensions.width > 0 && dimensions.width.is_multiple_of(4);
    let height_ok = dimensions.height > 0 && dimensions.height.is_multiple_of(4);
    match (width_ok, height_ok) {
        (false, false) => "width and height must be non-zero multiples of 4",
        (false, true) => "width must be a non-zero multiple of 4",
        (true, false) => "height must be a non-zero multiple of 4",
        (true, true) => "compliant",
    }
}

fn find_child_dirs_case_insensitive(
    parent: &Path,
    expected_name: &str,
) -> Result<Vec<PathBuf>, std::io::Error> {
    let entries = fs::read_dir(parent)?;
    let mut matched: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name();
            name.to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(expected_name))
                .then_some(path)
        })
        .collect();
    matched.sort();
    Ok(matched)
}

fn has_extension_ignore_ascii_case(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

fn relative_display_path(game_root: &Path, path: &Path) -> String {
    let stripped = path.strip_prefix(game_root).unwrap_or(path);
    stripped.to_string_lossy().replace('\\', "/")
}

/// Reads texture dimensions from raw `.dds` header bytes.
///
/// # Errors
///
/// Returns [`TextureHeaderError`] when the buffer is truncated or its DDS
/// signature / header sizes are invalid.
fn read_dds_dimensions_from_bytes(bytes: &[u8]) -> Result<TextureDimensions, TextureHeaderError> {
    if bytes.len() < DDS_MIN_HEADER_LEN {
        return Err(TextureHeaderError::TruncatedDdsHeader {
            actual: bytes.len(),
            expected: DDS_MIN_HEADER_LEN,
        });
    }

    if &bytes[0..4] != DDS_MAGIC {
        return Err(TextureHeaderError::InvalidDdsMagic);
    }

    let header_size = read_u32_le(bytes, 4);
    if header_size != DDS_HEADER_SIZE {
        return Err(TextureHeaderError::InvalidDdsHeaderSize {
            actual: header_size,
        });
    }

    let pf_size = read_u32_le(bytes, 76);
    if pf_size != DDS_PIXELFORMAT_SIZE {
        return Err(TextureHeaderError::InvalidDdsPixelFormatSize { actual: pf_size });
    }

    let pf_flags = read_u32_le(bytes, 80);
    let has_dx10_extension = (pf_flags & DDPF_FOURCC) != 0 && &bytes[84..88] == FOURCC_DX10;
    if has_dx10_extension && bytes.len() < DDS_DX10_MIN_HEADER_LEN {
        return Err(TextureHeaderError::TruncatedDdsHeader {
            actual: bytes.len(),
            expected: DDS_DX10_MIN_HEADER_LEN,
        });
    }

    // Per Microsoft's DDS_HEADER layout, dwHeight precedes dwWidth.
    let height = read_u32_le(bytes, 12);
    let width = read_u32_le(bytes, 16);
    Ok(TextureDimensions::new(width, height))
}

/// Reads texture dimensions from an unpacked `.dds` file without reading pixel
/// payload data.
///
/// # Errors
///
/// Returns [`TextureHeaderError`] on I/O failure or invalid/truncated DDS
/// headers.
fn read_dds_dimensions(path: &Path) -> Result<TextureDimensions, TextureHeaderError> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; DDS_DX10_MIN_HEADER_LEN];
    let mut read_total = 0usize;
    while read_total < buf.len() {
        let n = file.read(&mut buf[read_total..])?;
        if n == 0 {
            break;
        }
        read_total += n;
    }
    read_dds_dimensions_from_bytes(&buf[..read_total])
}

/// Inspects a `.ba2` archive from any seekable reader, decoding all `DX10`
/// texture entry dimensions without reading compressed chunk payloads.
///
/// # Errors
///
/// Returns [`TextureHeaderError`] on I/O failure or corrupt/unsupported BA2
/// headers.
fn read_ba2_dx10_entries_from_reader<R: Read + Seek>(
    reader: &mut R,
) -> Result<Ba2Inspection, TextureHeaderError> {
    let file_len = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;

    if file_len < BA2_BASE_HEADER_LEN {
        return Err(TextureHeaderError::CorruptBa2Archive(format!(
            "truncated BA2 header ({file_len} bytes, expected at least {BA2_BASE_HEADER_LEN})"
        )));
    }

    let mut base_header = [0u8; BA2_BASE_HEADER_LEN as usize];
    read_exact_ba2(reader, &mut base_header, "BA2 header")?;

    if &base_header[0..4] != BA2_MAGIC {
        return Err(TextureHeaderError::InvalidBa2Magic);
    }

    let version = read_u32_le(&base_header, 4);
    let header_len = match version {
        1 | 7 | 8 => BA2_BASE_HEADER_LEN,
        2 => BA2_HEADER_LEN_V2,
        3 => BA2_HEADER_LEN_V3,
        _ => return Err(TextureHeaderError::UnsupportedBa2Version { version }),
    };

    if file_len < header_len {
        return Err(TextureHeaderError::CorruptBa2Archive(format!(
            "truncated BA2 v{version} header ({file_len} bytes, expected at least {header_len})"
        )));
    }

    let archive_type = [
        base_header[8],
        base_header[9],
        base_header[10],
        base_header[11],
    ];
    match &archive_type {
        BA2_TYPE_GNRL => return Ok(Ba2Inspection::NonTextureArchive { kind: "GNRL" }),
        BA2_TYPE_GNMF => return Ok(Ba2Inspection::NonTextureArchive { kind: "GNMF" }),
        BA2_TYPE_DX10 => {}
        _ => {
            return Err(TextureHeaderError::InvalidBa2ArchiveType { kind: archive_type });
        }
    }

    let file_count = read_u32_le(&base_header, 12);
    let string_table_offset = read_u64_le(&base_header, 16);

    // Advance past version-specific extended header bytes (v2 adds 8 bytes, v3 adds 12 bytes).
    if header_len > BA2_BASE_HEADER_LEN {
        reader.seek(SeekFrom::Start(header_len))?;
    }

    let min_entries_bytes = u64::from(file_count)
        .checked_mul(BA2_DX10_FILE_HEADER_LEN as u64)
        .ok_or_else(|| TextureHeaderError::CorruptBa2Archive("file_count overflow".to_string()))?;
    let min_entries_end = header_len
        .checked_add(min_entries_bytes)
        .ok_or_else(|| TextureHeaderError::CorruptBa2Archive("entry table overflow".to_string()))?;
    if min_entries_end > file_len {
        return Err(TextureHeaderError::CorruptBa2Archive(format!(
            "BA2 declares {file_count} DX10 entries requiring at least {min_entries_end} bytes, but file is {file_len} bytes"
        )));
    }

    let mut raw_entries: Vec<(u32, u32, TextureDimensions)> =
        Vec::with_capacity((file_count as usize).min(4096));
    let mut file_hdr = [0u8; BA2_DX10_FILE_HEADER_LEN];
    let mut chunk_hdr = [0u8; BA2_DX10_CHUNK_HEADER_LEN];

    for entry_idx in 0..file_count {
        read_exact_ba2(reader, &mut file_hdr, "DX10 file header")?;

        let name_hash = read_u32_le(&file_hdr, 0);
        let dir_hash = read_u32_le(&file_hdr, 8);
        let chunk_count = file_hdr[13];
        let chunk_hdr_len = read_u16_le(&file_hdr, 14);
        if chunk_hdr_len != BA2_DX10_CHUNK_HEADER_LEN_U16 {
            return Err(TextureHeaderError::CorruptBa2Archive(format!(
                "entry #{entry_idx} has invalid DX10 chunk header length {chunk_hdr_len} (expected {BA2_DX10_CHUNK_HEADER_LEN_U16})"
            )));
        }

        // In BA2 DX10 headers, height precedes width (matching DDS).
        let height = u32::from(read_u16_le(&file_hdr, 16));
        let width = u32::from(read_u16_le(&file_hdr, 18));

        for chunk_idx in 0..chunk_count {
            read_exact_ba2(reader, &mut chunk_hdr, "DX10 chunk header")?;
            let sentinel = read_u32_le(&chunk_hdr, 20);
            if sentinel != BA2_CHUNK_SENTINEL {
                return Err(TextureHeaderError::CorruptBa2Archive(format!(
                    "entry #{entry_idx} chunk #{chunk_idx} has invalid sentinel 0x{sentinel:08X} (expected 0x{BA2_CHUNK_SENTINEL:08X})"
                )));
            }
        }

        raw_entries.push((name_hash, dir_hash, TextureDimensions::new(width, height)));
    }

    let headers_end = reader.stream_position()?;

    let names: Vec<String> = if string_table_offset == 0 {
        raw_entries
            .iter()
            .enumerate()
            .map(|(index, (name_hash, dir_hash, _))| {
                format!("<entry #{index} hash={name_hash:08x}/{dir_hash:08x}>")
            })
            .collect()
    } else if file_count == 0 {
        Vec::new()
    } else {
        if string_table_offset < headers_end || string_table_offset > file_len {
            return Err(TextureHeaderError::CorruptBa2Archive(format!(
                "string table offset {string_table_offset} is outside valid bounds ({headers_end}..={file_len})"
            )));
        }
        reader.seek(SeekFrom::Start(string_table_offset))?;
        let mut decoded = Vec::with_capacity(raw_entries.len());
        let mut len_buf = [0u8; 2];
        for entry_idx in 0..file_count {
            read_exact_ba2(reader, &mut len_buf, "string table entry length")?;
            let str_len = usize::from(u16::from_le_bytes(len_buf));
            let pos = reader.stream_position()?;
            let end = pos.checked_add(str_len as u64).ok_or_else(|| {
                TextureHeaderError::CorruptBa2Archive("string table offset overflow".to_string())
            })?;
            if end > file_len {
                return Err(TextureHeaderError::CorruptBa2Archive(format!(
                    "string table entry #{entry_idx} length {str_len} exceeds archive size {file_len}"
                )));
            }
            let mut str_bytes = vec![0u8; str_len];
            read_exact_ba2(reader, &mut str_bytes, "string table entry bytes")?;
            let normalized = String::from_utf8_lossy(&str_bytes).replace('\\', "/");
            decoded.push(normalized);
        }
        decoded
    };

    let entries = raw_entries
        .into_iter()
        .zip(names)
        .map(|((_, _, dimensions), name)| Ba2TextureEntry { name, dimensions })
        .collect();

    Ok(Ba2Inspection::Dx10Textures { version, entries })
}

/// Inspects a `.ba2` archive file on disk, decoding all `DX10` texture entry
/// dimensions without reading compressed chunk payloads.
///
/// # Errors
///
/// Returns [`TextureHeaderError`] on I/O failure or corrupt/unsupported BA2
/// headers.
fn read_ba2_dx10_entries(path: &Path) -> Result<Ba2Inspection, TextureHeaderError> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    read_ba2_dx10_entries_from_reader(&mut reader)
}

fn read_exact_ba2<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    context: &str,
) -> Result<(), TextureHeaderError> {
    reader.read_exact(buf).map_err(|err| {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            TextureHeaderError::CorruptBa2Archive(format!("unexpected EOF while reading {context}"))
        } else {
            TextureHeaderError::Io(err)
        }
    })
}

fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64_le(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

#[cfg(test)]
#[path = "texture_compliance_tests.rs"]
mod tests;
