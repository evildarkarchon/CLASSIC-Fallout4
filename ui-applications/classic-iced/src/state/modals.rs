//! Active blocking modal state and two-tier dismissal classification.

/// Dismissal behavior tier enforced by `widgets/modal.rs` and `App::reduce`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalTier {
    /// Informational modal (`Help`, `About`, `Degraded Settings Diagnostics`, `Scan Summary`):
    /// dismissible via both `Escape` and clicking the dimmed backdrop.
    Informational,
    /// Decision / confirmation modal (`Local Ignore Recovery`, `Dirty Settings Guard`,
    /// `Cancel Scan & Exit`, destructive confirmations): backdrop click does NOT dismiss,
    /// `Escape` maps strictly to the non-destructive safe action, and `Enter` is never bound
    /// to destructive/durable actions.
    Decision,
}

/// Async load state for the `Help` modal body sourced from `classic-config-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelpModalContent {
    Loading,
    Loaded(String),
    Error(String),
}

/// Action kind carried by a confirmation/decision modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionKind {
    /// Example confirmation when closing while work is active (exercised by shell/PR 5 tests
    /// and extended in PRs 6–9).
    CancelActiveWorkAndExit,
}

/// Currently displayed blocking in-window modal sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    Help {
        content: HelpModalContent,
    },
    About,
    DegradedSettingsDiagnostics,
    Decision {
        kind: DecisionKind,
        title: String,
        body: String,
        confirm_label: String,
        cancel_label: String,
    },
}

impl ActiveModal {
    /// Returns the dismissal tier governing Escape and backdrop clicks for this modal.
    pub const fn tier(&self) -> ModalTier {
        match self {
            Self::Help { .. } | Self::About | Self::DegradedSettingsDiagnostics => {
                ModalTier::Informational
            }
            Self::Decision { .. } => ModalTier::Decision,
        }
    }

    /// Returns whether clicking the dimmed backdrop should dismiss this modal.
    pub const fn dismisses_on_backdrop(&self) -> bool {
        matches!(self.tier(), ModalTier::Informational)
    }
}

#[cfg(test)]
#[path = "modals_tests.rs"]
mod tests;
