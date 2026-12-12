//! Build-time `CLASSIC_Info.version` parser shared by `build.rs` and unit tests.

/// Parsed numeric SemVer triple (`MAJOR.MINOR.PATCH`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedSemver {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ParsedSemver {
    /// Encodes `MAJOR.MINOR.PATCH.0` into Win32's packed 64-bit `VS_FIXEDFILEINFO` format.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn to_win32_version_u64(self) -> u64 {
        let major = u64::from(u16::try_from(self.major).unwrap_or(u16::MAX));
        let minor = u64::from(u16::try_from(self.minor).unwrap_or(u16::MAX));
        let patch = u64::from(u16::try_from(self.patch).unwrap_or(u16::MAX));
        (major << 48) | (minor << 32) | (patch << 16)
    }
}

/// Extract the value of `CLASSIC_Info.version` from a `CLASSIC Main.yaml` text body.
///
/// Returns `Ok((bare_version, parsed))` (without any leading `v`/`V`) on success, or
/// `Err(reason)` on a structural mismatch.
///
/// Deliberately minimal: this is build-time scaffolding, not a YAML parser.
/// The accepted shape is `CLASSIC_Info.version: v?MAJOR.MINOR.PATCH`, matching
/// the schema-2.0 contract enforced at runtime by
/// `classic_config_core::shippable::main_version::validate_release_semver_shape`.
pub fn extract_classic_info_version(yaml_text: &str) -> Result<(String, ParsedSemver), String> {
    let mut in_section = false;
    for line in yaml_text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            let header = trimmed
                .split_once('#')
                .map(|(h, _)| h)
                .unwrap_or(trimmed)
                .trim_end();
            in_section = header == "CLASSIC_Info:";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some(value) = trimmed.strip_prefix("version:") else {
            continue;
        };
        let value = value
            .split_once('#')
            .map(|(v, _)| v)
            .unwrap_or(value)
            .trim();
        if value.is_empty() {
            return Err("`CLASSIC_Info.version` is empty".into());
        }
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        let bare = value
            .strip_prefix('v')
            .or_else(|| value.strip_prefix('V'))
            .unwrap_or(value);
        let parts: Vec<&str> = bare.split('.').collect();
        if parts.len() != 3 {
            return Err(format!(
                "`CLASSIC_Info.version: {value}` is not MAJOR.MINOR.PATCH \
                 (got {} dot-separated components)",
                parts.len()
            ));
        }
        let mut parsed = [0u32; 3];
        for (idx, part) in parts.iter().enumerate() {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "`CLASSIC_Info.version: {value}` contains a non-digit \
                     component `{part}`; prerelease suffixes and build \
                     metadata are not allowed under the schema-2.0 contract"
                ));
            }
            if part.len() > 1 && part.starts_with('0') {
                return Err(format!(
                    "`CLASSIC_Info.version: {value}` component `{part}` has \
                     a leading zero; strict SemVer numeric identifiers must \
                     not include leading zeros"
                ));
            }
            parsed[idx] = part.parse::<u32>().map_err(|_| {
                format!(
                    "`CLASSIC_Info.version: {value}` component `{part}` does \
                     not fit in a 32-bit version number"
                )
            })?;
        }
        return Ok((
            bare.to_string(),
            ParsedSemver {
                major: parsed[0],
                minor: parsed[1],
                patch: parsed[2],
            },
        ));
    }
    Err(
        "could not find `CLASSIC_Info.version` (no `CLASSIC_Info:` section, \
         or no `version:` key inside it)"
            .into(),
    )
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
