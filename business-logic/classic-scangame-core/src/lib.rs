//! CLASSIC ScanGame Core - Pure Rust business logic for game scanning and validation
//!
//! This crate provides high-performance game data analysis with:
//! - Configuration duplicate detection
//! - Unpacked file scanning
//! - Log file processing
//! - INI file validation
//! - TOML configuration validation
//! - XSE plugin checking
//! - BA2 archive handling
//! - DDS texture validation
//!
//! Pure Rust business logic only; the C++ bridge is a separate adapter crate.

use std::fmt::Write as _;

// Module declarations - will be implemented in Phase 3B-3C
pub mod config; // Config.py duplicate detection (Phase 3B) - IMPLEMENTED
pub mod enb; // ENB detection (Phase 7) - IMPLEMENTED
pub mod ini; // ScanModInis.py validation (Phase 3C) - IMPLEMENTED
pub mod integrity;
pub mod logs; // log_processor.py (Phase 3C) - IMPLEMENTED
pub mod toml; // CheckCrashgen.py TOML validation (Phase 3C) - IMPLEMENTED
pub mod unpacked; // unpacked_scanner.py (Phase 3B) - IMPLEMENTED
pub mod xse; // CheckXsePlugins.py (Phase 3C) - IMPLEMENTED // GameIntegrity.py validation (Phase 5) - IMPLEMENTED

pub mod ba2; // BA2 archive handling (Phase 3B) - IMPLEMENTED
pub mod config_cache; // ConfigFileCache with encoding detection (G-03) - IMPLEMENTED
pub mod crashgen_orchestrator; // CrashgenCheckOrchestrator (G-07) - IMPLEMENTED
pub mod error;
pub mod game_report; // ScanReportBuilder + ScanValidators (G-09/G-10) - IMPLEMENTED
pub mod game_setup_intake;
pub mod game_setup_report;
pub mod mod_ini; // ModIniScanner orchestrator (G-04) - IMPLEMENTED
pub mod orchestrator; // GameScanOrchestrator (G-01/G-02) - IMPLEMENTED
pub mod wrye; // WryeBashParser (G-05) - IMPLEMENTED
pub mod xse_folder; // XSE Folder from config-owned Game Local facts (#252)

// Re-export key types for convenience
pub use ba2::{BA2Error, BA2Issues, BA2Scanner};
pub use config::{ConfigDuplicateDetector, ConfigError, DuplicateGroup};
pub use config_cache::{CachedConfigFile, ConfigCacheError, ConfigFileCache};
pub use crashgen_orchestrator::{
    CrashgenCheckOrchestrator, CrashgenOrchestratorError, CrashgenReport,
};
pub use enb::{EnbChecker, EnbConfigResult, EnbError, EnbResult, EnbValidationResult};
pub use error::ScanGameError;
pub use game_report::{ScanReportBuilder, ScanValidators};
pub use game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupIntake,
    GameSetupIntakeResult, GameSetupIntakeStatus, GameSetupPathUpdate, GameSetupPathUpdateKind,
    GameSetupRequiredAction, GameSetupResolvedPaths, GameSetupVersionFacts,
    game_setup_needs_path_detection, normalize_game_setup_version_selection,
};
pub use game_setup_report::{
    GameSetupReportError, WrittenGameSetupReport, assemble_game_setup_report_markdown,
    game_setup_report_filename, requires_attention, write_game_setup_report,
    write_game_setup_report_at,
};
pub use ini::{ConfigIssue, IniError, IniValidator, IssueSeverity};
pub use integrity::{
    CheckType, GameIntegrityChecker, IntegrityCheckResult, IntegrityConfig, IntegrityError,
};
pub use logs::{LogError, LogErrorEntry, LogProcessor};
pub use mod_ini::{DuplicateEntry, ModIniScanResult, ModIniScanner, VsyncEntry};
pub use orchestrator::{
    CheckResult, GameScanConfig, GameScanOrchestrator, GameScanResult, ModScanResult,
    OrchestratorError, detect_config_issues,
};
pub use toml::{CrashgenChecker, TomlConfigIssue, TomlError, TomlIssueSeverity};
pub use unpacked::{UnpackedError, UnpackedIssues, UnpackedScanner};
pub use wrye::{WryeBashParser, WryeError, WryeIssue, WryeSeverity};
pub use xse::{AddressLibInfo, GameVersion, ValidationResult, XseChecker, XseError};
pub use xse_folder::{resolve_xse_folder_for_scan, resolve_xse_log_for_scan};
// The XSE log resolvers' operational-failure error, re-exported so composing
// callers need not depend on classic-xse-core just to name it.
pub use classic_xse_core::XseLogError;

/// Version of the classic-scangame-core crate
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}
