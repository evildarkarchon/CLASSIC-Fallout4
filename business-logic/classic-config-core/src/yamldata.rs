//! Pure Rust YamlData business logic
//!
//! This module owns the parsed shape of CLASSIC YAML Data and its strict
//! single-pass `&yaml_rust2::Yaml` role parsers — it does **not** decide which
//! files to read. Selecting Installed YAML Data (installed-update vs bundled
//! candidates, compatibility gating, Local Ignore generation and recovery)
//! belongs to [`crate::installed_yaml_data`]; deterministic caller-selected
//! files belong to [`crate::explicit_yaml_data`]. Both parse each YAML Data
//! role once into typed crate-internal records and assemble [`YamlDataCore`]
//! through `YamlDataCore::from_parsed`.
//!
//! Achieves 15-30x faster configuration parsing than the former Python path by:
//! 1. Using yaml-rust2 for parsing (vs ruamel.yaml)
//! 2. Efficient memory representation

use crate::CrashgenSettingsRules;
use crate::crashgen_registry_yaml::parse_crashgen_registry;
use crate::game_data::canonical_game_data_name;
use classic_shared_core::yaml::{SettingsError, merge_yaml_documents, parse_yaml_content};
use classic_version_registry_core::VersionRegistry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use yaml_rust2::Yaml;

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
    /// have the GPU specified by [`gpu`]. Falls back to a generic message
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
/// which converts it to the `CrashgenRegistry` / `CrashgenEntry` types.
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

/// Crate-internal typed record parsed in one strict pass from Main YAML Data.
#[derive(Debug, Clone)]
pub(crate) struct ParsedMainYaml {
    pub(crate) classic_version: String,
    pub(crate) classic_version_date: String,
    pub(crate) classic_records_list: Vec<String>,
    pub(crate) autoscan_text_by_game: HashMap<String, String>,
    pub(crate) mods_plugin_limit: String,
    pub(crate) simplify_remove_list: Vec<String>,
    pub(crate) default_ignorefile: Option<String>,
    pub(crate) help_popup_main: Result<String, String>,
    pub(crate) version_registry: Option<Arc<VersionRegistry>>,
}

/// Crate-internal typed record parsed in one strict pass from game YAML Data.
#[derive(Debug, Clone)]
pub(crate) struct ParsedGameYaml {
    pub(crate) game_root_name: String,
    pub(crate) crashgen_name: String,
    pub(crate) crashgen_latest_og: String,
    pub(crate) xse_acronym: String,
    pub(crate) game_version: String,
    pub(crate) crashgen_ignore: Vec<String>,
    pub(crate) crashgen_ignore_is_configured: bool,
    pub(crate) warn_noplugins: String,
    pub(crate) warn_outdated: String,
    pub(crate) classic_game_hints: Vec<String>,
    pub(crate) game_ignore_plugins: Vec<String>,
    pub(crate) game_ignore_records: Vec<String>,
    pub(crate) game_mods_conf: Vec<ModConflictEntry>,
    pub(crate) game_mods_core: Vec<CoreModEntry>,
    pub(crate) game_mods_freq: Vec<ModSolutionEntry>,
    pub(crate) game_mods_solu: Vec<ModSolutionEntry>,
    pub(crate) suspect_error_rules: Vec<SuspectErrorRule>,
    pub(crate) suspect_stack_rules: Vec<SuspectStackRule>,
    pub(crate) crashgen_registry: HashMap<String, CrashgenEntryRaw>,
}

/// Crate-internal typed record parsed in one strict pass from Local Ignore YAML Data.
#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedIgnoreYaml {
    pub(crate) ignore_list: Vec<String>,
}

fn mapping_value<'a>(yaml: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    hash_value(yaml.as_hash()?, key)
}

fn hash_value<'a>(mapping: &'a yaml_rust2::yaml::Hash, key: &str) -> Option<&'a Yaml> {
    mapping
        .iter()
        .find_map(|(candidate, value)| (candidate.as_str() == Some(key)).then_some(value))
}

fn yaml_node_kind(value: &Yaml) -> &'static str {
    match value {
        Yaml::Real(_) => "real",
        Yaml::Integer(_) => "integer",
        Yaml::String(_) => "string",
        Yaml::Boolean(_) => "boolean",
        Yaml::Array(_) => "sequence",
        Yaml::Hash(_) => "mapping",
        Yaml::Alias(_) => "alias",
        Yaml::Null => "null",
        Yaml::BadValue => "missing",
    }
}

/// Validate that `value` matches the schema-2.0 version-field contract:
/// an optional leading `v`/`V` followed by three non-empty all-digit
/// components separated by `.`. Deliberately does NOT accept SemVer
/// prerelease (`-beta.1`) or build-metadata (`+build.5`) suffixes because
/// CLASSIC ships release-only versions. The legacy `CLASSIC v...` decoration
/// was dropped in `schema_version: "2.0"` and is explicitly rejected here so a
/// stale file surfaces the policy mismatch instead of leaking into update
/// classification.
fn validate_release_semver_shape(value: &str) -> Result<(), String> {
    // Explicitly reject the pre-2.0 `CLASSIC v...` / `CLASSIC ...` form
    // so the diagnostic is specific instead of the generic
    // "missing MAJOR.MINOR.PATCH".
    if let Some(rest) = value.strip_prefix("CLASSIC")
        && (rest.starts_with(' ') || rest.is_empty())
    {
        return Err(
            "schema-2.0 dropped the legacy `CLASSIC ` prefix; store the bare `vX.Y.Z` form".into(),
        );
    }

    let body = value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);

    let parts: Vec<&str> = body.split('.').collect();
    if parts.len() != 3 {
        return Err(format!(
            "expected exactly three dot-separated components (MAJOR.MINOR.PATCH), got {}",
            parts.len()
        ));
    }
    for part in &parts {
        if part.is_empty() {
            return Err("MAJOR.MINOR.PATCH components must each be non-empty".into());
        }
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            // Catches prerelease (`-beta.1` → middle component would
            // contain `-`), build metadata (`+build.5` → component
            // contains `+`), or any non-digit garbage.
            return Err(format!(
                "component `{part}` contains non-digit characters; prerelease suffixes and build metadata are not allowed"
            ));
        }
        // SemVer §2: numeric identifiers MUST NOT include leading zeros.
        // Must be rejected here because `u32::parse` silently strips
        // leading zeros, and downstream `semver::Version::parse` rejects them
        // strictly — which would otherwise degrade update classification to
        // `Classification::Unknown` instead of failing fast at load time.
        if part.len() > 1 && part.starts_with('0') {
            return Err(format!(
                "component `{part}` has a leading zero; strict SemVer numeric identifiers must not include leading zeros"
            ));
        }
        if part.parse::<u32>().is_err() {
            return Err(format!(
                "component `{part}` does not fit in a 32-bit version number"
            ));
        }
    }
    Ok(())
}

fn parse_optional_string(
    mapping: &yaml_rust2::yaml::Hash,
    key: &str,
    context: &str,
) -> Result<String, String> {
    match hash_value(mapping, key) {
        None => Ok(String::new()),
        Some(value) => value
            .as_str()
            .map(ToString::to_string)
            .ok_or_else(|| format!("`{context}.{key}` must be a string when present")),
    }
}

fn parse_optional_non_empty_string_raw(
    mapping: &yaml_rust2::yaml::Hash,
    key: &str,
    context: &str,
) -> Result<Option<String>, String> {
    match hash_value(mapping, key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| format!("`{context}.{key}` must be a non-empty string when present")),
    }
}

fn parse_optional_non_empty_string_trimmed(
    mapping: &yaml_rust2::yaml::Hash,
    key: &str,
    context: &str,
) -> Result<Option<String>, String> {
    match hash_value(mapping, key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| format!("`{context}.{key}` must be a non-empty string when present")),
    }
}

fn parse_required_non_empty_string_trimmed(
    mapping: &yaml_rust2::yaml::Hash,
    key: &str,
    context: &str,
) -> Result<String, String> {
    hash_value(mapping, key)
        .and_then(Yaml::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| format!("`{context}.{key}` must be a non-empty string"))
}

fn parse_string_sequence_raw(
    value: &Yaml,
    context: &str,
    require_non_empty_items: bool,
) -> Result<Vec<String>, String> {
    let entries = value
        .as_vec()
        .ok_or_else(|| format!("`{context}` must be a YAML sequence of strings"))?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(text) = entry.as_str() else {
            return Err(if require_non_empty_items {
                format!("`{context}` must contain only non-empty strings")
            } else {
                format!("`{context}` must contain only strings")
            });
        };
        if require_non_empty_items && text.trim().is_empty() {
            return Err(format!("`{context}` must contain only non-empty strings"));
        }
        result.push(text.to_string());
    }
    Ok(result)
}

fn parse_trimmed_non_empty_string_sequence(
    value: &Yaml,
    context: &str,
    require_non_empty_list: bool,
) -> Result<Vec<String>, String> {
    let entries = value
        .as_vec()
        .ok_or_else(|| format!("`{context}` must be a YAML sequence of strings"))?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(text) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(format!("`{context}` must contain only non-empty strings"));
        };
        result.push(text.to_string());
    }
    if require_non_empty_list && result.is_empty() {
        return Err(format!(
            "`{context}` must contain at least one non-empty string"
        ));
    }
    Ok(result)
}

fn parse_severity(mapping: &yaml_rust2::yaml::Hash, context: &str) -> Result<i32, String> {
    match hash_value(mapping, "severity") {
        Some(Yaml::Integer(value)) => i32::try_from(*value)
            .map_err(|_| format!("`{context}.severity` must be a 32-bit integer")),
        Some(Yaml::String(value)) => value
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("`{context}.severity` must be a 32-bit integer")),
        _ => Err(format!("`{context}.severity` must be a 32-bit integer")),
    }
}

fn require_entry_mapping<'a>(
    entry: &'a Yaml,
    section: &str,
    index: usize,
) -> Result<&'a yaml_rust2::yaml::Hash, String> {
    entry
        .as_hash()
        .ok_or_else(|| format!("`{section}[{index}]` must be a mapping"))
}

fn parse_optional_sequence_section<'a>(
    yaml: &'a Yaml,
    section: &'static str,
    legacy_map_hint: Option<&'static str>,
) -> Result<Option<&'a [Yaml]>, String> {
    let Some(value) = mapping_value(yaml, section) else {
        return Ok(None);
    };
    match value {
        Yaml::Array(entries) => Ok(Some(entries.as_slice())),
        Yaml::Hash(_) => {
            if let Some(expected_noun) = legacy_map_hint {
                Err(format!(
                    "{section} uses retired legacy map format; expected a YAML sequence of {expected_noun}"
                ))
            } else {
                Err(format!("`{section}` must be a YAML sequence of mappings"))
            }
        }
        other => {
            if let Some(expected_noun) = legacy_map_hint {
                Err(format!(
                    "{section} must be a YAML sequence of {expected_noun}, found {}",
                    yaml_node_kind(other)
                ))
            } else {
                Err(format!("`{section}` must be a YAML sequence of mappings"))
            }
        }
    }
}

/// Extract trimmed non-empty `CLASSIC_Interface.help_popup_main` prose without failing
/// general Main YAML parsing when absent, null, blank, or non-string.
fn extract_help_popup_main(interface: Option<&yaml_rust2::yaml::Hash>) -> Result<String, String> {
    let Some(interface) = interface else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    let Some(help_node) = hash_value(interface, "help_popup_main") else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    match help_node {
        Yaml::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Err("required `CLASSIC_Interface.help_popup_main` string is blank".to_string())
            } else {
                Ok(trimmed.to_string())
            }
        }
        Yaml::Null | Yaml::BadValue => Err(
            "required `CLASSIC_Interface.help_popup_main` string is missing or null".to_string(),
        ),
        _ => Err("required `CLASSIC_Interface.help_popup_main` must be a string".to_string()),
    }
}

/// Parse Main YAML Data in a single strict pass.
///
/// When `require_shippable_header` is true (file-role seams: `installed_yaml_data` and
/// `explicit_yaml_data`), `CLASSIC_Info` and a strict release-SemVer `CLASSIC_Info.version`
/// are required. When false (`YamlDataCore::from_yaml_content`), sparse in-memory snippets
/// without `CLASSIC_Info` or with non-SemVer test version sentinels remain accepted while
/// every present consumed field is still strictly validated.
fn parse_main_yaml(yaml: &Yaml, require_shippable_header: bool) -> Result<ParsedMainYaml, String> {
    let (classic_version, classic_version_date, default_ignorefile) = if require_shippable_header {
        let info = mapping_value(yaml, "CLASSIC_Info")
            .and_then(Yaml::as_hash)
            .ok_or_else(|| "required `CLASSIC_Info` mapping is missing or malformed".to_string())?;
        let version = hash_value(info, "version")
            .and_then(Yaml::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                "required `CLASSIC_Info.version` string is missing or empty".to_string()
            })?;
        validate_release_semver_shape(version.trim()).map_err(|reason| {
            format!("`CLASSIC_Info.version` is not a valid release SemVer: {reason}")
        })?;
        let version_date = parse_optional_string(info, "version_date", "CLASSIC_Info")?;
        // Missing, blank, or malformed `default_ignorefile` must NOT reject Main selection:
        // Local Ignore generation and recovery inspect it separately to report
        // `LocalIgnoreDefaultInvalid` / `PreparedLocalIgnoreReset::Unavailable`.
        let default_ignorefile = hash_value(info, "default_ignorefile")
            .and_then(Yaml::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(ToString::to_string);
        (version.to_string(), version_date, default_ignorefile)
    } else if let Some(info_node) = mapping_value(yaml, "CLASSIC_Info") {
        let info = info_node
            .as_hash()
            .ok_or_else(|| "`CLASSIC_Info` must be a mapping".to_string())?;
        let version = parse_optional_string(info, "version", "CLASSIC_Info")?;
        let version_date = parse_optional_string(info, "version_date", "CLASSIC_Info")?;
        let default_ignorefile = hash_value(info, "default_ignorefile")
            .and_then(Yaml::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(ToString::to_string);
        (version, version_date, default_ignorefile)
    } else {
        (String::new(), String::new(), None)
    };

    let mut autoscan_text_by_game = HashMap::new();
    let interface_map = match mapping_value(yaml, "CLASSIC_Interface") {
        None => None,
        Some(node) => Some(
            node.as_hash()
                .ok_or_else(|| "`CLASSIC_Interface` must be a mapping".to_string())?,
        ),
    };
    if let Some(interface) = interface_map {
        for (key, value) in interface {
            if let Some(key_str) = key.as_str()
                && let Some(game_key) = key_str.strip_prefix("autoscan_text_")
            {
                let text = value.as_str().ok_or_else(|| {
                    format!("`CLASSIC_Interface.{key_str}` must be a string when present")
                })?;
                autoscan_text_by_game.insert(game_key.to_string(), text.to_string());
            }
        }
    }
    let help_popup_main = extract_help_popup_main(interface_map);

    let mods_plugin_limit = match mapping_value(yaml, "Mods_Warn") {
        None => String::new(),
        Some(node) => {
            let warn_map = node
                .as_hash()
                .ok_or_else(|| "`Mods_Warn` must be a mapping".to_string())?;
            parse_optional_string(warn_map, "Mods_Plugin_Limit", "Mods_Warn")?
        }
    };

    let classic_records_list = match mapping_value(yaml, "catch_log_records") {
        None => Vec::new(),
        Some(records) => {
            let entries = records
                .as_vec()
                .ok_or_else(|| "`catch_log_records` must be a sequence of strings".to_string())?;
            let mut result = Vec::with_capacity(entries.len());
            for entry in entries {
                let text = entry
                    .as_str()
                    .ok_or_else(|| "`catch_log_records` must contain only strings".to_string())?;
                result.push(text.to_string());
            }
            result
        }
    };

    let simplify_remove_list = match mapping_value(yaml, "exclude_log_records") {
        None => Vec::new(),
        Some(records) => {
            let entries = records
                .as_vec()
                .ok_or_else(|| "`exclude_log_records` must be a sequence of strings".to_string())?;
            let mut result = Vec::with_capacity(entries.len());
            for entry in entries {
                let text = entry
                    .as_str()
                    .ok_or_else(|| "`exclude_log_records` must contain only strings".to_string())?;
                // Removal tests `line.contains(entry)`. An empty entry is contained in every line
                // and a whitespace entry in nearly every line, so one would strip the whole Crash
                // Log when Simplify Logs is on (audit S7).
                if !text.trim().is_empty() {
                    result.push(text.to_string());
                }
            }
            result
        }
    };

    let version_registry = VersionRegistry::from_parsed_yaml(yaml)
        .map(|registry| registry.map(Arc::new))
        .map_err(|source| format!("invalid `Version_Registry` section: {source}"))?;

    Ok(ParsedMainYaml {
        classic_version,
        classic_version_date,
        classic_records_list,
        autoscan_text_by_game,
        mods_plugin_limit,
        simplify_remove_list,
        default_ignorefile,
        help_popup_main,
        version_registry,
    })
}

/// Strictly parse Main YAML Data at a file-role seam (requires `CLASSIC_Info` and release SemVer).
pub(crate) fn parse_main_yaml_strict(yaml: &Yaml) -> Result<ParsedMainYaml, String> {
    parse_main_yaml(yaml, true)
}

/// Parse Main YAML Data for `YamlDataCore::from_yaml_content` (no shippable-role header gate).
fn parse_main_yaml_for_content(yaml: &Yaml) -> Result<ParsedMainYaml, ConfigError> {
    parse_main_yaml(yaml, false).map_err(|message| ConfigError::ParseError {
        context: "Failed to parse main YAML".to_string(),
        message,
    })
}

/// Parse the `Mods_CONF` top-level key strictly in a single pass.
///
/// Pairs are canonicalized to `(min, max)` order (case-insensitive) so that
/// `(A, B)` and `(B, A)` are treated as the same logical conflict; duplicate
/// pairs remain non-fatal and are skipped with a warning log.
fn parse_mods_conf_strict(game_data: &Yaml) -> Result<Vec<ModConflictEntry>, String> {
    let Some(entries) = parse_optional_sequence_section(game_data, "Mods_CONF", None)? else {
        return Ok(Vec::new());
    };

    let mut result = Vec::with_capacity(entries.len());
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();

    for (index, entry_yaml) in entries.iter().enumerate() {
        let context = format!("Mods_CONF[{index}]");
        let map = require_entry_mapping(entry_yaml, "Mods_CONF", index)?;

        let mod_a = parse_required_non_empty_string_trimmed(map, "mod_a", &context)?;
        let mod_b = parse_required_non_empty_string_trimmed(map, "mod_b", &context)?;
        let name_a = parse_required_non_empty_string_trimmed(map, "name_a", &context)?;
        let name_b = parse_required_non_empty_string_trimmed(map, "name_b", &context)?;
        let description = parse_required_non_empty_string_trimmed(map, "description", &context)?;
        let fix = parse_optional_non_empty_string_trimmed(map, "fix", &context)?;
        let link = parse_optional_non_empty_string_trimmed(map, "link", &context)?;

        let canonical = {
            let a_lower = mod_a.to_lowercase();
            let b_lower = mod_b.to_lowercase();
            if a_lower <= b_lower {
                (a_lower, b_lower)
            } else {
                (b_lower, a_lower)
            }
        };

        if !seen_pairs.insert(canonical) {
            log::warn!(
                "Skipping duplicate Mods_CONF[{}]: pair ({}, {}) already defined",
                index,
                mod_a,
                mod_b
            );
            continue;
        }

        result.push(ModConflictEntry {
            mod_a,
            mod_b,
            name_a,
            name_b,
            description,
            fix,
            link,
        });
    }

    Ok(result)
}

/// Parse the `Mods_CORE` YAML section strictly in a single pass.
fn parse_mods_core_strict(game_data: &Yaml) -> Result<Vec<CoreModEntry>, String> {
    let Some(entries) = parse_optional_sequence_section(game_data, "Mods_CORE", None)? else {
        return Ok(Vec::new());
    };

    let mut result = Vec::with_capacity(entries.len());

    for (index, entry_yaml) in entries.iter().enumerate() {
        let context = format!("Mods_CORE[{index}]");
        let map = require_entry_mapping(entry_yaml, "Mods_CORE", index)?;

        let detect = parse_required_non_empty_string_trimmed(map, "detect", &context)?;
        let name = parse_required_non_empty_string_trimmed(map, "name", &context)?;
        let description = parse_required_non_empty_string_trimmed(map, "description", &context)?;
        let gpu = parse_optional_non_empty_string_trimmed(map, "gpu", &context)?;
        let gpu_mismatch_warning =
            parse_optional_non_empty_string_trimmed(map, "gpu_mismatch_warning", &context)?;

        let exclude_when = match hash_value(map, "exclude_when") {
            None => None,
            Some(exclude_node) => {
                let exclude_map = exclude_node
                    .as_hash()
                    .ok_or_else(|| format!("`{context}.exclude_when` must be a mapping"))?;
                match hash_value(exclude_map, "plugin_any") {
                    None => None,
                    Some(plugin_any_node) => {
                        let plugins = parse_trimmed_non_empty_string_sequence(
                            plugin_any_node,
                            &format!("{context}.exclude_when.plugin_any"),
                            false,
                        )?;
                        Some(CoreModExclude::PluginAny(plugins))
                    }
                }
            }
        };

        result.push(CoreModEntry {
            detect,
            name,
            description,
            gpu,
            gpu_mismatch_warning,
            exclude_when,
        });
    }

    Ok(result)
}

/// Parse one structured mod-solution section (`Mods_FREQ` or `Mods_SOLU`) strictly in a single pass.
fn parse_mod_solution_section_strict(
    game_data: &Yaml,
    section: &'static str,
) -> Result<Vec<ModSolutionEntry>, String> {
    let Some(entries) =
        parse_optional_sequence_section(game_data, section, Some("structured entries"))?
    else {
        return Ok(Vec::new());
    };

    let mut result = Vec::with_capacity(entries.len());

    for (index, entry_yaml) in entries.iter().enumerate() {
        let context = format!("{section}[{index}]");
        let map = require_entry_mapping(entry_yaml, section, index)?;

        let id = parse_required_non_empty_string_trimmed(map, "id", &context)?;
        let name = parse_required_non_empty_string_trimmed(map, "name", &context)?;
        let description = parse_required_non_empty_string_trimmed(map, "description", &context)?;

        let criteria_map = hash_value(map, "criteria")
            .and_then(Yaml::as_hash)
            .ok_or_else(|| format!("`{context}.criteria` must be a mapping"))?;
        let criteria = match (
            hash_value(criteria_map, "any"),
            hash_value(criteria_map, "all"),
        ) {
            (Some(value), None) => {
                ModSolutionCriteria::Any(parse_trimmed_non_empty_string_sequence(
                    value,
                    &format!("{context}.criteria.any"),
                    true,
                )?)
            }
            (None, Some(value)) => {
                ModSolutionCriteria::All(parse_trimmed_non_empty_string_sequence(
                    value,
                    &format!("{context}.criteria.all"),
                    true,
                )?)
            }
            _ => {
                return Err(format!(
                    "`{context}.criteria` must define exactly one of `any` or `all`"
                ));
            }
        };

        let exceptions = match hash_value(map, "exceptions") {
            None => Vec::new(),
            Some(value) => parse_trimmed_non_empty_string_sequence(
                value,
                &format!("{context}.exceptions"),
                false,
            )?,
        };

        result.push(ModSolutionEntry {
            id,
            criteria,
            exceptions,
            name,
            description,
        });
    }

    Ok(result)
}

/// Parse `Crashlog_Error_Check` rules strictly in a single pass.
fn parse_suspect_error_rules_strict(game_data: &Yaml) -> Result<Vec<SuspectErrorRule>, String> {
    let Some(entries) =
        parse_optional_sequence_section(game_data, "Crashlog_Error_Check", Some("rule objects"))?
    else {
        return Ok(Vec::new());
    };

    let mut result = Vec::with_capacity(entries.len());

    for (index, entry_yaml) in entries.iter().enumerate() {
        let context = format!("Crashlog_Error_Check[{index}]");
        let map = require_entry_mapping(entry_yaml, "Crashlog_Error_Check", index)?;

        let id = parse_required_non_empty_string_trimmed(map, "id", &context)?;
        let name = parse_required_non_empty_string_trimmed(map, "name", &context)?;
        let severity = parse_severity(map, &context)?;
        let values = hash_value(map, "main_error_contains_any")
            .ok_or_else(|| format!("`{context}.main_error_contains_any` is required"))?;
        let main_error_contains_any = parse_trimmed_non_empty_string_sequence(
            values,
            &format!("{context}.main_error_contains_any"),
            true,
        )?;

        result.push(SuspectErrorRule {
            id,
            name,
            severity,
            main_error_contains_any,
        });
    }

    Ok(result)
}

/// Parse `Crashlog_Stack_Check` rules strictly in a single pass.
fn parse_suspect_stack_rules_strict(game_data: &Yaml) -> Result<Vec<SuspectStackRule>, String> {
    let Some(entries) =
        parse_optional_sequence_section(game_data, "Crashlog_Stack_Check", Some("rule objects"))?
    else {
        return Ok(Vec::new());
    };

    let mut result = Vec::with_capacity(entries.len());

    for (index, entry_yaml) in entries.iter().enumerate() {
        let context = format!("Crashlog_Stack_Check[{index}]");
        let map = require_entry_mapping(entry_yaml, "Crashlog_Stack_Check", index)?;

        let id = parse_required_non_empty_string_trimmed(map, "id", &context)?;
        let name = parse_required_non_empty_string_trimmed(map, "name", &context)?;
        let severity = parse_severity(map, &context)?;

        let parse_optional_rule_list = |key: &str| -> Result<Vec<String>, String> {
            match hash_value(map, key) {
                None => Ok(Vec::new()),
                Some(values) => parse_trimmed_non_empty_string_sequence(
                    values,
                    &format!("{context}.{key}"),
                    false,
                ),
            }
        };

        let main_error_required_any = parse_optional_rule_list("main_error_required_any")?;
        let main_error_optional_any = parse_optional_rule_list("main_error_optional_any")?;
        let stack_contains_any = parse_optional_rule_list("stack_contains_any")?;
        let exclude_if_stack_contains_any =
            parse_optional_rule_list("exclude_if_stack_contains_any")?;

        let stack_contains_at_least = match hash_value(map, "stack_contains_at_least") {
            None => Vec::new(),
            Some(count_rules) => {
                let rules = count_rules.as_vec().ok_or_else(|| {
                    format!("`{context}.stack_contains_at_least` must be a sequence")
                })?;
                let mut parsed_rules = Vec::with_capacity(rules.len());
                for (rule_index, rule) in rules.iter().enumerate() {
                    let rule_context = format!("{context}.stack_contains_at_least[{rule_index}]");
                    let rule_map = require_entry_mapping(
                        rule,
                        &format!("{context}.stack_contains_at_least"),
                        rule_index,
                    )?;
                    let substring = parse_required_non_empty_string_trimmed(
                        rule_map,
                        "substring",
                        &rule_context,
                    )?;
                    let count = match hash_value(rule_map, "count") {
                        Some(Yaml::Integer(value)) if *value > 0 => usize::try_from(*value)
                            .map_err(|_| {
                                format!("`{rule_context}.count` must be a positive integer")
                            })?,
                        Some(Yaml::String(value)) => value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|parsed| *parsed > 0)
                            .ok_or_else(|| {
                                format!("`{rule_context}.count` must be a positive integer")
                            })?,
                        _ => {
                            return Err(format!(
                                "`{rule_context}.count` must be a positive integer"
                            ));
                        }
                    };
                    parsed_rules.push(SuspectStackCountRule { substring, count });
                }
                parsed_rules
            }
        };

        result.push(SuspectStackRule {
            id,
            name,
            severity,
            main_error_required_any,
            main_error_optional_any,
            stack_contains_any,
            exclude_if_stack_contains_any,
            stack_contains_at_least,
        });
    }

    Ok(result)
}

/// Parse game YAML Data in a single strict pass.
///
/// When `require_fallout4_role` is true (file-role seams: `installed_yaml_data` and
/// `explicit_yaml_data`), `Game_Info` and a Fallout 4 `Game_Info.Main_Root_Name` are required.
/// When false (`YamlDataCore::from_yaml_content`), sparse or non-Fallout 4 snippets remain
/// accepted while every present section is parsed with the exact same strict rules.
fn parse_game_yaml(yaml: &Yaml, require_fallout4_role: bool) -> Result<ParsedGameYaml, String> {
    let info_map = if require_fallout4_role {
        Some(
            mapping_value(yaml, "Game_Info")
                .and_then(Yaml::as_hash)
                .ok_or_else(|| {
                    "required `Game_Info` mapping is missing or malformed".to_string()
                })?,
        )
    } else {
        match mapping_value(yaml, "Game_Info") {
            None => None,
            Some(node) => Some(
                node.as_hash()
                    .ok_or_else(|| "`Game_Info` must be a mapping".to_string())?,
            ),
        }
    };

    let (
        game_root_name,
        crashgen_name,
        crashgen_latest_og,
        xse_acronym,
        game_version,
        crashgen_ignore,
        crashgen_ignore_is_configured,
    ) = if let Some(info) = info_map {
        let game_root_name = if require_fallout4_role {
            let root_name = hash_value(info, "Main_Root_Name")
                .and_then(Yaml::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    "required `Game_Info.Main_Root_Name` string is missing or empty".to_string()
                })?;
            // Checked-in and legacy fixtures use both `Fallout 4` and `Fallout4`.
            let normalized: String = root_name
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .map(|character| character.to_ascii_lowercase())
                .collect();
            if normalized != "fallout4" {
                return Err(format!(
                    "`Game_Info.Main_Root_Name` identifies `{root_name}`, expected the Fallout 4 data role"
                ));
            }
            root_name.to_string()
        } else {
            parse_optional_non_empty_string_raw(info, "Main_Root_Name", "Game_Info")?
                .unwrap_or_default()
        };

        let crashgen_name =
            parse_optional_non_empty_string_raw(info, "CRASHGEN_LogName", "Game_Info")?
                .unwrap_or_default();
        let crashgen_latest_og =
            parse_optional_non_empty_string_raw(info, "CRASHGEN_LatestVer", "Game_Info")?
                .unwrap_or_default();
        let xse_acronym = parse_optional_non_empty_string_raw(info, "XSE_Acronym", "Game_Info")?
            .unwrap_or_default();
        let game_version = parse_optional_non_empty_string_raw(info, "GameVersion", "Game_Info")?
            .unwrap_or_default();
        let (crashgen_ignore, crashgen_ignore_is_configured) =
            match hash_value(info, "CRASHGEN_Ignore") {
                None => (Vec::new(), false),
                Some(value) => (
                    parse_string_sequence_raw(value, "Game_Info.CRASHGEN_Ignore", true)?,
                    true,
                ),
            };
        (
            game_root_name,
            crashgen_name,
            crashgen_latest_og,
            xse_acronym,
            game_version,
            crashgen_ignore,
            crashgen_ignore_is_configured,
        )
    } else {
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
        )
    };

    let (warn_noplugins, warn_outdated) = match mapping_value(yaml, "Warnings_CRASHGEN") {
        None => (String::new(), String::new()),
        Some(node) => {
            let warnings = node
                .as_hash()
                .ok_or_else(|| "`Warnings_CRASHGEN` must be a mapping".to_string())?;
            let warn_noplugins = parse_optional_non_empty_string_raw(
                warnings,
                "Warn_NOPlugins",
                "Warnings_CRASHGEN",
            )?
            .unwrap_or_default();
            let warn_outdated = parse_optional_non_empty_string_raw(
                warnings,
                "Warn_Outdated",
                "Warnings_CRASHGEN",
            )?
            .unwrap_or_default();
            (warn_noplugins, warn_outdated)
        }
    };

    let parse_optional_top_level_list = |key: &str| -> Result<Vec<String>, String> {
        match mapping_value(yaml, key) {
            None => Ok(Vec::new()),
            Some(value) => parse_string_sequence_raw(value, key, true),
        }
    };

    let classic_game_hints = parse_optional_top_level_list("Game_Hints")?;
    let game_ignore_plugins = parse_optional_top_level_list("Crashlog_Plugins_Exclude")?;
    let game_ignore_records = parse_optional_top_level_list("Crashlog_Records_Exclude")?;

    let game_mods_conf = parse_mods_conf_strict(yaml)?;
    let game_mods_core = parse_mods_core_strict(yaml)?;
    let game_mods_freq = parse_mod_solution_section_strict(yaml, "Mods_FREQ")?;
    let game_mods_solu = parse_mod_solution_section_strict(yaml, "Mods_SOLU")?;
    let suspect_error_rules = parse_suspect_error_rules_strict(yaml)?;
    let suspect_stack_rules = parse_suspect_stack_rules_strict(yaml)?;
    let crashgen_registry = parse_crashgen_registry(yaml)?;

    Ok(ParsedGameYaml {
        game_root_name,
        crashgen_name,
        crashgen_latest_og,
        xse_acronym,
        game_version,
        crashgen_ignore,
        crashgen_ignore_is_configured,
        warn_noplugins,
        warn_outdated,
        classic_game_hints,
        game_ignore_plugins,
        game_ignore_records,
        game_mods_conf,
        game_mods_core,
        game_mods_freq,
        game_mods_solu,
        suspect_error_rules,
        suspect_stack_rules,
        crashgen_registry,
    })
}

/// Strictly parse game YAML Data at a file-role seam (requires `Game_Info` and Fallout 4 role).
pub(crate) fn parse_game_yaml_strict(yaml: &Yaml) -> Result<ParsedGameYaml, String> {
    parse_game_yaml(yaml, true)
}

/// Parse game YAML Data for `YamlDataCore::from_yaml_content` (no Fallout 4 role gate).
fn parse_game_yaml_for_content(yaml: &Yaml) -> Result<ParsedGameYaml, ConfigError> {
    parse_game_yaml(yaml, false).map_err(|message| ConfigError::ParseError {
        context: "Failed to parse game YAML".to_string(),
        message,
    })
}

/// Parse Local Ignore YAML Data for `game_key` in a single strict pass.
fn parse_ignore_yaml(
    yaml: &Yaml,
    game_key: &str,
    require_key: bool,
) -> Result<ParsedIgnoreYaml, String> {
    let key = format!("CLASSIC_Ignore_{game_key}");
    let Some(value) = mapping_value(yaml, &key) else {
        if require_key {
            return Err(format!("required `{key}` sequence is missing or malformed"));
        }
        return Ok(ParsedIgnoreYaml::default());
    };
    let Some(entries) = value.as_vec() else {
        return Err(format!("required `{key}` sequence is missing or malformed"));
    };
    let mut ignore_list = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(text) = entry.as_str() else {
            return Err(format!("`{key}` must contain only strings"));
        };
        ignore_list.push(text.to_string());
    }
    Ok(ParsedIgnoreYaml { ignore_list })
}

/// Strictly parse Local Ignore YAML Data at a file-role seam (requires `CLASSIC_Ignore_<game>`).
pub(crate) fn parse_ignore_yaml_strict(
    yaml: &Yaml,
    game_key: &str,
) -> Result<ParsedIgnoreYaml, String> {
    parse_ignore_yaml(yaml, game_key, true)
}

/// Parse Local Ignore YAML Data for `YamlDataCore::from_yaml_content` (absent key defaults empty).
fn parse_ignore_yaml_for_content(
    yaml: &Yaml,
    game_key: &str,
) -> Result<ParsedIgnoreYaml, ConfigError> {
    parse_ignore_yaml(yaml, game_key, false).map_err(|message| ConfigError::ParseError {
        context: "Failed to parse ignore YAML".to_string(),
        message,
    })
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

fn map_settings_error(
    parse_context: &str,
    empty_context: &str,
    error: SettingsError,
) -> ConfigError {
    match error {
        SettingsError::YamlParseError { message, .. } => ConfigError::ParseError {
            context: parse_context.to_string(),
            message,
        },
        SettingsError::InvalidYamlStructure {
            source,
            index,
            found,
        } => ConfigError::ParseError {
            context: parse_context.to_string(),
            message: format!(
                "Invalid YAML structure in {}: document {} must be a mapping, found {}",
                source, index, found
            ),
        },
        SettingsError::EmptyDocument { .. } => {
            ConfigError::EmptyDocument(empty_context.to_string())
        }
    }
}

pub(crate) fn parse_and_merge_yaml_content(
    source_label: &str,
    empty_label: &str,
    content: &str,
) -> Result<Yaml, ConfigError> {
    let docs = parse_yaml_content(source_label, content).map_err(|error| {
        map_settings_error(
            &format!("Failed to parse {source_label}"),
            empty_label,
            error,
        )
    })?;

    merge_yaml_documents(source_label, &docs).map_err(|error| {
        map_settings_error(
            &format!("Failed to parse {source_label}"),
            empty_label,
            error,
        )
    })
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
    /// Converted to `CrashgenRegistry` by `build_analysis_config_from_yaml` in
    /// `classic-scanlog-core`.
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
