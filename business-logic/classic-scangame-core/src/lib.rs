//! CLASSIC ScanGame Core - Pure Rust business logic for Game Setup Intake,
//! Game Setup Report persistence, XSE Folder resolution, and FCX Mode
//! configuration-issue checks (ADR-0020).
//!
//! Pure Rust business logic only; the C++ bridge is a separate adapter crate.

pub(crate) mod config_cache;
pub(crate) mod documents_check;
pub mod game_setup_intake;
pub mod game_setup_report;
pub mod game_setup_workflow;
pub mod ini;
pub(crate) mod mod_ini;
pub(crate) mod path_discovery;
pub(crate) mod pe_version;
pub mod texture_compliance;
pub(crate) mod version_parse;
pub(crate) mod xse;
pub mod xse_folder;

pub use game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupIntake,
    GameSetupIntakeResult, GameSetupIntakeStatus, GameSetupPathUpdate, GameSetupPathUpdateKind,
    GameSetupRequiredAction, GameSetupResolvedPaths, GameSetupVersionFacts,
    game_setup_needs_path_detection, normalize_game_setup_version_selection,
};
pub use game_setup_report::{
    GAME_SETUP_REPORTS_DIR_NAME, GameSetupReportError, WrittenGameSetupReport,
    assemble_game_setup_report_markdown, game_setup_report_filename, game_setup_reports_dir,
    requires_attention, write_game_setup_report, write_game_setup_report_at,
    write_game_setup_report_at_sync, write_game_setup_report_sync,
};
pub use game_setup_workflow::{
    AcceptedGameSetupPaths, GameSetupPathFieldError, GameSetupPathsValidation,
    GameSetupScanOutcome, build_accepted_game_setup_paths_update, game_setup_xse_loader_name,
    game_setup_xse_name, normalize_accepted_game_setup_paths,
    run_game_setup_intake_for_installation, run_game_setup_intake_from_settings,
    run_game_setup_scan_and_write_report, run_game_setup_scan_and_write_report_for_installation,
    run_game_setup_scan_and_write_report_for_installation_sync, validate_game_setup_paths,
};
pub use ini::{ConfigIssue, IssueSeverity};
pub use mod_ini::{FcxConfigError, check_fcx_config_issues};
pub use path_discovery::normalize_game_executable_path;
pub use texture_compliance::{
    Ba2Inspection, Ba2TextureEntry, TextureComplianceFinding, TextureComplianceIssueKind,
    TextureComplianceReport, TextureDimensions, TextureHeaderError, TextureSource,
    read_ba2_dx10_entries, read_ba2_dx10_entries_from_reader, read_dds_dimensions,
    read_dds_dimensions_from_bytes, scan_game_textures,
};
pub use xse::XseLogError;
pub use xse_folder::{
    resolve_xse_folder_for_scan, resolve_xse_folder_for_scan_with_registry,
    resolve_xse_log_for_scan, resolve_xse_log_for_scan_with_registry,
};

/// Version of the classic-scangame-core crate
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
