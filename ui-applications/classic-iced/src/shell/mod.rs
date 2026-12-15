//! Shared desktop shell foundation for `classic-iced`.
//!
//! Owns top-level navigation state, cross-workspace signals, blocking modal state & views,
//! persistent shell chrome view, desktop OS integrations (URLs, paths, Explorer reveal, clipboard,
//! unified file/folder pickers), and shared `User Settings` / `UI.iced` / help / timer workflows.

pub mod desktop;
pub mod modals;
pub mod modals_view;
pub mod signal;
pub mod state;
pub mod view;
pub mod workflow;
