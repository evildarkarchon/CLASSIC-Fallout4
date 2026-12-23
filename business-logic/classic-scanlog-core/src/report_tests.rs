use super::*;
use crate::autoscan_report_contribution_collector::AutoscanReportContributions;
use crate::{
    CrashSuspectAnalysisResult, CrashSuspectFinding, CrashgenExpectationOutcome,
    CrashgenSettingsAnalysisResult, DisabledSettingNotice, FormIDFinding,
    FormIDFindingAnalysisResult, FormIDValueLookupStatus, NamedRecordFinding,
    NamedRecordFindingAnalysisResult, PluginEvidence, PluginEvidenceAnalysisResult,
};
use classic_config_core::{AutoscanReportPlacement, OutcomeKind, RuleSeverity};
use classic_version_registry_core::CrashgenVersionStatus;

fn base_facts() -> AutoscanReportFacts {
    AutoscanReportFacts {
        classic_version: "v9.0.0".to_string(),
        crashlog_filename: "crash.log".to_string(),
        main_error: "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\"".to_string(),
        crashgen_name: "Buffout 4".to_string(),
        crashgen_version: "Buffout 4 v1.28.6".to_string(),
        crashgen_status: Some(CrashgenVersionStatus::Valid),
        fake_bot_compatible_mode: false,
        fcx_setup: None,
        plugin_limit_notice: None,
    }
}

fn settings_result(
    message: &str,
    placement: AutoscanReportPlacement,
) -> CrashgenSettingsAnalysisResult {
    CrashgenSettingsAnalysisResult {
        expectation_outcomes: vec![CrashgenExpectationOutcome {
            rule_id: "test-rule".to_string(),
            kind: OutcomeKind::Notice,
            severity: RuleSeverity::Warning,
            message: message.to_string(),
            fix: None,
            placement,
            section: None,
            setting: None,
            expected: None,
            actual: None,
        }],
        disabled_setting_notices: Vec::new(),
    }
}

#[test]
fn autoscan_report_assembler_applies_canonical_order_to_typed_contributions() {
    let text: String = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            crashgen_settings: Some(settings_result(
                "Settings placement",
                AutoscanReportPlacement::Settings,
            )),
            crash_suspects: Some(CrashSuspectAnalysisResult {
                findings: vec![CrashSuspectFinding::MainErrorRule {
                    rule_id: "suspect-rule".to_string(),
                    name: "Suspect finding".to_string(),
                    severity: 3,
                }],
            }),
            plugin_evidence: Some(PluginEvidenceAnalysisResult {
                evidence: vec![PluginEvidence {
                    plugin: "plugin.esp".to_string(),
                    occurrences: 1,
                }],
            }),
            formid_findings: Some(FormIDFindingAnalysisResult {
                findings: vec![FormIDFinding {
                    identifier: "01123456".to_string(),
                    occurrences: 1,
                    plugin: Some("plugin.esp".to_string()),
                    value_lookup_status: FormIDValueLookupStatus::Disabled,
                    value: None,
                }],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    let header = text.find("# crash.log").unwrap();
    let error = text.find("### Error Information").unwrap();
    let suspect = text
        .find("### Checking for Known Crash Messages, Errors and Suspects")
        .unwrap();
    let settings = text
        .find("### Checking for Settings-related Issues")
        .unwrap();
    let plugin = text.find("### Checking for Plugin-related Errors").unwrap();
    let formid = text.find("### Checking FormIDs").unwrap();
    let footer = text.find("### End of Report").unwrap();

    assert!(header < error);
    assert!(error < suspect);
    assert!(suspect < settings);
    assert!(settings < plugin);
    assert!(plugin < formid);
    assert!(formid < footer);
}

#[test]
fn autoscan_report_assembler_renders_resolved_and_unresolved_formids() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            formid_findings: Some(FormIDFindingAnalysisResult {
                findings: vec![
                    FormIDFinding {
                        identifier: "03999999".to_string(),
                        occurrences: 4,
                        plugin: None,
                        value_lookup_status: FormIDValueLookupStatus::NotApplicable,
                        value: None,
                    },
                    FormIDFinding {
                        identifier: "02123456".to_string(),
                        occurrences: 2,
                        plugin: Some("Missing.esp".to_string()),
                        value_lookup_status: FormIDValueLookupStatus::Missing,
                        value: None,
                    },
                    FormIDFinding {
                        identifier: "01ABCDEF".to_string(),
                        occurrences: 1,
                        plugin: Some("Found.esp".to_string()),
                        value_lookup_status: FormIDValueLookupStatus::Found,
                        value: Some("Resolved value".to_string()),
                    },
                ],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(text.contains("- Found.esp | 01ABCDEF | Resolved value | 1\n"));
    assert!(text.contains("- Missing.esp | 02123456 | 2\n"));
    assert!(text.contains("- Unknown Plugin | 03999999 | 4\n"));
    assert!(text.contains("These Form IDs were caught by Buffout 4"));
}

#[test]
fn autoscan_report_assembler_preserves_legacy_output_for_completed_empty_formid_analysis() {
    let absent = AutoscanReportAssembler::new()
        .assemble(&base_facts(), AutoscanReportContributions::default());
    let completed_empty = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            formid_findings: Some(FormIDFindingAnalysisResult::default()),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(!absent.contains("### Checking FormIDs"));
    assert_eq!(completed_empty, absent);
}

#[test]
fn autoscan_report_assembler_renders_formid_section_for_unresolved_only_findings() {
    let report = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            formid_findings: Some(FormIDFindingAnalysisResult {
                findings: vec![FormIDFinding {
                    identifier: "03999999".to_string(),
                    occurrences: 4,
                    plugin: None,
                    value_lookup_status: FormIDValueLookupStatus::NotApplicable,
                    value: None,
                }],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(report.contains("### Checking FormIDs"));
    assert!(report.contains("- Unknown Plugin | 03999999 | 4\n"));
    assert!(report.contains("These Form IDs were caught by Buffout 4"));
}

#[test]
fn autoscan_report_assembler_owns_plugin_evidence_sorting_and_legacy_prose() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            plugin_evidence: Some(PluginEvidenceAnalysisResult {
                evidence: vec![
                    PluginEvidence {
                        plugin: "zeta.esp".to_string(),
                        occurrences: 1,
                    },
                    PluginEvidence {
                        plugin: "alpha.esp".to_string(),
                        occurrences: 3,
                    },
                ],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(text.contains(
        "The following PLUGINS were found in the CRASH STACK:\n\
- alpha.esp | 3\n\
- zeta.esp | 1\n\n\
[Last number counts how many times each Plugin Suspect shows up in the crash log.]\n\
These Plugins were caught by Buffout 4 and some of them might be responsible for this crash.\n\
You can try disabling these plugins and check if the game still crashes, though this method can be unreliable.\n\n"
    ));
}

#[test]
fn autoscan_report_assembler_distinguishes_absent_from_completed_empty_plugin_evidence() {
    let absent = AutoscanReportAssembler::new()
        .assemble(&base_facts(), AutoscanReportContributions::default());
    let completed_empty = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            plugin_evidence: Some(PluginEvidenceAnalysisResult::default()),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(!absent.contains("COULDN'T FIND ANY PLUGIN SUSPECTS"));
    assert!(completed_empty.contains("* COULDN'T FIND ANY PLUGIN SUSPECTS *\n\n"));
}

#[test]
fn autoscan_report_assembler_renders_plugin_limit_notice_leading_plugin_section() {
    let mut facts = base_facts();
    facts.plugin_limit_notice = Some("  Line one  \n\n    Line two   ".to_string());

    let with_evidence = AutoscanReportAssembler::new().assemble(
        &facts,
        AutoscanReportContributions {
            plugin_evidence: Some(PluginEvidenceAnalysisResult::default()),
            ..AutoscanReportContributions::default()
        },
    );
    assert!(with_evidence.contains(
        "### Checking for Plugin-related Errors\n\n\
         Line one  \n\
         \n\
         Line two  \n\
         \n\
         * COULDN'T FIND ANY PLUGIN SUSPECTS *\n\n"
    ));

    let notice_only =
        AutoscanReportAssembler::new().assemble(&facts, AutoscanReportContributions::default());
    assert!(notice_only.contains(
        "### Checking for Plugin-related Errors\n\n\
         Line one  \n\
         \n\
         Line two  \n\n\
         ---\n\n"
    ));

    facts.plugin_limit_notice = Some("   \n\t  ".to_string());
    let blank_notice =
        AutoscanReportAssembler::new().assemble(&facts, AutoscanReportContributions::default());
    assert!(!blank_notice.contains("### Checking for Plugin-related Errors"));
}

#[test]
fn autoscan_report_assembler_owns_named_record_sorting_counts_and_legacy_prose() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            named_record_findings: Some(NamedRecordFindingAnalysisResult {
                findings: vec![
                    NamedRecordFinding {
                        record: "Weapon_Pistol".to_string(),
                        occurrences: 1,
                    },
                    NamedRecordFinding {
                        record: "ActorBase_Player".to_string(),
                        occurrences: 2,
                    },
                ],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    let actor = text.find("- ActorBase_Player | 2\n").unwrap();
    let weapon = text.find("- Weapon_Pistol | 1\n").unwrap();
    assert!(actor < weapon);
    assert!(text.contains(
        "[Last number counts how many times each Named Record shows up in the crash log.]\n"
    ));
    assert!(text.contains("These records were caught by Buffout 4"));
}

#[test]
fn autoscan_report_assembler_distinguishes_absent_from_completed_empty_named_records() {
    let absent = AutoscanReportAssembler::new()
        .assemble(&base_facts(), AutoscanReportContributions::default());
    let completed_empty = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            named_record_findings: Some(NamedRecordFindingAnalysisResult::default()),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(!absent.contains("### Checking for Named Records"));
    assert!(
        completed_empty
            .contains("### Checking for Named Records\n\n* COULDN'T FIND ANY NAMED RECORDS *\n\n")
    );
}

#[test]
fn autoscan_report_assembler_renders_error_information_placement_before_separator() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            crashgen_settings: Some(settings_result(
                "Compatibility notice",
                AutoscanReportPlacement::ErrorInformation,
            )),
            ..AutoscanReportContributions::default()
        },
    );

    let valid_status = text.find("valid version of Buffout 4").unwrap();
    let notice = text
        .find("**# ⚠️ NOTICE : Compatibility notice #**")
        .unwrap();
    let suspect_header = text
        .find("### Checking for Known Crash Messages, Errors and Suspects")
        .unwrap();

    assert!(valid_status < notice);
    assert!(notice < suspect_header);
    assert!(text.contains("**# ⚠️ NOTICE : Compatibility notice #**\n\n---\n\n### Checking"));
}

#[test]
fn autoscan_report_assembler_renders_settings_placement_under_settings_guidance() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            crashgen_settings: Some(settings_result(
                "Settings placement",
                AutoscanReportPlacement::Settings,
            )),
            ..AutoscanReportContributions::default()
        },
    );

    let settings_header = text
        .find("### Checking for Settings-related Issues")
        .unwrap();
    let settings_notice = text.find("# ⚠️ NOTICE : Settings placement #").unwrap();

    assert!(settings_header < settings_notice);
}

#[test]
fn autoscan_report_assembler_renders_disabled_setting_notices() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            crashgen_settings: Some(CrashgenSettingsAnalysisResult {
                expectation_outcomes: Vec::new(),
                disabled_setting_notices: vec![DisabledSettingNotice {
                    setting_name: "ArchiveLimit".to_string(),
                }],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(text.contains("### Checking for Settings-related Issues"));
    assert!(text.contains("ArchiveLimit is disabled in your Buffout 4 settings"));
}

#[test]
fn autoscan_report_assembler_renders_no_suspects_footer_when_no_findings_exist() {
    let text = AutoscanReportAssembler::new()
        .assemble(&base_facts(), AutoscanReportContributions::default());

    assert!(text.contains("* **NO SUSPECTS DETECTED** *"));
}

#[test]
fn autoscan_report_assembler_renders_fcx_content_from_run_setup() {
    let mut facts = base_facts();
    facts.fcx_setup = Some(Arc::new(crate::scan_run::CrashLogScanSetupResult {
        status: classic_scangame_core::GameSetupIntakeStatus::Ready,
        checks: Vec::new(),
        path_updates: Vec::new(),
        configuration_issues: vec![
            crate::ConfigIssue {
                file_path: PathBuf::from("Fallout4Custom.ini"),
                section: "Display".to_string(),
                setting: "iPresentInterval".to_string(),
                current_value: "1".to_string(),
                recommended_value: "0".to_string(),
                description: "Disable VSync".to_string(),
                severity: classic_scangame_core::IssueSeverity::Error,
            },
            crate::ConfigIssue {
                file_path: PathBuf::from("epo.ini"),
                section: "Particles".to_string(),
                setting: "iMaxDesired".to_string(),
                current_value: "10000".to_string(),
                recommended_value: "5000".to_string(),
                description: "Lower particle count".to_string(),
                severity: classic_scangame_core::IssueSeverity::Warning,
            },
            crate::ConfigIssue {
                file_path: PathBuf::from("Buffout4.toml"),
                section: String::new(),
                setting: "MemoryManager".to_string(),
                current_value: "false".to_string(),
                recommended_value: "true".to_string(),
                description: "Enable memory manager".to_string(),
                severity: classic_scangame_core::IssueSeverity::Info,
            },
            crate::ConfigIssue {
                file_path: PathBuf::from("WhitespaceSection.ini"),
                section: "   ".to_string(),
                setting: "bExample".to_string(),
                current_value: "0".to_string(),
                recommended_value: "1".to_string(),
                description: "Defensive blank section handling".to_string(),
                severity: classic_scangame_core::IssueSeverity::Info,
            },
        ],
        actions: Vec::new(),
        fatal_errors: Vec::new(),
        message: None,
        rendered_report: "Run-owned setup facts\n".to_string(),
    }));

    let text =
        AutoscanReportAssembler::new().assemble(&facts, AutoscanReportContributions::default());

    assert!(text.contains("FCX LOCAL FILE CHECKS ARE ENABLED"));
    assert!(text.contains("Use FCX only with crash logs from your own installation"));
    assert!(text.contains("Run-owned setup facts"));
    assert!(text.contains(
        "❌ DETECTED ISSUE: Disable VSync\n   File: Fallout4Custom.ini\n   Section: [Display]"
    ));
    assert!(text.contains(
        "⚠️ DETECTED ISSUE: Lower particle count\n   File: epo.ini\n   Section: [Particles]"
    ));
    assert!(text.contains(
        "ℹ️ DETECTED ISSUE: Enable memory manager\n   File: Buffout4.toml\n   Section: N/A"
    ));
    assert!(text.contains(
        "ℹ️ DETECTED ISSUE: Defensive blank section handling\n   File: WhitespaceSection.ini\n   Section: N/A"
    ));
}

#[test]
fn autoscan_report_assembler_owns_crash_suspect_presentation() {
    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            crash_suspects: Some(CrashSuspectAnalysisResult {
                findings: vec![
                    CrashSuspectFinding::MainErrorRule {
                        rule_id: "main-error".to_string(),
                        name: "Authored Suspect".to_string(),
                        severity: 5,
                    },
                    CrashSuspectFinding::DllInvolvement,
                ],
            }),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(text.contains(
        "- **Checking for Authored Suspect.................................. SUSPECT FOUND! > Severity : 5** \n\n-----\n"
    ));
    assert!(text.contains(
        "* NOTICE : MAIN ERROR REPORTS THAT A DLL FILE WAS INVOLVED IN THIS CRASH! * \nIf that dll file belongs to a mod, that mod is a prime suspect for the crash. \n\n-----\n"
    ));
}

#[test]
fn autoscan_report_assembler_sorts_solution_matches_by_plugin_load_order() {
    let guidance = ModGuidanceAnalysisResult {
        solutions: vec![
            ModSolutionGuidance {
                state: ModGuidanceMatchState::Matched,
                id: "later-authored-entry".to_string(),
                name: "Later Authored Entry".to_string(),
                description: "Later body".to_string(),
                matched_plugin_ids: vec!["10".to_string(), "02".to_string()],
            },
            ModSolutionGuidance {
                state: ModGuidanceMatchState::Matched,
                id: "middle-entry".to_string(),
                name: "Middle Entry".to_string(),
                description: "Middle body".to_string(),
                matched_plugin_ids: vec!["05".to_string()],
            },
        ],
        ..ModGuidanceAnalysisResult::default()
    };

    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            mod_guidance: Some(guidance),
            ..AutoscanReportContributions::default()
        },
    );

    let earlier = text.find("[02], [10] Later Authored Entry").unwrap();
    let middle = text.find("[05] Middle Entry").unwrap();
    assert!(earlier < middle);
}

#[test]
fn autoscan_report_assembler_omits_absent_mod_conflict_fix_line() {
    let guidance = ModGuidanceAnalysisResult {
        conflicts: vec![crate::ModConflictGuidance {
            state: ModGuidanceMatchState::Matched,
            mod_a: "Upscaling.dll".to_string(),
            mod_b: "FSR3_AA.dll".to_string(),
            name_a: "Upscaling".to_string(),
            name_b: "FSR 3 Antialiasing".to_string(),
            description: "The mods are redundant with each other.".to_string(),
            fix: None,
            link: None,
        }],
        ..ModGuidanceAnalysisResult::default()
    };

    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            mod_guidance: Some(guidance),
            ..AutoscanReportContributions::default()
        },
    );

    // The description is the whole body: no empty fix bullet sits between it and
    // the separator.
    assert!(text.contains(
        "**Upscaling ❌ CONFLICTS WITH : FSR 3 Antialiasing**\n\n\
         - The mods are redundant with each other.\n\n-----\n"
    ));
}

#[test]
fn autoscan_report_assembler_renders_mod_conflicts_as_markdown_bullet_lists() {
    // Each conflict renders its description, optional fix, and optional link as
    // bullet list items under a bold header so Discord and other CommonMark
    // viewers keep every field on its own line without relying on bare newlines
    // or 4-space indentation, while staying cleanly nested in raw text.
    let guidance = ModGuidanceAnalysisResult {
        conflicts: vec![
            crate::ModConflictGuidance {
                state: ModGuidanceMatchState::Matched,
                mod_a: "FROST.esp".to_string(),
                mod_b: "PPF.esm".to_string(),
                name_a: "Frost Survival Simulator".to_string(),
                name_b: "Previs Repair Pack".to_string(),
                description: "Using both mods can break precombines.\n".to_string(),
                fix: Some("    Remove PRP and switch to FROST Cell Fixes (FCF).   ".to_string()),
                link: Some("https://www.nexusmods.com/fallout4/mods/59652?tab=files".to_string()),
            },
            crate::ModConflictGuidance {
                state: ModGuidanceMatchState::Matched,
                mod_a: "DCGuard_Overhaul".to_string(),
                mod_b: "Guards.esp".to_string(),
                name_a: "The Fens Sheriff's Department".to_string(),
                name_b: "Varied Diamond City Guards".to_string(),
                description: "Line one.\n    Line two with indent.   ".to_string(),
                fix: Some("Use only one of these mods, not both at the same time.".to_string()),
                link: None,
            },
        ],
        ..ModGuidanceAnalysisResult::default()
    };

    let text = AutoscanReportAssembler::new().assemble(
        &base_facts(),
        AutoscanReportContributions {
            mod_guidance: Some(guidance),
            ..AutoscanReportContributions::default()
        },
    );

    assert!(
        text.contains(concat!(
            "> **[!] CAUTION : Conflicting mods detected**\n\n",
            "**Frost Survival Simulator ❌ CONFLICTS WITH : Previs Repair Pack**\n\n",
            "- Using both mods can break precombines.\n",
            "- Remove PRP and switch to FROST Cell Fixes (FCF).\n",
            "- Link: https://www.nexusmods.com/fallout4/mods/59652?tab=files\n",
            "\n-----\n\n",
            "**The Fens Sheriff's Department ❌ CONFLICTS WITH : Varied Diamond City Guards**\n\n",
            "- Line one.  \n",
            "  Line two with indent.\n",
            "- Use only one of these mods, not both at the same time.\n",
            "\n-----\n\n",
        )),
        "{text}"
    );
}

#[test]
fn write_autoscan_report_persists_str_content_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("crash-2026-01-01.log");
    let content = AutoscanReportAssembler::new()
        .assemble(&base_facts(), AutoscanReportContributions::default());

    let written_path = classic_shared_core::get_runtime()
        .block_on(write_autoscan_report(&log_path, &content))
        .unwrap();

    assert_eq!(
        written_path,
        dir.path().join("crash-2026-01-01-AUTOSCAN.md")
    );
    let persisted = std::fs::read_to_string(&written_path).unwrap();
    assert_eq!(persisted, content);
}
