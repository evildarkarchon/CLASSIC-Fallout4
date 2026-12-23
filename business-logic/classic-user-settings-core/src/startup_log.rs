//! Structured log entries projected from Silent Startup Migration and Bootstrap outcomes.

use classic_vocabulary::Vocabulary;

/// Severity level for a Silent Startup Migration or Silent Startup Bootstrap log entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupLogLevel {
    /// Informational record for a completed silent startup transition.
    Info,
    /// Warning record when a silent startup transition could not complete cleanly.
    Warning,
}

impl Vocabulary for StartupLogLevel {
    const VARIANTS: &'static [Self] = &[Self::Info, Self::Warning];

    /// Frozen Vocabulary Tokens projected across the CXX bridge.
    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
        }
    }

    /// Human-facing Display Labels for startup log levels.
    fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Warning => "Warning",
        }
    }
}

/// One structured log entry projected from a Silent Startup Migration or Bootstrap outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupLogEntry {
    /// Severity level (`Info` or `Warning`).
    pub level: StartupLogLevel,
    /// Core-owned human-readable log message.
    pub message: String,
}

impl StartupLogEntry {
    /// Builds one informational startup log entry.
    pub(crate) fn info(message: impl Into<String>) -> Self {
        Self {
            level: StartupLogLevel::Info,
            message: message.into(),
        }
    }

    /// Builds one warning startup log entry.
    pub(crate) fn warning(message: impl Into<String>) -> Self {
        Self {
            level: StartupLogLevel::Warning,
            message: message.into(),
        }
    }
}

#[cfg(test)]
#[path = "startup_log_tests.rs"]
mod tests;
