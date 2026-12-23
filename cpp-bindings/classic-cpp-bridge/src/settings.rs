//! Settings operations bridge for CXX FFI.
//!
//! Bridges the typed User Settings surface the CLI and GUI call. The bridge is
//! consumer-driven, so the rest of User Settings stays Rust-only until a
//! frontend calls it.
//!
//! **User Settings**: Opens the deep User Settings module from an explicit
//! CLASSIC root, prepares single-pass interactive startup, returns typed
//! Update and cohesive GUI snapshots, commits caller-authored updates and
//! replay-safe geometry transitions, and silently applies a required
//! migration for non-interactive CLI runs.

use classic_user_settings_core::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, FrontendStateTransition,
    GameVersionSelection, GuiWindow, MAX_CONCURRENT_SCANS_MAX, Revision, StartupLogEntry,
    UpdateSource, UserSettings,
    UserSettingsFrontendTransitionOutcome as CoreUserSettingsFrontendTransitionOutcome,
    UserSettingsUpdate as CoreUserSettingsUpdate,
    UserSettingsUpdateCommitOutcome as CoreUserSettingsUpdateCommitOutcome, WindowGeometry,
    is_absolute_user_path, migrate_if_required, prepare_interactive_startup,
};
use classic_vocabulary::Vocabulary;
use std::path::Path;

// ── Typed User Settings ─────────────────────────────────────────────

/// Opens User Settings at an explicit CLASSIC root and flattens the typed
/// Update Preferences view into a CXX-compatible diagnostic DTO.
fn user_settings_open_update_preferences(classic_root: &str) -> ffi::UpdatePreferencesDto {
    let settings = UserSettings::open(Path::new(classic_root));
    user_settings_update_preferences_dto(&settings)
}

/// Projects CLI Update Preferences from an already-opened User Settings snapshot.
fn user_settings_update_preferences_dto(settings: &UserSettings) -> ffi::UpdatePreferencesDto {
    ffi::UpdatePreferencesDto {
        update_check_enabled: settings.update_preferences().update_check(),
        update_check_origin: settings
            .update_preferences()
            .update_check_origin()
            .as_str()
            .to_string(),
        source_location: settings.source().location().as_str().to_string(),
        classification: settings.classification().as_str().to_string(),
        commit_eligibility: settings.commit_eligibility().as_str().to_string(),
        diagnostics: settings
            .diagnostics()
            .iter()
            .map(user_settings_diagnostic_dto)
            .collect(),
    }
}

/// Projects GUI Update Preferences from an already-opened cohesive User Settings snapshot.
fn user_settings_gui_update_preferences_dto(
    settings: &UserSettings,
) -> ffi::GuiUpdatePreferencesDto {
    ffi::GuiUpdatePreferencesDto {
        update_check_enabled: settings.update_preferences().update_check(),
        update_source: settings
            .update_preferences()
            .update_source()
            .as_str()
            .to_string(),
    }
}

/// Projects core-owned Silent Startup Migration / Bootstrap log entries into CXX DTOs.
fn startup_log_entry_dtos(entries: &[StartupLogEntry]) -> Vec<ffi::UserSettingsStartupLogEntryDto> {
    entries
        .iter()
        .map(|entry| ffi::UserSettingsStartupLogEntryDto {
            level: entry.level.as_str().to_string(),
            message: entry.message.clone(),
        })
        .collect()
}

/// Flattens one core Silent Startup Migration outcome into the CXX diagnostic DTO.
fn automatic_migration_dto(
    outcome: AutomaticMigrationOutcome,
) -> ffi::UserSettingsAutomaticMigrationDto {
    let log_entries = startup_log_entry_dtos(&outcome.startup_log_entries());
    let diagnostic = |code: &str, message: String| ffi::UserSettingsDiagnosticDto {
        code: code.to_string(),
        message,
    };
    let (status, diagnostics) = match outcome {
        AutomaticMigrationOutcome::NotRequired => ("not_required", Vec::new()),
        AutomaticMigrationOutcome::Applied(_) => ("applied", Vec::new()),
        AutomaticMigrationOutcome::Unavailable(diagnostics) => (
            "unavailable",
            diagnostics
                .iter()
                .map(|item| diagnostic(item.code(), item.message().to_string()))
                .collect(),
        ),
        AutomaticMigrationOutcome::Conflict {
            expected_revision,
            actual_revision,
        } => (
            "conflict",
            vec![diagnostic(
                "migration_conflict",
                format!(
                    "User Settings changed while migrating (expected {}, found {}); \
                     migration will be retried on the next start",
                    expected_revision.token(),
                    actual_revision.token()
                ),
            )],
        ),
        AutomaticMigrationOutcome::Failed(error) => (
            "failed",
            vec![diagnostic(error.code(), error.message().to_string())],
        ),
    };
    ffi::UserSettingsAutomaticMigrationDto {
        status: status.to_string(),
        diagnostics,
        log_entries,
    }
}

/// Silently applies a required User Settings migration before the frontend first opens settings.
///
/// The Rust core decides whether a migration is required and owns backup, publication, and
/// rollback; this adapter only flattens the outcome. `status` is `not_required`, `applied`,
/// `unavailable`, `conflict`, or `failed`. Only `applied` changes the filesystem, so callers
/// continue with an ordinary open whatever the status, and may surface `diagnostics` or
/// `log_entries` without interrupting the user.
fn user_settings_migrate_if_required(classic_root: &str) -> ffi::UserSettingsAutomaticMigrationDto {
    automatic_migration_dto(migrate_if_required(Path::new(classic_root)))
}

/// Prepares User Settings for an interactive frontend in one pass (ADR-0016).
///
/// Delegates to `classic_user_settings_core::prepare_interactive_startup` so Silent Startup
/// Migration always runs before Silent Startup Bootstrap, and returns both flattened outcomes
/// together with core-owned `log_entries` and the final cohesive GUI snapshot.
fn user_settings_prepare_interactive_startup(
    classic_root: &str,
) -> ffi::InteractiveStartupSettingsDto {
    let outcome = prepare_interactive_startup(Path::new(classic_root));
    let log_entries = startup_log_entry_dtos(&outcome.startup_log_entries());
    let migration = automatic_migration_dto(outcome.migration);
    let (bootstrap_status, bootstrap_diagnostics) = match outcome.bootstrap {
        AutomaticBootstrapOutcome::NotRequired => ("not_required", Vec::new()),
        AutomaticBootstrapOutcome::Bootstrapped { .. } => ("bootstrapped", Vec::new()),
        AutomaticBootstrapOutcome::Conflict {
            expected_revision,
            actual_revision,
        } => (
            "conflict",
            vec![ffi::UserSettingsDiagnosticDto {
                code: "bootstrap_conflict".to_string(),
                message: format!(
                    "User Settings changed while bootstrapping (expected {}, found {}); \
                     using the latest document",
                    expected_revision.token(),
                    actual_revision.token()
                ),
            }],
        ),
        AutomaticBootstrapOutcome::Failed(error) => (
            "failed",
            vec![ffi::UserSettingsDiagnosticDto {
                code: error.code().to_string(),
                message: error.message().to_string(),
            }],
        ),
    };
    ffi::InteractiveStartupSettingsDto {
        migration_status: migration.status,
        migration_diagnostics: migration.diagnostics,
        bootstrap_status: bootstrap_status.to_string(),
        bootstrap_diagnostics,
        log_entries,
        snapshot: user_settings_gui_snapshot_dto(&outcome.settings),
    }
}

/// Projects Crash Log Scan settings from an already-opened cohesive User Settings snapshot.
fn user_settings_crash_log_scan_settings_dto(
    settings: &UserSettings,
) -> ffi::CrashLogScanSettingsDto {
    let scan = settings.crash_log_scan_settings();
    let (has_unsolved_logs_destination, unsolved_logs_destination) = scan
        .unsolved_logs_destination()
        .map_or((false, String::new()), |value| (true, value.to_string()));
    let (has_custom_scan_input, custom_scan_input) = scan
        .custom_scan_input()
        .map_or((false, String::new()), |value| (true, value.to_string()));

    ffi::CrashLogScanSettingsDto {
        fcx_mode: scan.fcx_mode(),
        simplify_logs: scan.simplify_logs(),
        show_statistics: scan.show_statistics(),
        formid_value_lookup: scan.formid_value_lookup(),
        scan_formid_database_paths: scan_formid_database_paths(scan),
        move_unsolved_logs: scan.move_unsolved_logs(),
        has_unsolved_logs_destination,
        unsolved_logs_destination,
        has_custom_scan_input,
        custom_scan_input,
        game_version_selection: scan.game_version_selection().as_str().to_string(),
        max_concurrent_scans: scan.max_concurrent_scans(),
    }
}

/// Projects Game Setup settings from an already-opened cohesive User Settings snapshot.
fn user_settings_game_setup_settings_dto(settings: &UserSettings) -> ffi::GameSetupSettingsDto {
    let setup = settings.game_setup_settings();
    let (has_game_root, game_root) = setup
        .game_root()
        .map_or((false, String::new()), |value| (true, value.to_string()));
    let (has_game_executable, game_executable) = setup
        .game_executable()
        .map_or((false, String::new()), |value| (true, value.to_string()));
    let (has_documents_root, documents_root) = setup
        .documents_root()
        .map_or((false, String::new()), |value| (true, value.to_string()));
    let (has_mods_root, mods_root) = setup
        .mods_root()
        .map_or((false, String::new()), |value| (true, value.to_string()));
    let (has_resolved_papyrus_log, resolved_papyrus_log) = setup
        .resolved_papyrus_log_path()
        .map_or((false, String::new()), |path| {
            (true, path.to_string_lossy().into_owned())
        });

    ffi::GameSetupSettingsDto {
        managed_game: setup.managed_game().as_str().to_string(),
        has_game_root,
        game_root,
        has_game_executable,
        game_executable,
        has_documents_root,
        documents_root,
        has_mods_root,
        mods_root,
        has_resolved_papyrus_log,
        resolved_papyrus_log,
    }
}

/// Projects frontend state from an already-opened cohesive User Settings snapshot.
fn user_settings_frontend_state_dto(settings: &UserSettings) -> ffi::FrontendStateDto {
    let frontend = settings.frontend_state();
    let preferences = frontend.preferences();
    let geometry = frontend.window_geometry();

    ffi::FrontendStateDto {
        auto_switch_after_scan: preferences.auto_switch_after_scan(),
        window_geometry: vec![
            frontend_window_geometry_dto("main_tab", geometry.main_tab()),
            frontend_window_geometry_dto("backups_tab", geometry.backups_tab()),
            frontend_window_geometry_dto("articles_tab", geometry.articles_tab()),
            frontend_window_geometry_dto("results_tab", geometry.results_tab()),
        ],
    }
}

/// Opens every GUI-consumed typed group from one revision-cohesive User Settings snapshot.
fn user_settings_open_gui_settings(classic_root: &str) -> ffi::GuiSettingsSnapshotDto {
    let settings = UserSettings::open(Path::new(classic_root));
    user_settings_gui_snapshot_dto(&settings)
}

/// Returns every GUI-consumed published default without reading or creating User Settings.
fn user_settings_gui_published_defaults() -> ffi::GuiSettingsSnapshotDto {
    let settings = UserSettings::published_defaults();
    user_settings_gui_snapshot_dto(&settings)
}

/// Projects one core `Vocabulary` enum into ordered `(token, label)` option DTOs.
fn user_settings_option_dtos<T: Vocabulary>() -> Vec<ffi::UserSettingsOptionDto> {
    T::VARIANTS
        .iter()
        .copied()
        .map(|variant| ffi::UserSettingsOptionDto {
            token: variant.as_str().to_string(),
            label: variant.label().to_string(),
        })
        .collect()
}

/// Returns core-owned User Settings validation limits and ordered selectable options.
fn user_settings_validation_metadata() -> ffi::UserSettingsValidationMetadataDto {
    ffi::UserSettingsValidationMetadataDto {
        max_concurrent_scans_max: MAX_CONCURRENT_SCANS_MAX,
        game_version_options: user_settings_option_dtos::<GameVersionSelection>(),
        update_source_options: user_settings_option_dtos::<UpdateSource>(),
    }
}

/// Returns whether `path` satisfies core's cross-platform absolute User Settings path rule.
fn user_settings_is_absolute_path(path: &str) -> bool {
    is_absolute_user_path(path)
}

/// Projects the GUI aggregate from one already-opened or default-only core snapshot.
fn user_settings_gui_snapshot_dto(settings: &UserSettings) -> ffi::GuiSettingsSnapshotDto {
    ffi::GuiSettingsSnapshotDto {
        update_preferences: user_settings_gui_update_preferences_dto(settings),
        crash_log_scan: user_settings_crash_log_scan_settings_dto(settings),
        game_setup: user_settings_game_setup_settings_dto(settings),
        frontend_state: user_settings_frontend_state_dto(settings),
        classification: settings.classification().as_str().to_string(),
        revision: settings.revision().token(),
        commit_eligibility: settings.commit_eligibility().as_str().to_string(),
        diagnostics: settings
            .diagnostics()
            .iter()
            .map(user_settings_diagnostic_dto)
            .collect(),
    }
}

/// Converts one named, widget-independent geometry entry into its CXX DTO.
fn frontend_window_geometry_dto(tab: &str, geometry: &WindowGeometry) -> ffi::WindowGeometryDto {
    ffi::WindowGeometryDto {
        tab: tab.to_string(),
        maximized: geometry.maximized(),
        width: geometry.width(),
        height: geometry.height(),
    }
}

/// Flattens one core post-consent update commit outcome into the lightweight CXX DTO.
fn user_settings_update_commit_outcome_dto(
    outcome: CoreUserSettingsUpdateCommitOutcome,
) -> ffi::UserSettingsCommitResultDto {
    match outcome {
        CoreUserSettingsUpdateCommitOutcome::Committed { diagnostics, .. } => {
            ffi::UserSettingsCommitResultDto {
                status: "committed".to_string(),
                expected_revision: String::new(),
                actual_revision: String::new(),
                diagnostics: diagnostics.iter().map(update_diagnostic_dto).collect(),
            }
        }
        CoreUserSettingsUpdateCommitOutcome::Rejected { diagnostics } => {
            ffi::UserSettingsCommitResultDto {
                status: "rejected".to_string(),
                expected_revision: String::new(),
                actual_revision: String::new(),
                diagnostics: diagnostics.iter().map(update_diagnostic_dto).collect(),
            }
        }
        CoreUserSettingsUpdateCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        } => ffi::UserSettingsCommitResultDto {
            status: "conflict".to_string(),
            expected_revision: expected_revision.token(),
            actual_revision: actual_revision.token(),
            diagnostics: Vec::new(),
        },
    }
}

/// Validates and commits a post-consent User Settings Update against `base_revision` (ADR-0016).
///
/// Parses `base_revision` via `Revision::from_token` and forwards directly to
/// `UserSettings::commit_update`: `"missing"` authorizes bootstrap-with-update, and any
/// disk-revision drift (external edit, deletion, creation, or corruption) returns `"conflict"`.
fn user_settings_commit_update(
    classic_root: &str,
    base_revision: &str,
    update: &ffi::UserSettingsUpdateDto,
) -> Result<ffi::UserSettingsCommitResultDto, String> {
    let Some(expected_revision) = Revision::from_token(base_revision) else {
        return Err(format!(
            "invalid_user_settings_revision: unrecognized revision token {base_revision:?}"
        ));
    };
    let outcome = UserSettings::commit_update(
        Path::new(classic_root),
        &expected_revision,
        core_user_settings_update(update),
    )
    .map_err(|error| error.to_string())?;
    Ok(user_settings_update_commit_outcome_dto(outcome))
}

/// Validates and commits one non-interactive User Settings Update against whatever current state
/// is on disk, bootstrapping from published defaults when the canonical document is missing.
fn user_settings_commit_current(
    classic_root: &str,
    update: &ffi::UserSettingsUpdateDto,
) -> Result<ffi::UserSettingsCommitResultDto, String> {
    let outcome = UserSettings::commit_current_update(
        Path::new(classic_root),
        core_user_settings_update(update),
    )
    .map_err(|error| error.to_string())?;
    Ok(user_settings_update_commit_outcome_dto(outcome))
}

/// Publishes one replay-safe frontend geometry transition through the Rust-owned retry policy.
fn user_settings_commit_frontend_geometry_transition(
    classic_root: &str,
    base_revision: &str,
    transition: &ffi::UserSettingsWindowGeometryUpdateDto,
) -> Result<ffi::UserSettingsCommitResultDto, String> {
    let Some(expected_revision) = Revision::from_token(base_revision) else {
        return Err(format!(
            "invalid_user_settings_revision: unrecognized revision token {base_revision:?}"
        ));
    };
    let Some(window) = GuiWindow::parse(&transition.tab) else {
        return Ok(ffi::UserSettingsCommitResultDto {
            status: "rejected".to_string(),
            expected_revision: base_revision.to_string(),
            actual_revision: String::new(),
            diagnostics: vec![invalid_gui_window_diagnostic(&transition.tab)],
        });
    };

    match UserSettings::commit_frontend_state_transition(
        Path::new(classic_root),
        &expected_revision,
        FrontendStateTransition::GuiWindowGeometry {
            window,
            maximized: transition.maximized,
            width: transition.width,
            height: transition.height,
        },
    ) {
        Ok(CoreUserSettingsFrontendTransitionOutcome::Committed { .. }) => {
            Ok(ffi::UserSettingsCommitResultDto {
                status: "committed".to_string(),
                expected_revision: base_revision.to_string(),
                actual_revision: String::new(),
                diagnostics: Vec::new(),
            })
        }
        Ok(CoreUserSettingsFrontendTransitionOutcome::Rejected { diagnostics }) => {
            Ok(ffi::UserSettingsCommitResultDto {
                status: "rejected".to_string(),
                expected_revision: base_revision.to_string(),
                actual_revision: String::new(),
                diagnostics: diagnostics.iter().map(update_diagnostic_dto).collect(),
            })
        }
        Ok(CoreUserSettingsFrontendTransitionOutcome::Conflict {
            expected_revision,
            actual_revision,
        }) => Ok(ffi::UserSettingsCommitResultDto {
            status: "conflict".to_string(),
            expected_revision: expected_revision.token(),
            actual_revision: actual_revision.token(),
            diagnostics: Vec::new(),
        }),
        Err(error) => Err(error.to_string()),
    }
}

/// Converts one update diagnostic, a rejection reason or an accepted update's non-blocking
/// effect report, into its shared CXX representation.
fn update_diagnostic_dto(
    diagnostic: &classic_user_settings_core::UpdateDiagnostic,
) -> ffi::UserSettingsUpdateDiagnosticDto {
    ffi::UserSettingsUpdateDiagnosticDto {
        field_path: diagnostic.field_path().unwrap_or_default().to_string(),
        code: diagnostic.code().to_string(),
        message: diagnostic.message().to_string(),
    }
}

/// Converts the CXX request DTO into the Rust-owned update builder without validation.
///
/// Raw domain strings remain unchanged so `classic-user-settings-core` validates every
/// requested field in one pass and returns all diagnostics together.
fn core_user_settings_update(update: &ffi::UserSettingsUpdateDto) -> CoreUserSettingsUpdate {
    let mut core = CoreUserSettingsUpdate::new();
    if update.has_update_check {
        core = core.with_update_check(update.update_check);
    }
    if update.has_update_source {
        core = core.with_update_source(update.update_source.clone());
    }
    if update.has_auto_switch_after_scan {
        core = core.with_auto_switch_after_scan(update.auto_switch_after_scan);
    }
    if update.has_game_version_selection {
        core = core.with_game_version_selection(update.game_version_selection.clone());
    }
    if update.has_game_root {
        core = core.with_game_root(update.has_game_root_value.then(|| update.game_root.clone()));
    }
    if update.has_game_executable {
        core = core.with_game_executable(
            update
                .has_game_executable_value
                .then(|| update.game_executable.clone()),
        );
    }
    if update.has_documents_root {
        core = core.with_documents_root(
            update
                .has_documents_root_value
                .then(|| update.documents_root.clone()),
        );
    }
    if update.has_ini_folder {
        core = core.with_ini_folder(
            update
                .has_ini_folder_value
                .then(|| update.ini_folder.clone()),
        );
    }
    if update.has_mods_folder {
        core = core.with_mods_folder(
            update
                .has_mods_folder_value
                .then(|| update.mods_folder.clone()),
        );
    }
    if update.has_fcx_mode {
        core = core.with_fcx_mode(update.fcx_mode);
    }
    if update.has_simplify_logs {
        core = core.with_simplify_logs(update.simplify_logs);
    }
    if update.has_show_statistics {
        core = core.with_show_statistics(update.show_statistics);
    }
    if update.has_formid_value_lookup {
        core = core.with_formid_value_lookup(update.formid_value_lookup);
    }
    if update.has_formid_database_save {
        core = core.with_formid_databases_for_game(
            update.formid_database_save_game.clone(),
            update.formid_database_save_paths.clone(),
        );
    }
    if update.has_move_unsolved_logs {
        core = core.with_move_unsolved_logs(update.move_unsolved_logs);
    }
    if update.has_unsolved_logs_destination {
        core = core.with_unsolved_logs_destination(
            update
                .has_unsolved_logs_destination_value
                .then(|| update.unsolved_logs_destination.clone()),
        );
    }
    if update.has_custom_scan_input {
        core = core.with_custom_scan_input(
            update
                .has_custom_scan_input_value
                .then(|| update.custom_scan_input.clone()),
        );
    }
    if update.has_max_concurrent_scans {
        core = core.with_max_concurrent_scans(update.max_concurrent_scans);
    }
    core
}

/// Returns a structured bridge-level rejection for a geometry tab token the core cannot name.
fn invalid_gui_window_diagnostic(tab: &str) -> ffi::UserSettingsUpdateDiagnosticDto {
    ffi::UserSettingsUpdateDiagnosticDto {
        field_path: "/UI/window_geometry".to_string(),
        code: "invalid_enum_gui_window".to_string(),
        message: format!(
            "GUI window tab must be main_tab, backups_tab, articles_tab, or results_tab; found {tab:?}"
        ),
    }
}

/// Projects the Rust-owned game-aware scan read for every supported game as CXX-safe rows.
///
/// Each game's rows come from `CrashLogScanSettings::formid_databases_for_game`, so the
/// Fallout 4 VR read rule stays in Rust and C++ frontends only filter by the scanned game.
fn scan_formid_database_paths(
    scan: &classic_user_settings_core::CrashLogScanSettings,
) -> Vec<ffi::FormIdDatabasePathDto> {
    classic_shared_core::GameId::all()
        .into_iter()
        .flat_map(|game| {
            scan.formid_databases_for_game(game)
                .into_iter()
                .map(move |path| ffi::FormIdDatabasePathDto {
                    game: game.as_str().to_string(),
                    path: path.to_string(),
                })
        })
        .collect()
}

/// Converts one open-time User Settings diagnostic into the shared CXX DTO.
fn user_settings_diagnostic_dto(
    diagnostic: &classic_user_settings_core::Diagnostic,
) -> ffi::UserSettingsDiagnosticDto {
    ffi::UserSettingsDiagnosticDto {
        code: diagnostic.code().to_string(),
        message: diagnostic.message().to_string(),
    }
}

// The Vocabulary Tokens for preference origin, source location, document
// classification, and commit eligibility are owned by
// `classic-user-settings-core`. This bridge projects `Vocabulary::as_str`
// directly — the CXX surface publishes the canonical snake_case spelling
// unchanged — so the four hand-written token tables that used to live here are
// gone rather than delegating.

// The revision token pair is owned by `classic-user-settings-core`
// (`Revision::token` / `Revision::from_token`) so no binding surface keeps its
// own copy (originally so the CXX, Node, and Python surfaces could not drift
// apart). This bridge projects it without exposing the
// Rust-only enum layout through CXX.

#[cxx::bridge(namespace = "classic::settings")]
mod ffi {
    /// One structured diagnostic produced while opening User Settings.
    struct UserSettingsDiagnosticDto {
        code: String,
        message: String,
    }

    /// One core-formatted Silent Startup Migration or Bootstrap log entry.
    ///
    /// `level` is a frozen `StartupLogLevel` Vocabulary Token (`"info"` or `"warning"`).
    struct UserSettingsStartupLogEntryDto {
        level: String,
        message: String,
    }

    /// Result of silently applying a required User Settings migration at startup.
    ///
    /// `status` is `not_required`, `applied`, `unavailable`, `conflict`, or `failed`.
    /// `diagnostics` explains non-applied failure statuses and is empty otherwise.
    /// `log_entries` carries core-owned startup log lines and severity tokens.
    struct UserSettingsAutomaticMigrationDto {
        status: String,
        diagnostics: Vec<UserSettingsDiagnosticDto>,
        log_entries: Vec<UserSettingsStartupLogEntryDto>,
    }

    /// Typed CLI Update Preferences plus User Settings source and diagnostic metadata.
    ///
    /// The boolean is already safety-adjusted by Rust: missing settings use the
    /// published default, while malformed, incompatible, or invalid values are
    /// fail-closed. C++ callers must not reinterpret raw YAML.
    struct UpdatePreferencesDto {
        update_check_enabled: bool,
        update_check_origin: String,
        source_location: String,
        classification: String,
        commit_eligibility: String,
        diagnostics: Vec<UserSettingsDiagnosticDto>,
    }

    /// Typed Update Preferences projected inside `GuiSettingsSnapshotDto`.
    ///
    /// Snapshot-level classification, revision, commit eligibility, and open-time
    /// diagnostics live once on `GuiSettingsSnapshotDto`.
    struct GuiUpdatePreferencesDto {
        update_check_enabled: bool,
        update_source: String,
    }

    /// One flattened FormID database path row.
    ///
    /// Pairs a game identifier with one FormID database path to avoid CXX's
    /// unsupported `Vec<StructWithVec>` layout.
    struct FormIdDatabasePathDto {
        game: String,
        path: String,
    }

    /// Safety-adjusted Crash Log Scan settings consumed by the native GUI.
    ///
    /// Optional strings use explicit presence flags. Snapshot-level metadata and
    /// open-time diagnostics live once on `GuiSettingsSnapshotDto`.
    struct CrashLogScanSettingsDto {
        fcx_mode: bool,
        simplify_logs: bool,
        show_statistics: bool,
        formid_value_lookup: bool,
        /// FormID database rows that apply to each supported game's Crash Log Scan.
        ///
        /// Rust applies the game-aware read rule (`formid_databases_for_game`): a Fallout 4 VR
        /// row set is the shared `Fallout4` rows followed by legacy `Fallout4VR` rows,
        /// de-duplicated; every other game carries its own rows exactly. Rows are grouped in
        /// supported-game order.
        scan_formid_database_paths: Vec<FormIdDatabasePathDto>,
        move_unsolved_logs: bool,
        has_unsolved_logs_destination: bool,
        unsolved_logs_destination: String,
        has_custom_scan_input: bool,
        custom_scan_input: String,
        game_version_selection: String,
        max_concurrent_scans: u32,
    }

    /// Preservation-aware Game Setup settings consumed by the native GUI.
    ///
    /// Optional path strings use explicit presence flags, remain byte-for-byte
    /// unchanged from valid persisted YAML, and are never normalized by the bridge.
    struct GameSetupSettingsDto {
        managed_game: String,
        has_game_root: bool,
        game_root: String,
        has_game_executable: bool,
        game_executable: String,
        has_documents_root: bool,
        documents_root: String,
        has_mods_root: bool,
        mods_root: String,
        has_resolved_papyrus_log: bool,
        resolved_papyrus_log: String,
    }

    /// Widget-independent geometry for one maintained GUI tab.
    ///
    /// `tab` is one of `main_tab`, `backups_tab`, `articles_tab`, or
    /// `results_tab`. Each value is already defaulted or safely degraded by Rust.
    struct WindowGeometryDto {
        tab: String,
        maximized: bool,
        width: u32,
        height: u32,
    }

    /// Typed GUI frontend preferences and window geometry.
    ///
    /// Geometry entries are returned in maintained GUI tab order. Snapshot-level
    /// metadata and open-time diagnostics live once on `GuiSettingsSnapshotDto`.
    struct FrontendStateDto {
        auto_switch_after_scan: bool,
        window_geometry: Vec<WindowGeometryDto>,
    }

    /// Revision-cohesive typed groups consumed by the native GUI settings and scan flows.
    ///
    /// Every nested DTO is projected from one `UserSettings::open`, so the snapshot-root
    /// classification, revision, commit eligibility, and diagnostics describe the same
    /// source bytes even when another process edits concurrently.
    struct GuiSettingsSnapshotDto {
        update_preferences: GuiUpdatePreferencesDto,
        crash_log_scan: CrashLogScanSettingsDto,
        game_setup: GameSetupSettingsDto,
        frontend_state: FrontendStateDto,
        classification: String,
        revision: String,
        commit_eligibility: String,
        diagnostics: Vec<UserSettingsDiagnosticDto>,
    }

    /// Result of preparing User Settings for an interactive frontend in one pass (ADR-0016).
    ///
    /// `migration_status` is `not_required`, `applied`, `unavailable`, `conflict`, or `failed`.
    /// `bootstrap_status` is `not_required`, `bootstrapped`, `conflict`, or `failed`.
    /// `log_entries` carries core-owned startup log lines and severity tokens in startup order.
    struct InteractiveStartupSettingsDto {
        migration_status: String,
        migration_diagnostics: Vec<UserSettingsDiagnosticDto>,
        bootstrap_status: String,
        bootstrap_diagnostics: Vec<UserSettingsDiagnosticDto>,
        log_entries: Vec<UserSettingsStartupLogEntryDto>,
        snapshot: GuiSettingsSnapshotDto,
    }

    /// Caller-authored geometry transition for one maintained GUI window.
    ///
    /// `tab` uses one of the stable `main_tab`, `backups_tab`, `articles_tab`, or
    /// `results_tab` tokens. Signed dimensions are retained for Rust-owned validation.
    struct UserSettingsWindowGeometryUpdateDto {
        tab: String,
        maximized: bool,
        width: i64,
        height: i64,
    }

    /// Caller-authored multi-field User Settings Update request.
    ///
    /// Each `has_*` flag distinguishes an omitted field from a requested false,
    /// zero, empty list, or null optional string.
    struct UserSettingsUpdateDto {
        has_update_check: bool,
        update_check: bool,
        has_update_source: bool,
        update_source: String,
        has_auto_switch_after_scan: bool,
        auto_switch_after_scan: bool,
        has_game_version_selection: bool,
        game_version_selection: String,
        has_game_root: bool,
        has_game_root_value: bool,
        game_root: String,
        has_game_executable: bool,
        has_game_executable_value: bool,
        game_executable: String,
        has_documents_root: bool,
        has_documents_root_value: bool,
        documents_root: String,
        has_ini_folder: bool,
        has_ini_folder_value: bool,
        ini_folder: String,
        has_mods_folder: bool,
        has_mods_folder_value: bool,
        mods_folder: String,
        has_fcx_mode: bool,
        fcx_mode: bool,
        has_simplify_logs: bool,
        simplify_logs: bool,
        has_show_statistics: bool,
        show_statistics: bool,
        has_formid_value_lookup: bool,
        formid_value_lookup: bool,
        /// Requests the game-aware FormID database save
        /// (`UserSettingsUpdate::with_formid_databases_for_game`) for
        /// `formid_database_save_game`, replacing that game's rows with
        /// `formid_database_save_paths`. Rust stores Fallout 4 VR rows under `Fallout4` and
        /// removes a legacy `Fallout4VR` key, reporting the removal as a diagnostic.
        has_formid_database_save: bool,
        formid_database_save_game: String,
        formid_database_save_paths: Vec<String>,
        has_move_unsolved_logs: bool,
        move_unsolved_logs: bool,
        has_unsolved_logs_destination: bool,
        has_unsolved_logs_destination_value: bool,
        unsolved_logs_destination: String,
        has_custom_scan_input: bool,
        has_custom_scan_input_value: bool,
        custom_scan_input: String,
        has_max_concurrent_scans: bool,
        max_concurrent_scans: i64,
    }

    /// One field-specific or commit-level update diagnostic: a rejection reason, or a
    /// non-rejecting effect report on a committed result.
    ///
    /// An empty `field_path` denotes a commit-level diagnostic with no specific field path.
    struct UserSettingsUpdateDiagnosticDto {
        field_path: String,
        code: String,
        message: String,
    }

    /// One selectable User Settings option projected from a Rust core `Vocabulary`.
    struct UserSettingsOptionDto {
        token: String,
        label: String,
    }

    /// Core-owned User Settings validation limits and ordered selectable options.
    struct UserSettingsValidationMetadataDto {
        max_concurrent_scans_max: u32,
        game_version_options: Vec<UserSettingsOptionDto>,
        update_source_options: Vec<UserSettingsOptionDto>,
    }

    /// Structured result of committing a User Settings Update or geometry transition.
    ///
    /// `status` is `committed`, `conflict`, or `rejected`; fields unrelated to the selected
    /// status are returned empty. `diagnostics` holds rejection reasons for `rejected` and
    /// non-rejecting effect diagnostics (such as `legacy_formid_databases_key_removed`) for
    /// `committed`. Operational failures propagate as `rust::Error`.
    struct UserSettingsCommitResultDto {
        status: String,
        expected_revision: String,
        actual_revision: String,
        diagnostics: Vec<UserSettingsUpdateDiagnosticDto>,
    }

    extern "Rust" {
        /// Open User Settings from an explicit CLASSIC root and return the
        /// typed Update Preferences view used by native update-check policy.
        fn user_settings_open_update_preferences(classic_root: &str) -> UpdatePreferencesDto;

        /// Silently apply a required User Settings migration; call before the first open.
        fn user_settings_migrate_if_required(
            classic_root: &str,
        ) -> UserSettingsAutomaticMigrationDto;

        /// Run single-pass interactive User Settings startup (migration before bootstrap) and
        /// return both flattened outcomes together with the final cohesive GUI snapshot.
        fn user_settings_prepare_interactive_startup(
            classic_root: &str,
        ) -> InteractiveStartupSettingsDto;

        /// Open every GUI-consumed typed group from one revision-cohesive snapshot.
        fn user_settings_open_gui_settings(classic_root: &str) -> GuiSettingsSnapshotDto;

        /// Return every GUI-consumed Rust-owned published default without filesystem access.
        fn user_settings_gui_published_defaults() -> GuiSettingsSnapshotDto;

        /// Return core-owned User Settings validation limits and ordered selectable options.
        fn user_settings_validation_metadata() -> UserSettingsValidationMetadataDto;

        /// Return whether `path` satisfies core's cross-platform absolute User Settings path rule.
        fn user_settings_is_absolute_path(path: &str) -> bool;

        /// Validate and commit a post-consent User Settings Update against `base_revision`.
        fn user_settings_commit_update(
            classic_root: &str,
            base_revision: &str,
            update: &UserSettingsUpdateDto,
        ) -> Result<UserSettingsCommitResultDto>;

        /// Validate and commit a one-shot non-interactive User Settings Update against whatever
        /// current document state is on disk (bootstrapping from defaults when missing).
        fn user_settings_commit_current(
            classic_root: &str,
            update: &UserSettingsUpdateDto,
        ) -> Result<UserSettingsCommitResultDto>;

        /// Commit one replay-safe frontend geometry transition with one Rust-owned retry.
        fn user_settings_commit_frontend_geometry_transition(
            classic_root: &str,
            base_revision: &str,
            transition: &UserSettingsWindowGeometryUpdateDto,
        ) -> Result<UserSettingsCommitResultDto>;
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
