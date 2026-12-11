//! OrchestratorCore - Pure Rust crash log analysis orchestration
//!
//! This module provides the main orchestration layer that coordinates all analysis
//! components into a unified pipeline for processing crash logs.
//!
//! The orchestrator owns the Rust analysis pipeline, providing:
//! - Private byte-stable Autoscan Report Assembly
//! - Version checking and validation
//! - Crash data reformatting (simplify logs)
//! - Incomplete/failed log detection with statistics
//! - Typed semantic analyzer integration

use crate::autoscan_report_contribution_collector::{
    AutoscanReportCollectionInput, AutoscanReportContributionCollector,
};
use crate::crash_suspect_analyzer::CrashSuspectAnalyzer;
use crate::crashgen_registry::{CrashgenEntry, CrashgenRegistry};
use crate::crashgen_settings_analyzer::CrashgenSettingsAnalyzer;
use crate::error::Result;
use crate::formid_finding_analyzer::FormIDFindingAnalyzer;
use crate::mod_guidance_analyzer::ModGuidanceAnalyzer;
use crate::named_record_finding_analyzer::NamedRecordFindingAnalyzer;
use crate::parser::LogParser;
use crate::plugin_analyzer::PluginAnalyzer;
use crate::plugin_evidence_analyzer::PluginEvidenceAnalyzer;
use crate::record_scanner::RecordScanner;
use crate::report::{AutoscanReportAssembler, AutoscanReportFacts, write_autoscan_report};
use crate::scan_run::CrashLogScanSetupResult;
use crate::segment_key;
use crate::version::{
    CrashgenVersion, CrashgenVersionStatus, check_crashgen_version_status,
    check_crashgen_version_status_with_exceptions, crashgen_version_gen,
    is_fake_bot_compatible_buffout_version,
};
use classic_config_core::{
    ConfigLayout, CoreModEntry, CrashgenSettingsSnapshot, ModConflictEntry, ModSolutionEntry,
    SuspectErrorRule, SuspectStackRule,
};
use classic_database_core::{DatabasePool, FormIdValueLookup};
use classic_file_io_core::FileIOCore;
use classic_version_registry_core::{
    CrashgenConfig, GameVersion as RegistryGameVersion, VersionInfo, VersionRegistryScope,
};
use classic_vocabulary::Vocabulary;
use indexmap::IndexMap;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

/// Coarse-grained scan progress phases emitted at orchestration boundaries.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ScanProgressPhase {
    /// File read and initial setup work.
    Setup,
    /// Log parsing and shared context construction.
    Parse,
    /// Analyzer execution over prepared shared data.
    Analyze,
    /// Report composition and result finalization.
    Finalize,
}

impl Vocabulary for ScanProgressPhase {
    const VARIANTS: &'static [Self] = &[Self::Setup, Self::Parse, Self::Analyze, Self::Finalize];

    /// These tokens are frozen. This type never had a token method of its own —
    /// the Python and Node surfaces each wrote the same four strings out by hand,
    /// and the C++ bridge maps to a mirrored enum — so these are the spellings
    /// both string surfaces already published (before ADR-0010 retired them)
    /// rather than new identifiers.
    fn as_str(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Parse => "parse",
            Self::Analyze => "analyze",
            Self::Finalize => "finalize",
        }
    }

    /// The present participle, because the only place a phase is ever shown is a
    /// progress line describing work in flight. This settles the widest wording
    /// divergence of the four enums adopted here: the TUI renders `Preparing`,
    /// `Parsing`, `Analyzing`, `Finalizing`, while the Qt GUI renders `setup`,
    /// `parse`, `analysis`, `finalization` — verb stems for the first two and
    /// nouns for the last two. The participle wins because it is the only form
    /// that reads grammatically in the sentence both frontends build around it:
    /// `Parsing crash.log`, not `parse crash.log` or `analysis crash.log`.
    ///
    /// Lower case, like every other label in this workspace that contains no
    /// glossary domain term. The TUI already upper-cases a sentence-initial label
    /// at the point of use, which is where that capitalization rule belongs; it
    /// does the same for a per-log disposition.
    ///
    /// `Setup` is the one label that is more than a respelling of its token: the
    /// phase covers reading the file and preparing shared context, and `preparing`
    /// also keeps it from reading as the unrelated FCX Mode setup validation that
    /// `CrashLogScanRunStatus::SetupFailed` names.
    fn label(self) -> &'static str {
        match self {
            Self::Setup => "preparing",
            Self::Parse => "parsing",
            Self::Analyze => "analyzing",
            Self::Finalize => "finalizing",
        }
    }
}

struct ScanAnalysisContext {
    processed_lines: Vec<String>,
    /// Whether the log carries a stack trace of any form; a log without one is Unsolved.
    has_stack_trace: bool,
    combined_crash_lines: Vec<String>,
    combined_crash_text: String,
    plugin_lines: Vec<String>,
    xse_modules_for_settings: HashSet<String>,
    crashgen_settings: CrashgenSettingsSnapshot,
    system_segment_lines: Vec<String>,
}

struct CrashgenScanContext {
    crashlog_filename: String,
    crashgen_version_str: String,
    /// Raw game-version header line from this log, empty when the header lacks one.
    detected_game_version_str: String,
    main_error: String,
    fake_bot_compatible_mode: bool,
    effective_crashgen_name: String,
    crashgen_status: Option<CrashgenVersionStatus>,
    crashgen_version: Option<(u32, u32, u32)>,
    config_layout: ConfigLayout,
}

/// Message recorded for an Unsolved Crash Log, one with no stack trace of any form.
///
/// A missing plugin list alone does not make a log Unsolved; only the absence of both
/// the probable call stack and the raw stack dump does.
pub(crate) const UNSOLVED_NO_STACK_TRACE_MESSAGE: &str = "Unsolved Crash Log: it has no stack trace \
     (no PROBABLE CALL STACK or STACK section), so CLASSIC cannot analyze it";

/// Returns whether parsed segments carry a stack trace of any form.
///
/// Either crashgen trace counts: the `PROBABLE CALL STACK:` frames or the raw
/// `STACK:` dump. Registers alone are not a trace, and a header with nothing but
/// blank lines under it is treated as missing.
fn segments_have_stack_trace<L: AsRef<str>>(segments: &HashMap<String, Vec<L>>) -> bool {
    [segment_key::CALLSTACK, segment_key::STACK_DUMP]
        .into_iter()
        .filter_map(|key| segments.get(key))
        .flatten()
        .any(|line| !line.as_ref().trim().is_empty())
}

/// Plugin facts parsed from one Crash Log's plugin list.
#[derive(Default)]
struct PluginCollection {
    /// Plugins in load order, or `None` when the list was absent or failed to parse.
    plugins: Option<IndexMap<String, String>>,
    plugin_count: usize,
    /// Whether the list shows the `[FF]` index on a game version where it means the limit.
    plugin_limit_reached: bool,
}

/// Returns `value` unless it is blank, otherwise `fallback`.
fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.trim().is_empty() {
        fallback
    } else {
        value
    }
}

/// Resolve the effective concurrency for batch log processing.
#[must_use]
pub(crate) fn resolve_batch_concurrency(total_logs: usize, max_concurrent: Option<usize>) -> usize {
    if total_logs == 0 {
        return 1;
    }

    match max_concurrent {
        Some(n) => n.max(1),
        None => {
            let num_cpus = num_cpus::get();
            if total_logs < num_cpus {
                total_logs.max(1)
            } else {
                num_cpus.max(4)
            }
        }
    }
}

impl ScanAnalysisContext {
    /// Segments `processed_lines` and derives every per-log analysis fact from it.
    ///
    /// Segmentation borrows the lines, so the only text copied here is the
    /// segments the context keeps (crash evidence, plugins, system) plus their
    /// joined crash text. `processed_lines` itself moves in unchanged.
    fn from_processed_lines(parser: &LogParser, processed_lines: Vec<String>) -> Self {
        let mut context = {
            let line_views: Vec<&str> = processed_lines.iter().map(String::as_str).collect();
            let segments = parser.parse_all_sections_borrowed(&line_views);
            Self::from_sections(&segments)
        };
        // The segment borrows have ended, so the lines can move into the context.
        context.processed_lines = processed_lines;
        context
    }

    /// Derives analysis facts from named segments, leaving `processed_lines` empty.
    ///
    /// Generic over the segment line carrier so tests can pass `parse_all_sections_arc`
    /// output while the scan path passes borrowed segments.
    fn from_sections<L: AsRef<str>>(segments: &HashMap<String, Vec<L>>) -> Self {
        let combined_crash_lines: Vec<String> = [
            segment_key::CALLSTACK,
            segment_key::REGISTERS,
            segment_key::STACK_DUMP,
        ]
        .into_iter()
        .filter_map(|key| segments.get(key))
        .flat_map(|segment_lines| segment_lines.iter().map(|line| line.as_ref().to_string()))
        .collect();
        let combined_crash_text = combined_crash_lines.join("\n");
        let has_stack_trace = segments_have_stack_trace(segments);

        let plugin_lines = segments
            .get(segment_key::PLUGINS)
            .map(|segment_lines| {
                segment_lines
                    .iter()
                    .map(|line| line.as_ref().to_string())
                    .collect()
            })
            .unwrap_or_default();

        let xse_modules_for_settings = {
            let mods = segments
                .get(segment_key::MODULES)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let xse = segments
                .get(segment_key::XSE_MODULES)
                .map(Vec::as_slice)
                .unwrap_or_default();
            extract_module_names(mods.iter().chain(xse.iter()))
        };

        let crashgen_settings = parse_crashgen_settings_snapshot(
            segments
                .get(segment_key::SETTINGS)
                .map(Vec::as_slice)
                .unwrap_or_default(),
        );

        let system_segment_lines = segments
            .get(segment_key::SYSTEM)
            .map(|segment_lines| {
                segment_lines
                    .iter()
                    .map(|line| line.as_ref().to_string())
                    .collect()
            })
            .unwrap_or_default();

        Self {
            processed_lines: Vec::new(),
            has_stack_trace,
            combined_crash_lines,
            combined_crash_text,
            plugin_lines,
            xse_modules_for_settings,
            crashgen_settings,
            system_segment_lines,
        }
    }
}

/// Parse crashgen setting lines into a section-aware snapshot for rule evaluation.
fn parse_crashgen_settings_snapshot<L: AsRef<str>>(lines: &[L]) -> CrashgenSettingsSnapshot {
    let mut snapshot = CrashgenSettingsSnapshot::new();
    let mut current_section: Option<String> = None;

    for line in lines {
        let line = line.as_ref().trim();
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

/// Analysis configuration
///
/// Contains all necessary configuration data for analyzing crash logs.
/// This struct matches the fields from Python's `ClassicScanLogsInfo`.
#[derive(Clone)]
pub struct AnalysisConfig {
    /// Game name (e.g., "Fallout4")
    pub game: String,

    /// Registry-backed selected version metadata, if available.
    selected_version: Option<VersionInfo>,

    /// Version Registry scope that per-log analysis (crashgen floors and
    /// plugin-limit classification) reads. It travels with the configuration
    /// so a paused and resumed scan run keeps reading the same snapshot.
    version_registry: VersionRegistryScope,

    /// Crashgen name (e.g., "Buffout 4")
    pub crashgen_name: String,

    /// Latest crashgen version (OG/non-VR)
    pub crashgen_latest: String,

    /// Latest crashgen version for VR variant
    // Written but never read; retiring write-only state is separate dead-code work.
    #[allow(dead_code)]
    pub crashgen_latest_vr: String,

    /// Game version
    pub game_version: String,

    /// Game version for VR variant (if applicable)
    pub game_version_vr: String,

    /// XSE acronym (e.g., "F4SE")
    // Read only by the sibling unit tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub xse_acronym: String,

    /// Game root name (e.g., "Fallout4" from Main_Root_Name setting)
    // Written but never read; retiring write-only state is separate dead-code work.
    #[allow(dead_code)]
    pub game_root_name: String,

    /// Bare SemVer string sourced from `CLASSIC_Info.version` in `CLASSIC Main.yaml`
    /// (e.g., "v8.0.0"). Display-decorated forms like "CLASSIC v8.0.0" are constructed
    /// by private Autoscan Report Assembly at format time.
    pub classic_version: String,

    /// Ignore lists (plugins, records, general)
    pub ignore_plugins: Vec<String>,
    /// Records to ignore during analysis (e.g., FormIDs, record types)
    pub ignore_records: Vec<String>,
    /// General items to ignore during analysis (catch-all ignore list)
    pub ignore_list: Vec<String>,

    /// Whether to show FormID values in reports (requires database pool)
    pub show_formid_values: bool,

    /// Whether FCX mode is enabled
    pub fcx_mode: bool,

    /// Whether to simplify logs by removing specified strings
    pub simplify_logs: bool,

    /// List of strings to remove from crash logs when simplify_logs is enabled
    pub remove_list: Vec<String>,

    /// Authored notice rendered when a Crash Log's plugin list shows the `[FF]`
    /// plugin-limit index for a game version where that index means the limit was hit.
    /// Empty disables the notice.
    pub plugin_limit_notice: String,

    /// Structured main-error suspect rules.
    pub suspect_error_rules: Vec<SuspectErrorRule>,
    /// Structured stack suspect rules.
    pub suspect_stack_rules: Vec<SuspectStackRule>,

    /// Structured core / important mod entries for recommended-mod checks
    pub mods_core: Vec<CoreModEntry>,
    /// Structured frequently problematic mods database for crash analysis.
    pub mods_freq: Vec<ModSolutionEntry>,
    /// Mod conflict entries for compatibility analysis
    pub mods_conf: Vec<ModConflictEntry>,
    /// Structured mod solution entries for fixes and workarounds.
    pub mods_solu: Vec<ModSolutionEntry>,
    /// Named records list for RecordScanner
    pub classic_records_list: Vec<String>,

    /// Per-crashgen settings registry loaded from YAML.
    ///
    /// Used by the orchestrator to construct immutable `CrashgenSettingsAnalyzer` handles.
    pub crashgen_registry: CrashgenRegistry,
}

impl AnalysisConfig {
    /// Creates a new analysis configuration with default values for all optional fields.
    ///
    /// This constructor initializes an `AnalysisConfig` with the specified game and selected
    /// game-version mode,
    /// setting all other fields (crash generator info, game versions, ignore lists, pattern dictionaries,
    /// mod databases) to empty defaults. These fields should be populated before analysis begins.
    ///
    /// # Arguments
    ///
    /// * `game` - The game name (e.g., "Fallout4", "Skyrim")
    /// * `selected_game_version` - Selected mode
    ///   ("auto", "Original", "NextGen", "AnniversaryEdition"/"AE", or "VR")
    ///
    /// # Returns
    ///
    /// A new `AnalysisConfig` instance with default values for all optional fields.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::AnalysisConfig;
    ///
    /// // Create configuration for Fallout 4 (non-VR)
    /// let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    ///
    /// // Populate with additional configuration
    /// config.crashgen_name = "Buffout 4".to_string();
    /// config.game_version = "1.10.163".to_string();
    /// config.xse_acronym = "F4SE".to_string();
    ///
    /// // Add ignore lists
    /// config.ignore_plugins = vec!["Fallout4.esm".to_string()];
    /// ```
    // Exercised only by the sibling unit tests; there is no production caller.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(game: String, selected_game_version: String) -> Self {
        let selected_version =
            classic_config_core::resolve_registry_version_info(&game, &selected_game_version);

        Self {
            game,
            selected_version,
            version_registry: VersionRegistryScope::default_scope(),
            crashgen_name: String::new(),
            crashgen_latest: String::new(),
            crashgen_latest_vr: String::new(),
            game_version: String::new(),
            game_version_vr: String::new(),
            xse_acronym: String::new(),
            game_root_name: String::new(),
            classic_version: String::new(),
            ignore_plugins: Vec::new(),
            ignore_records: Vec::new(),
            ignore_list: Vec::new(),
            show_formid_values: false,
            fcx_mode: false,
            simplify_logs: false,
            remove_list: Vec::new(),
            plugin_limit_notice: String::new(),
            suspect_error_rules: Vec::new(),
            suspect_stack_rules: Vec::new(),
            mods_core: Vec::new(),
            mods_freq: Vec::new(),
            mods_conf: Vec::new(),
            mods_solu: Vec::new(),
            classic_records_list: Vec::new(),
            crashgen_registry: CrashgenRegistry::default(),
        }
    }
}

/// Build an `AnalysisConfig` from a [`YamlDataCore`] instance and runtime settings.
///
/// This is the canonical way to create an `AnalysisConfig` from loaded YAML data.
/// Static metadata is sourced from Version Registry (single source of truth),
/// with YAML used only as a compatibility fallback when registry data is absent.
///
/// # Arguments
///
/// * `yaml` - Reference to the loaded YAML configuration data
/// * `game` - Game identifier (e.g., "Fallout4", "Skyrim")
/// * `selected_game_version` - Selected mode
///   ("auto", "Original", "NextGen", "AnniversaryEdition"/"AE", or "VR")
/// * `show_formid_values` - Whether to include FormID value lookups in reports
/// * `fcx_mode` - Whether FCX (enhanced analysis) mode is enabled
/// * `simplify_logs` - Whether to remove specified strings from crash logs
/// * `remove_list` - Strings to remove when `simplify_logs` is enabled
/// * `version_registry` - Version Registry scope read here and, through the
///   returned configuration, by per-log analysis
#[allow(clippy::too_many_arguments)]
pub fn build_analysis_config_from_yaml(
    yaml: &classic_config_core::YamlDataCore,
    game: &str,
    selected_game_version: &str,
    show_formid_values: bool,
    fcx_mode: bool,
    simplify_logs: bool,
    remove_list: Vec<String>,
    version_registry: &VersionRegistryScope,
) -> AnalysisConfig {
    let registry_game_id = match yaml.get_game_root_name().trim() {
        "" => game,
        root_name => root_name,
    };
    let registry = version_registry.registry();
    let selected_version = classic_config_core::resolve_registry_version_info_in(
        registry,
        registry_game_id,
        selected_game_version,
    );
    let game_version_vr =
        classic_config_core::resolve_registry_version_info_in(registry, registry_game_id, "VR")
            .map(|info| classic_config_core::format_registry_game_version(&info.version))
            .unwrap_or_default();
    let registry_crashgen = selected_version
        .as_ref()
        .and_then(|info| info.crashgen_versions.first());

    let crashgen_name = registry_crashgen
        .map(|c| c.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| yaml.get_crashgen_name())
        .to_string();
    let crashgen_latest = registry_crashgen
        .map(|c| c.version.as_str())
        .filter(|version| !version.is_empty())
        .unwrap_or(yaml.crashgen_latest_og.as_str())
        .to_string();
    let xse_acronym = selected_version
        .as_ref()
        .and_then(|info| info.xse.as_ref())
        .map(|xse| xse.acronym.as_str())
        .filter(|acronym| !acronym.is_empty())
        .unwrap_or(yaml.xse_acronym.as_str())
        .to_string();
    let game_version = selected_version
        .as_ref()
        .map(|info| classic_config_core::format_registry_game_version(&info.version))
        .unwrap_or_else(|| yaml.game_version.clone());

    AnalysisConfig {
        game: game.to_string(),
        selected_version,
        version_registry: version_registry.clone(),
        crashgen_name,
        crashgen_latest,
        crashgen_latest_vr: String::new(), // VR-specific data now provided by Version Registry
        game_version,
        game_version_vr,
        xse_acronym,
        game_root_name: yaml.get_game_root_name().to_string(),
        classic_version: yaml.classic_version.clone(),
        ignore_plugins: yaml.game_ignore_plugins.clone(),
        ignore_records: yaml.game_ignore_records.clone(),
        ignore_list: yaml.ignore_list.clone(),
        show_formid_values,
        fcx_mode,
        simplify_logs,
        remove_list,
        plugin_limit_notice: yaml.mods_plugin_limit.clone(),
        suspect_error_rules: yaml.suspect_error_rules.clone(),
        suspect_stack_rules: yaml.suspect_stack_rules.clone(),
        mods_core: yaml.game_mods_core.clone(),
        mods_freq: yaml.game_mods_freq.clone(),
        mods_conf: yaml.game_mods_conf.clone(),
        mods_solu: yaml.game_mods_solu.clone(),
        classic_records_list: yaml.classic_records_list.clone(),
        crashgen_registry: build_crashgen_registry(&yaml.crashgen_registry),
    }
}

/// Build a `CrashgenRegistry` from raw `CrashgenEntryRaw` data loaded from YAML.
fn build_crashgen_registry(
    raw: &std::collections::HashMap<String, classic_config_core::CrashgenEntryRaw>,
) -> CrashgenRegistry {
    use std::collections::HashMap;

    let mut entries: HashMap<String, CrashgenEntry> = HashMap::new();
    let mut default_entry = CrashgenEntry::default_entry();

    for (name, raw_entry) in raw {
        let ignore_keys: std::collections::HashSet<String> =
            raw_entry.ignore_keys.iter().cloned().collect();

        let entry = CrashgenEntry {
            display_section: raw_entry.display_section.clone(),
            ignore_keys,
            settings_rules: raw_entry.settings_rules.clone(),
        };

        if name == "default" {
            default_entry = entry;
        } else {
            entries.insert(name.clone(), entry);
        }
    }

    CrashgenRegistry::new(entries, default_entry)
}

/// Analysis result for a single crash log
///
/// Contains all analysis results including the generated report,
/// statistics, and any errors encountered. This struct matches the
/// return type from Python's `OrchestratorCore.process_crash_log()`.
#[derive(Clone)]
pub struct AnalysisResult {
    /// Path to the log file that was analyzed
    pub log_path: String,

    /// Generated report lines
    pub report_lines: Vec<String>,

    /// Whether analysis succeeded
    pub success: bool,

    /// Error message if analysis failed
    pub error: Option<String>,

    /// Processing time in microseconds (for sub-millisecond precision)
    pub processing_time_us: u64,

    /// Processing time in milliseconds (derived from microseconds, minimum 1ms for non-zero processing)
    pub processing_time_ms: u64,

    /// Number of FormIDs found
    pub formid_count: usize,

    /// Number of plugins detected
    pub plugin_count: usize,

    /// Number of suspect patterns matched
    pub suspect_count: usize,

    /// Whether the log is Unsolved: it has no stack trace of any form, so analysis
    /// stopped before any analyzer ran. An Unsolved result is never a success.
    pub unsolved: bool,

    /// Reformatted Crash Log lines for the Simplified Logs copy.
    ///
    /// Set only when Simplify Logs is on and analysis succeeded. The scan run
    /// writes them to `Simplified Logs/`; they are never written back to the
    /// Crash Log.
    pub simplified_log_lines: Option<Vec<String>>,
}

impl AnalysisResult {
    /// Creates a new successful analysis result with the generated report and statistics.
    ///
    /// Use this constructor when crash log analysis completes successfully. The result will have
    /// `success = true` and no error message. Statistics fields (formid_count, plugin_count, suspect_count)
    /// are initialized to 0 and should be populated after analysis.
    ///
    /// # Arguments
    ///
    /// * `log_path` - Path to the crash log file that was analyzed
    /// * `report_lines` - Generated report lines from the analysis
    /// * `processing_time_ms` - Time taken to process the log in milliseconds
    ///
    /// # Returns
    ///
    /// A new `AnalysisResult` instance marked as successful with the provided data.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::AnalysisResult;
    ///
    /// let report = vec![
    ///     "Analysis of: crash-2024-01-01.log".to_string(),
    ///     "Segments found: 5".to_string(),
    /// ];
    ///
    /// let result = AnalysisResult::success(
    ///     "crash-2024-01-01.log".to_string(),
    ///     report,
    ///     150_000, // Processing took 150ms (150,000 microseconds)
    /// );
    ///
    /// assert!(result.success);
    /// assert!(result.error.is_none());
    /// ```
    pub fn success(log_path: String, report_lines: Vec<String>, processing_time_us: u64) -> Self {
        // Calculate milliseconds from microseconds, with minimum of 1ms for non-zero processing
        let processing_time_ms = if processing_time_us > 0 {
            (processing_time_us / 1000).max(1)
        } else {
            0
        };
        Self {
            log_path,
            report_lines,
            success: true,
            error: None,
            processing_time_us,
            processing_time_ms,
            formid_count: 0,
            plugin_count: 0,
            suspect_count: 0,
            unsolved: false,
            simplified_log_lines: None,
        }
    }

    /// Creates a new failed analysis result with an error message.
    ///
    /// Use this constructor when crash log analysis fails due to an error (file I/O error,
    /// parsing error, etc.). The result will have `success = false`, an empty report,
    /// zero processing time, and all statistics set to 0.
    ///
    /// # Arguments
    ///
    /// * `log_path` - Path to the crash log file that failed to analyze
    /// * `error` - Error message describing why the analysis failed
    ///
    /// # Returns
    ///
    /// A new `AnalysisResult` instance marked as failed with the error message.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::AnalysisResult;
    ///
    /// let result = AnalysisResult::failure(
    ///     "crash-2024-01-01.log".to_string(),
    ///     "File not found or inaccessible".to_string(),
    /// );
    ///
    /// assert!(!result.success);
    /// assert!(result.error.is_some());
    /// assert_eq!(result.report_lines.len(), 0);
    /// assert_eq!(result.processing_time_ms, 0);
    /// assert_eq!(result.processing_time_us, 0);
    /// ```
    pub fn failure(log_path: String, error: String) -> Self {
        Self {
            log_path,
            report_lines: Vec::new(),
            success: false,
            error: Some(error),
            processing_time_us: 0,
            processing_time_ms: 0,
            formid_count: 0,
            plugin_count: 0,
            suspect_count: 0,
            unsolved: false,
            simplified_log_lines: None,
        }
    }

    /// Creates the result for an Unsolved Crash Log, one with no stack trace of any form.
    ///
    /// It carries no report and records [`UNSOLVED_NO_STACK_TRACE_MESSAGE`] as its detail.
    /// The scan run gives it the Unsolved disposition rather than Failed, because nothing
    /// went wrong: the log simply holds nothing CLASSIC can analyze.
    pub fn unsolved(log_path: String) -> Self {
        Self {
            unsolved: true,
            ..Self::failure(log_path, UNSOLVED_NO_STACK_TRACE_MESSAGE.to_string())
        }
    }
}

/// Extract module names (DLL filenames) from module segment lines
///
/// This function extracts just the module filename (e.g., "f4se_loader.dll")
/// from module lines that may include version info (e.g., "f4se_loader.dll v0.6.20").
///
/// # Arguments
///
/// * `module_lines` - Lines from the MODULES/XSE_MODULES segments
///
/// # Returns
///
/// A HashSet of lowercase module names (DLL filenames only)
fn extract_module_names<'a, T, I>(module_lines: I) -> HashSet<String>
where
    T: AsRef<str> + 'a,
    I: IntoIterator<Item = &'a T>,
{
    // Pre-compiled regex pattern to extract module name (everything up to .dll)
    // Pattern: (.*?\.dll)\s*v?.* - captures filename.dll, ignoring version info
    static MODULE_PATTERN: LazyLock<Regex> =
        LazyLock::new(|| match Regex::new(r"(?i)(.*?\.dll)\s*v?.*") {
            Ok(regex) => regex,
            Err(error) => panic!("invalid static regex MODULE_PATTERN: {error}"),
        });

    let mut result = HashSet::new();

    for line in module_lines {
        let text = (*line).as_ref().trim();
        if text.is_empty() {
            continue;
        }

        if let Some(captures) = MODULE_PATTERN.captures(text) {
            if let Some(module_name) = captures.get(1) {
                result.insert(module_name.as_str().to_lowercase());
            }
        } else {
            // If no pattern match, add the whole line
            result.insert(text.to_lowercase());
        }
    }

    result
}

/// Main orchestrator for crash log analysis (Pure Rust)
///
/// Coordinates all analysis components to process crash logs from start to finish.
/// Uses async I/O and parallel processing for maximum performance.
///
/// The orchestrator supports optional database pool integration for FormID lookups,
/// context manager pattern for resource management, and loadorder.txt override support.
pub struct OrchestratorCore {
    config: AnalysisConfig,
    /// Immutable setup snapshot owned by the enclosing Crash Log Scan Run.
    scan_run_setup: Option<Arc<CrashLogScanSetupResult>>,
    file_io: FileIOCore,
    parser: LogParser,
    plugin_analyzer: Option<PluginAnalyzer>,
    plugin_evidence_analyzer: PluginEvidenceAnalyzer,
    formid_finding_analyzer: FormIDFindingAnalyzer,
    suspect_analyzer: CrashSuspectAnalyzer,
    mod_guidance_analyzer: ModGuidanceAnalyzer,
    /// Immutable semantic analyzer for the configured Crashgen Expectations.
    crashgen_settings_analyzer: CrashgenSettingsAnalyzer,
    /// Alternate immutable analyzer used when prepared evidence identifies Addictol.
    addictol_settings_analyzer: Option<CrashgenSettingsAnalyzer>,
    /// Immutable semantic analyzer for named record evidence.
    named_record_finding_analyzer: Option<NamedRecordFindingAnalyzer>,
    /// Optional database pool for async FormID lookups
    db_pool: Option<Arc<DatabasePool>>,
    /// Whether the orchestrator has been initialized via async_enter
    initialized: bool,
}

impl OrchestratorCore {
    fn has_real_buffout_module(xse_modules: &HashSet<String>) -> bool {
        xse_modules.contains("buffout4.dll") || xse_modules.contains("buffout4ae.dll")
    }

    fn is_fake_bot_compatible_mode(
        crashgen_version_str: &str,
        xse_modules: &HashSet<String>,
    ) -> bool {
        is_fake_bot_compatible_buffout_version(crashgen_version_str)
            || (crashgen_version_str
                .to_ascii_lowercase()
                .contains("buffout")
                && !Self::has_real_buffout_module(xse_modules))
    }

    /// Builds and validates one immutable Crashgen Settings analyzer before log work begins.
    fn crashgen_settings_analyzer_for_name(
        config: &AnalysisConfig,
        crashgen_name: &str,
    ) -> Result<CrashgenSettingsAnalyzer> {
        let analyzer_name = if crashgen_name.trim().is_empty() {
            "Unknown Crashgen"
        } else {
            crashgen_name
        };
        CrashgenSettingsAnalyzer::new(
            analyzer_name.to_string(),
            config.crashgen_registry.lookup(crashgen_name).clone(),
        )
        .map_err(|error| crate::error::ScanLogError::ConfigError(error.formatted_message()))
    }

    /// Selects the precompiled settings analyzer for one prepared Crash Log.
    fn crashgen_settings_analyzer(
        &self,
        effective_crashgen_name: &str,
    ) -> &CrashgenSettingsAnalyzer {
        if effective_crashgen_name.eq_ignore_ascii_case("Addictol")
            && let Some(analyzer) = self.addictol_settings_analyzer.as_ref()
        {
            analyzer
        } else {
            &self.crashgen_settings_analyzer
        }
    }

    /// Resolve the effective crashgen name for settings validation for a single log.
    fn resolve_effective_crashgen_name(
        &self,
        crashgen_version_str: &str,
        xse_modules: &HashSet<String>,
    ) -> String {
        if crashgen_version_str
            .to_ascii_lowercase()
            .contains("addictol")
        {
            return "Addictol".to_string();
        }

        let has_addictol = xse_modules.contains("addictol.dll");
        let has_buffout = Self::has_real_buffout_module(xse_modules);
        if has_addictol && !has_buffout {
            return "Addictol".to_string();
        }

        self.config.crashgen_name.clone()
    }

    fn crashgen_config_matches_name(config: &CrashgenConfig, crashgen_name: &str) -> bool {
        config.name.eq_ignore_ascii_case(crashgen_name)
            || (!config.acronym.is_empty() && config.acronym.eq_ignore_ascii_case(crashgen_name))
    }

    /// Returns a non-empty crashgen name after trimming caller-provided whitespace.
    fn trimmed_crashgen_name(crashgen_name: &str) -> Option<&str> {
        let crashgen_name = crashgen_name.trim();
        if crashgen_name.is_empty() {
            None
        } else {
            Some(crashgen_name)
        }
    }

    /// Reports whether a registry product label appears in a normalized crashgen header.
    fn crashgen_label_matches_version_string(label: &str, crashgen_version_str: &str) -> bool {
        let label = label.trim();
        !label.is_empty() && crashgen_version_str.contains(&label.to_ascii_lowercase())
    }

    /// Infers the crashgen product name from the detected crashgen version header.
    ///
    /// The public version helper does not receive the scan path's resolved effective name, so
    /// this derives the registry name from labels already embedded in normal crash log headers.
    fn crashgen_name_from_version_string<'a>(
        version_info: &'a VersionInfo,
        crashgen_version_str: &str,
    ) -> Option<&'a str> {
        let crashgen_version_str = crashgen_version_str.to_ascii_lowercase();
        version_info
            .crashgen_versions
            .iter()
            .find(|config| {
                Self::crashgen_label_matches_version_string(&config.name, &crashgen_version_str)
                    || Self::crashgen_label_matches_version_string(
                        &config.acronym,
                        &crashgen_version_str,
                    )
            })
            .map(|config| config.name.as_str())
    }

    fn crashgen_configs_for_name<'a>(
        version_info: &'a VersionInfo,
        crashgen_name: &str,
    ) -> Vec<&'a CrashgenConfig> {
        let crashgen_name = crashgen_name.trim();
        if crashgen_name.is_empty() {
            return version_info.crashgen_versions.iter().collect();
        }

        let matching_configs: Vec<&CrashgenConfig> = version_info
            .crashgen_versions
            .iter()
            .filter(|config| Self::crashgen_config_matches_name(config, crashgen_name))
            .collect();

        if matching_configs.is_empty() {
            version_info.crashgen_versions.iter().collect()
        } else {
            matching_configs
        }
    }

    /// Creates a new crash log analysis orchestrator with the specified configuration.
    ///
    /// This constructor initializes the orchestrator with:
    /// - The provided analysis configuration
    /// - A new `FileIOCore` instance with UTF-8 encoding and ignore error handling
    /// - A new `LogParser` instance for pattern matching and segmentation
    ///
    /// The orchestrator is ready to process crash logs immediately after creation.
    ///
    /// # Arguments
    ///
    /// * `config` - Analysis configuration containing game settings, ignore lists, and pattern dictionaries
    ///
    /// # Returns
    ///
    /// Returns `Ok(OrchestratorCore)` if initialization succeeds.
    ///
    /// # Errors
    ///
    /// Returns `Err(ScanLogError)` if:
    /// - `LogParser` initialization fails (invalid regex patterns)
    /// - `FileIOCore` initialization fails (invalid encoding parameters)
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::{AnalysisConfig, OrchestratorCore};
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// // Create configuration
    /// let mut config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    /// config.crashgen_name = "Buffout 4".to_string();
    /// config.game_version = "1.10.163".to_string();
    ///
    /// // Create orchestrator
    /// let orchestrator = OrchestratorCore::new(config)?;
    ///
    /// // Ready to process crash logs
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(config: AnalysisConfig) -> Result<Self> {
        // Plugin parsing is needed for all mod-detection paths, even when the
        // ignore lists are empty.
        let plugin_analyzer = Some(
            PluginAnalyzer::new(
                config.ignore_plugins.clone(),
                config.ignore_list.clone(),
                config.crashgen_name.clone(),
                config.game_version.clone(),
                config.game_version_vr.clone(),
            )?
            .with_version_registry_scope(config.version_registry.clone()),
        );
        let plugin_evidence_analyzer = PluginEvidenceAnalyzer::new(config.ignore_plugins.clone())
            .map_err(|error| {
            crate::error::ScanLogError::ConfigError(format!(
                "{} [{}]: {}",
                error.analyzer().as_str(),
                error.code().as_str(),
                error.message()
            ))
        })?;

        let suspect_analyzer = CrashSuspectAnalyzer::new(
            config.suspect_error_rules.clone(),
            config.suspect_stack_rules.clone(),
        )
        .map_err(|error| {
            crate::error::ScanLogError::ConfigError(format!(
                "{} [{}]: {}",
                error.analyzer().as_str(),
                error.code().as_str(),
                error.message()
            ))
        })?;

        let mod_guidance_analyzer = ModGuidanceAnalyzer::new(
            config.mods_conf.clone(),
            config.mods_freq.clone(),
            config.mods_solu.clone(),
            config.mods_core.clone(),
        )
        .map_err(|error| {
            crate::error::ScanLogError::ConfigError(format!(
                "{} [{}]: {}",
                error.analyzer().as_str(),
                error.code().as_str(),
                error.message()
            ))
        })?;

        // An absent handle means Named Record Finding analysis is not configured.
        let named_record_finding_analyzer = if !config.classic_records_list.is_empty() {
            Some(
                NamedRecordFindingAnalyzer::new(
                    config.classic_records_list.clone(),
                    config.ignore_records.clone(),
                )
                .map_err(|error| {
                    crate::error::ScanLogError::ConfigError(format!(
                        "{} [{}]: {}",
                        error.analyzer().as_str(),
                        error.code().as_str(),
                        error.message()
                    ))
                })?,
            )
        } else {
            None
        };

        // Validate and compile every settings analyzer that can be selected by prepared evidence.
        // This keeps invalid configuration out of per-log work and lets concurrent logs safely
        // reuse immutable matcher state.
        let crashgen_settings_analyzer =
            Self::crashgen_settings_analyzer_for_name(&config, &config.crashgen_name)?;
        let addictol_settings_analyzer = if config.crashgen_name.eq_ignore_ascii_case("Addictol") {
            None
        } else {
            Some(Self::crashgen_settings_analyzer_for_name(
                &config, "Addictol",
            )?)
        };

        Ok(Self {
            config,
            scan_run_setup: None,
            file_io: FileIOCore::new("utf-8", "ignore", 100, 50),
            parser: LogParser::new(None)?,
            plugin_analyzer,
            plugin_evidence_analyzer,
            formid_finding_analyzer: FormIDFindingAnalyzer::new(FormIdValueLookup::disabled()),
            suspect_analyzer,
            mod_guidance_analyzer,
            crashgen_settings_analyzer,
            addictol_settings_analyzer,
            named_record_finding_analyzer,
            db_pool: None,
            initialized: false,
        })
    }

    /// Attaches the immutable setup snapshot evaluated for the enclosing scan run.
    ///
    /// Every log analyzed by this orchestrator shares the same snapshot, so report
    /// assembly cannot observe setup facts from another sequential or overlapping run.
    pub(crate) fn set_scan_run_setup(&mut self, setup: Option<Arc<CrashLogScanSetupResult>>) {
        self.scan_run_setup = setup;
    }

    /// Builder method to attach a database pool for async FormID lookups.
    ///
    /// The database pool enables rich FormID resolution, providing descriptive names
    /// for FormIDs found in crash logs. Without a database pool, only FormID hex values
    /// and plugin associations are shown.
    ///
    /// # Arguments
    ///
    /// * `pool` - The database connection pool to use for FormID lookups
    ///
    /// # Returns
    ///
    /// The orchestrator instance with the database pool attached.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::{AnalysisConfig, OrchestratorCore};
    /// use classic_database_core::DatabasePool;
    /// use std::sync::Arc;
    /// use std::time::Duration;
    ///
    /// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    /// let db_pool = DatabasePool::new(Some(10), Duration::from_secs(300), "Fallout4".to_string());
    ///
    /// let orchestrator = OrchestratorCore::new(config)?
    ///     .with_database_pool(Arc::new(db_pool))?;
    /// # Ok(())
    /// # }
    /// ```
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    pub fn with_database_pool(mut self, pool: Arc<DatabasePool>) -> Result<Self> {
        self.formid_finding_analyzer = self.formid_finding_analyzer_for_pool(pool.clone());
        self.db_pool = Some(pool);
        Ok(self)
    }

    /// Creates the semantic FormID analyzer selected by this orchestrator's lookup policy.
    fn formid_finding_analyzer_for_pool(&self, pool: Arc<DatabasePool>) -> FormIDFindingAnalyzer {
        FormIDFindingAnalyzer::new(if self.config.show_formid_values {
            FormIdValueLookup::shared_pool(pool)
        } else {
            FormIdValueLookup::disabled()
        })
    }

    /// Attaches a database pool for async FormID lookups on an existing orchestrator.
    ///
    /// Unlike [`with_database_pool`](Self::with_database_pool) which consumes `self` (builder pattern),
    /// this method takes `&mut self` and can be called after construction. This is
    /// needed when the orchestrator is already owned (e.g., inside an adapter wrapper).
    ///
    /// # Arguments
    ///
    /// * `pool` - The database connection pool to use for FormID lookups
    pub fn attach_database_pool(&mut self, pool: Arc<DatabasePool>) -> Result<()> {
        self.formid_finding_analyzer = self.formid_finding_analyzer_for_pool(pool.clone());
        self.db_pool = Some(pool);
        Ok(())
    }

    /// Returns whether this orchestrator has a database pool attached.
    ///
    /// This can be used to determine if rich FormID resolution is available.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    #[must_use]
    pub fn has_database_pool(&self) -> bool {
        self.db_pool.is_some()
    }

    /// Returns a reference to the database pool, if available.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    #[must_use]
    pub fn database_pool(&self) -> Option<&Arc<DatabasePool>> {
        self.db_pool.as_ref()
    }

    /// Async context manager entry - initializes resources.
    ///
    /// This method should be called before processing logs to initialize any
    /// async resources. Currently initializes the database pool if paths are provided.
    ///
    /// # Arguments
    ///
    /// * `db_paths` - Optional list of database file paths to initialize
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` on success.
    ///
    /// # Errors
    ///
    /// Returns `Err(ScanLogError)` if database initialization fails.
    pub async fn async_enter(&mut self, db_paths: Option<Vec<std::path::PathBuf>>) -> Result<()> {
        if let (Some(pool), Some(paths)) = (&self.db_pool, db_paths) {
            pool.initialize(paths).await.map_err(|e| {
                crate::error::ScanLogError::ParseError(format!("Database init failed: {}", e))
            })?;
        }
        self.initialized = true;
        Ok(())
    }

    /// Async context manager exit - cleans up resources.
    ///
    /// This method should be called after processing is complete to clean up
    /// any async resources. The database pool is managed by the singleton pattern
    /// and is NOT closed here to allow reuse.
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` on success.
    pub async fn async_exit(&mut self) -> Result<()> {
        // Database pool is managed by singleton and not closed here
        // This allows reuse across multiple orchestrator instances
        self.initialized = false;
        Ok(())
    }

    /// Returns whether the orchestrator has been initialized via async_enter.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Asynchronously processes a single crash log file and generates an analysis report.
    ///
    /// This function performs a complete analysis pipeline:
    /// 1. Reads the crash log file using async I/O
    /// 2. Splits the content into lines
    /// 3. Parses the log into segments using SIMD-optimized parsing
    /// 4. Generates a basic analysis report with segment count
    /// 5. Measures and reports processing time
    ///
    /// The function uses efficient async I/O and parallel processing where applicable.
    /// The pipeline includes FormID extraction, plugin evidence, and aggregate semantic
    /// Mod Guidance analysis before canonical report assembly.
    ///
    /// # Arguments
    ///
    /// * `log_path` - Path to the crash log file to analyze
    ///
    /// # Returns
    ///
    /// Returns `Ok(AnalysisResult)` containing:
    /// - Generated report lines
    /// - Processing statistics
    /// - Processing time in milliseconds
    ///
    /// # Errors
    ///
    /// Returns `Err(ScanLogError)` if:
    /// - File cannot be read (not found, permission denied, etc.)
    /// - File encoding cannot be detected or converted
    /// - Parsing fails due to invalid log format
    ///
    /// # Performance
    ///
    /// - Uses async I/O for non-blocking file operations
    /// - SIMD-optimized log segmentation (20-40x faster than Python)
    /// - Typical processing time: 50-200ms per log file
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::{AnalysisConfig, OrchestratorCore};
    ///
    /// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    /// let orchestrator = OrchestratorCore::new(config)?;
    ///
    /// let result = orchestrator.process_log("crash-2024-01-01.log".to_string()).await?;
    ///
    /// if result.success {
    ///     println!("Analysis completed in {}ms", result.processing_time_ms);
    ///     for line in result.report_lines {
    ///         print!("{}", line);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    // Exercised only by the sibling unit tests; there is no production caller.
    #[cfg_attr(not(test), allow(dead_code))]
    pub async fn process_log(&self, log_path: String) -> Result<AnalysisResult> {
        self.process_log_with_progress(log_path, |_| {}).await
    }

    /// Processes a single log while reporting coarse phase transitions.
    pub async fn process_log_with_progress<F>(
        &self,
        log_path: String,
        mut on_phase: F,
    ) -> Result<AnalysisResult>
    where
        F: FnMut(ScanProgressPhase),
    {
        let start_time = std::time::Instant::now();
        let diagnostics_enabled = std::env::var_os("CLASSIC_SCAN_DIAGNOSTICS").is_some();
        let mut phase_started = diagnostics_enabled.then_some(start_time);
        let mut phase_timings_us = diagnostics_enabled.then(Vec::new);

        let mut enter_phase = |phase: ScanProgressPhase| {
            if let (Some(phase_started), Some(phase_timings_us)) =
                (phase_started.as_mut(), phase_timings_us.as_mut())
            {
                let now = std::time::Instant::now();
                if let Some((_, last_elapsed)) = phase_timings_us.last_mut() {
                    let elapsed_us = now.duration_since(*phase_started).as_micros() as u64;
                    *last_elapsed = elapsed_us;
                }
                *phase_started = now;
                phase_timings_us.push((phase, 0));
            }
            on_phase(phase);
        };

        enter_phase(ScanProgressPhase::Setup);
        let mut context = self.prepare_scan_context(&log_path).await?;
        if !context.has_stack_trace {
            // Unsolved is decided before any analyzer runs, so the log gets no Autoscan
            // Report. A Standard run then moves it to Unsolved Logs, so later runs do not
            // scan it again.
            return Ok(AnalysisResult::unsolved(log_path));
        }

        enter_phase(ScanProgressPhase::Parse);
        let crashgen = self.resolve_crashgen_context(&log_path, &context);

        enter_phase(ScanProgressPhase::Analyze);
        // Preserve plugin load order for semantic guidance and downstream report sorting.
        let plugin_collection = self.collect_plugins(&context, &crashgen);
        let collector = AutoscanReportContributionCollector::new(
            self.crashgen_settings_analyzer(&crashgen.effective_crashgen_name),
            &self.suspect_analyzer,
            &self.mod_guidance_analyzer,
            &self.plugin_evidence_analyzer,
            &self.formid_finding_analyzer,
            self.named_record_finding_analyzer.as_ref(),
        );
        let contributions = collector
            .collect(AutoscanReportCollectionInput {
                crashgen_settings: &context.crashgen_settings,
                xse_modules: &context.xse_modules_for_settings,
                crashgen_version: crashgen.crashgen_version,
                config_layout: crashgen.config_layout,
                fake_bot_compatible_mode: crashgen.fake_bot_compatible_mode,
                main_error: &crashgen.main_error,
                combined_crash_text: &context.combined_crash_text,
                combined_crash_lines: &context.combined_crash_lines,
                system_segment_lines: &context.system_segment_lines,
                plugins: plugin_collection.plugins.as_ref(),
            })
            .await?;
        let suspect_count = contributions.suspect_count();
        let formid_count = contributions.formid_count();

        enter_phase(ScanProgressPhase::Finalize);

        let report_lines = AutoscanReportAssembler::new().assemble(
            &AutoscanReportFacts {
                classic_version: self.config.classic_version.clone(),
                crashlog_filename: crashgen.crashlog_filename.clone(),
                main_error: crashgen.main_error.clone(),
                crashgen_name: crashgen.effective_crashgen_name.clone(),
                crashgen_version: crashgen.crashgen_version_str.clone(),
                crashgen_status: crashgen.crashgen_status,
                fake_bot_compatible_mode: crashgen.fake_bot_compatible_mode,
                fcx_setup: self.scan_run_setup.clone(),
                plugin_limit_notice: self.plugin_limit_notice(&plugin_collection),
            },
            contributions,
        );

        if let (Some(phase_started), Some(phase_timings_us)) =
            (phase_started.as_ref(), phase_timings_us.as_mut())
            && let Some((_, last_elapsed)) = phase_timings_us.last_mut()
        {
            *last_elapsed = std::time::Instant::now()
                .duration_since(*phase_started)
                .as_micros() as u64;
        }

        let elapsed_us = start_time.elapsed().as_micros() as u64;
        let mut result = AnalysisResult::success(log_path, report_lines, elapsed_us);
        // Analysis no longer reads the context, so its lines move into the result
        // instead of being copied again (audit S8 counts the existing copies).
        if self.config.simplify_logs {
            result.simplified_log_lines = Some(std::mem::take(&mut context.processed_lines));
        }

        // Update statistics
        result.formid_count = formid_count;
        result.plugin_count = plugin_collection.plugin_count;
        result.suspect_count = suspect_count;

        if let Some(phase_timings_us) = phase_timings_us.as_ref() {
            let phase_summary = phase_timings_us
                .iter()
                .map(|(phase, elapsed_us)| format!("{phase:?}={elapsed_us}us"))
                .collect::<Vec<_>>()
                .join(", ");
            log::debug!(
                "scan diagnostics [{}]: total_us={}, phases=[{}]",
                result.log_path,
                elapsed_us,
                phase_summary
            );
        }

        Ok(result)
    }

    /// Returns a reference to the orchestrator's analysis configuration.
    ///
    /// Provides read-only access to the configuration used by this orchestrator instance.
    /// Useful for inspecting game settings, ignore lists, and pattern dictionaries after
    /// orchestrator creation.
    ///
    /// # Returns
    ///
    /// A reference to the `AnalysisConfig` used by this orchestrator.
    ///
    /// # Example
    ///
    /// ```ignore
    /// use classic_scanlog_core::{AnalysisConfig, OrchestratorCore};
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let config = AnalysisConfig::new("Fallout4".to_string(), "auto".to_string());
    /// let orchestrator = OrchestratorCore::new(config)?;
    ///
    /// // Access configuration after creation
    /// let config_ref = orchestrator.config();
    /// println!("Analyzing game: {}", config_ref.game);
    /// println!("Configured game: {}", config_ref.game);
    /// # Ok(())
    /// # }
    /// ```
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    pub fn config(&self) -> &AnalysisConfig {
        &self.config
    }

    // ============================================================================
    // Python-compatible helper methods
    // ============================================================================

    /// Reformats crash data inline as part of the processing pipeline.
    ///
    /// This method matches Python's `_reformat_crash_data_inline()` output exactly:
    /// 1. Locates the PLUGINS section (everything after the last `PLUGINS:` header)
    /// 2. Removes entire lines containing strings from `remove_list` if `simplify_logs` is enabled
    /// 3. Pads brackets (replaces spaces with zeros) within the PLUGINS section
    ///
    /// Lines after the last line starting with "PLUGINS:" are the plugins section;
    /// the header itself and everything above it are not. A log with no
    /// "PLUGINS:" header is treated as all plugins section, as the Python original
    /// did when its bottom-up scan never met the header.
    ///
    /// Generic over the line carrier so the scan path can pass lines borrowed
    /// from the file buffer; the returned vector is the only owned copy (audit S8).
    ///
    /// # Arguments
    ///
    /// * `lines` - The crash log lines to reformat
    ///
    /// # Returns
    ///
    /// A new vector of reformatted lines with:
    /// - Lines containing remove_list strings filtered out (if simplify_logs enabled)
    /// - Bracket padding applied in the PLUGINS section
    ///
    /// # Example
    ///
    /// ```text
    /// Before: "[ 1] MyMod.esp"
    /// After:  "[01] MyMod.esp"
    /// ```
    pub fn reformat_crash_data_inline<S: AsRef<str>>(&self, lines: &[S]) -> Vec<String> {
        // The Python original walked the log bottom-up and prepended to a deque so
        // it could flip out of the PLUGINS section at the first header it met.
        // Finding that same header (the last one) up front gives the identical
        // split in one forward pass that appends in order.
        let plugins_start = lines
            .iter()
            .rposition(|line| line.as_ref().starts_with("PLUGINS:"))
            .map_or(0, |header| header + 1);

        // Pre-compute remove set for efficiency
        let should_simplify = self.config.simplify_logs && !self.config.remove_list.is_empty();

        let mut processed_lines = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            let line = line.as_ref();

            // Remove entire lines if Simplify Logs is enabled and line contains a remove string
            if should_simplify
                && self
                    .config
                    .remove_list
                    .iter()
                    .any(|remove_str| line.contains(remove_str.as_str()))
            {
                continue;
            }

            // Replace all spaces inside the load order [brackets] with 0s in the
            // PLUGINS section. This maintains consistency between different
            // versions of Buffout 4. Example: "[ 1]" -> "[01]", "[  A]" -> "[00A]".
            // A line whose format is unexpected is kept as it is.
            if index >= plugins_start
                && let Some((indent, rest)) = line.split_once('[')
                && let Some((fid, name)) = rest.split_once(']')
                && fid.contains(' ')
            {
                processed_lines.push(format!("{}[{}]{}", indent, fid.replace(' ', "0"), name));
            } else {
                processed_lines.push(line.to_string());
            }
        }

        processed_lines
    }

    async fn prepare_scan_context(&self, log_path: &str) -> Result<ScanAnalysisContext> {
        let log_content = self.file_io.read_file(Path::new(log_path)).await?;
        // Borrow the lines from the file buffer; reformatting makes the one owned copy.
        let raw_lines: Vec<&str> = log_content.lines().collect();
        let processed_lines = self.reformat_crash_data_inline(&raw_lines);
        let mut context = ScanAnalysisContext::from_processed_lines(&self.parser, processed_lines);
        if self.config.simplify_logs && !self.config.remove_list.is_empty() {
            // Unsolved describes the log on disk, not CLASSIC's filtered view of it. A
            // Simplify Logs rule that strips stack lines must not get an intact log moved to
            // Unsolved Logs, so the check re-reads the unfiltered segments. Without Simplify
            // Logs the only rewrite is plugin-index padding, which never touches a trace.
            context.has_stack_trace =
                segments_have_stack_trace(&self.parser.parse_all_sections_borrowed(&raw_lines));
        }
        Ok(context)
    }

    fn resolve_crashgen_context(
        &self,
        log_path: &str,
        context: &ScanAnalysisContext,
    ) -> CrashgenScanContext {
        let crashlog_filename = Path::new(log_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(log_path)
            .to_string();

        let header_info = self
            .parser
            .parse_crash_header(&context.processed_lines)
            .unwrap_or_default();
        let crashgen_version_str = header_info
            .get("crashgen_version")
            .cloned()
            .unwrap_or_default();
        let fake_bot_compatible_mode = Self::is_fake_bot_compatible_mode(
            &crashgen_version_str,
            &context.xse_modules_for_settings,
        );
        let effective_crashgen_name = if fake_bot_compatible_mode {
            self.config.crashgen_name.clone()
        } else {
            self.resolve_effective_crashgen_name(
                &crashgen_version_str,
                &context.xse_modules_for_settings,
            )
        };
        let detected_game_version_str =
            header_info.get("game_version").cloned().unwrap_or_default();
        let main_error = header_info.get("main_error").cloned().unwrap_or_else(|| {
            context
                .processed_lines
                .iter()
                .find(|line| line.starts_with("Unhandled exception"))
                .cloned()
                .unwrap_or_default()
        });
        let crashgen_status = if crashgen_version_str.trim().is_empty() || fake_bot_compatible_mode
        {
            None
        } else {
            let (_parsed, status) = self
                .check_crashgen_version_for_detected_game_with_crashgen_name(
                    &crashgen_version_str,
                    &detected_game_version_str,
                    &effective_crashgen_name,
                );
            Some(status)
        };
        let crashgen_version = {
            let parsed = crashgen_version_gen(&crashgen_version_str);
            if parsed.major == 0 && parsed.minor == 0 && parsed.patch == 0 {
                None
            } else {
                Some(parsed.to_tuple())
            }
        };
        let config_layout = self.derive_scanlog_config_layout(&detected_game_version_str);

        CrashgenScanContext {
            crashlog_filename,
            crashgen_version_str,
            detected_game_version_str,
            main_error,
            fake_bot_compatible_mode,
            effective_crashgen_name,
            crashgen_status,
            crashgen_version,
            config_layout,
        }
    }

    /// Parses this log's plugin list and classifies its `[FF]` plugin-limit marker.
    ///
    /// The limit check reads the game and crashgen versions from this log's own header,
    /// because what `[FF]` means depends on the game and crashgen that wrote the log, not
    /// on the configured game. The configured versions are used only when the header
    /// lacks one. A parse failure yields no plugins and no limit, as before.
    fn collect_plugins(
        &self,
        context: &ScanAnalysisContext,
        crashgen: &CrashgenScanContext,
    ) -> PluginCollection {
        let Some(ref analyzer) = self.plugin_analyzer else {
            return PluginCollection::default();
        };
        if context.plugin_lines.is_empty() {
            return PluginCollection::default();
        }
        let game_version = non_empty_or(
            &crashgen.detected_game_version_str,
            &self.config.game_version,
        );
        let crashgen_version =
            non_empty_or(&crashgen.crashgen_version_str, &self.config.crashgen_latest);
        analyzer
            .loadorder_scan_log(
                &context.plugin_lines,
                Some(game_version),
                Some(crashgen_version),
            )
            .map_or_else(
                |_| PluginCollection::default(),
                // A disabled check (NG with a pre-1.37 crashgen, whose [FF] is not the
                // limit) never reports the limit as triggered, so it needs no notice.
                |(plugins, limit_triggered, _limit_check_disabled)| PluginCollection {
                    plugin_count: plugins.len(),
                    plugins: Some(plugins),
                    plugin_limit_reached: limit_triggered,
                },
            )
    }

    /// Returns the authored plugin-limit notice when this log hit the limit and the
    /// installed YAML Data supplies notice text.
    fn plugin_limit_notice(&self, plugins: &PluginCollection) -> Option<String> {
        let notice = &self.config.plugin_limit_notice;
        (plugins.plugin_limit_reached && !notice.trim().is_empty()).then(|| notice.clone())
    }

    /// Creates a RecordScanner configured for this orchestrator.
    ///
    /// # Returns
    ///
    /// A `RecordScanner` instance configured with the classic records list
    /// and ignore records from the analysis configuration.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    pub fn create_record_scanner(&self) -> RecordScanner {
        RecordScanner::new(
            self.config.classic_records_list.clone(),
            self.config.ignore_records.clone(),
        )
    }

    /// Checks crashgen version against a list of supported version floors.
    ///
    /// This supports multiple configured version floors per game version.
    ///
    /// # Arguments
    ///
    /// * `crashgen_version_str` - The crashgen version string from the crash log
    /// * `valid_versions` - Slice of supported version floor strings for the game version
    ///
    /// # Returns
    ///
    /// A tuple of (parsed_version, CrashgenVersionStatus).
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    pub fn check_crashgen_version_list(
        &self,
        crashgen_version_str: &str,
        valid_versions: &[&str],
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = crashgen_version_gen(crashgen_version_str);
        let status = check_crashgen_version_status(crashgen_version_str, valid_versions);
        (current, status)
    }

    /// Checks crashgen version using the detected game version and registry-backed version floors.
    // Exercised only by the sibling unit tests; there is no production caller.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn check_crashgen_version_for_detected_game(
        &self,
        crashgen_version_str: &str,
        detected_game_version_str: &str,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        self.check_crashgen_version_for_detected_game_with_name(
            crashgen_version_str,
            detected_game_version_str,
            None,
        )
    }

    fn check_crashgen_version_for_detected_game_with_crashgen_name(
        &self,
        crashgen_version_str: &str,
        detected_game_version_str: &str,
        crashgen_name: &str,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        self.check_crashgen_version_for_detected_game_with_name(
            crashgen_version_str,
            detected_game_version_str,
            Some(crashgen_name),
        )
    }

    fn check_crashgen_version_for_detected_game_with_name(
        &self,
        crashgen_version_str: &str,
        detected_game_version_str: &str,
        crashgen_name: Option<&str>,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = crashgen_version_gen(crashgen_version_str);

        let Some(detected_game_version) =
            self.parse_detected_game_version(detected_game_version_str)
        else {
            return (current, CrashgenVersionStatus::NoSupportedVersion);
        };

        let registry = self.config.version_registry.registry();
        let match_result = registry.match_version(
            &detected_game_version,
            &self.config.game,
            self.config
                .selected_version
                .as_ref()
                .is_some_and(|info| info.is_vr),
        );

        let (floor_versions, exception_versions) = match match_result.version_info {
            Some(ref version_info) => {
                let effective_crashgen_name = crashgen_name
                    .and_then(Self::trimmed_crashgen_name)
                    .or_else(|| {
                        Self::crashgen_name_from_version_string(version_info, crashgen_version_str)
                    })
                    .or_else(|| Self::trimmed_crashgen_name(&self.config.crashgen_name));

                let matching_configs = effective_crashgen_name.map_or_else(
                    || version_info.crashgen_versions.iter().collect::<Vec<_>>(),
                    |name| Self::crashgen_configs_for_name(version_info, name),
                );

                let mut floor_versions = Vec::new();
                let mut exception_versions = Vec::new();
                for config in matching_configs {
                    if config.exact_match {
                        exception_versions.push(config.version.as_str());
                    } else {
                        floor_versions.push(config.version.as_str());
                    }
                }

                (floor_versions, exception_versions)
            }
            None => (Vec::new(), Vec::new()),
        };

        let status = check_crashgen_version_status_with_exceptions(
            crashgen_version_str,
            &floor_versions,
            &exception_versions,
        );
        (current, status)
    }

    /// Parse the detected game version header into a registry-compatible version object.
    fn parse_detected_game_version(
        &self,
        detected_game_version_str: &str,
    ) -> Option<RegistryGameVersion> {
        let parsed = crashgen_version_gen(detected_game_version_str);
        if parsed.major == 0 && parsed.minor == 0 && parsed.patch == 0 {
            return None;
        }

        let major = u32::try_from(parsed.major).ok()?;
        let minor = u32::try_from(parsed.minor).ok()?;
        let patch = u32::try_from(parsed.patch).ok()?;
        Some(RegistryGameVersion::new(major, minor, patch, 0))
    }

    fn derive_scanlog_config_layout(
        &self,
        detected_game_version_str: &str,
    ) -> classic_config_core::ConfigLayout {
        if self
            .parse_detected_game_version(detected_game_version_str)
            .is_some()
        {
            classic_config_core::ConfigLayout::Og
        } else {
            classic_config_core::ConfigLayout::Unknown
        }
    }

    // ============================================================================
    // Loadorder.txt support
    // ============================================================================

    /// Checks if a loadorder.txt file exists in the specified directory.
    ///
    /// # Arguments
    ///
    /// * `dir_path` - Directory path to check for loadorder.txt
    ///
    /// # Returns
    ///
    /// `true` if loadorder.txt exists.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    pub fn check_loadorder_exists(dir_path: &Path) -> bool {
        dir_path.join("loadorder.txt").exists()
    }

    // ============================================================================
    // Batch report writing
    // ============================================================================

    pub(crate) async fn write_autoscan_report(
        &self,
        log_path: &Path,
        report_lines: &[String],
    ) -> Result<PathBuf> {
        write_autoscan_report(&self.file_io, log_path, report_lines).await
    }

    /// Writes the Simplified Logs copy of `log_path` into `directory` through this
    /// orchestrator's file I/O, and returns the copy's path.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::ScanLogError::ReportError`] when the folder or the copy cannot
    /// be written.
    pub(crate) async fn write_simplified_log(
        &self,
        directory: &Path,
        log_path: &Path,
        lines: &[String],
    ) -> Result<PathBuf> {
        crate::simplified_logs::write_simplified_log(&self.file_io, directory, log_path, lines)
            .await
    }

    // ============================================================================
    // Feature completeness check
    // ============================================================================

    /// Checks if this orchestrator has all features required for Rust-first processing.
    ///
    /// A feature-complete orchestrator can replace Python's OrchestratorCore for
    /// both single-log and batch processing. This includes:
    /// - Plugin analysis support
    /// - Crash Suspect analysis support
    /// - Optional database pool (not required for feature completeness)
    ///
    /// # Returns
    ///
    /// `true` if all required features are available.
    // No caller at all, not even a test: dead surface left for the dead-code retirement work.
    #[allow(dead_code)]
    #[must_use]
    pub fn is_feature_complete(&self) -> bool {
        // Required features:
        // 1. Plugin analyzer must be available
        // 2. Crash Suspect Analyzer is mandatory and validated during construction
        // Database pool is optional (degrades gracefully)
        self.plugin_analyzer.is_some()
    }
}

#[cfg(test)]
#[path = "orchestrator_tests.rs"]
mod tests;
