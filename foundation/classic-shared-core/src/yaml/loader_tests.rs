use super::*;

#[test]
fn test_parse_yaml_content_single_document() {
    let docs = parse_yaml_content("memory://settings.yaml", "key: value\nnumber: 42\n").unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0]["key"].as_str(), Some("value"));
    assert_eq!(docs[0]["number"].as_i64(), Some(42));
}

#[test]
fn test_parse_yaml_content_reports_source_label_on_parse_error() {
    let err = parse_yaml_content(
        "memory://settings.yaml",
        "key: value\n\tinvalid: tabs_not_allowed\n",
    )
    .unwrap_err();

    match err {
        SettingsError::YamlParseError { source, message } => {
            assert_eq!(source, "memory://settings.yaml");
            assert!(!message.is_empty());
        }
        other => panic!("Expected YamlParseError, got {:?}", other),
    }
}

#[test]
fn test_parse_yaml_content_multi_document() {
    let docs = parse_yaml_content(
        "memory://multi.yaml",
        "doc1: value1\n---\ndoc2: value2\n---\ndoc3: value3\n",
    )
    .unwrap();
    assert_eq!(docs.len(), 3);
    assert_eq!(docs[0]["doc1"].as_str(), Some("value1"));
    assert_eq!(docs[1]["doc2"].as_str(), Some("value2"));
    assert_eq!(docs[2]["doc3"].as_str(), Some("value3"));
}

#[test]
fn test_parse_yaml_content_empty_string() {
    let docs = parse_yaml_content("memory://empty.yaml", "").unwrap();
    assert!(docs.is_empty() || (docs.len() == 1 && docs[0].is_badvalue()));
}

#[test]
fn test_parse_yaml_content_complex_structures() {
    let yaml_content = r#"
root:
  nested:
    level1:
      level2:
        deep: "deeply nested value"
  array:
    - item1
    - item2
    - key: value
      nested_key: nested_value
  types:
    string: "hello"
    integer: 42
    float: 3.14159
    boolean_true: true
    boolean_false: false
    null_value: null
"#;

    let docs = parse_yaml_content("memory://complex.yaml", yaml_content).unwrap();
    assert_eq!(docs.len(), 1);

    let root = &docs[0]["root"];
    assert_eq!(
        root["nested"]["level1"]["level2"]["deep"].as_str(),
        Some("deeply nested value")
    );
    assert_eq!(root["types"]["integer"].as_i64(), Some(42));
    assert_eq!(root["types"]["boolean_true"].as_bool(), Some(true));
    assert!(root["types"]["null_value"].is_null());
}

#[test]
fn test_parse_yaml_content_unicode() {
    let yaml_content = "emoji: 🎮🕹️\njapanese: 日本語\narabic: العربية\n";
    let docs = parse_yaml_content("memory://unicode.yaml", yaml_content).unwrap();

    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0]["emoji"].as_str(), Some("🎮🕹️"));
    assert_eq!(docs[0]["japanese"].as_str(), Some("日本語"));
    assert_eq!(docs[0]["arabic"].as_str(), Some("العربية"));
}

#[test]
fn test_parse_yaml_content_with_anchors_and_aliases() {
    let yaml_content = r#"
defaults: &defaults
  adapter: postgres
  host: localhost

development:
  settings: *defaults
  database: dev_db
"#;
    let docs = parse_yaml_content("memory://anchors.yaml", yaml_content).unwrap();
    assert_eq!(docs.len(), 1);

    let doc = &docs[0];
    assert_eq!(doc["defaults"]["adapter"].as_str(), Some("postgres"));
    assert_eq!(doc["defaults"]["host"].as_str(), Some("localhost"));
    assert_eq!(doc["development"]["database"].as_str(), Some("dev_db"));
    assert_eq!(
        doc["development"]["settings"]["adapter"].as_str(),
        Some("postgres")
    );
}

#[test]
fn test_parse_yaml_content_multiline_strings() {
    let yaml_content = r#"
literal: |
  This is a literal block
  with multiple lines
  preserved exactly.
folded: >
  This is a folded block
  that collapses newlines
  into spaces.
"#;
    let docs = parse_yaml_content("memory://multiline.yaml", yaml_content).unwrap();
    let doc = &docs[0];

    let literal = doc["literal"].as_str().unwrap();
    assert!(literal.contains('\n'));
    assert!(literal.contains("literal block"));

    let folded = doc["folded"].as_str().unwrap();
    assert!(folded.contains("folded block"));
}
