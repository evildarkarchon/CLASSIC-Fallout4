//! In-memory YAML content parsing.

use crate::yaml::error::SettingsError;
use yaml_rust2::{Yaml, YamlLoader};

/// Parse YAML content from a logical source name.
///
/// # Errors
///
/// Returns [`SettingsError::YamlParseError`] when `content` is not valid YAML.
pub fn parse_yaml_content(
    source: impl Into<String>,
    content: &str,
) -> std::result::Result<Vec<Yaml>, SettingsError> {
    let source = source.into();

    YamlLoader::load_from_str(content).map_err(|e| SettingsError::YamlParseError {
        source,
        message: e.to_string(),
    })
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;
