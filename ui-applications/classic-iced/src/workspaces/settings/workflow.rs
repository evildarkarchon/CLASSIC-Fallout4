//! Imperative execution bridge for [`crate::workspaces::settings::Effect`].
//!
//! Delegates all `User Settings` commits and reloads to `crate::shell::workflow` (zero duplicated
//! ADR-0004 commit choreography) and all native OS dialogs to `crate::shell::desktop::pick_dialog_task`.

use iced::Task;

use crate::shell::desktop::{PickerRequest, pick_dialog_task};
use crate::shell::workflow::{commit_user_settings_update_task, reload_user_settings_task};
use crate::workspaces::settings::{Effect, Message};

/// Primary file filter label for FormID database multi-selection dialogs.
pub const FORMID_DATABASE_FILTER_NAME: &str = "Database Files (*.db, *.sqlite)";

/// Primary file extensions accepted by the FormID database multi-selection dialog.
pub const FORMID_DATABASE_EXTENSIONS: &[&str] = &["db", "sqlite"];

/// Builds the [`PickerRequest`] corresponding to a Settings picker [`Effect`], or returns `None`
/// for non-picker effects.
#[must_use]
pub fn picker_request_for_effect(effect: &Effect) -> Option<PickerRequest> {
    match effect {
        Effect::PickFolder {
            title, initial_dir, ..
        } => Some(PickerRequest::folder(title.clone(), initial_dir.clone())),
        Effect::PickFile {
            title,
            initial_dir,
            filter_name,
            extensions,
            ..
        } => Some(PickerRequest::single_file(
            title.clone(),
            initial_dir.clone(),
            filter_name,
            extensions,
        )),
        Effect::PickFormIdDatabases {
            title, initial_dir, ..
        } => Some(PickerRequest::multiple_files(
            title.clone(),
            initial_dir.clone(),
            FORMID_DATABASE_FILTER_NAME,
            FORMID_DATABASE_EXTENSIONS,
        )),
        Effect::CommitSettings { .. } | Effect::ReloadSettings { .. } => None,
    }
}

/// Executes a single Settings workspace [`Effect`] on the shared Tokio runtime via `shell`.
pub fn execute(effect: Effect) -> Task<Message> {
    match effect {
        Effect::PickFolder {
            target,
            window_id,
            title,
            initial_dir,
        } => pick_dialog_task(
            window_id,
            PickerRequest::folder(title, initial_dir),
            move |result| Message::FolderPicked {
                target,
                path: result.into_single(),
            },
        ),
        Effect::PickFile {
            target,
            window_id,
            title,
            initial_dir,
            filter_name,
            extensions,
        } => pick_dialog_task(
            window_id,
            PickerRequest::single_file(title, initial_dir, filter_name, extensions),
            move |result| Message::FilePicked {
                target,
                path: result.into_single(),
            },
        ),
        Effect::PickFormIdDatabases {
            window_id,
            title,
            initial_dir,
        } => pick_dialog_task(
            window_id,
            PickerRequest::multiple_files(
                title,
                initial_dir,
                FORMID_DATABASE_FILTER_NAME,
                FORMID_DATABASE_EXTENSIONS,
            ),
            |result| Message::FormIdDatabasesPicked(result.into_multiple()),
        ),
        Effect::CommitSettings {
            classic_root,
            base_settings,
            update,
        } => {
            commit_user_settings_update_task(classic_root, *base_settings, *update, Message::Saved)
        }
        Effect::ReloadSettings { classic_root } => {
            reload_user_settings_task(classic_root, |res| Message::Reloaded(res.map(Box::new)))
        }
    }
}

#[cfg(test)]
#[path = "workflow_tests.rs"]
mod tests;
