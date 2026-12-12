//! CLASSIC Scanlog Core - Pure Rust business logic for log parsing and analysis
//!
//! This crate provides high-performance crash log analysis with:
//! - Fast log parsing with pattern matching
//! - FormID extraction and validation
//! - Plugin and record detection
//! - Mod detection algorithms
//! - Standard Crash Log collection and Targeted input resolution
//! - Custom-scan folder policy (restricted-path rejection and validation)
//! - Rust-owned Crash Log Scan Run execution
//! - Simplified Logs copy placement and scan-input exclusion
//! - Report generation
//!
//! Pure Rust business logic only; the C++ bridge is a separate adapter crate.
//!
//! # Optional Features
//!
//! - `mimalloc`: Use mimalloc as the global allocator for improved performance
//!   (Phase 16 optimization). Enable with `--features mimalloc`.

// Phase 16 optimization: Use mimalloc as global allocator when feature is enabled
// mimalloc provides better performance for allocation-heavy workloads
#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// Public utility modules and the final Crash Log Scan Run contract.
pub mod analyzer;
pub(crate) mod autoscan_report_contribution_collector;
pub mod crash_pattern;
pub mod crash_suspect_analyzer;
pub mod crashgen_registry;
pub mod crashgen_settings_analyzer;
pub mod custom_scan;
pub mod error;
pub(crate) mod fcx_handler;
pub mod formid;
pub mod formid_analyzer;
pub mod formid_finding_analyzer;
pub mod gpu_detector;
pub mod log_collection;
pub mod mod_guidance_analyzer;
pub mod named_record_finding_analyzer;
pub(crate) mod orchestrator;
pub mod papyrus;
pub mod parser;
pub mod patterns;
pub mod plugin_analyzer;
pub mod plugin_evidence_analyzer;
pub mod record_scanner;
pub(crate) mod report;
pub mod report_discovery;
pub mod scan_run;
pub mod segment_key;
pub mod simplified_logs;
pub mod version;

// Re-export key types for convenience
pub use analyzer::{AnalyzerError, AnalyzerErrorCode, AnalyzerKind, AnalyzerResult};
pub use crash_pattern::detect_crash_pattern;
pub use crash_suspect_analyzer::{
    CrashSuspectAnalysisInput, CrashSuspectAnalysisResult, CrashSuspectAnalyzer,
    CrashSuspectFinding, CrashSuspectFindingKind,
};
pub use crashgen_registry::{CrashgenEntry, CrashgenRegistry};
pub use crashgen_settings_analyzer::{
    CrashgenExpectationOutcome, CrashgenSettingsAnalysisInput, CrashgenSettingsAnalysisResult,
    CrashgenSettingsAnalyzer, DisabledSettingNotice,
};
// Custom-scan folder policy moved here from classic-path-core (#254
// follow-up); path core keeps no reverse re-export.
pub use custom_scan::{
    CustomScanFolderError, is_restricted_path, validate_custom_scan_folder,
    validate_custom_scan_path, validate_settings_paths,
};
pub use error::ScanLogError;
pub use fcx_handler::{ConfigIssue, IssueSeverity};
pub use formid::{FormIDAnalyzer, RustFormIDAnalyzer};
pub use formid_analyzer::{extract_formids_batch, is_valid_formid, validate_formids_batch};
pub use formid_finding_analyzer::{
    FormIDFinding, FormIDFindingAnalysisInput, FormIDFindingAnalysisResult, FormIDFindingAnalyzer,
    FormIDPlugin, FormIDValueLookupStatus,
};
pub use gpu_detector::{GpuDetector, GpuInfo, GpuVendor};
// Standard collection and Targeted input resolution moved here from
// classic-file-io-core (#254); file I/O keeps no reverse re-export.
pub use log_collection::{
    CRASH_AUTOSCAN_PATTERN, CRASH_LOG_PATTERN, LogCollector, RejectedInput, TargetedResolution,
    resolve_targeted_inputs,
};
pub use mod_guidance_analyzer::{
    ImportantModGuidance, ModConflictGuidance, ModGuidanceAnalysisInput, ModGuidanceAnalysisResult,
    ModGuidanceAnalyzer, ModGuidanceMatchState, ModSolutionGuidance,
};
pub use named_record_finding_analyzer::{
    NamedRecordFinding, NamedRecordFindingAnalysisInput, NamedRecordFindingAnalysisResult,
    NamedRecordFindingAnalyzer,
};
pub use orchestrator::ScanProgressPhase;
pub(crate) use orchestrator::{AnalysisConfig, AnalysisResult, OrchestratorCore};
pub use papyrus::{PapyrusAnalyzer, PapyrusError, PapyrusStats};
pub use parser::{LogParser, StreamingIteratorParser, StreamingLogParser};
pub use patterns::PatternMatcher;
pub use plugin_analyzer::{PluginAnalyzer, contains_plugin, detect_plugins_batch};
pub use plugin_evidence_analyzer::{
    PluginEvidence, PluginEvidenceAnalysisInput, PluginEvidenceAnalysisResult,
    PluginEvidenceAnalyzer,
};
pub use record_scanner::{
    RecordScanner, contains_record, scan_records_batch, try_scan_records_batch,
};
pub use report_discovery::{
    AUTOSCAN_REPORT_SUFFIX, DiscoveredReport, ReportFilenameTimestamp, discover_reports,
    is_autoscan_report_filename, parse_report_filename_timestamp, read_report_file,
    read_report_file_sync,
};
pub use scan_run::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanFacts,
    CrashLogScanOptions, CrashLogScanRejectedInput, CrashLogScanRunStatus, CrashLogScanSetupCheck,
    CrashLogScanSetupContext, CrashLogScanSetupPathUpdate, CrashLogScanSetupResult,
    GameSetupCheckKind, GameSetupCheckState, GameSetupIntakeStatus, GameSetupPathUpdateKind,
    GameSetupRequiredAction, StandardCrashLogScanSource, StandardUnsolvedLogsIntent,
    TargetedCrashLogScanSource,
};
pub use simplified_logs::{is_inside_simplified_logs, simplified_logs_directory};
pub use version::{
    CrashgenVersion, CrashgenVersionStatus, check_crashgen_version_status,
    check_crashgen_version_status_with_exceptions, crashgen_version_gen,
};

/// Detect supported Bethesda VR executable or master-plugin markers in a crash log.
///
/// Recognizes Fallout4VR.exe, Fallout4VR.esm, SkyrimVR.exe and SkyrimVR.esm
/// case-insensitively. Shared ownership preserves the legacy CXX Skyrim marker
/// while giving every binding the same executable and casing behavior.
pub fn detect_vr_log(content: &str) -> bool {
    let lower = content.to_lowercase();
    [
        "fallout4vr.exe",
        "fallout4vr.esm",
        "skyrimvr.exe",
        "skyrimvr.esm",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
