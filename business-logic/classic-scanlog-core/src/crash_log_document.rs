//! Stateless Crash Log document parsing and document-intrinsic fact extraction.
//!
//! Consolidates Crash Log line reformatting, anchor-first 8-section segmentation,
//! header normalization, Crashgen settings extraction, module extraction, load-order
//! plugin parsing, game-aware `[FF]` plugin-limit classification, and ASCII
//! case-insensitive GPU vendor detection into one pure, crate-private boundary
//! (ADR-0021).

use crate::autoscan_report_contribution_collector::AutoscanReportCollectionInput;
use crate::version::{self, is_fake_bot_compatible_buffout_version};
use classic_config_core::{ConfigLayout, CrashgenSettingsSnapshot};
use classic_version_registry_core::{GameVersion as RegistryGameVersion, get_version_registry};
use indexmap::IndexMap;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// Pattern for Crashgen header lines like "Addictol v1.0.0".
static CRASHGEN_HEADER_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z][A-Za-z0-9 _.\-]{1,80}\s+v\d+\.\d+(?:\.\d+){0,2}\b")
        .expect("CRASHGEN_HEADER_PATTERN static regex must compile")
});

/// Pattern matching Crash Log plugin lines like `[00] Fallout4.esm` or `[FE:001] Light.esl`.
static PLUGIN_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*\[(FE:([0-9A-F]{3})|[0-9A-F]{2})\]\s*(.+?(?:\.es[pml])+)")
        .expect("PLUGIN_PATTERN static regex must compile")
});

const PLUGIN_LIMIT_MARKER: &str = "[FF]";

/// Pattern to extract DLL module filenames, ignoring trailing version strings.
static MODULE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(.*?\.dll)\s*v?.*").expect("MODULE_PATTERN static regex must compile")
});

/// Caller-supplied options for pure Crash Log document parsing.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ParseOptions<'a> {
    /// Whether Simplify Logs line removal is enabled.
    pub(crate) simplify_logs: bool,
    /// Substrings whose containing lines are removed when Simplify Logs is enabled.
    pub(crate) remove_list: &'a [String],
    /// Game identifier used for Version Registry lookup (normalized internally).
    pub(crate) registry_game_id: &'a str,
    /// Fallback game version string used when the Crash Log header omits one.
    pub(crate) fallback_game_version: &'a str,
    /// Fallback VR game version string used when the header version is not directly matched.
    pub(crate) fallback_game_version_vr: &'a str,
    /// Fallback Crashgen version string used when the Crash Log header omits one.
    pub(crate) fallback_crashgen_version: &'a str,
}

/// Normalized header facts extracted from a Crash Log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CrashLogHeader {
    /// Normalized raw game-version line from the Crash Log header, empty when absent.
    pub(crate) game_version: String,
    /// Parsed registry-compatible game version derived from `game_version`.
    pub(crate) parsed_game_version: Option<RegistryGameVersion>,
    /// Normalized raw Crashgen-version line from the Crash Log header, empty when absent.
    pub(crate) crashgen_version: String,
    /// Parsed `(major, minor, patch)` Crashgen version tuple, `None` when absent or `0.0.0`.
    pub(crate) parsed_crashgen_version: Option<(u32, u32, u32)>,
    /// Normalized main error line with leading quote/BOM noise stripped and `|` converted to `\n`.
    pub(crate) main_error: String,
}

/// Typed classification of the `[FF]` plugin-limit marker in a Crash Log's `PLUGINS:` section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PluginLimitStatus {
    /// No `[FF]` marker appeared in the plugin list (or `PLUGINS:` had no lines).
    NotPresent,
    /// `[FF]` appeared on a game version (`OG`, `VR`, or `AE`) where it indicates the plugin limit.
    Triggered,
    /// `[FF]` appeared on Fallout 4 `NG` with a pre-1.37 Crashgen where the check is disabled.
    DisabledForPre137Ng,
    /// `[FF]` appeared on `NG` with Crashgen `>= 1.37.0` or an unrecognized/non-applicable game.
    NotApplicable,
}

/// Detected primary GPU vendor from the `SYSTEM SPECS:` `GPU #1` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GpuVendor {
    /// AMD graphics hardware.
    Amd,
    /// Nvidia graphics hardware.
    Nvidia,
    /// Intel graphics hardware.
    Intel,
}

impl GpuVendor {
    /// Returns the lowercase vendor identifier consumed by Mod Guidance.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Amd => "amd",
            Self::Nvidia => "nvidia",
            Self::Intel => "intel",
        }
    }
}

/// Complete typed result of parsing one Crash Log document.
#[derive(Clone, Debug)]
pub(crate) struct ParsedCrashLog {
    /// Reformatted lines with Simplify Logs removals and `PLUGINS:` bracket zero-padding applied.
    pub(crate) processed_lines: Vec<String>,
    /// Whether the Crash Log carries a non-blank `PROBABLE CALL STACK:` or `STACK:` trace.
    pub(crate) has_stack_trace: bool,
    /// Normalized header facts.
    pub(crate) header: CrashLogHeader,
    /// Whether the Crash Log reflects Addictol's fake bot-compatible Buffout mode.
    pub(crate) fake_bot_compatible_mode: bool,
    /// Detected Crashgen configuration layout derived from header game-version presence.
    pub(crate) config_layout: ConfigLayout,
    /// Combined `PROBABLE CALL STACK:`, `REGISTERS:`, and `STACK:` lines.
    pub(crate) combined_crash_lines: Vec<String>,
    /// `combined_crash_lines` joined with `\n`.
    pub(crate) combined_crash_text: String,
    /// Section-aware Crashgen settings parsed from lines before `SYSTEM SPECS:`.
    pub(crate) crashgen_settings: CrashgenSettingsSnapshot,
    /// Lowercased loaded DLL filenames from both `MODULES:` and `XSE_MODULES:`.
    pub(crate) loaded_modules: HashSet<String>,
    /// Load-order plugins in first-seen order (`None` when `PLUGINS:` had no lines).
    pub(crate) plugins: Option<IndexMap<String, String>>,
    /// Game-aware classification of the `[FF]` plugin-limit marker.
    pub(crate) plugin_limit: PluginLimitStatus,
    /// ASCII case-insensitive GPU vendor from `GPU #1` in `SYSTEM SPECS:`.
    pub(crate) gpu_vendor: Option<GpuVendor>,
}

impl ParsedCrashLog {
    /// Projects this parsed Crash Log into the borrowed input expected by semantic collection.
    pub(crate) fn as_collection_input(&self) -> AutoscanReportCollectionInput<'_> {
        AutoscanReportCollectionInput {
            crashgen_settings: &self.crashgen_settings,
            xse_modules: &self.loaded_modules,
            crashgen_version: self.header.parsed_crashgen_version,
            config_layout: self.config_layout,
            fake_bot_compatible_mode: self.fake_bot_compatible_mode,
            main_error: &self.header.main_error,
            combined_crash_text: &self.combined_crash_text,
            combined_crash_lines: &self.combined_crash_lines,
            gpu_vendor: self.gpu_vendor.map(GpuVendor::as_str),
            plugins: self.plugins.as_ref(),
        }
    }
}

/// Normalizes a runtime game identifier into the shared Version Registry game key.
pub(crate) fn normalize_registry_game_id(game: &str) -> &str {
    if game.eq_ignore_ascii_case("Fallout4VR") {
        "Fallout4"
    } else {
        game
    }
}

/// Borrowed 8-section view produced by anchor-first segmentation.
#[derive(Default)]
struct RawSections<'a> {
    settings: Vec<&'a str>,
    system: Vec<&'a str>,
    callstack: Vec<&'a str>,
    modules: Vec<&'a str>,
    xse_modules: Vec<&'a str>,
    plugins: Vec<&'a str>,
    registers: Vec<&'a str>,
    stack_dump: Vec<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Settings,
    System,
    Callstack,
    Modules,
    XseModules,
    Plugins,
    Registers,
    StackDump,
}

fn match_game_anchor(trimmed: &str) -> Option<Section> {
    if trimmed.starts_with("SYSTEM SPECS:") {
        Some(Section::System)
    } else if trimmed.starts_with("PROBABLE CALL STACK:") {
        Some(Section::Callstack)
    } else if trimmed.starts_with("MODULES:") {
        Some(Section::Modules)
    } else if trimmed.starts_with("PLUGINS:") {
        Some(Section::Plugins)
    } else if trimmed.starts_with("REGISTERS:") {
        Some(Section::Registers)
    } else if trimmed.starts_with("STACK:") {
        Some(Section::StackDump)
    } else {
        None
    }
}

fn is_game_anchor(trimmed: &str) -> bool {
    match_game_anchor(trimmed).is_some()
}

fn is_xse_subheader(trimmed: &str) -> bool {
    if trimmed.is_empty() || is_game_anchor(trimmed) {
        return false;
    }
    if trimmed.starts_with('[') {
        return true;
    }
    if let Some(colon_pos) = trimmed.rfind(':') {
        let after_colon = trimmed[colon_pos + 1..].trim();
        if after_colon.is_empty() {
            let before_colon_trimmed = trimmed[..colon_pos].trim();
            return before_colon_trimmed.len() >= 2
                && before_colon_trimmed.starts_with(|c: char| c.is_ascii_uppercase())
                && before_colon_trimmed
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ');
        }
    }
    false
}

fn segment_lines<'a>(lines: &[&'a str]) -> RawSections<'a> {
    let mut sections = RawSections::default();
    let mut current_section = Section::Settings;
    let mut xse_subheader_found = false;

    for &line in lines {
        let trimmed = line.trim();

        if let Some(section) = match_game_anchor(trimmed) {
            current_section = section;
            if section == Section::Modules {
                xse_subheader_found = false;
            }
            continue;
        }

        if current_section == Section::Modules && !xse_subheader_found && is_xse_subheader(trimmed)
        {
            xse_subheader_found = true;
            current_section = Section::XseModules;
            continue;
        }

        match current_section {
            Section::Settings => sections.settings.push(line),
            Section::System => sections.system.push(line),
            Section::Callstack => sections.callstack.push(line),
            Section::Modules => sections.modules.push(line),
            Section::XseModules => sections.xse_modules.push(line),
            Section::Plugins => sections.plugins.push(line),
            Section::Registers => sections.registers.push(line),
            Section::StackDump => sections.stack_dump.push(line),
        }
    }

    sections
}

fn parse_crashgen_settings_snapshot(lines: &[&str]) -> CrashgenSettingsSnapshot {
    let mut snapshot = CrashgenSettingsSnapshot::new();
    let mut current_section: Option<String> = None;

    for &line in lines {
        let line = line.trim();
        if line.starts_with('[') {
            current_section = Some(line.to_string());
            continue;
        }

        let Some((key, value)) = line.split_once(':') else {
            continue;
        };

        match current_section.as_deref() {
            Some(section) => snapshot.insert(section, key, value.trim().to_string()),
            None => snapshot.insert_unscoped(key, value.trim().to_string()),
        }
    }

    snapshot
}

fn extract_module_names<'a, I>(module_lines: I) -> HashSet<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut result = HashSet::new();

    for line in module_lines {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }

        if let Some(captures) = MODULE_PATTERN.captures(text) {
            if let Some(module_name) = captures.get(1) {
                result.insert(module_name.as_str().to_lowercase());
            }
        } else {
            result.insert(text.to_lowercase());
        }
    }

    result
}

fn reformat_lines(raw_lines: &[&str], simplify_logs: bool, remove_list: &[String]) -> Vec<String> {
    let plugins_start = raw_lines
        .iter()
        .rposition(|line| line.starts_with("PLUGINS:"))
        .map_or(0, |header| header + 1);

    let should_simplify = simplify_logs && !remove_list.is_empty();

    let mut processed_lines = Vec::with_capacity(raw_lines.len());
    for (index, &line) in raw_lines.iter().enumerate() {
        if should_simplify
            && remove_list
                .iter()
                .any(|remove_str| line.contains(remove_str.as_str()))
        {
            continue;
        }

        if index >= plugins_start
            && let Some((indent, rest)) = line.split_once('[')
            && let Some((fid, name)) = rest.split_once(']')
            && fid.contains(' ')
        {
            processed_lines.push(format!("{indent}[{}]{name}", fid.replace(' ', "0")));
        } else {
            processed_lines.push(line.to_string());
        }
    }

    processed_lines
}

fn sections_have_stack_trace(sections: &RawSections<'_>) -> bool {
    sections
        .callstack
        .iter()
        .chain(sections.stack_dump.iter())
        .any(|line| !line.trim().is_empty())
}

fn normalize_header_line(line: &str) -> &str {
    line.trim()
        .trim_start_matches(|c: char| {
            matches!(
                c,
                '`' | '\'' | '"' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}' | '\u{FEFF}'
            )
        })
        .trim_start()
}

fn is_game_version_line(normalized: &str) -> bool {
    normalized.starts_with("Fallout 4 v")
        || normalized.starts_with("Fallout 4 VR v")
        || normalized.starts_with("Skyrim Special Edition v")
        || normalized.starts_with("Skyrim SE v")
        || normalized.starts_with("Skyrim VR v")
}

fn is_crashgen_version_line(normalized: &str) -> bool {
    if normalized.is_empty() || is_game_version_line(normalized) {
        return false;
    }

    if normalized.starts_with("Unhandled exception")
        || normalized.starts_with('[')
        || normalized.starts_with('\t')
    {
        return false;
    }

    normalized.contains("Crash Log")
        || normalized.contains("Crash Logger")
        || normalized.contains("Buffout")
        || normalized.contains("Crashgen")
        || normalized.contains("Trainwreck")
        || normalized.contains("Addictol")
        || CRASHGEN_HEADER_PATTERN.is_match(normalized)
}

fn parse_registry_game_version(version_str: &str) -> Option<RegistryGameVersion> {
    let parsed = version::parse_or_default(version_str);
    if parsed.major == 0 && parsed.minor == 0 && parsed.patch == 0 {
        return None;
    }

    let major = u32::try_from(parsed.major).ok()?;
    let minor = u32::try_from(parsed.minor).ok()?;
    let patch = u32::try_from(parsed.patch).ok()?;
    Some(RegistryGameVersion::new(major, minor, patch, 0))
}

fn parse_header(processed_lines: &[String]) -> CrashLogHeader {
    let mut game_version: Option<String> = None;
    let mut crashgen_version: Option<String> = None;
    let mut main_error: Option<String> = None;

    for line in processed_lines.iter().take(50) {
        let normalized = normalize_header_line(line);

        if game_version.is_none() && is_game_version_line(normalized) {
            game_version = Some(normalized.to_string());
        }

        if crashgen_version.is_none() && is_crashgen_version_line(normalized) {
            crashgen_version = Some(normalized.to_string());
        }

        if main_error.is_none() && normalized.starts_with("Unhandled exception") {
            main_error = Some(normalized.replacen('|', "\n", 1));
        }

        if game_version.is_some() && crashgen_version.is_some() && main_error.is_some() {
            break;
        }
    }

    if main_error.is_none() {
        for line in processed_lines.iter().skip(50) {
            let normalized = normalize_header_line(line);
            if normalized.starts_with("Unhandled exception") {
                main_error = Some(normalized.replacen('|', "\n", 1));
                break;
            }
        }
    }

    let game_version = game_version.unwrap_or_default();
    let crashgen_version = crashgen_version.unwrap_or_default();
    let main_error = main_error.unwrap_or_default();

    let parsed_game_version = parse_registry_game_version(&game_version);
    let parsed_crashgen_version = {
        let parsed = version::parse_or_default(&crashgen_version);
        if parsed.major == 0 && parsed.minor == 0 && parsed.patch == 0 {
            None
        } else {
            Some(parsed.to_tuple())
        }
    };

    CrashLogHeader {
        game_version,
        parsed_game_version,
        crashgen_version,
        parsed_crashgen_version,
        main_error,
    }
}

/// Returns whether a loaded-module set contains a real Buffout 4 DLL.
pub(crate) fn has_real_buffout_module(loaded_modules: &HashSet<String>) -> bool {
    loaded_modules.contains("buffout4.dll") || loaded_modules.contains("buffout4ae.dll")
}

fn is_fake_bot_compatible_mode(
    crashgen_version_str: &str,
    loaded_modules: &HashSet<String>,
) -> bool {
    is_fake_bot_compatible_buffout_version(crashgen_version_str)
        || (crashgen_version_str
            .to_ascii_lowercase()
            .contains("buffout")
            && !has_real_buffout_module(loaded_modules))
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.trim().is_empty() {
        fallback
    } else {
        value
    }
}

fn parse_plugins(plugin_lines: &[&str]) -> Option<IndexMap<String, String>> {
    if plugin_lines.is_empty() {
        return None;
    }

    let mut plugin_map = IndexMap::new();
    let mut seen_plugins = HashSet::new();

    for &entry in plugin_lines {
        if let Some(caps) = PLUGIN_PATTERN.captures(entry) {
            let Some(plugin_id) = caps.get(1).map(|m| m.as_str()) else {
                continue;
            };
            let plugin_name = caps.get(3).map(|m| m.as_str()).unwrap_or_default();
            if plugin_name.is_empty() {
                continue;
            }
            if seen_plugins.insert(plugin_name.to_lowercase()) {
                plugin_map.insert(
                    plugin_name.to_string(),
                    plugin_id.replace(':', "").to_uppercase(),
                );
            }
        }
    }

    Some(plugin_map)
}

fn resolve_registry_short_name(registry_game_id: &str, game_version: &str) -> Option<String> {
    let detected = parse_registry_game_version(game_version)?;
    get_version_registry()
        .get_all_for_game(registry_game_id, None)
        .into_iter()
        .find(|info| info.is_compatible_with(&detected))
        .map(|info| info.short_name.to_ascii_uppercase())
}

fn classify_plugin_limit(
    plugin_lines: &[&str],
    header: &CrashLogHeader,
    options: ParseOptions<'_>,
) -> PluginLimitStatus {
    if !plugin_lines
        .iter()
        .any(|line| line.contains(PLUGIN_LIMIT_MARKER))
    {
        return PluginLimitStatus::NotPresent;
    }

    let effective_game_version = non_empty_or(&header.game_version, options.fallback_game_version);
    let effective_crashgen_version =
        non_empty_or(&header.crashgen_version, options.fallback_crashgen_version);
    let current = version::parse_or_default(effective_crashgen_version);
    let is_crashgen_pre_137 = (current.major, current.minor, current.patch) < (1, 37, 0);
    let registry_game_id = normalize_registry_game_id(options.registry_game_id);

    let detected_short_name = resolve_registry_short_name(registry_game_id, effective_game_version)
        .or_else(|| {
            (!options.fallback_game_version_vr.is_empty()
                && effective_game_version == options.fallback_game_version_vr)
                .then(|| "VR".to_string())
        });

    match detected_short_name.as_deref() {
        Some("NG") if is_crashgen_pre_137 => PluginLimitStatus::DisabledForPre137Ng,
        Some("OG") | Some("VR") | Some("AE") => PluginLimitStatus::Triggered,
        _ => PluginLimitStatus::NotApplicable,
    }
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let haystack_bytes = haystack.as_bytes();
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() {
        return true;
    }
    haystack_bytes
        .windows(needle_bytes.len())
        .any(|window| window.eq_ignore_ascii_case(needle_bytes))
}

fn detect_gpu_vendor(system_lines: &[&str]) -> Option<GpuVendor> {
    let mut vendor = None;
    for &line in system_lines {
        if line.contains("GPU #1") {
            if contains_ascii_ignore_case(line, "amd") {
                vendor = Some(GpuVendor::Amd);
            } else if contains_ascii_ignore_case(line, "nvidia") {
                vendor = Some(GpuVendor::Nvidia);
            } else if contains_ascii_ignore_case(line, "intel") {
                vendor = Some(GpuVendor::Intel);
            }
        }
    }
    vendor
}

/// Parses unparsed Crash Log text into one typed [`ParsedCrashLog`].
pub(crate) fn parse(raw_text: &str, options: ParseOptions<'_>) -> ParsedCrashLog {
    let raw_lines: Vec<&str> = raw_text.lines().collect();
    let processed_lines = reformat_lines(&raw_lines, options.simplify_logs, options.remove_list);
    let lines_removed = processed_lines.len() < raw_lines.len();
    let header = parse_header(&processed_lines);

    let (
        processed_has_stack_trace,
        combined_crash_lines,
        combined_crash_text,
        crashgen_settings,
        loaded_modules,
        plugins,
        plugin_limit,
        gpu_vendor,
    ) = {
        let processed_views: Vec<&str> = processed_lines.iter().map(String::as_str).collect();
        let sections = segment_lines(&processed_views);

        let processed_has_stack_trace = sections_have_stack_trace(&sections);
        let combined_crash_lines: Vec<String> = sections
            .callstack
            .iter()
            .chain(sections.registers.iter())
            .chain(sections.stack_dump.iter())
            .map(|line| (*line).to_string())
            .collect();
        let combined_crash_text = combined_crash_lines.join("\n");
        let crashgen_settings = parse_crashgen_settings_snapshot(&sections.settings);
        let loaded_modules = extract_module_names(
            sections
                .modules
                .iter()
                .copied()
                .chain(sections.xse_modules.iter().copied()),
        );
        let plugins = parse_plugins(&sections.plugins);
        let plugin_limit = classify_plugin_limit(&sections.plugins, &header, options);
        let gpu_vendor = detect_gpu_vendor(&sections.system);

        (
            processed_has_stack_trace,
            combined_crash_lines,
            combined_crash_text,
            crashgen_settings,
            loaded_modules,
            plugins,
            plugin_limit,
            gpu_vendor,
        )
    };

    let has_stack_trace = if lines_removed {
        sections_have_stack_trace(&segment_lines(&raw_lines))
    } else {
        processed_has_stack_trace
    };
    let fake_bot_compatible_mode =
        is_fake_bot_compatible_mode(&header.crashgen_version, &loaded_modules);
    let config_layout = if header.parsed_game_version.is_some() {
        ConfigLayout::Og
    } else {
        ConfigLayout::Unknown
    };

    ParsedCrashLog {
        processed_lines,
        has_stack_trace,
        header,
        fake_bot_compatible_mode,
        config_layout,
        combined_crash_lines,
        combined_crash_text,
        crashgen_settings,
        loaded_modules,
        plugins,
        plugin_limit,
        gpu_vendor,
    }
}

#[cfg(test)]
#[path = "crash_log_document_tests.rs"]
mod tests;
