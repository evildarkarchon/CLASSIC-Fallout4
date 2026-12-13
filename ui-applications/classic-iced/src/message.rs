//! Top-level MVU messages for `classic-iced`.

use std::path::PathBuf;

use classic_resource_core::BackupType;
use classic_scangame_core::GameSetupIntakeResult;
use classic_scanlog_core::report_discovery::DiscoveredReport;
use classic_scanlog_core::scan_run::contract::LocalIgnoreRecoveryDecision;
use classic_shared_core::GameId;
use classic_update_core::{
    AppNotificationDisplayContent, YamlApplyDisplayContent, YamlRollbackDisplayContent,
};
use classic_user_settings_core::{GameVersionSelection, UpdateSource, UserSettings};
use iced::{Size, window};

use crate::state::backups::BackupTargetSnapshot;
use crate::state::papyrus::PapyrusWindowSize;
use crate::state::settings::SettingsSection;
use crate::state::shell::Workspace;
use crate::workflows::backups::BackupOperationOutcome;
use crate::workflows::game_files::GameFilesScanOutcome;
use crate::workflows::papyrus::PapyrusPollEvent;
use crate::workflows::results::FileOpenOutcome;
use crate::workflows::scan::CrashLogScanStreamEvent;
use crate::workflows::settings::SettingsCommitOutcome;
use crate::workflows::updates::YamlCheckOutcome;

/// Which Scan Locations field triggered a persistence commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanLocationField {
    StagingModsFolder,
    CustomScanFolder,
}

/// Every user interaction, keyboard shortcut, window event, and async workflow completion handled
/// by `App::reduce`.
#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & shell chrome
    NavigateTo(Workspace),
    OpenSettingsPaths,
    TopStripGameClicked,
    TopStripPapyrusClicked,
    TopStripCheckUpdatesClicked,
    ClearShellNotice(u64),

    // Scan workspace & Scan Locations
    OpenCrashLogsFolder,
    StartCrashLogScan,
    StartGameFilesScan,
    CancelActiveScan,
    OpenLatestScanSummary,
    OpenResultsFromSummary,
    StagingModsFolderChanged(String),
    StagingModsFolderSubmitted,
    BrowseStagingModsFolder,
    StagingModsFolderPicked(Option<PathBuf>),
    ClearStagingModsFolder,
    CustomScanFolderChanged(String),
    CustomScanFolderSubmitted,
    BrowseCustomScanFolder,
    CustomScanFolderPicked(Option<PathBuf>),
    ClearCustomScanFolder,
    ScanLocationPersisted {
        field: ScanLocationField,
        result: Result<UserSettings, String>,
    },

    // Targeted Crash Log Queue & drag-and-drop
    BrowseTargetedFiles,
    TargetedFilesPicked(Vec<PathBuf>),
    RemoveTargetedQueueItem(usize),
    ClearTargetedQueue,
    FlushDropAcknowledgement(u64),
    ClearQueueNotice(u64),

    // Crash Log Scan Run stream, PendingRecovery, Game Files scan & startup intake
    CrashLogScanStream(CrashLogScanStreamEvent),
    SettleLocalIgnoreRecovery(Option<LocalIgnoreRecoveryDecision>),
    GameFilesScanFinished(Result<GameFilesScanOutcome, String>),
    StartupGameSetupIntakeFinished(Result<GameSetupIntakeResult, String>),

    // Unified first-run Game Setup Intake modal
    IntakeGameRootChanged(String),
    IntakeBrowseGameRoot,
    IntakeGameRootPicked(Option<PathBuf>),
    IntakeDocsRootChanged(String),
    IntakeBrowseDocsRoot,
    IntakeDocsRootPicked(Option<PathBuf>),
    IntakeSaveSetupPaths,
    IntakeSkipForNow,
    IntakeSetupPathsSaved(Result<UserSettings, String>),

    // Modals (Informational & Decision tiers)
    OpenHelp,
    HelpLoaded(Result<String, String>),
    OpenAbout,
    OpenDegradedSettingsDetails,
    DismissModal,
    ModalBackdropClicked,
    ModalEscapePressed,
    ConfirmDecisionModal,
    CancelDecisionModal,

    // Results workspace
    ResultsSearchChanged(String),
    ResultsClearSearch,
    ResultsSelectReport(PathBuf),
    ResultsRefresh,
    ResultsDirectoryChanged,
    ResultsDiscovered {
        generation: u64,
        scanned_dirs: Vec<PathBuf>,
        reports: Vec<DiscoveredReport>,
    },
    ResultsReportLoaded {
        generation: u64,
        path: PathBuf,
        result: Result<String, String>,
    },
    ResultsRenderChunkTick(u64),
    ResultsSplitResized(u8),
    ResultsZoomIn,
    ResultsZoomOut,
    ResultsZoomReset,
    ResultsOpenFolder,
    ResultsCopyPath,
    ResultsCopyAll,
    ResultsRequestDelete,
    ResultsReportDeleted {
        path: PathBuf,
        result: Result<(), String>,
    },
    ResultsLinkClicked(String),
    ResultsFileLinkOpened(Result<FileOpenOutcome, String>),
    ClearResultsNotice(u64),

    // Settings workspace (`General`, `Scanning`, `Paths`, `Updates`)
    SettingsSelectSection(SettingsSection),
    SettingsManagedGameChanged(GameId),
    SettingsGameVersionChanged(GameVersionSelection),
    SettingsUpdateCheckToggled(bool),
    SettingsUpdateSourceChanged(UpdateSource),
    SettingsFcxModeToggled(bool),
    SettingsSimplifyLogsToggled(bool),
    SettingsShowStatisticsToggled(bool),
    SettingsFormIdLookupToggled(bool),
    SettingsMoveUnsolvedLogsToggled(bool),
    SettingsUnsolvedLogsDestChanged(String),
    SettingsBrowseUnsolvedLogsDest,
    SettingsUnsolvedLogsDestPicked(Option<PathBuf>),
    SettingsClearUnsolvedLogsDest,
    SettingsAutoSwitchAfterScanToggled(bool),
    SettingsMaxConcurrentScansChanged(u32),
    SettingsGameRootChanged(String),
    SettingsBrowseGameRoot,
    SettingsGameRootPicked(Option<PathBuf>),
    SettingsClearGameRoot,
    SettingsGameExecutableChanged(String),
    SettingsBrowseGameExecutable,
    SettingsGameExecutablePicked(Option<PathBuf>),
    SettingsClearGameExecutable,
    SettingsDocumentsRootChanged(String),
    SettingsBrowseDocumentsRoot,
    SettingsDocumentsRootPicked(Option<PathBuf>),
    SettingsClearDocumentsRoot,
    SettingsModsFolderChanged(String),
    SettingsBrowseModsFolder,
    SettingsModsFolderPicked(Option<PathBuf>),
    SettingsClearModsFolder,
    SettingsCustomScanFolderChanged(String),
    SettingsBrowseCustomScanFolder,
    SettingsCustomScanFolderPicked(Option<PathBuf>),
    SettingsClearCustomScanFolder,
    SettingsPapyrusLogPathChanged(String),
    SettingsBrowsePapyrusLogPath,
    SettingsPapyrusLogPathPicked(Option<PathBuf>),
    SettingsClearPapyrusLogPath,
    SettingsAddFormIdDatabases,
    SettingsFormIdDatabasesPicked(Vec<PathBuf>),
    SettingsRemoveFormIdDatabase(usize),
    SettingsResetToDefaults,
    SettingsDiscard,
    SettingsSave,
    SettingsSaved(SettingsCommitOutcome),
    SettingsReloadLatest,
    SettingsReloaded(Result<UserSettings, String>),

    // Dirty Settings Guard Decision modal
    DirtyGuardSaveAndLeave,
    DirtyGuardDiscard,
    DirtyGuardStay,

    // App Update Notifications & YAML Data Update Channel
    CheckAppUpdatesManual,
    AppUpdatesChecked {
        request_id: u64,
        is_manual: bool,
        display: AppNotificationDisplayContent,
    },
    DismissAppUpdateBanner,
    YamlDataCheck,
    YamlDataChecked(YamlCheckOutcome),
    YamlDataRequestApply,
    YamlDataApplied(YamlApplyDisplayContent),
    YamlDataRequestRollback,
    YamlDataRolledBack(YamlRollbackDisplayContent),

    // Backups workspace
    BackupsOpenFolder,
    BackupsRefreshed {
        generation: u64,
        snapshots: [BackupTargetSnapshot; 4],
    },
    BackupsRequestCreate(BackupType),
    BackupsRequestRestore(BackupType),
    BackupsRequestRemove(BackupType),
    BackupsOperationFinished(BackupOperationOutcome),

    // Detached Papyrus Monitor window
    PapyrusWindowOpened(window::Id),
    PapyrusPollEvent(PapyrusPollEvent),
    PapyrusStopMonitoring,
    PapyrusOpenSettingsPaths,
    PapyrusCloseGeometryCollected {
        window_id: window::Id,
        width: u32,
        height: u32,
    },
    PapyrusWindowSizePersisted {
        size: PapyrusWindowSize,
        result: Result<Option<UserSettings>, String>,
    },

    // Focus traversal & global keyboard shortcuts
    FocusNextWidget,
    FocusPreviousWidget,
    ShortcutOpenSettings,
    ShortcutResultsFocusSearch,
    ShortcutResultsRefresh,
    ShortcutResultsZoomIn,
    ShortcutResultsZoomOut,
    ShortcutResultsZoomReset,

    // Desktop actions (URLs, paths, Explorer reveal, clipboard)
    OpenExternalUrl(String),
    OpenPath(PathBuf),
    RevealPath(PathBuf),
    CopyToClipboard {
        label: String,
        text: String,
    },
    ClipboardWritten {
        label: String,
        generation: u64,
        result: Result<(), String>,
    },
    ClearClipboardFeedback(u64),
    DesktopActionFinished(Result<(), String>),

    // Window lifecycle, drag-and-drop hover clearing & single-instance focus signaling
    MainWindowOpened(window::Id),
    WindowResized(window::Id, Size),
    WindowMaximizedObserved(window::Id, bool),
    WindowCloseRequested(window::Id),
    WindowFileHovered(window::Id),
    WindowFilesHoveredLeft(window::Id),
    WindowFileDropped(window::Id, PathBuf),
    WindowUnfocused(window::Id),
    WindowMousePressed,
    CloseGeometryCollected {
        maximized: bool,
        width: u32,
        height: u32,
    },
    CloseAllGeometryCollected {
        maximized: bool,
        width: u32,
        height: u32,
        papyrus_width: u32,
        papyrus_height: u32,
    },
    IcedStatePersisted(Result<(), String>),
    FocusMainWindow,
}
