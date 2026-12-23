//! Pure Rust YamlData business logic
//!
//! This module owns the parsed shape of CLASSIC YAML Data (`YamlDataCore`,
//! `ConfigError`, and structured domain model types) — it does **not** decide
//! which files to read. Single-pass strict `&yaml_rust2::Yaml` role parsing
//! lives in `crate::yaml_role_parser`; selecting Installed YAML Data
//! (installed-update vs bundled candidates, compatibility gating, Local Ignore
//! generation and recovery) belongs to [`crate::installed_yaml_data`];
//! deterministic caller-selected files belong to [`crate::explicit_yaml_data`].
//! Both parse each YAML Data role once into typed crate-internal records and
//! assemble [`YamlDataCore`] through `YamlDataCore::from_parsed`.
//!
//! Achieves 15-30x faster configuration parsing than the former Python path by:
//! 1. Using yaml-rust2 for parsing (vs ruamel.yaml)
//! 2. Efficient memory representation

use crate::CrashgenSettingsRules;
use crate::game_data::canonical_game_data_name;
use crate::yaml_role_parser::{
    ParsedGameYaml, ParsedIgnoreYaml, ParsedMainYaml, parse_and_merge_yaml_content,
    parse_game_yaml_for_content, parse_ignore_yaml_for_content, parse_main_yaml_for_content,
};
use classic_version_registry_core::VersionRegistry;
use std::collections::HashMap;

/// A single mod-conflict pair from the `Mods_CONF` YAML section.
///
/// Each entry describes two mods whose simultaneous presence causes
/// crashes or other problems. The `mod_a` / `mod_b` identifiers are
/// matched case-insensitively as substrings against plugin file names
/// in crash logs, while `name_a` / `name_b` are the human-readable
/// display names used in reports.
#[derive(Debug, Clone, PartialEq)]
pub struct ModConflictEntry {
    /// Identifier matched against plugin filenames (case-insensitive substring)
    pub mod_a: String,
    /// Identifier matched against plugin filenames (case-insensitive substring)
    pub mod_b: String,
    /// Human-readable display name for mod A
    pub name_a: String,
    /// Human-readable display name for mod B
    pub name_b: String,
    /// Why the conflict matters
    pub description: String,
    /// Optional authored remediation guidance
    pub fix: Option<String>,
    /// Optional URL for patch or alternative
    pub link: Option<String>,
}

/// Condition under which a [`CoreModEntry`] should be excluded from processing.
///
/// Currently supports only plugin-presence checks. New variants can be added
/// (e.g., `All`, `Any`, `Not` combinators) without breaking existing YAML.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreModExclude {
    /// Exclude this entry when any of the listed plugins are present.
    PluginAny(Vec<String>),
}

/// A single entry from the `Mods_CORE` YAML section.
///
/// Each entry describes an important / recommended mod that the scanner
/// checks for in the crash log plugin list. The structured format replaces
/// the old flat `"detect_id | Display Name" -> description` mapping and
/// supports declarative GPU affinity and exclusion conditions.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreModEntry {
    /// Substring matched case-insensitively against plugin / XSE module names.
    pub detect: String,
    /// Human-readable display name shown in the report.
    pub name: String,
    /// Recommendation text shown when the mod is missing or installed.
    pub description: String,
    /// GPU vendor this mod is for (`"nvidia"` or `"amd"`).
    /// When set, the runtime uses this for GPU-specific behavior instead of
    /// text-matching inside the description.
    pub gpu: Option<String>,
    /// Warning text shown when this mod is installed but the user does NOT
    /// have the GPU specified by [`Self::gpu`]. Falls back to a generic message
    /// when absent.
    pub gpu_mismatch_warning: Option<String>,
    /// Optional condition that causes this entry to be skipped entirely.
    pub exclude_when: Option<CoreModExclude>,
}

/// Grouped match criteria for a structured mod entry.
#[derive(Debug, Clone, PartialEq)]
pub enum ModSolutionCriteria {
    /// Match when any listed substring appears in installed plugin filenames.
    Any(Vec<String>),
    /// Match only when all listed substrings appear in installed plugin filenames.
    All(Vec<String>),
}

impl ModSolutionCriteria {
    /// Return the active criterion values.
    pub fn values(&self) -> &[String] {
        match self {
            Self::Any(values) | Self::All(values) => values,
        }
    }
}

/// A structured entry from a structured mod YAML section.
#[derive(Debug, Clone, PartialEq)]
pub struct ModSolutionEntry {
    /// Stable machine-readable identifier for the entry.
    pub id: String,
    /// Grouped match criteria used to detect this solution entry.
    pub criteria: ModSolutionCriteria,
    /// Optional plugin substrings that suppress the match when present.
    pub exceptions: Vec<String>,
    /// Human-readable display name shown in the report.
    pub name: String,
    /// Report body shown when the entry is detected.
    pub description: String,
}

/// A single entry from the `Crashlog_Error_Check` YAML section.
#[derive(Debug, Clone, PartialEq)]
pub struct SuspectErrorRule {
    /// Stable machine-readable identifier for the rule.
    pub id: String,
    /// Human-readable display name shown in reports.
    pub name: String,
    /// Severity used for sorting and report display.
    pub severity: i32,
    /// Main-error substrings that may trigger this rule.
    pub main_error_contains_any: Vec<String>,
}

/// A minimum-occurrence stack-match requirement for a suspect rule.
#[derive(Debug, Clone, PartialEq)]
pub struct SuspectStackCountRule {
    /// Substring that must appear in the call stack.
    pub substring: String,
    /// Minimum number of occurrences required.
    pub count: usize,
}

/// A single entry from the `Crashlog_Stack_Check` YAML section.
#[derive(Debug, Clone, PartialEq)]
pub struct SuspectStackRule {
    /// Stable machine-readable identifier for the rule.
    pub id: String,
    /// Human-readable display name shown in reports.
    pub name: String,
    /// Severity used for sorting and report display.
    pub severity: i32,
    /// Main-error substrings where any match is required before the rule can match.
    pub main_error_required_any: Vec<String>,
    /// Main-error substrings where any match is optional but can trigger the rule.
    pub main_error_optional_any: Vec<String>,
    /// Stack substrings where any match can trigger the rule.
    pub stack_contains_any: Vec<String>,
    /// Stack substrings that suppress the rule when found.
    pub exclude_if_stack_contains_any: Vec<String>,
    /// Stack substrings that must appear at least `count` times.
    pub stack_contains_at_least: Vec<SuspectStackCountRule>,
}

/// Raw per-crashgen settings configuration deserialized from YAML.
///
/// This is a simple transport type used to carry `Crashgen_Registry` data
/// from `YamlDataCore` into the crash-log analysis layer (`classic-scanlog-core`),
/// which resolves entries directly into `CrashgenEntry` values for
/// `CrashgenSettingsAnalyzer`.
#[derive(Debug, Clone)]
pub struct CrashgenEntryRaw {
    /// Bracket header used by this crashgen (e.g., `"[Compatibility]"`), for display only.
    pub display_section: String,
    /// Settings keys excluded from Disabled Setting Notice analysis.
    pub ignore_keys: Vec<String>,
    /// String names of named checks (e.g., `"achievements"`, `"memory_management"`).
    pub checks: Vec<String>,
    /// Optional settings rules schema version.
    pub settings_rules_version: Option<u32>,
    /// Optional full settings rules block.
    pub settings_rules: Option<CrashgenSettingsRules>,
}

fn get_crashgen_registry_entry<'a>(
    crashgen_registry: &'a HashMap<String, CrashgenEntryRaw>,
    entry_name: &str,
) -> Option<&'a CrashgenEntryRaw> {
    crashgen_registry.get(entry_name).or_else(|| {
        crashgen_registry
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(entry_name))
            .map(|(_, entry)| entry)
    })
}

fn resolve_crashgen_ignore_fallback(
    crashgen_registry: &HashMap<String, CrashgenEntryRaw>,
    selected_crashgen: &str,
) -> Option<Vec<String>> {
    get_crashgen_registry_entry(crashgen_registry, selected_crashgen)
        .or_else(|| get_crashgen_registry_entry(crashgen_registry, "default"))
        .map(|entry| entry.ignore_keys.clone())
}

/// The `YamlDataCore` structure represents the core data configuration for YAML-based game settings and diagnostics.
/// It stores various pieces of information related to game configurations, crash generation, warnings, mod databases,
/// ignore lists, suspect patterns, and UI settings. This struct is primarily used for managing and organizing relevant
/// data extracted from or utilized by a game configuration system.
///
/// # Fields
///
/// * `classic_game_hints` - A `Vec<String>` containing hints or tips for the classic game configuration.
/// * `classic_records_list` - A `Vec<String>` storing a list of records related to the classic version.
/// * `classic_version` - A `String` specifying the version number of the classic game.
/// * `classic_version_date` - A `String` specifying the release or update date of the classic game version.
///
/// * `crashgen_name` - A `String` identifier for the crash generation configuration.
/// * `crashgen_latest_og` - A `String` representing the latest original generation crash identifier.
/// * `crashgen_ignore` - A `Vec<String>` converted from a Python set that lists items to be ignored during crash generation.
///
/// * `warn_noplugins` - A `String` containing a warning message for cases where no plugins are active or available.
/// * `warn_outdated` - A `String` holding a warning message indicating the game version or configuration is outdated.
/// * `mods_plugin_limit` - A `String` holding the Autoscan Report notice for a load order past the plugin limit.
///
/// * `xse_acronym` - A `String` holding the acronym for the XSE (XML Scripting Engine) configuration setting.
///
/// * `game_ignore_plugins` - A `Vec<String>` that lists plugins to be ignored in the current game configuration.
/// * `game_ignore_records` - A `Vec<String>` containing records to be ignored.
/// * `ignore_list` - A `Vec<String>` listing entries to be collectively ignored.
///
/// * `suspect_error_rules` - Structured main-error suspect rules.
/// * `suspect_stack_rules` - Structured stack suspect rules.
///
/// * `game_mods_conf` - A `Vec<ModConflictEntry>` holding deduplicated mod conflict pairs from `Mods_CONF`.
/// * `game_mods_core` - A `Vec<CoreModEntry>` of structured core/important mod entries from `Mods_CORE`.
/// * `game_mods_freq` - A `Vec<ModSolutionEntry>` of structured frequent-crash mod entries.
/// * `game_mods_solu` - A `Vec<ModSolutionEntry>` of structured solution-related mod entries.
///
/// * `autoscan_text` - A `String` defining the text used in the "autoscan" UI component.
///
/// * `game_version` - A `String` holding the current game version.
/// # Version Registry Migration
///
/// VR-specific static metadata fields (`crashgen_name_vr`, `crashgen_latest_vr`,
/// `crashgen_ignore_vr`, `game_version_vr`, `game_root_name_vr`) have been removed.
/// This data is now provided by the Version Registry (`classic-version-registry-core`),
/// which serves as the single source of truth for version-specific metadata.
/// Only runtime path data and shared configuration remain in this struct.
///
/// # Derivation Attributes
///
/// * `Debug` - Enables debug formatting for instances of the struct, primarily for debugging purposes.
/// * `Clone` - Allows instances of the struct to be cloned, creating deep copies of all field values.
///
/// # Usage
///
/// This struct is typically used for storing and managing a large amount of configuration data required
/// for game diagnostics, crash handling, plugin management, version tracking, and UI updates. Its design
/// allows seamless integration with YAML configuration files, enabling structured data parsing and validation.
#[derive(Debug, Clone)]
pub struct YamlDataCore {
    // Game configuration
    /// Hints or tips for the classic game configuration
    pub classic_game_hints: Vec<String>,
    /// List of records related to the classic version
    pub classic_records_list: Vec<String>,
    /// Version number of the classic game
    pub classic_version: String,
    /// Release or update date of the classic game version
    pub classic_version_date: String,

    // Crashgen configuration
    /// Identifier for the crash generation configuration.
    ///
    /// Loaded from `Game_Info.CRASHGEN_LogName` when present, otherwise
    /// backfilled from Version Registry metadata using `Game_Info.Main_Root_Name`.
    pub crashgen_name: String,
    /// Latest original generation crash identifier
    pub crashgen_latest_og: String,
    /// Items to be ignored during crash generation.
    ///
    /// Loaded from `Game_Info.CRASHGEN_Ignore` when present. If missing, this
    /// falls back to `Crashgen_Registry.<selected|default>.ignore_keys`.
    pub crashgen_ignore: Vec<String>,

    // Warnings
    /// Warning message for cases where no plugins are active or available
    pub warn_noplugins: String,
    /// Warning message indicating the game version or configuration is outdated
    pub warn_outdated: String,
    /// Autoscan Report notice for a Crash Log whose plugin list carries the `[FF]`
    /// plugin-limit index, loaded from Main YAML `Mods_Warn.Mods_Plugin_Limit`.
    ///
    /// Empty when the key is absent; the report then omits the notice.
    pub mods_plugin_limit: String,

    // XSE configuration
    /// Acronym for the XSE (XML Scripting Engine) configuration setting.
    ///
    /// Loaded from `Game_Info.XSE_Acronym` or backfilled from Version Registry metadata.
    pub xse_acronym: String,

    // Ignore lists
    /// Plugins to be ignored in the current game configuration
    pub game_ignore_plugins: Vec<String>,
    /// Records to be ignored
    pub game_ignore_records: Vec<String>,
    /// Entries to be collectively ignored
    pub ignore_list: Vec<String>,

    // Suspect patterns
    /// Structured suspect rules for main-error matching.
    pub suspect_error_rules: Vec<SuspectErrorRule>,
    /// Structured suspect rules for stack and main-error matching.
    pub suspect_stack_rules: Vec<SuspectStackRule>,

    // Mod databases
    /// Mod conflict pairs parsed from `Mods_CONF` (deduplicated at load time)
    pub game_mods_conf: Vec<ModConflictEntry>,
    /// Core / important mod entries parsed from `Mods_CORE` (structured sequence)
    pub game_mods_core: Vec<CoreModEntry>,
    /// Frequent-crash game mod entries parsed from `Mods_FREQ` (structured sequence)
    pub game_mods_freq: Vec<ModSolutionEntry>,
    /// Solution-related game mod entries parsed from `Mods_SOLU` (structured sequence)
    pub game_mods_solu: Vec<ModSolutionEntry>,

    // UI configuration
    /// Text used in the autoscan UI component
    pub autoscan_text: String,

    // Game versions (stored as strings)
    /// Current game version.
    ///
    /// Loaded from `Game_Info.GameVersion` or backfilled from Version Registry metadata.
    pub game_version: String,

    // Game root names
    /// Main root name for the game (from `Game_Info.Main_Root_Name`)
    pub game_root_name: String,

    /// Per-crashgen settings registry loaded from `Crashgen_Registry` in the game YAML.
    ///
    /// Maps crashgen names (including `"default"`) to their raw configuration data.
    /// Consumed directly from `InstalledYamlDataSnapshot` by `classic-scanlog-core`
    /// when constructing `CrashgenSettingsAnalyzer`.
    pub crashgen_registry: HashMap<String, CrashgenEntryRaw>,
}

impl YamlDataCore {
    /// Get crash generator name.
    ///
    /// Returns the crashgen log name from YAML, with Version Registry fallback.
    pub fn get_crashgen_name(&self) -> &str {
        &self.crashgen_name
    }

    /// Get crash generator ignore list.
    ///
    /// Returns the crashgen ignore list from YAML or `Crashgen_Registry` fallback.
    pub fn get_crashgen_ignore(&self) -> &[String] {
        &self.crashgen_ignore
    }

    /// Get game root name.
    ///
    /// Returns the main root name from `Game_Info.Main_Root_Name`.
    pub fn get_game_root_name(&self) -> &str {
        &self.game_root_name
    }

    /// Assemble [`YamlDataCore`] directly from already-parsed typed role records with zero
    /// second walk over raw YAML nodes.
    pub(crate) fn from_parsed(
        main: &ParsedMainYaml,
        game: &ParsedGameYaml,
        ignore: &ParsedIgnoreYaml,
        game_name: &str,
        selected_game_version: &str,
        version_registry: &VersionRegistry,
    ) -> Self {
        let data_game = canonical_game_data_name(game_name);

        let mut data = Self {
            // Main YAML values
            classic_version: main.classic_version.clone(),
            classic_version_date: main.classic_version_date.clone(),
            classic_records_list: main.classic_records_list.clone(),
            autoscan_text: main
                .autoscan_text_by_game
                .get(data_game)
                .cloned()
                .unwrap_or_default(),
            mods_plugin_limit: main.mods_plugin_limit.clone(),

            // Game YAML values
            classic_game_hints: game.classic_game_hints.clone(),
            crashgen_name: game.crashgen_name.clone(),
            crashgen_ignore: game.crashgen_ignore.clone(),
            game_root_name: game.game_root_name.clone(),
            crashgen_latest_og: game.crashgen_latest_og.clone(),
            warn_noplugins: game.warn_noplugins.clone(),
            warn_outdated: game.warn_outdated.clone(),
            xse_acronym: game.xse_acronym.clone(),
            game_ignore_plugins: game.game_ignore_plugins.clone(),
            game_ignore_records: game.game_ignore_records.clone(),
            suspect_error_rules: game.suspect_error_rules.clone(),
            suspect_stack_rules: game.suspect_stack_rules.clone(),
            game_mods_conf: game.game_mods_conf.clone(),
            game_mods_core: game.game_mods_core.clone(),
            game_mods_freq: game.game_mods_freq.clone(),
            game_mods_solu: game.game_mods_solu.clone(),
            game_version: game.game_version.clone(),
            crashgen_registry: game.crashgen_registry.clone(),

            // Ignore YAML values
            ignore_list: ignore.ignore_list.clone(),
        };

        data.apply_metadata_fallbacks(
            selected_game_version,
            game.crashgen_ignore_is_configured,
            version_registry,
        );
        data
    }

    fn apply_metadata_fallbacks(
        &mut self,
        selected_game_version: &str,
        crashgen_ignore_is_configured: bool,
        version_registry: &VersionRegistry,
    ) {
        if !self.game_root_name.trim().is_empty() {
            let registry_info =
                version_registry.resolve_version_info(&self.game_root_name, selected_game_version);
            let registry_crashgen = registry_info.and_then(|info| info.crashgen_versions.first());

            if self.crashgen_name.trim().is_empty()
                && let Some(name) = registry_crashgen
                    .map(|config| config.name.as_str())
                    .filter(|name| !name.is_empty())
            {
                self.crashgen_name = name.to_string();
            }

            if self.crashgen_latest_og.trim().is_empty()
                && let Some(version) = registry_crashgen
                    .map(|config| config.version.as_str())
                    .filter(|version| !version.is_empty())
            {
                self.crashgen_latest_og = version.to_string();
            }

            if self.xse_acronym.trim().is_empty()
                && let Some(acronym) = registry_info
                    .and_then(|info| info.xse.as_ref())
                    .map(|xse| xse.acronym.as_str())
                    .filter(|acronym| !acronym.is_empty())
            {
                self.xse_acronym = acronym.to_string();
            }

            if self.game_version.trim().is_empty()
                && let Some(version) = registry_info.map(|info| info.version.to_compact_string())
            {
                self.game_version = version;
            }
        }

        if !crashgen_ignore_is_configured
            && self.crashgen_ignore.is_empty()
            && let Some(ignore) =
                resolve_crashgen_ignore_fallback(&self.crashgen_registry, &self.crashgen_name)
        {
            self.crashgen_ignore = ignore;
        }
    }

    /// Create YamlData from YAML content strings (for testing without file I/O).
    ///
    /// This constructor is useful for unit tests and integration tests where you want
    /// to test YamlData parsing without needing actual YAML files on disk.
    ///
    /// # Arguments
    ///
    /// * `main_content` - Content of the main YAML configuration file
    /// * `game_content` - Content of the game-specific YAML configuration file
    /// * `ignore_content` - Content of the ignore list YAML configuration file
    /// * `game` - Game identifier (e.g., "Fallout4", "Skyrim")
    /// * `selected_game_version` - Selected game version mode
    ///   ("auto", "Original", "NextGen", "AnniversaryEdition"/"AE", "VR")
    ///
    /// # Returns
    ///
    /// * `Ok(YamlDataCore)` - Successfully parsed configuration
    /// * `Err(ConfigError)` - Failed to parse configuration content
    ///
    /// # Example
    ///
    /// ```rust
    /// use classic_config_core::YamlDataCore;
    ///
    /// let main_yaml = r#"
    /// CLASSIC_Info:
    ///   version: "7.31.0"
    ///   version_date: "2024-01-01"
    /// "#;
    ///
    /// let game_yaml = r#"
    /// Game_Info:
    ///   XSE_Acronym: "F4SE"
    /// "#;
    ///
    /// let ignore_yaml = r#"
    /// CLASSIC_Ignore_Fallout4: []
    /// "#;
    ///
    /// let config = YamlDataCore::from_yaml_content(
    ///     main_yaml,
    ///     game_yaml,
    ///     ignore_yaml,
    ///     "Fallout4".to_string(),
    ///     "auto".to_string(),
    /// ).unwrap();
    /// ```
    pub fn from_yaml_content(
        main_content: &str,
        game_content: &str,
        ignore_content: &str,
        game: String,
        selected_game_version: String,
    ) -> Result<Self, ConfigError> {
        let data_game = canonical_game_data_name(&game);

        let main_yaml = parse_and_merge_yaml_content("main YAML", "Main YAML", main_content)?;
        let parsed_main = parse_main_yaml_for_content(&main_yaml)?;

        let game_yaml = parse_and_merge_yaml_content("game YAML", "Game YAML", game_content)?;
        let parsed_game = parse_game_yaml_for_content(&game_yaml)?;

        let ignore_yaml =
            parse_and_merge_yaml_content("ignore YAML", "Ignore YAML", ignore_content)?;
        let parsed_ignore = parse_ignore_yaml_for_content(&ignore_yaml, data_game)?;

        let version_registry = parsed_main
            .version_registry
            .as_deref()
            .unwrap_or_else(|| VersionRegistry::embedded());

        Ok(Self::from_parsed(
            &parsed_main,
            &parsed_game,
            &parsed_ignore,
            &game,
            &selected_game_version,
            version_registry,
        ))
    }
}

/// Configuration error types
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// Error parsing YAML configuration content
    #[error("{context}: {message}")]
    ParseError {
        /// Contextual information about which file failed to parse
        context: String,
        /// The underlying parse or merge failure message
        message: String,
    },

    /// YAML document is empty (no content to parse)
    #[error("Empty YAML document: {0}")]
    EmptyDocument(String),
}

#[cfg(test)]
#[path = "yamldata_tests.rs"]
mod tests;
