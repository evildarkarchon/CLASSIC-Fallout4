//! Encoding detection and unified text decoding utilities (Pure Rust).

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

const UTF8_BOM: &[u8; 3] = &[0xEF, 0xBB, 0xBF];

/// Fast encoding detection for text files.
pub struct EncodingDetector;

impl EncodingDetector {
    /// Creates a new `EncodingDetector` instance.
    ///
    /// Checks for a UTF-8 BOM or valid UTF-8 first, falling back to Windows-1252
    /// for legacy logs.
    pub fn new() -> Self {
        Self
    }

    /// Detect encoding from byte content.
    pub fn detect(&self, bytes: &[u8]) -> &'static Encoding {
        if bytes.starts_with(UTF8_BOM) || std::str::from_utf8(bytes).is_ok() {
            return UTF_8;
        }

        WINDOWS_1252
    }

    /// Get encoding name as string.
    pub fn detect_name(&self, bytes: &[u8]) -> String {
        self.detect(bytes).name().to_string()
    }
}

impl Default for EncodingDetector {
    fn default() -> Self {
        Self::new()
    }
}

/// Decodes raw file bytes into a `String` using CLASSIC's unified text decoding rules:
///
/// - Valid UTF-8 (with or without a leading UTF-8 BOM) returns the text with any
///   leading UTF-8 BOM stripped.
/// - Bytes starting with a UTF-8 BOM followed by invalid UTF-8 sequences decode
///   lossily as UTF-8 with the BOM stripped.
/// - All other non-UTF-8 byte sequences decode as Windows-1252.
///
/// Both `< 1 MB` buffered reads and `>= 1 MB` memory-mapped reads route through this
/// single function so their decoding behavior is byte-for-byte identical.
pub(crate) fn decode_text_bytes(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned();
    }

    if bytes.starts_with(UTF8_BOM) {
        let (decoded, _, _) = UTF_8.decode(bytes);
        return decoded.into_owned();
    }

    let (decoded, _) = WINDOWS_1252.decode_without_bom_handling(bytes);
    decoded.into_owned()
}

#[cfg(test)]
#[path = "encoding_tests.rs"]
mod tests;
