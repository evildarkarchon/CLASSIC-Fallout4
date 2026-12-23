use super::*;
use classic_vocabulary::assert_vocabulary_conformance;

#[test]
fn zero_concurrency_count_means_adaptive_and_any_other_count_is_a_limit() {
    assert_eq!(MaxConcurrency::from_count(0), MaxConcurrency::Adaptive);
    assert_eq!(MaxConcurrency::from_count(0).limit(), None);
    assert_eq!(MaxConcurrency::from_count(4).limit(), Some(4));
}

#[test]
fn launch_kind_vocabularies_are_conformant() {
    assert_vocabulary_conformance::<CrashLogScanLaunchDiagnosticKind>();
    assert_vocabulary_conformance::<CrashLogScanLaunchErrorKind>();
}

#[test]
fn user_settings_diagnostic_reexports_the_user_settings_type() {
    assert_eq!(
        std::any::TypeId::of::<UserSettingsDiagnostic>(),
        std::any::TypeId::of::<classic_user_settings_core::Diagnostic>()
    );

    let diagnostic = CrashLogScanLaunchDiagnostic::UserSettings(UserSettingsDiagnostic::new(
        "malformed_document",
        "CLASSIC Settings.yaml could not be parsed as YAML",
    ));
    assert_eq!(
        diagnostic.kind(),
        CrashLogScanLaunchDiagnosticKind::UserSettings
    );
    assert_eq!(diagnostic.code(), "malformed_document");
    assert_eq!(
        diagnostic.message(),
        "CLASSIC Settings.yaml could not be parsed as YAML"
    );
}
