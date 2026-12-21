//! Stateless in-memory YAML parsing and serialization operations.

use super::YamlError;
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

/// Zero-sized stateless handle for in-memory YAML parsing, serialization, and
/// dot-path access.
///
/// # Example
/// ```rust
/// use classic_shared_core::yaml::YamlOperations;
///
/// let yaml_ops = YamlOperations::new();
/// let doc = yaml_ops.parse_yaml("key: value").unwrap();
/// assert_eq!(yaml_ops.get_string_value(&doc, "key", ""), "value");
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct YamlOperations;

impl YamlOperations {
    /// Creates a new `YamlOperations` handle.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Parses a YAML string and returns the first YAML document found.
    ///
    /// # Errors
    ///
    /// Returns:
    /// * [`YamlError::ParseError`] if the YAML parser fails.
    /// * [`YamlError::EmptyDocument`] if the input contains no YAML documents.
    #[must_use = "parsing may fail; handle the Result"]
    pub fn parse_yaml(&self, content: &str) -> Result<Yaml, YamlError> {
        let docs =
            YamlLoader::load_from_str(content).map_err(|e| YamlError::ParseError(e.to_string()))?;

        docs.first().cloned().ok_or(YamlError::EmptyDocument)
    }

    /// Serializes the given `Yaml` data structure into a YAML-formatted `String`.
    ///
    /// # Errors
    ///
    /// Returns [`YamlError::SerializeError`] if serialization fails.
    #[must_use = "serialization may fail; handle the Result"]
    pub fn dump_yaml(&self, yaml: &Yaml) -> Result<String, YamlError> {
        let mut out_str = String::new();
        let mut emitter = YamlEmitter::new(&mut out_str);

        emitter
            .dump(yaml)
            .map_err(|e| YamlError::SerializeError(e.to_string()))?;

        Ok(out_str)
    }
}

#[cfg(test)]
#[path = "operations_tests.rs"]
mod tests;
