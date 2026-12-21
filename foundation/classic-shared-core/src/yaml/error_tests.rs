use super::SettingsError;
use std::error::Error;

#[test]
fn settings_error_display_messages_are_stable() {
    let parse_err = SettingsError::YamlParseError {
        source: "memory://settings.yaml".to_string(),
        message: "unexpected tab".to_string(),
    };
    assert_eq!(
        parse_err.to_string(),
        "Failed to parse YAML from memory://settings.yaml: unexpected tab"
    );
    assert!(parse_err.source().is_none());

    let empty_err = SettingsError::EmptyDocument {
        source: "memory://empty.yaml".to_string(),
    };
    assert_eq!(
        empty_err.to_string(),
        "Empty YAML document stream: memory://empty.yaml"
    );
    assert!(empty_err.source().is_none());

    let structure_err = SettingsError::InvalidYamlStructure {
        source: "memory://settings.yaml".to_string(),
        index: 1,
        found: "sequence".to_string(),
    };
    assert_eq!(
        structure_err.to_string(),
        "Invalid YAML structure in memory://settings.yaml: document 1 must be a mapping, found sequence"
    );
    assert!(structure_err.source().is_none());
}
