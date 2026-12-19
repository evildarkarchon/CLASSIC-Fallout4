//! Shared INI configuration issue types for FCX Mode.

use std::path::PathBuf;

use classic_vocabulary::Vocabulary;

/// Severity level for configuration issues
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueSeverity {
    /// Error level issue
    Error,
    /// Warning level issue
    Warning,
    /// Informational issue
    Info,
}

impl Vocabulary for IssueSeverity {
    const VARIANTS: &'static [Self] = &[Self::Error, Self::Warning, Self::Info];

    /// These tokens are frozen and are the exact severity strings published
    /// across FCX configuration issue DTOs and scan-run adapters.
    fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    /// Every label matches its own token because `error`, `warning`, and `info`
    /// are already the ordinary lowercase words rendered for configuration issues.
    fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// Configuration issue detected in a mod INI file during FCX Mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigIssue {
    /// Path to the configuration file
    pub file_path: PathBuf,

    /// Section in the INI file
    pub section: String,

    /// Setting name
    pub setting: String,

    /// Current value
    pub current_value: String,

    /// Recommended value
    pub recommended_value: String,

    /// Human-readable description
    pub description: String,

    /// Issue severity
    pub severity: IssueSeverity,
}

#[cfg(test)]
#[path = "ini_tests.rs"]
mod tests;
