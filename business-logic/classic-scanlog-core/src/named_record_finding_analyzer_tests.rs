use super::*;
use std::sync::Arc;

#[test]
fn analyze_returns_distinct_records_with_occurrence_counts() {
    let analyzer = NamedRecordFindingAnalyzer::new(
        vec!["ActorBase".to_string(), "Weapon".to_string()],
        Vec::new(),
    )
    .unwrap();

    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                "ActorBase_Player".to_string(),
                "Weapon_Pistol".to_string(),
                "ActorBase_Player".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(
        result,
        NamedRecordFindingAnalysisResult {
            findings: vec![
                NamedRecordFinding {
                    record: "ActorBase_Player".to_string(),
                    occurrences: 2,
                },
                NamedRecordFinding {
                    record: "Weapon_Pistol".to_string(),
                    occurrences: 1,
                },
            ],
        }
    );
}

#[test]
fn completed_analysis_without_matches_is_an_explicit_empty_result() {
    let analyzer =
        NamedRecordFindingAnalyzer::new(vec!["ActorBase".to_string()], Vec::new()).unwrap();

    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &["unrelated evidence".to_string()],
        })
        .unwrap();

    assert_eq!(result, NamedRecordFindingAnalysisResult::default());
}

#[test]
fn construction_rejects_empty_patterns_with_shared_typed_error() {
    let error = NamedRecordFindingAnalyzer::new(vec!["  ".to_string()], Vec::new()).unwrap_err();

    assert_eq!(error.analyzer(), AnalyzerKind::NamedRecordFinding);
    assert_eq!(error.code(), AnalyzerErrorCode::InvalidConfiguration);
    assert_eq!(
        error.message(),
        "Named Record Finding target record must not be empty"
    );
}

#[test]
fn construction_compiles_matchers_and_analysis_filters_ignored_evidence() {
    let analyzer =
        NamedRecordFindingAnalyzer::new(vec!["ActorBase".to_string()], vec!["System".to_string()])
            .unwrap();

    assert!(analyzer.configuration.target_matcher.is_some());
    assert!(analyzer.configuration.ignore_matcher.is_some());
    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                "ActorBase_System".to_string(),
                "ActorBase_Player".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(
        result.findings,
        vec![NamedRecordFinding {
            record: "ActorBase_Player".to_string(),
            occurrences: 1,
        }]
    );
}

#[test]
fn analysis_matches_mixed_case_ascii_and_unicode_patterns() {
    let analyzer = NamedRecordFindingAnalyzer::new(
        vec!["actorbase".to_string(), "möd".to_string()],
        vec!["system".to_string(), "über".to_string()],
    )
    .unwrap();

    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                "AcToRbAsE_Player".to_string(),
                "ACTORBASE_SYSTEM".to_string(),
                "MÖD_Pläyer".to_string(),
                "MÖD_ÜBER".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(
        result.findings,
        vec![
            NamedRecordFinding {
                record: "AcToRbAsE_Player".to_string(),
                occurrences: 1,
            },
            NamedRecordFinding {
                record: "MÖD_Pläyer".to_string(),
                occurrences: 1,
            },
        ]
    );
}

#[test]
fn analysis_preserves_legacy_rsp_record_extraction() {
    let analyzer = NamedRecordFindingAnalyzer::new(vec!["Weapon".to_string()], Vec::new()).unwrap();
    let line = "[RSP+50] 0x12345678 0xABCD Weapon_Pistol".to_string();
    let expected = line.get(30..).unwrap().trim().to_string();

    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[line],
        })
        .unwrap();

    assert_eq!(result.findings[0].record, expected);
}

#[test]
fn one_immutable_handle_is_safe_for_concurrent_analysis_without_leaking_counts() {
    let analyzer = Arc::new(
        NamedRecordFindingAnalyzer::new(vec!["ActorBase".to_string()], Vec::new()).unwrap(),
    );
    let threads = (1..=8)
        .map(|occurrences| {
            let analyzer = Arc::clone(&analyzer);
            std::thread::spawn(move || {
                analyzer
                    .analyze(NamedRecordFindingAnalysisInput {
                        crash_lines: &vec!["ActorBase_Player".to_string(); occurrences],
                    })
                    .unwrap()
            })
        })
        .collect::<Vec<_>>();

    for (index, thread) in threads.into_iter().enumerate() {
        assert_eq!(
            thread.join().unwrap().findings[0].occurrences,
            index as u32 + 1
        );
    }
}

#[test]
fn immutable_analyzer_handle_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<NamedRecordFindingAnalyzer>();
}

#[test]
fn analysis_slices_rsp_lines_at_offset_30_and_aggregates_identical_records() {
    let analyzer = NamedRecordFindingAnalyzer::new(vec!["Weapon".to_string()], Vec::new()).unwrap();
    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                "[RSP+50]  0x00000123456789AB  Weapon_Pistol  ".to_string(),
                "[RSP+58]  0x0000099999999999  Weapon_Pistol".to_string(),
            ],
        })
        .unwrap();

    assert_eq!(
        result.findings,
        vec![NamedRecordFinding {
            record: "Weapon_Pistol".to_string(),
            occurrences: 2,
        }]
    );
}

#[test]
fn analysis_drops_short_whitespace_only_and_mid_char_rsp_lines() {
    let analyzer = NamedRecordFindingAnalyzer::new(vec!["Weapon".to_string()], Vec::new()).unwrap();
    let short_line = "[RSP+50] Weapon_Short".to_string();
    let exact_30_line = "[RSP+50] 0x123456 Weapon_Exact".to_string();
    let whitespace_tail_line = "[RSP+50] Weapon_OnlyInPrefix    ".to_string();
    let mid_utf8_line = "[RSP+50] 0x12345678 Weapon_abä_tail".to_string();
    let valid_line = "[RSP+60]  0x00000123456789AB  Weapon_Shotgun".to_string();

    assert!(short_line.len() < 30);
    assert_eq!(exact_30_line.len(), 30);
    assert!(whitespace_tail_line.len() > 30);
    assert!(!mid_utf8_line.is_char_boundary(30));

    let result = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                short_line,
                exact_30_line,
                whitespace_tail_line,
                mid_utf8_line,
                valid_line,
            ],
        })
        .unwrap();

    assert_eq!(
        result.findings,
        vec![NamedRecordFinding {
            record: "Weapon_Shotgun".to_string(),
            occurrences: 1,
        }]
    );
}

#[test]
fn analysis_trims_non_rsp_lines_and_handles_empty_inputs() {
    let analyzer = NamedRecordFindingAnalyzer::new(vec!["Weapon".to_string()], Vec::new()).unwrap();
    let trimmed = analyzer
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &[
                "   Weapon_Rifle  \t".to_string(),
                "Weapon_Rifle".to_string(),
            ],
        })
        .unwrap();
    assert_eq!(
        trimmed.findings,
        vec![NamedRecordFinding {
            record: "Weapon_Rifle".to_string(),
            occurrences: 2,
        }]
    );

    let empty_lines = analyzer
        .analyze(NamedRecordFindingAnalysisInput { crash_lines: &[] })
        .unwrap();
    assert_eq!(empty_lines, NamedRecordFindingAnalysisResult::default());

    let empty_targets = NamedRecordFindingAnalyzer::new(Vec::new(), Vec::new()).unwrap();
    let no_targets_result = empty_targets
        .analyze(NamedRecordFindingAnalysisInput {
            crash_lines: &["Weapon_Rifle".to_string()],
        })
        .unwrap();
    assert_eq!(
        no_targets_result,
        NamedRecordFindingAnalysisResult::default()
    );
}
