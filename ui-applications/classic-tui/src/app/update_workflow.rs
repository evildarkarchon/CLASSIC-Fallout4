use std::time::{Duration, Instant};

use classic_scan_presentation::DisplaySeverity;
use classic_shared_core::get_runtime;
use classic_update_core::{AppUpdateCheck, UpdateDisplaySeverity, check_app_updates};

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
        // bytes. Sourcing a runtime cache-preferring Main YAML loader here
        // would let a per-user YAML data update move the broadcast version
        // ahead of the actual installed binary and make the TUI alone
        // misclassify updates relative to the other frontends —
        // the codex adversarial-review fix for the binary-identity bug.
        let installed_version = env!("CLASSIC_APP_VERSION");
        get_runtime().spawn(async move {
            let check = check_app_updates(installed_version).await;
            let _ = tx.send(AsyncMessage::UpdateResult(Box::new(check)));
        });
    }

    pub(super) fn apply_update_result(&mut self, check: AppUpdateCheck) {
        self.update_checking = false;
        let content = check.display.clone();
        self.set_scan_status(
            content.headline.clone(),
            map_update_severity(content.severity),
        );
        if check.error().is_none() {
            tracing::info!(
                target: "classic_tui::update",
                "[{}] {}",
                content.label,
                content.headline,
            );
            for line in &content.detail_lines {
                tracing::info!(target: "classic_tui::update", "{line}");
            }
            if let Some(cta) = content.cta_url.as_deref() {
                tracing::info!(target: "classic_tui::update", "See: {cta}");
            }
        }
        self.last_update_display = Some(content);
        self.last_update_check = Some(check);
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
