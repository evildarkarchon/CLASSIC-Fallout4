use super::*;

#[test]
fn issue_severity_vocabulary_contract_holds() {
    classic_vocabulary::assert_vocabulary_conformance::<IssueSeverity>();
    assert_eq!(IssueSeverity::Error.as_str(), "error");
    assert_eq!(IssueSeverity::Warning.as_str(), "warning");
    assert_eq!(IssueSeverity::Info.as_str(), "info");
    assert_eq!(IssueSeverity::Error.label(), "error");
    assert_eq!(IssueSeverity::Warning.label(), "warning");
    assert_eq!(IssueSeverity::Info.label(), "info");
}

#[test]
fn config_issue_carries_structured_fields() {
    let issue = ConfigIssue {
        file_path: PathBuf::from("Data/F4SE/Plugins/f4ee.ini"),
        section: "CharGen".to_string(),
        setting: "bUnlockHeadParts".to_string(),
        current_value: "0".to_string(),
        recommended_value: "1".to_string(),
        description: "Head parts are locked.".to_string(),
        severity: IssueSeverity::Warning,
    };

    assert_eq!(issue.severity, IssueSeverity::Warning);
    assert_eq!(issue.section, "CharGen");
    assert_eq!(issue.setting, "bUnlockHeadParts");
}
