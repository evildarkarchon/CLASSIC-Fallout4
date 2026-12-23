//! Crash Log Scan Run Display Content and live progress tracking.
//!
//! This crate decides *what a Crash Log Scan Run says* and *how its monotonic phase-weighted
//! progress advances*. It turns a run result, a single run event, a run-wide infrastructure
//! failure, a resume failure, or the diagnostics a Crash Log Scan Launch reported
//! ([`render_launch_diagnostics`]) into an ordered sequence of [`DisplayLine`]s, and tracks
//! concurrent per-log progress through [`ScanProgressTracker`]. Each line is a [`DisplaySeverity`]
//! plus an ordered list of typed [`DisplaySegment`]s, so a frontend can style a path as a
//! clickable link or emphasise a number without re-deciding the words around it. It also renders
//! the one interactive surface a run has — the Local Ignore [`RecoveryPrompt`], whose decisions
//! each carry their own availability so a frontend cannot offer one that would fail.
//!
//! Frontends keep Display Layout: what order to show lines in, what to group, what to
//! colour, what to truncate, which widget to use, and which key or button offers a choice.
//! They lose only the ability to invent or reword what the run says. `GLOSSARY.md` defines
//! Display Content and Display Layout; `docs/adr/0007-rust-owns-crash-log-scan-run-display-content.md`
//! records the decision.
//!
//! # Core never interpolates
//!
//! Counts, paths, and names stay typed segment payloads and are never spliced into a
//! sentence. A count arrives with its singular or plural noun already resolved, so no
//! adapter re-decides pluralization and no user reads "1 logs". This is also what keeps
//! translation from being a rewrite later, though CLASSIC stays single-language and this
//! crate builds no message catalogue, locale plumbing, or runtime language selection.
//!
//! # Take the pending recovery out first
//!
//! Every entry point borrows, because a [`RunResult`](classic_scanlog_core::scan_run::contract::RunResult)
//! is not clonable — a paused run privately retains a one-shot Crash Log Scan Run
//! Continuation. Take the pending recovery out of the result **before** rendering; see
//! [`render_run_result`]. [`take_pending_recovery`] is the way to take it: it returns a
//! [`PendingRecoveryWithPrompt`] that bundles the pending recovery with the recovery prompt this
//! crate renders, which is the one pending-recovery object every binding hands its frontends.
//!
//! # Rules an adapter must follow
//!
//! 1. Concatenate a line's segments in order, applying per-kind styling. Never reorder
//!    within a line.
//! 2. Reorder, group, or omit whole lines freely.
//! 3. Never call `Vocabulary::label()` for anything already carried in a
//!    [`DisplaySegment::Label`]. Direct label calls stay correct only where the adapter
//!    renders a domain enum outside a display line.
//! 4. Never re-decide a [`DisplaySegment::Count`]'s noun. Print `value`, then `noun`.
//! 5. Keep Vocabulary Tokens in structured, machine-readable output. Display Content is for
//!    humans and never appears in a payload a consumer matches on.
//! 6. Never offer a [`RecoveryDecisionDescription`] whose `available` is false. The fact
//!    travels attached to the decision precisely so honouring it takes no separate lookup.
//!
//! # Dependency direction
//!
//! This crate depends on `classic-scanlog-core`, `classic-scan-launch`, and
//! `classic-vocabulary`, one way only (ADR-0033). Neither `classic-scanlog-core` nor
//! `classic-scan-launch` depends on this crate, and `classic-config-core` and
//! `classic-user-settings-core` stay out of both `[dependencies]` and `[dev-dependencies]`
//! (enforced by `tests/dependency_boundary.rs`). It remains a separate crate rather than a
//! module inside the scanlog core crate even now that `classic-scanlog-core`'s intra-crate
//! `scan_run` cycle has been resolved: being a separate crate makes the one-way edge
//! something Cargo enforces rather than something a reviewer has to notice.
//!
//! # Consumers
//!
//! `classic-tui` renders from this crate. It depends on it directly, with no binding seam in
//! the way, which is why it migrated first: it proves the segment model before any DTO
//! exists. The bridge and native CLI and the Qt GUI follow.

mod display;
mod launch;
mod pending;
mod progress;
mod recovery;
mod render;
mod report_markdown;

pub use display::{
    DisplayLine, DisplaySegment, DisplaySeverity, format_event_status, format_headline,
    format_lines_plain, format_segments_plain,
};
pub use launch::{render_launch_diagnostic, render_launch_diagnostics};
pub use pending::{PendingRecoveryWithPrompt, take_pending_recovery};
pub use progress::ScanProgressTracker;
pub use recovery::{RecoveryDecisionDescription, RecoveryPrompt, render_local_ignore_recovery};
pub use render::{
    render_discovery_rejections, render_event, render_infrastructure_error,
    render_installed_yaml_data, render_installed_yaml_data_warning,
    render_observer_delivery_failure, render_resume_error, render_run_result, render_setup_result,
};
pub use report_markdown::normalize_report_content;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
