use super::YamlError;

#[test]
fn yaml_error_display_messages_are_stable() {
    assert_eq!(
        YamlError::ParseError("unexpected token".to_string()).to_string(),
        "Failed to parse YAML: unexpected token"
    );
    assert_eq!(
        YamlError::SerializeError("emitter failure".to_string()).to_string(),
        "Failed to serialize YAML: emitter failure"
    );
    assert_eq!(YamlError::EmptyDocument.to_string(), "Empty YAML document");
    assert_eq!(
        YamlError::InvalidKeyPath("Empty key path".to_string()).to_string(),
        "Invalid key path: Empty key path"
    );
}
