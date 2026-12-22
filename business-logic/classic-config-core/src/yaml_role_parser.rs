//! Crate-internal strict single-pass `&yaml_rust2::Yaml` role parsers.
//!
//! Main, game, and Local Ignore YAML Data documents are each parsed once directly
//! from `&Yaml` into typed crate-internal records (`ParsedMainYaml`, `ParsedGameYaml`,
//! `ParsedIgnoreYaml`), which `YamlDataCore::from_parsed` assembles infallibly.

use crate::crashgen_registry_yaml::parse_crashgen_registry;
use crate::yamldata::{
    ConfigError, CoreModEntry, CoreModExclude, CrashgenEntryRaw, ModConflictEntry,
    ModSolutionCriteria, ModSolutionEntry, SuspectErrorRule, SuspectStackCountRule,
    SuspectStackRule,
};
use classic_shared_core::yaml::{SettingsError, merge_yaml_documents, parse_yaml_content};
use classic_version_registry_core::VersionRegistry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use yaml_rust2::Yaml;
use yaml_rust2::yaml::Hash;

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

/// Look up a string-keyed field inside a `yaml_rust2::yaml::Hash`.
pub(crate) fn yaml_hash_get<'a>(mapping: &'a Hash, key: &str) -> Option<&'a Yaml> {
    mapping
        .iter()
        .find_map(|(candidate, value)| (candidate.as_str() == Some(key)).then_some(value))
}

fn mapping_value<'a>(yaml: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    yaml_hash_get(yaml.as_hash()?, key)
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

fn parse_optional_string(mapping: &Hash, key: &str, context: &str) -> Result<String, String> {
    match yaml_hash_get(mapping, key) {
        None => Ok(String::new()),
        Some(value) => value
            .as_str()
            .map(ToString::to_string)
            .ok_or_else(|| format!("`{context}.{key}` must be a string when present")),
    }
}

fn parse_optional_non_empty_string_raw(
    mapping: &Hash,
    key: &str,
    context: &str,
) -> Result<Option<String>, String> {
    match yaml_hash_get(mapping, key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| format!("`{context}.{key}` must be a non-empty string when present")),
    }
}

fn parse_optional_non_empty_string_trimmed(
    mapping: &Hash,
    key: &str,
    context: &str,
) -> Result<Option<String>, String> {
    match yaml_hash_get(mapping, key) {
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
    mapping: &Hash,
    key: &str,
    context: &str,
) -> Result<String, String> {
    yaml_hash_get(mapping, key)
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

fn parse_severity(mapping: &Hash, context: &str) -> Result<i32, String> {
    match yaml_hash_get(mapping, "severity") {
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
) -> Result<&'a Hash, String> {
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
fn extract_help_popup_main(interface: Option<&Hash>) -> Result<String, String> {
    let Some(interface) = interface else {
        return Err("required `CLASSIC_Interface.help_popup_main` string is missing".to_string());
    };
    let Some(help_node) = yaml_hash_get(interface, "help_popup_main") else {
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
        let version = yaml_hash_get(info, "version")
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
        let default_ignorefile = yaml_hash_get(info, "default_ignorefile")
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
        let default_ignorefile = yaml_hash_get(info, "default_ignorefile")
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
pub(crate) fn parse_main_yaml_for_content(yaml: &Yaml) -> Result<ParsedMainYaml, ConfigError> {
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

        let exclude_when = match yaml_hash_get(map, "exclude_when") {
            None => None,
            Some(exclude_node) => {
                let exclude_map = exclude_node
                    .as_hash()
                    .ok_or_else(|| format!("`{context}.exclude_when` must be a mapping"))?;
                match yaml_hash_get(exclude_map, "plugin_any") {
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

        let criteria_map = yaml_hash_get(map, "criteria")
            .and_then(Yaml::as_hash)
            .ok_or_else(|| format!("`{context}.criteria` must be a mapping"))?;
        let criteria = match (
            yaml_hash_get(criteria_map, "any"),
            yaml_hash_get(criteria_map, "all"),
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

        let exceptions = match yaml_hash_get(map, "exceptions") {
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
        let values = yaml_hash_get(map, "main_error_contains_any")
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
            match yaml_hash_get(map, key) {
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

        let stack_contains_at_least = match yaml_hash_get(map, "stack_contains_at_least") {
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
                    let count = match yaml_hash_get(rule_map, "count") {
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
            let root_name = yaml_hash_get(info, "Main_Root_Name")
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
            match yaml_hash_get(info, "CRASHGEN_Ignore") {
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
pub(crate) fn parse_game_yaml_for_content(yaml: &Yaml) -> Result<ParsedGameYaml, ConfigError> {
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
pub(crate) fn parse_ignore_yaml_for_content(
    yaml: &Yaml,
    game_key: &str,
) -> Result<ParsedIgnoreYaml, ConfigError> {
    parse_ignore_yaml(yaml, game_key, false).map_err(|message| ConfigError::ParseError {
        context: "Failed to parse ignore YAML".to_string(),
        message,
    })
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
