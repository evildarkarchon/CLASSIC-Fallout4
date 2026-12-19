use super::*;
use crate::{AnalyzerErrorCode, AnalyzerKind};
use classic_database_core::{
    FormIdValueLookup, FormIdValueLookupEntry, FormIdValueLookupInMemoryReply,
};
use sqlx::sqlite::SqlitePoolOptions;
use tempfile::NamedTempFile;

fn plugin<'a>(name: &'a str, prefix: &'a str) -> FormIDPlugin<'a> {
    FormIDPlugin { name, prefix }
}

/// Creates an owned SQLite fixture that lacks the analyzer's active game table.
async fn wrong_game_sqlite_fixture() -> (NamedTempFile, std::path::PathBuf) {
    let file = NamedTempFile::new().expect("temporary SQLite file should be created");
    let path = file.path().to_path_buf();
    let connection = format!("sqlite://{}?mode=rwc", path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&connection)
        .await
        .expect("wrong-game SQLite fixture should open");
    sqlx::query(
        "CREATE TABLE Skyrim (formid TEXT NOT NULL, plugin TEXT NOT NULL, entry TEXT NOT NULL)",
    )
    .execute(&pool)
    .await
    .expect("wrong-game SQLite table should be created");
    pool.close().await;
    (file, path)
}

#[test]
fn analyze_aggregates_resolved_and_unresolved_identifiers() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0x01123456".to_string(),
                "Form ID: 0x01123456".to_string(),
                "Form ID: 0xFE123ABC".to_string(),
                "Form ID: 0x02999999".to_string(),
            ],
            plugins: vec![plugin("Regular.esp", "01"), plugin("Light.esl", "FE123")],
        }))
        .expect("semantic analysis should succeed");

    assert_eq!(
        result.findings,
        vec![
            FormIDFinding {
                identifier: "01123456".to_string(),
                occurrences: 2,
                plugin: Some("Regular.esp".to_string()),
                value_lookup_status: FormIDValueLookupStatus::Disabled,
                value: None,
            },
            FormIDFinding {
                identifier: "02999999".to_string(),
                occurrences: 1,
                plugin: None,
                value_lookup_status: FormIDValueLookupStatus::NotApplicable,
                value: None,
            },
            FormIDFinding {
                identifier: "FE123ABC".to_string(),
                occurrences: 1,
                plugin: Some("Light.esl".to_string()),
                value_lookup_status: FormIDValueLookupStatus::Disabled,
                value: None,
            },
        ]
    );
}

#[test]
fn analyze_returns_explicit_empty_success_when_no_identifiers_are_present() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &["no identifier on this line".to_string()],
            plugins: Vec::new(),
        }))
        .expect("no findings is a completed semantic result");

    assert_eq!(result, FormIDFindingAnalysisResult::default());
}

#[test]
fn analyze_ignores_ambiguous_generic_fe_plugins_but_resolves_indexed_light_plugins() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0xFE123ABC".to_string(),
                "Form ID: 0xFE456DEF".to_string(),
            ],
            plugins: vec![
                plugin("LegacyLightA.esl", "FE"),
                plugin("LegacyLightB.esl", "FE"),
                plugin("IndexedLight.esl", "FE123"),
            ],
        }))
        .expect("generic FE plugin markers must not fail semantic analysis");

    assert_eq!(result.findings.len(), 2);
    assert_eq!(
        result.findings[0].plugin.as_deref(),
        Some("IndexedLight.esl")
    );
    assert_eq!(
        result.findings[0].value_lookup_status,
        FormIDValueLookupStatus::Disabled
    );
    assert_eq!(result.findings[1].plugin, None);
    assert_eq!(
        result.findings[1].value_lookup_status,
        FormIDValueLookupStatus::NotApplicable
    );
}

/// Buffout wraps the two-digit load-order index once a load order passes the plugin
/// limit, so `[FF]` is followed by a second `[00]`, `[01]`, ... The plugins after the wrap
/// are over the limit and never loaded, so each prefix belongs to its first claimant and the
/// log must not fail.
#[test]
fn analyze_resolves_prefixes_wrapped_past_the_plugin_limit_to_their_first_plugin() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0x00012345".to_string(),
                "Form ID: 0x01ABCDEF".to_string(),
                "Form ID: 0x02ABCDEF".to_string(),
            ],
            plugins: vec![
                plugin("Fallout4.esm", "00"),
                plugin("Regular.esp", "01"),
                plugin("Middle.esp", "02"),
                plugin("LastFull.esp", "FF"),
                plugin("WrappedA.esp", "00"),
                plugin("WrappedB.esp", "01"),
            ],
        }))
        .expect("a load order wrapped past the plugin limit must not fail semantic analysis");

    let resolved: Vec<(&str, Option<&str>, FormIDValueLookupStatus)> = result
        .findings
        .iter()
        .map(|finding| {
            (
                finding.identifier.as_str(),
                finding.plugin.as_deref(),
                finding.value_lookup_status,
            )
        })
        .collect();
    assert_eq!(
        resolved,
        vec![
            (
                "00012345",
                Some("Fallout4.esm"),
                FormIDValueLookupStatus::Disabled
            ),
            (
                "01ABCDEF",
                Some("Regular.esp"),
                FormIDValueLookupStatus::Disabled
            ),
            (
                "02ABCDEF",
                Some("Middle.esp"),
                FormIDValueLookupStatus::Disabled
            ),
        ]
    );
}

#[test]
fn analyze_keeps_lookup_hits_and_misses_as_distinct_data() {
    let lookup = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
        "123456",
        "Found.esp",
        FormIdValueLookupInMemoryReply::Value(Some("Resolved value".to_string())),
    )]);
    let analyzer = FormIDFindingAnalyzer::new(lookup);
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0x01123456".to_string(),
                "Form ID: 0x02ABCDEF".to_string(),
            ],
            plugins: vec![plugin("Found.esp", "01"), plugin("Missing.esp", "02")],
        }))
        .expect("hit and miss are successful semantic outcomes");

    assert_eq!(
        result.findings[0].value_lookup_status,
        FormIDValueLookupStatus::Found
    );
    assert_eq!(result.findings[0].value.as_deref(), Some("Resolved value"));
    assert_eq!(
        result.findings[1].value_lookup_status,
        FormIDValueLookupStatus::Missing
    );
    assert_eq!(result.findings[1].value, None);
}

#[test]
fn analyze_maps_lookup_failure_to_the_shared_typed_error() {
    let lookup = FormIdValueLookup::in_memory(vec![FormIdValueLookupEntry::new(
        "123456",
        "Broken.esp",
        FormIdValueLookupInMemoryReply::OperationalFailure("fixture offline".to_string()),
    )]);
    let analyzer = FormIDFindingAnalyzer::new(lookup);
    let error = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &["Form ID: 0x01123456".to_string()],
            plugins: vec![plugin("Broken.esp", "01")],
        }))
        .expect_err("lookup failure must fail semantic analysis");

    assert_eq!(error.analyzer(), AnalyzerKind::FormIdFinding);
    assert_eq!(error.code(), AnalyzerErrorCode::OperationalFailure);
    assert!(error.message().contains("fixture offline"));
}

/// Ensures wrong-table SQLite configuration reaches the analyzer error envelope.
#[test]
fn analyze_maps_an_absent_active_game_table_to_operational_failure() {
    classic_shared_core::get_runtime().block_on(async {
        let (_file, path) = wrong_game_sqlite_fixture().await;
        let lookup = FormIdValueLookup::sqlite(path, "Fallout4".to_string())
            .await
            .expect("owned lookup should initialize before strict schema validation");
        let analyzer = FormIDFindingAnalyzer::new(lookup);

        let error = analyzer
            .analyze(FormIDFindingAnalysisInput {
                crash_lines: &["Form ID: 0x01123456".to_string()],
                plugins: vec![plugin("Broken.esp", "01")],
            })
            .await
            .expect_err("wrong-table lookup must not become a missing description");

        assert_eq!(error.analyzer(), AnalyzerKind::FormIdFinding);
        assert_eq!(error.code(), AnalyzerErrorCode::OperationalFailure);
        assert!(
            error
                .message()
                .contains("no initialized database exposes active game table \"Fallout4\"")
        );
    });
}

#[test]
fn analyze_rejects_invalid_plugin_prefix_as_typed_configuration_error() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let error = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &["Form ID: 0x01123456".to_string()],
            plugins: vec![plugin("Broken.esp", "1")],
        }))
        .expect_err("malformed load-order facts must be rejected");

    assert_eq!(error.analyzer(), AnalyzerKind::FormIdFinding);
    assert_eq!(error.code(), AnalyzerErrorCode::InvalidConfiguration);
}

#[test]
fn analyze_excludes_ff_dynamic_formids_and_retains_null_formid() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0xFF001234".to_string(),
                "Form ID: 0xffabcdef".to_string(),
                "Form ID: 0x00000000".to_string(),
                "Form ID: 0x0A001234".to_string(),
            ],
            plugins: vec![plugin("Fallout4.esm", "00"), plugin("ModA.esp", "0A")],
        }))
        .expect("FF exclusion and null FormID retention should succeed");

    assert_eq!(
        result.findings,
        vec![
            FormIDFinding {
                identifier: "00000000".to_string(),
                occurrences: 1,
                plugin: Some("Fallout4.esm".to_string()),
                value_lookup_status: FormIDValueLookupStatus::Disabled,
                value: None,
            },
            FormIDFinding {
                identifier: "0A001234".to_string(),
                occurrences: 1,
                plugin: Some("ModA.esp".to_string()),
                value_lookup_status: FormIDValueLookupStatus::Disabled,
                value: None,
            },
        ]
    );
}

#[test]
fn analyze_extracts_case_insensitive_formid_syntax_variants_and_normalizes_hex() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());
    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "  form id: 0x0a001234 - trailing context".to_string(),
                "FORM ID: 0x0A001234".to_string(),
                "Form Id: 0x0b002345".to_string(),
                "FormID: 0x0C003456".to_string(),
                "Form ID 0x0D004567".to_string(),
                "Form ID: 0X0e005678".to_string(),
            ],
            plugins: vec![plugin("ModA.esp", "0a")],
        }))
        .expect("case-insensitive and spacing/colon syntax variants should extract");

    let summary: Vec<(&str, u32, Option<&str>)> = result
        .findings
        .iter()
        .map(|finding| {
            (
                finding.identifier.as_str(),
                finding.occurrences,
                finding.plugin.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("0A001234", 2, Some("ModA.esp")),
            ("0B002345", 1, None),
            ("0C003456", 1, None),
            ("0D004567", 1, None),
            ("0E005678", 1, None),
        ]
    );
}

#[test]
fn analyze_handles_empty_input_non_matching_syntax_and_single_match_per_line() {
    let analyzer = FormIDFindingAnalyzer::new(FormIdValueLookup::disabled());

    let empty = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[],
            plugins: Vec::new(),
        }))
        .expect("empty crash_lines should return explicit empty success");
    assert_eq!(empty, FormIDFindingAnalysisResult::default());

    let result = classic_shared_core::get_runtime()
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &[
                "Form ID: 0x1234".to_string(),
                "Form ID: 0x123456789".to_string(),
                "Form ID: 01123456".to_string(),
                "Form ID: 0x0112345G".to_string(),
                "Form ID: 0x01111111 Form ID: 0x02222222".to_string(),
            ],
            plugins: Vec::new(),
        }))
        .expect("non-matching lines should be ignored while keeping first match per line");

    assert_eq!(
        result.findings,
        vec![FormIDFinding {
            identifier: "01111111".to_string(),
            occurrences: 1,
            plugin: None,
            value_lookup_status: FormIDValueLookupStatus::NotApplicable,
            value: None,
        }]
    );
}
