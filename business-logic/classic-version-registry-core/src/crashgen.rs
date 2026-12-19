//! Pure-Rust Crashgen version parsing and floor/exception status evaluation.
//!
//! Configured Crashgen versions act as minimum supported floors alongside
//! optional `exact_match` legacy exceptions: any detected version at or above
//! the lowest configured floor (or equal to an exact-match exception) is valid.

use std::fmt;

/// Status of a Crashgen version relative to supported version floors and exact-match exceptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrashgenVersionStatus {
    /// The version is supported by the configured version floor or an exact-match exception.
    Valid,
    /// The version is older than the configured version floor and not an exact-match exception.
    Outdated,
    /// No Crashgen is supported for this game version.
    NoSupportedVersion,
}

/// Semantic Crashgen version (`major.minor.patch`) extracted from headers or registry data.
///
/// Two `CrashgenVersion` values compare solely by `(major, minor, patch)`, so
/// `"Buffout 4 v1.28.6"` equals `"1.28.6"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrashgenVersion {
    /// Major version number (e.g., `1` in `"1.28.0"`).
    pub major: u64,
    /// Minor version number (e.g., `28` in `"1.28.0"`).
    pub minor: u64,
    /// Patch version number (e.g., `0` in `"1.28.0"`).
    pub patch: u64,
}

impl CrashgenVersion {
    /// Create a new `CrashgenVersion` from numeric components.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parse a Crashgen version from a raw version string or prefixed header line.
    ///
    /// Handles 2-part (`"1.28"`), 3-part (`"1.28.6"`), optional `v`/`V` prefixes,
    /// and product-prefixed headers such as `"Buffout 4 v1.30.2"` or
    /// `"Addictol v1.3.1 Feb 16 2026 08:02:06"` without regular expressions.
    #[must_use]
    pub fn parse(version_str: &str) -> Option<Self> {
        let bytes = version_str.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            if !bytes[i].is_ascii_digit() || (i > 0 && bytes[i - 1].is_ascii_digit()) {
                i += 1;
                continue;
            }

            let major_end = consume_ascii_digits(bytes, i);
            if major_end + 1 >= len
                || bytes[major_end] != b'.'
                || !bytes[major_end + 1].is_ascii_digit()
            {
                i = major_end;
                continue;
            }

            let minor_start = major_end + 1;
            let minor_end = consume_ascii_digits(bytes, minor_start);

            let (patch_slice, next_pos) = if minor_end + 1 < len
                && bytes[minor_end] == b'.'
                && bytes[minor_end + 1].is_ascii_digit()
            {
                let patch_start = minor_end + 1;
                let patch_end = consume_ascii_digits(bytes, patch_start);
                (Some(&version_str[patch_start..patch_end]), patch_end)
            } else {
                (None, minor_end)
            };

            if let (Ok(major), Ok(minor)) = (
                version_str[i..major_end].parse::<u64>(),
                version_str[minor_start..minor_end].parse::<u64>(),
            ) {
                let patch = match patch_slice {
                    Some(slice) => match slice.parse::<u64>() {
                        Ok(value) => value,
                        Err(_) => {
                            i = next_pos;
                            continue;
                        }
                    },
                    None => 0,
                };

                return Some(Self {
                    major,
                    minor,
                    patch,
                });
            }

            i = next_pos;
        }

        None
    }

    /// Parse a version string into a `CrashgenVersion`, defaulting to `0.0.0` on parse failure.
    #[must_use]
    pub fn parse_or_default(version_str: &str) -> Self {
        Self::parse(version_str).unwrap_or_default()
    }

    /// Convert to a `(major, minor, patch)` tuple for Crashgen Expectation evaluation.
    #[must_use]
    pub const fn to_tuple(&self) -> (u32, u32, u32) {
        (self.major as u32, self.minor as u32, self.patch as u32)
    }

    /// Check version status using minimum floor versions plus optional exact-match exceptions.
    ///
    /// Exception versions are valid only on exact equality and are excluded from floor
    /// computation. Floor versions behave as minimum supported versions: any detected
    /// version at or above the lowest floor is acceptable.
    #[must_use]
    pub fn check_version_status_with_exceptions(
        &self,
        floors: &[Self],
        exceptions: &[Self],
    ) -> CrashgenVersionStatus {
        if exceptions.iter().any(|exception| self == exception) {
            return CrashgenVersionStatus::Valid;
        }

        if floors.is_empty() && exceptions.is_empty() {
            return CrashgenVersionStatus::NoSupportedVersion;
        }

        match floors.iter().min() {
            Some(floor) if self >= floor => CrashgenVersionStatus::Valid,
            _ => CrashgenVersionStatus::Outdated,
        }
    }
}

impl fmt::Display for CrashgenVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn consume_ascii_digits(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    end
}

#[cfg(test)]
#[path = "crashgen_tests.rs"]
mod tests;
