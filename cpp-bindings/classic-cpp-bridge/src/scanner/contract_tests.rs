use super::*;
// Imported here for the same reason: `contract.rs` names only `RecoveryPrompt`, because the
// descriptions inside one are read through it. The tests fabricate descriptions directly, so
// they need the type by name.
use classic_scan_presentation::RecoveryDecisionDescription;
// The request fixtures below build core requests directly, so they name the core
// source and setup types `contract.rs` no longer needs.
use classic_scanlog_core::{
    CrashLogScanFacts, CrashLogScanSetupContext, CrashLogScanSetupResult,
    StandardCrashLogScanSource, StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
use tempfile::tempdir;

const FIXTURE_LOG_SMALL: &str = include_str!(
    "../../../../business-logic/classic-scanlog-core/benches/fixtures/crash-0DB9300.log"
);
const SHARED_SCAN_RUN_MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/crash_log_scan_run/manifest.json"
));

/// Loads the language-neutral structured-failure corpus for CXX mapping tests.
fn shared_failure_fixtures() -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(SHARED_SCAN_RUN_MANIFEST)
        .expect("shared scan-run manifest should deserialize")["failureFixtures"]
        .clone()
}

fn sample_configuration() -> ffi::ScanRunConfigurationDto {
    ffi::ScanRunConfigurationDto {
        installation_root: "root".to_string(),
        game: ffi::ScanRunGameId::Fallout4,
        game_version: "auto".to_string(),
        show_formid_values: false,
        simplify_logs: false,
        formid_database_paths: Vec::new(),
        has_configured_unsolved_logs_destination: false,
        configured_unsolved_logs_destination: String::new(),
        has_max_concurrent: false,
        max_concurrent: 0,
    }
}

fn sample_targeted_source() -> ffi::ScanRunTargetedSourceDto {
    ffi::ScanRunTargetedSourceDto {
        inputs: vec!["first.log".to_string(), "second.log".to_string()],
    }
}

// --- Request fixtures -------------------------------------------------------
//
// The bridge no longer exports request constructors: frontends build every
// request through the Crash Log Scan Launch. These tests exercise execution,
// recovery and cancellation, which need hand-shaped configurations a launch
// cannot express, so they build the core request directly and wrap it the same
// way `scan_run_launch_request` does.

/// Projects the configuration DTO into the core configuration, honouring presence flags.
fn configuration_to_core(
    value: &ffi::ScanRunConfigurationDto,
) -> Result<contract::Configuration, String> {
    let installation_root = required_path(&value.installation_root, "installation_root")?;
    let game = scan_run_game_id_to_core(value.game)?;
    let max_concurrent = if value.has_max_concurrent {
        Some(value.max_concurrent)
    } else {
        None
    };
    let unsolved_logs_destination = optional_flagged_path(
        value.has_configured_unsolved_logs_destination,
        &value.configured_unsolved_logs_destination,
        "configured_unsolved_logs_destination",
    )?;

    Ok(contract::Configuration {
        installation_root,
        game,
        game_version: value.game_version.clone(),
        options: contract::Options::new(value.show_formid_values, value.simplify_logs),
        scan_facts: CrashLogScanFacts {
            formid_database_paths: value
                .formid_database_paths
                .iter()
                .map(PathBuf::from)
                .collect(),
            unsolved_logs_destination,
        },
        max_concurrent,
    })
}

/// Projects a flagged optional path, rejecting a present-but-blank value.
fn optional_flagged_path(
    has_value: bool,
    raw: &str,
    field: &str,
) -> Result<Option<PathBuf>, String> {
    if has_value {
        required_path(raw, field).map(Some)
    } else {
        Ok(None)
    }
}

/// Builds a non-FCX Standard request through the core constructor.
fn standard_request(
    configuration: &ffi::ScanRunConfigurationDto,
    source: &ffi::ScanRunStandardSourceDto,
    unsolved_logs: StandardUnsolvedLogsIntent,
) -> Result<Box<ScanRunRequest>, String> {
    let source = StandardCrashLogScanSource {
        base_directory: required_path(&source.base_directory, "base_directory")?,
        custom_scan_directory: optional_flagged_path(
            source.has_custom_scan_directory,
            &source.custom_scan_directory,
            "custom_scan_directory",
        )?,
        configured_documents_root: optional_flagged_path(
            source.has_configured_documents_root,
            &source.configured_documents_root,
            "configured_documents_root",
        )?,
    };
    Ok(Box::new(ScanRunRequest::from_core(
        contract::Request::standard(configuration_to_core(configuration)?, source, unsolved_logs),
    )))
}

/// Projects the Targeted source DTO into the core source.
fn targeted_source(value: &ffi::ScanRunTargetedSourceDto) -> TargetedCrashLogScanSource {
    TargetedCrashLogScanSource {
        inputs: value.inputs.iter().map(PathBuf::from).collect(),
    }
}

/// Builds a non-FCX Targeted request through the core constructor.
fn targeted_request(
    configuration: &ffi::ScanRunConfigurationDto,
    source: &ffi::ScanRunTargetedSourceDto,
) -> Result<Box<ScanRunRequest>, String> {
    Ok(Box::new(ScanRunRequest::from_core(
        contract::Request::targeted(configuration_to_core(configuration)?, targeted_source(source)),
    )))
}

/// Builds an FCX Targeted request with explicit run-scoped setup facts.
fn targeted_fcx_request(
    configuration: &ffi::ScanRunConfigurationDto,
    source: &ffi::ScanRunTargetedSourceDto,
    setup: &ffi::ScanRunSetupContextDto,
) -> Result<Box<ScanRunRequest>, String> {
    let setup = CrashLogScanSetupContext {
        game_root: optional_flagged_path(setup.has_game_root, &setup.game_root, "game_root")?,
        docs_root: optional_flagged_path(setup.has_docs_root, &setup.docs_root, "docs_root")?,
        game_exe_path: optional_flagged_path(
            setup.has_game_exe_path,
            &setup.game_exe_path,
            "game_exe_path",
        )?,
        xse_log_path: optional_flagged_path(
            setup.has_xse_log_path,
            &setup.xse_log_path,
            "xse_log_path",
        )?,
    };
    Ok(Box::new(ScanRunRequest::from_core(
        contract::Request::targeted_with_fcx(
            configuration_to_core(configuration)?,
            targeted_source(source),
            setup,
        ),
    )))
}

fn write_minimal_scan_yaml_tree(_root: &std::path::Path, data: &std::path::Path) {
    std::fs::create_dir_all(data.join("databases")).unwrap();
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.1.0\"\n",
            "  version_date: \"2026-06-30\"\n",
            "  default_ignorefile: |\n",
            "    CLASSIC_Ignore_Fallout4:\n",
            "      - IgnoreThis.dll\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "exclude_log_records:\n",
            "  - '(void*)'\n",
        ),
    )
    .unwrap();
    std::fs::write(
        data.join("databases").join("CLASSIC Fallout4.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
        ),
    )
    .unwrap();
    std::fs::write(
        data.join("CLASSIC Ignore.yaml"),
        "CLASSIC_Ignore_Fallout4: []\n",
    )
    .unwrap();
}


#[test]
fn cancellation_is_monotonic_and_observable() {
    let cancellation = scan_run_cancellation_new();
    assert!(!scan_run_cancellation_is_cancelled(&cancellation));

    scan_run_cancellation_cancel(&cancellation);

    assert!(scan_run_cancellation_is_cancelled(&cancellation));
}

#[test]
fn maps_every_core_enum_variant_to_a_typed_cxx_variant() {
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::Completed),
        ffi::ScanRunContractStatus::Completed
    );
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::NoCrashLogsFound),
        ffi::ScanRunContractStatus::NoCrashLogsFound
    );
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::SetupFailed),
        ffi::ScanRunContractStatus::SetupFailed
    );
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::CancelledBeforeDiscovery),
        ffi::ScanRunContractStatus::CancelledBeforeDiscovery
    );
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::Cancelled),
        ffi::ScanRunContractStatus::Cancelled
    );
    assert_eq!(
        map_run_status(CrashLogScanRunStatus::LocalIgnoreRecoveryRequired),
        ffi::ScanRunContractStatus::LocalIgnoreRecoveryRequired
    );

    assert_eq!(
        map_discovery_source(CrashLogScanDiscoverySource::Standard),
        ffi::ScanRunContractDiscoverySource::Standard
    );
    assert_eq!(
        map_discovery_source(CrashLogScanDiscoverySource::Targeted),
        ffi::ScanRunContractDiscoverySource::Targeted
    );

    assert_eq!(
        map_log_disposition(contract::LogDisposition::Succeeded),
        ffi::ScanRunContractLogDisposition::Succeeded
    );
    assert_eq!(
        map_log_disposition(contract::LogDisposition::Failed),
        ffi::ScanRunContractLogDisposition::Failed
    );
    assert_eq!(
        map_log_disposition(contract::LogDisposition::CancelledBeforeStart),
        ffi::ScanRunContractLogDisposition::CancelledBeforeStart
    );

    assert_eq!(
        map_log_failure_stage(contract::LogFailureStage::Analysis),
        ffi::ScanRunContractLogFailureStage::Analysis
    );
    assert_eq!(
        map_log_failure_stage(contract::LogFailureStage::ReportWrite),
        ffi::ScanRunContractLogFailureStage::ReportWrite
    );
    assert_eq!(
        map_log_failure_stage(contract::LogFailureStage::UnsolvedLogsFinalization),
        ffi::ScanRunContractLogFailureStage::UnsolvedLogsFinalization
    );

    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::RequestValidation),
        ffi::ScanRunContractInfrastructureErrorStage::RequestValidation
    );
    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::Discovery),
        ffi::ScanRunContractInfrastructureErrorStage::Discovery
    );
    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::Intake),
        ffi::ScanRunContractInfrastructureErrorStage::Intake
    );
    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::FormIdDatabaseAccess),
        ffi::ScanRunContractInfrastructureErrorStage::FormIdDatabaseAccess
    );
    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::Initialization),
        ffi::ScanRunContractInfrastructureErrorStage::Initialization
    );
    assert_eq!(
        map_infrastructure_error_stage(contract::InfrastructureErrorStage::InternalInvariant),
        ffi::ScanRunContractInfrastructureErrorStage::InternalInvariant
    );

    assert_eq!(
        map_phase(ScanProgressPhase::Setup),
        ffi::ScanRunContractProgressPhase::Setup
    );
    assert_eq!(
        map_phase(ScanProgressPhase::Parse),
        ffi::ScanRunContractProgressPhase::Parse
    );
    assert_eq!(
        map_phase(ScanProgressPhase::Analyze),
        ffi::ScanRunContractProgressPhase::Analyze
    );
    assert_eq!(
        map_phase(ScanProgressPhase::Finalize),
        ffi::ScanRunContractProgressPhase::Finalize
    );

    for (core, cxx) in [
        (
            classic_config_core::InstalledYamlDataRole::Main,
            ffi::ScanRunInstalledYamlDataRole::Main,
        ),
        (
            classic_config_core::InstalledYamlDataRole::Game,
            ffi::ScanRunInstalledYamlDataRole::Game,
        ),
    ] {
        assert_eq!(map_installed_yaml_data_role(core), cxx);
    }
    for (core, cxx) in [
        (
            classic_config_core::InstalledYamlDataProvenance::Updated,
            ffi::ScanRunInstalledYamlDataProvenance::Updated,
        ),
        (
            classic_config_core::InstalledYamlDataProvenance::Previous,
            ffi::ScanRunInstalledYamlDataProvenance::Previous,
        ),
        (
            classic_config_core::InstalledYamlDataProvenance::Bundled,
            ffi::ScanRunInstalledYamlDataProvenance::Bundled,
        ),
    ] {
        assert_eq!(map_installed_yaml_data_provenance(core), cxx);
    }
    for (core, cxx) in [
        (
            contract::LocalIgnoreRunState::Existing,
            ffi::ScanRunLocalIgnoreYamlDataState::Existing,
        ),
        (
            contract::LocalIgnoreRunState::Generated,
            ffi::ScanRunLocalIgnoreYamlDataState::Generated,
        ),
        (
            contract::LocalIgnoreRunState::RecoveryRequired,
            ffi::ScanRunLocalIgnoreYamlDataState::RecoveryRequired,
        ),
        (
            contract::LocalIgnoreRunState::ProceedWithoutIgnore,
            ffi::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore,
        ),
        (
            contract::LocalIgnoreRunState::ResetToDefault,
            ffi::ScanRunLocalIgnoreYamlDataState::ResetToDefault,
        ),
    ] {
        assert_eq!(map_local_ignore_yaml_data_state(core), cxx);
    }
    assert_eq!(
        map_local_ignore_recovery_decision(
            ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
        ),
        Ok(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore)
    );
    assert_eq!(
        map_local_ignore_recovery_decision(ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault,),
        Ok(contract::LocalIgnoreRecoveryDecision::ResetToDefault)
    );

    let diagnostic_pairs = [
        (
            contract::InstalledYamlDataRunDiagnosticKind::CacheUnavailable,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::CacheUnavailable,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::Missing,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::Missing,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::Read,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::Read,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::InvalidUtf8,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidUtf8,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::Parse,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::Parse,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::InvalidSchema,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidSchema,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::IncompatibleSchema,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::IncompatibleSchema,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::InvalidRoleData,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated,
        ),
        (
            contract::InstalledYamlDataRunDiagnosticKind::LocalIgnoreReset,
            ffi::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreReset,
        ),
    ];
    for (core, cxx) in diagnostic_pairs {
        assert_eq!(map_installed_yaml_data_diagnostic_kind(core), cxx);
    }
}

#[test]
fn structured_result_mapping_preserves_pairs_options_failures_and_paths() {
    let discovery = CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: vec![PathBuf::from("accepted-é.log")],
        rejected_inputs: vec![classic_scanlog_core::CrashLogScanRejectedInput {
            path: PathBuf::from("rejected.log"),
            reason: "unsupported".to_string(),
        }],
        searched_locations: vec![PathBuf::from("searched")],
    };
    let log = contract::LogResult {
        discovery_index: 4,
        crash_log: PathBuf::from("accepted-é.log"),
        autoscan_report: Some(PathBuf::from("accepted-é-AUTOSCAN.md")),
        disposition: contract::LogDisposition::Failed,
        failures: vec![
            contract::LogFailure {
                stage: contract::LogFailureStage::Analysis,
                message: "analysis failed".to_string(),
            },
            contract::LogFailure {
                stage: contract::LogFailureStage::ReportWrite,
                message: "write failed".to_string(),
            },
            contract::LogFailure {
                stage: contract::LogFailureStage::UnsolvedLogsFinalization,
                message: "move failed".to_string(),
            },
        ],
        message: Some("three failures".to_string()),
        moved_to_unsolved_logs: false,
        processing_time_us: 2_345,
        processing_time_ms: 2,
        formid_count: 3,
        plugin_count: 4,
        suspect_count: 5,
    };
    let dto = run_result_to_dto(contract::RunResult::from(contract::SettledRunResult {
        status: CrashLogScanRunStatus::Completed,
        discovery: Some(discovery),
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: Some(2),
        message: Some("completed with failures".to_string()),
        total: 1,
        succeeded: 0,
        failed: 1,
        unsolved: 0,
        cancelled: 0,
        logs: vec![log],
        observer_delivery_failure: None,
    }));

    assert!(dto.has_discovery);
    assert_eq!(
        dto.discovery.source,
        ffi::ScanRunContractDiscoverySource::Targeted
    );
    assert_eq!(dto.discovery.accepted_logs, vec!["accepted-é.log"]);
    assert_eq!(dto.discovery.rejected_inputs.len(), 1);
    assert_eq!(dto.discovery.rejected_inputs[0].path, "rejected.log");
    assert_eq!(dto.discovery.rejected_inputs[0].reason, "unsupported");
    assert!(!dto.has_installed_yaml_data);
    assert!(dto.has_effective_concurrency);
    assert_eq!(dto.effective_concurrency, 2);
    assert!(dto.has_message);
    assert_eq!(dto.message, "completed with failures");
    assert_eq!(dto.logs.len(), 1);
    assert_eq!(dto.logs[0].discovery_index, 4);
    assert!(dto.logs[0].has_autoscan_report);
    assert_eq!(dto.logs[0].autoscan_report, "accepted-é-AUTOSCAN.md");
    assert_eq!(
        dto.logs[0].disposition,
        ffi::ScanRunContractLogDisposition::Failed
    );
    assert_eq!(dto.logs[0].failures.len(), 3);
    assert_eq!(
        dto.logs[0].failures[2].stage,
        ffi::ScanRunContractLogFailureStage::UnsolvedLogsFinalization
    );
    assert_eq!(dto.logs[0].processing_time_us, 2_345);
    assert_eq!(dto.logs[0].processing_time_ms, 2);

    let error = infrastructure_error_to_dto(contract::InfrastructureError {
        stage: contract::InfrastructureErrorStage::FormIdDatabaseAccess,
        message: "database unavailable".to_string(),
        path: Some(PathBuf::from("database-é.db")),
        observer_delivery_failure: None,
    });
    assert_eq!(
        error.stage,
        ffi::ScanRunContractInfrastructureErrorStage::FormIdDatabaseAccess
    );
    assert_eq!(error.message, "database unavailable");
    assert!(error.has_path);
    assert_eq!(error.path, "database-é.db");
}

/// Loads the shared reset-outcome codes used by CXX continuation mapping tests.
fn shared_reset_outcomes() -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(SHARED_SCAN_RUN_MANIFEST)
        .expect("shared scan-run manifest should deserialize")["fixtures"]["installedYamlData"]
        ["resetOutcomes"]
        .clone()
}

#[test]
fn shared_failure_fixture_maps_every_cxx_failure_field() {
    let fixtures = shared_failure_fixtures();
    let log = &fixtures["logResult"];
    let stages = [
        contract::LogFailureStage::Analysis,
        contract::LogFailureStage::ReportWrite,
        contract::LogFailureStage::UnsolvedLogsFinalization,
    ];
    let failures = log["failures"]
        .as_array()
        .expect("shared log failures should be an array");
    let mapped = log_result_to_dto(contract::LogResult {
        discovery_index: log["discoveryIndex"].as_u64().expect("discovery index") as usize,
        crash_log: PathBuf::from(log["crashLog"].as_str().expect("crash log")),
        autoscan_report: log["autoscanReport"].as_str().map(PathBuf::from),
        disposition: contract::LogDisposition::Failed,
        failures: stages
            .into_iter()
            .zip(failures)
            .map(|(stage, failure)| contract::LogFailure {
                stage,
                message: failure["message"]
                    .as_str()
                    .expect("failure message")
                    .to_string(),
            })
            .collect(),
        message: Some(
            log["message"]
                .as_str()
                .expect("aggregate message")
                .to_string(),
        ),
        moved_to_unsolved_logs: log["movedToUnsolvedLogs"].as_bool().expect("movement flag"),
        processing_time_us: log["processingTimeUs"].as_u64().expect("microseconds"),
        processing_time_ms: log["processingTimeMs"].as_u64().expect("milliseconds"),
        formid_count: log["formidCount"].as_u64().expect("FormID count") as usize,
        plugin_count: log["pluginCount"].as_u64().expect("plugin count") as usize,
        suspect_count: log["suspectCount"].as_u64().expect("suspect count") as usize,
    });

    assert_eq!(
        mapped.discovery_index,
        log["discoveryIndex"].as_u64().unwrap() as usize
    );
    assert_eq!(mapped.crash_log, log["crashLog"].as_str().unwrap());
    assert!(!mapped.has_autoscan_report);
    assert_eq!(
        mapped.disposition,
        ffi::ScanRunContractLogDisposition::Failed
    );
    assert_eq!(mapped.failures.len(), failures.len());
    let expected_failure_stages = [
        ffi::ScanRunContractLogFailureStage::Analysis,
        ffi::ScanRunContractLogFailureStage::ReportWrite,
        ffi::ScanRunContractLogFailureStage::UnsolvedLogsFinalization,
    ];
    for ((mapped_failure, expected), expected_stage) in mapped
        .failures
        .iter()
        .zip(failures)
        .zip(expected_failure_stages)
    {
        assert_eq!(mapped_failure.stage, expected_stage);
        assert_eq!(
            mapped_failure.message,
            expected["message"].as_str().unwrap()
        );
    }
    assert_eq!(mapped.message, log["message"].as_str().unwrap());
    assert_eq!(
        mapped.moved_to_unsolved_logs,
        log["movedToUnsolvedLogs"].as_bool().unwrap()
    );

    let stage_pairs = [
        (
            contract::InfrastructureErrorStage::RequestValidation,
            ffi::ScanRunContractInfrastructureErrorStage::RequestValidation,
        ),
        (
            contract::InfrastructureErrorStage::Discovery,
            ffi::ScanRunContractInfrastructureErrorStage::Discovery,
        ),
        (
            contract::InfrastructureErrorStage::Intake,
            ffi::ScanRunContractInfrastructureErrorStage::Intake,
        ),
        (
            contract::InfrastructureErrorStage::FormIdDatabaseAccess,
            ffi::ScanRunContractInfrastructureErrorStage::FormIdDatabaseAccess,
        ),
        (
            contract::InfrastructureErrorStage::Initialization,
            ffi::ScanRunContractInfrastructureErrorStage::Initialization,
        ),
        (
            contract::InfrastructureErrorStage::InternalInvariant,
            ffi::ScanRunContractInfrastructureErrorStage::InternalInvariant,
        ),
    ];
    let infrastructure = fixtures["infrastructureErrors"]
        .as_array()
        .expect("shared infrastructure failures should be an array");
    assert_eq!(infrastructure.len(), stage_pairs.len());
    for ((core_stage, cxx_stage), expected) in stage_pairs.into_iter().zip(infrastructure) {
        let mapped = infrastructure_error_to_dto(contract::InfrastructureError {
            stage: core_stage,
            message: expected["message"].as_str().unwrap().to_string(),
            path: expected["path"].as_str().map(PathBuf::from),
            observer_delivery_failure: None,
        });
        assert_eq!(mapped.stage, cxx_stage);
        assert_eq!(mapped.message, expected["message"].as_str().unwrap());
        assert_eq!(mapped.has_path, !expected["path"].is_null());
        assert_eq!(mapped.path, expected["path"].as_str().unwrap_or_default());
    }
}

#[test]
fn event_mapping_covers_discovery_concurrency_and_every_log_variant() {
    let discovery = CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Standard,
        accepted_logs: vec![PathBuf::from("one.log")],
        rejected_inputs: Vec::new(),
        searched_locations: vec![PathBuf::from("root")],
    };
    let discovery_event = event_to_dto(contract::Event::DiscoveryCompleted(discovery));
    assert_eq!(
        discovery_event.kind,
        ffi::ScanRunContractEventKind::DiscoveryCompleted
    );
    assert_eq!(discovery_event.discovery.accepted_logs, vec!["one.log"]);
    assert!(
        discovery_event.rejection_display_lines.is_empty(),
        "discovery with no rejections should emit no rejection_display_lines"
    );

    let concurrency = event_to_dto(contract::Event::EffectiveConcurrencySelected {
        effective_concurrency: 3,
    });
    assert_eq!(
        concurrency.kind,
        ffi::ScanRunContractEventKind::EffectiveConcurrencySelected
    );
    assert_eq!(concurrency.effective_concurrency, 3);
    assert!(concurrency.rejection_display_lines.is_empty());

    let log = contract::LogEvent {
        discovery_index: 7,
        crash_log: PathBuf::from("one.log"),
        completed: 0,
        total: 2,
    };
    let queued = event_to_dto(contract::Event::LogQueued(log.clone()));
    assert_eq!(queued.kind, ffi::ScanRunContractEventKind::LogQueued);
    assert_eq!(queued.discovery_index, 7);
    assert_eq!(queued.crash_log, "one.log");
    assert!(queued.rejection_display_lines.is_empty());

    let started = event_to_dto(contract::Event::LogStarted(log.clone()));
    assert_eq!(started.kind, ffi::ScanRunContractEventKind::LogStarted);
    assert!(started.rejection_display_lines.is_empty());

    let phase = event_to_dto(contract::Event::LogPhase {
        log: log.clone(),
        phase: ScanProgressPhase::Analyze,
    });
    assert_eq!(phase.kind, ffi::ScanRunContractEventKind::LogPhase);
    assert_eq!(phase.phase, ffi::ScanRunContractProgressPhase::Analyze);
    assert!(phase.rejection_display_lines.is_empty());

    for (disposition, expected) in [
        (
            contract::LogDisposition::Succeeded,
            ffi::ScanRunContractLogDisposition::Succeeded,
        ),
        (
            contract::LogDisposition::Failed,
            ffi::ScanRunContractLogDisposition::Failed,
        ),
        (
            contract::LogDisposition::CancelledBeforeStart,
            ffi::ScanRunContractLogDisposition::CancelledBeforeStart,
        ),
    ] {
        let finished = event_to_dto(contract::Event::LogFinished {
            log: log.clone(),
            disposition,
        });
        assert_eq!(finished.kind, ffi::ScanRunContractEventKind::LogFinished);
        assert_eq!(finished.disposition, expected);
        assert!(finished.rejection_display_lines.is_empty());
    }
}

#[test]
fn discovery_event_populates_rejection_display_lines_while_keeping_display_lines_compact() {
    let discovery = CrashLogScanDiscoveryResult {
        source: CrashLogScanDiscoverySource::Targeted,
        accepted_logs: vec![PathBuf::from("C:/logs/crash-1.log")],
        rejected_inputs: vec![
            classic_scanlog_core::CrashLogScanRejectedInput {
                path: PathBuf::from("C:/picked/missing.log"),
                reason: "path does not exist".to_string(),
            },
            classic_scanlog_core::CrashLogScanRejectedInput {
                path: PathBuf::from("C:/picked/readme.txt"),
                reason: "unsupported Crash Log filename".to_string(),
            },
        ],
        searched_locations: Vec::new(),
    };
    let expected_compact = display_lines_to_dto(&render_event(&contract::Event::DiscoveryCompleted(
        discovery.clone(),
    )));
    let expected_rejections = display_lines_to_dto(&render_discovery_rejections(&discovery));

    let event = event_to_dto(contract::Event::DiscoveryCompleted(discovery));

    assert_eq!(event.kind, ffi::ScanRunContractEventKind::DiscoveryCompleted);
    assert_eq!(
        event.display_lines.len(),
        2,
        "live status bar display_lines must stay compact (accepted count + rejected count)"
    );
    assert_display_lines_match(&event.display_lines, &expected_compact);
    assert_display_lines_match(&event.rejection_display_lines, &expected_rejections);
}

#[test]
fn execute_without_observer_returns_targeted_rejections_as_a_terminal_result() {
    let request =
        targeted_request(&sample_configuration(), &sample_targeted_source()).unwrap();
    let cancellation = scan_run_cancellation_new();

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation =
        unsafe { scan_run_contract_execute(&request, &cancellation, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run") };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_result);
    assert!(!execution.has_error);
    assert_eq!(
        execution.result.status,
        ffi::ScanRunContractStatus::NoCrashLogsFound
    );
    assert!(execution.result.has_discovery);
    assert_eq!(execution.result.discovery.rejected_inputs.len(), 2);
    assert!(execution.result.logs.is_empty());
    assert!(!execution.result.has_installed_yaml_data);
}


#[test]
fn explicit_zero_concurrency_reaches_typed_request_validation_error() {
    let mut configuration = sample_configuration();
    configuration.has_max_concurrent = true;
    configuration.max_concurrent = 0;
    let request = targeted_request(&configuration, &sample_targeted_source()).unwrap();

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_error);
    assert_eq!(
        execution.error.stage,
        ffi::ScanRunContractInfrastructureErrorStage::RequestValidation
    );
    assert!(!execution.error.has_path);
    assert_eq!(
        execution.error.message,
        "max_concurrent must be greater than zero when supplied"
    );
}

#[test]
fn execute_covers_standard_no_logs_and_cancellation_before_discovery() {
    let temp = tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("Crash Logs").join("Pastebin")).unwrap();
    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    write_minimal_scan_yaml_tree(temp.path(), &temp.path().join("CLASSIC Data"));
    let documents = temp.path().join("Documents");
    std::fs::create_dir_all(&documents).unwrap();
    let source = ffi::ScanRunStandardSourceDto {
        base_directory: temp.path().to_string_lossy().into_owned(),
        has_custom_scan_directory: false,
        custom_scan_directory: String::new(),
        has_configured_documents_root: true,
        configured_documents_root: documents.to_string_lossy().into_owned(),
    };
    let request = standard_request(&configuration, &source, StandardUnsolvedLogsIntent::LeaveInPlace)
        .unwrap();
    let cancellation = scan_run_cancellation_new();

    // SAFETY: null is the documented representation of an omitted observer.
    let mut no_logs_operation =
        unsafe { scan_run_contract_execute(&request, &cancellation, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run") };
    let no_logs = scan_run_contract_execution_take_result(&mut no_logs_operation);
    assert!(no_logs.has_result, "{}", no_logs.error.message);
    assert_eq!(
        no_logs.result.status,
        ffi::ScanRunContractStatus::NoCrashLogsFound,
        "accepted={:?} logs={}",
        no_logs.result.discovery.accepted_logs,
        no_logs.result.logs.len()
    );
    assert_eq!(
        no_logs.result.discovery.source,
        ffi::ScanRunContractDiscoverySource::Standard
    );

    let cancelled = scan_run_cancellation_new();
    scan_run_cancellation_cancel(&cancelled);
    // SAFETY: null is the documented representation of an omitted observer.
    let mut cancelled_operation =
        unsafe { scan_run_contract_execute(&request, &cancelled, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run") };
    let cancelled_result = scan_run_contract_execution_take_result(&mut cancelled_operation);
    assert_eq!(
        cancelled_result.result.status,
        ffi::ScanRunContractStatus::CancelledBeforeDiscovery
    );
    assert!(!cancelled_result.result.has_discovery);
}

#[test]
fn setup_display_lines_project_render_setup_result_and_stay_empty_without_setup() {
    let setup = CrashLogScanSetupResult {
        status: classic_scanlog_core::GameSetupIntakeStatus::ActionRequired,
        checks: vec![classic_scanlog_core::GameSetupCheck {
            kind: classic_scanlog_core::GameSetupCheckKind::ExecutableVersion,
            state: classic_scanlog_core::GameSetupCheckState::Failed,
            message: "Executable mismatch".to_string(),
            details: vec!["detail".to_string()],
        }],
        path_updates: vec![classic_scanlog_core::GameSetupPathUpdate {
            kind: classic_scanlog_core::GameSetupPathUpdateKind::GameRoot,
            path: PathBuf::from("detected-game"),
        }],
        configuration_issues: vec![
            classic_scanlog_core::ConfigIssue {
                file_path: PathBuf::from("Fallout4.ini"),
                section: String::new(),
                setting: "setting".to_string(),
                current_value: "0".to_string(),
                recommended_value: "1".to_string(),
                description: "description".to_string(),
                severity: classic_scanlog_core::IssueSeverity::Warning,
            },
            classic_scanlog_core::ConfigIssue {
                file_path: PathBuf::from("Fallout4Custom.ini"),
                section: "Display".to_string(),
                setting: "iPresentInterval".to_string(),
                current_value: "1".to_string(),
                recommended_value: "0".to_string(),
                description: "Disable VSync".to_string(),
                severity: classic_scanlog_core::IssueSeverity::Error,
            },
        ],
        actions: vec![classic_scanlog_core::GameSetupRequiredAction::ChooseGameVersion],
        fatal_errors: vec!["fatal setup failure".to_string()],
        message: Some("Setup needs attention".to_string()),
        rendered_report: "# Setup".to_string(),
    };
    let expected = display_lines_to_dto(&render_setup_result(&setup));

    let with_setup = success_execution_result_dto(
        contract::RunResult::from(contract::SettledRunResult {
            status: CrashLogScanRunStatus::SetupFailed,
            discovery: None,
            setup: Some(setup),
            installed_yaml_data: None,
            effective_concurrency: None,
            message: None,
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        }),
        contract::ObserverFailurePolicy::ContinueRun,
        None,
    );
    assert_display_lines_match(&with_setup.setup_display_lines, &expected);
    assert!(
        with_setup.setup_display_lines.iter().all(|line| {
            line.segments
                .iter()
                .all(|segment| !segment.text.contains("# Setup"))
        }),
        "raw rendered_report must never be projected into setup_display_lines"
    );

    let without_setup = success_execution_result_dto(
        contract::RunResult::from(contract::SettledRunResult {
            status: CrashLogScanRunStatus::Completed,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            effective_concurrency: None,
            message: None,
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        }),
        contract::ObserverFailurePolicy::ContinueRun,
        None,
    );
    assert!(without_setup.setup_display_lines.is_empty());

    let infra_error = infrastructure_execution_result_dto(
        contract::InfrastructureError {
            stage: contract::InfrastructureErrorStage::Intake,
            message: "intake error".to_string(),
            path: None,
            observer_delivery_failure: None,
        },
        contract::ObserverFailurePolicy::ContinueRun,
    );
    assert!(infra_error.setup_display_lines.is_empty());

    let resume_error = execution_result_from_settled(
        Err(contract::ResumeError::ContinuationConsumed),
        contract::ObserverFailurePolicy::ContinueRun,
    );
    assert!(resume_error.setup_display_lines.is_empty());
    assert!(empty_execution_result_dto().setup_display_lines.is_empty());
}

#[test]
/// Verifies FCX execution projects setup Display Content with host-independent path fixtures.
fn execute_projects_setup_display_lines_for_fcx_runs() {
    let temp = tempdir().unwrap();
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    let log = temp.path().join("crash-bridge-fcx.log");
    std::fs::write(&log, FIXTURE_LOG_SMALL).unwrap();
    let documents = temp.path().join("Documents");
    std::fs::create_dir_all(&documents).unwrap();
    let game_root = temp.path().join("Fallout4");
    std::fs::create_dir_all(&game_root).unwrap();
    let game_exe = game_root.join("Fallout4.exe");
    std::fs::write(&game_exe, b"not a real PE").unwrap();

    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let setup = ffi::ScanRunSetupContextDto {
        has_game_root: true,
        game_root: game_root.to_string_lossy().into_owned(),
        has_docs_root: true,
        docs_root: documents.to_string_lossy().into_owned(),
        has_game_exe_path: true,
        game_exe_path: game_exe.to_string_lossy().into_owned(),
        has_xse_log_path: false,
        xse_log_path: String::new(),
    };
    let request = targeted_fcx_request(&configuration, &source, &setup).unwrap();

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_result, "{}", execution.error.message);
    assert_eq!(
        execution.result.status,
        ffi::ScanRunContractStatus::Completed
    );
    assert!(!execution.setup_display_lines.is_empty());
    assert_eq!(execution.setup_display_lines[0].segments.len(), 2);
    assert_eq!(
        execution.setup_display_lines[0].segments[0].kind,
        ffi::ScanRunDisplaySegmentKind::Text
    );
    assert_eq!(
        execution.setup_display_lines[0].segments[0].text,
        "FCX setup:"
    );
    assert_eq!(
        execution.setup_display_lines[0].segments[1].kind,
        ffi::ScanRunDisplaySegmentKind::Label
    );
    assert!(!execution.setup_display_lines[0].segments[1].text.is_empty());
    assert!(execution.result.has_installed_yaml_data);
    assert_eq!(
        execution.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::Existing
    );
    assert_eq!(
        execution.result.installed_yaml_data.main.role,
        ffi::ScanRunInstalledYamlDataRole::Main
    );
    assert_eq!(
        execution.result.installed_yaml_data.main.provenance,
        ffi::ScanRunInstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        execution.result.installed_yaml_data.main.schema_version,
        "2.0"
    );
    assert!(!execution.result.installed_yaml_data.main.sha256.is_empty());
    assert!(execution.result.installed_yaml_data.main.byte_len > 0);
    assert_eq!(
        execution.result.installed_yaml_data.game_file.role,
        ffi::ScanRunInstalledYamlDataRole::Game
    );
    assert!(
        !execution
            .result
            .installed_yaml_data
            .local_ignore_identity
            .sha256
            .is_empty()
    );
    assert!(
        execution
            .result
            .installed_yaml_data
            .local_ignore_identity
            .byte_len
            > 0
    );
}

#[test]
fn execute_projects_generated_local_ignore_metadata_and_diagnostic_at_the_final_seam() {
    let temp = tempdir().expect("create generated Local Ignore fixture root");
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    std::fs::remove_file(data.join("CLASSIC Ignore.yaml"))
        .expect("fixture Local Ignore should be removable");
    let log = temp.path().join("crash-bridge-generated-ignore.log");
    std::fs::write(&log, FIXTURE_LOG_SMALL).expect("write accepted Crash Log fixture");
    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let request = targeted_request(&configuration, &source)
        .expect("valid generated-ignore request should be constructible");

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_result, "{}", execution.error.message);
    assert!(!execution.has_error);
    assert!(execution.result.has_installed_yaml_data);
    assert_eq!(
        execution.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::Generated
    );
    assert!(
        execution
            .result
            .installed_yaml_data
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind
                == ffi::ScanRunInstalledYamlDataDiagnosticKind::LocalIgnoreGenerated)
    );
    assert!(
        execution
            .result
            .installed_yaml_data
            .local_ignore_identity
            .byte_len
            > 0
    );
}

#[test]
fn cxx_settlement_resumes_retained_recovery_once_and_projects_typed_replay_failure() {
    let temp = tempdir().expect("create Local Ignore recovery fixture root");
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    let ignore_path = data.join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, malformed_ignore).expect("write malformed Local Ignore fixture");
    let log = temp.path().join("crash-bridge-recovery.log");
    std::fs::write(&log, FIXTURE_LOG_SMALL).expect("write accepted Crash Log fixture");
    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let request = targeted_request(&configuration, &source)
        .expect("valid recovery request should be constructible");

    // SAFETY: null is the documented representation of an omitted observer.
    let mut initial_operation = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };
    assert!(scan_run_contract_execution_has_pending_recovery(
        &initial_operation
    ));
    let initial = scan_run_contract_execution_take_result(&mut initial_operation);
    assert!(initial.has_result, "{}", initial.error.message);
    assert_eq!(
        initial.result.status,
        ffi::ScanRunContractStatus::LocalIgnoreRecoveryRequired
    );
    assert_eq!(
        initial.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::RecoveryRequired
    );
    // The prompt reaches C++ from a real paused run, not just from a fabricated one.
    // This fixture's Main YAML retains a usable default, so both decisions are offered;
    // the withheld case is proven in the Rust renderer's own tests, which can vary that
    // fact without needing a second scan fixture.
    assert!(initial.has_recovery_prompt);
    assert!(!initial.recovery_prompt.context_lines.is_empty());
    assert_eq!(
        initial.recovery_prompt.context_lines[0].segments[0].text,
        "Installed YAML Data"
    );
    assert!(!initial.recovery_prompt.lines.is_empty());
    assert_eq!(
        initial
            .recovery_prompt
            .decisions
            .iter()
            .map(|description| (description.decision, description.available))
            .collect::<Vec<_>>(),
        vec![
            (
                ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                true
            ),
            (
                ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault,
                true
            ),
        ]
    );
    let retained_discovery = initial.result.discovery.accepted_logs.clone();
    let retained_main_identity = initial.result.installed_yaml_data.main.sha256.clone();
    let retained_game_identity = initial.result.installed_yaml_data.game_file.sha256.clone();
    let pending = scan_run_contract_execution_take_pending_recovery(&mut initial_operation)
        .expect("recovery result must offer its pending recovery");

    // CXX enums can carry a non-exhaustive sentinel; rejecting it must not claim retained work.
    let invalid_settlement = ffi::ScanRunLocalIgnoreRecoverySettlement {
        has_decision: true,
        decision: ffi::ScanRunLocalIgnoreRecoveryDecision { repr: u8::MAX },
    };
    // SAFETY: null is the documented representation of an omitted observer.
    let invalid_error = unsafe {
        scan_run_pending_recovery_settle(
            &pending,
            invalid_settlement,
            std::ptr::null(),
            ffi::ScanRunObserverFailurePolicy::ContinueRun,
        )
    }
    .err()
    .expect("an unknown recovery decision must be rejected");
    assert!(invalid_error.contains("unsupported ScanRunLocalIgnoreRecoveryDecision discriminant"));

    // The settled run must use the retained snapshot rather than reading the now-invalid file.
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        b"invalid: [unterminated",
    )
    .expect("mutate selected Main YAML after pause");
    let resumed = settle(
        &pending,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
    );
    assert!(resumed.has_result, "{}", resumed.error.message);
    assert_eq!(resumed.result.status, ffi::ScanRunContractStatus::Completed);
    assert_eq!(resumed.result.discovery.accepted_logs, retained_discovery);
    assert_eq!(
        resumed.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore
    );
    assert_eq!(
        resumed.result.installed_yaml_data.main.sha256,
        retained_main_identity
    );
    assert_eq!(
        resumed.result.installed_yaml_data.game_file.sha256,
        retained_game_identity
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("read malformed Local Ignore after resume"),
        malformed_ignore
    );

    assert_consumed_replay(&settle(
        &pending,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
    ));
}

/// Reset backup and replacement failures retain stable CXX path and publication metadata.
#[test]
fn cxx_resume_operational_errors_preserve_every_stable_reset_outcome_field() {
    for (error, expected_kind, expected_code) in [
        (
            contract::ResumeError::LocalIgnoreResetBackupFailure(
                contract::LocalIgnoreResetFailure {
                    path: PathBuf::from("C:/backup"),
                    stage: None,
                    message: "backup failed".to_string(),
                },
            ),
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetBackupFailure,
            "local_ignore_reset_backup_failure",
        ),
        (
            contract::ResumeError::LocalIgnoreResetReplacementFailure(
                contract::LocalIgnoreResetFailure {
                    path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
                    stage: Some(contract::LocalIgnoreResetFailureStage::Publish),
                    message: "replacement failed".to_string(),
                },
            ),
            ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetReplacementFailure,
            "local_ignore_reset_replacement_failure",
        ),
    ] {
        let projected = super::resume_error_to_dto(error);
        assert_eq!(projected.kind, expected_kind);
        assert_eq!(projected.code, expected_code);
        assert!(projected.has_path);
        if expected_kind == ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetReplacementFailure
        {
            assert!(projected.has_stage);
            assert_eq!(
                projected.stage,
                ffi::ScanRunLocalIgnoreResetFailureStage::Publish
            );
        }
    }
}

/// Visible replacement durability uncertainty retains the complete CXX recovery receipt.
#[test]
fn cxx_resume_durability_unknown_preserves_recovery_receipt() {
    let expected = shared_reset_outcomes();
    let malformed_identity = classic_config_core::YamlDataContentIdentity::from_bytes(b"malformed");
    let backup_identity = malformed_identity.clone();
    let replacement_identity =
        classic_config_core::YamlDataContentIdentity::from_bytes(b"defaults");
    let projected =
        super::resume_error_to_dto(contract::ResumeError::LocalIgnoreResetDurabilityUnknown(
            Box::new(contract::LocalIgnoreResetDurabilityUnknownError {
                path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
                backup_path: PathBuf::from("C:/CLASSIC/backups/local-ignore.bak"),
                malformed_identity: malformed_identity.clone(),
                backup_identity: backup_identity.clone(),
                replacement_identity: replacement_identity.clone(),
                message: "replacement visible; durability unknown".to_string(),
            }),
        ));

    assert_eq!(
        projected.kind,
        ffi::ScanRunContractResumeErrorKind::LocalIgnoreResetDurabilityUnknown
    );
    assert_eq!(
        projected.code,
        expected["durabilityUnknownCode"]
            .as_str()
            .expect("shared durability-unknown code should be a string")
    );
    assert!(projected.has_path);
    assert!(projected.has_backup_path);
    assert!(projected.has_durability_receipt);
    assert!(!projected.has_stage);
    assert_eq!(
        projected.malformed_identity.sha256,
        malformed_identity.sha256_hex()
    );
    assert_eq!(
        projected.backup_identity.sha256,
        backup_identity.sha256_hex()
    );
    assert_eq!(
        projected.replacement_identity.sha256,
        replacement_identity.sha256_hex()
    );
}

#[test]
fn execute_preserves_typed_intake_failure_stage_and_relevant_path() {
    let temp = tempdir().unwrap();
    let log = temp.path().join("crash-bridge-intake-failure.log");
    std::fs::write(&log, FIXTURE_LOG_SMALL).unwrap();
    let missing_data = temp.path().join("missing-data");
    let mut configuration = sample_configuration();
    configuration.installation_root = missing_data.to_string_lossy().into_owned();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let request = targeted_request(&configuration, &source).unwrap();

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(!execution.has_result);
    assert!(execution.has_error);
    assert_eq!(
        execution.error.stage,
        ffi::ScanRunContractInfrastructureErrorStage::Intake
    );
    assert!(execution.error.has_path);
    assert_eq!(
        execution.error.path,
        missing_data.join("CLASSIC Data").to_string_lossy()
    );
}

// --- Display Content flattening --------------------------------------------------------
//
// These do not pin wording. Wording is pinned once, in `classic-scan-presentation`, and
// asserting it again here would mean one rewording produced two diffs and two chances to
// disagree. What these prove is narrower: that a typed segment reaches C++ with its payload
// in the field its kind selects, that the fields the kind does not select stay empty, and
// that a count's noun is the one Rust already agreed with the value.

/// Builds a line carrying one segment of every kind, in taxonomy order.
///
/// `Name` is included even though no render path emits one yet: the taxonomy is fixed for
/// this version, so the flattening for a kind that arrives later is settled now rather than
/// bolted on then.
fn every_segment_kind() -> DisplayLine {
    DisplayLine {
        severity: DisplaySeverity::Warning,
        segments: vec![
            DisplaySegment::Text("fixed prose"),
            DisplaySegment::Label("a display label"),
            DisplaySegment::Count {
                value: 1,
                noun: "log",
            },
            DisplaySegment::Path(PathBuf::from("crash-é.log")),
            DisplaySegment::Name("a domain name".to_string()),
            DisplaySegment::Emphasis("set apart".to_string()),
        ],
    }
}

#[test]
/// Every segment kind crosses with its payload in the field the tag selects.
fn each_display_segment_kind_flattens_into_exactly_its_own_fields() {
    let lines = display_lines_to_dto(&[every_segment_kind()]);
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line.severity, ffi::ScanRunDisplaySeverity::Warning);
    assert_eq!(line.segments.len(), 6, "segments must not be dropped");

    let expected = [
        (
            ffi::ScanRunDisplaySegmentKind::Text,
            "fixed prose",
            "",
            0_u64,
        ),
        (
            ffi::ScanRunDisplaySegmentKind::Label,
            "a display label",
            "",
            0,
        ),
        // The noun rides in `text` because CXX has no payload-carrying enum to put it in.
        (ffi::ScanRunDisplaySegmentKind::Count, "log", "", 1),
        (ffi::ScanRunDisplaySegmentKind::Path, "", "crash-é.log", 0),
        (ffi::ScanRunDisplaySegmentKind::Name, "a domain name", "", 0),
        (ffi::ScanRunDisplaySegmentKind::Emphasis, "set apart", "", 0),
    ];
    for (index, (kind, text, path, count)) in expected.into_iter().enumerate() {
        let segment = &line.segments[index];
        assert_eq!(segment.kind, kind, "segment {index} changed kind");
        assert_eq!(segment.text, text, "segment {index} text");
        assert_eq!(segment.path, path, "segment {index} path");
        assert_eq!(segment.count, count, "segment {index} count");
    }
}

#[test]
/// Segments keep the order Rust put them in, so a frontend can concatenate blindly.
fn display_segments_cross_in_reading_order() {
    let lines = display_lines_to_dto(&[every_segment_kind()]);
    let kinds: Vec<_> = lines[0]
        .segments
        .iter()
        .map(|segment| segment.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            ffi::ScanRunDisplaySegmentKind::Text,
            ffi::ScanRunDisplaySegmentKind::Label,
            ffi::ScanRunDisplaySegmentKind::Count,
            ffi::ScanRunDisplaySegmentKind::Path,
            ffi::ScanRunDisplaySegmentKind::Name,
            ffi::ScanRunDisplaySegmentKind::Emphasis,
        ]
    );
}

#[test]
/// A count crosses with the noun Rust resolved, not one the adapter could re-derive.
fn a_count_crosses_with_the_noun_that_agrees_with_its_value() {
    let one = DisplayLine {
        severity: DisplaySeverity::Info,
        segments: vec![DisplaySegment::Count {
            value: 1,
            noun: "log",
        }],
    };
    let many = DisplayLine {
        severity: DisplaySeverity::Info,
        segments: vec![DisplaySegment::Count {
            value: 0,
            noun: "logs",
        }],
    };
    let lines = display_lines_to_dto(&[one, many]);
    assert_eq!(lines[0].segments[0].count, 1);
    assert_eq!(lines[0].segments[0].text, "log");
    assert_eq!(lines[1].segments[0].count, 0);
    assert_eq!(lines[1].segments[0].text, "logs");
}

#[test]
/// Every severity has a distinct CXX twin, so no line arrives more or less grave.
fn every_display_severity_maps_to_its_own_cxx_twin() {
    for (core, expected) in [
        (DisplaySeverity::Info, ffi::ScanRunDisplaySeverity::Info),
        (DisplaySeverity::Notice, ffi::ScanRunDisplaySeverity::Notice),
        (
            DisplaySeverity::Warning,
            ffi::ScanRunDisplaySeverity::Warning,
        ),
        (
            DisplaySeverity::Failure,
            ffi::ScanRunDisplaySeverity::Failure,
        ),
        (
            DisplaySeverity::Success,
            ffi::ScanRunDisplaySeverity::Success,
        ),
    ] {
        let lines = display_lines_to_dto(&[DisplayLine {
            severity: core,
            segments: Vec::new(),
        }]);
        assert_eq!(lines[0].severity, expected);
    }
}

#[test]
/// An infrastructure failure crosses with the lines Rust rendered for it.
fn an_infrastructure_error_envelope_carries_the_lines_core_rendered() {
    let build = || contract::InfrastructureError {
        stage: contract::InfrastructureErrorStage::FormIdDatabaseAccess,
        message: "database unavailable".to_string(),
        path: Some(PathBuf::from("database.db")),
        observer_delivery_failure: None,
    };
    let expected = display_lines_to_dto(&render_infrastructure_error(&build()));
    let envelope =
        infrastructure_execution_result_dto(build(), contract::ObserverFailurePolicy::CancelRun);

    assert!(envelope.has_error);
    assert_display_lines_match(&envelope.display_lines, &expected);
}

/// Builds one resume failure of every kind, so no variant reaches C++ untested.
///
/// `Infrastructure` is deliberately absent: `execution_result_from_settled` routes it into the
/// infrastructure arm rather than the resume arm, and
/// [`an_infrastructure_error_envelope_carries_the_lines_core_rendered`] covers that path.
fn every_resume_failure() -> Vec<contract::ResumeError> {
    let identity = classic_config_core::YamlDataContentIdentity::from_bytes(b"malformed");
    vec![
        contract::ResumeError::ContinuationConsumed,
        contract::ResumeError::LocalIgnoreResetConflict(contract::LocalIgnoreResetConflictError {
            expected_identity: identity.clone(),
            actual_identity: Some(classic_config_core::YamlDataContentIdentity::from_bytes(
                b"changed",
            )),
            backup_path: Some(PathBuf::from("C:/CLASSIC/backups/local-ignore.bak")),
        }),
        contract::ResumeError::LocalIgnoreResetBackupFailure(contract::LocalIgnoreResetFailure {
            path: PathBuf::from("C:/backup"),
            stage: None,
            message: "backup failed".to_string(),
        }),
        contract::ResumeError::LocalIgnoreResetReplacementFailure(
            contract::LocalIgnoreResetFailure {
                path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
                stage: Some(contract::LocalIgnoreResetFailureStage::Publish),
                message: "replacement failed".to_string(),
            },
        ),
        contract::ResumeError::LocalIgnoreResetDurabilityUnknown(Box::new(
            contract::LocalIgnoreResetDurabilityUnknownError {
                path: PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"),
                backup_path: PathBuf::from("C:/CLASSIC/backups/local-ignore.bak"),
                malformed_identity: identity.clone(),
                backup_identity: identity.clone(),
                replacement_identity: classic_config_core::YamlDataContentIdentity::from_bytes(
                    b"defaults",
                ),
                message: "replacement visible; durability unknown".to_string(),
            },
        )),
    ]
}

#[test]
/// Every resume failure crosses with the lines Rust rendered for it, and keeps its stable code.
///
/// The code stays on the DTO because it is machine-facing identity a consumer matches on; it
/// stays out of the rendered lines because a sentence is not where a code belongs.
///
/// Every variant, not just the simplest, because each carries different retained facts — a
/// conflict's two identities, a failure's publication stage, a durability receipt's three
/// hashes — and a frontend that renders nothing but these lines has no second route to them.
fn every_resume_error_envelope_carries_the_lines_core_rendered_without_the_code() {
    for error in every_resume_failure() {
        let code = error.kind().as_str();
        let expected = display_lines_to_dto(&render_resume_error(&error));
        let envelope =
            execution_result_from_settled(Err(error), contract::ObserverFailurePolicy::CancelRun);

        assert!(envelope.has_resume_error, "{code} lost its payload");
        assert!(envelope.observer_delivery_failure_display_lines.is_empty());
        assert_eq!(envelope.resume_error.code, code);
        assert!(
            !envelope.display_lines.is_empty(),
            "{code} reached C++ with nothing to say"
        );
        assert_display_lines_match(&envelope.display_lines, &expected);
        for line in &envelope.display_lines {
            for segment in &line.segments {
                assert_ne!(
                    segment.text, code,
                    "the stable resume error code reached a sentence"
                );
            }
        }
    }
}

#[test]
/// A moved-from envelope says nothing, rather than repeating what was already taken.
fn an_emptied_execution_envelope_carries_no_display_lines() {
    assert!(empty_execution_result_dto().display_lines.is_empty());
}

/// Asserts two flattened line sequences are the same line for line and segment for segment.
///
/// Written out rather than derived, because the CXX shared structs implement no equality.
fn assert_display_lines_match(
    actual: &[ffi::ScanRunDisplayLine],
    expected: &[ffi::ScanRunDisplayLine],
) {
    assert_eq!(actual.len(), expected.len(), "line count changed");
    for (index, (actual_line, expected_line)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            actual_line.severity, expected_line.severity,
            "line {index} lost the severity core gave it"
        );
        assert_eq!(
            actual_line.plain_text, expected_line.plain_text,
            "line {index} plain_text diverged"
        );
        assert_eq!(
            actual_line.segments.len(),
            expected_line.segments.len(),
            "line {index} changed segment count"
        );
        for (position, (actual_segment, expected_segment)) in actual_line
            .segments
            .iter()
            .zip(&expected_line.segments)
            .enumerate()
        {
            assert_eq!(
                actual_segment.kind, expected_segment.kind,
                "line {index} segment {position} kind"
            );
            assert_eq!(
                actual_segment.text, expected_segment.text,
                "line {index} segment {position} text"
            );
            assert_eq!(
                actual_segment.path, expected_segment.path,
                "line {index} segment {position} path"
            );
            assert_eq!(
                actual_segment.count, expected_segment.count,
                "line {index} segment {position} count"
            );
        }
    }
}

// --- Local Ignore recovery prompt ------------------------------------------------------
//
// These do not pin wording either. What they prove is that the prompt crosses whole: the
// decision Rust named, the label it resolved, the description it wrote, and — the fact this
// type exists for — whether this run can honor the decision at all.

#[test]
/// A run paused on Local Ignore recovery crosses with the prompt Rust rendered for it.
fn a_recovery_required_envelope_carries_the_prompt_core_rendered() {
    let build = || contract::RunResult::from(contract::SettledRunResult {
        status: CrashLogScanRunStatus::LocalIgnoreRecoveryRequired,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: Some("Local Ignore requires a recovery decision".to_string()),
        total: 0,
        succeeded: 0,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    });
    let expected = recovery_prompt_to_dto(&render_local_ignore_recovery(None, None));
    let envelope = success_execution_result_dto(
        build(),
        contract::ObserverFailurePolicy::CancelRun,
        None,
    );

    assert!(envelope.has_recovery_prompt);
    assert_display_lines_match(
        &envelope.recovery_prompt.context_lines,
        &expected.context_lines,
    );
    assert_display_lines_match(&envelope.recovery_prompt.lines, &expected.lines);
    assert_decisions_match(&envelope.recovery_prompt.decisions, &expected.decisions);

    // When a pending recovery was taken, the envelope reuses its prompt verbatim — preserving
    // its retained-discovery count even when `discovery` is `None`.
    let pending_prompt = render_local_ignore_recovery(None, Some(3));
    let expected_from_pending = recovery_prompt_to_dto(&pending_prompt);
    let envelope_from_pending = success_execution_result_dto(
        build(),
        contract::ObserverFailurePolicy::CancelRun,
        Some(&pending_prompt),
    );
    assert!(envelope_from_pending.has_recovery_prompt);
    assert_display_lines_match(
        &envelope_from_pending.recovery_prompt.context_lines,
        &expected_from_pending.context_lines,
    );
    assert_display_lines_match(
        &envelope_from_pending.recovery_prompt.lines,
        &expected_from_pending.lines,
    );
    assert_decisions_match(
        &envelope_from_pending.recovery_prompt.decisions,
        &expected_from_pending.decisions,
    );
    assert!(
        envelope_from_pending
            .recovery_prompt
            .lines
            .iter()
            .any(|line| line.segments.iter().any(|seg| seg.count == 3)),
        "envelope should preserve the pending prompt's retained-discovery count verbatim"
    );
}

#[test]
/// A run that is not waiting on a decision carries no prompt for a frontend to show.
fn a_terminal_envelope_carries_no_recovery_prompt() {
    let result = success_execution_result_dto(
        contract::RunResult::from(contract::SettledRunResult {
            status: CrashLogScanRunStatus::Completed,
            discovery: None,
            setup: None,
            installed_yaml_data: None,
            effective_concurrency: None,
            message: None,
            total: 0,
            succeeded: 0,
            failed: 0,
            unsolved: 0,
            cancelled: 0,
            logs: Vec::new(),
            observer_delivery_failure: None,
        }),
        contract::ObserverFailurePolicy::CancelRun,
        None,
    );

    assert!(!result.has_recovery_prompt);
    assert!(result.recovery_prompt.context_lines.is_empty());
    assert!(result.recovery_prompt.lines.is_empty());
    assert!(result.recovery_prompt.decisions.is_empty());

    let failed = infrastructure_execution_result_dto(
        contract::InfrastructureError {
            stage: contract::InfrastructureErrorStage::Discovery,
            message: "discovery failed".to_string(),
            path: None,
            observer_delivery_failure: None,
        },
        contract::ObserverFailurePolicy::CancelRun,
    );
    assert!(!failed.has_recovery_prompt);
    assert!(!empty_execution_result_dto().has_recovery_prompt);
}

#[test]
/// Every recovery decision crosses with its own availability rather than a shared flag.
///
/// This is the whole point of the type. A C++ frontend reading `available` off the decision
/// it is about to offer cannot repeat the gap this closed, where the fact lived beside the
/// prompt and two frontends never looked at it.
fn each_recovery_decision_crosses_with_its_own_availability() {
    let prompt = recovery_prompt_to_dto(&RecoveryPrompt {
        context_lines: vec![DisplayLine {
            severity: DisplaySeverity::Info,
            segments: vec![DisplaySegment::Text("Installed YAML Data")],
        }],
        lines: Vec::new(),
        decisions: vec![
            RecoveryDecisionDescription {
                decision: contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                label: "Proceed Without Ignore",
                description: vec![DisplaySegment::Text("proceed")],
                available: true,
            },
            RecoveryDecisionDescription {
                decision: contract::LocalIgnoreRecoveryDecision::ResetToDefault,
                label: "Reset To Default",
                description: vec![DisplaySegment::Text("reset")],
                available: false,
            },
        ],
    });

    assert_eq!(prompt.context_lines.len(), 1);
    assert_eq!(prompt.context_lines[0].segments[0].text, "Installed YAML Data");

    assert_eq!(prompt.decisions.len(), 2);
    assert_eq!(
        prompt.decisions[0].decision,
        ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore
    );
    assert_eq!(prompt.decisions[0].label, "Proceed Without Ignore");
    assert!(prompt.decisions[0].available);
    assert_eq!(
        prompt.decisions[1].decision,
        ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault
    );
    assert_eq!(prompt.decisions[1].label, "Reset To Default");
    assert!(!prompt.decisions[1].available);
}

#[test]
/// A decision's description crosses with the same segment flattening its lines use.
fn a_recovery_decision_description_flattens_like_any_other_segments() {
    let prompt = recovery_prompt_to_dto(&RecoveryPrompt {
        context_lines: Vec::new(),
        lines: Vec::new(),
        decisions: vec![RecoveryDecisionDescription {
            decision: contract::LocalIgnoreRecoveryDecision::ResetToDefault,
            label: "Reset To Default",
            description: vec![
                DisplaySegment::Text("back up"),
                DisplaySegment::Path(PathBuf::from("CLASSIC Ignore.yaml")),
                DisplaySegment::Count {
                    value: 1,
                    noun: "file",
                },
            ],
            available: true,
        }],
    });

    let segments = &prompt.decisions[0].description;
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].kind, ffi::ScanRunDisplaySegmentKind::Text);
    assert_eq!(segments[0].text, "back up");
    assert_eq!(segments[1].kind, ffi::ScanRunDisplaySegmentKind::Path);
    assert_eq!(segments[1].path, "CLASSIC Ignore.yaml");
    assert!(segments[1].text.is_empty());
    assert_eq!(segments[2].kind, ffi::ScanRunDisplaySegmentKind::Count);
    assert_eq!(segments[2].count, 1);
    assert_eq!(segments[2].text, "file");
}

#[test]
/// Both contract decisions have a distinct CXX twin, so none is silently offered as the other.
fn every_recovery_decision_maps_to_its_own_cxx_twin() {
    for (core, expected) in [
        (
            contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
            ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
        ),
        (
            contract::LocalIgnoreRecoveryDecision::ResetToDefault,
            ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault,
        ),
    ] {
        assert_eq!(map_local_ignore_recovery_decision_to_dto(core), expected);
        // Round trip: the inbound half must resolve the twin back to the decision it named,
        // or a frontend would answer with something other than what it was offered.
        assert_eq!(map_local_ignore_recovery_decision(expected), Ok(core));
    }
}

/// Asserts two flattened decision lists describe the same decisions the same way.
///
/// Written out rather than derived, for the reason [`assert_display_lines_match`] is: the CXX
/// shared structs implement no equality.
fn assert_decisions_match(
    actual: &[ffi::ScanRunRecoveryDecisionDescription],
    expected: &[ffi::ScanRunRecoveryDecisionDescription],
) {
    assert_eq!(actual.len(), expected.len(), "decision count changed");
    for (index, (actual_decision, expected_decision)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            actual_decision.decision, expected_decision.decision,
            "decision {index} identity"
        );
        assert_eq!(
            actual_decision.label, expected_decision.label,
            "decision {index} label"
        );
        assert_eq!(
            actual_decision.available, expected_decision.available,
            "decision {index} availability"
        );
        assert_eq!(
            actual_decision.description_plain, expected_decision.description_plain,
            "decision {index} description_plain diverged"
        );
        assert_eq!(
            actual_decision.description.len(),
            expected_decision.description.len(),
            "decision {index} changed segment count"
        );
        for (position, (actual_segment, expected_segment)) in actual_decision
            .description
            .iter()
            .zip(&expected_decision.description)
            .enumerate()
        {
            assert_eq!(
                actual_segment.kind, expected_segment.kind,
                "decision {index} segment {position} kind"
            );
            assert_eq!(
                actual_segment.text, expected_segment.text,
                "decision {index} segment {position} text"
            );
            assert_eq!(
                actual_segment.path, expected_segment.path,
                "decision {index} segment {position} path"
            );
            assert_eq!(
                actual_segment.count, expected_segment.count,
                "decision {index} segment {position} count"
            );
        }
    }
}

/// One targeted run paused on a malformed Local Ignore, with the control it was started under.
struct PausedCxxRun {
    temp: tempfile::TempDir,
    ignore_path: std::path::PathBuf,
    malformed_ignore: &'static [u8],
    cancellation: Box<ScanRunCancellation>,
    execution: Box<ScanRunContractExecution>,
    initial: ffi::ScanRunContractExecutionResult,
}

/// Executes a targeted run over a malformed Local Ignore until it pauses for recovery.
fn paused_cxx_run(log_name: &str) -> PausedCxxRun {
    let temp = tempdir().expect("create pending recovery fixture root");
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    let malformed_ignore: &'static [u8] = b"CLASSIC_Ignore_Fallout4: [unterminated";
    let ignore_path = data.join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, malformed_ignore).expect("write malformed Local Ignore fixture");
    let log = temp.path().join(log_name);
    std::fs::write(&log, FIXTURE_LOG_SMALL).expect("write accepted Crash Log fixture");
    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let request = targeted_request(&configuration, &source)
        .expect("valid recovery request should be constructible");
    let cancellation = scan_run_cancellation_new();
    // SAFETY: null is the documented representation of an omitted observer.
    let mut execution =
        unsafe { scan_run_contract_execute(&request, &cancellation, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run") };
    let initial = scan_run_contract_execution_take_result(&mut execution);
    assert_eq!(
        initial.result.status,
        ffi::ScanRunContractStatus::LocalIgnoreRecoveryRequired,
        "{}",
        initial.error.message
    );
    PausedCxxRun {
        temp,
        ignore_path,
        malformed_ignore,
        cancellation,
        execution,
        initial,
    }
}

/// Builds the bridge's optional-decision settlement value.
fn settlement(
    decision: Option<ffi::ScanRunLocalIgnoreRecoveryDecision>,
) -> ffi::ScanRunLocalIgnoreRecoverySettlement {
    ffi::ScanRunLocalIgnoreRecoverySettlement {
        has_decision: decision.is_some(),
        // Ignored when `has_decision` is false; any in-range value keeps the struct well formed.
        decision: decision.unwrap_or(ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
    }
}

/// Settles through the bridge with no observer.
fn settle(
    pending: &ScanRunPendingRecovery,
    decision: Option<ffi::ScanRunLocalIgnoreRecoveryDecision>,
) -> ffi::ScanRunContractExecutionResult {
    // SAFETY: null is the documented representation of an omitted observer.
    unsafe { scan_run_pending_recovery_settle(pending, settlement(decision), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun) }
        .expect("an in-range settlement should reach an envelope")
}

/// Asserts an envelope is the typed consumed-continuation replay.
fn assert_consumed_replay(envelope: &ffi::ScanRunContractExecutionResult) {
    assert!(!envelope.has_result);
    assert!(!envelope.has_error);
    assert!(envelope.has_resume_error);
    assert_eq!(
        envelope.resume_error.kind,
        ffi::ScanRunContractResumeErrorKind::ContinuationConsumed
    );
    assert_eq!(envelope.resume_error.code, "scan_run_continuation_consumed");
}

/// Asserts no Autoscan Report and no Local Ignore backup exist below the fixture root.
fn assert_nothing_written(paused: &PausedCxxRun) {
    assert_eq!(
        std::fs::read(&paused.ignore_path).expect("read malformed Local Ignore"),
        paused.malformed_ignore
    );
    assert!(
        std::fs::read_dir(paused.temp.path())
            .expect("read fixture root")
            .filter_map(Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().contains("AUTOSCAN"))
    );
    assert!(!paused.temp.path().join("CLASSIC Backup").exists());
}

#[test]
/// A paused run offers a pending recovery whose prompt is the one Rust rendered for the pause.
fn cxx_pending_recovery_carries_the_rendered_prompt() {
    let mut paused = paused_cxx_run("crash-bridge-pending.log");

    assert!(scan_run_contract_execution_has_pending_recovery(
        &paused.execution
    ));
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");
    assert!(!scan_run_contract_execution_has_pending_recovery(
        &paused.execution
    ));
    assert!(
        scan_run_contract_execution_take_pending_recovery(&mut paused.execution).is_err(),
        "the pending recovery is offered once"
    );

    let prompt = scan_run_pending_recovery_prompt(&pending);
    assert!(paused.initial.has_recovery_prompt);
    assert!(!prompt.context_lines.is_empty());
    assert_display_lines_match(
        &prompt.context_lines,
        &paused.initial.recovery_prompt.context_lines,
    );
    assert_display_lines_match(&prompt.lines, &paused.initial.recovery_prompt.lines);
    assert_decisions_match(&prompt.decisions, &paused.initial.recovery_prompt.decisions);
    assert!(
        prompt.lines.iter().any(|line| line
            .segments
            .iter()
            .any(|segment| segment.text == "Retained discovery:")),
        "pending recovery prompt should carry the retained-discovery line"
    );
    assert!(!scan_run_pending_recovery_cancellation_requested(&pending));
}

#[test]
/// A run that did not pause offers no pending recovery, and taking one throws.
fn cxx_execution_without_a_pause_offers_no_pending_recovery() {
    let root = tempdir().expect("create empty root");
    let mut configuration = sample_configuration();
    configuration.installation_root = root.path().to_string_lossy().into_owned();
    let request = targeted_request(&configuration, &sample_targeted_source())
        .expect("valid request should be constructible");
    // SAFETY: null is the documented representation of an omitted observer.
    let mut execution = unsafe {
        scan_run_contract_execute(&request, &scan_run_cancellation_new(), std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun).expect("a valid observer failure policy should run")
    };

    assert!(!scan_run_contract_execution_has_pending_recovery(&execution));
    let error = scan_run_contract_execution_take_pending_recovery(&mut execution)
        .err()
        .expect("a run that did not pause has no pending recovery");
    assert!(error.contains("no pending recovery"));
}

#[test]
/// Settling with each decision resumes the same discovered Crash Logs into a terminal envelope.
fn cxx_settling_with_each_decision_resumes_the_same_crash_logs() {
    for (decision, state) in [
        (
            ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
            ffi::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore,
        ),
        (
            ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault,
            ffi::ScanRunLocalIgnoreYamlDataState::ResetToDefault,
        ),
    ] {
        let mut paused = paused_cxx_run("crash-bridge-settle.log");
        let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
            .expect("a paused run should offer its pending recovery");

        let settled = settle(&pending, Some(decision));

        assert!(settled.has_result, "{}", settled.error.message);
        assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Completed);
        assert_eq!(
            settled.result.discovery.accepted_logs,
            paused.initial.result.discovery.accepted_logs
        );
        assert_eq!(settled.result.installed_yaml_data.local_ignore_state, state);
        // A settled envelope is never waiting on a decision again.
        assert!(!settled.has_recovery_prompt);
        assert!(!settled.display_lines.is_empty());
        assert!(!scan_run_cancellation_is_cancelled(&paused.cancellation));
    }
}

#[test]
/// Settling with no decision is abandonment: the run's own control is cancelled, nothing written.
///
/// This is the C++ frontends' whole cancel path in one call, so the assertions are the ones a
/// user would notice: the run reads as cancelled over the retained discovery, it still describes
/// itself, nothing on disk changed, and the spent claim reports the typed replay envelope. The
/// observer is absent because `ScanRunObserver` is a C++ virtual class Rust cannot implement;
/// "an abandoned run emits nothing" is pinned in `classic-cli/tests/test_scan_run_contract.cpp`.
fn cxx_settling_without_a_decision_cancels_the_run_and_touches_nothing() {
    let mut paused = paused_cxx_run("crash-bridge-settle-abandon.log");
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");

    let settled = settle(&pending, None);

    assert!(settled.has_result, "{}", settled.error.message);
    assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Cancelled);
    assert_eq!(
        settled.result.discovery.accepted_logs,
        paused.initial.result.discovery.accepted_logs
    );
    assert_eq!(settled.result.logs.len(), 1);
    assert_eq!(
        settled.result.logs[0].disposition,
        ffi::ScanRunContractLogDisposition::CancelledBeforeStart
    );
    // A cancelled run still describes itself; the C++ frontends render these rather than
    // composing a cancellation sentence of their own.
    assert!(!settled.display_lines.is_empty());
    // The control the caller handed to `scan_run_contract_execute`, not a fresh one.
    assert!(scan_run_cancellation_is_cancelled(&paused.cancellation));
    assert!(scan_run_pending_recovery_cancellation_requested(&pending));
    assert_nothing_written(&paused);
    assert_consumed_replay(&settle(&pending, None));
}

#[test]
/// A run cancelled before its pending recovery is read says so, and settling then writes nothing.
fn cxx_pending_recovery_reports_an_already_cancelled_run() {
    let mut paused = paused_cxx_run("crash-bridge-settle-cancelled.log");
    scan_run_cancellation_cancel(&paused.cancellation);
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");

    assert!(scan_run_pending_recovery_cancellation_requested(&pending));
    // Reset To Default is the one decision that could write; cancellation still wins.
    let settled = settle(
        &pending,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault),
    );

    assert!(settled.has_result, "{}", settled.error.message);
    assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Cancelled);
    assert_nothing_written(&paused);
}

#[test]
/// Replaying a settlement, with or without a decision, is the consumed envelope.
fn cxx_settling_twice_reports_the_consumed_envelope() {
    let mut paused = paused_cxx_run("crash-bridge-settle-replay.log");
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");

    let settled = settle(
        &pending,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
    );
    assert!(settled.has_result, "{}", settled.error.message);

    assert_consumed_replay(&settle(&pending, None));
    // Reset To Default is the one decision that could write had the claim survived.
    assert_consumed_replay(&settle(
        &pending,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault),
    ));
}

#[test]
/// An out-of-range decision is rejected before it can spend the pending recovery.
fn cxx_settling_rejects_an_out_of_range_decision_without_claiming() {
    let mut paused = paused_cxx_run("crash-bridge-settle-invalid.log");
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");
    let invalid = ffi::ScanRunLocalIgnoreRecoverySettlement {
        has_decision: true,
        decision: ffi::ScanRunLocalIgnoreRecoveryDecision { repr: u8::MAX },
    };

    // SAFETY: null is the documented representation of an omitted observer.
    let error = unsafe { scan_run_pending_recovery_settle(&pending, invalid, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun) }
        .err()
        .expect("an unknown recovery decision must be rejected");
    assert!(error.contains("unsupported ScanRunLocalIgnoreRecoveryDecision discriminant"));

    // An out-of-range value is ignored when no decision is claimed, like any other `has_` pair.
    let ignored = ffi::ScanRunLocalIgnoreRecoverySettlement {
        has_decision: false,
        decision: ffi::ScanRunLocalIgnoreRecoveryDecision { repr: u8::MAX },
    };
    // SAFETY: null is the documented representation of an omitted observer.
    let settled = unsafe { scan_run_pending_recovery_settle(&pending, ignored, std::ptr::null(), ffi::ScanRunObserverFailurePolicy::ContinueRun) }
        .expect("no decision has nothing out of range to reject");
    assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Cancelled);
}

// --- Observer delivery failure ---------------------------------------------------------
//
// `ScanRunObserver` is a C++ virtual class Rust cannot implement, so the C++ suites own the
// end-to-end delivery tests. These pin the envelope projection and the policy mapping.

#[test]
/// A delivery failure Rust reports crosses on the envelope, whatever its payload, with Display Content matched to policy.
fn the_envelope_reports_a_delivery_failure_from_a_result_or_an_infrastructure_error() {
    let failure = || Some(contract::ObserverDeliveryFailure::new("progress view lost"));
    for policy in [
        contract::ObserverFailurePolicy::CancelRun,
        contract::ObserverFailurePolicy::ContinueRun,
    ] {
        let expected_lines = display_lines_to_dto(&[render_observer_delivery_failure(policy)]);
        let completed = success_execution_result_dto(
            contract::RunResult::from(contract::SettledRunResult {
                status: CrashLogScanRunStatus::Completed,
                discovery: None,
                setup: None,
                installed_yaml_data: None,
                effective_concurrency: None,
                message: None,
                total: 0,
                succeeded: 0,
                failed: 0,
                unsolved: 0,
                cancelled: 0,
                logs: Vec::new(),
                observer_delivery_failure: failure(),
            }),
            policy,
            None,
        );
        assert!(completed.has_observer_delivery_failure);
        assert_eq!(
            completed.observer_delivery_failure_message,
            "progress view lost"
        );
        assert_display_lines_match(
            &completed.observer_delivery_failure_display_lines,
            &expected_lines,
        );

        let failed = infrastructure_execution_result_dto(
            contract::InfrastructureError {
                stage: contract::InfrastructureErrorStage::Intake,
                message: "intake failed".to_string(),
                path: None,
                observer_delivery_failure: failure(),
            },
            policy,
        );
        assert!(failed.has_observer_delivery_failure);
        assert_eq!(failed.observer_delivery_failure_message, "progress view lost");
        assert_display_lines_match(
            &failed.observer_delivery_failure_display_lines,
            &expected_lines,
        );
    }

    let empty = empty_execution_result_dto();
    assert!(!empty.has_observer_delivery_failure);
    assert!(empty.observer_delivery_failure_message.is_empty());
    assert!(empty.observer_delivery_failure_display_lines.is_empty());
}

#[test]
/// An envelope whose run delivered every event reports no delivery failure.
fn the_envelope_reports_no_delivery_failure_when_none_happened() {
    let request = targeted_request(&sample_configuration(), &sample_targeted_source())
        .expect("sample request should be constructible");
    let cancellation = scan_run_cancellation_new();
    scan_run_cancellation_cancel(&cancellation);
    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(
            &request,
            &cancellation,
            std::ptr::null(),
            ffi::ScanRunObserverFailurePolicy::CancelRun,
        )
    }
    .expect("a valid policy should run");
    let envelope = scan_run_contract_execution_take_result(&mut operation);
    assert!(!envelope.has_observer_delivery_failure);
    assert!(envelope.observer_delivery_failure_message.is_empty());
    assert!(envelope.observer_delivery_failure_display_lines.is_empty());
}

#[test]
/// An out-of-range policy is rejected before the run starts or the pending recovery is spent.
fn an_out_of_range_observer_failure_policy_is_rejected_before_anything_runs() {
    let request = targeted_request(&sample_configuration(), &sample_targeted_source())
        .expect("sample request should be constructible");
    let invalid = ffi::ScanRunObserverFailurePolicy { repr: u8::MAX };
    // SAFETY: null is the documented representation of an omitted observer.
    let error = unsafe {
        scan_run_contract_execute(
            &request,
            &scan_run_cancellation_new(),
            std::ptr::null(),
            invalid,
        )
    }
    .err()
    .expect("an unknown policy must be rejected");
    assert!(error.contains("unsupported ScanRunObserverFailurePolicy discriminant"));

    let mut paused = paused_cxx_run("crash-bridge-settle-invalid-policy.log");
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("a paused run should offer its pending recovery");
    let no_decision = || ffi::ScanRunLocalIgnoreRecoverySettlement {
        has_decision: false,
        decision: ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
    };
    // SAFETY: null is the documented representation of an omitted observer.
    let rejected =
        unsafe { scan_run_pending_recovery_settle(&pending, no_decision(), std::ptr::null(), invalid) }
            .err()
            .expect("an unknown policy must be rejected when settling");
    assert!(rejected.contains("unsupported ScanRunObserverFailurePolicy discriminant"));
    // Nothing was claimed, so the pending recovery still settles.
    // SAFETY: null is the documented representation of an omitted observer.
    let settled = unsafe {
        scan_run_pending_recovery_settle(
            &pending,
            no_decision(),
            std::ptr::null(),
            ffi::ScanRunObserverFailurePolicy::ContinueRun,
        )
    }
    .expect("a valid policy should settle");
    assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Cancelled);
}

// --- Installed YAML Data warning lines -------------------------------------------------

#[test]
/// Clean first-run Local Ignore generation leaves `installed_yaml_data_warning_lines` empty
/// while keeping the structured `ScanRunInstalledYamlDataRunDataDto` intact.
fn clean_generated_local_ignore_emits_no_installed_yaml_data_warning_lines() {
    let temp = tempdir().expect("create generated Local Ignore fixture root");
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    std::fs::remove_file(data.join("CLASSIC Ignore.yaml"))
        .expect("fixture Local Ignore should be removable");
    let log = temp.path().join("crash-bridge-warning-clean-generated.log");
    std::fs::write(&log, FIXTURE_LOG_SMALL).expect("write accepted Crash Log fixture");
    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![log.to_string_lossy().into_owned()],
    };
    let request = targeted_request(&configuration, &source)
        .expect("valid generated-ignore request should be constructible");

    // SAFETY: null is the documented representation of an omitted observer.
    let mut operation = unsafe {
        scan_run_contract_execute(
            &request,
            &scan_run_cancellation_new(),
            std::ptr::null(),
            ffi::ScanRunObserverFailurePolicy::ContinueRun,
        )
        .expect("a valid observer failure policy should run")
    };
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_result, "{}", execution.error.message);
    assert!(execution.result.has_installed_yaml_data);
    assert_eq!(
        execution.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::Generated
    );
    assert!(execution.installed_yaml_data_warning_lines.is_empty());
}

#[test]
/// Paused recovery and `ProceedWithoutIgnore` emit no warning lines, while `ResetToDefault`
/// projects the focused actionable warning block with durable backup/replacement paths and
/// retains structured `ScanRunInstalledYamlDataRunDataDto`.
fn recovery_and_reset_project_installed_yaml_data_warning_lines_without_dropping_structured_dto() {
    let mut paused_proceed = paused_cxx_run("crash-bridge-warning-proceed.log");
    assert!(paused_proceed.initial.installed_yaml_data_warning_lines.is_empty());
    let pending_proceed =
        scan_run_contract_execution_take_pending_recovery(&mut paused_proceed.execution)
            .expect("paused run should offer pending recovery");
    let proceeded = settle(
        &pending_proceed,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
    );
    assert!(proceeded.has_result, "{}", proceeded.error.message);
    assert!(proceeded.result.has_installed_yaml_data);
    assert_eq!(
        proceeded.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::ProceedWithoutIgnore
    );
    assert!(proceeded.installed_yaml_data_warning_lines.is_empty());

    let mut paused_reset = paused_cxx_run("crash-bridge-warning-reset.log");
    assert!(paused_reset.initial.installed_yaml_data_warning_lines.is_empty());
    let pending_reset =
        scan_run_contract_execution_take_pending_recovery(&mut paused_reset.execution)
            .expect("paused run should offer pending recovery");
    let reset = settle(
        &pending_reset,
        Some(ffi::ScanRunLocalIgnoreRecoveryDecision::ResetToDefault),
    );
    assert!(reset.has_result, "{}", reset.error.message);
    assert!(reset.result.has_installed_yaml_data);
    assert_eq!(
        reset.result.installed_yaml_data.local_ignore_state,
        ffi::ScanRunLocalIgnoreYamlDataState::ResetToDefault
    );
    assert!(reset.result.installed_yaml_data.has_local_ignore_reset);

    let backup_path = &reset.result.installed_yaml_data.local_ignore_reset.backup_path;
    let replacement_path = &reset
        .result
        .installed_yaml_data
        .local_ignore_reset
        .local_ignore_path;
    assert!(!backup_path.is_empty());
    assert!(!replacement_path.is_empty());
    assert!(!reset.installed_yaml_data_warning_lines.is_empty());

    let paths: Vec<&str> = reset
        .installed_yaml_data_warning_lines
        .iter()
        .flat_map(|line| line.segments.iter())
        .filter(|segment| segment.kind == ffi::ScanRunDisplaySegmentKind::Path)
        .map(|segment| segment.path.as_str())
        .collect();
    assert!(paths.contains(&backup_path.as_str()));
    assert!(paths.contains(&replacement_path.as_str()));
    // Must never leak unrelated per-log or discovery lines into the warning block.
    assert!(
        !paths
            .iter()
            .any(|path| path.contains("crash-bridge-warning-reset.log"))
    );

    let empty = empty_execution_result_dto();
    assert!(empty.installed_yaml_data_warning_lines.is_empty());
}

// --- Inline monotonic progress_percent on ScanRunContractEvent -------------------------

struct RecordingEventSink {
    events: std::sync::Mutex<Vec<(ffi::ScanRunContractEventKind, f64, usize, usize)>>,
}

impl RecordingEventSink {
    fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn snapshot(&self) -> Vec<(ffi::ScanRunContractEventKind, f64, usize, usize)> {
        self.events
            .lock()
            .expect("recording sink lock should not be poisoned")
            .clone()
    }
}

impl ScanRunEventSink for &RecordingEventSink {
    fn deliver_scan_run_event(
        &self,
        event: &ffi::ScanRunContractEvent,
    ) -> ffi::ScanRunObserverDelivery {
        self.events
            .lock()
            .expect("recording sink lock should not be poisoned")
            .push((event.kind, event.progress_percent, event.completed, event.total));
        ffi::ScanRunObserverDelivery {
            failed: false,
            message: String::new(),
        }
    }
}

#[test]
/// Inline observer projection stamps canonical monotonic `progress_percent` values across
/// discovery, concurrency, lifecycle phases, and lazy post-discovery settle events.
fn observe_event_to_dto_stamps_canonical_monotonic_progress_percent() {
    let mut tracker = ScanProgressTracker::new();
    let discovery = observe_event_to_dto(
        &mut tracker,
        contract::Event::DiscoveryCompleted(CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs: vec![PathBuf::from("one.log"), PathBuf::from("two.log")],
            rejected_inputs: Vec::new(),
            searched_locations: Vec::new(),
        }),
    );
    let concurrency = observe_event_to_dto(
        &mut tracker,
        contract::Event::EffectiveConcurrencySelected {
            effective_concurrency: 1,
        },
    );
    let log0 = contract::LogEvent {
        discovery_index: 0,
        crash_log: PathBuf::from("one.log"),
        completed: 0,
        total: 2,
    };
    let log1 = contract::LogEvent {
        discovery_index: 1,
        crash_log: PathBuf::from("two.log"),
        completed: 2,
        total: 2,
    };
    let started = observe_event_to_dto(&mut tracker, contract::Event::LogStarted(log0.clone()));
    let analyze = observe_event_to_dto(
        &mut tracker,
        contract::Event::LogPhase {
            log: log0.clone(),
            phase: ScanProgressPhase::Analyze,
        },
    );
    let finished0 = observe_event_to_dto(
        &mut tracker,
        contract::Event::LogFinished {
            log: contract::LogEvent {
                completed: 1,
                ..log0
            },
            disposition: contract::LogDisposition::Succeeded,
        },
    );
    let finished1 = observe_event_to_dto(
        &mut tracker,
        contract::Event::LogFinished {
            log: log1,
            disposition: contract::LogDisposition::Succeeded,
        },
    );

    assert_eq!(discovery.progress_percent, 0.0);
    assert_eq!(concurrency.progress_percent, 0.0);
    assert_eq!(started.progress_percent, 4.0);
    assert_eq!(analyze.progress_percent, 41.0);
    assert_eq!(finished0.progress_percent, 50.0);
    assert_eq!(finished1.progress_percent, 100.0);

    // A fresh tracker (as created for `scan_run_pending_recovery_settle`) lazily seeds total
    // from `log.total` when no `DiscoveryCompleted` arrives.
    let mut settle_tracker = ScanProgressTracker::new();
    let settle_started = observe_event_to_dto(
        &mut settle_tracker,
        contract::Event::LogStarted(contract::LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("one.log"),
            completed: 0,
            total: 2,
        }),
    );
    assert_eq!(settle_started.progress_percent, 4.0);
}

#[test]
/// Initial execution streams monotonic bridge-computed `progress_percent` from `0.0` through
/// intermediate phases to `100.0`.
fn execute_streams_monotonic_progress_percent_across_live_events() {
    let temp = tempdir().expect("create progress execute fixture root");
    let data = temp.path().join("CLASSIC Data");
    write_minimal_scan_yaml_tree(temp.path(), &data);
    let log_one = temp.path().join("crash-progress-exec-1.log");
    let log_two = temp.path().join("crash-progress-exec-2.log");
    std::fs::write(&log_one, FIXTURE_LOG_SMALL).expect("write first Crash Log fixture");
    std::fs::write(&log_two, FIXTURE_LOG_SMALL).expect("write second Crash Log fixture");

    let mut configuration = sample_configuration();
    configuration.installation_root = temp.path().to_string_lossy().into_owned();
    configuration.game_version = "Original".to_string();
    configuration.has_max_concurrent = true;
    configuration.max_concurrent = 1;
    let source = ffi::ScanRunTargetedSourceDto {
        inputs: vec![
            log_one.to_string_lossy().into_owned(),
            log_two.to_string_lossy().into_owned(),
        ],
    };
    let request = targeted_request(&configuration, &source)
        .expect("valid execute progress request should be constructible");
    let cancellation = scan_run_cancellation_new();
    let sink = RecordingEventSink::new();

    let mut operation = execute_with_observer(
        &request,
        &cancellation,
        Some(&sink),
        contract::ObserverFailurePolicy::ContinueRun,
    );
    let execution = scan_run_contract_execution_take_result(&mut operation);

    assert!(execution.has_result, "{}", execution.error.message);
    assert_eq!(execution.result.status, ffi::ScanRunContractStatus::Completed);

    let events = sink.snapshot();
    assert!(!events.is_empty());
    assert_eq!(events[0].0, ffi::ScanRunContractEventKind::DiscoveryCompleted);
    assert_eq!(events[0].1, 0.0);

    let mut previous = -1.0_f64;
    for (_, percent, _, _) in &events {
        assert!(
            *percent >= previous && (0.0..=100.0).contains(percent),
            "progress_percent must remain monotonic in 0.0..=100.0 (saw {percent} after {previous})"
        );
        previous = *percent;
    }
    assert!(
        events
            .iter()
            .any(|(kind, percent, _, _)| *kind == ffi::ScanRunContractEventKind::LogPhase
                && *percent > 0.0
                && *percent < 100.0),
        "phase events should report intermediate progress between 0% and 100%: {events:?}"
    );
    assert_eq!(events.last().expect("final event").1, 100.0);
}

#[test]
/// Recovery settlement streams monotonic bridge-computed `progress_percent` without a second
/// `DiscoveryCompleted`, lazily seeding total from `log.total` inside `CxxObserverAdapter`.
fn settle_streams_monotonic_progress_percent_without_second_discovery() {
    let mut paused = paused_cxx_run("crash-progress-settle.log");
    let pending = scan_run_contract_execution_take_pending_recovery(&mut paused.execution)
        .expect("paused run should offer pending recovery");
    let sink = RecordingEventSink::new();

    let settled = settle_with_observer(
        &pending,
        Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
        Some(&sink),
        contract::ObserverFailurePolicy::ContinueRun,
    );

    assert!(settled.has_result, "{}", settled.error.message);
    assert_eq!(settled.result.status, ffi::ScanRunContractStatus::Completed);

    let events = sink.snapshot();
    assert!(!events.is_empty());
    assert!(
        !events
            .iter()
            .any(|(kind, _, _, _)| *kind == ffi::ScanRunContractEventKind::DiscoveryCompleted),
        "settlement must emit post-discovery events only"
    );

    let mut previous = -1.0_f64;
    for (_, percent, _, _) in &events {
        assert!(
            *percent >= previous && (0.0..=100.0).contains(percent),
            "settle progress_percent must remain monotonic in 0.0..=100.0 (saw {percent} after {previous})"
        );
        previous = *percent;
    }
    assert!(
        events
            .iter()
            .any(|(kind, percent, _, _)| *kind == ffi::ScanRunContractEventKind::LogPhase
                && *percent > 0.0
                && *percent < 100.0),
        "settle phase events should lazily seed total and advance between 0% and 100%: {events:?}"
    );
    assert_eq!(events.last().expect("final settle event").1, 100.0);
}

// --- Pre-projected plain_text, description_plain, status_line, and headline (ADR-0035) -

#[test]
fn display_lines_to_dto_pre_projects_plain_text_while_keeping_typed_segments_intact() {
    let lines = vec![DisplayLine {
        severity: DisplaySeverity::Success,
        segments: vec![
            DisplaySegment::Text(""),
            DisplaySegment::Text("Report:"),
            DisplaySegment::Count {
                value: 1,
                noun: "crash log",
            },
            DisplaySegment::Emphasis(String::new()),
            DisplaySegment::Path(PathBuf::from("C:/CLASSIC/Crash Logs/crash-01.log")),
            DisplaySegment::Label("succeeded"),
        ],
    }];

    let dtos = display_lines_to_dto(&lines);
    assert_eq!(dtos.len(), 1);
    assert_eq!(
        dtos[0].plain_text,
        "Report: 1 crash log C:/CLASSIC/Crash Logs/crash-01.log succeeded"
    );
    assert_eq!(dtos[0].segments.len(), 6);
    assert_eq!(dtos[0].segments[2].kind, ffi::ScanRunDisplaySegmentKind::Count);
    assert_eq!(dtos[0].segments[2].count, 1);
    assert_eq!(dtos[0].segments[2].text, "crash log");
    assert_eq!(dtos[0].segments[4].kind, ffi::ScanRunDisplaySegmentKind::Path);
    assert_eq!(dtos[0].segments[4].path, "C:/CLASSIC/Crash Logs/crash-01.log");
}

#[test]
fn recovery_prompt_to_dto_pre_projects_description_plain_and_line_plain_text() {
    let prompt = RecoveryPrompt {
        context_lines: vec![DisplayLine {
            severity: DisplaySeverity::Info,
            segments: vec![
                DisplaySegment::Text("Path:"),
                DisplaySegment::Path(PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml")),
            ],
        }],
        lines: vec![DisplayLine {
            severity: DisplaySeverity::Warning,
            segments: vec![DisplaySegment::Text("Local Ignore is malformed.")],
        }],
        decisions: vec![
            RecoveryDecisionDescription {
                decision: contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
                label: "Proceed Without Ignore",
                description: vec![
                    DisplaySegment::Text("Scan with empty ignore list at"),
                    DisplaySegment::Path(PathBuf::from("C:/CLASSIC/CLASSIC Ignore.yaml")),
                ],
                available: true,
            },
            RecoveryDecisionDescription {
                decision: contract::LocalIgnoreRecoveryDecision::ResetToDefault,
                label: "Reset To Default",
                description: vec![
                    DisplaySegment::Text(""),
                    DisplaySegment::Text("Replace with defaults."),
                ],
                available: false,
            },
        ],
    };

    let dto = recovery_prompt_to_dto(&prompt);
    assert_eq!(
        dto.context_lines[0].plain_text,
        "Path: C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml"
    );
    assert_eq!(dto.lines[0].plain_text, "Local Ignore is malformed.");
    assert_eq!(
        dto.decisions[0].description_plain,
        "Scan with empty ignore list at C:/CLASSIC/CLASSIC Ignore.yaml"
    );
    assert_eq!(dto.decisions[0].description.len(), 2);
    assert_eq!(
        dto.decisions[0].description[1].kind,
        ffi::ScanRunDisplaySegmentKind::Path
    );
    assert_eq!(dto.decisions[1].description_plain, "Replace with defaults.");
}

#[test]
fn event_to_dto_pre_projects_compact_status_line_alongside_full_display_lines() {
    let phase_event = event_to_dto(contract::Event::LogPhase {
        log: contract::LogEvent {
            discovery_index: 0,
            crash_log: PathBuf::from("C:/CLASSIC/Crash Logs/crash-live.log"),
            completed: 0,
            total: 2,
        },
        phase: ScanProgressPhase::Analyze,
    });
    assert_eq!(
        phase_event.status_line,
        "Analyzing crash-live.log - 1 of 2 logs"
    );
    assert_eq!(
        phase_event.display_lines[0].plain_text,
        "analyzing C:/CLASSIC/Crash Logs/crash-live.log - 1 of 2 logs"
    );
    assert!(
        phase_event.display_lines[0]
            .segments
            .iter()
            .any(|seg| seg.kind == ffi::ScanRunDisplaySegmentKind::Path
                && seg.path == "C:/CLASSIC/Crash Logs/crash-live.log")
    );

    // A path without a filename falls back to the full path rather than "unknown".
    let root_path_event = event_to_dto(contract::Event::LogStarted(contract::LogEvent {
        discovery_index: 0,
        crash_log: PathBuf::from("/"),
        completed: 0,
        total: 1,
    }));
    assert_eq!(root_path_event.status_line, "Scanning / - 1 of 1 log");

    // Multi-line discovery events join with " - " and keep leading sentence-casing.
    let discovery_event = event_to_dto(contract::Event::DiscoveryCompleted(
        CrashLogScanDiscoveryResult {
            source: CrashLogScanDiscoverySource::Targeted,
            accepted_logs: vec![PathBuf::from("C:/logs/a.log")],
            rejected_inputs: vec![classic_scanlog_core::CrashLogScanRejectedInput {
                path: PathBuf::from("C:/logs/bad.txt"),
                reason: "unsupported".to_string(),
            }],
            searched_locations: Vec::new(),
        },
    ));
    assert_eq!(
        discovery_event.status_line,
        "Discovered 1 crash log - Rejected 1 targeted input"
    );
    assert_eq!(
        discovery_event.rejection_display_lines[1].plain_text,
        "Rejected: C:/logs/bad.txt - unsupported"
    );
}

#[test]
fn execution_envelopes_pre_project_headline_for_result_infrastructure_resume_and_empty() {
    let run_result = contract::RunResult::from(contract::SettledRunResult {
        status: CrashLogScanRunStatus::Completed,
        discovery: None,
        setup: None,
        installed_yaml_data: None,
        effective_concurrency: None,
        message: None,
        total: 1,
        succeeded: 1,
        failed: 0,
        unsolved: 0,
        cancelled: 0,
        logs: Vec::new(),
        observer_delivery_failure: None,
    });
    let success = success_execution_result_dto(
        run_result,
        contract::ObserverFailurePolicy::ContinueRun,
        None,
    );
    assert_eq!(success.headline, "Completed - 1 log scanned");
    assert_eq!(success.display_lines[0].plain_text, "completed - 1 log scanned");

    let infra = infrastructure_execution_result_dto(
        contract::InfrastructureError {
            stage: contract::InfrastructureErrorStage::FormIdDatabaseAccess,
            message: "locked".to_string(),
            path: Some(PathBuf::from("C:/CLASSIC/databases/Fallout4.db")),
            observer_delivery_failure: None,
        },
        contract::ObserverFailurePolicy::ContinueRun,
    );
    assert_eq!(
        infra.headline,
        "Crash Log Scan Run failed during FormID database access - locked"
    );
    assert_eq!(
        infra.display_lines[1].plain_text,
        "Path: C:/CLASSIC/databases/Fallout4.db"
    );

    let resume = execution_result_from_settled(
        Err(contract::ResumeError::ContinuationConsumed),
        contract::ObserverFailurePolicy::ContinueRun,
    );
    assert_eq!(
        resume.headline,
        "Crash Log Scan recovery failed - this recovery decision was already applied"
    );
    assert_eq!(
        resume.display_lines[0].plain_text,
        "Crash Log Scan recovery failed - this recovery decision was already applied"
    );

    let empty = empty_execution_result_dto();
    assert!(empty.headline.is_empty());
}
