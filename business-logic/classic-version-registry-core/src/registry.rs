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
use crate::models::{
    AddressLibraryConfig, CompatibleRange, CrashgenConfig, VersionInfo, XseConfig,
    normalize_registry_key,
};
use crate::{GameVersion, VersionRegistryError};

const EMBEDDED_CLASSIC_MAIN_YAML: &str =
    include_str!("../../../CLASSIC Data/databases/CLASSIC Main.yaml");

/// Compile-time embedded Version Registry snapshot backing [`VersionRegistry::embedded`] and
/// [`VersionRegistry::embedded_arc`].
static EMBEDDED_VERSION_REGISTRY: OnceLock<Arc<VersionRegistry>> = OnceLock::new();

/// Confidence level for strict executable matching via [`VersionRegistry::match_executable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExecutableMatchConfidence {
    /// Matched by exact executable version or SHA-256 executable hash.
    Exact,
    /// Matched by a version entry's `compatible_range`.
    Range,
}

/// Borrowed strict executable match returned by [`VersionRegistry::match_executable`].
#[derive(Debug, Clone, Copy)]
pub struct ExecutableMatch<'a> {
    /// Matched registry version entry.
    pub version_info: &'a VersionInfo,
    /// Confidence level of the strict match.
    pub confidence: ExecutableMatchConfidence,
}

/// Borrowed inputs for evaluating a detected Crashgen version header against a
/// [`VersionRegistry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashgenVersionQuery<'a> {
    /// Game or root name (e.g., `"Fallout4"` or `"Fallout4VR"`, normalized internally).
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
    /// Default version IDs per game key parsed from `unknown_version_handling.defaults`.
    default_versions: HashMap<String, String>,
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
    /// - any present `unknown_version_handling` must be a mapping (its `defaults` map is
    ///   parsed while legacy keys such as `strategy` and `log_level` are silently tolerated;
    ///   omitting the section falls back to [`VersionRegistry::embedded`]'s defaults).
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

        for (index, v_yaml) in versions_array.iter().enumerate() {
            let version_info = Self::parse_version_yaml(v_yaml, index)?;
            if versions.contains_key(&version_info.id) {
                return Err(VersionRegistryError::InvalidConfig(format!(
                    "Duplicate version id '{}' in Version_Registry.versions",
                    version_info.id
                )));
            }
            versions.insert(version_info.id.clone(), version_info);
        }

        let default_versions =
            if let Some(handling_yaml) = yaml_map_get(registry_map, "unknown_version_handling") {
                if !matches!(handling_yaml, yaml_rust2::Yaml::Hash(_)) {
                    return Err(VersionRegistryError::InvalidConfig(
                        "Version_Registry.unknown_version_handling must be a mapping".to_string(),
                    ));
                }
                YamlOperations::new().get_hashmap_value(handling_yaml, "defaults")
            } else if use_embedded_unknown_fallback {
                Self::embedded().default_versions.clone()
            } else {
                return Err(VersionRegistryError::InvalidConfig(
                    "Version_Registry.unknown_version_handling is missing".to_string(),
                ));
            };

        Ok(Some(Self {
            versions,
            default_versions,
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
            .map(|al_yaml| AddressLibraryConfig {
                filename: yaml_ops.get_string_value(&al_yaml, "filename", ""),
                format: yaml_ops
                    .get_string_value(&al_yaml, "format", "bin")
                    .parse()
                    .unwrap_or_default(),
                nexus_url: yaml_ops.get_string_value(&al_yaml, "nexus_url", ""),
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

            XseConfig {
                acronym,
                full_name,
                compatible_version,
                runtime_versions: Vec::new(),
                loader,
                file_count,
                script_hashes,
            }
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
                Ok(CrashgenConfig {
                    version: trimmed.to_string(),
                    name: String::new(),
                    acronym: String::new(),
                    dll_file: String::new(),
                    description: String::new(),
                    download_url: String::new(),
                    compatible_range: None,
                    exact_match: false,
                })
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

    // === Public Lookup & Game Setup Matching API ===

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

    /// Return `true` when this registry contains at least one version entry for `game_id`.
    ///
    /// Evaluates every [`GameId`] dynamically against loaded entries, partitioning
    /// Fallout 4 and Fallout 4 VR rows and honoring configured default-version mappings
    /// when they resolve to an entry present in this registry.
    #[must_use]
    pub fn has_versions_for_game(&self, game_id: GameId) -> bool {
        self.versions
            .values()
            .any(|info| self.info_matches_game_id(info, game_id))
    }

    fn info_matches_game_id(&self, info: &VersionInfo, game_id: GameId) -> bool {
        self.default_versions
            .get(game_id.as_str())
            .map(String::as_str)
            == Some(info.id.as_str())
            || info.game_id() == Some(game_id)
    }

    fn candidates_for_game(&self, game_id: GameId) -> Vec<&VersionInfo> {
        let mut candidates: Vec<&VersionInfo> = self
            .versions
            .values()
            .filter(|info| self.info_matches_game_id(info, game_id))
            .collect();
        sort_versions_by_priority(&mut candidates);
        candidates
    }

    /// Strictly match a game executable against entries for `game_id`.
    ///
    /// Precedence:
    /// 1. Exact PE version (`detected_version == info.version`) -> [`ExecutableMatchConfidence::Exact`]
    /// 2. `compatible_range` containment (`info.compatible_range.contains(detected_version)`) -> [`ExecutableMatchConfidence::Range`]
    /// 3. Case-insensitive SHA-256 `exe_hash` match -> [`ExecutableMatchConfidence::Exact`]
    ///
    /// Never performs heuristic `Nearest` or `Default` fallback, so unrecognized executables
    /// return `None` and allow Game Setup Intake to prompt the user.
    #[must_use]
    pub fn match_executable(
        &self,
        game_id: GameId,
        detected_version: Option<&GameVersion>,
        exe_hash: Option<&str>,
    ) -> Option<ExecutableMatch<'_>> {
        let candidates = self.candidates_for_game(game_id);
        if candidates.is_empty() {
            return None;
        }

        if let Some(detected) = detected_version {
            if let Some(version_info) = find_exact_version_match(&candidates, detected) {
                return Some(ExecutableMatch {
                    version_info,
                    confidence: ExecutableMatchConfidence::Exact,
                });
            }

            if let Some(version_info) = find_compatible_range_match(&candidates, detected) {
                return Some(ExecutableMatch {
                    version_info,
                    confidence: ExecutableMatchConfidence::Range,
                });
            }
        }

        if let Some(hash) = exe_hash.map(str::trim).filter(|h| !h.is_empty())
            && let Some(version_info) = candidates.iter().copied().find(|v| {
                v.exe_hash
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|expected| {
                        !expected.is_empty() && expected.eq_ignore_ascii_case(hash)
                    })
            })
        {
            return Some(ExecutableMatch {
                version_info,
                confidence: ExecutableMatchConfidence::Exact,
            });
        }

        None
    }

    /// Return deduplicated, non-empty Address Library filenames across `game_id`'s
    /// shared game family (including both flat and VR entries).
    ///
    /// Spanning the shared family allows Game Setup Intake to detect cross-edition
    /// Address Library mix-ups (for example, a Fallout 4 `.bin` file installed under
    /// Fallout 4 VR, or a Fallout 4 VR `.csv` file installed under flat Fallout 4).
    #[must_use]
    pub fn address_library_files(&self, game_id: GameId) -> Vec<&str> {
        let family = family_game_ids(game_id);
        let mut files = Vec::new();
        for info in self.get_all() {
            if !family
                .iter()
                .any(|&family_id| self.info_matches_game_id(info, family_id))
            {
                continue;
            }
            if let Some(filename) = info
                .address_library
                .as_ref()
                .map(|al| al.filename.trim())
                .filter(|name| !name.is_empty())
                && !files.contains(&filename)
            {
                files.push(filename);
            }
        }
        files
    }

    // === Internal Filtering & Matching Helpers ===

    /// Get all registered versions sorted by priority (descending), breaking ties by ID.
    fn get_all(&self) -> Vec<&VersionInfo> {
        let mut versions: Vec<_> = self.versions.values().collect();
        sort_versions_by_priority(&mut versions);
        versions
    }

    /// Get all versions for a specific canonical game key, sorted by priority (descending).
    fn get_all_for_game(&self, game: &str, is_vr: Option<bool>) -> Vec<&VersionInfo> {
        let mut versions: Vec<_> = self
            .versions
            .values()
            .filter(|v| v.game == game && is_vr.is_none_or(|vr| v.is_vr == vr))
            .collect();
        sort_versions_by_priority(&mut versions);
        versions
    }

    /// 4-tier fallback matching (`Exact -> Range -> Nearest -> Default`) used exclusively by
    /// [`Self::check_crashgen_version`] so newly patched games still evaluate Crashgen floors.
    fn match_version_for_crashgen(
        &self,
        detected: &GameVersion,
        game: &str,
        is_vr: bool,
    ) -> Option<&VersionInfo> {
        let (canonical_game, game_is_vr) = Self::normalize_game_key(game);
        let effective_is_vr = is_vr || game_is_vr;
        let candidates = self.get_all_for_game(canonical_game, Some(effective_is_vr));
        if candidates.is_empty() {
            return None;
        }

        // Tier 1: Exact version match
        if let Some(exact) = find_exact_version_match(&candidates, detected) {
            return Some(exact);
        }

        // Tier 2: Compatible range match
        if let Some(in_range) = find_compatible_range_match(&candidates, detected) {
            return Some(in_range);
        }

        // Tier 3: Nearest match within the same major version (ties broken by higher priority)
        if let Some(nearest) = candidates
            .iter()
            .copied()
            .filter(|v| v.version.same_major(detected))
            .min_by(|a, b| {
                detected
                    .semantic_distance(&a.version)
                    .cmp(&detected.semantic_distance(&b.version))
                    .then_with(|| b.priority.cmp(&a.priority))
                    .then_with(|| a.id.cmp(&b.id))
            })
        {
            return Some(nearest);
        }

        // Tier 4: Default fallback (highest-priority entry for the game and VR mode)
        candidates.first().copied()
    }

    // === Canonical Normalization & High-Level Resolution API ===

    /// Normalize a game or root name into `(canonical_game_key, is_vr)`.
    ///
    /// Maps `"Fallout4VR"` / `"Fallout 4 VR"` to `("Fallout4", true)`, `"Fallout4"` /
    /// `"Fallout 4"` to `("Fallout4", false)`, and trims any other identifier with `is_vr = false`.
    fn normalize_game_key(game: &str) -> (&str, bool) {
        let trimmed = game.trim();
        let normalized = normalize_registry_key(trimmed);
        match normalized.as_str() {
            "fallout4vr" => ("Fallout4", true),
            "fallout4" => ("Fallout4", false),
            _ => (trimmed, false),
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
            if let Some(default_id) = self.default_versions.get(key)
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
    /// Normalizes `query.game` so `"Fallout4VR"` matches VR entries even if `query.is_vr` is
    /// `false`, and uses a 4-tier fallback (`Exact -> Range -> Nearest -> Default`) so newly
    /// patched games still evaluate Crashgen floors cleanly. Returns `(parsed_version,
    /// NoSupportedVersion)` when `query.detected_game_version` is `None` or matches no registry
    /// entry.
    #[must_use]
    pub fn check_crashgen_version(
        &self,
        query: &CrashgenVersionQuery<'_>,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = CrashgenVersion::parse_or_default(query.crashgen_version);
        let Some(detected_game_version) = query.detected_game_version else {
            return (current, CrashgenVersionStatus::NoSupportedVersion);
        };

        match self.match_version_for_crashgen(detected_game_version, query.game, query.is_vr) {
            Some(version_info) => version_info.check_crashgen_version(
                query.crashgen_version,
                query.crashgen_name,
                query.fallback_crashgen_name,
            ),
            None => (current, CrashgenVersionStatus::NoSupportedVersion),
        }
    }
}

fn sort_versions_by_priority(versions: &mut [&VersionInfo]) {
    versions.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
}

fn find_exact_version_match<'a>(
    candidates: &[&'a VersionInfo],
    detected: &GameVersion,
) -> Option<&'a VersionInfo> {
    candidates.iter().copied().find(|v| &v.version == detected)
}

fn find_compatible_range_match<'a>(
    candidates: &[&'a VersionInfo],
    detected: &GameVersion,
) -> Option<&'a VersionInfo> {
    candidates.iter().copied().find(|v| {
        v.compatible_range
            .as_ref()
            .is_some_and(|range| range.contains(detected))
    })
}

fn family_game_ids(game_id: GameId) -> &'static [GameId] {
    match game_id {
        GameId::Fallout4 | GameId::Fallout4VR => &[GameId::Fallout4, GameId::Fallout4VR],
        GameId::Skyrim => &[GameId::Skyrim],
        GameId::Starfield => &[GameId::Starfield],
    }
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
