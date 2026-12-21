//! Error types for in-memory YAML parsing and document merging.

use std::fmt;

/// Error type for YAML content parsing and multi-document merging.
#[derive(Debug)]
pub enum SettingsError {
    /// YAML parsing error
    YamlParseError {
        /// Logical source label that failed to parse
        source: String,
        /// Error message
        message: String,
    },

    /// YAML document stream was empty
    EmptyDocument {
        /// Logical source label with no documents
        source: String,
    },

    /// Invalid YAML structure
    InvalidYamlStructure {
        /// Logical source label with invalid structure
        source: String,
        /// Zero-based document index within the stream
        index: usize,
        /// What was found
        found: String,
    },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::YamlParseError { source, message } => {
                write!(f, "Failed to parse YAML from {}: {}", source, message)
            }
            Self::EmptyDocument { source } => {
                write!(f, "Empty YAML document stream: {}", source)
            }
            Self::InvalidYamlStructure {
                source,
                index,
                found,
            } => write!(
                f,
                "Invalid YAML structure in {}: document {} must be a mapping, found {}",
                source, index, found
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
