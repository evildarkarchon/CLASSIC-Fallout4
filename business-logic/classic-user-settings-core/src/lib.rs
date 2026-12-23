//! Typed, preservation-aware ownership of CLASSIC User Settings.
//!
//! The crate opens User Settings relative to an explicit CLASSIC root and
//! returns typed preference groups without changing the source document.

mod automatic_bootstrap;
mod automatic_migration;
mod commit;
mod default_settings;
mod document;
mod frontend_state;
mod game_setup_settings;
mod interactive_startup;
mod legacy_tui_state_import;
mod migration;
mod migration_persistence;
mod preference;
mod scan_settings;
mod startup_log;
mod update;

pub use automatic_bootstrap::AutomaticBootstrapOutcome;
pub use automatic_migration::{AutomaticMigrationOutcome, migrate_if_required};
pub use commit::{
    UserSettingsCommitError, UserSettingsCommitOutcome, UserSettingsFrontendTransitionOutcome,
    UserSettingsUpdateCommitOutcome,
};
pub use document::{
    CommitEligibility, Diagnostic, DocumentClassification, PreferenceOrigin, Revision,
    SettingsSource, SourceLocation, UpdatePreferences, UpdateSource, UserSettings,
};
pub use frontend_state::{
    FrontendPreferences, FrontendState, GuiWindowGeometry, ICED_RESULTS_LIST_WIDTH_PERCENT_MAX,
    ICED_RESULTS_LIST_WIDTH_PERCENT_MIN, ICED_RESULTS_ZOOM_PERCENT_MAX,
    ICED_RESULTS_ZOOM_PERCENT_MIN, IcedRememberedState, IcedWindowSize, TUI_ACTIVE_TAB_MAX,
    TuiRememberedState, WindowGeometry,
};
pub use game_setup_settings::GameSetupSettings;
pub use interactive_startup::{InteractiveStartupOutcome, prepare_interactive_startup};
pub use legacy_tui_state_import::{
    LegacyTuiStateImportError, LegacyTuiStateImportOutcome, LegacyTuiStateImportReceipt,
    LegacyTuiStateImportRestoreOutcome, import_legacy_tui_state,
};
pub use migration::{
    CURRENT_USER_SETTINGS_SCHEMA_VERSION, MigrationChange, MigrationChangeKind,
    MigrationDiagnostic, MigrationEndpoint, MigrationPlanningOutcome, UserSettingsMigrationPlan,
    UserSettingsSchemaVersion,
};
pub use migration_persistence::{
    UserSettingsMigrationApplyOutcome, UserSettingsMigrationError, UserSettingsMigrationReceipt,
    UserSettingsMigrationRestoreOutcome,
};
pub use preference::is_absolute_user_path;
pub use scan_settings::{CrashLogScanSettings, GameVersionSelection, MAX_CONCURRENT_SCANS_MAX};
pub use startup_log::{StartupLogEntry, StartupLogLevel};
pub use update::{
    AcceptedUserSettingsUpdate, FrontendStateTransition, GuiWindow, IcedMainWindowTransition,
    IcedStateTransition, TuiRememberedStateTransition, UpdateDiagnostic, UserSettingsUpdate,
    UserSettingsUpdateField, UserSettingsUpdatePreview,
};
