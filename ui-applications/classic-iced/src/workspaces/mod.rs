//! Vertical workspace feature modules for `classic-iced`.
//!
//! Each stateful workspace owns its own state, pure MVU reducer (`Message` ->
//! `Outcome { effects, signals }`), Display Layout (`view`), and async/blocking workflows
//! (`workflow`). Workspaces never mutate each other or global shell chrome directly; cross-workspace
//! intents are emitted as [`crate::shell::signal::ShellSignal`] values routed by
//! [`crate::app::App`].

pub mod articles;
pub mod backups;
pub mod papyrus;
pub mod results;
pub mod scan;
pub mod settings;
pub mod updates;
