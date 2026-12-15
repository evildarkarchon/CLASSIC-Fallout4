//! Top-level MVU messages for `classic-iced`.
//!
//! Workspace-local interactions live inside each vertical module under `crate::workspaces::*`.
//! This enum carries only shell-owned interactions, window/lifecycle events, global shortcuts,
//! blocking modal controls, desktop actions, and one scoped wrapper per stateful workspace.

use std::path::PathBuf;

use classic_scangame_core::GameSetupIntakeResult;
use classic_user_settings_core::UserSettings;
use iced::{Size, window};

use crate::shell::signal::SettingsSection;
use crate::shell::state::Workspace;
use crate::workspaces::{backups, papyrus, results, scan, settings, updates};

/// Top-level MVU message routed by [`crate::app::App::reduce`].
#[derive(Debug, Clone)]
pub enum Message {
    // Scoped vertical workspace messages
    Scan(scan::Message),
    Results(results::Message),
    Settings(settings::Message),
    Updates(updates::Message),
    Backups(backups::Message),
    Papyrus(papyrus::Message),

    // Navigation & shell chrome
    NavigateTo(Workspace),
    OpenSettingsSection(SettingsSection),
    ClearShellNotice(u64),

    // Unified first-run Game Setup Intake modal
    StartupGameSetupIntakeFinished(Result<GameSetupIntakeResult, String>),
    IntakeGameRootChanged(String),
    IntakeBrowseGameRoot,
    IntakeGameRootPicked(Option<PathBuf>),
    IntakeDocsRootChanged(String),
    IntakeBrowseDocsRoot,
    IntakeDocsRootPicked(Option<PathBuf>),
    IntakeSaveSetupPaths,
    IntakeSkipForNow,
    IntakeSetupPathsSaved(Result<Box<UserSettings>, String>),

    // Blocking modals (Informational & Decision tiers)
    OpenHelp,
    HelpLoaded(Result<String, String>),
    OpenAbout,
    OpenDegradedSettingsDetails,
    DismissModal,
    ModalBackdropClicked,
    ModalEscapePressed,
    ConfirmDecisionModal,
    CancelDecisionModal,
    DirtyGuardSaveAndLeave,
    DirtyGuardDiscard,
    DirtyGuardStay,

    // Focus traversal & global keyboard shortcuts
    FocusNextWidget,
    FocusPreviousWidget,
    ShortcutOpenSettings,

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

    // Window lifecycle, drag-and-drop & single-instance focus signaling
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
