//! CLASSIC Update Core — Deep first-party update channels for CLASSIC.
//!
//! This crate owns both first-party update channels in pure Rust:
//!
//! 1. **App Update Notification** — payload-free binary release notifications
//!    with validated `https://` CTA guidance (never binary auto-download or
//!    auto-update).
//! 2. **YAML Data Update Channel** — manual, user-reviewed check, apply (gated
//!    by an immutable [`YamlDataUpdateApproval`]), and synchronous one-step
//!    rollback for curated YAML Data.
//!
//! # Two-Tier Interface
//!
//! - **Tier 1 (production defaults)** — zero-setup free functions
//!   ([`check_app_updates`], [`check_yaml_data_updates`],
//!   [`apply_yaml_data_updates`], [`rollback_yaml_data_updates`],
//!   [`yaml_rollback_confirmation`]) backed by a shared pooled HTTP client and
//!   OS local app-data caching.
//! - **Tier 2 (custom override seam)** — [`UpdateChannel::custom`] with
//!   [`UpdateOverrides`] for local HTTP test servers or alternate mirrors
//!   without mutating process environment variables or reading ambient
//!   credentials.
//!
//! # Examples
//!
//! ```rust,no_run
//! use std::path::Path;
//! use classic_update_core::{
//!     AppUpdateOutcome, check_app_updates, check_yaml_data_updates,
//!     apply_yaml_data_updates, rollback_yaml_data_updates,
//! };
//!
//! # async fn example() {
//! let app = check_app_updates("9.2.0").await;
//! if app.outcome == AppUpdateOutcome::UpdateAvailable {
//!     println!("{}", app.display.headline);
//! }
//!
//! let check = check_yaml_data_updates(Path::new("/path/to/CLASSIC"), true).await;
//! if let Some(approval) = check.approval {
//!     let applied = apply_yaml_data_updates(Path::new("/path/to/CLASSIC"), true, &approval).await;
//!     println!("{}", applied.display.headline);
//! }
//!
//! let rolled_back = rollback_yaml_data_updates();
//! println!("{}", rolled_back.display.headline);
//! # }
//! ```

pub mod channel;
pub mod contract;
pub mod display;
pub mod error;

pub(crate) mod clock;
pub(crate) mod github;
pub(crate) mod manifest_fetch;
pub(crate) mod notification;
pub(crate) mod notification_cache;
pub(crate) mod yaml_update;

// Tier-1 zero-setup production defaults & Tier-2 custom override seam
pub use channel::{
    AppUpdateCheck, AppUpdateOutcome, NotificationCacheOverride, UpdateCacheOverride,
    UpdateChannel, UpdateOverrides, YamlApplyOutcome, YamlCheckOutcome, YamlDataApply,
    YamlDataCheck, YamlDataRollback, YamlRollbackOutcome, apply_yaml_data_updates,
    check_app_updates, check_yaml_data_updates, rollback_yaml_data_updates,
    yaml_rollback_confirmation,
};

// Structured Display Content and Vocabulary types
pub use display::{
    AppNotificationDisplayContent, UpdateDisplaySeverity, YamlApplyDisplayContent,
    YamlCheckDisplayContent, YamlCompatibleFileSummary, YamlIncompatibleFileSummary,
    YamlOperationConfirmation, YamlRollbackDisplayContent, YamlRollbackFailureSummary,
};
pub use error::{Result, UpdateError};
pub use notification::Classification;
pub use yaml_update::{ApprovedYamlFile, YamlDataUpdateApproval};

/// Version of the `classic-update-core` crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
