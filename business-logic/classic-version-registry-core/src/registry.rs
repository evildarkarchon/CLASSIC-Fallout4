//! Immutable Version Registry snapshot backed by parsed Main YAML Data or compile-time defaults.
//!
//! [`VersionRegistry::from_parsed_yaml`] validates and constructs a registry snapshot from an
//! already-parsed `CLASSIC Main.yaml` document. Compile-time embedded defaults are exposed
//! explicitly via [`VersionRegistry::embedded`] and [`VersionRegistry::embedded_arc`] for
//! callers without an Installation Root or as a fail-soft fallback.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use classic_shared_core::GameId;
use classic_shared_core::yaml::YamlOperations;

use crate::crashgen::{CrashgenVersion, CrashgenVersionStatus};
use crate::matching::{MatchResult, VersionMatcher};
use crate::models::{
    AddressLibraryConfig, CompatibleRange, CrashgenConfig, LogLevel, UnknownVersionHandling,
    UnknownVersionStrategy, VersionInfo, XseConfig,
};
use crate::{GameVersion, VersionRegistryError};

const EMBEDDED_CLASSIC_MAIN_YAML: &str =
    include_str!("../../../CLASSIC Data/databases/CLASSIC Main.yaml");

/// Compile-time embedded Version Registry snapshot backing [`VersionRegistry::embedded`] and
/// [`VersionRegistry::embedded_arc`].
static EMBEDDED_VERSION_REGISTRY: OnceLock<Arc<VersionRegistry>> = OnceLock::new();

/// Borrowed inputs for evaluating a detected Crashgen version header against a
/// [`VersionRegistry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashgenVersionQuery<'a> {
    /// Game or root name (normalized via [`VersionRegistry::normalize_game_key`]).
    pub game: &'a str,
    /// Whether VR mode is active (in addition to any VR signal in `game`).
    pub is_vr: bool,
    /// Detected game runtime version from the Crash Log header, if available.
    pub detected_game_version: Option<&'a GameVersion>,
    /// Raw Crashgen version string or header line (e.g., `"Buffout 4 v1.28.6"`).
    pub crashgen_version: &'a str,
    /// Explicit Crashgen product name or acronym (highest precedence), if known.
    pub crashgen_name: Option<&'a str>,
    /// Fallback Crashgen product name when neither `crashgen_name` nor header inference matches.
    pub fallback_crashgen_name: Option<&'a str>,
}

/// Thread-safe immutable version registry for game version metadata.
///
/// A `VersionRegistry` holds parsed `Version_Registry` metadata from Main YAML Data,
/// or the compile-time embedded defaults exposed by [`VersionRegistry::embedded`] and
/// [`VersionRegistry::embedded_arc`].
///
/// # Usage
///
/// ```rust
/// use classic_version_registry_core::VersionRegistry;
///
/// let registry = VersionRegistry::embedded();
/// if let Some(og) = registry.get_by_id("FO4_OG") {
///     assert_eq!(og.short_name, "OG");
/// }
/// ```
#[derive(Debug)]
pub struct VersionRegistry {
    /// Version info indexed by ID.
    versions: HashMap<String, VersionInfo>,
    /// Version info indexed by version string.
    by_version: HashMap<String, VersionInfo>,
    /// Configuration for handling unknown versions.
    unknown_handling: UnknownVersionHandling,
}

impl VersionRegistry {
    /// Return a shared reference to the compile-time embedded `VersionRegistry` defaults.
    ///
    /// Parses the checked-in `CLASSIC Main.yaml` once and never reads from disk or the
    /// current working directory.
    #[must_use]
    pub fn embedded() -> &'static Self {
        Arc::as_ref(Self::embedded_cell())
    }

    /// Return a cheap `Arc` clone of the compile-time embedded `VersionRegistry` defaults.
    ///
    /// Shares the same backing allocation as [`VersionRegistry::embedded`].
    #[must_use]
    pub fn embedded_arc() -> Arc<Self> {
        Arc::clone(Self::embedded_cell())
    }

    fn embedded_cell() -> &'static Arc<Self> {
        EMBEDDED_VERSION_REGISTRY.get_or_init(|| {
            let yaml = YamlOperations::new()
                .parse_yaml(EMBEDDED_CLASSIC_MAIN_YAML)
                .expect("embedded CLASSIC Main.yaml must parse");
            let registry = Self::parse_from_yaml(&yaml, false)
                .expect("embedded CLASSIC Main.yaml Version_Registry must be valid")
                .expect("embedded CLASSIC Main.yaml must define Version_Registry");
            Arc::new(registry)
        })
    }

    /// Parse and strictly validate a `VersionRegistry` from an already-parsed Main YAML document.
    ///
    /// Returns `Ok(None)` when the top-level `Version_Registry` key is absent. When present,
    /// validates the section strictly:
    /// - `Version_Registry` must be a mapping;
    /// - `versions` must be a non-empty sequence of mappings with unique non-empty `id`s and
    ///   valid `version` strings;
    /// - any present `compatible_range` (on a version or Crashgen entry) must be a mapping with
    ///   valid `min`/`max` bounds satisfying `min <= max`;
    /// - any present `crashgen_versions` must be a sequence of non-empty strings or mappings with
    ///   a non-empty `version` string;
    /// - any present `unknown_version_handling` must be a mapping (omitting it falls back to
    ///   [`VersionRegistry::embedded`]'s handling).
    ///
    /// `xse.runtime_versions` remains lenient/additive, and unknown extra keys are ignored for
    /// forward compatibility.
    pub fn from_parsed_yaml(yaml: &yaml_rust2::Yaml) -> Result<Option<Self>, VersionRegistryError> {
        Self::parse_from_yaml(yaml, true)
    }

    fn parse_from_yaml(
        yaml: &yaml_rust2::Yaml,
        use_embedded_unknown_fallback: bool,
    ) -> Result<Option<Self>, VersionRegistryError> {
        let yaml_rust2::Yaml::Hash(root_map) = yaml else {
            return Ok(None);
        };

        let Some(registry_yaml) = yaml_map_get(root_map, "Version_Registry") else {
            return Ok(None);
        };

        let yaml_rust2::Yaml::Hash(registry_map) = registry_yaml else {
            return Err(VersionRegistryError::InvalidConfig(
                "Version_Registry must be a mapping".to_string(),
            ));
        };

        let versions_yaml = yaml_map_get(registry_map, "versions").ok_or_else(|| {
            VersionRegistryError::InvalidConfig("Version_Registry.versions is missing".to_string())
        })?;

        let yaml_rust2::Yaml::Array(versions_array) = versions_yaml else {
            return Err(VersionRegistryError::InvalidConfig(
                "Version_Registry.versions must be a sequence".to_string(),
            ));
        };

        if versions_array.is_empty() {
            return Err(VersionRegistryError::InvalidConfig(
                "Version_Registry.versions must not be empty".to_string(),
            ));
        }

        let mut versions = HashMap::new();
        let mut by_version = HashMap::new();

        for (index, v_yaml) in versions_array.iter().enumerate() {
            let version_info = Self::parse_version_yaml(v_yaml, index)?;
            if versions.contains_key(&version_info.id) {
                return Err(VersionRegistryError::InvalidConfig(format!(
                    "Duplicate version id '{}' in Version_Registry.versions",
                    version_info.id
                )));
            }
            by_version.insert(version_info.version_string(), version_info.clone());
            versions.insert(version_info.id.clone(), version_info);
        }

        let unknown_handling =
            if let Some(handling_yaml) = yaml_map_get(registry_map, "unknown_version_handling") {
                if !matches!(handling_yaml, yaml_rust2::Yaml::Hash(_)) {
                    return Err(VersionRegistryError::InvalidConfig(
                        "Version_Registry.unknown_version_handling must be a mapping".to_string(),
                    ));
                }
                Self::parse_unknown_handling_yaml(handling_yaml)
            } else if use_embedded_unknown_fallback {
                Self::embedded().unknown_handling.clone()
            } else {
                return Err(VersionRegistryError::InvalidConfig(
                    "Version_Registry.unknown_version_handling is missing".to_string(),
                ));
            };

        Ok(Some(Self {
            versions,
            by_version,
            unknown_handling,
        }))
    }

    /// Parse and strictly validate a single version entry from YAML.
    fn parse_version_yaml(
        yaml: &yaml_rust2::Yaml,
        index: usize,
    ) -> Result<VersionInfo, VersionRegistryError> {
        let yaml_rust2::Yaml::Hash(entry_map) = yaml else {
            return Err(VersionRegistryError::InvalidConfig(format!(
                "Version_Registry.versions[{index}] must be a mapping"
            )));
        };

        let yaml_ops = YamlOperations::new();

        let id = yaml_map_get(entry_map, "id")
            .and_then(yaml_rust2::Yaml::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                VersionRegistryError::InvalidConfig(format!(
                    "Version_Registry.versions[{index}] missing non-empty 'id' field"
                ))
            })?;

        let version_str = yaml_map_get(entry_map, "version")
            .and_then(yaml_rust2::Yaml::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                VersionRegistryError::InvalidConfig(format!(
                    "Version entry '{id}' missing non-empty 'version' field"
                ))
            })?;
        let version = GameVersion::parse(version_str)?;

        // Parse address library config
        let address_library = yaml_ops
            .get_setting(yaml, "address_library")
            .map(|al_yaml| {
                AddressLibraryConfig::new(
                    yaml_ops.get_string_value(&al_yaml, "filename", ""),
                    yaml_ops
                        .get_string_value(&al_yaml, "format", "bin")
                        .parse()
                        .unwrap_or_default(),
                    yaml_ops.get_string_value(&al_yaml, "nexus_url", ""),
                )
            });

        // Parse XSE config
        let xse = yaml_ops.get_setting(yaml, "xse").map(|xse_yaml| {
            let acronym = yaml_ops.get_string_value(&xse_yaml, "acronym", "");
            let compatible_version = yaml_ops.get_string_value(&xse_yaml, "compatible_version", "");
            let loader = yaml_ops.get_string_value(&xse_yaml, "loader", "");

            // Parse script_hashes as a map of filename -> hash
            let script_hashes: Vec<(String, String)> = yaml_ops
                .get_hashmap_value(&xse_yaml, "script_hashes")
                .into_iter()
                .filter(|(_, v)| !v.is_empty())
                .collect();

            let full_name = yaml_ops.get_string_value(&xse_yaml, "full_name", "");
            let file_count = yaml_ops
                .get_setting(&xse_yaml, "file_count")
                .and_then(|v| v.as_i64())
                .map(|v| v as u32)
                .unwrap_or(0);

            // Parse runtime_versions as a map of game runtime -> XSE release.
            // Like the other XSE fields this is lenient: an unparseable runtime or
            // an empty release is dropped rather than failing the whole entry.
            let runtime_versions: Vec<(GameVersion, String)> = yaml_ops
                .get_hashmap_value(&xse_yaml, "runtime_versions")
                .into_iter()
                .filter(|(_, xse_version)| !xse_version.trim().is_empty())
                .filter_map(|(runtime, xse_version)| {
                    GameVersion::parse(&runtime)
                        .ok()
                        .map(|runtime| (runtime, xse_version.trim().to_string()))
                })
                .collect();

            XseConfig::with_script_hashes(
                acronym,
                full_name,
                compatible_version,
                loader,
                file_count,
                script_hashes,
            )
            .with_runtime_versions(runtime_versions)
        });

        // Strictly parse compatible_range when present.
        let compatible_range = match yaml_map_get(entry_map, "compatible_range") {
            Some(cr_yaml) => Some(Self::parse_compatible_range_yaml(
                cr_yaml,
                &format!("version entry '{id}'"),
            )?),
            None => None,
        };

        // Parse priority (with default of 100)
        let priority = yaml_ops
            .get_setting(yaml, "priority")
            .and_then(|p| p.as_i64())
            .map(|p| p as i32)
            .unwrap_or(100);

        // Parse is_vr boolean
        let is_vr = yaml_ops
            .get_setting(yaml, "is_vr")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        // Parse deprecated boolean
        let deprecated = yaml_ops
            .get_setting(yaml, "deprecated")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        // Parse exe_hash (nullable/optional)
        let exe_hash = yaml_ops
            .get_setting(yaml, "exe_hash")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.is_empty());

        // Strictly parse crashgen_versions when present.
        let crashgen_versions = Self::parse_crashgen_versions_yaml(entry_map, &id, &yaml_ops)?;

        Ok(VersionInfo {
            id,
            game: yaml_ops.get_string_value(yaml, "game", "Fallout4"),
            is_vr,
            version,
            display_name: yaml_ops.get_string_value(yaml, "display_name", ""),
            short_name: yaml_ops.get_string_value(yaml, "short_name", ""),
            description: yaml_ops.get_string_value(yaml, "description", ""),
            docs_name: yaml_ops.get_string_value(yaml, "docs_name", ""),
            steam_id: yaml_ops
                .get_setting(yaml, "steam_id")
                .and_then(|v| v.as_i64())
                .map(|v| v as u32)
                .unwrap_or(0),
            address_library,
            xse,
            compatible_range,
            priority,
            deprecated,
            exe_hash,
            crashgen_versions,
        })
    }

    fn parse_compatible_range_yaml(
        cr_yaml: &yaml_rust2::Yaml,
        context: &str,
    ) -> Result<CompatibleRange, VersionRegistryError> {
        let yaml_rust2::Yaml::Hash(range_map) = cr_yaml else {
            return Err(VersionRegistryError::InvalidConfig(format!(
                "compatible_range on {context} must be a mapping"
            )));
        };

        let min_str = yaml_map_get(range_map, "min")
            .and_then(yaml_rust2::Yaml::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                VersionRegistryError::InvalidConfig(format!(
                    "compatible_range on {context} missing non-empty 'min' string"
                ))
            })?;

        let max_str = yaml_map_get(range_map, "max")
            .and_then(yaml_rust2::Yaml::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                VersionRegistryError::InvalidConfig(format!(
                    "compatible_range on {context} missing non-empty 'max' string"
                ))
            })?;

        CompatibleRange::from_strings(min_str, max_str)
    }

    /// Parse `crashgen_versions` strictly from a version entry mapping.
    ///
    /// Supports two formats:
    /// 1. Simple non-empty string list: `["1.28.6", "1.38.1"]`
    /// 2. Structured mapping list: `[{ version: "1.28.6", name: "Buffout 4", ... }]`
    fn parse_crashgen_versions_yaml(
        entry_map: &yaml_rust2::yaml::Hash,
        version_id: &str,
        yaml_ops: &YamlOperations,
    ) -> Result<Vec<CrashgenConfig>, VersionRegistryError> {
        let Some(crashgen_yaml) = yaml_map_get(entry_map, "crashgen_versions") else {
            return Ok(Vec::new());
        };

        let yaml_rust2::Yaml::Array(array) = crashgen_yaml else {
            return Err(VersionRegistryError::InvalidConfig(format!(
                "crashgen_versions on version entry '{version_id}' must be a sequence"
            )));
        };

        let mut configs = Vec::with_capacity(array.len());
        for (index, item) in array.iter().enumerate() {
            configs.push(Self::parse_single_crashgen_yaml(
                item, version_id, index, yaml_ops,
            )?);
        }
        Ok(configs)
    }

    /// Parse a single crashgen entry (either non-empty string or structured mapping).
    fn parse_single_crashgen_yaml(
        yaml: &yaml_rust2::Yaml,
        version_id: &str,
        index: usize,
        yaml_ops: &YamlOperations,
    ) -> Result<CrashgenConfig, VersionRegistryError> {
        match yaml {
            yaml_rust2::Yaml::String(version) => {
                let trimmed = version.trim();
                if trimmed.is_empty() {
                    return Err(VersionRegistryError::InvalidConfig(format!(
                        "crashgen_versions[{index}] on version entry '{version_id}' must be a non-empty string"
                    )));
                }
                Ok(CrashgenConfig::from_version_string(trimmed.to_string()))
            }
            yaml_rust2::Yaml::Hash(item_map) => {
                let version = yaml_map_get(item_map, "version")
                    .and_then(yaml_rust2::Yaml::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| {
                        VersionRegistryError::InvalidConfig(format!(
                            "crashgen_versions[{index}] on version entry '{version_id}' missing non-empty 'version' string"
                        ))
                    })?;

                let name = yaml_ops.get_string_value(yaml, "name", "");
                let acronym = yaml_ops.get_string_value(yaml, "acronym", "");
                let dll_file = yaml_ops.get_string_value(yaml, "dll_file", "");
                let description = yaml_ops.get_string_value(yaml, "description", "");
                let download_url = yaml_ops.get_string_value(yaml, "download_url", "");
                let exact_match = yaml_ops
                    .get_setting(yaml, "exact_match")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                let compatible_range = match yaml_map_get(item_map, "compatible_range") {
                    Some(cr_yaml) => Some(Self::parse_compatible_range_yaml(
                        cr_yaml,
                        &format!("crashgen_versions[{index}] of version entry '{version_id}'"),
                    )?),
                    None => None,
                };

                Ok(CrashgenConfig {
                    version,
                    name,
                    acronym,
                    dll_file,
                    description,
                    download_url,
                    compatible_range,
                    exact_match,
                })
            }
            _ => Err(VersionRegistryError::InvalidConfig(format!(
                "crashgen_versions[{index}] on version entry '{version_id}' must be a string or mapping"
            ))),
        }
    }

    /// Parse unknown version handling from YAML.
    fn parse_unknown_handling_yaml(yaml: &yaml_rust2::Yaml) -> UnknownVersionHandling {
        let yaml_ops = YamlOperations::new();

        let strategy: UnknownVersionStrategy = yaml_ops
            .get_string_value(yaml, "strategy", "nearest_match")
            .parse()
            .unwrap_or_default();

        let log_level: LogLevel = yaml_ops
            .get_string_value(yaml, "log_level", "warning")
            .parse()
            .unwrap_or_default();

        // Parse defaults hashmap
        let defaults_map = yaml_ops.get_hashmap_value(yaml, "defaults");

        UnknownVersionHandling::new(strategy, defaults_map, log_level)
    }

    // === Public Lookup API ===

    /// Get version info by ID.
    ///
    /// # Arguments
    ///
    /// * `id` - The version ID (e.g., "FO4_OG", "FO4_NG", "FO4_VR")
    ///
    /// # Returns
    ///
    /// The `VersionInfo` for the specified ID, or `None` if not found.
    #[must_use]
    pub fn get_by_id(&self, id: &str) -> Option<&VersionInfo> {
        self.versions.get(id)
    }

    /// Get version info by exact version match.
    ///
    /// # Arguments
    ///
    /// * `version` - The exact game version to look up
    ///
    /// # Returns
    ///
    /// The `VersionInfo` for the specified version, or `None` if not found.
    #[must_use]
    pub fn get_by_version(&self, version: &GameVersion) -> Option<&VersionInfo> {
        self.by_version.get(&version.to_string())
    }

    /// Get version info by short name.
    ///
    /// # Arguments
    ///
    /// * `short_name` - The short name (e.g., "OG", "NG", "VR")
    ///
    /// # Returns
    ///
    /// The `VersionInfo` for the specified short name, or `None` if not found.
    #[must_use]
    pub fn get_by_short_name(&self, short_name: &str) -> Option<&VersionInfo> {
        self.versions.values().find(|v| v.short_name == short_name)
    }

    // === Public Filtering API ===

    /// Get all registered versions.
    ///
    /// Returns versions sorted by priority (descending).
    #[must_use]
    pub fn get_all(&self) -> Vec<&VersionInfo> {
        let mut versions: Vec<_> = self.versions.values().collect();
        versions.sort_by_key(|version| std::cmp::Reverse(version.priority));
        versions
    }

    /// Get all versions for a specific game.
    ///
    /// # Arguments
    ///
    /// * `game` - Game identifier (e.g., "Fallout4")
    /// * `is_vr` - Optional VR filter. If `None`, returns all versions for the game.
    ///
    /// # Returns
    ///
    /// List of matching versions, sorted by priority (descending).
    #[must_use]
    pub fn get_all_for_game(&self, game: &str, is_vr: Option<bool>) -> Vec<&VersionInfo> {
        let mut versions: Vec<_> = self
            .versions
            .values()
            .filter(|v| v.game == game && is_vr.is_none_or(|vr| v.is_vr == vr))
            .collect();
        versions.sort_by_key(|version| std::cmp::Reverse(version.priority));
        versions
    }

    // === Public Matching API ===

    /// Match a detected version to the registry.
    ///
    /// Uses intelligent matching with fallback:
    /// 1. Exact match
    /// 2. Compatible range match
    /// 3. Nearest match (same major version)
    /// 4. Default fallback
    ///
    /// # Arguments
    ///
    /// * `detected` - The detected game version
    /// * `game` - Game identifier
    /// * `is_vr` - Whether VR mode is active
    ///
    /// # Returns
    ///
    /// A `MatchResult` with the matched version and confidence level.
    #[must_use]
    pub fn match_version(&self, detected: &GameVersion, game: &str, is_vr: bool) -> MatchResult {
        let matcher = VersionMatcher::new(self);
        matcher.match_version(detected, game, is_vr)
    }

    // === Crashgen API ===

    /// Get all crash generator configurations for a version ID.
    ///
    /// # Arguments
    ///
    /// * `id` - The version ID (e.g., "FO4_OG", "FO4_NG")
    ///
    /// # Returns
    ///
    /// A vector of references to `CrashgenConfig` objects, or an empty vector if
    /// the version ID is not found.
    ///
    /// # Example
    ///
    /// ```rust
    /// use classic_version_registry_core::VersionRegistry;
    ///
    /// let registry = VersionRegistry::embedded();
    /// let configs = registry.get_crashgen_versions("FO4_OG");
    /// assert!(!configs.is_empty());
    /// ```
    #[must_use]
    pub fn get_crashgen_versions(&self, id: &str) -> Vec<&CrashgenConfig> {
        self.versions
            .get(id)
            .map(|v| v.crashgen_versions.iter().collect())
            .unwrap_or_default()
    }

    /// Get floor-eligible crash generator versions as simple version strings for a version ID.
    ///
    /// # Arguments
    ///
    /// * `id` - The version ID (e.g., "FO4_OG", "FO4_NG")
    ///
    /// # Returns
    ///
    /// A vector of non-exact-match version strings, or an empty vector if the version ID is not
    /// found.
    ///
    /// # Example
    ///
    /// ```rust
    /// use classic_version_registry_core::VersionRegistry;
    ///
    /// let registry = VersionRegistry::embedded();
    /// let versions = registry.get_crashgen_version_strings("FO4_OG");
    /// assert!(!versions.is_empty());
    /// ```
    #[must_use]
    pub fn get_crashgen_version_strings(&self, id: &str) -> Vec<&str> {
        self.versions
            .get(id)
            .map(|v| v.get_crashgen_version_strings())
            .unwrap_or_default()
    }

    /// Get a specific crash generator configuration by version ID and crashgen version.
    ///
    /// # Arguments
    ///
    /// * `id` - The version ID (e.g., "FO4_OG", "FO4_NG")
    /// * `crashgen_version` - The crash generator version string (e.g., "1.28.6")
    ///
    /// # Returns
    ///
    /// The `CrashgenConfig` with the matching version, or `None` if not found.
    ///
    /// # Example
    ///
    /// ```rust
    /// use classic_version_registry_core::VersionRegistry;
    ///
    /// let registry = VersionRegistry::embedded();
    /// assert!(registry.get_crashgen_for_version("FO4_OG", "1.28.6").is_some());
    /// ```
    #[must_use]
    pub fn get_crashgen_for_version(
        &self,
        id: &str,
        crashgen_version: &str,
    ) -> Option<&CrashgenConfig> {
        self.versions
            .get(id)
            .and_then(|v| v.get_crashgen_for_version(crashgen_version))
    }

    /// Get the unknown version handling configuration.
    #[must_use]
    pub fn unknown_version_handling(&self) -> &UnknownVersionHandling {
        &self.unknown_handling
    }

    // === Canonical Normalization & High-Level Resolution API ===

    /// Normalize a game or root name into `(canonical_game_key, is_vr)`.
    ///
    /// Maps `"Fallout4VR"` / `"Fallout 4 VR"` to `("Fallout4", true)`, `"Fallout4"` /
    /// `"Fallout 4"` to `("Fallout4", false)`, and trims any other identifier with `is_vr = false`.
    #[must_use]
    pub fn normalize_game_key(game: &str) -> (&str, bool) {
        let trimmed = game.trim();
        let normalized = normalize_registry_key(trimmed);
        match normalized.as_str() {
            "fallout4vr" => ("Fallout4", true),
            "fallout4" => ("Fallout4", false),
            _ => (trimmed, false),
        }
    }

    /// Normalize a [`GameId`] into `(canonical_game_key, is_vr)`.
    ///
    /// Maps [`GameId::Fallout4VR`] to `("Fallout4", true)` so VR shares the Fallout 4
    /// registry namespace with VR mode enabled.
    #[must_use]
    pub const fn normalize_game_id(game_id: GameId) -> (&'static str, bool) {
        match game_id {
            GameId::Fallout4 => ("Fallout4", false),
            GameId::Fallout4VR => ("Fallout4", true),
            GameId::Skyrim => ("Skyrim", false),
            GameId::Starfield => ("Starfield", false),
        }
    }

    /// Resolve a `VersionInfo` entry for a `(game_or_root, selected_game_version)` pair.
    ///
    /// Normalization and precedence rules:
    /// - `"Fallout4VR"` (and `"Fallout 4 VR"`) normalizes to `"Fallout4"` with VR mode on
    ///   when `selected_game_version` is `"auto"`, empty, or `"VR"`.
    /// - An explicit non-VR selection such as `"Original"` / `"OG"`, `"NextGen"` / `"NG"`, or
    ///   `"AnniversaryEdition"` / `"AE"` overrides VR mode (for example,
    ///   `("Fallout4VR", "Original")` resolves to `FO4_OG`).
    /// - Custom entry `short_name` / `id` values and exact/compatible `GameVersion` strings
    ///   (such as `"1.10.163"` or `"1.2.72"`) are also resolved against this registry.
    /// - Automatic (`"auto"` or blank) selections check `unknown_version_handling.defaults`
    ///   first and fall back to the highest-priority entry matching the game and VR mode.
    /// - Returns `None` for empty/unsupported games or unrecognized explicit selections.
    #[must_use]
    pub fn resolve_version_info(
        &self,
        main_root_name: &str,
        selected_game_version: &str,
    ) -> Option<&VersionInfo> {
        let root_trimmed = main_root_name.trim();
        if root_trimmed.is_empty() {
            return None;
        }

        let (canonical_game, root_is_vr) = Self::normalize_game_key(root_trimmed);
        let selected_trimmed = selected_game_version.trim();
        let is_auto = selected_trimmed.is_empty() || selected_trimmed.eq_ignore_ascii_case("auto");

        if !is_auto {
            // Known edition aliases (OG, NG, AE, VR).
            if let Some(short_name) = selected_short_name(selected_trimmed) {
                let target_is_vr = short_name == "VR";
                if let Some(info) = self.get_all().into_iter().find(|info| {
                    info.is_vr == target_is_vr
                        && info.short_name.eq_ignore_ascii_case(short_name)
                        && main_root_matches_registry_info(canonical_game, root_trimmed, info)
                }) {
                    return Some(info);
                }
                if target_is_vr {
                    return self.resolve_default_version_info(canonical_game, root_trimmed, true);
                }
                return None;
            }

            // Direct match on a custom short_name or id defined in this registry.
            if let Some(info) = self.get_all().into_iter().find(|info| {
                (info.short_name.eq_ignore_ascii_case(selected_trimmed)
                    || info.id.eq_ignore_ascii_case(selected_trimmed))
                    && main_root_matches_registry_info(canonical_game, root_trimmed, info)
            }) {
                return Some(info);
            }

            // Explicit version string such as "1.10.163" or "1.2.72".
            if let Ok(parsed) = GameVersion::parse(selected_trimmed) {
                let matching: Vec<&VersionInfo> = self
                    .get_all()
                    .into_iter()
                    .filter(|info| {
                        main_root_matches_registry_info(canonical_game, root_trimmed, info)
                            && info.is_compatible_with(&parsed)
                    })
                    .collect();

                return matching
                    .iter()
                    .copied()
                    .find(|info| info.is_vr == root_is_vr)
                    .or_else(|| matching.into_iter().next());
            }

            return None;
        }

        self.resolve_default_version_info(canonical_game, root_trimmed, root_is_vr)
    }

    fn resolve_default_version_info(
        &self,
        canonical_game: &str,
        root_trimmed: &str,
        target_is_vr: bool,
    ) -> Option<&VersionInfo> {
        let mut default_keys = Vec::new();
        let compact_root: String = root_trimmed
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        if target_is_vr {
            default_keys.push(format!("{canonical_game}VR"));
        }
        default_keys.push(canonical_game.to_string());
        default_keys.push(root_trimmed.to_string());
        if !compact_root.is_empty() {
            default_keys.push(compact_root);
        }

        for key in &default_keys {
            if let Some(default_id) = self.unknown_version_handling().get_default(key)
                && let Some(info) = self.get_by_id(default_id)
                && info.is_vr == target_is_vr
                && main_root_matches_registry_info(canonical_game, root_trimmed, info)
            {
                return Some(info);
            }
        }

        self.get_all().into_iter().find(|info| {
            info.is_vr == target_is_vr
                && main_root_matches_registry_info(canonical_game, root_trimmed, info)
        })
    }

    /// Resolve the expected game executable filename for `(game_id, selected_version)`.
    ///
    /// Uses [`VersionInfo::executable_name`] (`<docs_name>.exe`) from
    /// [`Self::resolve_version_info`] when a matching registry entry carries a non-empty
    /// `docs_name`, falling back to [`GameId::exe_name`] otherwise.
    #[must_use]
    pub fn resolve_executable_name(&self, game_id: GameId, selected_version: &str) -> String {
        self.resolve_version_info(game_id.as_str(), selected_version)
            .and_then(VersionInfo::executable_name)
            .unwrap_or_else(|| game_id.exe_name().to_string())
    }

    /// Find the compatible version entry's `short_name` for a detected game version.
    ///
    /// Normalizes `game` (so `"Fallout4VR"` searches the `"Fallout4"` registry namespace) and
    /// checks `VersionInfo::is_compatible_with` in priority order.
    #[must_use]
    pub fn resolve_compatible_short_name(
        &self,
        game: &str,
        detected: &GameVersion,
    ) -> Option<&str> {
        let (canonical_game, game_is_vr) = Self::normalize_game_key(game);
        let candidates = self.get_all_for_game(canonical_game, None);

        if game_is_vr
            && let Some(short_name) = candidates
                .iter()
                .filter(|info| info.is_vr && info.is_compatible_with(detected))
                .map(|info| info.short_name.trim())
                .find(|short_name| !short_name.is_empty())
        {
            return Some(short_name);
        }

        candidates
            .into_iter()
            .filter(|info| info.is_compatible_with(detected))
            .map(|info| info.short_name.trim())
            .find(|short_name| !short_name.is_empty())
    }

    /// Evaluate a detected Crashgen version header against the matched game version's floors
    /// and `exact_match` exceptions.
    ///
    /// Normalizes `query.game` via [`Self::normalize_game_key`] so `"Fallout4VR"` matches VR
    /// entries even if `query.is_vr` is `false`. Returns `(parsed_version, NoSupportedVersion)`
    /// when `query.detected_game_version` is `None` or matches no registry entry.
    #[must_use]
    pub fn check_crashgen_version(
        &self,
        query: &CrashgenVersionQuery<'_>,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = CrashgenVersion::parse_or_default(query.crashgen_version);
        let Some(detected_game_version) = query.detected_game_version else {
            return (current, CrashgenVersionStatus::NoSupportedVersion);
        };

        let (canonical_game, game_is_vr) = Self::normalize_game_key(query.game);
        let match_result = self.match_version(
            detected_game_version,
            canonical_game,
            query.is_vr || game_is_vr,
        );

        match match_result.version_info.as_ref() {
            Some(version_info) => version_info.check_crashgen_version(
                query.crashgen_version,
                query.crashgen_name,
                query.fallback_crashgen_name,
            ),
            None => (current, CrashgenVersionStatus::NoSupportedVersion),
        }
    }
}

fn normalize_registry_key(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

fn selected_short_name(selected_game_version: &str) -> Option<&'static str> {
    match normalize_registry_key(selected_game_version).as_str() {
        "original" | "og" => Some("OG"),
        "nextgen" | "ng" => Some("NG"),
        "anniversaryedition" | "anniversary" | "ae" => Some("AE"),
        "vr" => Some("VR"),
        _ => None,
    }
}

fn main_root_matches_registry_info(
    canonical_game: &str,
    main_root_name: &str,
    info: &VersionInfo,
) -> bool {
    let normalized_canonical = normalize_registry_key(canonical_game);
    let normalized_root = normalize_registry_key(main_root_name);
    let info_game = normalize_registry_key(&info.game);
    let info_docs = normalize_registry_key(&info.docs_name);

    (!normalized_canonical.is_empty() && info_game == normalized_canonical)
        || (!normalized_root.is_empty()
            && (info_game == normalized_root || info_docs == normalized_root))
}

fn yaml_map_get<'a>(map: &'a yaml_rust2::yaml::Hash, key: &str) -> Option<&'a yaml_rust2::Yaml> {
    map.iter()
        .find_map(|(k, v)| (k.as_str() == Some(key)).then_some(v))
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
