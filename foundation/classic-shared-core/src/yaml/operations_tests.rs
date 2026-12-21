use super::super::{YamlError, YamlOperations};
use std::sync::Arc;
use std::thread;
use yaml_rust2::Yaml;

#[test]
fn test_parse_yaml() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
            name: test
            value: 123
        "#;

    let result = ops.parse_yaml(yaml_str);
    assert!(result.is_ok());
}

#[test]
fn test_dump_yaml() {
    let ops = YamlOperations::new();
    let mut hash = yaml_rust2::yaml::Hash::new();
    hash.insert(
        Yaml::String("name".to_string()),
        Yaml::String("test".to_string()),
    );
    hash.insert(Yaml::String("value".to_string()), Yaml::Integer(123));

    let yaml = Yaml::Hash(hash);
    let result = ops.dump_yaml(&yaml);
    assert!(result.is_ok());
    let yaml_str = result.unwrap();
    assert!(yaml_str.contains("name"));
    assert!(yaml_str.contains("test"));
}

#[test]
fn test_concurrent_parse_operations() {
    let ops = Arc::new(YamlOperations::new());
    let yaml_content = Arc::new("key: value\nnumber: 123".to_string());

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let ops_clone = ops.clone();
            let content_clone = yaml_content.clone();
            thread::spawn(move || {
                for _ in 0..100 {
                    let result = ops_clone.parse_yaml(&content_clone);
                    assert!(result.is_ok());
                }
            })
        })
        .collect();

    for handle in handles {
        handle.join().expect("Thread panicked");
    }
}

// ============================================================================
// Error Handling Tests
// ============================================================================

#[test]
fn test_parse_empty_content() {
    let ops = YamlOperations::new();
    let result = ops.parse_yaml("");

    assert!(result.is_err());
    match result {
        Err(YamlError::EmptyDocument) => (),
        _ => panic!("Expected EmptyDocument error"),
    }
}

#[test]
fn test_parse_invalid_yaml() {
    let ops = YamlOperations::new();
    // Invalid YAML with tab character in wrong place
    let invalid = "key:\n\t- bad indent";
    let result = ops.parse_yaml(invalid);

    assert!(result.is_err());
    match result {
        Err(YamlError::ParseError(_)) => (),
        _ => panic!("Expected ParseError for invalid YAML"),
    }
}

#[test]
fn test_yaml_operations_default_and_zero_sized() {
    assert_eq!(std::mem::size_of::<YamlOperations>(), 0);

    let ops1 = YamlOperations::new();
    let ops2: YamlOperations = Default::default();
    let doc1 = ops1.parse_yaml("key: value").expect("Parse should succeed");
    let doc2 = ops2.parse_yaml("key: value").expect("Parse should succeed");
    assert_eq!(doc1, doc2);
}

#[test]
fn test_parse_multi_document_returns_first() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
first: doc1
---
second: doc2
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    // Should return first document
    let value = ops.get_setting(&yaml, "first");
    assert_eq!(value, Some(Yaml::String("doc1".to_string())));

    // Second document should not be accessible
    let value2 = ops.get_setting(&yaml, "second");
    assert!(value2.is_none());
}

#[test]
fn test_yaml_with_special_characters() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
special:
  colon: "value:with:colons"
  quote: "value with 'quotes'"
  unicode: "日本語テスト"
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    assert_eq!(
        ops.get_string_value(&yaml, "special.colon", ""),
        "value:with:colons"
    );
    assert_eq!(
        ops.get_string_value(&yaml, "special.quote", ""),
        "value with 'quotes'"
    );
    assert_eq!(
        ops.get_string_value(&yaml, "special.unicode", ""),
        "日本語テスト"
    );
}

#[test]
fn test_yaml_with_anchors_and_aliases() {
    let ops = YamlOperations::new();
    // Test basic anchor/alias functionality
    let yaml_str = r#"
anchor_value: &myanchor "shared_value"
reference: *myanchor
defaults: &defaults
  adapter: postgres
  host: localhost
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    // Basic alias resolution should work
    assert_eq!(
        ops.get_string_value(&yaml, "anchor_value", ""),
        "shared_value"
    );
    assert_eq!(ops.get_string_value(&yaml, "reference", ""), "shared_value");

    // Anchor on a hash should still be accessible
    assert_eq!(
        ops.get_string_value(&yaml, "defaults.adapter", ""),
        "postgres"
    );
    assert_eq!(
        ops.get_string_value(&yaml, "defaults.host", ""),
        "localhost"
    );
}

#[test]
fn test_yaml_integer_types() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
numbers:
  positive: 42
  negative: -100
  zero: 0
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    assert_eq!(
        ops.get_setting(&yaml, "numbers.positive"),
        Some(Yaml::Integer(42))
    );
    assert_eq!(
        ops.get_setting(&yaml, "numbers.negative"),
        Some(Yaml::Integer(-100))
    );
    assert_eq!(
        ops.get_setting(&yaml, "numbers.zero"),
        Some(Yaml::Integer(0))
    );
}

#[test]
fn test_yaml_float_types() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
floats:
  positive: 3.14
  negative: -2.5
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    let pos = ops.get_setting(&yaml, "floats.positive");
    assert!(matches!(pos, Some(Yaml::Real(_))));

    let neg = ops.get_setting(&yaml, "floats.negative");
    assert!(matches!(neg, Some(Yaml::Real(_))));
}

#[test]
fn test_yaml_null_values() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
nulls:
  explicit: null
  tilde: ~
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");

    assert_eq!(ops.get_setting(&yaml, "nulls.explicit"), Some(Yaml::Null));
    assert_eq!(ops.get_setting(&yaml, "nulls.tilde"), Some(Yaml::Null));
}

#[test]
fn test_dump_yaml_with_nested_structure() {
    let ops = YamlOperations::new();
    let yaml_str = r#"
root:
  child:
    grandchild: value
  list:
    - item1
    - item2
"#;
    let yaml = ops.parse_yaml(yaml_str).expect("Parse should succeed");
    let dumped = ops.dump_yaml(&yaml).expect("Dump should succeed");

    assert!(dumped.contains("root"));
    assert!(dumped.contains("grandchild"));
    assert!(dumped.contains("item1"));
}

#[test]
fn test_dump_yaml_scalar() {
    let ops = YamlOperations::new();
    let yaml = Yaml::String("hello world".to_string());
    let dumped = ops.dump_yaml(&yaml).expect("Dump should succeed");
    assert!(dumped.contains("hello world"));
}
