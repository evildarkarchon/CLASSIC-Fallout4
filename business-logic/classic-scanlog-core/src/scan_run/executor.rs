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
use crate::crash_log_document::{
    self, GpuVendor, ParseOptions, ParsedCrashLog, PluginLimitStatus, has_real_buffout_module,
    normalize_registry_game_id,
};
use crate::crash_suspect_analyzer::CrashSuspectAnalyzer;
use crate::crashgen_settings_analyzer::CrashgenSettingsAnalyzer;
use crate::error::{Result, ScanLogError};
use crate::formid_finding_analyzer::FormIDFindingAnalyzer;
use crate::mod_guidance_analyzer::ModGuidanceAnalyzer;
use crate::named_record_finding_analyzer::NamedRecordFindingAnalyzer;
use crate::plugin_evidence_analyzer::PluginEvidenceAnalyzer;
use crate::report::{
    AutoscanReportAssembler, AutoscanReportFacts, autoscan_report_path, write_autoscan_report,
};
use crate::version::{
    CrashgenVersion, CrashgenVersionStatus, check_crashgen_version_status_with_exceptions,
    crashgen_version_gen,
};
use classic_database_core::FormIdValueLookup;
use classic_file_io_core::FileIOCore;
use classic_version_registry_core::{
    CrashgenConfig, GameVersion as RegistryGameVersion, VersionInfo, get_version_registry,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
use super::test_support::ScanRunTestHooks;

/// Message recorded for an Unsolved Crash Log, one with no stack trace of any form.
///
/// A missing plugin list alone does not make a log Unsolved; only the absence of both
/// the probable call stack and the raw stack dump does.
pub(super) const UNSOLVED_NO_STACK_TRACE_MESSAGE: &str = "Unsolved Crash Log: it has no stack trace \
     (no PROBABLE CALL STACK or STACK section), so CLASSIC cannot analyze it";

struct CrashgenScanContext {
    crashlog_filename: String,
    effective_crashgen_name: String,
    crashgen_status: Option<CrashgenVersionStatus>,
}

/// Converts a focused analyzer configuration error into a `ScanLogError::ConfigError`.
fn analyzer_config_error(error: AnalyzerError) -> ScanLogError {
    ScanLogError::ConfigError(error.formatted_message())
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
        let doc = match self.prepare_parsed_document(&crash_log).await {
            Ok(doc) => doc,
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
        if !doc.has_stack_trace {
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
        let crashgen = self.resolve_crashgen_context(&crash_log, &doc);

        enter_phase(ScanProgressPhase::Analyze);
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
                crashgen_settings: &doc.crashgen_settings,
                xse_modules: &doc.loaded_modules,
                crashgen_version: doc.header.parsed_crashgen_version,
                config_layout: doc.config_layout,
                fake_bot_compatible_mode: doc.fake_bot_compatible_mode,
                main_error: &doc.header.main_error,
                combined_crash_text: &doc.combined_crash_text,
                combined_crash_lines: &doc.combined_crash_lines,
                gpu_vendor: doc.gpu_vendor.map(GpuVendor::as_str),
                plugins: doc.plugins.as_ref(),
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
        let plugin_count = doc.plugins.as_ref().map_or(0, |plugins| plugins.len());

        enter_phase(ScanProgressPhase::Finalize);

        let report_lines = AutoscanReportAssembler::new().assemble(
            &AutoscanReportFacts {
                classic_version: self.config.classic_version.clone(),
                crashlog_filename: crashgen.crashlog_filename.clone(),
                main_error: doc.header.main_error.clone(),
                crashgen_name: crashgen.effective_crashgen_name.clone(),
                crashgen_version: doc.header.crashgen_version.clone(),
                crashgen_status: crashgen.crashgen_status,
                fake_bot_compatible_mode: doc.fake_bot_compatible_mode,
                fcx_setup: self.scan_run_setup.clone(),
                plugin_limit_notice: self.plugin_limit_notice(doc.plugin_limit),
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
                &doc.processed_lines,
            )
            .await
        {
            tracing::warn!(
                "Simplify Logs could not write a copy of {}: {}",
                crash_log.display(),
                copy_error
            );
        }

        let (moved_to_unsolved_logs, unsolved_logs_finalization_error) =
            if disposition == LogDisposition::Failed {
                self.finalize_unsolved_artifacts(&crash_log, &mut disposition, &mut message)
                    .await
            } else {
                (false, None)
            };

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
        let (moved_to_unsolved_logs, unsolved_logs_finalization_error) = self
            .finalize_unsolved_artifacts(&crash_log, &mut disposition, &mut message)
            .await;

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

    async fn finalize_unsolved_artifacts(
        &self,
        crash_log: &Path,
        disposition: &mut LogDisposition,
        message: &mut Option<String>,
    ) -> (bool, Option<String>) {
        let Some(directory) = self.unsolved_logs_destination.as_deref() else {
            return (false, None);
        };

        let finalization = move_unsolved_artifacts(
            crash_log,
            directory,
            #[cfg(test)]
            &self.test_hooks,
        )
        .await;
        let Some(move_error) = finalization.error else {
            return (finalization.moved_any, None);
        };

        // A move that went wrong is a real failure, so an Unsolved log reports it as
        // Failed rather than hiding a filesystem error behind a non-error disposition.
        *disposition = LogDisposition::Failed;
        let combined = match message.take() {
            Some(existing) => format!("{existing}; {move_error}"),
            None => move_error.clone(),
        };
        *message = Some(combined);
        (finalization.moved_any, Some(move_error))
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
        let has_buffout = has_real_buffout_module(xse_modules);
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

    async fn prepare_parsed_document(&self, log_path: &Path) -> Result<ParsedCrashLog> {
        let log_content = self.file_io.read_file(log_path).await?;
        Ok(crash_log_document::parse(
            &log_content,
            ParseOptions {
                simplify_logs: self.config.simplify_logs,
                remove_list: &self.config.remove_list,
                registry_game_id: normalize_registry_game_id(&self.config.game),
                fallback_game_version: &self.config.game_version,
                fallback_game_version_vr: &self.config.game_version_vr,
                fallback_crashgen_version: &self.config.crashgen_latest,
            },
        ))
    }

    fn resolve_crashgen_context(
        &self,
        log_path: &Path,
        doc: &ParsedCrashLog,
    ) -> CrashgenScanContext {
        let crashlog_filename = log_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| log_path.to_string_lossy().into_owned());

        let effective_crashgen_name = if doc.fake_bot_compatible_mode {
            self.config.crashgen_name.clone()
        } else {
            self.resolve_effective_crashgen_name(&doc.header.crashgen_version, &doc.loaded_modules)
        };
        let crashgen_status =
            if doc.header.crashgen_version.trim().is_empty() || doc.fake_bot_compatible_mode {
                None
            } else {
                let (_parsed, status) = self.check_crashgen_version_for_detected_game_with_name(
                    &doc.header.crashgen_version,
                    doc.header.parsed_game_version,
                    Some(&effective_crashgen_name),
                );
                Some(status)
            };

        CrashgenScanContext {
            crashlog_filename,
            effective_crashgen_name,
            crashgen_status,
        }
    }

    /// Returns the authored plugin-limit notice when this log hit the limit and the
    /// installed YAML Data supplies notice text.
    fn plugin_limit_notice(&self, plugin_limit: PluginLimitStatus) -> Option<String> {
        let notice = &self.config.plugin_limit_notice;
        (plugin_limit == PluginLimitStatus::Triggered && !notice.trim().is_empty())
            .then(|| notice.clone())
    }

    fn check_crashgen_version_for_detected_game_with_name(
        &self,
        crashgen_version_str: &str,
        detected_game_version: Option<RegistryGameVersion>,
        crashgen_name: Option<&str>,
    ) -> (CrashgenVersion, CrashgenVersionStatus) {
        let current = crashgen_version_gen(crashgen_version_str);

        let Some(detected_game_version) = detected_game_version else {
            return (current, CrashgenVersionStatus::NoSupportedVersion);
        };

        let registry = get_version_registry();
        let registry_game_id = normalize_registry_game_id(&self.config.game);
        let is_vr = self
            .config
            .selected_version
            .as_ref()
            .is_some_and(|info| info.is_vr)
            || self.config.game.eq_ignore_ascii_case("Fallout4VR");
        let match_result = registry.match_version(&detected_game_version, registry_game_id, is_vr);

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
