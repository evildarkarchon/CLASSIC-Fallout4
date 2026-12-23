//! CLASSIC ScanGame Core - Pure Rust business logic for Game Setup Intake,
//! Game Setup Report persistence, XSE Folder resolution, and FCX Mode
//! configuration-issue checks (ADR-0020).
//!
//! Pure Rust business logic only; the C++ bridge is a separate adapter crate.

pub(crate) mod config_cache;
pub(crate) mod documents_check;
pub(crate) mod game_setup_display;
pub(crate) mod game_setup_intake;
pub(crate) mod game_setup_report;
pub(crate) mod game_setup_workflow;
pub(crate) mod ini;
pub(crate) mod mod_ini;
pub(crate) mod path_discovery;
pub(crate) mod pe_version;
#[cfg(feature = "test-support")]
#[path = "texture_compliance_test_support.rs"]
pub mod test_support;
#[cfg(all(test, not(feature = "test-support")))]
#[path = "texture_compliance_test_support.rs"]
pub(crate) mod test_support;
pub(crate) mod texture_compliance;
pub(crate) mod version_parse;
pub(crate) mod xse;
pub(crate) mod xse_folder;

pub use game_setup_display::{GameSetupDisplaySeverity, GameSetupScanDisplayContent};
pub use game_setup_intake::{
    GameSetupCheck, GameSetupCheckKind, GameSetupCheckState, GameSetupIntake,
    GameSetupIntakeResult, GameSetupIntakeStatus, GameSetupPathUpdate, GameSetupPathUpdateKind,
    GameSetupRequiredAction, GameSetupResolvedPaths, GameSetupVersionFacts,
};
pub use game_setup_report::{GameSetupReportError, WrittenGameSetupReport};
pub use game_setup_workflow::{
    AcceptedGameSetupPaths, GameSetupIntakePromptPlan, GameSetupPathFieldError,
    GameSetupPathsValidation, GameSetupScanOutcome, PlannedFirstRunGameSetupIntake,
    build_accepted_game_setup_paths_update, game_setup_xse_loader_name, game_setup_xse_name,
    normalize_accepted_game_setup_paths, plan_first_run_game_setup_intake,
    plan_first_run_game_setup_intake_for_installation, run_game_setup_intake_for_installation,
    run_game_setup_intake_from_settings, run_game_setup_scan_and_write_report,
    run_game_setup_scan_and_write_report_for_installation_sync, validate_game_setup_paths,
};
pub use ini::{ConfigIssue, IssueSeverity};
pub use mod_ini::{FcxConfigError, check_fcx_config_issues};
pub use path_discovery::normalize_game_executable_path;
pub use xse::XseLogError;
pub use xse_folder::{
    resolve_xse_folder_for_scan_with_registry, resolve_xse_log_for_scan_with_registry,
};
