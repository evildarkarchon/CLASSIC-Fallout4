//! YAML operation error types.

use thiserror::Error;

/// An enumeration of errors that can occur while working with YAML data.
///
/// This error type covers in-memory YAML parsing, serialization, empty
/// documents, and dot-path key navigation failures.
///
/// # Variants
///
/// - `ParseError(String)`
///   An error occurred when parsing a YAML document.
///   This includes the detailed error message as a string.
///
/// - `SerializeError(String)`
///   An error occurred while attempting to serialize data into YAML format.
///   The error message provides additional context as a string.
///
/// - `EmptyDocument`
///   The YAML document is empty or does not contain any meaningful content.
///
/// - `InvalidKeyPath(String)`
///   An invalid key path was specified, typically when trying to update
///   a nested value in a YAML document. The string provides the
///   problematic key path or a description of the error.
///
/// # Example
/// ```rust
/// use classic_shared_core::yaml::YamlError;
///
/// fn handle_yaml() -> Result<(), YamlError> {
///     Err(YamlError::ParseError("Unexpected token".to_string()))
/// }
///
/// if let Err(e) = handle_yaml() {
///     println!("Error occurred: {}", e);
/// }
/// ```
#[derive(Debug, Error)]
pub enum YamlError {
    /// Failed to parse YAML document
    #[error("Failed to parse YAML: {0}")]
    ParseError(String),

    /// Failed to serialize YAML to string
    #[error("Failed to serialize YAML: {0}")]
    SerializeError(String),

    /// YAML document is empty
    #[error("Empty YAML document")]
    EmptyDocument,

    /// Invalid key path for nested access
    #[error("Invalid key path: {0}")]
    InvalidKeyPath(String),
}

#[cfg(test)]
#[path = "operation_error_tests.rs"]
mod tests;
