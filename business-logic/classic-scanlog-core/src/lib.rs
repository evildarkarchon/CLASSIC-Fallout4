//! CLASSIC Scanlog Core - Pure Rust business logic for crash log analysis
//!
//! This crate provides:
//! - Focused Semantic Analyzers for crashgen settings, crash suspects, mod guidance,
//!   plugin evidence, FormID findings, and named-record findings
//! - Standard Crash Log collection and Targeted input resolution
//! - Custom-scan folder policy (restricted-path rejection and validation)
//! - Rust-owned Crash Log Scan Run execution (`scan_run::contract`)
//! - Simplified Logs copy placement and scan-input exclusion
//! - Autoscan Report discovery and live Papyrus Monitor telemetry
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
pub(crate) mod crash_log_document;
pub mod crash_suspect_analyzer;
pub mod crashgen_registry;
pub mod crashgen_settings_analyzer;
pub mod custom_scan;
pub(crate) mod error;
pub mod formid_finding_analyzer;
pub mod log_collection;
pub mod mod_guidance_analyzer;
pub mod named_record_finding_analyzer;
pub mod papyrus;
pub mod plugin_evidence_analyzer;
pub(crate) mod report;
pub mod report_discovery;
pub mod scan_run;
pub mod simplified_logs;
pub(crate) mod version;

// Re-export key types for convenience
pub use analyzer::{AnalyzerError, AnalyzerErrorCode, AnalyzerKind, AnalyzerResult};
pub use classic_scangame_core::{ConfigIssue, IssueSeverity};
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
pub use formid_finding_analyzer::{
    FormIDFinding, FormIDFindingAnalysisInput, FormIDFindingAnalysisResult, FormIDFindingAnalyzer,
    FormIDPlugin, FormIDValueLookupStatus,
};
// Standard collection and Targeted input resolution moved here from
// classic-file-io-core (#254); file I/O keeps no reverse re-export.
pub use log_collection::{
    CRASH_AUTOSCAN_PATTERN, CRASH_LOG_PATTERN, LogCollectionError, LogCollector, RejectedInput,
    TargetedResolution, resolve_targeted_inputs,
};
pub use mod_guidance_analyzer::{
    ImportantModGuidance, ModConflictGuidance, ModGuidanceAnalysisInput, ModGuidanceAnalysisResult,
    ModGuidanceAnalyzer, ModGuidanceMatchState, ModSolutionGuidance,
};
pub use named_record_finding_analyzer::{
    NamedRecordFinding, NamedRecordFindingAnalysisInput, NamedRecordFindingAnalysisResult,
    NamedRecordFindingAnalyzer,
};
pub use papyrus::{PapyrusMonitor, PapyrusPollEvent, PapyrusStats};
pub use plugin_evidence_analyzer::{
    PluginEvidence, PluginEvidenceAnalysisInput, PluginEvidenceAnalysisResult,
    PluginEvidenceAnalyzer,
};
pub use report_discovery::{
    AUTOSCAN_REPORT_SUFFIX, AutoscanReportCatalog, CatalogDirectories, CatalogEntry,
    CatalogRefreshBatch, CatalogRefreshPlan, GAME_SETUP_REPORT_PREFIX, RefreshOutcome,
    RefreshSummary, RemoveOutcome, ReportFilenameTimestamp, SelectedReportStatus,
    format_report_size, format_report_timestamp, is_autoscan_report_filename,
    parse_report_filename_timestamp, read_report_file, read_report_file_sync,
};
pub use scan_run::{
    CrashLogScanDiscoveryResult, CrashLogScanDiscoverySource, CrashLogScanFacts,
    CrashLogScanOptions, CrashLogScanRejectedInput, CrashLogScanRunStatus, CrashLogScanSetupCheck,
    CrashLogScanSetupContext, CrashLogScanSetupPathUpdate, CrashLogScanSetupResult,
    GameSetupCheckKind, GameSetupCheckState, GameSetupIntakeStatus, GameSetupPathUpdateKind,
    GameSetupRequiredAction, ScanProgressPhase, StandardCrashLogScanSource,
    StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
pub use simplified_logs::{is_inside_simplified_logs, simplified_logs_directory};
