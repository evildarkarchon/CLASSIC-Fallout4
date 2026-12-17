use crate::frontend_state::{
    ICED_RESULTS_LIST_WIDTH_PERCENT_MAX, ICED_RESULTS_LIST_WIDTH_PERCENT_MIN,
    ICED_RESULTS_ZOOM_PERCENT_MAX, ICED_RESULTS_ZOOM_PERCENT_MIN,
};
use crate::game_setup_settings::parse_managed_game;
use crate::preference::is_absolute_user_path;
use crate::scan_settings::{formid_databases_key, valid_formid_databases};
use crate::{CommitEligibility, GameVersionSelection, Revision, UpdateSource, UserSettings};
use classic_shared_core::GameId;
use std::collections::BTreeMap;

/// Raw geometry retained until preview validates both dimensions together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingWindowGeometry {
    maximized: bool,
    width: i64,
    height: i64,
}

/// Raw remembered TUI state retained until preview validates the numeric values together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingTuiRememberedState {
    active_tab: i64,
    results_panel_width: i64,
    sort_ascending: bool,
}

/// Raw remembered `classic-iced` main-window geometry retained until preview validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingIcedMainWindow {
    maximized: bool,
    width: u32,
    height: u32,
}

/// Raw remembered `classic-iced` detached Papyrus Monitor dimensions retained until preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingIcedPapyrusWindow {
    width: u32,
    height: u32,
}

/// Raw game-aware FormID database save retained until preview validates the game and rows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingFormIdDatabaseSave {
    game: String,
    paths: Vec<String>,
}

/// Canonical metadata for the three fields that make up one remembered window geometry.
#[derive(Debug, Clone, Copy)]
struct WindowGeometrySettings {
    maximized: SettingMetadata,
    width: SettingMetadata,
    height: SettingMetadata,
}

/// A caller-authored, non-persisting request to change one or more User Settings.
///
/// Builder methods retain raw values that require validation so `preview_update` can
/// return every field-specific rejection diagnostic in one pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserSettingsUpdate {
    update_check: Option<bool>,
    update_source: Option<String>,
    auto_switch_after_scan: Option<bool>,
    window_geometry: BTreeMap<GuiWindow, PendingWindowGeometry>,
    tui_remembered_state: Option<PendingTuiRememberedState>,
    iced_main_window: Option<PendingIcedMainWindow>,
    iced_papyrus_window: Option<PendingIcedPapyrusWindow>,
    iced_results_zoom_percent: Option<u16>,
    iced_results_list_width_percent: Option<u8>,
    managed_game: Option<String>,
    game_version_selection: Option<String>,
    game_root: Option<Option<String>>,
    game_executable: Option<Option<String>>,
    documents_root: Option<Option<String>>,
    ini_folder: Option<Option<String>>,
    mods_folder: Option<Option<String>>,
    papyrus_log_path: Option<Option<String>>,
    fcx_mode: Option<bool>,
    simplify_logs: Option<bool>,
    show_statistics: Option<bool>,
    formid_value_lookup: Option<bool>,
    formid_databases: Option<BTreeMap<String, Vec<String>>>,
    formid_databases_for_game: Option<PendingFormIdDatabaseSave>,
    move_unsolved_logs: Option<bool>,
    unsolved_logs_destination: Option<Option<String>>,
    custom_scan_input: Option<Option<String>>,
    max_concurrent_scans: Option<i64>,
}

impl UserSettingsUpdate {
    /// Creates an empty update request.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests a new Update Check preference.
    pub fn with_update_check(mut self, value: bool) -> Self {
        self.update_check = Some(value);
        self
    }

    /// Requests a canonical or legacy-compatible update-source selection.
    pub fn with_update_source(mut self, value: impl Into<String>) -> Self {
        self.update_source = Some(value.into());
        self
    }

    /// Requests whether the GUI should switch to Results after a completed scan.
    pub fn with_auto_switch_after_scan(mut self, value: bool) -> Self {
        self.auto_switch_after_scan = Some(value);
        self
    }

    /// Requests the normal-state dimensions and maximized state remembered for one GUI window.
    ///
    /// Signed dimensions are retained until preview so adapters can return structured validation
    /// diagnostics after checking the complete User Settings Update.
    pub fn with_window_geometry(
        mut self,
        window: GuiWindow,
        maximized: bool,
        width: i64,
        height: i64,
    ) -> Self {
        self.window_geometry.insert(
            window,
            PendingWindowGeometry {
                maximized,
                width,
                height,
            },
        );
        self
    }

    /// Requests one complete remembered TUI presentation-state transition.
    ///
    /// Signed numeric values are retained until preview so adapters receive structured
    /// diagnostics for the complete all-or-nothing transition.
    pub fn with_tui_remembered_state(
        mut self,
        active_tab: i64,
        results_panel_width: i64,
        sort_ascending: bool,
    ) -> Self {
        self.tui_remembered_state = Some(PendingTuiRememberedState {
            active_tab,
            results_panel_width,
            sort_ascending,
        });
        self
    }

    /// Requests the remembered main-window geometry under `UI.iced.main_window`.
    ///
    /// Width and height must be positive (`> 0`) at preview time.
    pub fn with_iced_main_window(mut self, maximized: bool, width: u32, height: u32) -> Self {
        self.iced_main_window = Some(PendingIcedMainWindow {
            maximized,
            width,
            height,
        });
        self
    }

    /// Requests the remembered detached Papyrus Monitor dimensions under `UI.iced.papyrus_window`.
    ///
    /// Width and height must be positive (`> 0`) at preview time.
    pub fn with_iced_papyrus_window(mut self, width: u32, height: u32) -> Self {
        self.iced_papyrus_window = Some(PendingIcedPapyrusWindow { width, height });
        self
    }

    /// Requests the remembered Results Markdown viewer zoom percentage under
    /// `UI.iced.results_zoom_percent` (`80..=200`).
    pub fn with_iced_results_zoom_percent(mut self, zoom_percent: u16) -> Self {
        self.iced_results_zoom_percent = Some(zoom_percent);
        self
    }

    /// Requests the remembered Results list-pane width percentage under
    /// `UI.iced.results_list_width_percent` (`20..=60`).
    pub fn with_iced_results_list_width_percent(mut self, width_percent: u8) -> Self {
        self.iced_results_list_width_percent = Some(width_percent);
        self
    }

    /// Returns whether this update requests at least one field under `UI.iced`.
    pub(crate) fn has_iced_fields(&self) -> bool {
        self.iced_main_window.is_some()
            || self.iced_papyrus_window.is_some()
            || self.iced_results_zoom_percent.is_some()
            || self.iced_results_list_width_percent.is_some()
    }

    /// Returns whether this update requests any field outside `UI.iced`.
    ///
    /// Uses exhaustive field destructuring so any newly added non-`UI.iced` update field is
    /// classified at compile time and cannot bypass `commit_iced_state_transition`'s scope guard.
    pub(crate) fn has_non_iced_fields(&self) -> bool {
        let Self {
            update_check,
            update_source,
            auto_switch_after_scan,
            window_geometry,
            tui_remembered_state,
            iced_main_window: _,
            iced_papyrus_window: _,
            iced_results_zoom_percent: _,
            iced_results_list_width_percent: _,
            managed_game,
            game_version_selection,
            game_root,
            game_executable,
            documents_root,
            ini_folder,
            mods_folder,
            papyrus_log_path,
            fcx_mode,
            simplify_logs,
            show_statistics,
            formid_value_lookup,
            formid_databases,
            formid_databases_for_game,
            move_unsolved_logs,
            unsolved_logs_destination,
            custom_scan_input,
            max_concurrent_scans,
        } = self;

        update_check.is_some()
            || update_source.is_some()
            || auto_switch_after_scan.is_some()
            || !window_geometry.is_empty()
            || tui_remembered_state.is_some()
            || managed_game.is_some()
            || game_version_selection.is_some()
            || game_root.is_some()
            || game_executable.is_some()
            || documents_root.is_some()
            || ini_folder.is_some()
            || mods_folder.is_some()
            || papyrus_log_path.is_some()
            || fcx_mode.is_some()
            || simplify_logs.is_some()
            || show_statistics.is_some()
            || formid_value_lookup.is_some()
            || formid_databases.is_some()
            || formid_databases_for_game.is_some()
            || move_unsolved_logs.is_some()
            || unsolved_logs_destination.is_some()
            || custom_scan_input.is_some()
            || max_concurrent_scans.is_some()
    }

    /// Requests a new managed game.
    pub fn with_managed_game(mut self, value: impl Into<String>) -> Self {
        self.managed_game = Some(value.into());
        self
    }

    /// Requests a canonical game-version selection string.
    pub fn with_game_version_selection(mut self, value: impl Into<String>) -> Self {
        self.game_version_selection = Some(value.into());
        self
    }

    /// Requests an optional game installation root.
    pub fn with_game_root(mut self, value: Option<String>) -> Self {
        self.game_root = Some(value);
        self
    }

    /// Requests an optional game executable path.
    pub fn with_game_executable(mut self, value: Option<String>) -> Self {
        self.game_executable = Some(value);
        self
    }

    /// Requests an optional saved documents root.
    pub fn with_documents_root(mut self, value: Option<String>) -> Self {
        self.documents_root = Some(value);
        self
    }

    /// Requests an optional INI-folder compatibility fallback.
    pub fn with_ini_folder(mut self, value: Option<String>) -> Self {
        self.ini_folder = Some(value);
        self
    }

    /// Requests an optional mods or staging folder.
    pub fn with_mods_folder(mut self, value: Option<String>) -> Self {
        self.mods_folder = Some(value);
        self
    }

    /// Requests an optional Papyrus log path.
    pub fn with_papyrus_log_path(mut self, value: Option<String>) -> Self {
        self.papyrus_log_path = Some(value);
        self
    }

    /// Requests a new FCX Mode preference.
    pub fn with_fcx_mode(mut self, value: bool) -> Self {
        self.fcx_mode = Some(value);
        self
    }

    /// Requests a new Simplify Logs preference.
    pub fn with_simplify_logs(mut self, value: bool) -> Self {
        self.simplify_logs = Some(value);
        self
    }

    /// Requests a new Show Statistics preference.
    pub fn with_show_statistics(mut self, value: bool) -> Self {
        self.show_statistics = Some(value);
        self
    }

    /// Requests a new FormID Value Lookup preference.
    pub fn with_formid_value_lookup(mut self, value: bool) -> Self {
        self.formid_value_lookup = Some(value);
        self
    }

    /// Requests replacement FormID database path lists keyed by managed game.
    pub fn with_formid_databases(mut self, value: BTreeMap<String, Vec<String>>) -> Self {
        self.formid_databases = Some(value);
        self
    }

    /// Requests saving the FormID database rows that apply to Crash Log Scans of `game`.
    ///
    /// This is the write-side twin of
    /// [`CrashLogScanSettings::formid_databases_for_game`](crate::CrashLogScanSettings::formid_databases_for_game):
    /// frontends that edit one game's rows must save them here rather than rewriting the raw
    /// keyed map themselves. Preview starts from the snapshot's saved mapping (or from a whole
    /// mapping requested through [`Self::with_formid_databases`] in the same update), replaces
    /// only the rows stored for `game`, and publishes the result as the one
    /// `FormID Databases` field. Fallout 4 VR shares the Fallout 4 corpus, so its rows are
    /// stored under `Fallout4` and any legacy `Fallout4VR` key is removed; the removal is
    /// reported through [`AcceptedUserSettingsUpdate::diagnostics`] and the committed outcome.
    /// Every other game touches only its own key.
    ///
    /// `game` accepts the same stable and human-facing identifiers as
    /// [`Self::with_managed_game`]; an unsupported identifier or an empty path is rejected at
    /// preview. One update carries at most one save; a later call replaces an earlier one.
    pub fn with_formid_databases_for_game(
        mut self,
        game: impl Into<String>,
        paths: Vec<String>,
    ) -> Self {
        self.formid_databases_for_game = Some(PendingFormIdDatabaseSave {
            game: game.into(),
            paths,
        });
        self
    }

    /// Requests a new Move Unsolved Logs preference.
    pub fn with_move_unsolved_logs(mut self, value: bool) -> Self {
        self.move_unsolved_logs = Some(value);
        self
    }

    /// Requests an optional Unsolved Logs Destination.
    ///
    /// `None` explicitly requests the canonical default destination.
    pub fn with_unsolved_logs_destination(mut self, value: Option<String>) -> Self {
        self.unsolved_logs_destination = Some(value);
        self
    }

    /// Requests an optional custom Crash Log Scan input.
    ///
    /// `None` explicitly requests automatic Crash Log discovery.
    pub fn with_custom_scan_input(mut self, value: Option<String>) -> Self {
        self.custom_scan_input = Some(value);
        self
    }

    /// Requests scan concurrency in the persisted `0..=32` range.
    ///
    /// The signed input intentionally retains out-of-range adapter values for preview validation.
    pub fn with_max_concurrent_scans(mut self, value: i64) -> Self {
        self.max_concurrent_scans = Some(value);
        self
    }
}

/// One maintained GUI window whose remembered geometry belongs to frontend state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuiWindow {
    /// Main Options tab window.
    Main,
    /// File Backup tab window.
    Backups,
    /// Articles tab window.
    Articles,
    /// Results tab window.
    Results,
}

impl GuiWindow {
    /// Parses the stable snake-case token used by binding adapters.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "main_tab" => Some(Self::Main),
            "backups_tab" => Some(Self::Backups),
            "articles_tab" => Some(Self::Articles),
            "results_tab" => Some(Self::Results),
            _ => None,
        }
    }

    /// Returns named canonical metadata for this window's three persisted geometry fields.
    fn settings(self) -> WindowGeometrySettings {
        match self {
            Self::Main => WindowGeometrySettings {
                maximized: MAIN_TAB_MAXIMIZED,
                width: MAIN_TAB_WIDTH,
                height: MAIN_TAB_HEIGHT,
            },
            Self::Backups => WindowGeometrySettings {
                maximized: BACKUPS_TAB_MAXIMIZED,
                width: BACKUPS_TAB_WIDTH,
                height: BACKUPS_TAB_HEIGHT,
            },
            Self::Articles => WindowGeometrySettings {
                maximized: ARTICLES_TAB_MAXIMIZED,
                width: ARTICLES_TAB_WIDTH,
                height: ARTICLES_TAB_HEIGHT,
            },
            Self::Results => WindowGeometrySettings {
                maximized: RESULTS_TAB_MAXIMIZED,
                width: RESULTS_TAB_WIDTH,
                height: RESULTS_TAB_HEIGHT,
            },
        }
    }
}

/// Remembered main-window geometry transition for `UI.iced.main_window` (ADR-0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IcedMainWindowTransition {
    /// Whether the main window is maximized.
    pub maximized: bool,
    /// Normal-state logical width in pixels (validated `> 0`).
    pub width: u32,
    /// Normal-state logical height in pixels (validated `> 0`).
    pub height: u32,
}

/// Scoped `UI.iced` remembered presentation-state transition (ADR-0016).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IcedStateTransition {
    /// Remembered main-window maximized state and dimensions under `UI.iced.main_window`.
    pub main_window: Option<IcedMainWindowTransition>,
    /// Remembered detached Papyrus Monitor dimensions `(width, height)` under
    /// `UI.iced.papyrus_window`.
    pub papyrus_window: Option<(u32, u32)>,
    /// Remembered Results Markdown viewer zoom percentage (`80..=200`).
    pub results_zoom_percent: Option<u16>,
    /// Remembered Results list-pane width percentage (`20..=60`).
    pub results_list_width_percent: Option<u8>,
}

impl IcedStateTransition {
    /// Returns `true` when at least one `UI.iced` field is populated.
    #[must_use]
    pub const fn has_changes(&self) -> bool {
        self.main_window.is_some()
            || self.papyrus_window.is_some()
            || self.results_zoom_percent.is_some()
            || self.results_list_width_percent.is_some()
    }
}

/// Complete remembered presentation-state transition for `UI.tui` (ADR-0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuiRememberedStateTransition {
    /// Zero-based active tab ordinal (`0..=3`).
    pub active_tab: i64,
    /// Results list-panel width (`u16`).
    pub results_panel_width: i64,
    /// Whether Results are sorted ascending.
    pub sort_ascending: bool,
}

/// Compile-time-scoped presentation-state transition for one interactive frontend (ADR-0016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontendStateTransition {
    /// Remembered window geometry for one Qt GUI tab under `UI.window_geometry`.
    GuiWindowGeometry {
        /// Target Qt GUI tab window.
        window: GuiWindow,
        /// Whether the window is maximized.
        maximized: bool,
        /// Normal-state window width (validated as positive `u32`).
        width: i64,
        /// Normal-state window height (validated as positive `u32`).
        height: i64,
    },
    /// Remembered presentation state under `UI.iced`.
    Iced(IcedStateTransition),
    /// Remembered presentation state under `UI.tui`.
    Tui(TuiRememberedStateTransition),
}

impl FrontendStateTransition {
    /// Converts this compile-time-scoped transition into an internal [`UserSettingsUpdate`] for
    /// validation through the shared preview pipeline.
    pub(crate) fn into_update(self) -> UserSettingsUpdate {
        match self {
            Self::GuiWindowGeometry {
                window,
                maximized,
                width,
                height,
            } => UserSettingsUpdate::new().with_window_geometry(window, maximized, width, height),
            Self::Iced(iced) => {
                let mut update = UserSettingsUpdate::new();
                if let Some(main_window) = iced.main_window {
                    update = update.with_iced_main_window(
                        main_window.maximized,
                        main_window.width,
                        main_window.height,
                    );
                }
                if let Some((width, height)) = iced.papyrus_window {
                    update = update.with_iced_papyrus_window(width, height);
                }
                if let Some(zoom) = iced.results_zoom_percent {
                    update = update.with_iced_results_zoom_percent(zoom);
                }
                if let Some(width_percent) = iced.results_list_width_percent {
                    update = update.with_iced_results_list_width_percent(width_percent);
                }
                update
            }
            Self::Tui(tui) => UserSettingsUpdate::new().with_tui_remembered_state(
                tui.active_tab,
                tui.results_panel_width,
                tui.sort_ascending,
            ),
        }
    }
}

/// One validated canonical field in an accepted User Settings Update preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsUpdateField {
    /// `CLASSIC_Settings.Update Check`.
    UpdateCheck(bool),
    /// `CLASSIC_Settings.Update Source`.
    UpdateSource(UpdateSource),
    /// `UI.preferences.auto_switch_after_scan`.
    AutoSwitchAfterScan(bool),
    /// Maximized state under `UI.window_geometry` for one maintained GUI window.
    WindowMaximized(GuiWindow, bool),
    /// Normal-state width under `UI.window_geometry` for one maintained GUI window.
    WindowWidth(GuiWindow, u32),
    /// Normal-state height under `UI.window_geometry` for one maintained GUI window.
    WindowHeight(GuiWindow, u32),
    /// `UI.tui.active_tab`.
    TuiActiveTab(u8),
    /// `UI.tui.results_panel_width`.
    TuiResultsPanelWidth(u16),
    /// `UI.tui.sort_ascending`.
    TuiSortAscending(bool),
    /// `UI.iced.main_window.maximized`.
    IcedMainWindowMaximized(bool),
    /// `UI.iced.main_window.width`.
    IcedMainWindowWidth(u32),
    /// `UI.iced.main_window.height`.
    IcedMainWindowHeight(u32),
    /// `UI.iced.papyrus_window.width`.
    IcedPapyrusWindowWidth(u32),
    /// `UI.iced.papyrus_window.height`.
    IcedPapyrusWindowHeight(u32),
    /// `UI.iced.results_zoom_percent`.
    IcedResultsZoomPercent(u16),
    /// `UI.iced.results_list_width_percent`.
    IcedResultsListWidthPercent(u8),
    /// `CLASSIC_Settings.Managed Game`.
    ManagedGame(GameId),
    /// `CLASSIC_Settings.Game Version`.
    GameVersionSelection(GameVersionSelection),
    /// `CLASSIC_Settings.Game Folder Path`.
    GameRoot(Option<String>),
    /// `CLASSIC_Settings.Game EXE Path`.
    GameExecutable(Option<String>),
    /// `CLASSIC_Settings.Documents Folder Path`.
    DocumentsRoot(Option<String>),
    /// `CLASSIC_Settings.INI Folder Path`.
    IniFolder(Option<String>),
    /// `CLASSIC_Settings.MODS Folder Path`.
    ModsFolder(Option<String>),
    /// `CLASSIC_Settings.Papyrus Log Path`.
    PapyrusLogPath(Option<String>),
    /// `CLASSIC_Settings.FCX Mode`.
    FcxMode(bool),
    /// `CLASSIC_Settings.Simplify Logs`.
    SimplifyLogs(bool),
    /// `CLASSIC_Settings.Show Statistics`.
    ShowStatistics(bool),
    /// `CLASSIC_Settings.Show FormID Values`.
    FormIdValueLookup(bool),
    /// `CLASSIC_Settings.FormID Databases`.
    FormIdDatabases(BTreeMap<String, Vec<String>>),
    /// `CLASSIC_Settings.Move Unsolved Logs`.
    MoveUnsolvedLogs(bool),
    /// `CLASSIC_Settings.Unsolved Logs Destination`.
    UnsolvedLogsDestination(Option<String>),
    /// `CLASSIC_Settings.SCAN Custom Path`.
    CustomScanInput(Option<String>),
    /// `CLASSIC_Settings.Max Concurrent Scans`.
    MaxConcurrentScans(u32),
}

impl UserSettingsUpdateField {
    /// Returns the canonical RFC 6901-style path named by this accepted field.
    pub fn canonical_path(&self) -> &'static str {
        self.canonical_paths().0
    }

    /// Returns the dot-separated path used by the shared YAML patch helper.
    pub(crate) fn canonical_key_path(&self) -> &'static str {
        self.canonical_paths().1
    }

    /// Keeps the public pointer and internal YAML path paired in one exhaustive mapping.
    fn canonical_paths(&self) -> (&'static str, &'static str) {
        match self {
            Self::UpdateCheck(_) => metadata_paths(UPDATE_CHECK),
            Self::UpdateSource(_) => metadata_paths(UPDATE_SOURCE),
            Self::AutoSwitchAfterScan(_) => metadata_paths(AUTO_SWITCH_AFTER_SCAN),
            Self::WindowMaximized(window, _) => metadata_paths(window.settings().maximized),
            Self::WindowWidth(window, _) => metadata_paths(window.settings().width),
            Self::WindowHeight(window, _) => metadata_paths(window.settings().height),
            Self::TuiActiveTab(_) => metadata_paths(TUI_ACTIVE_TAB),
            Self::TuiResultsPanelWidth(_) => metadata_paths(TUI_RESULTS_PANEL_WIDTH),
            Self::TuiSortAscending(_) => metadata_paths(TUI_SORT_ASCENDING),
            Self::IcedMainWindowMaximized(_) => metadata_paths(ICED_MAIN_WINDOW_MAXIMIZED),
            Self::IcedMainWindowWidth(_) => metadata_paths(ICED_MAIN_WINDOW_WIDTH),
            Self::IcedMainWindowHeight(_) => metadata_paths(ICED_MAIN_WINDOW_HEIGHT),
            Self::IcedPapyrusWindowWidth(_) => metadata_paths(ICED_PAPYRUS_WINDOW_WIDTH),
            Self::IcedPapyrusWindowHeight(_) => metadata_paths(ICED_PAPYRUS_WINDOW_HEIGHT),
            Self::IcedResultsZoomPercent(_) => metadata_paths(ICED_RESULTS_ZOOM_PERCENT),
            Self::IcedResultsListWidthPercent(_) => metadata_paths(ICED_RESULTS_LIST_WIDTH_PERCENT),
            Self::ManagedGame(_) => metadata_paths(MANAGED_GAME),
            Self::GameVersionSelection(_) => metadata_paths(GAME_VERSION),
            Self::GameRoot(_) => metadata_paths(GAME_FOLDER_PATH),
            Self::GameExecutable(_) => metadata_paths(GAME_EXE_PATH),
            Self::DocumentsRoot(_) => metadata_paths(DOCUMENTS_FOLDER_PATH),
            Self::IniFolder(_) => metadata_paths(INI_FOLDER_PATH),
            Self::ModsFolder(_) => metadata_paths(MODS_FOLDER_PATH),
            Self::PapyrusLogPath(_) => metadata_paths(PAPYRUS_LOG_PATH),
            Self::FcxMode(_) => metadata_paths(FCX_MODE),
            Self::SimplifyLogs(_) => metadata_paths(SIMPLIFY_LOGS),
            Self::ShowStatistics(_) => metadata_paths(SHOW_STATISTICS),
            Self::FormIdValueLookup(_) => metadata_paths(SHOW_FORMID_VALUES),
            Self::FormIdDatabases(_) => metadata_paths(FORMID_DATABASES),
            Self::MoveUnsolvedLogs(_) => metadata_paths(MOVE_UNSOLVED_LOGS),
            Self::UnsolvedLogsDestination(_) => metadata_paths(UNSOLVED_LOGS_DESTINATION),
            Self::CustomScanInput(_) => metadata_paths(SCAN_CUSTOM_PATH),
            Self::MaxConcurrentScans(_) => metadata_paths(MAX_CONCURRENT_SCANS),
        }
    }
}

/// Returns the paired pointer and dotted representations derived by the metadata registry.
fn metadata_paths(setting: SettingMetadata) -> (&'static str, &'static str) {
    (setting.pointer_path, setting.dotted_path)
}

/// Structured User Settings Update diagnostic.
///
/// A rejected preview carries the field-specific reasons it was rejected. An accepted preview
/// (and the outcome of committing it) carries non-rejecting diagnostics that report an effect
/// the commit has beyond the requested values, such as removing a legacy FormID Databases key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateDiagnostic {
    field_path: Option<&'static str>,
    code: &'static str,
    message: String,
}

impl UpdateDiagnostic {
    /// Creates a diagnostic for one requested canonical field.
    fn for_field(field_path: &'static str, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            field_path: Some(field_path),
            code,
            message: message.into(),
        }
    }

    /// Creates a preview-level diagnostic not attributable to one requested field.
    pub(crate) fn for_preview(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            field_path: None,
            code,
            message: message.into(),
        }
    }

    /// Returns the canonical field path the diagnostic concerns, or `None` for a preview-level
    /// failure.
    pub fn field_path(&self) -> Option<&'static str> {
        self.field_path
    }

    /// Returns the stable diagnostic code used for programmatic handling.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns human-readable rejection or effect context.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// A validated update plan anchored to the source revision opened by the caller.
///
/// This is the only Rust artifact that can enter the explicit commit operation; callers cannot
/// publish a raw or rejected [`UserSettingsUpdate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedUserSettingsUpdate {
    base_revision: Revision,
    fields: Vec<UserSettingsUpdateField>,
    diagnostics: Vec<UpdateDiagnostic>,
    bootstrap: bool,
}

impl AcceptedUserSettingsUpdate {
    /// Returns the content revision against which this update was validated.
    pub fn base_revision(&self) -> &Revision {
        &self.base_revision
    }

    /// Returns only the canonical fields explicitly requested and accepted by the preview.
    pub fn fields(&self) -> &[UserSettingsUpdateField] {
        &self.fields
    }

    /// Returns non-rejecting diagnostics describing effects this update has beyond the
    /// requested values, so callers can show them before committing.
    ///
    /// Empty for ordinary updates. A Fallout 4 VR FormID database save that removes a legacy
    /// `Fallout4VR` key reports `legacy_formid_databases_key_removed` here; committing the
    /// update reports the same diagnostics on
    /// [`UserSettingsCommitOutcome::Committed`](crate::UserSettingsCommitOutcome::Committed).
    pub fn diagnostics(&self) -> &[UpdateDiagnostic] {
        &self.diagnostics
    }

    /// Returns whether this artifact was accepted through the missing-document bootstrap seam.
    pub(crate) const fn is_bootstrap(&self) -> bool {
        self.bootstrap
    }
}

/// All-or-nothing result of validating a User Settings Update without persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsUpdatePreview {
    /// Every requested field is valid and represented in one revision-anchored preview.
    Accepted(AcceptedUserSettingsUpdate),
    /// No partial preview was produced; every discovered rejection is returned.
    Rejected(Vec<UpdateDiagnostic>),
}

impl UserSettings {
    /// Validates a multi-field User Settings Update without changing the snapshot or disk.
    ///
    /// Every requested field is checked in one pass. Any rejection discards all otherwise-valid
    /// fields so callers can only accept a complete, revision-anchored update.
    pub fn preview_update(&self, update: UserSettingsUpdate) -> UserSettingsUpdatePreview {
        if matches!(self.revision(), Revision::Missing) {
            return UserSettingsUpdatePreview::Rejected(vec![UpdateDiagnostic::for_preview(
                "update_base_requires_bootstrap",
                "Missing User Settings must be created through an explicit bootstrap preview",
            )]);
        }
        if self.commit_eligibility() != CommitEligibility::Eligible {
            return UserSettingsUpdatePreview::Rejected(vec![UpdateDiagnostic::for_preview(
                "update_base_not_commit_eligible",
                "User Settings must be current and trusted before an update can be previewed",
            )]);
        }

        self.preview_eligible_update(update, false)
    }

    /// Validates an explicit first-run update against a missing User Settings snapshot.
    ///
    /// Bootstrap preview performs no I/O. An accepted artifact commits a complete document from
    /// Rust-owned published defaults, with the requested fields applied as one atomic update.
    pub fn preview_bootstrap(&self, update: UserSettingsUpdate) -> UserSettingsUpdatePreview {
        if !matches!(self.revision(), Revision::Missing) {
            return UserSettingsUpdatePreview::Rejected(vec![UpdateDiagnostic::for_preview(
                "bootstrap_base_not_missing",
                "User Settings bootstrap requires a trusted missing-document snapshot",
            )]);
        }

        self.preview_eligible_update(update, true)
    }

    /// Validates fields after the caller-specific base-state policy has been satisfied.
    fn preview_eligible_update(
        &self,
        update: UserSettingsUpdate,
        bootstrap: bool,
    ) -> UserSettingsUpdatePreview {
        let mut fields = Vec::new();
        let mut diagnostics = Vec::new();
        // Non-rejecting effect reports; they are only published when the preview is accepted.
        let mut notices = Vec::new();

        if let Some(value) = update.update_check {
            fields.push(UserSettingsUpdateField::UpdateCheck(value));
        }
        if let Some(value) = update.update_source {
            match UpdateSource::parse(&value) {
                Some(value) => fields.push(UserSettingsUpdateField::UpdateSource(value)),
                None => diagnostics.push(UpdateDiagnostic::for_field(
                    UPDATE_SOURCE.pointer_path,
                    "invalid_enum_update_source",
                    "Update Source must be GitHub or Both",
                )),
            }
        }
        if let Some(value) = update.auto_switch_after_scan {
            fields.push(UserSettingsUpdateField::AutoSwitchAfterScan(value));
        }
        for (window, geometry) in update.window_geometry {
            let settings = window.settings();
            let validated_width = validate_window_dimension(
                geometry.width,
                settings.width.pointer_path,
                "invalid_range_gui_geometry_width",
                "GUI window width must be a positive unsigned 32-bit integer",
                &mut diagnostics,
            );
            let validated_height = validate_window_dimension(
                geometry.height,
                settings.height.pointer_path,
                "invalid_range_gui_geometry_height",
                "GUI window height must be a positive unsigned 32-bit integer",
                &mut diagnostics,
            );
            if let (Some(width), Some(height)) = (validated_width, validated_height) {
                fields.extend([
                    UserSettingsUpdateField::WindowMaximized(window, geometry.maximized),
                    UserSettingsUpdateField::WindowWidth(window, width),
                    UserSettingsUpdateField::WindowHeight(window, height),
                ]);
            }
        }
        if let Some(state) = update.tui_remembered_state {
            let active_tab = match u8::try_from(state.active_tab) {
                Ok(value) if value <= 3 => Some(value),
                _ => {
                    diagnostics.push(UpdateDiagnostic::for_field(
                        TUI_ACTIVE_TAB.pointer_path,
                        "invalid_range_tui_active_tab",
                        "TUI active tab must be an integer from 0 through 3",
                    ));
                    None
                }
            };
            let results_panel_width = match u16::try_from(state.results_panel_width) {
                Ok(value) => Some(value),
                Err(_) => {
                    diagnostics.push(UpdateDiagnostic::for_field(
                        TUI_RESULTS_PANEL_WIDTH.pointer_path,
                        "invalid_range_tui_results_panel_width",
                        "TUI Results panel width must be an unsigned 16-bit integer",
                    ));
                    None
                }
            };
            if let (Some(active_tab), Some(results_panel_width)) = (active_tab, results_panel_width)
            {
                fields.extend([
                    UserSettingsUpdateField::TuiActiveTab(active_tab),
                    UserSettingsUpdateField::TuiResultsPanelWidth(results_panel_width),
                    UserSettingsUpdateField::TuiSortAscending(state.sort_ascending),
                ]);
            }
        }
        if let Some(window) = update.iced_main_window {
            let validated_width = validate_window_dimension(
                i64::from(window.width),
                ICED_MAIN_WINDOW_WIDTH.pointer_path,
                "invalid_range_iced_main_window_width",
                "Iced main window width must be greater than zero",
                &mut diagnostics,
            );
            let validated_height = validate_window_dimension(
                i64::from(window.height),
                ICED_MAIN_WINDOW_HEIGHT.pointer_path,
                "invalid_range_iced_main_window_height",
                "Iced main window height must be greater than zero",
                &mut diagnostics,
            );
            if let (Some(width), Some(height)) = (validated_width, validated_height) {
                fields.extend([
                    UserSettingsUpdateField::IcedMainWindowMaximized(window.maximized),
                    UserSettingsUpdateField::IcedMainWindowWidth(width),
                    UserSettingsUpdateField::IcedMainWindowHeight(height),
                ]);
            }
        }
        if let Some(window) = update.iced_papyrus_window {
            let validated_width = validate_window_dimension(
                i64::from(window.width),
                ICED_PAPYRUS_WINDOW_WIDTH.pointer_path,
                "invalid_range_iced_papyrus_window_width",
                "Iced Papyrus window width must be greater than zero",
                &mut diagnostics,
            );
            let validated_height = validate_window_dimension(
                i64::from(window.height),
                ICED_PAPYRUS_WINDOW_HEIGHT.pointer_path,
                "invalid_range_iced_papyrus_window_height",
                "Iced Papyrus window height must be greater than zero",
                &mut diagnostics,
            );
            if let (Some(width), Some(height)) = (validated_width, validated_height) {
                fields.extend([
                    UserSettingsUpdateField::IcedPapyrusWindowWidth(width),
                    UserSettingsUpdateField::IcedPapyrusWindowHeight(height),
                ]);
            }
        }
        if let Some(zoom_percent) = update.iced_results_zoom_percent {
            if (ICED_RESULTS_ZOOM_PERCENT_MIN..=ICED_RESULTS_ZOOM_PERCENT_MAX)
                .contains(&zoom_percent)
            {
                fields.push(UserSettingsUpdateField::IcedResultsZoomPercent(
                    zoom_percent,
                ));
            } else {
                diagnostics.push(UpdateDiagnostic::for_field(
                    ICED_RESULTS_ZOOM_PERCENT.pointer_path,
                    "invalid_range_iced_results_zoom_percent",
                    format!(
                        "Iced Results zoom percent must be between {ICED_RESULTS_ZOOM_PERCENT_MIN} and {ICED_RESULTS_ZOOM_PERCENT_MAX}"
                    ),
                ));
            }
        }
        if let Some(width_percent) = update.iced_results_list_width_percent {
            if (ICED_RESULTS_LIST_WIDTH_PERCENT_MIN..=ICED_RESULTS_LIST_WIDTH_PERCENT_MAX)
                .contains(&width_percent)
            {
                fields.push(UserSettingsUpdateField::IcedResultsListWidthPercent(
                    width_percent,
                ));
            } else {
                diagnostics.push(UpdateDiagnostic::for_field(
                    ICED_RESULTS_LIST_WIDTH_PERCENT.pointer_path,
                    "invalid_range_iced_results_list_width_percent",
                    format!(
                        "Iced Results list width percent must be between {ICED_RESULTS_LIST_WIDTH_PERCENT_MIN} and {ICED_RESULTS_LIST_WIDTH_PERCENT_MAX}"
                    ),
                ));
            }
        }
        if let Some(value) = update.managed_game {
            match parse_managed_game(&value) {
                Some(value) => fields.push(UserSettingsUpdateField::ManagedGame(value)),
                None => diagnostics.push(UpdateDiagnostic::for_field(
                    MANAGED_GAME.pointer_path,
                    "invalid_enum_managed_game",
                    "Managed Game must be Fallout 4, Fallout 4 VR, Skyrim SE, or Starfield",
                )),
            }
        }
        if let Some(value) = update.game_version_selection {
            match GameVersionSelection::parse_canonical(&value) {
                Some(value) => {
                    fields.push(UserSettingsUpdateField::GameVersionSelection(value));
                }
                None => diagnostics.push(UpdateDiagnostic::for_field(
                    GAME_VERSION.pointer_path,
                    "invalid_enum_game_version",
                    "Game Version must be auto, Original, NextGen, AnniversaryEdition, or VR",
                )),
            }
        }
        validate_optional_path_update(
            update.game_root,
            GAME_FOLDER_PATH.pointer_path,
            "invalid_path_game_root",
            "Game Folder Path must be empty or an absolute path",
            UserSettingsUpdateField::GameRoot,
            &mut fields,
            &mut diagnostics,
        );
        validate_optional_path_update(
            update.game_executable,
            GAME_EXE_PATH.pointer_path,
            "invalid_path_game_executable",
            "Game EXE Path must be empty or an absolute path",
            UserSettingsUpdateField::GameExecutable,
            &mut fields,
            &mut diagnostics,
        );
        validate_optional_path_update(
            update.documents_root,
            DOCUMENTS_FOLDER_PATH.pointer_path,
            "invalid_path_documents_root",
            "Documents Folder Path must be empty or an absolute path",
            UserSettingsUpdateField::DocumentsRoot,
            &mut fields,
            &mut diagnostics,
        );
        validate_optional_path_update(
            update.ini_folder,
            INI_FOLDER_PATH.pointer_path,
            "invalid_path_ini_folder",
            "INI Folder Path must be empty or an absolute path",
            UserSettingsUpdateField::IniFolder,
            &mut fields,
            &mut diagnostics,
        );
        validate_optional_path_update(
            update.mods_folder,
            MODS_FOLDER_PATH.pointer_path,
            "invalid_path_mods_folder",
            "MODS Folder Path must be empty or an absolute path",
            UserSettingsUpdateField::ModsFolder,
            &mut fields,
            &mut diagnostics,
        );
        if let Some(value) = update.fcx_mode {
            fields.push(UserSettingsUpdateField::FcxMode(value));
        }
        if let Some(value) = update.simplify_logs {
            fields.push(UserSettingsUpdateField::SimplifyLogs(value));
        }
        if let Some(value) = update.show_statistics {
            fields.push(UserSettingsUpdateField::ShowStatistics(value));
        }
        if let Some(value) = update.formid_value_lookup {
            fields.push(UserSettingsUpdateField::FormIdValueLookup(value));
        }
        let mut formid_databases = None;
        if let Some(value) = update.formid_databases {
            if valid_formid_databases(&value) {
                formid_databases = Some(value);
            } else {
                diagnostics.push(invalid_formid_databases_value());
            }
        }
        if let Some(save) = update.formid_databases_for_game {
            // The save rewrites the whole stored mapping, so it starts from the mapping this
            // preview is anchored to; commit's revision check keeps that base from going stale.
            let base = formid_databases
                .take()
                .unwrap_or_else(|| self.crash_log_scan_settings().formid_databases().clone());
            formid_databases =
                save_formid_databases_for_game(base, save, &mut diagnostics, &mut notices);
        }
        if let Some(value) = formid_databases {
            fields.push(UserSettingsUpdateField::FormIdDatabases(value));
        }
        if let Some(value) = update.move_unsolved_logs {
            fields.push(UserSettingsUpdateField::MoveUnsolvedLogs(value));
        }
        if let Some(value) = update.unsolved_logs_destination {
            if valid_optional_absolute_path(value.as_deref()) {
                fields.push(UserSettingsUpdateField::UnsolvedLogsDestination(value));
            } else {
                diagnostics.push(UpdateDiagnostic::for_field(
                    UNSOLVED_LOGS_DESTINATION.pointer_path,
                    "invalid_path_unsolved_logs_destination",
                    "Unsolved Logs Destination must be empty or an absolute path",
                ));
            }
        }
        if let Some(value) = update.custom_scan_input {
            if valid_optional_absolute_path(value.as_deref()) {
                fields.push(UserSettingsUpdateField::CustomScanInput(value));
            } else {
                diagnostics.push(UpdateDiagnostic::for_field(
                    SCAN_CUSTOM_PATH.pointer_path,
                    "invalid_path_custom_scan_input",
                    "SCAN Custom Path must be empty or an absolute path",
                ));
            }
        }
        validate_optional_path_update(
            update.papyrus_log_path,
            PAPYRUS_LOG_PATH.pointer_path,
            "invalid_path_papyrus_log",
            "Papyrus Log Path must be empty or an absolute path",
            UserSettingsUpdateField::PapyrusLogPath,
            &mut fields,
            &mut diagnostics,
        );
        if let Some(value) = update.max_concurrent_scans {
            if let Ok(value) = u32::try_from(value)
                && value <= 32
            {
                fields.push(UserSettingsUpdateField::MaxConcurrentScans(value));
            } else {
                diagnostics.push(UpdateDiagnostic::for_field(
                    MAX_CONCURRENT_SCANS.pointer_path,
                    "invalid_range_max_concurrent_scans",
                    "Max Concurrent Scans must be between 0 and 32",
                ));
            }
        }

        if diagnostics.is_empty() {
            UserSettingsUpdatePreview::Accepted(AcceptedUserSettingsUpdate {
                base_revision: self.revision().clone(),
                fields,
                diagnostics: notices,
                bootstrap,
            })
        } else {
            UserSettingsUpdatePreview::Rejected(diagnostics)
        }
    }
}

/// Returns the shared rejection for an empty FormID Databases game name or path.
fn invalid_formid_databases_value() -> UpdateDiagnostic {
    UpdateDiagnostic::for_field(
        FORMID_DATABASES.pointer_path,
        "invalid_value_formid_databases",
        "FormID Databases game names and path strings must not be empty",
    )
}

/// Applies one game-aware FormID database save to `databases`.
///
/// Returns the complete mapping to publish, or `None` after pushing rejection diagnostics.
/// Fallout 4 VR shares the Fallout 4 corpus (the read rule in
/// `CrashLogScanSettings::formid_databases_for_game`), so its rows are stored under `Fallout4`
/// and a legacy `Fallout4VR` key is removed with a notice; every other game replaces only the
/// rows under its own key.
fn save_formid_databases_for_game(
    mut databases: BTreeMap<String, Vec<String>>,
    save: PendingFormIdDatabaseSave,
    diagnostics: &mut Vec<UpdateDiagnostic>,
    notices: &mut Vec<UpdateDiagnostic>,
) -> Option<BTreeMap<String, Vec<String>>> {
    let game = parse_managed_game(&save.game);
    if game.is_none() {
        diagnostics.push(UpdateDiagnostic::for_field(
            FORMID_DATABASES.pointer_path,
            "invalid_enum_formid_databases_game",
            "FormID Databases can only be saved for Fallout 4, Fallout 4 VR, Skyrim SE, or Starfield",
        ));
    }
    if save.paths.iter().any(String::is_empty) {
        diagnostics.push(invalid_formid_databases_value());
    }
    let game = game.filter(|_| !save.paths.iter().any(String::is_empty))?;

    let storage_game = formid_databases_key(game);
    databases.insert(storage_game.as_str().to_string(), save.paths);
    // A game whose rows live under another game's key (Fallout 4 VR) drops its own legacy key.
    if storage_game != game && databases.remove(game.as_str()).is_some() {
        notices.push(UpdateDiagnostic::for_field(
            FORMID_DATABASES.pointer_path,
            "legacy_formid_databases_key_removed",
            "Fallout 4 VR FormID databases are saved under Fallout4; the legacy Fallout4VR \
             FormID Databases entry is removed",
        ));
    }
    Some(databases)
}

/// Validates one persisted GUI dimension without discarding other update diagnostics.
fn validate_window_dimension(
    value: i64,
    field_path: &'static str,
    code: &'static str,
    message: &'static str,
    diagnostics: &mut Vec<UpdateDiagnostic>,
) -> Option<u32> {
    match u32::try_from(value) {
        Ok(value) if value > 0 => Some(value),
        _ => {
            diagnostics.push(UpdateDiagnostic::for_field(field_path, code, message));
            None
        }
    }
}

/// Validates one optional path update and appends either its field or diagnostic.
fn validate_optional_path_update(
    value: Option<Option<String>>,
    field_path: &'static str,
    code: &'static str,
    message: &'static str,
    field: impl FnOnce(Option<String>) -> UserSettingsUpdateField,
    fields: &mut Vec<UserSettingsUpdateField>,
    diagnostics: &mut Vec<UpdateDiagnostic>,
) {
    let Some(value) = value else {
        return;
    };
    if valid_optional_absolute_path(value.as_deref()) {
        fields.push(field(value));
    } else {
        diagnostics.push(UpdateDiagnostic::for_field(field_path, code, message));
    }
}

/// Accepts native, Unix/Proton, Windows drive, and UNC forms on every build platform.
fn valid_optional_absolute_path(path: Option<&str>) -> bool {
    let Some(path) = path else {
        return true;
    };
    if path.is_empty() {
        return true;
    }

    is_absolute_user_path(path)
}
use crate::default_settings::{
    ARTICLES_TAB_HEIGHT, ARTICLES_TAB_MAXIMIZED, ARTICLES_TAB_WIDTH, AUTO_SWITCH_AFTER_SCAN,
    BACKUPS_TAB_HEIGHT, BACKUPS_TAB_MAXIMIZED, BACKUPS_TAB_WIDTH, DOCUMENTS_FOLDER_PATH, FCX_MODE,
    FORMID_DATABASES, GAME_EXE_PATH, GAME_FOLDER_PATH, GAME_VERSION, ICED_MAIN_WINDOW_HEIGHT,
    ICED_MAIN_WINDOW_MAXIMIZED, ICED_MAIN_WINDOW_WIDTH, ICED_PAPYRUS_WINDOW_HEIGHT,
    ICED_PAPYRUS_WINDOW_WIDTH, ICED_RESULTS_LIST_WIDTH_PERCENT, ICED_RESULTS_ZOOM_PERCENT,
    INI_FOLDER_PATH, MAIN_TAB_HEIGHT, MAIN_TAB_MAXIMIZED, MAIN_TAB_WIDTH, MANAGED_GAME,
    MAX_CONCURRENT_SCANS, MODS_FOLDER_PATH, MOVE_UNSOLVED_LOGS, PAPYRUS_LOG_PATH,
    RESULTS_TAB_HEIGHT, RESULTS_TAB_MAXIMIZED, RESULTS_TAB_WIDTH, SCAN_CUSTOM_PATH,
    SHOW_FORMID_VALUES, SHOW_STATISTICS, SIMPLIFY_LOGS, SettingMetadata, TUI_ACTIVE_TAB,
    TUI_RESULTS_PANEL_WIDTH, TUI_SORT_ASCENDING, UNSOLVED_LOGS_DESTINATION, UPDATE_CHECK,
    UPDATE_SOURCE,
};
