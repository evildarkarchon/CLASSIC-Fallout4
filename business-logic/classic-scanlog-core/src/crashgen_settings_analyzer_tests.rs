use std::collections::{HashSet, hash_map::RandomState};
use std::sync::Arc;

use classic_config_core::{
    AutoscanReportPlacement, CheckRule, ConfigLayout, CrashgenExpectationParseDiagnostic,
    CrashgenSettingsRules, CrashgenSettingsSnapshot, ExpectedValue, OutcomeKind, Predicate,
    PreflightAction, PreflightActionKind, PreflightRule, RuleMessages, RuleSeverity, RuleTarget,
    TargetValueType,
};

use super::*;
use crate::{AnalyzerErrorCode, AnalyzerKind, CrashgenEntry};

fn entry_with_rules(rules: CrashgenSettingsRules) -> CrashgenEntry {
    CrashgenEntry {
        display_section: "[Compatibility]".to_string(),
        ignore_keys: HashSet::from(["IgnoredSetting".to_string()]),
        settings_rules: Some(rules),
    }
}

fn rules() -> CrashgenSettingsRules {
    CrashgenSettingsRules {
        version: 1,
        preflight: vec![PreflightRule {
            id: "compatibility_notice".to_string(),
            when: Predicate::PluginAny(vec!["MixedCase.DLL".to_string()]),
            action: PreflightAction {
                kind: PreflightActionKind::Notice,
                bucket: AutoscanReportPlacement::ErrorInformation,
                severity: RuleSeverity::Warning,
                message: "Authored compatibility message for {crashgen_name}".to_string(),
                fix: Some("Authored compatibility fix".to_string()),
            },
        }],
        checks: vec![CheckRule {
            id: "setting_check".to_string(),
            target: RuleTarget {
                section: "Patches".to_string(),
                key: "Achievements".to_string(),
                value_type: TargetValueType::Bool,
            },
            when: Predicate::Always,
            expect: ExpectedValue::Bool(false),
            messages: RuleMessages {
                fail: "Authored expectation message".to_string(),
                fix: Some("Authored expectation fix".to_string()),
                pass: None,
            },
            severity: RuleSeverity::Error,
        }],
    }
}

/// Analyzes the shared fixture facts; the facts are built here so threaded callers own them.
fn analyze_fixture(
    analyzer: &CrashgenSettingsAnalyzer,
) -> AnalyzerResult<CrashgenSettingsAnalysisResult> {
    let mut settings = CrashgenSettingsSnapshot::new();
    settings.insert("Patches", "Achievements", "true");
    settings.insert("Compatibility", "DisabledSetting", "false");
    settings.insert("Compatibility", "IgnoredSetting", "false");
    let installed_plugins = HashSet::<String, RandomState>::from(["MIXEDCASE.DLL".to_string()]);

    analyzer.analyze(CrashgenSettingsAnalysisInput {
        settings: &settings,
        installed_plugins: &installed_plugins,
        crashgen_version: Some((1, 30, 0)),
        config_layout: ConfigLayout::Og,
    })
}

#[test]
fn analyze_returns_typed_outcomes_and_separate_disabled_notices() {
    let analyzer =
        CrashgenSettingsAnalyzer::new("Buffout 4".to_string(), entry_with_rules(rules())).unwrap();

    let result = analyze_fixture(&analyzer).unwrap();

    assert_eq!(result.expectation_outcomes.len(), 2);
    assert_eq!(
        result.expectation_outcomes[0].rule_id,
        "compatibility_notice"
    );
    assert_eq!(result.expectation_outcomes[0].kind, OutcomeKind::Notice);
    assert_eq!(
        result.expectation_outcomes[0].severity,
        RuleSeverity::Warning
    );
    assert_eq!(
        result.expectation_outcomes[0].message,
        "Authored compatibility message for Buffout 4"
    );
    assert_eq!(
        result.expectation_outcomes[0].fix.as_deref(),
        Some("Authored compatibility fix")
    );
    assert_eq!(
        result.expectation_outcomes[0].placement,
        AutoscanReportPlacement::ErrorInformation
    );

    assert_eq!(result.expectation_outcomes[1].rule_id, "setting_check");
    assert_eq!(result.expectation_outcomes[1].kind, OutcomeKind::Issue);
    assert_eq!(result.expectation_outcomes[1].severity, RuleSeverity::Error);
    assert_eq!(
        result.expectation_outcomes[1].message,
        "Authored expectation message"
    );
    assert_eq!(
        result.expectation_outcomes[1].fix.as_deref(),
        Some("Authored expectation fix")
    );
    assert_eq!(
        result.expectation_outcomes[1].placement,
        AutoscanReportPlacement::Settings
    );
    assert_eq!(
        result.disabled_setting_notices,
        vec![DisabledSettingNotice {
            setting_name: "DisabledSetting".to_string(),
        }]
    );
}

/// Disabled Setting Notices keep Crash Log order so a report is reproducible.
#[test]
fn disabled_setting_notices_follow_crash_log_order() {
    let analyzer =
        CrashgenSettingsAnalyzer::new("Buffout 4".to_string(), CrashgenEntry::default_entry())
            .unwrap();
    let disabled = [
        "SmallBlockAllocator",
        "HavokMemorySystem",
        "ScaleformAllocator",
        "MemoryManager",
        "ArchiveLimits",
        "BSTextureStreamerLocalHeap",
        "MaxStdIO",
        "ActorIsHostileToActor",
    ];
    let mut settings = CrashgenSettingsSnapshot::new();
    for key in disabled {
        settings.insert("Patches", key, "false");
    }

    let result = analyzer
        .analyze(CrashgenSettingsAnalysisInput {
            settings: &settings,
            installed_plugins: &HashSet::new(),
            crashgen_version: None,
            config_layout: ConfigLayout::Unknown,
        })
        .unwrap();

    let observed = result
        .disabled_setting_notices
        .iter()
        .map(|notice| notice.setting_name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(observed, disabled);
}

#[test]
fn completed_analysis_without_matches_is_an_explicit_empty_result() {
    let analyzer =
        CrashgenSettingsAnalyzer::new("Buffout 4".to_string(), CrashgenEntry::default_entry())
            .unwrap();

    let result = analyzer
        .analyze(CrashgenSettingsAnalysisInput {
            settings: &CrashgenSettingsSnapshot::default(),
            installed_plugins: &HashSet::new(),
            crashgen_version: None,
            config_layout: ConfigLayout::Unknown,
        })
        .unwrap();

    assert_eq!(result, CrashgenSettingsAnalysisResult::default());
}

#[test]
fn construction_rejects_unsupported_rule_versions_with_a_stable_error() {
    let mut unsupported = rules();
    unsupported.version = 2;

    let error =
        CrashgenSettingsAnalyzer::new("Buffout 4".to_string(), entry_with_rules(unsupported))
            .unwrap_err();

    assert_eq!(error.analyzer(), AnalyzerKind::CrashgenSettings);
    assert_eq!(
        error.code(),
        AnalyzerErrorCode::UnsupportedConfigurationVersion
    );
    assert_eq!(
        error.message(),
        "unsupported Crashgen Expectations version 2"
    );
}

#[test]
fn parsed_configuration_diagnostics_fail_construction_in_core() {
    let error = CrashgenSettingsAnalyzer::from_parsed_configuration(
        "Buffout 4".to_string(),
        CrashgenEntry::default_entry(),
        vec![CrashgenExpectationParseDiagnostic {
            path: "$.preflight[0].action.kind".to_string(),
            message: "unknown action kind".to_string(),
        }],
    )
    .unwrap_err();

    assert_eq!(error.analyzer(), AnalyzerKind::CrashgenSettings);
    assert_eq!(error.code(), AnalyzerErrorCode::InvalidConfiguration);
    assert_eq!(
        error.message(),
        "Crashgen Expectations configuration is invalid: $.preflight[0].action.kind: unknown action kind"
    );
}

#[test]
fn one_immutable_handle_is_safe_for_concurrent_analysis() {
    let analyzer = Arc::new(
        CrashgenSettingsAnalyzer::new("Buffout 4".to_string(), entry_with_rules(rules())).unwrap(),
    );
    let threads = (0..8)
        .map(|_| {
            let analyzer = Arc::clone(&analyzer);
            std::thread::spawn(move || analyze_fixture(&analyzer).unwrap())
        })
        .collect::<Vec<_>>();

    for thread in threads {
        let result = thread.join().unwrap();
        assert_eq!(result.expectation_outcomes.len(), 2);
        assert_eq!(result.disabled_setting_notices.len(), 1);
    }
}

#[test]
fn immutable_analyzer_handle_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<CrashgenSettingsAnalyzer>();
}

#[test]
fn disabled_setting_notices_suppress_xcell_allocators_only_when_xcell_is_installed() {
    let xcell_dlls = vec![
        "x-cell-fo4.dll".to_string(),
        "x-cell-og.dll".to_string(),
        "x-cell-ng2.dll".to_string(),
        "x-cell-ae.dll".to_string(),
    ];
    let make_xcell_check = |id: &str, key: &str| CheckRule {
        id: id.to_string(),
        target: RuleTarget {
            section: "Patches".to_string(),
            key: key.to_string(),
            value_type: TargetValueType::Bool,
        },
        when: Predicate::PluginAny(xcell_dlls.clone()),
        expect: ExpectedValue::Bool(false),
        messages: RuleMessages {
            fail: format!("X-Cell is installed, but {key} is true"),
            fix: None,
            pass: Some(format!("{key} configured for X-Cell")),
        },
        severity: RuleSeverity::Warning,
    };

    let analyzer = CrashgenSettingsAnalyzer::new(
        "Buffout 4".to_string(),
        CrashgenEntry {
            display_section: "[Compatibility]".to_string(),
            ignore_keys: HashSet::new(),
            settings_rules: Some(CrashgenSettingsRules {
                version: 1,
                preflight: Vec::new(),
                checks: vec![
                    make_xcell_check("havok_xcell", "HavokMemorySystem"),
                    make_xcell_check("scaleform_xcell", "ScaleformAllocator"),
                    make_xcell_check("smallblock_xcell", "SmallBlockAllocator"),
                ],
            }),
        },
    )
    .unwrap();

    let mut settings = CrashgenSettingsSnapshot::new();
    settings.insert("Patches", "HavokMemorySystem", "false");
    settings.insert("Patches", "ScaleformAllocator", "false");
    settings.insert("Patches", "SmallBlockAllocator", "false");
    settings.insert("Fixes", "ActorIsHostileToActor", "false");

    // With X-Cell installed, the three allocator checks pass with expected=false, so only the
    // unrelated disabled setting produces a DisabledSettingNotice.
    let with_xcell = analyzer
        .analyze(CrashgenSettingsAnalysisInput {
            settings: &settings,
            installed_plugins: &HashSet::from(["x-cell-og.dll".to_string()]),
            crashgen_version: Some((1, 28, 6)),
            config_layout: ConfigLayout::Og,
        })
        .unwrap();
    assert_eq!(with_xcell.expectation_outcomes.len(), 3);
    assert!(
        with_xcell
            .expectation_outcomes
            .iter()
            .all(|outcome| outcome.kind == OutcomeKind::Success)
    );
    assert_eq!(
        with_xcell.disabled_setting_notices,
        vec![DisabledSettingNotice {
            setting_name: "ActorIsHostileToActor".to_string(),
        }]
    );

    // Without X-Cell installed, the three allocator keys are NOT ignored and remain flagged.
    let without_xcell = analyzer
        .analyze(CrashgenSettingsAnalysisInput {
            settings: &settings,
            installed_plugins: &HashSet::new(),
            crashgen_version: Some((1, 28, 6)),
            config_layout: ConfigLayout::Og,
        })
        .unwrap();
    assert!(without_xcell.expectation_outcomes.is_empty());
    let notice_names: Vec<&str> = without_xcell
        .disabled_setting_notices
        .iter()
        .map(|notice| notice.setting_name.as_str())
        .collect();
    assert_eq!(
        notice_names,
        vec![
            "HavokMemorySystem",
            "ScaleformAllocator",
            "SmallBlockAllocator",
            "ActorIsHostileToActor",
        ]
    );
}
