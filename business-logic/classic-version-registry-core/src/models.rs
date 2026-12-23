//! Data models for version registry.
//!
//! This module defines the core data structures used to represent game version
//! metadata, including version information, Address Library configuration,
//! Script Extender configuration, and Crashgen configuration.

use std::convert::Infallible;
use std::str::FromStr;

use classic_shared_core::GameId;

use crate::crashgen::{CrashgenVersion, CrashgenVersionStatus};
use crate::{GameVersion, VersionRegistryError};

/// Address Library file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AddressLibFormat {
    /// Binary format (.bin) - used by non-VR versions.
    #[default]
    Bin,
    /// CSV format (.csv) - used by VR versions.
    Csv,
}

impl FromStr for AddressLibFormat {
    type Err = Infallible;

    /// Parse format from string.
    ///
    /// # Arguments
    ///
    /// * `s` - Format string ("bin" or "csv")
    ///
    /// # Returns
    ///
    /// The parsed format, defaulting to `Bin` for unrecognized values.
    /// This implementation is infallible - it always succeeds.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_lowercase().as_str() {
            "csv" => Self::Csv,
            _ => Self::Bin,
        })
    }
}

/// Address Library configuration for a game version.
///
/// Contains the filename and download URL for the Address Library file
/// required by script extenders for this game version.
#[derive(Debug, Clone)]
pub struct AddressLibraryConfig {
    /// Filename of the Address Library file (e.g., "version-1-10-163-0.bin").
    pub filename: String,
    /// File format (bin or csv).
    pub format: AddressLibFormat,
    /// Nexus Mods download URL.
    pub nexus_url: String,
}

/// Script Extender (XSE) configuration for a game version.
///
/// Contains information about the script extender compatible with this
/// game version, including the version and loader executable.
#[derive(Debug, Clone)]
pub struct XseConfig {
    /// XSE acronym (e.g., "F4SE", "F4SEVR", "SKSE").
    pub acronym: String,
    /// Full display name (e.g., "Fallout 4 Script Extender (F4SE)").
    pub full_name: String,
    /// Compatible XSE version (e.g., "0.6.23").
    ///
    /// The expectation for the entry's own game version, and the fallback when
    /// `runtime_versions` is empty or the installed runtime is unknown.
    pub compatible_version: String,
    /// The XSE release built for each game runtime, as (runtime, XSE version)
    /// pairs sorted by runtime.
    ///
    /// Script extenders ship one release per game runtime, so an entry whose
    /// `compatible_range` spans several runtimes (Fallout 4 AE: 1.11.137,
    /// 1.11.159, …) lists each one here. Empty for single-runtime entries.
    /// See [`Self::expected_version_for`].
    pub runtime_versions: Vec<(GameVersion, String)>,
    /// Loader executable name (e.g., "f4se_loader.exe").
    pub loader: String,
    /// Expected number of script files (e.g., 29).
    pub file_count: u32,
    /// SHA-256 hashes for XSE script files, as (filename, hash) pairs.
    /// Used for validating that installed scripts match the expected version.
    pub script_hashes: Vec<(String, String)>,
}

impl XseConfig {
    /// Return the XSE version expected for the installed game `runtime`.
    ///
    /// Runtimes match on `major.minor.patch`; the build component is ignored, as
    /// XSE releases name runtimes by three components. Resolution:
    ///
    /// - a runtime listed in `runtime_versions` gets its own release;
    /// - with no `runtime_versions`, or when `runtime` is `None` because the game
    ///   executable's version could not be read, `compatible_version` applies;
    /// - a known runtime missing from a non-empty `runtime_versions` returns
    ///   `None`. The registry has no release recorded for it, and comparing
    ///   against another runtime's release would report a false mismatch.
    #[must_use]
    pub fn expected_version_for(&self, runtime: Option<&GameVersion>) -> Option<&str> {
        let Some(runtime) = runtime.filter(|_| !self.runtime_versions.is_empty()) else {
            return Some(&self.compatible_version);
        };
        self.runtime_versions
            .iter()
            .find(|(listed, _)| {
                (listed.major, listed.minor, listed.patch)
                    == (runtime.major, runtime.minor, runtime.patch)
            })
            .map(|(_, version)| version.as_str())
    }

    /// Attach per-runtime XSE releases; see [`Self::runtime_versions`].
    ///
    /// The pairs are sorted by runtime so lookups and diagnostics do not depend on
    /// YAML map ordering.
    #[must_use]
    pub(crate) fn with_runtime_versions(
        mut self,
        mut runtime_versions: Vec<(GameVersion, String)>,
    ) -> Self {
        runtime_versions.sort_by_key(|(runtime, _)| *runtime);
        self.runtime_versions = runtime_versions;
        self
    }
}

/// Version range for matching unknown versions.
///
/// Defines a range of versions that are considered compatible with
/// a specific version entry. Used for graceful matching when the
/// exact version is not in the registry.
#[derive(Debug, Clone)]
pub struct CompatibleRange {
    /// Minimum version (inclusive).
    pub min_version: GameVersion,
    /// Maximum version (inclusive).
    pub max_version: GameVersion,
}

impl CompatibleRange {
    /// Create from version strings.
    pub(crate) fn from_strings(min_str: &str, max_str: &str) -> Result<Self, VersionRegistryError> {
        let min_version = GameVersion::parse(min_str)?;
        let max_version = GameVersion::parse(max_str)?;
        if min_version > max_version {
            return Err(VersionRegistryError::InvalidConfig(format!(
                "Compatible range min ({min_version}) exceeds max ({max_version})"
            )));
        }
        Ok(Self {
            min_version,
            max_version,
        })
    }

    /// Check if a version falls within this range.
    ///
    /// # Arguments
    ///
    /// * `version` - The version to check
    ///
    /// # Returns
    ///
    /// `true` if the version is within the range (inclusive).
    #[must_use]
    pub fn contains(&self, version: &GameVersion) -> bool {
        version >= &self.min_version && version <= &self.max_version
    }
}

/// Crash generator configuration for a specific version.
///
/// Contains metadata about a crash generator (e.g., Buffout 4) including
/// its version, name, description, download URL, and optional compatible
/// game version range.
///
/// # Examples
///
/// ```rust
/// use classic_version_registry_core::{GameVersion, VersionRegistry};
///
/// let registry = VersionRegistry::embedded();
/// let og = registry.get_by_id("FO4_OG").unwrap();
/// let og_version = GameVersion::new(1, 10, 163, 0);
/// assert!(og.crashgen_versions.iter().any(|c| c.is_compatible_with(&og_version)));
/// ```
#[derive(Debug, Clone)]
pub struct CrashgenConfig {
    /// Version string of the crash generator (e.g., "1.28.6", "1.38.1").
    pub version: String,
    /// Display name (e.g., "Buffout 4", "Buffout 4 NG").
    pub name: String,
    /// Short identifier/acronym (e.g., "BO4", "BO4 NG").
    pub acronym: String,
    /// DLL filename (e.g., "buffout4.dll").
    pub dll_file: String,
    /// Description of this crash generator version.
    pub description: String,
    /// Nexus Mods or other download URL.
    pub download_url: String,
    /// Optional game version range this crash generator is compatible with.
    /// If `None`, the crash generator is valid for any game version in the parent `VersionInfo`.
    pub compatible_range: Option<CompatibleRange>,
    /// When `true`, this version is valid only on exact equality and is excluded from floor
    /// computation. Use for legacy builds that remain acceptable but must not lower the floor.
    pub exact_match: bool,
}

impl CrashgenConfig {
    /// Check if this crash generator is compatible with a game version.
    ///
    /// If no `compatible_range` is defined, returns `true` (compatible with any version).
    /// Otherwise, checks if the game version falls within the compatible range.
    ///
    /// # Arguments
    ///
    /// * `game_version` - The game version to check compatibility with
    ///
    /// # Returns
    ///
    /// `true` if compatible, `false` otherwise.
    #[must_use]
    pub fn is_compatible_with(&self, game_version: &GameVersion) -> bool {
        match &self.compatible_range {
            Some(range) => range.contains(game_version),
            None => true,
        }
    }
}

/// Complete version information for a game version.
///
/// Contains all metadata about a specific game version, including
/// version number, display name, Address Library configuration,
/// script extender configuration, crash generator versions, and matching settings.
///
/// # Examples
///
/// ```rust
/// use classic_version_registry_core::VersionRegistry;
///
/// // Access crash generator versions
/// let registry = VersionRegistry::embedded();
/// if let Some(og) = registry.get_by_id("FO4_OG") {
///     assert!(!og.crashgen_versions.is_empty());
/// }
/// ```
#[derive(Debug, Clone)]
pub struct VersionInfo {
    /// Unique identifier (e.g., "FO4_OG", "FO4_NG", "FO4_VR").
    pub id: String,
    /// Game identifier (e.g., "Fallout4", "SkyrimSE").
    pub game: String,
    /// Whether this is a VR version.
    pub is_vr: bool,
    /// The game version.
    pub version: GameVersion,
    /// Human-readable display name (e.g., "Fallout 4 Original").
    pub display_name: String,
    /// Short name for quick reference (e.g., "OG", "NG", "VR").
    pub short_name: String,
    /// Description of this version.
    pub description: String,
    /// My Documents subfolder name (e.g., "Fallout4", "Fallout4VR").
    pub docs_name: String,
    /// Steam application ID (e.g., 377160, 611660).
    pub steam_id: u32,
    /// Address Library configuration, if applicable.
    pub address_library: Option<AddressLibraryConfig>,
    /// Script Extender configuration, if applicable.
    pub xse: Option<XseConfig>,
    /// Compatible version range for matching.
    pub compatible_range: Option<CompatibleRange>,
    /// Priority for matching (higher = preferred).
    pub priority: i32,
    /// Whether this version is deprecated.
    pub deprecated: bool,
    /// SHA-256 hash of the game executable for this version.
    /// Used for validating game executable integrity.
    pub exe_hash: Option<String>,
    /// Crash generator versions compatible with this game version.
    ///
    /// Each `CrashgenConfig` contains version, name, description, download_url,
    /// and optional compatible_range. For example, FO4_OG supports both
    /// Buffout 4 (1.28.6), Buffout 4 NG (1.38.1), and Addictol (1.3.0),
    /// while FO4_NG supports Buffout 4 NG (1.38.1) and Addictol (1.3.0).
    /// An empty Vec means no crash
    /// generator is configured yet.
    pub crashgen_versions: Vec<CrashgenConfig>,
}

impl VersionInfo {
    /// Derive the expected executable filename (`<docs_name>.exe`) from this
    /// version entry's trimmed `docs_name`, or `None` when `docs_name` is blank.
    #[must_use]
    pub fn executable_name(&self) -> Option<String> {
        let docs_name = self.docs_name.trim();
        (!docs_name.is_empty()).then(|| format!("{docs_name}.exe"))
    }

    /// Resolve the canonical [`GameId`] represented by this version entry.
    ///
    /// Maps Fallout 4 VR rows (including rows stored under `game: Fallout4`
    /// with `is_vr: true`, `docs_name: "Fallout4VR"`, or `id: "FO4_VR"`) to
    /// [`GameId::Fallout4VR`], flat Fallout 4 rows to [`GameId::Fallout4`],
    /// and returns `None` for unrecognized or blank game identifiers.
    #[must_use]
    pub fn game_id(&self) -> Option<GameId> {
        let normalized_game = normalize_registry_key(&self.game);
        match normalized_game.as_str() {
            "fallout4vr" => Some(GameId::Fallout4VR),
            "fallout4" => {
                if self.is_vr
                    || normalize_registry_key(&self.docs_name) == "fallout4vr"
                    || self.id.trim().eq_ignore_ascii_case("FO4_VR")
                {
                    Some(GameId::Fallout4VR)
                } else {
                    Some(GameId::Fallout4)
                }
            }
            "skyrim" => Some(GameId::Skyrim),
            "starfield" => Some(GameId::Starfield),
            _ => None,
        }
    }

    /// Check if a detected version is compatible with this version.
    ///
    /// Uses the compatible_range if defined, otherwise requires exact match.
    #[must_use]
    pub fn is_compatible_with(&self, detected: &GameVersion) -> bool {
        if let Some(range) = &self.compatible_range {
            range.contains(detected)
        } else {
            &self.version == detected
        }
    }

    /// Infer the Crashgen product name from a Crash Log header version string.
    ///
    /// Checks each configured Crashgen's `name` and `acronym` case-insensitively
    /// against `crashgen_version_str`, returning the matching config's `name`.
    fn infer_crashgen_name(&self, crashgen_version_str: &str) -> Option<&str> {
        let normalized_header = crashgen_version_str.to_ascii_lowercase();
        self.crashgen_versions
            .iter()
            .find(|config| {
                crashgen_label_matches_header(&config.name, &normalized_header)
                    || crashgen_label_matches_header(&config.acronym, &normalized_header)
            })
            .map(|config| config.name.as_str())
    }

    /// Return the Crashgen configs matching `crashgen_name` by display name or acronym.
    ///
    /// Falls back to all configured Crashgens on this `VersionInfo` when `crashgen_name`
    /// is blank or matches no specific entry.
    fn crashgen_configs_for_name(&self, crashgen_name: &str) -> Vec<&CrashgenConfig> {
        let crashgen_name = crashgen_name.trim();
        if crashgen_name.is_empty() {
            return self.crashgen_versions.iter().collect();
        }

        let matching: Vec<&CrashgenConfig> = self
            .crashgen_versions
            .iter()
            .filter(|config| {
                config.name.eq_ignore_ascii_case(crashgen_name)
                    || (!config.acronym.is_empty()
                        && config.acronym.eq_ignore_ascii_case(crashgen_name))
            })
            .collect();

        if matching.is_empty() {
            self.crashgen_versions.iter().collect()
        } else {
            matching
        }
    }

    /// Partition matching Crashgen configs into `(floors, exact_match_exceptions)`.
    ///
    /// When `crashgen_name` is `Some` and non-blank, narrows configs to the matching product;
    /// otherwise considers all configured Crashgens.
    fn partition_crashgen_versions(
        &self,
        crashgen_name: Option<&str>,
    ) -> (Vec<CrashgenVersion>, Vec<CrashgenVersion>) {
        let configs = match crashgen_name.and_then(trimmed_non_empty) {
            Some(name) => self.crashgen_configs_for_name(name),
            None => self.crashgen_versions.iter().collect(),
        };

        let mut floors = Vec::new();
        let mut exceptions = Vec::new();

        for config in configs {
            if let Some(parsed) = CrashgenVersion::parse(&config.version) {
                if config.exact_match {
                    exceptions.push(parsed);
                } else {
                    floors.push(parsed);
                }
            }
        }

        (floors, exceptions)
    }

    /// Evaluate a Crashgen header version string against this `VersionInfo`'s floors and
    /// `exact_match` exceptions.
    ///
    /// Product-name resolution prefers an explicit non-blank `crashgen_name`, then
    /// header-based Crashgen product inference, then an explicit non-blank
    /// `fallback_crashgen_name`.
    #[must_use]
    pub fn check_crashgen_version(
        &self,
        crashgen_version_str: &str,
        crashgen_name: Option<&str>,
        fallback_crashgen_name: Option<&str>,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = CrashgenVersion::parse_or_default(crashgen_version_str);
        let effective_name = crashgen_name
            .and_then(trimmed_non_empty)
            .or_else(|| self.infer_crashgen_name(crashgen_version_str))
            .or_else(|| fallback_crashgen_name.and_then(trimmed_non_empty));

        let (floors, exceptions) = self.partition_crashgen_versions(effective_name);
        let status = current.check_version_status_with_exceptions(&floors, &exceptions);
        (current, status)
    }
}

pub(crate) fn normalize_registry_key(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn trimmed_non_empty(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn crashgen_label_matches_header(label: &str, normalized_header: &str) -> bool {
    let label = label.trim();
    !label.is_empty() && normalized_header.contains(&label.to_ascii_lowercase())
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
