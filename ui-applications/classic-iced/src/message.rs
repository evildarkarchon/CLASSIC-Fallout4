//! Top-level MVU messages for `classic-iced`.

use std::path::PathBuf;

use iced::{Size, window};

use crate::state::shell::Workspace;

/// Every user interaction, keyboard shortcut, window event, and async workflow completion handled
/// by `App::reduce`.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    // Navigation & shell chrome
    NavigateTo(Workspace),
    TopStripGameClicked,
    TopStripPapyrusClicked,
    TopStripCheckUpdatesClicked,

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

    // Window lifecycle & single-instance focus signaling
    MainWindowOpened(window::Id),
    WindowResized(window::Id, Size),
    WindowMaximizedObserved(window::Id, bool),
    WindowCloseRequested(window::Id),
    CloseGeometryCollected {
        maximized: bool,
        width: u32,
        height: u32,
    },
    IcedStatePersisted(Result<(), String>),
    FocusMainWindow,
}
