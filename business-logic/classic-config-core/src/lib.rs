//! classic-config-core: Pure Rust configuration loading business logic
//!
//! This crate provides high-performance YAML configuration loading with:
//! - yaml-rust2 for parsing (pure Rust, YAML 1.2 compliant)
//! - Parallel file I/O with Tokio
//! - Efficient memory representation
//! - Pure Rust business logic only
//!
//! ## ONE RUNTIME RULE
//! This crate uses the shared global Tokio runtime from classic-shared-core.
//! All async operations use `classic_shared_core::get_runtime().block_on()`.

pub mod atomic_install;
pub mod client_schema_ranges;
pub mod client_schemas;
pub mod crashgen_expectation_parser;
pub(crate) mod crashgen_registry_yaml;
pub mod crashgen_rules;
pub mod explicit_yaml_data;
pub(crate) mod game_data;
pub mod game_local;
pub mod installation_root;
pub mod installed_yaml_data;
pub mod yaml_cache;
pub mod yamldata;

// YAML Data install and one-step rollback (#248, ADR-0017). These write into
// the YAML cache location owned below and are what the YAML Data Update
// Channel drives; read-time `.prev` fallback is read-only inside
// `installed_yaml_data`.
pub use atomic_install::{
    InstallOutcome, RollbackOutcome, YamlInstallError, install_atomic, rollback,
};
pub use crashgen_expectation_parser::{
    CrashgenExpectationParseDiagnostic, CrashgenExpectationParseResult, parse_crashgen_expectations,
};
pub use crashgen_rules::*;
pub use explicit_yaml_data::{
    ExplicitYamlDataLoadError, ExplicitYamlDataRequest, ExplicitYamlDataRole,
    ExplicitYamlDataSnapshot, GameDataRole, YamlDataContentIdentity, load_explicit_yaml_data,
};

pub use game_local::{GameLocalFacts, game_local_yaml_path, read_game_local_facts};
// The one Installation Root search shared by every frontend (#275).
pub use installation_root::locate_installation_root;
pub use installed_yaml_data::{
    InspectedYamlDataFile, InstalledHelpPopupMain, InstalledHelpPopupMainError,
    InstalledVersionRegistry, InstalledVersionRegistryError, InstalledYamlDataDiagnostic,
    InstalledYamlDataDiagnosticKind, InstalledYamlDataInspection, InstalledYamlDataInspectionError,
    InstalledYamlDataInspectionRequest, InstalledYamlDataLoadError, InstalledYamlDataLoadOutcome,
    InstalledYamlDataLoadRequest, InstalledYamlDataProvenance, InstalledYamlDataRole,
    InstalledYamlDataSnapshot, LocalIgnoreRecoveryPlan, LocalIgnoreResetConflict,
    LocalIgnoreResetDurabilityReceipt, LocalIgnoreResetError, LocalIgnoreResetOutcome,
    LocalIgnoreResetPublicationStage, LocalIgnoreResetResult, LocalIgnoreYamlDataState,
    inspect_installed_yaml_data, inspect_installed_yaml_data_with_env,
    load_installed_help_popup_main, load_installed_help_popup_main_with_env,
    load_installed_version_registry, load_installed_version_registry_or_embedded,
    load_installed_version_registry_with_env, load_installed_version_registry_with_env_or_embedded,
    load_installed_yaml_data, load_installed_yaml_data_with_env,
};
// Per-user YAML cache location: where YAML Data updates are installed and
// where Installed YAML Data selection looks for update candidates.
pub use yaml_cache::{
    ensure_yaml_cache_dir, ensure_yaml_cache_dir_with_env, yaml_cache_dir, yaml_cache_dir_with_env,
};
pub use yamldata::{
    ConfigError, CoreModEntry, CoreModExclude, CrashgenEntryRaw, ModConflictEntry,
    ModSolutionCriteria, ModSolutionEntry, SuspectErrorRule, SuspectStackCountRule,
    SuspectStackRule, YamlDataCore,
};

// Re-export get_runtime from classic-shared-core for convenience
pub use classic_shared_core::get_runtime;
