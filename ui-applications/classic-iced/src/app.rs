//! Top-level MVU application state, pure `App::reduce -> Vec<Effect>`, thin `App::execute`,
//! subscriptions, and multi-window view dispatch.

use std::path::PathBuf;
use std::time::Duration;

use classic_user_settings_core::{
    Revision, UserSettings, UserSettingsFrontendTransitionOutcome, UserSettingsUpdate,
};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{image, operation};
use iced::{Element, Event, Size, Subscription, Task, Theme, event, window};

use crate::assets;
use crate::message::Message;
use crate::single_instance;
use crate::state::modals::{ActiveModal, DecisionKind, HelpModalContent};
use crate::state::shell::{
    MIN_MAIN_WINDOW_HEIGHT, MIN_MAIN_WINDOW_WIDTH, MainWindowGeometry, ShellState, Workspace,
};
use crate::theme;
use crate::views::{modals, shell};
use crate::widgets::modal::modal_overlay;
use crate::workflows::{desktop, timers};

/// Duration `"Copied!"` feedback remains visible before auto-clearing.
const CLIPBOARD_FEEDBACK_CLEAR_DELAY: Duration = Duration::from_millis(1500);

/// Pure side-effect intents emitted by [`App::reduce`] and executed by [`App::execute`].
///
/// Keeping side effects as inspectable data lets unit tests deterministically assert exact
/// workflow, desktop, window, and persistence intents without opaque `Task`s or OS popups.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    FocusMainWindow(window::Id),
    QueryWindowMaximized(window::Id),
    CollectCloseGeometry(window::Id),
    PersistIcedMainWindow {
        classic_root: PathBuf,
        revision: Revision,
        maximized: bool,
        width: u32,
        height: u32,
    },
    LoadHelpText {
        bundled_dir: PathBuf,
    },
    OpenExternalUrl(String),
    OpenPath(PathBuf),
    RevealPath(PathBuf),
    WriteClipboard {
        label: String,
        text: String,
        generation: u64,
    },
    ScheduleClipboardClear {
        generation: u64,
    },
    FocusNextWidget,
    FocusPreviousWidget,
    Exit,
}

/// Root MVU state for the `classic-iced` daemon.
pub struct App {
    pub classic_root: PathBuf,
    pub settings: UserSettings,
    pub shell: ShellState,
    pub active_modal: Option<ActiveModal>,
    pub cached_help_text: Option<String>,
    focus_pipe_name: Option<String>,
    logo_handle: Option<image::Handle>,
}

impl App {
    /// Builds the initial `App` state and returns the `window::open` task for the main window.
    pub fn boot(
        classic_root: PathBuf,
        settings: UserSettings,
        focus_pipe_name: Option<String>,
    ) -> (Self, Task<Message>) {
        let shell_state = ShellState::from_settings(&settings);
        let initial_window_settings = Self::build_main_window_settings(&shell_state);

        let (main_id, open_task) = window::open(initial_window_settings);

        let mut app = Self {
            classic_root,
            settings,
            shell: shell_state,
            active_modal: None,
            cached_help_text: None,
            focus_pipe_name,
            logo_handle: assets::logo_image_handle(),
        };
        app.shell.main_window_id = Some(main_id);

        (app, open_task.map(Message::MainWindowOpened))
    }

    /// Constructs an `App` for headless unit and `iced_test::Simulator` tests without spawning
    /// OS windows or binding named pipes.
    pub fn new_for_testing(classic_root: PathBuf, settings: UserSettings) -> Self {
        let mut shell_state = ShellState::from_settings(&settings);
        shell_state.main_window_id = Some(window::Id::unique());

        Self {
            classic_root,
            settings,
            shell: shell_state,
            active_modal: None,
            cached_help_text: None,
            focus_pipe_name: None,
            logo_handle: assets::logo_image_handle(),
        }
    }

    /// Constructs Iced `window::Settings` for the main window from restored `UI.iced` state.
    pub fn build_main_window_settings(shell: &ShellState) -> window::Settings {
        let clamped = MainWindowGeometry::clamped(
            shell.main_window_maximized,
            shell.main_window_normal_size.0,
            shell.main_window_normal_size.1,
        );
        window::Settings {
            size: Size::new(clamped.width as f32, clamped.height as f32),
            min_size: Some(Size::new(
                MIN_MAIN_WINDOW_WIDTH as f32,
                MIN_MAIN_WINDOW_HEIGHT as f32,
            )),
            maximized: clamped.maximized,
            icon: assets::window_icon(),
            exit_on_close_request: false,
            ..window::Settings::default()
        }
    }

    /// Returns the main window's Iced [`window::Id`].
    pub fn main_window_id(&self) -> Option<window::Id> {
        self.shell.main_window_id
    }

    /// Returns the title for `window_id`.
    pub fn title(&self, _window_id: window::Id) -> String {
        format!("CLASSIC — {}", self.shell.active_workspace.label())
    }

    /// Returns the custom Variant A — Command Workbench theme.
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        theme::workbench_theme()
    }

    /// Pure state transition function returning explicit [`Effect`] intents.
    pub fn reduce(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::NavigateTo(workspace) => {
                if self.shell.yaml_update_in_flight && workspace != self.shell.active_workspace {
                    self.shell.bottom_status_text =
                        "Navigation is locked while a YAML Data update is in progress.".to_string();
                    return Vec::new();
                }
                self.shell.active_workspace = workspace;
                Vec::new()
            }
            Message::TopStripGameClicked | Message::TopStripCheckUpdatesClicked => {
                if !self.shell.yaml_update_in_flight {
                    self.shell.active_workspace = Workspace::Settings;
                }
                Vec::new()
            }
            Message::TopStripPapyrusClicked => {
                self.shell.papyrus_active = !self.shell.papyrus_active;
                Vec::new()
            }

            Message::OpenHelp => {
                if let Some(cached) = self.cached_help_text.clone() {
                    self.active_modal = Some(ActiveModal::Help {
                        content: HelpModalContent::Loaded(cached),
                    });
                    return Vec::new();
                }
                self.active_modal = Some(ActiveModal::Help {
                    content: HelpModalContent::Loading,
                });
                let bundled_dir = self.classic_root.join("CLASSIC Data").join("databases");
                vec![Effect::LoadHelpText { bundled_dir }]
            }
            Message::HelpLoaded(result) => {
                match result {
                    Ok(text) => {
                        self.cached_help_text = Some(text.clone());
                        if matches!(self.active_modal, Some(ActiveModal::Help { .. })) {
                            self.active_modal = Some(ActiveModal::Help {
                                content: HelpModalContent::Loaded(text),
                            });
                        }
                    }
                    Err(err) => {
                        if matches!(self.active_modal, Some(ActiveModal::Help { .. })) {
                            self.active_modal = Some(ActiveModal::Help {
                                content: HelpModalContent::Error(err),
                            });
                        }
                    }
                }
                Vec::new()
            }
            Message::OpenAbout => {
                self.active_modal = Some(ActiveModal::About);
                Vec::new()
            }
            Message::OpenDegradedSettingsDetails => {
                self.active_modal = Some(ActiveModal::DegradedSettingsDiagnostics);
                Vec::new()
            }
            Message::DismissModal => {
                self.active_modal = None;
                Vec::new()
            }
            Message::ModalBackdropClicked => {
                if self
                    .active_modal
                    .as_ref()
                    .is_some_and(ActiveModal::dismisses_on_backdrop)
                {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::ModalEscapePressed => {
                // Both Informational dismissal and Decision safe-cancel map Escape to closing
                // the active modal without taking any destructive/durable action.
                if self.active_modal.is_some() {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::CancelDecisionModal => {
                if matches!(self.active_modal, Some(ActiveModal::Decision { .. })) {
                    self.active_modal = None;
                }
                Vec::new()
            }
            Message::ConfirmDecisionModal => {
                let Some(ActiveModal::Decision { kind, .. }) = self.active_modal.take() else {
                    return Vec::new();
                };
                match kind {
                    DecisionKind::CancelActiveWorkAndExit => {
                        self.shell.is_scanning = false;
                        self.shell.shutting_down = true;
                        match self.shell.main_window_id {
                            Some(id) => vec![Effect::CollectCloseGeometry(id)],
                            None => vec![Effect::Exit],
                        }
                    }
                }
            }

            Message::FocusNextWidget => vec![Effect::FocusNextWidget],
            Message::FocusPreviousWidget => vec![Effect::FocusPreviousWidget],
            Message::ShortcutOpenSettings => {
                // Global workspace shortcuts are suppressed whenever any blocking modal is open.
                if self.active_modal.is_some() || self.shell.yaml_update_in_flight {
                    return Vec::new();
                }
                self.shell.active_workspace = Workspace::Settings;
                Vec::new()
            }

            Message::OpenExternalUrl(url) => vec![Effect::OpenExternalUrl(url)],
            Message::OpenPath(path) => vec![Effect::OpenPath(path)],
            Message::RevealPath(path) => vec![Effect::RevealPath(path)],
            Message::CopyToClipboard { label, text } => {
                self.shell.clipboard_generation = self.shell.clipboard_generation.wrapping_add(1);
                vec![Effect::WriteClipboard {
                    label,
                    text,
                    generation: self.shell.clipboard_generation,
                }]
            }
            Message::ClipboardWritten {
                label,
                generation,
                result,
            } => {
                if generation != self.shell.clipboard_generation {
                    return Vec::new();
                }
                match result {
                    Ok(()) => {
                        self.shell.clipboard_feedback =
                            Some(crate::state::shell::ClipboardFeedback {
                                generation,
                                label: label.clone(),
                                is_error: false,
                                message: format!("{label} copied!"),
                            });
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Clipboard write failed");
                        self.shell.clipboard_feedback =
                            Some(crate::state::shell::ClipboardFeedback {
                                generation,
                                label,
                                is_error: true,
                                message: err,
                            });
                    }
                }
                vec![Effect::ScheduleClipboardClear { generation }]
            }
            Message::ClearClipboardFeedback(generation) => {
                if self
                    .shell
                    .clipboard_feedback
                    .as_ref()
                    .is_some_and(|fb| fb.generation == generation)
                {
                    self.shell.clipboard_feedback = None;
                }
                Vec::new()
            }
            Message::DesktopActionFinished(result) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Desktop shell action failed");
                    self.shell.bottom_status_text = err;
                }
                Vec::new()
            }

            Message::MainWindowOpened(id) => {
                self.shell.main_window_id = Some(id);
                Vec::new()
            }
            Message::WindowResized(id, size) => {
                if self.shell.main_window_id == Some(id) {
                    self.shell.record_resized(size.width, size.height);
                    return vec![Effect::QueryWindowMaximized(id)];
                }
                Vec::new()
            }
            Message::WindowMaximizedObserved(id, maximized) => {
                if self.shell.main_window_id == Some(id) {
                    self.shell.record_maximized(maximized);
                }
                Vec::new()
            }
            Message::WindowCloseRequested(id) => {
                if self.shell.main_window_id != Some(id) {
                    return Vec::new();
                }
                if self.shell.yaml_update_in_flight {
                    self.shell.bottom_status_text =
                        "Cannot close while a YAML Data update is in progress.".to_string();
                    return Vec::new();
                }
                if self.shell.shutting_down {
                    return Vec::new();
                }
                if self.shell.is_scanning {
                    self.active_modal = Some(ActiveModal::Decision {
                        kind: DecisionKind::CancelActiveWorkAndExit,
                        title: "Cancel active scan and exit?".to_string(),
                        body: "A scan is currently running. Confirming will cancel it cleanly before exiting."
                            .to_string(),
                        confirm_label: "Cancel Scan & Exit".to_string(),
                        cancel_label: "Keep Running".to_string(),
                    });
                    return Vec::new();
                }
                self.shell.shutting_down = true;
                vec![Effect::CollectCloseGeometry(id)]
            }
            Message::CloseGeometryCollected {
                maximized,
                width,
                height,
            } => {
                let final_geom = self.shell.resolve_close_geometry(maximized, width, height);
                if self
                    .shell
                    .should_persist_main_window(&self.settings, final_geom)
                {
                    vec![Effect::PersistIcedMainWindow {
                        classic_root: self.classic_root.clone(),
                        revision: self.settings.revision().clone(),
                        maximized: final_geom.maximized,
                        width: final_geom.width,
                        height: final_geom.height,
                    }]
                } else {
                    vec![Effect::Exit]
                }
            }
            Message::IcedStatePersisted(result) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Failed to persist UI.iced window geometry on close");
                }
                vec![Effect::Exit]
            }
            Message::FocusMainWindow => match self.shell.main_window_id {
                Some(id) => vec![Effect::FocusMainWindow(id)],
                None => Vec::new(),
            },
        }
    }

    /// Thin imperative shell converting pure [`Effect`] values into Iced [`Task`]s.
    pub fn execute(&self, effect: Effect) -> Task<Message> {
        match effect {
            Effect::FocusMainWindow(id) => {
                Task::batch([window::minimize(id, false), window::gain_focus(id)])
            }
            Effect::QueryWindowMaximized(id) => window::is_maximized(id)
                .map(move |maximized| Message::WindowMaximizedObserved(id, maximized)),
            Effect::CollectCloseGeometry(id) => window::is_maximized(id).then(move |maximized| {
                window::size(id).map(move |size| Message::CloseGeometryCollected {
                    maximized,
                    width: size.width.round().max(0.0) as u32,
                    height: size.height.round().max(0.0) as u32,
                })
            }),
            Effect::PersistIcedMainWindow {
                classic_root,
                revision,
                maximized,
                width,
                height,
            } => Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let update = UserSettingsUpdate::new()
                            .with_iced_main_window(maximized, width, height);
                        match UserSettings::commit_iced_state_transition(
                            &classic_root,
                            &revision,
                            update,
                        ) {
                            Ok(UserSettingsFrontendTransitionOutcome::Committed { .. }) => Ok(()),
                            Ok(UserSettingsFrontendTransitionOutcome::Conflict { .. }) => Err(
                                "UI.iced persistence skipped due to concurrent settings edit"
                                    .to_string(),
                            ),
                            Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics }) => {
                                let detail = diagnostics
                                    .into_iter()
                                    .map(|d| format!("[{}] {}", d.code(), d.message()))
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                Err(format!("UI.iced transition rejected: {detail}"))
                            }
                            Err(err) => Err(err.to_string()),
                        }
                    })
                    .await
                    .unwrap_or_else(|err| Err(format!("UI.iced persistence worker failed: {err}")))
                },
                Message::IcedStatePersisted,
            ),
            Effect::LoadHelpText { bundled_dir } => Task::perform(
                async move {
                    classic_config_core::load_help_popup_main_with_bundled_dir(Some(&bundled_dir))
                        .await
                        .map_err(|err| err.to_string())
                },
                Message::HelpLoaded,
            ),
            Effect::OpenExternalUrl(url) => {
                desktop::open_https_url_task(url, Message::DesktopActionFinished)
            }
            Effect::OpenPath(path) => desktop::open_path_task(path, Message::DesktopActionFinished),
            Effect::RevealPath(path) => {
                desktop::reveal_path_task(path, Message::DesktopActionFinished)
            }
            Effect::WriteClipboard {
                label,
                text,
                generation,
            } => desktop::write_clipboard_task(text, move |result| Message::ClipboardWritten {
                label,
                generation,
                result,
            }),
            Effect::ScheduleClipboardClear { generation } => timers::delay_task(
                CLIPBOARD_FEEDBACK_CLEAR_DELAY,
                Message::ClearClipboardFeedback(generation),
            ),
            Effect::FocusNextWidget => operation::focus_next(),
            Effect::FocusPreviousWidget => operation::focus_previous(),
            Effect::Exit => iced::exit(),
        }
    }

    /// Iced MVU update hook: runs pure [`App::reduce`] and batches the resulting [`Effect`] tasks.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let effects = self.reduce(message);
        if effects.is_empty() {
            return Task::none();
        }
        Task::batch(effects.into_iter().map(|effect| self.execute(effect)))
    }

    /// Active runtime subscriptions (window events, keyboard shortcuts, single-instance pipe).
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            window::close_requests().map(Message::WindowCloseRequested),
            event::listen_with(handle_keyboard_event),
            single_instance::focus_signal_subscription(self.focus_pipe_name.clone())
                .map(|()| Message::FocusMainWindow),
        ])
    }

    /// Renders the view for `window_id`.
    pub fn view(&self, _window_id: window::Id) -> Element<'_, Message> {
        let base = shell::view_shell(&self.shell, &self.settings, self.logo_handle.as_ref());

        if let Some(modal) = &self.active_modal {
            let card = modals::view_modal(modal, &self.settings, self.logo_handle.as_ref());
            return modal_overlay(base, card, modal.tier(), Message::ModalBackdropClicked);
        }

        base
    }
}

/// Pure function pointer for `iced::event::listen_with` translating keyboard events into
/// `Message`s (modal gating happens deterministically in [`App::reduce`]).
fn handle_keyboard_event(
    event: Event,
    status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    if status == event::Status::Captured {
        return None;
    }

    let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event else {
        return None;
    };

    match key.as_ref() {
        Key::Named(Named::Escape) => Some(Message::ModalEscapePressed),
        Key::Named(Named::Tab) => {
            if modifiers.shift() {
                Some(Message::FocusPreviousWidget)
            } else {
                Some(Message::FocusNextWidget)
            }
        }
        Key::Character(",") if modifiers.command() && !modifiers.alt() => {
            Some(Message::ShortcutOpenSettings)
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
