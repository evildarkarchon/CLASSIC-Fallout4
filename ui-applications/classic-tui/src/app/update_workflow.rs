use std::time::{Duration, Instant};

use classic_scan_presentation::DisplaySeverity;
use classic_shared_core::get_runtime;
use classic_update_core::{
    NotificationStatus, UpdateDisplaySeverity, check_app_notification, describe_app_notification,
    describe_app_notification_error_message, resolve_cta_url,
};

use super::{App, AsyncMessage, STATUS_CLEAR_SECONDS};

impl App {
    pub fn check_updates(&mut self) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.scan_status = "Checking for updates...".to_string();
        self.scan_progress = -1.0;

        let tx = self.async_tx.clone();

        // `CLASSIC_APP_VERSION` is baked at build time by `build.rs`,
        // which reads `CLASSIC_Info.version` directly from
        // `CLASSIC Main.yaml` (the install-immutable source of truth) and
        // verifies it matches `Cargo.toml`'s `version` field. Mirrors the
        // CLI's CMake-based `CLASSIC_CLI_VERSION` and the GUI's CMake-based
        // `CLASSIC_GUI_VERSION`, so all three native frontends derive
        // their installed-binary version from the same install-immutable
        // bytes. Sourcing the runtime cache-preferring `load_main_yaml_version`
        // here would let a per-user YAML data update move the broadcast
        // version ahead of the actual installed binary and make the TUI
        // alone misclassify updates relative to the other frontends —
        // the codex adversarial-review fix for the binary-identity bug.
        let installed_version = env!("CLASSIC_APP_VERSION");
        get_runtime().spawn(async move {
            let payload =
                check_app_notification("evildarkarchon", "CLASSIC-Fallout4", installed_version)
                    .await
                    .map_err(|error| error.to_string());
            let _ = tx.send(AsyncMessage::UpdateResult(payload));
        });
    }

    /// Resolves the validated HTTPS call-to-action URL for the most recent
    /// app-update notification, falling back to the canonical GitHub
    /// `releases/latest` page when absent or non-HTTPS.
    #[must_use]
    pub fn update_cta_url(&self) -> String {
        let candidate = self
            .last_update_notification
            .as_ref()
            .and_then(|status| status.display.as_ref())
            .and_then(|display| display.cta_url.as_deref());
        resolve_cta_url(candidate)
    }

    pub(super) fn apply_update_result(&mut self, result: Result<NotificationStatus, String>) {
        self.update_checking = false;
        match &result {
            Ok(status) => {
                let content = describe_app_notification(status);
                self.set_scan_status(
                    content.headline.clone(),
                    map_update_severity(content.severity),
                );
                tracing::info!(
                    target: "classic_tui::update",
                    "[{}] {}",
                    status.classification.display_label(),
                    content.headline,
                );
                for line in &content.detail_lines {
                    tracing::info!(target: "classic_tui::update", "{line}");
                }
                if let Some(cta) = content.cta_url.as_deref() {
                    tracing::info!(target: "classic_tui::update", "See: {cta}");
                }
                self.last_update_display = Some(content);
            }
            Err(message) => {
                let content = describe_app_notification_error_message(message);
                self.set_scan_status(
                    content.headline.clone(),
                    map_update_severity(content.severity),
                );
                self.last_update_display = Some(content);
            }
        }
        self.last_update_notification = result.ok();
        self.status_clear_at = Some(Instant::now() + Duration::from_secs(STATUS_CLEAR_SECONDS));
    }
}

fn map_update_severity(severity: UpdateDisplaySeverity) -> DisplaySeverity {
    match severity {
        UpdateDisplaySeverity::Info => DisplaySeverity::Info,
        UpdateDisplaySeverity::Notice => DisplaySeverity::Notice,
        UpdateDisplaySeverity::Warning => DisplaySeverity::Warning,
        UpdateDisplaySeverity::Failure => DisplaySeverity::Failure,
        UpdateDisplaySeverity::Success => DisplaySeverity::Success,
    }
}
