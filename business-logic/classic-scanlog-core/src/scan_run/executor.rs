//! Immutable per-run executor for Crash Log analysis and durable per-log finalization.
//!
//! Depends strictly one-way on `types` and `intake` (plus `test_support` under
//! `#[cfg(test)]`). Constructed once per Crash Log Scan Run after intake and any
//! Local Ignore recovery settlement, [`ScanRunExecutor`] owns:
//! - Focused Semantic Analyzer construction
//! - Per-log reading, Simplify Logs inline reformatting, and segmentation
//! - Unsolved Logs stack-trace detection
//! - Private Autoscan Report Contribution collection (including ADR-0005's
//!   disabled-lookup retry exception for FormID Value Lookup failures)
//! - Private byte-stable Autoscan Report Assembly and persistence
//! - Simplify Logs copy writing
//! - Standard-run Unsolved Logs relocation
//!
//! Each admitted log resolves directly to its terminal [`LogResult`] without
//! intermediate copy structs or mutable lifecycle hooks.

use super::intake::AnalysisConfig;
use super::types::{
    CrashLogScanSetupResult, LogDisposition, LogFailure, LogFailureStage, LogResult,
    ScanProgressPhase,
};
use crate::analyzer::AnalyzerError;
use crate::autoscan_report_contribution_collector::{
    AutoscanReportCollectionInput, AutoscanReportContributionCollector,
};
use crate::crash_suspect_analyzer::CrashSuspectAnalyzer;
use crate::crashgen_settings_analyzer::CrashgenSettingsAnalyzer;
use crate::error::{Result, ScanLogError};
use crate::formid_finding_analyzer::FormIDFindingAnalyzer;
use crate::mod_guidance_analyzer::ModGuidanceAnalyzer;
use crate::named_record_finding_analyzer::NamedRecordFindingAnalyzer;
use crate::parser::LogParser;
use crate::plugin_analyzer::PluginAnalyzer;
use crate::plugin_evidence_analyzer::PluginEvidenceAnalyzer;
use crate::report::{
    AutoscanReportAssembler, AutoscanReportFacts, autoscan_report_path, write_autoscan_report,
};
use crate::segment_key;
use crate::version::{
    CrashgenVersion, CrashgenVersionStatus, check_crashgen_version_status_with_exceptions,
    crashgen_version_gen, is_fake_bot_compatible_buffout_version,
};
use classic_config_core::{ConfigLayout, CrashgenSettingsSnapshot};
use classic_database_core::FormIdValueLookup;
use classic_file_io_core::FileIOCore;
use classic_version_registry_core::{
    CrashgenConfig, GameVersion as RegistryGameVersion, VersionInfo, get_version_registry,
};
use indexmap::IndexMap;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

#[cfg(test)]
use super::test_support::ScanRunTestHooks;

/// Message recorded for an Unsolved Crash Log, one with no stack trace of any form.
///
/// A missing plugin list alone does not make a log Unsolved; only the absence of both
/// the probable call stack and the raw stack dump does.
pub(super) const UNSOLVED_NO_STACK_TRACE_MESSAGE: &str = "Unsolved Crash Log: it has no stack trace \
     (no PROBABLE CALL STACK or STACK section), so CLASSIC cannot analyze it";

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

/// Plugin facts parsed from one Crash Log's plugin list.
#[derive(Default)]
struct PluginCollection {
    /// Plugins in load order, or `None` when the list was absent or failed to parse.
    plugins: Option<IndexMap<String, String>>,
    plugin_count: usize,
    /// Whether the list shows the `[FF]` index on a game version where it means the limit.
    plugin_limit_reached: bool,
}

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

/// Returns `value` unless it is blank, otherwise `fallback`.
fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.trim().is_empty() {
        fallback
    } else {
        value
    }
}

/// Converts a focused analyzer configuration error into a `ScanLogError::ConfigError`.
fn analyzer_config_error(error: AnalyzerError) -> ScanLogError {
    ScanLogError::ConfigError(error.formatted_message())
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

/// Extract module names (DLL filenames) from module segment lines.
///
/// Extracts just the module filename (e.g., "f4se_loader.dll") from module lines
/// that may include version info (e.g., "f4se_loader.dll v0.6.20").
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

/// Builds the ordered per-log failure list from independently captured stage errors.
pub(super) fn collect_log_failures(
    analysis_error: Option<String>,
    report_write_error: Option<String>,
    unsolved_logs_finalization_error: Option<String>,
) -> Vec<LogFailure> {
    [
        analysis_error.map(|message| LogFailure {
            stage: LogFailureStage::Analysis,
            message,
        }),
        report_write_error.map(|message| LogFailure {
            stage: LogFailureStage::ReportWrite,
            message,
        }),
        unsolved_logs_finalization_error.map(|message| LogFailure {
            stage: LogFailureStage::UnsolvedLogsFinalization,
            message,
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Immutable per-run executor for Crash Log analysis and durable finalization.
///
/// Constructed once per Crash Log Scan Run (after intake and any Local Ignore
/// recovery settlement) and shared across per-log blocking tasks via `Arc`.
pub(super) struct ScanRunExecutor {
    config: AnalysisConfig,
    /// Immutable setup snapshot owned by the enclosing Crash Log Scan Run.
    scan_run_setup: Option<Arc<CrashLogScanSetupResult>>,
    file_io: FileIOCore,
    parser: LogParser,
    plugin_analyzer: PluginAnalyzer,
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
    /// Destination directory for Standard-run Unsolved Logs relocation, when enabled.
    unsolved_logs_destination: Option<PathBuf>,
    /// Destination directory for Simplify Logs copies, when Simplify Logs is enabled.
    simplified_logs_directory: Option<PathBuf>,
    #[cfg(test)]
    test_hooks: ScanRunTestHooks,
}

impl ScanRunExecutor {
    /// Builds one immutable executor for a prepared Crash Log Scan Run.
    ///
    /// All reusable Focused Semantic Analyzers and parsers are constructed and
    /// validated upfront so invalid configuration fails the run once at
    /// `InfrastructureErrorStage::Initialization` rather than per log.
    pub(super) fn new(
        config: AnalysisConfig,
        scan_run_setup: Option<Arc<CrashLogScanSetupResult>>,
        formid_lookup: FormIdValueLookup,
        unsolved_logs_destination: Option<PathBuf>,
        simplified_logs_directory: Option<PathBuf>,
        #[cfg(test)] test_hooks: ScanRunTestHooks,
    ) -> Result<Self> {
        let plugin_analyzer = PluginAnalyzer::new(
            config.ignore_plugins.clone(),
            config.ignore_list.clone(),
            config.crashgen_name.clone(),
            config.game_version.clone(),
            config.game_version_vr.clone(),
        )?;
        let plugin_evidence_analyzer = PluginEvidenceAnalyzer::new(config.ignore_plugins.clone())
            .map_err(analyzer_config_error)?;

        let suspect_analyzer = CrashSuspectAnalyzer::new(
            config.suspect_error_rules.clone(),
            config.suspect_stack_rules.clone(),
        )
        .map_err(analyzer_config_error)?;

        let mod_guidance_analyzer = ModGuidanceAnalyzer::new(
            config.mods_conf.clone(),
            config.mods_freq.clone(),
            config.mods_solu.clone(),
            config.mods_core.clone(),
        )
        .map_err(analyzer_config_error)?;

        // An absent handle means Named Record Finding analysis is not configured.
        let named_record_finding_analyzer = if !config.classic_records_list.is_empty() {
            Some(
                NamedRecordFindingAnalyzer::new(
                    config.classic_records_list.clone(),
                    config.ignore_records.clone(),
                )
                .map_err(analyzer_config_error)?,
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

        let effective_lookup = if config.show_formid_values {
            formid_lookup
        } else {
            FormIdValueLookup::disabled()
        };

        Ok(Self {
            config,
            scan_run_setup,
            file_io: FileIOCore::new("utf-8", "ignore", 100, 50),
            parser: LogParser::new(None)?,
            plugin_analyzer,
            plugin_evidence_analyzer,
            formid_finding_analyzer: FormIDFindingAnalyzer::new(effective_lookup),
            suspect_analyzer,
            mod_guidance_analyzer,
            crashgen_settings_analyzer,
            addictol_settings_analyzer,
            named_record_finding_analyzer,
            unsolved_logs_destination,
            simplified_logs_directory,
            #[cfg(test)]
            test_hooks,
        })
    }

    /// Analyzes and durably finalizes one admitted Crash Log into its terminal [`LogResult`].
    ///
    /// This method never consults cancellation. It returns only after report persistence,
    /// optional Simplify Logs copying, and applicable Standard-run Unsolved Logs relocation
    /// have resolved. Unsolved Logs destinations are claimed atomically, so overlapping runs
    /// cannot overwrite one another before their terminal events are published.
    pub(super) async fn execute_log<F>(
        &self,
        discovery_index: usize,
        crash_log: PathBuf,
        on_phase: F,
    ) -> LogResult
    where
        F: FnMut(ScanProgressPhase),
    {
        #[cfg(test)]
        if let Some(delay) = self.test_hooks.analysis_delay(discovery_index) {
            tokio::time::sleep(delay).await;
        }

        #[cfg(test)]
        if let Some(message) = self.test_hooks.analysis_failure(discovery_index) {
            return self
                .finalize_unsuccessful_log(
                    discovery_index,
                    crash_log,
                    LogDisposition::Failed,
                    Some(message.to_string()),
                    Some(message.to_string()),
                )
                .await;
        }

        self.analyze_and_finalize_log(discovery_index, crash_log, on_phase)
            .await
    }

    async fn analyze_and_finalize_log<F>(
        &self,
        discovery_index: usize,
        crash_log: PathBuf,
        mut on_phase: F,
    ) -> LogResult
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
        let context = match self.prepare_scan_context(&crash_log).await {
            Ok(context) => context,
            Err(error) => {
                let text = error.to_string();
                return self
                    .finalize_unsuccessful_log(
                        discovery_index,
                        crash_log,
                        LogDisposition::Failed,
                        Some(text.clone()),
                        Some(text),
                    )
                    .await;
            }
        };
        if !context.has_stack_trace {
            // Unsolved is decided before any analyzer runs, so the log gets no Autoscan
            // Report. A Standard run then moves it to Unsolved Logs, so later runs do not
            // scan it again.
            return self
                .finalize_unsuccessful_log(
                    discovery_index,
                    crash_log,
                    LogDisposition::Unsolved,
                    None,
                    Some(UNSOLVED_NO_STACK_TRACE_MESSAGE.to_string()),
                )
                .await;
        }

        enter_phase(ScanProgressPhase::Parse);
        let crashgen = self.resolve_crashgen_context(&crash_log, &context);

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
        let contributions = match collector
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
            .await
        {
            Ok(contributions) => contributions,
            Err(error) => {
                let text = error.to_string();
                return self
                    .finalize_unsuccessful_log(
                        discovery_index,
                        crash_log,
                        LogDisposition::Failed,
                        Some(text.clone()),
                        Some(text),
                    )
                    .await;
            }
        };
        let suspect_count = contributions.suspect_count();
        let formid_count = contributions.formid_count();
        let plugin_count = plugin_collection.plugin_count;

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

        let processing_time_us = start_time.elapsed().as_micros() as u64;
        let processing_time_ms = if processing_time_us > 0 {
            (processing_time_us / 1000).max(1)
        } else {
            0
        };

        if let Some(phase_timings_us) = phase_timings_us.as_ref() {
            let phase_summary = phase_timings_us
                .iter()
                .map(|(phase, elapsed_us)| format!("{phase:?}={elapsed_us}us"))
                .collect::<Vec<_>>()
                .join(", ");
            log::debug!(
                "scan diagnostics [{}]: total_us={}, phases=[{}]",
                crash_log.display(),
                processing_time_us,
                phase_summary
            );
        }

        let mut disposition = LogDisposition::Succeeded;
        let mut message = None;
        let mut autoscan_report = None;
        let mut report_write_error = None;

        if !report_lines.is_empty() {
            match write_autoscan_report(&self.file_io, &crash_log, &report_lines).await {
                Ok(path) => autoscan_report = Some(path),
                Err(write_error) => {
                    disposition = LogDisposition::Failed;
                    let text = write_error.to_string();
                    report_write_error = Some(text.clone());
                    message = Some(text);
                }
            }
        }

        // The copy is a convenience, not part of the durable unit. Failing the log over it
        // would send a Crash Log that scanned fine to Unsolved Logs, so a failed copy is
        // only logged.
        if disposition == LogDisposition::Succeeded
            && self.config.simplify_logs
            && let Some(directory) = self.simplified_logs_directory.as_deref()
            && let Err(copy_error) = crate::simplified_logs::write_simplified_log(
                &self.file_io,
                directory,
                &crash_log,
                &context.processed_lines,
            )
            .await
        {
            tracing::warn!(
                "Simplify Logs could not write a copy of {}: {}",
                crash_log.display(),
                copy_error
            );
        }

        let mut moved_to_unsolved_logs = false;
        let mut unsolved_logs_finalization_error = None;
        if disposition == LogDisposition::Failed
            && let Some(directory) = self.unsolved_logs_destination.as_deref()
        {
            let finalization = move_unsolved_artifacts(
                &crash_log,
                directory,
                #[cfg(test)]
                &self.test_hooks,
            )
            .await;
            moved_to_unsolved_logs = finalization.moved_any;
            if let Some(move_error) = finalization.error {
                unsolved_logs_finalization_error = Some(move_error.clone());
                message = Some(match message {
                    Some(existing) => format!("{existing}; {move_error}"),
                    None => move_error,
                });
            }
        }

        let failures =
            collect_log_failures(None, report_write_error, unsolved_logs_finalization_error);

        LogResult {
            discovery_index,
            crash_log,
            autoscan_report,
            disposition,
            failures,
            message,
            moved_to_unsolved_logs,
            processing_time_us,
            processing_time_ms,
            formid_count,
            plugin_count,
            suspect_count,
        }
    }

    async fn finalize_unsuccessful_log(
        &self,
        discovery_index: usize,
        crash_log: PathBuf,
        mut disposition: LogDisposition,
        analysis_error: Option<String>,
        mut message: Option<String>,
    ) -> LogResult {
        let mut moved_to_unsolved_logs = false;
        let mut unsolved_logs_finalization_error = None;
        if let Some(directory) = self.unsolved_logs_destination.as_deref() {
            let finalization = move_unsolved_artifacts(
                &crash_log,
                directory,
                #[cfg(test)]
                &self.test_hooks,
            )
            .await;
            moved_to_unsolved_logs = finalization.moved_any;
            if let Some(move_error) = finalization.error {
                // A move that went wrong is a real failure, so an Unsolved log reports it as
                // Failed rather than hiding a filesystem error behind a non-error disposition.
                disposition = LogDisposition::Failed;
                unsolved_logs_finalization_error = Some(move_error.clone());
                message = Some(match message {
                    Some(existing) => format!("{existing}; {move_error}"),
                    None => move_error,
                });
            }
        }

        let failures = collect_log_failures(analysis_error, None, unsolved_logs_finalization_error);

        LogResult {
            discovery_index,
            crash_log,
            autoscan_report: None,
            disposition,
            failures,
            message,
            moved_to_unsolved_logs,
            processing_time_us: 0,
            processing_time_ms: 0,
            formid_count: 0,
            plugin_count: 0,
            suspect_count: 0,
        }
    }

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
        .map_err(analyzer_config_error)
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

    /// Reformats crash data inline as part of the processing pipeline:
    /// 1. Locates the PLUGINS section (everything after the last `PLUGINS:` header)
    /// 2. Removes entire lines containing strings from `remove_list` if `simplify_logs` is enabled
    /// 3. Pads brackets (replaces spaces with zeros) within the PLUGINS section
    fn reformat_crash_data_inline<S: AsRef<str>>(&self, lines: &[S]) -> Vec<String> {
        let plugins_start = lines
            .iter()
            .rposition(|line| line.as_ref().starts_with("PLUGINS:"))
            .map_or(0, |header| header + 1);

        let should_simplify = self.config.simplify_logs && !self.config.remove_list.is_empty();

        let mut processed_lines = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            let line = line.as_ref();

            if should_simplify
                && self
                    .config
                    .remove_list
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
                processed_lines.push(format!("{}[{}]{}", indent, fid.replace(' ', "0"), name));
            } else {
                processed_lines.push(line.to_string());
            }
        }

        processed_lines
    }

    async fn prepare_scan_context(&self, log_path: &Path) -> Result<ScanAnalysisContext> {
        let log_content = self.file_io.read_file(log_path).await?;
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
        log_path: &Path,
        context: &ScanAnalysisContext,
    ) -> CrashgenScanContext {
        let crashlog_filename = log_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| log_path.to_string_lossy().into_owned());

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
            let (_parsed, status) = self.check_crashgen_version_for_detected_game_with_name(
                &crashgen_version_str,
                &detected_game_version_str,
                Some(&effective_crashgen_name),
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
        if context.plugin_lines.is_empty() {
            return PluginCollection::default();
        }
        let game_version = non_empty_or(
            &crashgen.detected_game_version_str,
            &self.config.game_version,
        );
        let crashgen_version =
            non_empty_or(&crashgen.crashgen_version_str, &self.config.crashgen_latest);
        self.plugin_analyzer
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

        let registry = get_version_registry();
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

    fn derive_scanlog_config_layout(&self, detected_game_version_str: &str) -> ConfigLayout {
        if self
            .parse_detected_game_version(detected_game_version_str)
            .is_some()
        {
            ConfigLayout::Og
        } else {
            ConfigLayout::Unknown
        }
    }
}

/// Complete best-effort movement state for both a Crash Log and its Autoscan Report.
struct UnsolvedLogsFinalization {
    moved_any: bool,
    error: Option<String>,
}

/// Attempts both artifacts and retains partial success if either move fails.
async fn move_unsolved_artifacts(
    log_path: &Path,
    destination_dir: &Path,
    #[cfg(test)] test_hooks: &ScanRunTestHooks,
) -> UnsolvedLogsFinalization {
    let autoscan_path = autoscan_report_path(log_path);
    let mut moved_any = false;
    let mut errors = Vec::new();

    for source in [log_path, autoscan_path.as_path()] {
        #[cfg(test)]
        if let Some(message) = test_hooks.movement_failure() {
            errors.push(message);
            continue;
        }

        match move_file_if_exists(source, destination_dir).await {
            Ok(moved) => {
                moved_any |= moved;
                #[cfg(test)]
                if moved {
                    test_hooks.record_movement_success();
                }
            }
            Err(error) => errors.push(error.to_string()),
        }
    }

    UnsolvedLogsFinalization {
        moved_any,
        error: (!errors.is_empty()).then(|| errors.join("; ")),
    }
}

/// Copies one existing artifact into an atomically claimed destination, syncs it, then deletes
/// the source. Failures remove the incomplete claim on a best-effort basis and retain the source.
async fn move_file_if_exists(source: &Path, destination_dir: &Path) -> Result<bool> {
    match tokio::fs::metadata(source).await {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(ScanLogError::IoError(error)),
    }

    tokio::fs::create_dir_all(destination_dir).await?;
    let file_name = source.file_name().ok_or_else(|| {
        ScanLogError::InvalidInput(format!(
            "Cannot move path without file name: {}",
            source.display()
        ))
    })?;
    let destination = destination_dir.join(file_name);
    if source == destination {
        return Ok(false);
    }

    let mut source_file = tokio::fs::File::open(source).await?;
    let (destination, mut destination_file) = claim_available_destination(destination).await?;
    if let Err(error) = tokio::io::copy(&mut source_file, &mut destination_file).await {
        drop(destination_file);
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    if let Err(error) = destination_file.sync_all().await {
        drop(destination_file);
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    drop(destination_file);
    drop(source_file);

    if let Err(error) = tokio::fs::remove_file(source).await {
        cleanup_incomplete_destination(&destination).await;
        return Err(ScanLogError::IoError(error));
    }
    Ok(true)
}

/// Atomically reserves the first collision-safe destination without replacing existing data.
async fn claim_available_destination(destination: PathBuf) -> Result<(PathBuf, tokio::fs::File)> {
    let parent = destination.parent().unwrap_or_else(|| Path::new(""));
    let stem = destination
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_else(|| "artifact".into());
    let extension = destination
        .extension()
        .map(|extension| extension.to_string_lossy());

    for suffix in 0usize.. {
        let candidate = if suffix == 0 {
            destination.clone()
        } else {
            let candidate_name = match extension.as_ref() {
                Some(extension) if !extension.is_empty() => {
                    format!("{stem}-{suffix}.{extension}")
                }
                _ => format!("{stem}-{suffix}"),
            };
            parent.join(candidate_name)
        };

        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(ScanLogError::IoError(error)),
        }
    }

    Err(ScanLogError::Internal(format!(
        "Could not find available Unsolved Logs destination for {}",
        destination.display()
    )))
}

/// Removes a destination claim when copying cannot complete, preserving the source artifact.
async fn cleanup_incomplete_destination(destination: &Path) {
    // The originating I/O failure is more useful than a secondary best-effort cleanup error.
    let _ = tokio::fs::remove_file(destination).await;
}

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;
