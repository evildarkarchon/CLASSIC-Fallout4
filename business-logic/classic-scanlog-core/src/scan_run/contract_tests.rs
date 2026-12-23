use crate::CrashLogScanFacts;
use crate::scan_run::contract;
use crate::scan_run::test_support::{
    FIXTURE_LOG_SMALL, write_fixture_log, write_fixture_log_at, write_minimal_yaml_tree,
};
use crate::scan_run::test_support::{InfrastructureFault, LocalIgnoreResetGate, ScanRunTestHooks};
use crate::scan_run::{
    CrashLogScanDiscoverySource, CrashLogScanSetupContext, StandardCrashLogScanSource,
    StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
use classic_config_core::YamlDataContentIdentity;
use classic_database_core::{FormIdValueLookup, FormIdValueLookupOutcome};
use classic_shared_core::GameId;
use classic_shared_core::get_runtime;
use classic_vocabulary::{
    Vocabulary, assert_twin_vocabulary_conformance, assert_vocabulary_conformance,
};
use serde::Deserialize;
use sqlx::sqlite::SqlitePoolOptions;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;
use tempfile::tempdir;

const SHARED_SCAN_RUN_MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/crash_log_scan_run/manifest.json"
));

/// Shared structured-failure expectations consumed by every supported adapter.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedFailureFixtures {
    log_result: SharedLogFailureResult,
    infrastructure_errors: Vec<SharedInfrastructureFailure>,
}

/// One normalized failed log result with every durable failure stage.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedLogFailureResult {
    discovery_index: usize,
    crash_log: String,
    autoscan_report: Option<String>,
    disposition: String,
    failures: Vec<SharedLogFailure>,
    message: String,
    moved_to_unsolved_logs: bool,
    processing_time_us: u64,
    processing_time_ms: u64,
    formid_count: usize,
    plugin_count: usize,
    suspect_count: usize,
}

/// One ordered per-log failure expectation.
#[derive(Debug, Deserialize)]
struct SharedLogFailure {
    stage: String,
    message: String,
}

/// One normalized run-wide infrastructure failure expectation.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedInfrastructureFailure {
    stage: String,
    raw_message: String,
    message: String,
    path: Option<String>,
}

/// Shared reset outcome expectations exercised at the Rust-owned transaction boundary.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedResetOutcomes {
    replacement_failure_code: String,
    durability_unknown_code: String,
    backup_must_equal_malformed_bytes: bool,
    pre_reset_cancellation_mutates: bool,
    post_critical_cancellation_status: String,
}

/// Loads the failure corpus used by core and binding mapping tests.
fn shared_failure_fixtures() -> SharedFailureFixtures {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Manifest {
        failure_fixtures: SharedFailureFixtures,
    }

    serde_json::from_str::<Manifest>(SHARED_SCAN_RUN_MANIFEST)
        .expect("shared scan-run manifest should deserialize")
        .failure_fixtures
}

/// Loads reset failure and cancellation expectations from the cross-binding fixture.
fn shared_reset_outcomes() -> SharedResetOutcomes {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Manifest {
        fixtures: Fixtures,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixtures {
        installed_yaml_data: InstalledYamlDataFixture,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct InstalledYamlDataFixture {
        reset_outcomes: SharedResetOutcomes,
    }

    serde_json::from_str::<Manifest>(SHARED_SCAN_RUN_MANIFEST)
        .expect("shared scan-run manifest should deserialize")
        .fixtures
        .installed_yaml_data
        .reset_outcomes
}

fn final_run_configuration() -> contract::Configuration {
    contract::Configuration {
        installation_root: std::path::PathBuf::from("C:/CLASSIC"),
        game: GameId::Fallout4,
        game_version: "auto".to_string(),
        options: contract::Options::new(true, true),
        scan_facts: CrashLogScanFacts::default(),
        max_concurrent: Some(2),
    }
}

fn final_standard_source() -> StandardCrashLogScanSource {
    StandardCrashLogScanSource {
        base_directory: std::path::PathBuf::from("C:/CLASSIC"),
        custom_scan_directory: None,
        configured_documents_root: None,
    }
}

fn final_setup_context() -> CrashLogScanSetupContext {
    CrashLogScanSetupContext {
        game_root: Some(std::path::PathBuf::from("C:/Games/Fallout 4")),
        docs_root: Some(std::path::PathBuf::from(
            "C:/Users/Test/Documents/My Games/Fallout4",
        )),
        game_exe_path: None,
        xse_log_path: None,
    }
}

/// Builds an executable FCX request whose configuration issue contains a run-unique value.
fn executable_fcx_request(
    temp: &tempfile::TempDir,
    log_name: &str,
    max_particles: u32,
) -> (contract::Request, PathBuf) {
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let game_root = root.join("Fallout4");
    let docs_root = root.join("Documents");
    std::fs::create_dir_all(&game_root).expect("game root should be created");
    std::fs::create_dir_all(&docs_root).expect("documents root should be created");
    let game_exe_path = game_root.join("Fallout4.exe");
    std::fs::write(&game_exe_path, b"not a real PE")
        .expect("game executable fixture should be written");
    std::fs::write(
        game_root.join("epo.ini"),
        format!("[Particles]\niMaxDesired = {max_particles}\n"),
    )
    .expect("FCX configuration fixture should be written");

    let log_path = write_fixture_log(temp, log_name);
    let request = contract::Request::targeted_with_fcx(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
        CrashLogScanSetupContext {
            game_root: Some(game_root),
            docs_root: Some(docs_root),
            game_exe_path: Some(game_exe_path),
            xse_log_path: None,
        },
    );
    (request, log_path)
}

/// Verifies one run's structured setup and persisted report exclude another run's marker.
fn assert_isolated_fcx_run(
    result: &contract::RunResult,
    log_path: &std::path::Path,
    expected_marker: &str,
    foreign_marker: &str,
) {
    assert!(
        result
            .setup
            .as_ref()
            .expect("setup result should be retained")
            .configuration_issues
            .iter()
            .any(|issue| issue.current_value == expected_marker)
    );
    let report = std::fs::read_to_string(crate::report::autoscan_report_path(log_path))
        .expect("Autoscan Report should be readable");
    assert!(report.contains(expected_marker));
    assert!(!report.contains(foreign_marker));
}

/// Stable terminal fields used to compare runs whose temporary paths and timings differ.
#[derive(Debug, Eq, PartialEq)]
struct RunSignature {
    status: contract::RunStatus,
    effective_concurrency: Option<usize>,
    succeeded: usize,
    failed: usize,
    cancelled: usize,
    logs: Vec<(usize, String, contract::LogDisposition, Option<String>)>,
}

/// Normalizes one terminal result to scheduling- and outcome-relevant fields.
fn run_signature(result: &contract::RunResult) -> RunSignature {
    RunSignature {
        status: result.status,
        effective_concurrency: result.effective_concurrency,
        succeeded: result.succeeded,
        failed: result.failed,
        cancelled: result.cancelled,
        logs: result
            .logs
            .iter()
            .map(|log| {
                (
                    log.discovery_index,
                    log.crash_log
                        .file_name()
                        .expect("fixture log should have a file name")
                        .to_string_lossy()
                        .into_owned(),
                    log.disposition,
                    log.autoscan_report.as_ref().map(|path| {
                        path.file_name()
                            .expect("Autoscan Report should have a file name")
                            .to_string_lossy()
                            .into_owned()
                    }),
                )
            })
            .collect(),
    }
}

/// Executes the same two-log request with no, recording, or deliberately slow observation.
fn observer_scenario(delay: Option<Duration>) -> (contract::RunResult, Vec<contract::Event>) {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let logs = vec![
        write_fixture_log(&temp, "crash-observer-first.log"),
        write_fixture_log(&temp, "crash-observer-second.log"),
    ];
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(2);
    let request =
        contract::Request::targeted(configuration, TargetedCrashLogScanSource { inputs: logs });
    let cancellation = contract::Cancellation::new();
    let mut events = Vec::new();
    let result = if let Some(delay) = delay {
        let mut observer = |event| {
            std::thread::sleep(delay);
            events.push(event);
        };
        get_runtime().block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
    } else {
        get_runtime().block_on(contract::execute(
            request,
            &cancellation,
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
    }
    .expect("observer scenario should complete");

    (result, events)
}

/// Creates one malformed-Ignore targeted run paused at the public continuation seam.
fn paused_recovery_fixture(
    log_names: &[&str],
) -> (
    tempfile::TempDir,
    Vec<PathBuf>,
    PathBuf,
    Vec<u8>,
    contract::RunResult,
) {
    paused_recovery_fixture_with_hooks(log_names, ScanRunTestHooks::default())
}

/// Creates one malformed-Ignore targeted run paused with request-scoped deterministic hooks.
fn paused_recovery_fixture_with_hooks(
    log_names: &[&str],
    hooks: ScanRunTestHooks,
) -> (
    tempfile::TempDir,
    Vec<PathBuf>,
    PathBuf,
    Vec<u8>,
    contract::RunResult,
) {
    paused_recovery_fixture_with_cancellation(log_names, hooks, &contract::Cancellation::new())
}

/// Creates one malformed-Ignore targeted run paused under the caller's own cancellation control.
///
/// A pending recovery settles on the run's own control, so the settle tests need to hold the
/// control `execute` was given rather than one created and dropped inside the fixture.
fn paused_recovery_fixture_with_cancellation(
    log_names: &[&str],
    hooks: ScanRunTestHooks,
    cancellation: &contract::Cancellation,
) -> (
    tempfile::TempDir,
    Vec<PathBuf>,
    PathBuf,
    Vec<u8>,
    contract::RunResult,
) {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let ignore_path = data.join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated".to_vec();
    std::fs::write(&ignore_path, &malformed_ignore)
        .expect("malformed Local Ignore fixture should be written");
    let logs = log_names
        .iter()
        .map(|name| write_fixture_log(&temp, name))
        .collect::<Vec<_>>();
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(logs.len().max(1)),
        },
        TargetedCrashLogScanSource {
            inputs: logs.clone(),
        },
    );
    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            cancellation,
            None,
            hooks.with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("malformed Local Ignore should pause with expected result data");
    assert_eq!(
        result.status,
        contract::RunStatus::LocalIgnoreRecoveryRequired
    );
    (temp, logs, ignore_path, malformed_ignore, result)
}

#[test]
fn sequential_fcx_runs_return_and_render_only_their_own_setup_facts() {
    let first_temp = tempdir().expect("first tempdir should succeed");
    let second_temp = tempdir().expect("second tempdir should succeed");
    let (first_request, first_log) =
        executable_fcx_request(&first_temp, "crash-first-fcx.log", 6001);
    let (second_request, second_log) =
        executable_fcx_request(&second_temp, "crash-second-fcx.log", 7001);

    let first = get_runtime()
        .block_on(contract::execute(
            first_request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("first FCX run should complete");
    let second = get_runtime()
        .block_on(contract::execute(
            second_request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("second FCX run should complete");

    assert_isolated_fcx_run(&first, &first_log, "6001", "7001");
    assert_isolated_fcx_run(&second, &second_log, "7001", "6001");
}

#[test]
fn overlapping_fcx_runs_return_and_render_only_their_own_setup_facts() {
    let first_temp = tempdir().expect("first tempdir should succeed");
    let second_temp = tempdir().expect("second tempdir should succeed");
    let (first_request, first_log) =
        executable_fcx_request(&first_temp, "crash-overlap-first.log", 8001);
    let (second_request, second_log) =
        executable_fcx_request(&second_temp, "crash-overlap-second.log", 9001);
    let admission_barrier = Arc::new(Barrier::new(2));
    let (first, second) = get_runtime().block_on(async move {
        let first_barrier = Arc::clone(&admission_barrier);
        let first_task = tokio::spawn(async move {
            let cancellation = contract::Cancellation::new();
            let mut observer = move |event| {
                if matches!(event, contract::Event::LogStarted(_)) {
                    first_barrier.wait();
                }
            };
            contract::execute(
                first_request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            )
            .await
        });
        let second_barrier = Arc::clone(&admission_barrier);
        let second_task = tokio::spawn(async move {
            let cancellation = contract::Cancellation::new();
            let mut observer = move |event| {
                if matches!(event, contract::Event::LogStarted(_)) {
                    second_barrier.wait();
                }
            };
            contract::execute(
                second_request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            )
            .await
        });
        tokio::join!(first_task, second_task)
    });
    let first = first
        .expect("first overlapping task should join")
        .expect("first overlapping FCX run should complete");
    let second = second
        .expect("second overlapping task should join")
        .expect("second overlapping FCX run should complete");

    assert_isolated_fcx_run(&first, &first_log, "8001", "9001");
    assert_isolated_fcx_run(&second, &second_log, "9001", "8001");
}

#[test]
fn fcx_disabled_run_has_no_setup_result_or_fcx_report_content() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let log_path = write_fixture_log(&temp, "crash-fcx-disabled.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("FCX-disabled run should complete");

    assert!(result.setup.is_none());
    let report = std::fs::read_to_string(crate::report::autoscan_report_path(&log_path))
        .expect("FCX-disabled Autoscan Report should be readable");
    assert!(!report.contains("FCX LOCAL FILE CHECKS"));
    assert!(!report.contains("FCX SETUP VALIDATION"));
}

#[test]
fn targeted_run_uses_one_ready_installed_yaml_data_snapshot() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let log_path = write_fixture_log(&temp, "crash-installed-snapshot.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("a valid installed snapshot should complete the run");

    assert_eq!(result.status, contract::RunStatus::Completed);
    let installed = result
        .installed_yaml_data
        .as_ref()
        .expect("completed intake should expose selected Installed YAML Data");
    assert_eq!(
        installed.main.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        installed.game_file.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        installed.local_ignore_state,
        contract::LocalIgnoreRunState::Existing
    );
    assert!(installed.diagnostics.is_empty());
    assert!(crate::report::autoscan_report_path(&log_path).is_file());
}

#[test]
fn targeted_run_generates_missing_local_ignore_and_keeps_diagnostic_out_of_report() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let ignore_path = data.join("CLASSIC Ignore.yaml");
    std::fs::remove_file(&ignore_path).expect("Local Ignore should be absent before the run");
    let log_path = write_fixture_log(&temp, "crash-generated-ignore.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("generated Local Ignore should remain a successful Ready run");

    let installed = result
        .installed_yaml_data
        .as_ref()
        .expect("completed intake should expose selected Installed YAML Data");
    assert_eq!(
        installed.local_ignore_state,
        contract::LocalIgnoreRunState::Generated
    );
    let generated = installed
        .diagnostics
        .iter()
        .find(|diagnostic| {
            diagnostic.kind() == contract::InstalledYamlDataRunDiagnosticKind::LocalIgnoreGenerated
        })
        .expect("generation should be exposed as structured run-level data");
    assert_eq!(generated.path(), Some(ignore_path.as_path()));
    assert_eq!(
        std::fs::read_to_string(&ignore_path).expect("generated Local Ignore should be readable"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n"
    );
    let report = std::fs::read_to_string(crate::report::autoscan_report_path(&log_path))
        .expect("Autoscan Report should be readable");
    assert!(!report.contains(generated.message()));
    assert!(!report.contains("Local Ignore"));
}

/// Malformed Local Ignore pauses after prepared intake and resumes the retained run exactly once.
#[test]
fn targeted_run_resumes_without_ignore_from_retained_discovery_and_snapshot() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    let ignore_path = data.join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore fixture should be written");
    let first_log = write_fixture_log(&temp, "crash-recovery-first.log");
    let second_log = write_fixture_log(&temp, "crash-recovery-second.log");
    let undiscovered_log = root.join("crash-recovery-undiscovered.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(2),
        },
        TargetedCrashLogScanSource {
            inputs: vec![
                first_log.clone(),
                undiscovered_log.clone(),
                second_log.clone(),
            ],
        },
    );

    let mut initial = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("malformed Local Ignore should be expected run result data");

    assert_eq!(
        initial.status,
        contract::RunStatus::LocalIgnoreRecoveryRequired
    );
    let discovery = initial
        .discovery
        .as_ref()
        .expect("recovery-required result should retain completed discovery");
    assert_eq!(
        discovery.accepted_logs,
        [first_log.clone(), second_log.clone()]
    );
    assert!(
        discovery
            .rejected_inputs
            .iter()
            .any(|input| input.path == undiscovered_log)
    );
    let initial_installed = initial
        .installed_yaml_data
        .as_ref()
        .expect("recovery-required result should expose structured Installed YAML Data facts");
    assert_eq!(
        initial_installed.local_ignore_state,
        contract::LocalIgnoreRunState::RecoveryRequired
    );
    assert_eq!(
        initial_installed.local_ignore_identity.byte_len(),
        malformed_ignore.len() as u64
    );
    assert!(initial_installed.diagnostics.iter().any(|diagnostic| {
        diagnostic.kind() == contract::InstalledYamlDataRunDiagnosticKind::Parse
            && diagnostic.path() == Some(ignore_path.as_path())
    }));
    let selected_main = initial_installed.main.clone();
    let selected_game = initial_installed.game_file.clone();
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");

    std::fs::write(
        data.join("databases/CLASSIC Main.yaml"),
        b"schema_version: \"2.0\"\ninvalid: changed\n",
    )
    .expect("selected Main path should be replaced after recovery paused");
    std::fs::write(
        data.join("databases/CLASSIC Fallout4.yaml"),
        b"schema_version: \"1.0\"\ninvalid: changed\n",
    )
    .expect("selected game path should be replaced after recovery paused");
    let created_after_pause = write_fixture_log(&temp, "crash-recovery-undiscovered.log");
    assert_eq!(created_after_pause, undiscovered_log);

    let resumed = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("Proceed Without Ignore should resume retained prepared intake");

    assert_eq!(resumed.status, contract::RunStatus::Completed);
    assert_eq!(
        resumed
            .discovery
            .as_ref()
            .expect("resumed result should retain the same discovery")
            .accepted_logs,
        [first_log.clone(), second_log.clone()]
    );
    assert_eq!(
        resumed
            .logs
            .iter()
            .map(|log| (log.discovery_index, log.crash_log.clone()))
            .collect::<Vec<_>>(),
        vec![(0, first_log.clone()), (1, second_log.clone())]
    );
    let resumed_installed = resumed
        .installed_yaml_data
        .as_ref()
        .expect("resumed result should expose the retained Installed YAML Data facts");
    assert_eq!(resumed_installed.main, selected_main);
    assert_eq!(resumed_installed.game_file, selected_game);
    assert_eq!(
        resumed_installed.local_ignore_state,
        contract::LocalIgnoreRunState::ProceedWithoutIgnore
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
    assert!(crate::report::autoscan_report_path(&first_log).is_file());
    assert!(crate::report::autoscan_report_path(&second_log).is_file());
    assert!(!crate::report::autoscan_report_path(&undiscovered_log).exists());
}

/// Reset To Default durably repairs Local Ignore and resumes the retained run exactly once.
#[test]
fn targeted_run_resets_local_ignore_and_resumes_retained_discovery_and_snapshot() {
    let (temp, logs, ignore_path, malformed_ignore, mut initial) = paused_recovery_fixture(&[
        "crash-reset-recovery-first.log",
        "crash-reset-recovery-second.log",
    ]);
    let initial_installed = initial
        .installed_yaml_data
        .as_ref()
        .expect("recovery-required result should expose selected Installed YAML Data");
    let selected_main = initial_installed.main.clone();
    let selected_game = initial_installed.game_file.clone();
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    let data = temp.path().join("CLASSIC Data");
    std::fs::write(
        data.join("databases/CLASSIC Main.yaml"),
        b"schema_version: \"2.0\"\ninvalid: changed\n",
    )
    .expect("selected Main path should be replaced after recovery paused");
    std::fs::write(
        data.join("databases/CLASSIC Fallout4.yaml"),
        b"schema_version: \"1.0\"\ninvalid: changed\n",
    )
    .expect("selected game path should be replaced after recovery paused");
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let resumed = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("Reset To Default should repair Local Ignore and resume retained preparation");

    assert_eq!(resumed.status, contract::RunStatus::Completed);
    assert_eq!(
        resumed
            .discovery
            .as_ref()
            .expect("resumed reset should retain completed discovery")
            .accepted_logs,
        logs
    );
    assert_eq!(resumed.logs.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, contract::Event::DiscoveryCompleted(_))),
        "resume must not emit a second discovery event"
    );
    assert_eq!(
        resumed
            .logs
            .iter()
            .map(|log| log.discovery_index)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    let installed = resumed
        .installed_yaml_data
        .as_ref()
        .expect("successful reset should expose Installed YAML Data and reset metadata");
    assert_eq!(installed.main, selected_main);
    assert_eq!(installed.game_file, selected_game);
    assert_eq!(
        installed.local_ignore_state,
        contract::LocalIgnoreRunState::ResetToDefault
    );
    let reset = installed
        .local_ignore_reset
        .as_ref()
        .expect("successful reset should expose backup and replacement metadata");
    assert_eq!(reset.local_ignore_path, ignore_path);
    assert_eq!(
        std::fs::read(&reset.backup_path).expect("verified reset backup should be readable"),
        malformed_ignore
    );
    assert_eq!(reset.malformed_identity, reset.backup_identity);
    assert_eq!(reset.replacement_identity, installed.local_ignore_identity);
    assert!(installed.diagnostics.iter().any(|diagnostic| {
        diagnostic.kind() == contract::InstalledYamlDataRunDiagnosticKind::LocalIgnoreReset
            && diagnostic.path() == Some(ignore_path.as_path())
    }));
    assert_eq!(
        std::fs::read_to_string(&ignore_path).expect("reset Local Ignore should be readable"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n"
    );
    assert!(
        logs.iter()
            .all(|log| crate::report::autoscan_report_path(log).is_file())
    );
    let replay = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("successful reset resume should consume the continuation");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
}

/// A changed canonical Local Ignore returns typed conflict data without backup or analysis.
#[test]
fn reset_to_default_returns_typed_conflict_without_overwriting_current_local_ignore() {
    let (_temp, logs, ignore_path, _malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-reset-conflict.log"]);
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    let replacement = b"CLASSIC_Ignore_Fallout4:\n  - UserChanged.dll\n";
    std::fs::write(&ignore_path, replacement)
        .expect("conflicting Local Ignore bytes should be written");

    let error = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("changed Local Ignore should reject reset as typed conflict data");

    let contract::ResumeError::LocalIgnoreResetConflict(conflict) = &error else {
        panic!("expected reset conflict, got {error:?}");
    };
    assert_eq!(
        error.kind(),
        contract::ResumeErrorKind::LocalIgnoreResetConflict
    );
    assert_eq!(error.kind().as_str(), "local_ignore_reset_conflict");
    assert_ne!(
        conflict.expected_identity,
        conflict.actual_identity.clone().unwrap()
    );
    assert!(conflict.backup_path.is_none());
    assert_eq!(
        std::fs::read(&ignore_path).expect("conflicting Local Ignore should remain readable"),
        replacement
    );
    assert!(
        logs.iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
    let replay = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("conflicted reset resume should consume the continuation");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
}

/// Backup preparation failure is a stable reset outcome and never starts replacement or analysis.
#[test]
fn reset_to_default_returns_typed_backup_failure_without_mutation_or_analysis() {
    let (_temp, logs, ignore_path, malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-reset-backup-failure.log"]);
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    let root = ignore_path
        .parent()
        .and_then(std::path::Path::parent)
        .expect("fixture Local Ignore should be below the installation root");
    let blocked_backup_root = root.join("CLASSIC Backup");
    std::fs::write(&blocked_backup_root, b"not a directory")
        .expect("backup root blocker should be written");

    let error = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("backup preparation should fail with a stable reset outcome");

    let contract::ResumeError::LocalIgnoreResetBackupFailure(failure) = &error else {
        panic!("expected reset backup failure, got {error:?}");
    };
    assert_eq!(
        error.kind(),
        contract::ResumeErrorKind::LocalIgnoreResetBackupFailure
    );
    assert_eq!(error.kind().as_str(), "local_ignore_reset_backup_failure");
    assert!(failure.path.starts_with(&blocked_backup_root));
    assert!(failure.stage.is_none());
    assert!(!failure.message.is_empty());
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
    assert!(
        logs.iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
    let replay = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("failed reset resume should consume the continuation");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
}

/// Replacement publication failures retain their stable kind, path, stage, and message.
#[test]
fn reset_replacement_publication_failure_projects_stable_typed_details() {
    let expected = shared_reset_outcomes();
    let path = PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml");
    let error = super::super::types::project_local_ignore_reset_error(
        classic_config_core::LocalIgnoreResetError::ReplacementPublication {
            path: path.clone(),
            stage: classic_config_core::LocalIgnoreResetPublicationStage::Publish,
            source: std::io::Error::other("injected replacement failure"),
        },
    );

    let contract::ResumeError::LocalIgnoreResetReplacementFailure(failure) = &error else {
        panic!("expected reset replacement failure, got {error:?}");
    };
    assert_eq!(
        error.kind(),
        contract::ResumeErrorKind::LocalIgnoreResetReplacementFailure
    );
    assert_eq!(error.kind().as_str(), expected.replacement_failure_code);
    assert_eq!(failure.path, path);
    assert_eq!(
        failure.stage,
        Some(contract::LocalIgnoreResetFailureStage::Publish)
    );
    assert_eq!(
        failure
            .stage
            .expect("replacement publication should retain its stage")
            .as_str(),
        "publish"
    );
    assert!(failure.message.contains("injected replacement failure"));
}

/// Durability uncertainty retains the verified backup receipt instead of masquerading as failure.
#[test]
fn reset_replacement_durability_unknown_projects_recoverable_receipt() {
    let expected = shared_reset_outcomes();
    let path = PathBuf::from("C:/CLASSIC/CLASSIC Data/CLASSIC Ignore.yaml");
    let backup_path = PathBuf::from("C:/CLASSIC/CLASSIC Backup/ignore.bak");
    let malformed_identity = YamlDataContentIdentity::from_bytes(b"malformed");
    let backup_identity = malformed_identity.clone();
    let replacement_identity = YamlDataContentIdentity::from_bytes(b"defaults");
    let error = super::super::types::project_local_ignore_reset_error(
        classic_config_core::LocalIgnoreResetError::ReplacementDurabilityUnknown {
            receipt: Box::new(classic_config_core::LocalIgnoreResetDurabilityReceipt {
                path: path.clone(),
                backup_path: backup_path.clone(),
                malformed_identity: malformed_identity.clone(),
                backup_identity: backup_identity.clone(),
                replacement_identity: replacement_identity.clone(),
            }),
            source: std::io::Error::other("directory sync failed"),
        },
    );

    let contract::ResumeError::LocalIgnoreResetDurabilityUnknown(receipt) = &error else {
        panic!("expected reset durability uncertainty, got {error:?}");
    };
    assert_eq!(
        error.kind(),
        contract::ResumeErrorKind::LocalIgnoreResetDurabilityUnknown
    );
    assert_eq!(error.kind().as_str(), expected.durability_unknown_code);
    assert_eq!(receipt.path, path);
    assert_eq!(receipt.backup_path, backup_path);
    assert_eq!(receipt.malformed_identity, malformed_identity);
    assert_eq!(receipt.backup_identity, backup_identity);
    assert_eq!(receipt.replacement_identity, replacement_identity);
    assert!(receipt.message.contains("directory sync failed"));
}

/// Cancellation observed before reset begins performs no backup, replacement, or analysis.
#[test]
fn cancellation_before_reset_to_default_performs_no_durable_or_analysis_work() {
    let expected = shared_reset_outcomes();
    let (_temp, logs, ignore_path, malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-reset-pre-cancelled.log"]);
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    pending.cancellation().cancel();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let cancelled = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("pre-reset cancellation should remain normal result data");

    assert_eq!(cancelled.status, contract::RunStatus::Cancelled);
    assert_eq!(cancelled.cancelled, logs.len());
    assert!(cancelled.installed_yaml_data.is_none());
    assert!(cancelled.effective_concurrency.is_none());
    assert!(events.is_empty());
    let root = ignore_path
        .parent()
        .and_then(std::path::Path::parent)
        .expect("fixture Local Ignore should be below the installation root");
    let mutated = std::fs::read(&ignore_path)
        .expect("malformed Local Ignore should remain readable")
        != malformed_ignore
        || root.join("CLASSIC Backup").exists()
        || logs
            .iter()
            .any(|log| crate::report::autoscan_report_path(log).exists());
    assert_eq!(mutated, expected.pre_reset_cancellation_mutates);
}

/// Cancellation after reset enters its critical section waits for durability, then skips analysis.
#[test]
fn cancellation_racing_after_reset_begins_returns_cancelled_after_durable_reset() {
    let expected = shared_reset_outcomes();
    let gate = LocalIgnoreResetGate::new();
    let hooks = ScanRunTestHooks::default().with_local_ignore_reset_gate(gate.clone());
    let (_temp, logs, ignore_path, malformed_ignore, mut initial) =
        paused_recovery_fixture_with_hooks(&["crash-reset-racing-cancel.log"], hooks);
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    // The run's own control: settling runs under it, so the racing cancel must land there.
    let cancellation = pending.cancellation().clone();

    let handle = std::thread::spawn(move || {
        get_runtime().block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
    });
    gate.wait_until_entered();
    cancellation.cancel();
    gate.release();
    let cancelled = handle
        .join()
        .expect("racing reset resume thread should join")
        .expect("post-critical cancellation should remain normal result data");

    assert_eq!(
        cancelled.status.as_str(),
        expected.post_critical_cancellation_status
    );
    assert_eq!(cancelled.cancelled, logs.len());
    // The reset transaction completed before cancellation was observed, so its receipt travels with
    // the cancelled result. Dropping it reported a bare cancellation for a run that had already
    // replaced the user's Local Ignore, leaving the backup path — the only route back to the
    // original bytes — unreported.
    let installed = cancelled
        .installed_yaml_data
        .as_ref()
        .expect("a completed reset must be reported even when cancellation wins");
    let reset = installed
        .local_ignore_reset
        .as_ref()
        .expect("the cancelled result must carry the durable reset receipt");
    assert_eq!(reset.local_ignore_path, ignore_path);
    assert!(reset.backup_path.exists());
    assert!(cancelled.effective_concurrency.is_none());
    assert_eq!(
        std::fs::read_to_string(&ignore_path).expect("reset Local Ignore should be readable"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n"
    );
    let root = ignore_path
        .parent()
        .and_then(std::path::Path::parent)
        .expect("fixture Local Ignore should be below the installation root");
    let backup_directory = root.join("CLASSIC Backup/YAML Data/Local Ignore");
    let backups = std::fs::read_dir(&backup_directory)
        .expect("durable reset should create its backup directory")
        .map(|entry| entry.expect("backup entry should be readable").path())
        .collect::<Vec<_>>();
    assert_eq!(backups.len(), 1);
    if expected.backup_must_equal_malformed_bytes {
        assert_eq!(
            std::fs::read(&backups[0]).expect("durable reset backup should be readable"),
            malformed_ignore
        );
    }
    assert!(
        logs.iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
}

/// Races two one-shot settlements on real threads and returns both outcomes in completion-agnostic
/// order.
///
/// These tests previously used `tokio::join!`, which polls both futures on one task. The claim
/// inside settling is a synchronous `take()` under a mutex with nothing awaited before it, so
/// joined futures always resolve in poll order and the mutex is never contended — nothing about
/// concurrent access was exercised at all. Two OS threads released together by a barrier put the
/// claim under genuine parallel entry.
///
/// The barrier is also what makes the arrangement self-verifying: `Barrier::wait` with two parties
/// cannot return until both threads have arrived, so a run that finishes at all is a run in which
/// both threads were live and about to claim. If the two ever stopped overlapping, this would hang
/// rather than quietly pass.
///
/// What that proves is bounded, and worth stating so nobody reads more into it. `Option::take`
/// under a `Mutex` makes two winners unreachable for any lock discipline that compiles, so this is
/// not a test that a non-atomic claim would fail. It is a test that under real parallel entry the
/// contract still holds end to end: exactly one caller wins, the loser gets the typed consumed
/// error rather than a wrong-typed or infrastructure one, and neither thread deadlocks or panics.
///
/// `claim` is a plain `fn` rather than a closure so each caller can supply its own settlement —
/// with no decision, or with a chosen one — without this helper having to name the borrowing
/// future `settle` returns.
fn race_two_claims(
    pending: &Arc<contract::PendingRecovery>,
    claim: fn(
        Arc<contract::PendingRecovery>,
    ) -> Result<contract::SettledRunResult, contract::ResumeError>,
) -> [Result<contract::SettledRunResult, contract::ResumeError>; 2] {
    let barrier = Arc::new(Barrier::new(2));
    let racers = [Arc::clone(pending), Arc::clone(pending)].map(|pending| {
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            claim(pending)
        })
    });
    racers.map(|racer| racer.join().expect("racing claim thread should not panic"))
}

/// Asserts exactly one of two racing claims won and the loser reported a consumed continuation.
fn assert_exactly_one_claim_won(
    outcomes: [Result<contract::SettledRunResult, contract::ResumeError>; 2],
) {
    let [first, second] = outcomes;
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
    let error = first
        .err()
        .or_else(|| second.err())
        .expect("one racing claim should fail");
    assert_eq!(error, contract::ResumeError::ContinuationConsumed);
    assert_eq!(error.kind().as_str(), "scan_run_continuation_consumed");
}

/// Sequential and concurrent replay both return the same typed consumed-continuation failure.
#[test]
fn proceed_without_ignore_settlement_rejects_every_replay() {
    let (_temp, _logs, _ignore_path, _malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-continuation-replay.log"]);
    let pending = Arc::new(
        initial
            .take_pending_recovery()
            .expect("recovery-required result should offer a pending recovery"),
    );

    assert_exactly_one_claim_won(race_two_claims(&pending, |pending| {
        get_runtime().block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
    }));

    let replay = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("every later settlement should reject replay");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
}

/// Asserts the ordinary post-discovery cancelled shape.
///
/// Complete discovery is retained, every accepted log counts as cancelled, and no intake or
/// concurrency facts are present because neither stage was reached. Shared by every path that
/// produces this shape from a paused run — a pre-cancelled settlement, a settlement with no
/// decision, and Rust abandoning a recovery after a failed delivery — so the contract they are all
/// required to honour is written down once and cannot drift between them.
fn assert_cancelled_after_discovery(result: &contract::RunResult, logs: &[PathBuf]) {
    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert_eq!(result.cancelled, logs.len());
    assert_eq!(
        result
            .discovery
            .as_ref()
            .expect("cancelled-after-discovery should retain discovery")
            .accepted_logs,
        logs
    );
    assert!(result.installed_yaml_data.is_none());
    assert!(result.effective_concurrency.is_none());
    assert!(result.continuation.is_none());
}

/// Pre-settle cancellation consumes the continuation before recovery or analysis can begin.
#[test]
fn cancellation_before_settling_returns_normal_cancelled_after_discovery_result() {
    let (_temp, logs, ignore_path, malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-continuation-cancelled.log"]);
    let pending = initial
        .take_pending_recovery()
        .expect("recovery-required result should offer a pending recovery");
    pending.cancellation().cancel();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let cancelled = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("pre-settle cancellation should remain expected result data");

    assert_cancelled_after_discovery(&contract::RunResult::from(cancelled), &logs);
    assert!(events.is_empty());
    assert!(
        logs.iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
    assert_eq!(
        std::fs::read(ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
    let replay = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("a cancelled settlement should still consume the continuation");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
}

/// Snapshots every file below `root` as a sorted path-to-bytes map.
///
/// Abandonment claims to touch nothing on disk, and the two things it could plausibly touch — an
/// Autoscan Report and the Local Ignore backup directory — sit in different subtrees. Comparing
/// whole trees proves the claim generally, instead of naming only the paths that exist today.
fn snapshot_tree(root: &std::path::Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("fixture tree should stay readable") {
            let path = entry.expect("fixture entry should be readable").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("fixture file should be readable");
                files.insert(path, bytes);
            }
        }
    }
    files
}

/// Asserts nothing below the fixture root was created, deleted, or rewritten.
///
/// Paths are compared before bytes, so a stray Autoscan Report or Local Ignore backup fails as a
/// readable path diff rather than as a wall of file contents.
fn assert_tree_unchanged(
    before: &std::collections::BTreeMap<PathBuf, Vec<u8>>,
    after: &std::collections::BTreeMap<PathBuf, Vec<u8>>,
) {
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>(),
        "abandonment created or removed files"
    );
    for (path, bytes) in before {
        assert_eq!(
            after.get(path),
            Some(bytes),
            "{} was rewritten",
            path.display()
        );
    }
}

/// Settling with no decision claims the continuation once, so concurrent and later attempts are
/// all rejected and nothing on disk changes.
#[test]
fn settling_without_a_decision_consumes_the_continuation_exactly_once() {
    let (temp, _logs, ignore_path, malformed_ignore, mut initial) =
        paused_recovery_fixture(&["crash-continuation-abandon-replay.log"]);
    let pending = Arc::new(
        initial
            .take_pending_recovery()
            .expect("recovery-required result should offer a pending recovery"),
    );
    let before = snapshot_tree(temp.path());

    assert_exactly_one_claim_won(race_two_claims(&pending, |pending| {
        get_runtime().block_on(pending.settle(
            None,
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
    }));

    get_runtime().block_on(async {
        let replayed_abandon = pending
            .settle(None, None, contract::ObserverFailurePolicy::ContinueRun)
            .await
            .expect_err("every later settlement without a decision should reject replay");
        assert_eq!(
            replayed_abandon,
            contract::ResumeError::ContinuationConsumed
        );
        // The spent claim also closes settling with a decision, and Reset To Default is the one
        // decision that could have written to disk had the claim survived.
        let replayed_reset = pending
            .settle(
                Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
                None,
                contract::ObserverFailurePolicy::ContinueRun,
            )
            .await
            .expect_err("a reset after abandonment should reject replay too");
        assert_eq!(replayed_reset, contract::ResumeError::ContinuationConsumed);
    });

    assert_tree_unchanged(&before, &snapshot_tree(temp.path()));
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
}

/// Pauses one malformed-Ignore run and takes its pending recovery under a held control.
fn pending_recovery_fixture(
    log_names: &[&str],
) -> (
    tempfile::TempDir,
    Vec<PathBuf>,
    PathBuf,
    Vec<u8>,
    contract::Cancellation,
    contract::RunResult,
    contract::PendingRecovery,
) {
    let cancellation = contract::Cancellation::new();
    let (temp, logs, ignore_path, malformed_ignore, mut paused) =
        paused_recovery_fixture_with_cancellation(
            log_names,
            ScanRunTestHooks::default(),
            &cancellation,
        );
    let pending = paused
        .take_pending_recovery()
        .expect("a recovery-required result should offer a pending recovery");
    (
        temp,
        logs,
        ignore_path,
        malformed_ignore,
        cancellation,
        paused,
        pending,
    )
}

/// Settling with Proceed Without Ignore finishes the same discovered Crash Logs, untouched Ignore.
#[test]
fn settling_with_proceed_without_ignore_resumes_the_same_discovered_crash_logs() {
    let (_temp, logs, ignore_path, malformed_ignore, cancellation, paused, pending) =
        pending_recovery_fixture(&["crash-settle-proceed.log"]);
    assert!(!pending.cancellation_requested());

    let settled = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("Proceed Without Ignore should settle into a terminal result");

    assert_eq!(settled.status, contract::RunStatus::Completed);
    assert_eq!(
        settled
            .discovery
            .as_ref()
            .expect("a settled run should retain the paused discovery")
            .accepted_logs,
        paused
            .discovery
            .as_ref()
            .expect("the paused run should retain completed discovery")
            .accepted_logs
    );
    assert_eq!(
        settled
            .logs
            .iter()
            .map(|log| (log.discovery_index, log.crash_log.clone()))
            .collect::<Vec<_>>(),
        vec![(0, logs[0].clone())]
    );
    assert_eq!(
        settled
            .installed_yaml_data
            .as_ref()
            .expect("a settled run should keep its Installed YAML Data facts")
            .local_ignore_state,
        contract::LocalIgnoreRunState::ProceedWithoutIgnore
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
    assert!(crate::report::autoscan_report_path(&logs[0]).is_file());
    assert!(!cancellation.is_cancelled());
}

/// Settling with Reset To Default repairs Local Ignore once, then finishes the same Crash Logs.
#[test]
fn settling_with_reset_to_default_repairs_local_ignore_and_resumes_the_same_crash_logs() {
    let (_temp, logs, ignore_path, malformed_ignore, _cancellation, _paused, pending) =
        pending_recovery_fixture(&[
            "crash-settle-reset-first.log",
            "crash-settle-reset-second.log",
        ]);
    assert!(pending.installed_yaml_data().local_ignore_reset_available);
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let settled = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("Reset To Default should settle into a terminal result");

    assert_eq!(settled.status, contract::RunStatus::Completed);
    assert_eq!(
        settled
            .discovery
            .as_ref()
            .expect("a settled run should retain the paused discovery")
            .accepted_logs,
        logs
    );
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, contract::Event::DiscoveryCompleted(_))),
        "settling must not rediscover"
    );
    let installed = settled
        .installed_yaml_data
        .as_ref()
        .expect("a settled reset should expose its Installed YAML Data facts");
    assert_eq!(
        installed.local_ignore_state,
        contract::LocalIgnoreRunState::ResetToDefault
    );
    let reset = installed
        .local_ignore_reset
        .as_ref()
        .expect("a settled reset should expose its backup and replacement");
    assert_eq!(
        std::fs::read(&reset.backup_path).expect("verified reset backup should be readable"),
        malformed_ignore
    );
    assert_eq!(
        std::fs::read_to_string(&ignore_path).expect("reset Local Ignore should be readable"),
        "CLASSIC_Ignore_Fallout4:\n  - IgnoreThis.dll\n"
    );
    assert!(
        logs.iter()
            .all(|log| crate::report::autoscan_report_path(log).is_file())
    );
}

/// Settling with no decision is abandonment: cancel, then cancelled after discovery, no writes.
#[test]
fn settling_without_a_decision_finishes_cancelled_after_discovery_and_touches_nothing() {
    let (temp, logs, ignore_path, malformed_ignore, cancellation, _paused, pending) =
        pending_recovery_fixture(&["crash-settle-abandoned.log"]);
    let before = snapshot_tree(temp.path());
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let settled = get_runtime()
        .block_on(pending.settle(
            None,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("settling without a decision should remain expected result data");

    assert_cancelled_after_discovery(&contract::RunResult::from(settled), &logs);
    assert!(events.is_empty());
    // No decision cancels the run's own control, so the frontend holding it sees the same
    // cancelled run every other cancellation path produces.
    assert!(cancellation.is_cancelled());
    assert!(pending.cancellation_requested());
    assert_tree_unchanged(&before, &snapshot_tree(temp.path()));
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
}

/// A run cancelled before the frontend asks reports it, and no decision can then touch disk.
#[test]
fn a_pending_recovery_whose_run_was_already_cancelled_reports_it_and_settles_cancelled() {
    let (temp, logs, ignore_path, malformed_ignore, cancellation, _paused, pending) =
        pending_recovery_fixture(&["crash-settle-already-cancelled.log"]);
    assert!(!pending.cancellation_requested());
    // The frontend's own handle, not one reached through the pending recovery.
    cancellation.cancel();
    assert!(pending.cancellation_requested());
    let before = snapshot_tree(temp.path());

    // Reset To Default is the one decision that could write; cancellation must still win.
    let settled = get_runtime()
        .block_on(pending.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("settling a cancelled run should remain expected result data");

    assert_cancelled_after_discovery(&contract::RunResult::from(settled), &logs);
    assert_tree_unchanged(&before, &snapshot_tree(temp.path()));
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
        malformed_ignore
    );
}

/// Replaying a settlement, sequentially or concurrently, is the typed consumed failure.
#[test]
fn settling_a_pending_recovery_twice_reports_the_typed_consumed_continuation_failure() {
    let (_temp, _logs, _ignore_path, _malformed_ignore, _cancellation, _paused, pending) =
        pending_recovery_fixture(&["crash-settle-replay.log"]);
    let pending = Arc::new(pending);
    let barrier = Arc::new(Barrier::new(2));
    let racers = [Arc::clone(&pending), Arc::clone(&pending)].map(|pending| {
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            barrier.wait();
            get_runtime().block_on(pending.settle(
                Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
                None,
                contract::ObserverFailurePolicy::ContinueRun,
            ))
        })
    });
    let [first, second] =
        racers.map(|racer| racer.join().expect("racing settle thread should not panic"));
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
    let lost = first
        .err()
        .or_else(|| second.err())
        .expect("one racing settlement should fail");
    assert_eq!(lost, contract::ResumeError::ContinuationConsumed);

    let replay = get_runtime()
        .block_on(pending.settle(None, None, contract::ObserverFailurePolicy::ContinueRun))
        .expect_err("every later settlement should reject replay");
    assert_eq!(replay, contract::ResumeError::ContinuationConsumed);
    assert_eq!(replay.kind().as_str(), "scan_run_continuation_consumed");
}

/// Only a paused run offers a pending recovery, and taking it leaves no continuation behind.
#[test]
fn only_a_paused_run_offers_a_pending_recovery_and_only_once() {
    let (completed, _events) = observer_scenario(None);
    let mut completed = completed;
    assert_eq!(completed.status, contract::RunStatus::Completed);
    assert!(completed.take_pending_recovery().is_none());

    let (_temp, _logs, _ignore_path, _malformed_ignore, _cancellation, mut paused, _pending) =
        pending_recovery_fixture(&["crash-settle-taken-once.log"]);
    assert_eq!(
        paused.status,
        contract::RunStatus::LocalIgnoreRecoveryRequired
    );
    assert!(paused.continuation.is_none());
    assert!(paused.take_pending_recovery().is_none());
    // The paused facts stay readable after the pending recovery left, for rendering the pause.
    assert!(paused.installed_yaml_data.is_some());
    assert!(paused.discovery.is_some());
}

/// Taking a pending recovery captures the paused run's accepted discovery count.
#[test]
fn pending_recovery_captures_retained_log_count_from_paused_discovery() {
    let (_temp_one, _logs_one, _ignore_one, _malformed_one, _cancel_one, _paused_one, pending_one) =
        pending_recovery_fixture(&["crash-retained-one.log"]);
    assert_eq!(pending_one.retained_log_count(), 1);

    let (_temp_two, _logs_two, _ignore_two, _malformed_two, _cancel_two, _paused_two, pending_two) =
        pending_recovery_fixture(&["crash-retained-first.log", "crash-retained-second.log"]);
    assert_eq!(pending_two.retained_log_count(), 2);
}

#[test]
fn targeted_run_keeps_the_accepted_updated_snapshot_when_installation_files_change() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let cache_root = root.join("isolated-cache");
    let cache = cache_root.join("CLASSIC").join("yaml-cache");
    std::fs::create_dir_all(&cache).expect("isolated cache should be created");
    let updated_game = cache.join("CLASSIC Fallout4.yaml");
    std::fs::write(
        &updated_game,
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: \"F4SE\"\n",
            "  GameVersion: \"1.10.163\"\n",
            "  CRASHGEN_LatestVer: \"1.28.6\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: \"Fallout4\"\n",
            "Crashlog_Plugins_Exclude: []\n",
            "Crashlog_Records_Exclude: []\n",
            "Crashlog_Error_Check:\n",
            "  - id: updated-snapshot-rule\n",
            "    name: Updated Snapshot Rule\n",
            "    severity: 5\n",
            "    main_error_contains_any: [EXCEPTION_ACCESS_VIOLATION]\n",
            "Crashlog_Stack_Check: []\n",
            "Mods_CONF: []\n",
            "Mods_CORE: []\n",
            "Mods_FREQ: []\n",
            "Mods_SOLU: []\n",
            "Crashgen_Registry:\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        ),
    )
    .expect("updated game YAML Data should be written");
    let log_path = write_fixture_log(&temp, "crash-updated-snapshot.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, true),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );
    let bundled_main = data.join("databases").join("CLASSIC Main.yaml");
    let local_ignore = data.join("CLASSIC Ignore.yaml");
    let mut changed = false;
    let mut observer = |event| {
        if !changed && matches!(event, contract::Event::EffectiveConcurrencySelected { .. }) {
            changed = true;
            std::fs::write(
                &updated_game,
                b"schema_version: \"1.0\"\ninvalid: changed\n",
            )
            .expect("selected game path should be replaced after intake");
            std::fs::write(
                &bundled_main,
                b"schema_version: \"2.0\"\ninvalid: changed\n",
            )
            .expect("selected Main path should be replaced after intake");
            std::fs::write(&local_ignore, b"not: [valid")
                .expect("selected Local Ignore path should be replaced after intake");
        }
    };

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            ScanRunTestHooks::default().with_yaml_cache_root(cache_root),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("the retained snapshot should complete after installation changes");

    assert!(
        changed,
        "the fixture should replace files only after intake"
    );
    let installed = result
        .installed_yaml_data
        .as_ref()
        .expect("completed intake should expose selected Installed YAML Data");
    assert_eq!(
        installed.main.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        installed.game_file.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Updated
    );
    let report = std::fs::read_to_string(crate::report::autoscan_report_path(&log_path))
        .expect("Autoscan Report should be readable");
    assert!(report.contains("Updated Snapshot Rule"));
    assert!(!report.contains("invalid: changed"));
}

#[test]
fn targeted_run_exposes_independent_updated_candidate_fallback_diagnostics() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let cache_root = root.join("isolated-cache");
    let cache = cache_root.join("CLASSIC").join("yaml-cache");
    std::fs::create_dir_all(&cache).expect("isolated cache should be created");
    let bundled_main = std::fs::read_to_string(data.join("databases/CLASSIC Main.yaml"))
        .expect("bundled Main should be readable");
    let bundled_game = std::fs::read_to_string(data.join("databases/CLASSIC Fallout4.yaml"))
        .expect("bundled game should be readable");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        bundled_main.replace("schema_version: \"2.0\"", "schema_version: \"3.0\""),
    )
    .expect("incompatible updated Main should be written");
    std::fs::write(
        cache.join("CLASSIC Fallout4.yaml"),
        bundled_game.replace("Main_Root_Name: \"Fallout4\"", "Main_Root_Name: \"Skyrim\""),
    )
    .expect("semantically invalid updated game should be written");
    let log_path = write_fixture_log(&temp, "crash-fallback-diagnostics.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(cache_root),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("rejected update candidates should fall back independently");

    let installed = result
        .installed_yaml_data
        .as_ref()
        .expect("completed intake should expose Installed YAML Data metadata");
    assert_eq!(
        installed.main.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        installed.game_file.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert!(installed.diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(classic_config_core::InstalledYamlDataRole::Main)
            && diagnostic.candidate()
                == Some(classic_config_core::InstalledYamlDataProvenance::Updated)
            && diagnostic.kind() == contract::InstalledYamlDataRunDiagnosticKind::IncompatibleSchema
    }));
    assert!(installed.diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(classic_config_core::InstalledYamlDataRole::Game)
            && diagnostic.candidate()
                == Some(classic_config_core::InstalledYamlDataProvenance::Updated)
            && diagnostic.kind() == contract::InstalledYamlDataRunDiagnosticKind::InvalidRoleData
    }));
}

#[test]
fn targeted_run_selects_missing_canonical_main_previous_sibling_read_only() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let cache_root = root.join("isolated-cache");
    let cache = cache_root.join("CLASSIC").join("yaml-cache");
    std::fs::create_dir_all(&cache).expect("isolated cache should be created");
    let previous = cache.join("CLASSIC Main.yaml.prev");
    std::fs::copy(data.join("databases/CLASSIC Main.yaml"), &previous)
        .expect("valid previous Main should be written");
    let log_path = write_fixture_log(&temp, "crash-previous-main.log");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(cache_root),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("a valid previous Main should complete the run");

    let installed = result
        .installed_yaml_data
        .as_ref()
        .expect("completed intake should expose Installed YAML Data metadata");
    assert_eq!(
        installed.main.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Previous
    );
    assert!(
        previous.exists(),
        "the previous sibling must remain in place"
    );
    assert!(
        !cache.join("CLASSIC Main.yaml").exists(),
        "the run must not promote the previous sibling"
    );
}

#[test]
fn fcx_configuration_scan_failure_is_a_typed_intake_error() {
    let temp = tempdir().expect("tempdir should succeed");
    let missing_game_root = temp.path().join("missing-game-root");
    // Exercise the post-intake seam directly so a real host registry installation cannot
    // replace the deliberately missing configured root and make this failure test machine-specific.
    let source = super::super::engine::detect_setup_configuration_issues(
        None,
        Some(missing_game_root.as_path()),
        GameId::Fallout4,
    )
    .expect_err("the missing fallback root should fail configuration scanning");
    let error = contract::InfrastructureError::new(
        contract::InfrastructureErrorStage::Intake,
        Some(missing_game_root.clone()),
        source.to_string(),
    );

    assert_eq!(error.stage, contract::InfrastructureErrorStage::Intake);
    assert_eq!(error.path, Some(missing_game_root));
    assert!(error.message.contains("configuration issues"));
}

#[test]
fn fcx_configuration_scan_of_an_existing_fallback_root_without_config_files_finds_nothing() {
    // The counterpart to the missing-root failure above: a configured folder that exists but is
    // no game install leaves setup validation to report it, so the run keeps its setup result.
    // Frontend tests rely on this to reach `SetupFailed` on hosts with no game installed.
    let temp = tempdir().expect("tempdir should succeed");

    let issues = super::super::engine::detect_setup_configuration_issues(
        None,
        Some(temp.path()),
        GameId::Fallout4,
    )
    .expect("an existing fallback root should scan cleanly");

    assert!(issues.is_empty());
}

#[test]
fn fcx_configuration_scan_uses_the_game_root_resolved_by_setup() {
    let configured_root = PathBuf::from("C:/stale-configured-root");
    let resolved_root = PathBuf::from("D:/resolved-game-root");

    assert_eq!(
        super::super::engine::configuration_issue_scan_root(
            Some(resolved_root.as_path()),
            Some(configured_root.as_path()),
        ),
        Some(resolved_root.as_path())
    );
    assert_eq!(
        super::super::engine::configuration_issue_scan_root(None, Some(configured_root.as_path())),
        Some(configured_root.as_path())
    );
}

#[test]
fn final_request_constructors_cover_every_valid_intent() {
    let standard_intents = [
        StandardUnsolvedLogsIntent::LeaveInPlace,
        StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
        StandardUnsolvedLogsIntent::MoveToCustom(std::path::PathBuf::from(
            "C:/CLASSIC/Unsolved Logs",
        )),
    ];

    for unsolved_logs in standard_intents {
        let request = contract::Request::standard(
            final_run_configuration(),
            final_standard_source(),
            unsolved_logs.clone(),
        );
        let contract::Request::Standard(request) = request else {
            panic!("standard constructor must preserve the tagged representation");
        };
        assert!(!request.fcx_enabled());
        assert_eq!(request.unsolved_logs(), &unsolved_logs);

        let request = contract::Request::standard_with_fcx(
            final_run_configuration(),
            final_standard_source(),
            unsolved_logs,
            final_setup_context(),
        );
        let contract::Request::Standard(request) = request else {
            panic!("FCX standard constructor must preserve the tagged representation");
        };
        assert!(request.fcx_enabled());
        assert!(request.setup_context().is_some());
    }

    let targeted_source = || TargetedCrashLogScanSource {
        inputs: vec![std::path::PathBuf::from("C:/Logs/crash.log")],
    };
    let request = contract::Request::targeted(final_run_configuration(), targeted_source());
    let contract::Request::Targeted(request) = request else {
        panic!("targeted constructor must preserve the tagged representation");
    };
    assert!(!request.fcx_enabled());

    let request = contract::Request::targeted_with_fcx(
        final_run_configuration(),
        targeted_source(),
        final_setup_context(),
    );
    let contract::Request::Targeted(request) = request else {
        panic!("FCX targeted constructor must preserve the tagged representation");
    };
    assert!(request.fcx_enabled());
    assert!(request.setup_context().is_some());
}

#[test]
fn cancellation_control_is_opaque_cloneable_and_separate_from_the_request() {
    let request = contract::Request::targeted(
        final_run_configuration(),
        TargetedCrashLogScanSource { inputs: Vec::new() },
    );
    let cancellation = contract::Cancellation::new();
    let adapter_control = cancellation.clone();

    assert!(matches!(request, contract::Request::Targeted(_)));
    assert!(!cancellation.is_cancelled());
    adapter_control.cancel();
    assert!(cancellation.is_cancelled());
}

#[test]
fn targeted_cancellation_before_discovery_has_no_discovery_result() {
    let temp = tempdir().expect("tempdir should succeed");
    let mut configuration = final_run_configuration();
    configuration.installation_root = temp.path().to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![temp.path().join("unobserved-target.log")],
        },
    );
    let cancellation = contract::Cancellation::new();
    cancellation.cancel();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("pre-discovery cancellation should be an expected terminal result");

    assert_eq!(result.status, contract::RunStatus::CancelledBeforeDiscovery);
    assert!(result.discovery.is_none());
    assert!(events.is_empty());
}

#[test]
fn standard_cancellation_before_discovery_has_no_discovery_result_or_side_effects() {
    let temp = tempdir().expect("tempdir should succeed");
    let mut configuration = final_run_configuration();
    configuration.installation_root = temp.path().to_path_buf();
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: temp.path().to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: None,
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );
    let cancellation = contract::Cancellation::new();
    cancellation.cancel();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("pre-discovery cancellation should be an expected terminal result");

    assert_eq!(result.status, contract::RunStatus::CancelledBeforeDiscovery);
    assert!(result.discovery.is_none());
    assert!(events.is_empty());
    assert!(!temp.path().join("Crash Logs").exists());
}

#[test]
fn targeted_cancellation_during_discovery_discards_partial_results() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let directory = root.join("targeted-cancellation-tree");
    std::fs::create_dir_all(&directory).expect("targeted cancellation directory should be created");
    for index in 0..2_000 {
        std::fs::write(
            directory.join(format!("crash-targeted-discovery-cancel-{index:04}.log")),
            b"targeted discovery cancellation fixture",
        )
        .expect("targeted discovery fixture should be written");
    }
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![directory],
        },
    );
    let cancellation = contract::Cancellation::new();
    let cancellation_request = cancellation.clone();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(async {
            let canceller = tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                cancellation_request.cancel();
            });
            let result = contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            )
            .await;
            canceller.await.expect("cancellation task should complete");
            result
        })
        .expect("discovery cancellation should be an expected terminal result");

    assert_eq!(result.status, contract::RunStatus::CancelledBeforeDiscovery);
    assert!(result.discovery.is_none());
    assert!(events.is_empty());
}

#[test]
fn standard_cancellation_during_discovery_discards_partial_results() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    for index in 0..256 {
        std::fs::write(
            root.join(format!("crash-standard-discovery-cancel-{index:04}.log")),
            b"discovery cancellation fixture",
        )
        .expect("standard discovery fixture should be written");
    }
    let first_moved_log = root
        .join("Crash Logs")
        .join("crash-standard-discovery-cancel-0000.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );
    let cancellation = contract::Cancellation::new();
    let cancellation_request = cancellation.clone();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(async {
            let canceller = tokio::spawn(async move {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while !first_moved_log.exists() {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .expect("standard discovery should move the first fixture");
                cancellation_request.cancel();
            });
            let result = contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            )
            .await;
            canceller.await.expect("cancellation task should complete");
            result
        })
        .expect("discovery cancellation should be an expected terminal result");

    assert_eq!(result.status, contract::RunStatus::CancelledBeforeDiscovery);
    assert!(result.discovery.is_none());
    assert!(events.is_empty());
    let unmoved_logs = std::fs::read_dir(root)
        .expect("standard fixture root should remain readable")
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("crash-standard-discovery-cancel-")
        })
        .count();
    assert!(
        unmoved_logs > 0,
        "cancellation should stop within the Standard move phase"
    );
}

#[test]
fn targeted_cancellation_immediately_after_discovery_retains_the_complete_result() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let explicit = root.join("selected-input.txt");
    std::fs::write(&explicit, b"explicit targeted input")
        .expect("explicit targeted fixture should be written");
    let directory = root.join("selected-directory");
    let nested_directory = directory.join("nested");
    std::fs::create_dir_all(&nested_directory)
        .expect("nested targeted fixture directory should be created");
    let nested = nested_directory.join("crash-nested-target.log");
    std::fs::write(&nested, b"nested targeted input")
        .expect("nested targeted fixture should be written");
    let missing = root.join("missing-target.log");
    let inputs = vec![
        explicit.clone(),
        directory.clone(),
        nested.clone(),
        missing.clone(),
    ];
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: inputs.clone(),
        },
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut observed_discovery = None;
    let mut later_event_observed = false;
    let result = {
        let mut observer = |event| match event {
            contract::Event::DiscoveryCompleted(discovery) => {
                observed_discovery = Some(discovery);
                observer_cancellation.cancel();
            }
            _ => later_event_observed = true,
        };

        get_runtime()
            .block_on(contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("post-discovery cancellation should be an expected terminal result")
    };

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert!(result.effective_concurrency.is_none());
    assert!(!later_event_observed);
    let retained = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    let observed = observed_discovery
        .as_ref()
        .expect("completed discovery must be observable");
    assert_eq!(retained.source, CrashLogScanDiscoverySource::Targeted);
    assert_eq!(retained.accepted_logs, vec![explicit, nested]);
    assert_eq!(retained.searched_locations, inputs);
    assert_eq!(retained.rejected_inputs.len(), 1);
    assert_eq!(retained.rejected_inputs[0].path, missing);
    assert_eq!(observed.source, retained.source);
    assert_eq!(observed.accepted_logs, retained.accepted_logs);
    assert_eq!(observed.searched_locations, retained.searched_locations);
    assert_eq!(
        observed
            .rejected_inputs
            .iter()
            .map(|rejection| (&rejection.path, &rejection.reason))
            .collect::<Vec<_>>(),
        retained
            .rejected_inputs
            .iter()
            .map(|rejection| (&rejection.path, &rejection.reason))
            .collect::<Vec<_>>()
    );
    assert_eq!(result.total, 2);
    assert_eq!(result.cancelled, 2);
    assert!(
        result
            .logs
            .iter()
            .all(|log| { log.disposition == contract::LogDisposition::CancelledBeforeStart })
    );
}

#[test]
fn standard_cancellation_immediately_after_discovery_retains_configured_sources() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let base_log = root.join("crash-standard-base.log");
    std::fs::write(&base_log, b"standard base input")
        .expect("standard base fixture should be written");
    let custom = root.join("Custom Logs");
    std::fs::create_dir_all(custom.join("nested"))
        .expect("custom fixture directories should be created");
    let custom_log = custom.join("crash-standard-custom.log");
    std::fs::write(&custom_log, b"standard custom input")
        .expect("standard custom fixture should be written");
    std::fs::write(
        custom.join("nested").join("crash-standard-nested.log"),
        b"nested custom input",
    )
    .expect("nested custom fixture should be written");
    let documents = root.join("Configured Documents");
    std::fs::create_dir_all(&documents).expect("configured documents fixture should be created");
    let moved_base_log = root.join("Crash Logs").join("crash-standard-base.log");
    let searched_locations = vec![
        root.to_path_buf(),
        root.join("Crash Logs"),
        custom.clone(),
        documents.clone(),
    ];
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: Some(custom),
            configured_documents_root: Some(documents),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut observed_discovery = None;
    let mut later_event_observed = false;
    let result = {
        let mut observer = |event| match event {
            contract::Event::DiscoveryCompleted(discovery) => {
                observed_discovery = Some(discovery);
                observer_cancellation.cancel();
            }
            _ => later_event_observed = true,
        };

        get_runtime()
            .block_on(contract::execute(
                request,
                &cancellation,
                Some(&mut observer),
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("post-discovery cancellation should be an expected terminal result")
    };

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert!(result.effective_concurrency.is_none());
    assert!(!later_event_observed);
    let retained = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    let observed = observed_discovery
        .as_ref()
        .expect("completed discovery must be observable");
    assert_eq!(retained.source, CrashLogScanDiscoverySource::Standard);
    assert_eq!(retained.accepted_logs, vec![moved_base_log, custom_log]);
    assert!(retained.rejected_inputs.is_empty());
    assert_eq!(retained.searched_locations, searched_locations);
    assert_eq!(observed.source, retained.source);
    assert_eq!(observed.accepted_logs, retained.accepted_logs);
    assert_eq!(observed.searched_locations, retained.searched_locations);
    assert_eq!(result.total, 2);
    assert_eq!(result.cancelled, 2);
    assert!(
        result
            .logs
            .iter()
            .all(|log| { log.disposition == contract::LogDisposition::CancelledBeforeStart })
    );
}

#[test]
fn final_contract_exposes_all_stable_variant_identifiers() {
    assert_eq!(
        contract::RunStatus::LocalIgnoreRecoveryRequired.as_str(),
        "local_ignore_recovery_required"
    );
    assert_eq!(
        contract::LocalIgnoreRunState::RecoveryRequired.as_str(),
        "recovery_required"
    );
    assert_eq!(
        contract::LocalIgnoreRunState::ProceedWithoutIgnore.as_str(),
        "proceed_without_ignore"
    );
    assert_eq!(
        contract::LocalIgnoreRunState::ResetToDefault.as_str(),
        "reset_to_default"
    );
    assert_eq!(
        contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore.as_str(),
        "proceed_without_ignore"
    );
    assert_eq!(
        contract::LocalIgnoreRecoveryDecision::ResetToDefault.as_str(),
        "reset_to_default"
    );
    assert_eq!(
        contract::ResumeErrorKind::ContinuationConsumed.as_str(),
        "scan_run_continuation_consumed"
    );
    assert_eq!(
        contract::ResumeErrorKind::LocalIgnoreResetConflict.as_str(),
        "local_ignore_reset_conflict"
    );
    assert_eq!(
        contract::ResumeErrorKind::LocalIgnoreResetBackupFailure.as_str(),
        "local_ignore_reset_backup_failure"
    );
    assert_eq!(
        contract::ResumeErrorKind::LocalIgnoreResetReplacementFailure.as_str(),
        "local_ignore_reset_replacement_failure"
    );
    assert_eq!(
        contract::ResumeErrorKind::LocalIgnoreResetDurabilityUnknown.as_str(),
        "local_ignore_reset_durability_unknown"
    );

    assert_eq!(
        contract::InfrastructureErrorStage::RequestValidation.as_str(),
        "request_validation"
    );
    assert_eq!(
        contract::InfrastructureErrorStage::Discovery.as_str(),
        "discovery"
    );
    assert_eq!(
        contract::InfrastructureErrorStage::Intake.as_str(),
        "intake"
    );
    assert_eq!(
        contract::InfrastructureErrorStage::FormIdDatabaseAccess.as_str(),
        "formid_database_access"
    );
    assert_eq!(
        contract::InfrastructureErrorStage::Initialization.as_str(),
        "initialization"
    );
    assert_eq!(
        contract::InfrastructureErrorStage::InternalInvariant.as_str(),
        "internal_invariant"
    );

    assert_eq!(contract::LogDisposition::Succeeded.as_str(), "succeeded");
    assert_eq!(contract::LogDisposition::Failed.as_str(), "failed");
    assert_eq!(
        contract::LogDisposition::CancelledBeforeStart.as_str(),
        "cancelled_before_start"
    );
    assert_eq!(contract::LogFailureStage::Analysis.as_str(), "analysis");
    assert_eq!(
        contract::LogFailureStage::ReportWrite.as_str(),
        "report_write"
    );
    assert_eq!(
        contract::LogFailureStage::UnsolvedLogsFinalization.as_str(),
        "unsolved_logs_finalization"
    );
}

#[test]
fn final_operation_accepts_optional_observer_and_retains_completed_discovery() {
    let temp = tempdir().expect("tempdir should succeed");
    let mut configuration = final_run_configuration();
    configuration.installation_root = temp.path().to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource { inputs: Vec::new() },
    );
    let cancellation = contract::Cancellation::new();
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("an empty targeted run should be an expected terminal result");

    assert_eq!(result.status, contract::RunStatus::NoCrashLogsFound);
    assert!(result.effective_concurrency.is_none());
    assert_eq!(result.logs.len(), 0);
    let discovery = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    assert_eq!(discovery.source, CrashLogScanDiscoverySource::Targeted);
    assert!(matches!(
        events.as_slice(),
        [contract::Event::DiscoveryCompleted(event_discovery)]
            if event_discovery.source == CrashLogScanDiscoverySource::Targeted
    ));
}

#[test]
fn final_operation_rejects_zero_concurrency_with_typed_request_stage() {
    let mut configuration = final_run_configuration();
    configuration.max_concurrent = Some(0);
    let request = contract::Request::standard(
        configuration,
        final_standard_source(),
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );

    let error = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("zero is not a valid explicit concurrency value");

    assert_eq!(
        error.stage,
        contract::InfrastructureErrorStage::RequestValidation
    );
    assert!(error.path.is_none());
    assert!(error.message.contains("max_concurrent"));
}

#[test]
fn final_log_result_preserves_multiple_structured_failure_stages() {
    let fixture = shared_failure_fixtures().log_result;
    let failures = super::super::executor::collect_log_failures(
        Some(fixture.failures[0].message.clone()),
        Some(fixture.failures[1].message.clone()),
        Some(fixture.failures[2].message.clone()),
    );
    let result = contract::LogResult {
        discovery_index: fixture.discovery_index,
        crash_log: std::path::PathBuf::from(&fixture.crash_log),
        autoscan_report: fixture.autoscan_report.as_ref().map(PathBuf::from),
        disposition: contract::LogDisposition::Failed,
        failures,
        message: Some(fixture.message.clone()),
        moved_to_unsolved_logs: fixture.moved_to_unsolved_logs,
        processing_time_us: fixture.processing_time_us,
        processing_time_ms: fixture.processing_time_ms,
        formid_count: fixture.formid_count,
        plugin_count: fixture.plugin_count,
        suspect_count: fixture.suspect_count,
    };

    assert_eq!(result.discovery_index, fixture.discovery_index);
    assert_eq!(result.crash_log, PathBuf::from(fixture.crash_log));
    assert_eq!(
        result.autoscan_report,
        fixture.autoscan_report.map(PathBuf::from)
    );
    assert_eq!(result.disposition.as_str(), fixture.disposition);
    assert_eq!(
        result
            .failures
            .iter()
            .map(|failure| (failure.stage.as_str(), failure.message.as_str()))
            .collect::<Vec<_>>(),
        fixture
            .failures
            .iter()
            .map(|failure| (failure.stage.as_str(), failure.message.as_str()))
            .collect::<Vec<_>>()
    );
    assert_eq!(result.message.as_deref(), Some(fixture.message.as_str()));
    assert_eq!(
        result.moved_to_unsolved_logs,
        fixture.moved_to_unsolved_logs
    );
    assert_eq!(result.processing_time_us, fixture.processing_time_us);
    assert_eq!(result.processing_time_ms, fixture.processing_time_ms);
    assert_eq!(result.formid_count, fixture.formid_count);
    assert_eq!(result.plugin_count, fixture.plugin_count);
    assert_eq!(result.suspect_count, fixture.suspect_count);
}

#[test]
fn final_operation_reports_effective_concurrency_and_stable_log_events() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let log_path = write_fixture_log(&temp, "crash-final-contract.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(4);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("the final operation should route through the existing run internals");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!(result.effective_concurrency, Some(1));
    assert_eq!(result.logs.len(), 1);
    assert_eq!(result.logs[0].discovery_index, 0);
    assert_eq!(result.logs[0].crash_log, log_path);
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(matches!(
        events.first(),
        Some(contract::Event::DiscoveryCompleted(_))
    ));
    assert!(matches!(
        events.get(1),
        Some(contract::Event::EffectiveConcurrencySelected {
            effective_concurrency: 1
        })
    ));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, contract::Event::LogQueued(_)))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, contract::Event::LogStarted(_)))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, contract::Event::LogPhase { .. }))
    );
    assert!(events.iter().any(|event| matches!(
        event,
        contract::Event::LogFinished {
            disposition: contract::LogDisposition::Succeeded,
            ..
        }
    )));
}

/// Verifies adaptive selection is published once and retained for low-volume work.
#[test]
fn adaptive_low_volume_run_selects_and_retains_one_worker() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let log = write_fixture_log(&temp, "crash-adaptive-low-volume.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = None;
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource { inputs: vec![log] },
    );
    let mut selected = Vec::new();
    let mut observer = |event| {
        if let contract::Event::EffectiveConcurrencySelected {
            effective_concurrency,
        } = event
        {
            selected.push(effective_concurrency);
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("adaptive low-volume run should complete");

    assert_eq!(selected, vec![1]);
    assert_eq!(result.effective_concurrency, Some(1));
}

/// Verifies observer presence and callback latency do not control scheduling or outcomes.
#[test]
fn observer_presence_and_latency_do_not_change_scheduling_or_terminal_results() {
    let (unobserved, unobserved_events) = observer_scenario(None);
    let (recorded, recorded_events) = observer_scenario(Some(Duration::ZERO));
    let (slow, slow_events) = observer_scenario(Some(Duration::from_millis(2)));

    assert!(unobserved_events.is_empty());
    assert_eq!(run_signature(&unobserved), run_signature(&recorded));
    assert_eq!(run_signature(&recorded), run_signature(&slow));

    let started_indices = |events: &[contract::Event]| {
        events
            .iter()
            .filter_map(|event| match event {
                contract::Event::LogStarted(log) => Some(log.discovery_index),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(started_indices(&recorded_events), vec![0, 1]);
    assert_eq!(started_indices(&slow_events), vec![0, 1]);
}

/// Verifies serial admission remains occupied until the prior log is durably finished.
#[test]
fn serial_scheduler_finishes_one_log_before_starting_the_next() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let first = write_fixture_log(&temp, "crash-serial-first.log");
    let second = write_fixture_log(&temp, "crash-serial-second.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![first, second],
        },
    );
    let mut events = Vec::new();
    let mut observer = |event| events.push(event);

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("serial final operation should complete");

    assert_eq!(result.effective_concurrency, Some(1));
    assert_eq!(result.succeeded, 2);
    let lifecycle = events
        .iter()
        .filter_map(|event| match event {
            contract::Event::LogStarted(log) => Some(("started", log.discovery_index)),
            contract::Event::LogFinished { log, .. } => Some(("finished", log.discovery_index)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        lifecycle,
        vec![
            ("started", 0),
            ("finished", 0),
            ("started", 1),
            ("finished", 1),
        ]
    );
}

/// Verifies cancellation requested while logs are queued prevents every admission.
#[test]
fn cancellation_while_queued_never_emits_started() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let logs = vec![
        write_fixture_log(&temp, "crash-queued-first.log"),
        write_fixture_log(&temp, "crash-queued-second.log"),
    ];
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: logs.clone(),
        },
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut events = Vec::new();
    let mut observer = |event| {
        if matches!(event, contract::Event::LogQueued(_)) {
            observer_cancellation.cancel();
        }
        events.push(event);
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("queued cancellation should produce a terminal result");

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert_eq!(result.cancelled, 2);
    assert!(
        result
            .logs
            .iter()
            .all(|log| log.disposition == contract::LogDisposition::CancelledBeforeStart)
    );
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, contract::Event::LogStarted(_)))
    );
    assert!(
        logs.iter()
            .all(|log| { !crate::report::autoscan_report_path(log).exists() })
    );
}

/// Verifies admitted logs finish durably while later queued logs remain unstarted.
#[test]
fn cancellation_with_multiple_admitted_logs_preserves_their_durable_boundary() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let logs = (0..4)
        .map(|index| write_fixture_log(&temp, &format!("crash-admitted-{index}.log")))
        .collect::<Vec<_>>();
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(2);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: logs.clone(),
        },
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut started = Vec::new();
    let mut observer = |event| {
        if let contract::Event::LogStarted(log) = event {
            started.push(log.discovery_index);
            if log.discovery_index == 1 {
                observer_cancellation.cancel();
            }
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("admitted cancellation should produce a terminal result");

    assert_eq!(started, vec![0, 1]);
    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert_eq!(result.succeeded, 2);
    assert_eq!(result.cancelled, 2);
    assert_eq!(
        result
            .logs
            .iter()
            .map(|log| log.disposition)
            .collect::<Vec<_>>(),
        vec![
            contract::LogDisposition::Succeeded,
            contract::LogDisposition::Succeeded,
            contract::LogDisposition::CancelledBeforeStart,
            contract::LogDisposition::CancelledBeforeStart,
        ]
    );
    assert!(
        logs[..2]
            .iter()
            .all(|log| crate::report::autoscan_report_path(log).is_file())
    );
    assert!(
        logs[2..]
            .iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
}

#[test]
fn observer_can_request_cancellation_before_discovered_logs_are_admitted() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let first = write_fixture_log(&temp, "crash-cancel-first.log");
    let second = write_fixture_log(&temp, "crash-cancel-second.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![first, second],
        },
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let started = Arc::new(AtomicBool::new(false));
    let observer_started = Arc::clone(&started);
    let mut observer = move |event| {
        if matches!(event, contract::Event::EffectiveConcurrencySelected { .. }) {
            observer_cancellation.cancel();
        }
        if matches!(event, contract::Event::LogStarted(_)) {
            observer_started.store(true, Ordering::SeqCst);
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("observer-requested cancellation should be a terminal result");

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert_eq!(result.cancelled, 2);
    assert!(
        result
            .logs
            .iter()
            .all(|log| { log.disposition == contract::LogDisposition::CancelledBeforeStart })
    );
    assert!(!started.load(Ordering::SeqCst));
}

/// Verifies live events retain completion order while terminal results retain discovery order.
#[test]
fn terminal_outcomes_remain_in_discovery_order_when_completion_is_out_of_order() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let first = write_fixture_log(&temp, "crash-slow-first.log");
    let second = write_fixture_log(&temp, "crash-fast-second.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(2);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![first.clone(), second.clone()],
        },
    );
    let hooks = ScanRunTestHooks::default().with_analysis_delay(0, Duration::from_millis(100));
    let mut finished = Vec::new();
    let mut observer = |event| {
        if let contract::Event::LogFinished { log, .. } = event {
            finished.push(log.discovery_index);
        }
    };

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            hooks,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("both admitted logs should complete");

    assert_eq!(finished, vec![1, 0]);
    assert_eq!(
        result
            .logs
            .iter()
            .map(|log| (log.discovery_index, log.crash_log.clone()))
            .collect::<Vec<_>>(),
        vec![(0, first), (1, second)]
    );
}

/// Verifies one admitted analysis failure does not suppress another admitted log's report.
#[test]
fn admitted_analysis_failure_does_not_abort_other_admitted_log() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let failed = write_fixture_log(&temp, "crash-failed-analysis.log");
    let succeeded = write_fixture_log(&temp, "crash-successful-analysis.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(2);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![failed.clone(), succeeded.clone()],
        },
    );
    let hooks = ScanRunTestHooks::default().with_analysis_failure(0, "injected analysis failure");

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            hooks,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("a per-log analysis failure should not abort other admitted work");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!((result.total, result.succeeded, result.failed), (2, 1, 1));
    assert_eq!(result.cancelled, 0);

    let failed_result = &result.logs[0];
    assert_eq!(failed_result.crash_log, failed);
    assert_eq!(failed_result.disposition, contract::LogDisposition::Failed);
    assert!(failed_result.autoscan_report.is_none());
    assert!(!crate::report::autoscan_report_path(&failed_result.crash_log).exists());
    assert_eq!(
        failed_result
            .failures
            .iter()
            .map(|failure| (failure.stage, failure.message.as_str()))
            .collect::<Vec<_>>(),
        vec![(
            contract::LogFailureStage::Analysis,
            "injected analysis failure"
        )]
    );

    let succeeded_result = &result.logs[1];
    assert_eq!(succeeded_result.crash_log, succeeded);
    assert_eq!(
        succeeded_result.disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(succeeded_result.failures.is_empty());
    let report = succeeded_result
        .autoscan_report
        .as_ref()
        .expect("the other admitted log should persist its Autoscan Report");
    assert!(report.is_file());
}

/// Verifies cancellation cannot publish Finished before Standard durable finalization resolves.
#[test]
fn admitted_standard_log_finishes_report_failure_and_movement_after_cancellation() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let _log = write_fixture_log_at(
        &root.join("Crash Logs"),
        "crash-cancelled-during-finalization.log",
    );
    let unsolved = root.join("Unsolved Logs");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::MoveToCustom(unsolved.clone()),
    );
    let cancellation = contract::Cancellation::new();
    let observer_cancellation = cancellation.clone();
    let mut finished_saw_durable_state = false;
    let mut observer = |event| match event {
        contract::Event::DiscoveryCompleted(discovery) => {
            let accepted = discovery
                .accepted_logs
                .first()
                .expect("fixture should be discovered");
            std::fs::create_dir(crate::report::autoscan_report_path(accepted))
                .expect("a directory should force report persistence failure");
        }
        contract::Event::LogStarted(_) => observer_cancellation.cancel(),
        contract::Event::LogFinished {
            log: finished_log,
            disposition,
        } => {
            assert_eq!(disposition, contract::LogDisposition::Failed);
            let moved_log = unsolved.join(
                finished_log
                    .crash_log
                    .file_name()
                    .expect("discovered log should have a file name"),
            );
            finished_saw_durable_state = !finished_log.crash_log.exists() && moved_log.is_file();
        }
        _ => {}
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("admitted cancellation should resolve as terminal result data");

    assert!(finished_saw_durable_state);
    assert_eq!(result.logs.len(), 1);
    assert!(result.logs[0].moved_to_unsolved_logs);
    assert_eq!(
        result.logs[0]
            .failures
            .iter()
            .map(|failure| failure.stage)
            .collect::<Vec<_>>(),
        vec![contract::LogFailureStage::ReportWrite]
    );
}

/// Verifies a partial artifact move remains structured instead of being erased by a later failure.
#[test]
fn partial_unsolved_logs_movement_retains_moved_state_and_failure() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let _log = write_fixture_log_at(&root.join("Crash Logs"), "crash-partial-movement.log");
    let unsolved = root.join("Unsolved Logs");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: None,
        },
        StandardUnsolvedLogsIntent::MoveToCustom(unsolved.clone()),
    );
    let hooks = ScanRunTestHooks::default()
        .with_analysis_failure(0, "injected analysis failure")
        .with_movement_failure_after(1, "injected report movement failure");
    let mut observer = |event| {
        if let contract::Event::DiscoveryCompleted(discovery) = event {
            let accepted = discovery
                .accepted_logs
                .first()
                .expect("fixture should be discovered");
            std::fs::write(
                crate::report::autoscan_report_path(accepted),
                "existing report",
            )
            .expect("report fixture should be written");
        }
    };

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            hooks,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("per-log failures should not become a run-wide error");

    assert_eq!(result.logs[0].disposition, contract::LogDisposition::Failed);
    assert!(result.logs[0].moved_to_unsolved_logs);
    let moved_log = unsolved.join(
        result.logs[0]
            .crash_log
            .file_name()
            .expect("discovered log should have a file name"),
    );
    let report = crate::report::autoscan_report_path(&result.logs[0].crash_log);
    assert!(moved_log.is_file());
    assert!(report.is_file());
    assert_eq!(
        result.logs[0]
            .failures
            .iter()
            .map(|failure| (failure.stage, failure.message.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (
                contract::LogFailureStage::Analysis,
                "injected analysis failure"
            ),
            (
                contract::LogFailureStage::UnsolvedLogsFinalization,
                "injected report movement failure"
            ),
        ]
    );
}

/// Verifies the final Targeted request cannot relocate a log even when finalization fails.
#[test]
fn targeted_report_failure_cannot_trigger_unsolved_logs_movement() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let log = write_fixture_log(&temp, "crash-targeted-no-movement.log");
    std::fs::create_dir(crate::report::autoscan_report_path(&log))
        .expect("a directory should force report persistence failure");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![log.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("report failure should remain per-log result data");

    assert!(log.is_file());
    assert!(!result.logs[0].moved_to_unsolved_logs);
    assert_eq!(
        result.logs[0]
            .failures
            .iter()
            .map(|failure| failure.stage)
            .collect::<Vec<_>>(),
        vec![contract::LogFailureStage::ReportWrite]
    );
}

/// Verifies Standard collision handling preserves the existing artifact and picks a suffix.
#[test]
fn standard_unsolved_logs_collision_preserves_existing_destination() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let _log = write_fixture_log_at(&root.join("Crash Logs"), "crash-collision.log");
    let unsolved = root.join("Unsolved Logs");
    std::fs::create_dir_all(&unsolved).expect("destination should be created");
    let existing = unsolved.join("crash-collision.log");
    std::fs::write(&existing, "existing").expect("existing destination should be written");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::MoveToCustom(unsolved.clone()),
    );
    let mut observer = |event| {
        if let contract::Event::DiscoveryCompleted(discovery) = event {
            let accepted = discovery
                .accepted_logs
                .first()
                .expect("fixture should be discovered");
            std::fs::create_dir(crate::report::autoscan_report_path(accepted))
                .expect("a directory should force report persistence failure");
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("collision should be an ordinary per-log finalization outcome");

    assert!(result.logs[0].moved_to_unsolved_logs);
    assert_eq!(
        std::fs::read_to_string(&existing).expect("existing destination should remain readable"),
        "existing"
    );
    assert!(unsolved.join("crash-collision-1.log").is_file());
}

/// Builds a Standard request over `root` with Simplify Logs on and an isolated Documents root.
fn simplify_logs_standard_request(
    root: &std::path::Path,
    custom_scan_directory: Option<PathBuf>,
) -> contract::Request {
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.options = contract::Options::new(false, true);
    configuration.max_concurrent = Some(1);
    contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    )
}

/// Runs `request` to its terminal result with no observer.
fn run_to_completion(request: contract::Request) -> contract::RunResult {
    get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("the run should reach a terminal result")
}

/// Verifies Simplify Logs writes a `-simple` copy beside `Crash Logs/`, never rewrites the
/// Crash Log, and that the next Standard run does not rediscover the copy (audit S7).
#[test]
fn standard_simplify_logs_writes_a_simple_copy_and_leaves_the_crash_log_unchanged() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    // The minimal YAML tree removes lines containing `(void*)`.
    // Anchored on the line text alone: the fixture's line endings follow the checkout.
    let contents = FIXTURE_LOG_SMALL.replacen(
        "    [0] Fallout4.exe+0733512",
        "    [0] Fallout4.exe+0733512\n    [1] (void*) 0x0000000000000000",
        1,
    );
    assert!(
        contents.contains("(void*)"),
        "fixture should gain a removable line"
    );
    let crash_logs = root.join("Crash Logs");
    std::fs::create_dir_all(&crash_logs).expect("Crash Logs should be created");
    let crash_log = crash_logs.join("crash-simplify.log");
    std::fs::write(&crash_log, &contents).expect("Crash Log fixture should be written");

    let first = run_to_completion(simplify_logs_standard_request(root, None));

    assert_eq!(first.total, 1);
    assert_eq!(
        first.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    let copy = root
        .join("Simplified Logs")
        .join("crash-simplify-simple.log");
    let copy_text = std::fs::read_to_string(&copy).expect("the simplified copy should exist");
    assert!(!copy_text.contains("(void*)"));
    assert!(copy_text.contains("PLUGINS:"));
    assert_eq!(
        std::fs::read_to_string(&crash_log).expect("Crash Log should stay readable"),
        contents,
        "Simplify Logs must leave the Crash Log untouched"
    );

    let second = run_to_completion(simplify_logs_standard_request(root, None));

    assert_eq!(
        second.total, 1,
        "the copy must not be rediscovered as a new Crash Log"
    );
    assert_eq!(second.logs[0].crash_log, first.logs[0].crash_log);
}

/// Verifies a Custom Scan Folder inside Simplified Logs is skipped, not scanned.
#[test]
fn standard_custom_scan_folder_inside_simplified_logs_is_skipped() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let simplified = root.join("Simplified Logs");
    write_fixture_log_at(&simplified, "crash-earlier-simple.log");

    let result = run_to_completion(simplify_logs_standard_request(
        root,
        Some(simplified.clone()),
    ));

    let discovery = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    assert!(discovery.accepted_logs.is_empty());
    assert!(!discovery.searched_locations.contains(&simplified));
    assert_eq!(result.total, 0);
}

/// Verifies Targeted inputs inside Simplified Logs are rejected with a reason.
#[test]
fn targeted_inputs_inside_simplified_logs_are_rejected() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let copy = write_fixture_log_at(&root.join("Simplified Logs"), "crash-earlier-simple.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![copy.clone()],
        },
    );

    let result = run_to_completion(request);

    let discovery = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    assert!(discovery.accepted_logs.is_empty());
    assert_eq!(discovery.rejected_inputs.len(), 1);
    assert_eq!(discovery.rejected_inputs[0].path, copy);
    assert!(
        discovery.rejected_inputs[0]
            .reason
            .contains("Simplified Logs")
    );
}

/// Verifies a Targeted directory scan containing Simplified Logs skips `-simple` copies
/// while still accepting genuine Crash Logs.
#[test]
fn targeted_directory_scan_skips_simplified_logs_copies() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let real_log = write_fixture_log_at(&root.join("Crash Logs"), "crash-real.log");
    write_fixture_log_at(&root.join("Simplified Logs"), "crash-real-simple.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![root.to_path_buf()],
        },
    );

    let result = run_to_completion(request);

    let discovery = result
        .discovery
        .as_ref()
        .expect("completed discovery must be retained");
    assert_eq!(discovery.accepted_logs, vec![real_log]);
    assert!(discovery.rejected_inputs.is_empty());
    assert_eq!(result.total, 1);
}

/// Verifies a real filesystem failure during Standard discovery reports
/// `InfrastructureErrorStage::Discovery` with the pinned `"File I/O error: "` prefix.
#[test]
fn standard_discovery_filesystem_failure_preserves_file_io_error_prefix() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let blocking_file = root.join("base-is-a-file");
    std::fs::write(&blocking_file, "blocking").expect("blocking fixture file should be written");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: blocking_file.clone(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("DocsRoot")),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );

    let error = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("file base directory must fail at discovery stage");

    assert_eq!(error.stage, contract::InfrastructureErrorStage::Discovery);
    assert_eq!(error.path, Some(blocking_file));
    assert!(
        error.message.starts_with("File I/O error: "),
        "discovery error must preserve the 'File I/O error: ' prefix, got: {}",
        error.message
    );
}

/// Verifies overlapping Standard runs atomically claim distinct collision destinations.
#[test]
fn overlapping_standard_runs_never_clobber_same_name_unsolved_logs() {
    let temp = tempdir().expect("tempdir should succeed");
    let destination = temp.path().join("Unsolved Logs");
    let build_run = |name: &str, contents: &str| {
        let root = temp.path().join(name);
        let data = root.join("CLASSIC Data");
        write_minimal_yaml_tree(&root, &data);
        let log = root.join("Crash Logs").join("crash-concurrent.log");
        std::fs::create_dir_all(log.parent().expect("log should have a parent"))
            .expect("Crash Logs directory should be created");
        std::fs::write(&log, contents).expect("run-unique Crash Log should be written");
        let request = contract::Request::standard(
            contract::Configuration {
                installation_root: root.clone(),
                game: GameId::Fallout4,
                game_version: "auto".to_string(),
                options: contract::Options::new(false, false),
                scan_facts: CrashLogScanFacts::default(),
                max_concurrent: Some(1),
            },
            StandardCrashLogScanSource {
                base_directory: root.clone(),
                custom_scan_directory: None,
                configured_documents_root: Some(root.join("Documents")),
            },
            StandardUnsolvedLogsIntent::MoveToCustom(destination.clone()),
        );
        let hooks = ScanRunTestHooks::default().with_analysis_failure(0, "injected failure");
        (request, hooks)
    };
    let (first_request, first_hooks) = build_run("first", "first run");
    let (second_request, second_hooks) = build_run("second", "second run");

    let (first, second) = get_runtime().block_on(async {
        let first_cancellation = contract::Cancellation::new();
        let second_cancellation = contract::Cancellation::new();
        tokio::join!(
            contract::execute_with_test_hooks(
                first_request,
                &first_cancellation,
                None,
                first_hooks,
                contract::ObserverFailurePolicy::ContinueRun,
            ),
            contract::execute_with_test_hooks(
                second_request,
                &second_cancellation,
                None,
                second_hooks,
                contract::ObserverFailurePolicy::ContinueRun,
            )
        )
    });

    assert!(first.expect("first run should complete").logs[0].moved_to_unsolved_logs);
    assert!(second.expect("second run should complete").logs[0].moved_to_unsolved_logs);
    let mut contents = [
        std::fs::read_to_string(destination.join("crash-concurrent.log"))
            .expect("first destination should exist"),
        std::fs::read_to_string(destination.join("crash-concurrent-1.log"))
            .expect("collision destination should exist"),
    ];
    contents.sort();
    assert_eq!(contents, ["first run", "second run"]);
}

/// Verifies a real destination filesystem error is preserved beside report failure.
#[test]
fn standard_unsolved_logs_filesystem_failure_is_structured() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    let _log = write_fixture_log_at(&root.join("Crash Logs"), "crash-movement-error.log");
    let blocked_destination = root.join("blocked-destination");
    std::fs::write(&blocked_destination, "not a directory")
        .expect("blocking destination file should be written");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::MoveToCustom(blocked_destination),
    );
    let mut observer = |event| {
        if let contract::Event::DiscoveryCompleted(discovery) = event {
            let accepted = discovery
                .accepted_logs
                .first()
                .expect("fixture should be discovered");
            std::fs::create_dir(crate::report::autoscan_report_path(accepted))
                .expect("a directory should force report persistence failure");
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("filesystem failure should remain per-log result data");

    assert!(!result.logs[0].moved_to_unsolved_logs);
    assert_eq!(
        result.logs[0]
            .failures
            .iter()
            .map(|failure| failure.stage)
            .collect::<Vec<_>>(),
        vec![
            contract::LogFailureStage::ReportWrite,
            contract::LogFailureStage::UnsolvedLogsFinalization,
        ]
    );
}

/// The real corpus shape of an Unsolved Crash Log: crashgen wrote its header and stopped.
const HEADER_ONLY_CRASH_LOG: &str = "Fallout 4 v1.10.163\nBuffout 4 v1.31.1 Feb 28 2023 00:32:02\n";

/// Writes one header-only Crash Log into the Standard discovery folder.
fn write_unsolved_log_at(directory: &std::path::Path, filename: &str) -> PathBuf {
    std::fs::create_dir_all(directory).expect("fixture directory should be created");
    let log_path = directory.join(filename);
    std::fs::write(&log_path, HEADER_ONLY_CRASH_LOG).expect("Unsolved fixture should be written");
    log_path
}

/// Builds a Standard request over `root` that moves Unsolved Logs to `destination`.
fn standard_unsolved_request(root: &std::path::Path, destination: PathBuf) -> contract::Request {
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    contract::Request::standard(
        configuration,
        StandardCrashLogScanSource {
            base_directory: root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::MoveToCustom(destination),
    )
}

/// Verifies a log with no stack trace is Unsolved, not Failed: moved, unreported, counted apart.
#[test]
fn standard_log_without_stack_trace_is_unsolved_moved_and_unreported() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let log = write_unsolved_log_at(&root.join("Crash Logs"), "crash-header-only.log");
    let unsolved = root.join("Unsolved Logs");
    let mut finished = Vec::new();
    let mut observer = |event| {
        if let contract::Event::LogFinished { disposition, .. } = event {
            finished.push(disposition);
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            standard_unsolved_request(root, unsolved.clone()),
            &contract::Cancellation::new(),
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("an Unsolved log should be terminal result data");

    assert_eq!(finished, vec![contract::LogDisposition::Unsolved]);
    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!(
        (
            result.total,
            result.succeeded,
            result.failed,
            result.unsolved,
            result.cancelled
        ),
        (1, 0, 0, 1, 0)
    );
    let entry = &result.logs[0];
    assert_eq!(entry.disposition, contract::LogDisposition::Unsolved);
    assert!(entry.failures.is_empty(), "{:?}", entry.failures);
    assert_eq!(
        entry.message.as_deref(),
        Some(super::super::executor::UNSOLVED_NO_STACK_TRACE_MESSAGE)
    );
    assert!(entry.autoscan_report.is_none());
    assert!(entry.moved_to_unsolved_logs);
    assert!(!log.exists());
    assert!(unsolved.join("crash-header-only.log").is_file());
    assert!(!crate::report::autoscan_report_path(&unsolved.join("crash-header-only.log")).exists());
}

/// Verifies a Targeted run reports an Unsolved log but never moves it.
#[test]
fn targeted_log_without_stack_trace_is_unsolved_and_left_in_place() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let log = write_unsolved_log_at(&root.join("Selected"), "crash-header-only.log");
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.max_concurrent = Some(1);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: vec![log.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("an Unsolved log should be terminal result data");

    assert_eq!((result.failed, result.unsolved), (0, 1));
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Unsolved
    );
    assert!(!result.logs[0].moved_to_unsolved_logs);
    assert!(result.logs[0].autoscan_report.is_none());
    assert!(log.is_file());
    assert!(!crate::report::autoscan_report_path(&log).exists());
}

/// Verifies a failed Unsolved Logs move turns an Unsolved log into a structured failure.
#[test]
fn unsolved_log_whose_move_fails_is_failed_with_the_finalization_stage() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let log = write_unsolved_log_at(&root.join("Crash Logs"), "crash-header-only.log");
    let blocked_destination = root.join("blocked-destination");
    std::fs::write(&blocked_destination, "not a directory")
        .expect("blocking destination file should be written");

    let result = get_runtime()
        .block_on(contract::execute(
            standard_unsolved_request(root, blocked_destination),
            &contract::Cancellation::new(),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("a failed move should remain per-log result data");

    assert_eq!((result.failed, result.unsolved), (1, 0));
    let entry = &result.logs[0];
    assert_eq!(entry.disposition, contract::LogDisposition::Failed);
    assert_eq!(
        entry
            .failures
            .iter()
            .map(|failure| failure.stage)
            .collect::<Vec<_>>(),
        vec![contract::LogFailureStage::UnsolvedLogsFinalization]
    );
    assert!(!entry.moved_to_unsolved_logs);
    assert!(log.is_file());
}

/// Verifies every stable infrastructure stage preserves its message and optional path.
#[test]
fn injected_infrastructure_failures_preserve_every_stable_contract_field() {
    let fixtures = shared_failure_fixtures().infrastructure_errors;
    let cases = [
        (
            InfrastructureFault::RequestValidation,
            contract::InfrastructureErrorStage::RequestValidation,
        ),
        (
            InfrastructureFault::Discovery,
            contract::InfrastructureErrorStage::Discovery,
        ),
        (
            InfrastructureFault::Intake,
            contract::InfrastructureErrorStage::Intake,
        ),
        (
            InfrastructureFault::FormIdDatabaseAccess,
            contract::InfrastructureErrorStage::FormIdDatabaseAccess,
        ),
        (
            InfrastructureFault::Initialization,
            contract::InfrastructureErrorStage::Initialization,
        ),
        (
            InfrastructureFault::InternalInvariant,
            contract::InfrastructureErrorStage::InternalInvariant,
        ),
    ];

    assert_eq!(fixtures.len(), cases.len());
    for ((fault, stage), fixture) in cases.into_iter().zip(fixtures) {
        assert_eq!(fixture.stage, stage.as_str());
        let temp = tempdir().expect("tempdir should succeed");
        let root = temp.path();
        let data = root.join("CLASSIC Data");
        write_minimal_yaml_tree(root, &data);
        let log = write_fixture_log(&temp, "crash-shared-infrastructure.log");
        let mut configuration = final_run_configuration();
        configuration.installation_root = root.to_path_buf();
        configuration.max_concurrent = Some(1);
        let request = contract::Request::targeted(
            configuration,
            TargetedCrashLogScanSource {
                inputs: vec![log.clone()],
            },
        );
        let expected_path = fixture.path.as_ref().map(|path| root.join(path));
        if fault == InfrastructureFault::Discovery {
            assert_eq!(expected_path.as_ref(), Some(&log));
        }
        let hooks =
            ScanRunTestHooks::default().with_infrastructure_failure(fault, fixture.raw_message);

        let error = get_runtime()
            .block_on(contract::execute_with_test_hooks(
                request,
                &contract::Cancellation::new(),
                None,
                hooks,
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect_err("injected infrastructure failure should stop the run");

        assert_eq!(error.stage, stage);
        assert_eq!(error.message, fixture.message);
        assert_eq!(error.path, expected_path);
    }
}

// --- Vocabulary naming contract -------------------------------------------
//
// Two kinds of adopter live below. Three enums - the per-log disposition, the
// per-log failure stage, and the run-wide infrastructure error stage - own
// their vocabulary outright, because this crate is where those concepts live;
// for them the base conformance assertion is the whole check.
//
// The other three are contract-stability twins: this crate declares its own
// types so that the types they mirror stay out of the run contract, and those
// types obtain both naming forms by delegating to the enums they mirror. What
// the twin tests protect is that the delegation is real, because a twin that
// quietly restated its strings would reintroduce exactly the divergence axis
// the twin arrangement was supposed to have no room for.

#[test]
/// The per-log disposition satisfies the contract in its own right.
fn log_disposition_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<contract::LogDisposition>();
}

#[test]
/// The per-log failure stage satisfies the contract in its own right.
fn log_failure_stage_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<contract::LogFailureStage>();
}

#[test]
/// The run-wide infrastructure error stage satisfies the contract in its own right.
fn infrastructure_error_stage_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<contract::InfrastructureErrorStage>();
}

#[test]
fn local_ignore_reset_failure_stage_reexports_the_durable_publication_stage() {
    // Re-exported directly under the contract alias rather than mirrored by a
    // second nominal enum, so the workspace has exactly one stage vocabulary.
    assert_eq!(
        std::any::TypeId::of::<contract::LocalIgnoreResetFailureStage>(),
        std::any::TypeId::of::<classic_config_core::LocalIgnoreResetPublicationStage>()
    );
    assert_vocabulary_conformance::<contract::LocalIgnoreResetFailureStage>();
}

#[test]
fn local_ignore_run_state_delegates_to_the_configuration_state() {
    // `recovery_required` is the one variant that owns both forms: a run can
    // pause for a caller decision, and a stored snapshot cannot, so the
    // configuration enum has no counterpart to delegate to. Naming it here is
    // what makes the asymmetry asserted rather than assumed.
    assert_twin_vocabulary_conformance(
        super::super::types::local_ignore_run_state_to_source,
        &["recovery_required"],
    );
}

#[test]
fn installed_yaml_data_run_diagnostic_reexports_the_configuration_types() {
    // Re-exported directly under the contract aliases rather than mirrored by
    // second nominal types, so the workspace has one diagnostic vocabulary.
    assert_eq!(
        std::any::TypeId::of::<contract::InstalledYamlDataRunDiagnosticKind>(),
        std::any::TypeId::of::<classic_config_core::InstalledYamlDataDiagnosticKind>()
    );
    assert_eq!(
        std::any::TypeId::of::<contract::InstalledYamlDataRunDiagnostic>(),
        std::any::TypeId::of::<classic_config_core::InstalledYamlDataDiagnostic>()
    );
    assert_vocabulary_conformance::<contract::InstalledYamlDataRunDiagnosticKind>();
}

#[test]
fn installed_yaml_data_metadata_reexports_the_upstream_types() {
    // Re-exported directly rather than mirrored by shadow presentation DTOs,
    // preserving single-source TypeId identity across crates (ADR-0033).
    assert_eq!(
        std::any::TypeId::of::<contract::InspectedYamlDataFile>(),
        std::any::TypeId::of::<classic_config_core::InspectedYamlDataFile>()
    );
    assert_eq!(
        std::any::TypeId::of::<contract::InstalledYamlDataRole>(),
        std::any::TypeId::of::<classic_config_core::InstalledYamlDataRole>()
    );
    assert_eq!(
        std::any::TypeId::of::<contract::InstalledYamlDataProvenance>(),
        std::any::TypeId::of::<classic_config_core::InstalledYamlDataProvenance>()
    );
    assert_eq!(
        std::any::TypeId::of::<contract::YamlDataContentIdentity>(),
        std::any::TypeId::of::<classic_config_core::YamlDataContentIdentity>()
    );
    assert_eq!(
        std::any::TypeId::of::<contract::SchemaVersion>(),
        std::any::TypeId::of::<classic_shared_core::yaml::SchemaVersion>()
    );
    assert_vocabulary_conformance::<contract::InstalledYamlDataRole>();
    assert_vocabulary_conformance::<contract::InstalledYamlDataProvenance>();
}

#[test]
fn every_twin_variant_is_listed_for_iteration() {
    // Nothing at runtime can observe whether `VARIANTS` is complete - no Rust
    // construct reports how many variants an enum has - so adding a variant
    // must land a contributor on a line that says so. Each count is also the
    // arity every binding's exhaustive projection test iterates.
    assert_eq!(contract::LocalIgnoreRunState::VARIANTS.len(), 5);
    assert_eq!(
        contract::InstalledYamlDataRunDiagnosticKind::VARIANTS.len(),
        10
    );
    assert_eq!(contract::LocalIgnoreResetFailureStage::VARIANTS.len(), 5);
}

#[test]
fn every_self_owned_variant_is_listed_for_iteration() {
    // The same backstop as the twin counts above, for the three enums this
    // crate owns outright. A twin at least fails to compile when its source
    // gains a variant; these three have no source to be told by, so an
    // incomplete `VARIANTS` here would silently narrow every binding's
    // exhaustive projection test into a vacuous pass.
    assert_eq!(contract::LogDisposition::VARIANTS.len(), 4);
    assert_eq!(contract::LogFailureStage::VARIANTS.len(), 3);
    assert_eq!(contract::InfrastructureErrorStage::VARIANTS.len(), 6);
}

#[test]
fn the_two_halves_of_each_near_identity_mapping_are_inverses() {
    // Rust cannot invert a `match`, so the source-to-twin direction used when
    // building run data and the twin-to-source direction the delegation reads
    // are written separately and could disagree. A twin variant delegating to
    // the wrong counterpart would inherit the wrong prose while still looking
    // exhaustive on both sides, so the round trip is checked rather than
    // reviewed.
    for state in contract::LocalIgnoreRunState::VARIANTS.iter().copied() {
        let Some(source) = super::super::types::local_ignore_run_state_to_source(state) else {
            continue;
        };
        assert_eq!(
            super::super::types::local_ignore_run_state_from_source(source),
            state,
            "the two halves of the Local Ignore state mapping disagree"
        );
    }
}

#[test]
/// The Local Ignore recovery decision satisfies the contract in its own right.
fn local_ignore_recovery_decision_satisfies_the_vocabulary_contract() {
    // Deliberately the plain assertion rather than the twin one, even though
    // `LocalIgnoreYamlDataState` spells two of its tokens identically. A shared
    // spelling is not a shared concept: this enum is a caller's choice, that one
    // is a stored file's condition, and their labels are free to diverge - as
    // they do, `Reset To Default` against `reset to default`.
    assert_vocabulary_conformance::<contract::LocalIgnoreRecoveryDecision>();
}

#[test]
fn every_local_ignore_recovery_decision_variant_is_listed_for_iteration() {
    // The same backstop the enums above carry. The glossary calls a third
    // variant out as deliberately absent, so this count is also what a
    // contributor tempted to add an abandonment decision lands on first.
    assert_eq!(contract::LocalIgnoreRecoveryDecision::VARIANTS.len(), 2);
}

#[test]
fn every_local_ignore_recovery_decision_label_stays_distinct_from_its_token() {
    // The per-variant shape of `every_infrastructure_stage_renders_its_display
    // _label`, exhaustive over `VARIANTS` rather than over a literal table.
    //
    // Both forms differ for both variants here, so unlike the config enums there
    // is no legitimate equality to pin - a label equal to its token would mean a
    // frontend offering `reset_to_default` as a menu entry, which is the exact
    // leak this contract exists to prevent. The underscore check is the second
    // half of the same claim: a Display Label never carries token punctuation.
    for decision in contract::LocalIgnoreRecoveryDecision::VARIANTS
        .iter()
        .copied()
    {
        let token = Vocabulary::as_str(decision);
        let label = decision.label();
        assert_ne!(
            label, token,
            "the Display Label for {decision:?} is still its Vocabulary Token"
        );
        assert!(
            !label.contains('_'),
            "Display Label `{label}` looks like a Vocabulary Token"
        );
    }
}

#[test]
fn the_recovery_decision_labels_are_the_glossary_spelling() {
    // The wording decision this contract is the arbiter of, pinned exactly
    // because it is a settled decision rather than free prose. Three frontends
    // spell these three different ways today - `Proceed without Ignore` in the
    // native CLI, `Continue Without Ignore` in the Qt GUI, `Proceed Without
    // Ignore` in the TUI - and the glossary's own `accepting Reset To Default`
    // is what breaks the tie.
    assert_eq!(
        contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore.label(),
        "Proceed Without Ignore"
    );
    assert_eq!(
        contract::LocalIgnoreRecoveryDecision::ResetToDefault.label(),
        "Reset To Default"
    );
}

// --- Observer delivery failure policy ---------------------------------------

/// Builds one targeted run over a minimal installation, optionally with a malformed Local Ignore.
fn delivery_failure_request(
    temp: &tempfile::TempDir,
    log_names: &[&str],
    malformed_local_ignore: bool,
) -> (contract::Request, Vec<PathBuf>) {
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    if malformed_local_ignore {
        std::fs::write(
            data.join("CLASSIC Ignore.yaml"),
            b"CLASSIC_Ignore_Fallout4: [unterminated",
        )
        .expect("malformed Local Ignore fixture should be written");
    }
    let logs = log_names
        .iter()
        .map(|name| write_fixture_log(temp, name))
        .collect::<Vec<_>>();
    let mut configuration = final_run_configuration();
    configuration.installation_root = root.to_path_buf();
    configuration.game_version = "Original".to_string();
    configuration.options = contract::Options::new(false, false);
    configuration.max_concurrent = Some(1);
    let request = contract::Request::targeted(
        configuration,
        TargetedCrashLogScanSource {
            inputs: logs.clone(),
        },
    );
    (request, logs)
}

/// Returns whether `event` is the run-level event a failing test observer refuses.
fn is_discovery_completed(event: &contract::Event) -> bool {
    matches!(event, contract::Event::DiscoveryCompleted(_))
}

/// With the cancel policy, the first failed delivery cancels the run and the result says so.
#[test]
fn a_failed_delivery_under_the_cancel_policy_cancels_the_run_and_is_reported() {
    let temp = tempdir().expect("tempdir should succeed");
    let (request, logs) = delivery_failure_request(&temp, &["crash-delivery-cancel.log"], false);
    let cancellation = contract::Cancellation::new();
    let mut deliveries = 0_usize;
    let mut observer = |event: contract::Event| {
        deliveries += 1;
        if is_discovery_completed(&event) {
            Err(contract::ObserverDeliveryFailure::new(
                "progress view went away",
            ))
        } else {
            Ok(())
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::CancelRun,
        ))
        .expect("a delivery failure should stay expected result data");

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert!(cancellation.is_cancelled());
    assert_eq!(
        result.observer_delivery_failure,
        Some(contract::ObserverDeliveryFailure::new(
            "progress view went away"
        ))
    );
    // Rust stops delivering to an observer once it has failed.
    assert_eq!(deliveries, 1);
    assert!(
        logs.iter()
            .all(|log| !crate::report::autoscan_report_path(log).exists())
    );
}

/// With the continue policy, the run finishes and the result still reports the failure.
#[test]
fn a_failed_delivery_under_the_continue_policy_finishes_the_run_and_is_reported() {
    let temp = tempdir().expect("tempdir should succeed");
    let (request, logs) = delivery_failure_request(&temp, &["crash-delivery-continue.log"], false);
    let cancellation = contract::Cancellation::new();
    let mut deliveries = 0_usize;
    let mut observer = |event: contract::Event| {
        deliveries += 1;
        if is_discovery_completed(&event) {
            Err(contract::ObserverDeliveryFailure::new("console closed"))
        } else {
            Ok(())
        }
    };

    let result = get_runtime()
        .block_on(contract::execute(
            request,
            &cancellation,
            Some(&mut observer),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("a delivery failure should stay expected result data");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert!(!cancellation.is_cancelled());
    assert_eq!(
        result.observer_delivery_failure,
        Some(contract::ObserverDeliveryFailure::new("console closed"))
    );
    assert_eq!(deliveries, 1);
    assert!(
        logs.iter()
            .all(|log| crate::report::autoscan_report_path(log).is_file())
    );
}

/// A run whose observer never fails, or that has none, reports no delivery failure.
#[test]
fn a_run_without_a_failed_delivery_reports_none() {
    let (observed, events) = observer_scenario(Some(Duration::ZERO));
    assert!(!events.is_empty());
    assert_eq!(observed.observer_delivery_failure, None);
    let (unobserved, _) = observer_scenario(None);
    assert_eq!(unobserved.observer_delivery_failure, None);
}

/// A failed delivery before a pending recovery makes Rust abandon it, under either policy.
#[test]
fn a_failed_delivery_before_a_pending_recovery_abandons_it_without_touching_anything() {
    for policy in [
        contract::ObserverFailurePolicy::ContinueRun,
        contract::ObserverFailurePolicy::CancelRun,
    ] {
        let temp = tempdir().expect("tempdir should succeed");
        let (request, logs) =
            delivery_failure_request(&temp, &["crash-delivery-before-recovery.log"], true);
        let before = snapshot_tree(temp.path());
        let cancellation = contract::Cancellation::new();
        let mut observer = |event: contract::Event| {
            if is_discovery_completed(&event) {
                Err(contract::ObserverDeliveryFailure::new("GUI progress lost"))
            } else {
                Ok(())
            }
        };

        let mut result = get_runtime()
            .block_on(contract::execute_with_test_hooks(
                request,
                &cancellation,
                Some(&mut observer),
                ScanRunTestHooks::default().with_yaml_cache_root(temp.path().join("cache")),
                policy,
            ))
            .expect("a delivery failure should stay expected result data");

        assert_cancelled_after_discovery(&result, &logs);
        assert!(result.take_pending_recovery().is_none(), "{policy:?}");
        assert_eq!(
            result.observer_delivery_failure,
            Some(contract::ObserverDeliveryFailure::new("GUI progress lost"))
        );
        // Abandonment is cancellation, so the frontend's own control reports it.
        assert!(cancellation.is_cancelled());
        let mut after = snapshot_tree(temp.path());
        after.retain(|path, _| !path.starts_with(temp.path().join("cache")));
        assert_tree_unchanged(&before, &after);
    }
}

/// Settling takes the same policy: a failed delivery while resuming can cancel the settled run.
#[test]
fn settling_applies_the_observer_failure_policy_and_reports_the_failure() {
    for (policy, expected_status) in [
        (
            contract::ObserverFailurePolicy::CancelRun,
            contract::RunStatus::Cancelled,
        ),
        (
            contract::ObserverFailurePolicy::ContinueRun,
            contract::RunStatus::Completed,
        ),
    ] {
        let (_temp, _logs, _ignore_path, _malformed_ignore, cancellation, _paused, pending) =
            pending_recovery_fixture(&[
                "crash-settle-delivery-a.log",
                "crash-settle-delivery-b.log",
            ]);
        let mut deliveries = 0_usize;
        let mut observer = |_event: contract::Event| {
            deliveries += 1;
            Err(contract::ObserverDeliveryFailure::new("settle view lost"))
        };

        let settled = get_runtime()
            .block_on(pending.settle(
                Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
                Some(&mut observer),
                policy,
            ))
            .expect("a delivery failure while settling should stay expected result data");

        assert_eq!(settled.status, expected_status, "{policy:?}");
        assert_eq!(
            cancellation.is_cancelled(),
            policy == contract::ObserverFailurePolicy::CancelRun
        );
        assert_eq!(
            settled.observer_delivery_failure,
            Some(contract::ObserverDeliveryFailure::new("settle view lost"))
        );
        assert_eq!(deliveries, 1);
    }
}

/// A run that ends in an infrastructure error still reports a delivery failure that preceded it.
#[test]
fn an_infrastructure_error_reports_a_delivery_failure_that_preceded_it() {
    let temp = tempdir().expect("tempdir should succeed");
    let (request, _logs) =
        delivery_failure_request(&temp, &["crash-delivery-infrastructure.log"], false);
    let mut observer = |event: contract::Event| {
        if is_discovery_completed(&event) {
            Err(contract::ObserverDeliveryFailure::new("pipe closed"))
        } else {
            Ok(())
        }
    };

    let error = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            ScanRunTestHooks::default()
                .with_infrastructure_failure(InfrastructureFault::Intake, "intake broke"),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("the injected intake failure should stop the run");

    assert_eq!(error.stage, contract::InfrastructureErrorStage::Intake);
    assert_eq!(
        error.observer_delivery_failure,
        Some(contract::ObserverDeliveryFailure::new("pipe closed"))
    );
}

/// Closures that return nothing remain observers that never fail.
#[test]
fn a_closure_returning_unit_is_an_observer_that_always_delivers() {
    let mut seen = 0_usize;
    let mut observer = |_event: contract::Event| seen += 1;
    let delivered = contract::Observer::on_event(
        &mut observer,
        contract::Event::EffectiveConcurrencySelected {
            effective_concurrency: 1,
        },
    );
    assert_eq!(delivered, Ok(()));
    assert_eq!(seen, 1);
}

/// Relative Unsolved Logs Destinations are rejected at intake through the public
/// Crash Log Scan Run interface for both configured and custom Standard intents.
#[test]
fn relative_unsolved_logs_destination_is_rejected_at_the_scan_run_interface() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let base_for_configured = root.join("standard-configured");
    write_fixture_log_at(&base_for_configured, "crash-relative-configured.log");
    let configured_request = contract::Request::standard(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts {
                formid_database_paths: Vec::new(),
                unsolved_logs_destination: Some(PathBuf::from("relative/unsolved")),
            },
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: base_for_configured,
            custom_scan_directory: None,
            configured_documents_root: None,
        },
        StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
    );

    let configured_error = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            configured_request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("cache-configured")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("relative configured Unsolved Logs Destination should fail intake");
    assert_eq!(
        configured_error.stage,
        contract::InfrastructureErrorStage::Intake
    );
    assert!(
        configured_error
            .message
            .contains("Unsolved Logs Destination must be an absolute path"),
        "unexpected error message: {}",
        configured_error.message
    );

    let base_for_custom = root.join("standard-custom");
    write_fixture_log_at(&base_for_custom, "crash-relative-custom.log");
    let custom_request = contract::Request::standard(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: base_for_custom,
            custom_scan_directory: None,
            configured_documents_root: None,
        },
        StandardUnsolvedLogsIntent::MoveToCustom(PathBuf::from("relative/custom")),
    );

    let custom_error = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            custom_request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("cache-custom")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("relative custom Unsolved Logs Destination should fail intake");
    assert_eq!(
        custom_error.stage,
        contract::InfrastructureErrorStage::Intake
    );
    assert!(
        custom_error
            .message
            .contains("Unsolved Logs Destination must be an absolute path"),
        "unexpected error message: {}",
        custom_error.message
    );
}

#[test]
fn relative_unsolved_logs_destination_fails_intake_before_local_ignore_recovery() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    std::fs::write(data.join("CLASSIC Ignore.yaml"), ":\n  - [unterminated\n")
        .expect("malformed Local Ignore should be written");

    let base_dir = root.join("standard-malformed-ignore");
    write_fixture_log_at(&base_dir, "crash-relative-before-recovery.log");
    let request = contract::Request::standard(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts {
                formid_database_paths: Vec::new(),
                unsolved_logs_destination: Some(PathBuf::from("relative/unsolved")),
            },
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: base_dir,
            custom_scan_directory: None,
            configured_documents_root: None,
        },
        StandardUnsolvedLogsIntent::MoveToConfiguredOrDefault,
    );

    let error = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("cache-recovery-intake")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err(
            "relative destination must fail intake before pausing for Local Ignore recovery",
        );
    assert_eq!(error.stage, contract::InfrastructureErrorStage::Intake);
    assert!(
        error
            .message
            .contains("Unsolved Logs Destination must be an absolute path"),
        "unexpected error message: {}",
        error.message
    );
}

// --- End-to-end analysis behavior through scan_run::contract::execute --------

const BENCH_FIXTURE_LOG_SMALL: &str = include_str!("../../benches/fixtures/crash-0DB9300.log");
const BENCH_FIXTURE_LOG_LARGE: &str =
    include_str!("../../benches/fixtures/crash-2022-06-05-12-58-02.log");
const ADDICTOL_AE_GAME_VERSION_HEADER: &str = "Fallout 4 v1.11.191";
const TEST_PLUGIN_LIMIT_NOTICE: &str = "PLUGIN LIMIT NOTICE FOR TESTS";

fn write_custom_yaml_tree(
    data: &std::path::Path,
    main_extra: &str,
    exclude_log_records_yaml: &str,
    game_extra: &str,
    crashgen_registry_yaml: Option<&str>,
) {
    std::fs::create_dir_all(data.join("databases")).expect("database dir should be created");
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        format!(
            concat!(
                "schema_version: \"2.0\"\n",
                "CLASSIC_Info:\n",
                "  version: \"v9.1.0\"\n",
                "  version_date: \"2026-06-30\"\n",
                "  default_ignorefile: |\n",
                "    CLASSIC_Ignore_Fallout4: []\n",
                "CLASSIC_Interface:\n",
                "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
                "{main_extra}",
                "catch_log_records:\n",
                "  - TESObjectREFR\n",
                "exclude_log_records:\n",
                "{exclude_log_records_yaml}",
            ),
            main_extra = main_extra,
            exclude_log_records_yaml = exclude_log_records_yaml,
        ),
    )
    .expect("main YAML should be written");
    let registry_section = crashgen_registry_yaml.unwrap_or(concat!(
        "Crashgen_Registry:\n",
        "  default:\n",
        "    display_section: \"\"\n",
        "    ignore_keys: []\n",
        "    checks: []\n",
    ));
    std::fs::write(
        data.join("databases").join("CLASSIC Fallout4.yaml"),
        format!(
            concat!(
                "schema_version: \"1.0\"\n",
                "Game_Info:\n",
                "  XSE_Acronym: \"F4SE\"\n",
                "  GameVersion: \"1.10.163\"\n",
                "  CRASHGEN_LatestVer: \"1.28.6\"\n",
                "  CRASHGEN_LogName: \"Buffout 4\"\n",
                "  Main_Root_Name: \"Fallout4\"\n",
                "Crashlog_Plugins_Exclude: []\n",
                "Crashlog_Records_Exclude: []\n",
                "{game_extra}",
                "{registry_section}",
            ),
            game_extra = game_extra,
            registry_section = registry_section,
        ),
    )
    .expect("game YAML should be written");
    std::fs::write(
        data.join("CLASSIC Ignore.yaml"),
        "CLASSIC_Ignore_Fallout4: []\n",
    )
    .expect("ignore YAML should be written");
}

fn run_single_targeted_log(
    root: &std::path::Path,
    filename: &str,
    contents: &str,
    options: contract::Options,
) -> (contract::RunResult, Option<String>) {
    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected directory should be created");
    let log_path = log_dir.join(filename);
    std::fs::write(&log_path, contents).expect("fixture crash log should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options,
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("targeted scan run should reach a terminal result");
    let report = result
        .logs
        .first()
        .and_then(|entry| entry.autoscan_report.as_ref())
        .map(|path| std::fs::read_to_string(path).expect("autoscan report should be readable"));
    (result, report)
}

fn addictol_version_newer_than_ae_registry_floor() -> String {
    let version_info = classic_version_registry_core::VersionRegistry::embedded()
        .match_executable(
            classic_shared_core::GameId::Fallout4,
            Some(&classic_version_registry_core::GameVersion::new(
                1, 11, 191, 0,
            )),
            None,
        )
        .expect("Fallout 4 AE registry entry should exist")
        .version_info;
    let floor = version_info
        .crashgen_versions
        .iter()
        .filter(|config| config.name.eq_ignore_ascii_case("Addictol"))
        .filter(|config| !config.exact_match)
        .filter_map(|config| classic_version_registry_core::CrashgenVersion::parse(&config.version))
        .min()
        .expect("Addictol should have an AE registry floor");

    format!("{}.{}.{}", floor.major, floor.minor, floor.patch + 1)
}

fn structured_mods_solu_log(plugins: &[(&str, &str)]) -> String {
    let mut lines = vec![
        "Fallout 4 v1.11.191".to_string(),
        "Buffout 4 v1.28.6".to_string(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000"
            .to_string(),
        String::new(),
        "PROBABLE CALL STACK:".to_string(),
        "stack frame".to_string(),
        "MODULES:".to_string(),
        "kernel32.dll v10.0.0".to_string(),
        "F4SE PLUGINS:".to_string(),
        "buffout4.dll v1.28.6".to_string(),
        "PLUGINS:".to_string(),
    ];

    lines.extend(
        plugins
            .iter()
            .map(|(plugin_id, plugin_name)| format!("[{plugin_id}] {plugin_name}")),
    );

    lines.extend([
        "REGISTERS:".to_string(),
        "RAX 0x0".to_string(),
        "STACK:".to_string(),
        "stack dump line".to_string(),
    ]);

    lines.join("\n")
}

fn crash_log_text(
    game: &str,
    crashgen: &str,
    stack_frame: Option<&str>,
    plugins: &[&str],
) -> String {
    let mut text = format!(
        "{game}\n{crashgen}\n\nUnhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x7FF6EF4C3512 Fallout4.exe+0733512\n\n"
    );
    if let Some(frame) = stack_frame {
        text.push_str(&format!("PROBABLE CALL STACK:\n    {frame}\n\n"));
    }
    text.push_str("MODULES:\n    Fallout4.exe v1.10.163.0\n\nPLUGINS:\n");
    for plugin in plugins {
        text.push_str(&format!("    {plugin}\n"));
    }
    text
}

#[test]
fn targeted_run_accepts_addictol_versions_newer_than_registry_floor() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let addictol_version = addictol_version_newer_than_ae_registry_floor();
    let addictol_header = format!("Addictol v{addictol_version} Feb 16 2026 08:02:06");
    let addictol_module = format!("addictol.dll v{addictol_version}");

    let log_contents = [
        ADDICTOL_AE_GAME_VERSION_HEADER,
        addictol_header.as_str(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        addictol_module.as_str(),
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-addictol-newer-than-floor.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("✅ *You have a valid version of Addictol!*"));
    assert!(!report_text.contains("OUTDATED"));
}

#[test]
fn targeted_run_marks_og_legacy_buffout_1286_valid() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let log_contents = [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-buffout-og-legacy-valid.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("✅ *You have a valid version of Buffout 4!*"));
}

#[test]
fn targeted_run_marks_og_midrange_buffout_outdated() {
    for version in ["1.30.0", "1.37.0"] {
        let temp = tempdir().expect("tempdir should succeed");
        let root = temp.path();
        write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

        let log_contents = [
            "Fallout 4 v1.10.163",
            &format!("Buffout 4 v{version}"),
            "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
            "",
            "[Compatibility]",
            "Achievements: true",
            "SYSTEM SPECS:",
            "GPU #1: NVIDIA GeForce RTX 4090",
            "PROBABLE CALL STACK:",
            "stack frame",
            "MODULES:",
            "kernel32.dll v10.0.0",
            "F4SE PLUGINS:",
            &format!("buffout4.dll v{version}"),
            "PLUGINS:",
            "[00] Fallout4.esm",
            "REGISTERS:",
            "RAX 0x0",
            "STACK:",
            "stack dump line",
        ]
        .join("\n");

        let (result, report) = run_single_targeted_log(
            root,
            &format!("crash-buffout-og-outdated-{version}.log"),
            &log_contents,
            contract::Options::default(),
        );
        let report_text = report.expect("successful log should write an Autoscan Report");

        assert_eq!(
            result.logs[0].disposition,
            contract::LogDisposition::Succeeded,
            "Buffout {version} should still process"
        );
        assert!(
            report_text.contains("***❌ WARNING: YOUR Buffout 4 IS OUTDATED!"),
            "Buffout {version} on OG should be outdated"
        );
    }
}

#[test]
fn targeted_run_does_not_validate_old_buffout_against_addictol_floor() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let log_contents = [
        "Fallout 4 v1.10.984",
        "Buffout 4 v1.30.0",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.30.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-buffout-older-than-own-floor.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("***❌ WARNING: YOUR Buffout 4 IS OUTDATED!"));
}

#[test]
fn targeted_run_promotes_placement_compatibility_notice_into_error_information() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        "",
        Some(concat!(
            "Crashgen_Registry:\n",
            "  Buffout 4:\n",
            "    display_section: \"[Compatibility]\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
            "  Addictol:\n",
            "    display_section: \"[Patches]\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
            "    settings_rules_version: 1\n",
            "    settings_rules:\n",
            "      preflight:\n",
            "        - id: buffout_addictol_incompatible\n",
            "          when:\n",
            "            all:\n",
            "              - plugin_any: [\"addictol.dll\"]\n",
            "              - plugin_any: [\"buffout4.dll\"]\n",
            "          action:\n",
            "            kind: notice_and_skip_remaining\n",
            "            bucket: error_information\n",
            "            severity: warning\n",
            "            message: \"{crashgen_name} and Buffout 4 are incompatible, remove one to avoid crashes.\"\n",
            "      checks: []\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        )),
    );
    let addictol_version = addictol_version_newer_than_ae_registry_floor();
    let addictol_header = format!("Addictol v{addictol_version} Feb 16 2026 08:02:06");
    let addictol_module = format!("addictol.dll v{addictol_version}");

    let log_contents = [
        ADDICTOL_AE_GAME_VERSION_HEADER,
        addictol_header.as_str(),
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Patches]",
        "bThreads: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        addictol_module.as_str(),
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-placement-addictol.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    let status_line = "✅ *You have a valid version of Addictol!*";
    let compatibility_notice =
        "**# ⚠️ NOTICE : Addictol and Buffout 4 are incompatible, remove one to avoid crashes. #**";
    let suspect_header = "### Checking for Known Crash Messages, Errors and Suspects";

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("### Error Information"));
    assert!(report_text.contains(status_line));
    assert!(report_text.contains(compatibility_notice));
    assert!(!report_text.contains("### Checking for Settings-related Issues"));

    let status_index = report_text.find(status_line).unwrap();
    let notice_index = report_text.find(compatibility_notice).unwrap();
    let suspect_index = report_text.find(suspect_header).unwrap();
    assert!(status_index < notice_index);
    assert!(notice_index < suspect_index);
}

#[test]
fn targeted_run_skips_fake_bot_compatible_buffout_version_and_settings_checks() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.1.0",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "MemoryManager: true",
        "ArchiveLimit: false",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "fake-buffout.dll v1.0.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-fake-bot-compatible.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("Bot Compatible Mode"));
    assert!(
        report_text.contains("Version and Settings checks are disabled"),
        "report should explain why checks were skipped"
    );
    assert!(
        !report_text.contains("OUTDATED"),
        "fake bot-compatible logs should not emit outdated-version warnings"
    );
    assert!(
        !report_text.contains("### Checking for Settings-related Issues"),
        "fake bot-compatible logs should skip settings validation"
    );
}

#[test]
fn targeted_run_skips_checks_when_buffout_header_lacks_buffout_module() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "[Compatibility]",
        "Achievements: true",
        "MemoryManager: true",
        "SYSTEM SPECS:",
        "GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "addictol.dll v1.1.0",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-fake-bot-compatible-missing-buffout-module.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(
        report_text.contains("Bot Compatible Mode"),
        "logs claiming Buffout 4 without buffout4.dll should be treated as bot-compatible"
    );
    assert!(
        !report_text.contains("### Checking for Settings-related Issues"),
        "missing buffout4.dll should suppress settings validation for fake Buffout logs"
    );
}

#[test]
fn targeted_run_does_not_treat_missing_plugin_list_alone_as_unsolved() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let (result, report) = run_single_targeted_log(
        root,
        "crash-no-plugins.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &[],
        ),
        contract::Options::default(),
    );
    let report_text = report.expect("intact log without plugins should still write a report");

    assert_eq!(result.unsolved, 0);
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(!report_text.is_empty());
}

#[test]
fn simplify_logs_rules_cannot_make_an_intact_log_unsolved() {
    // A removal rule matching every stack frame empties the filtered call stack; the log
    // on disk still has its trace, so it must be analyzed, not treated as Unsolved.
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - 'Fallout4.exe+'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-simplified-stack.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm"],
        ),
        contract::Options::new(false, true),
    );

    assert_eq!(result.unsolved, 0, "{:?}", result.logs[0].message);
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded,
        "{:?}",
        result.logs[0].message
    );
    assert!(report.is_some());
}

#[test]
fn standard_simplify_logs_writes_simplified_copy_only_when_enabled() {
    assert!(
        BENCH_FIXTURE_LOG_SMALL.contains("(void*)"),
        "the fixture must contain a line Simplify Logs removes"
    );

    let temp_disabled = tempdir().expect("tempdir should succeed");
    let disabled_root = temp_disabled.path();
    write_minimal_yaml_tree(disabled_root, &disabled_root.join("CLASSIC Data"));
    let disabled_log = disabled_root.join("Crash Logs").join("crash-simplify.log");
    std::fs::create_dir_all(disabled_log.parent().unwrap()).expect("Crash Logs should be created");
    std::fs::write(&disabled_log, BENCH_FIXTURE_LOG_SMALL).expect("fixture should be written");

    let disabled_request = contract::Request::standard(
        contract::Configuration {
            installation_root: disabled_root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: disabled_root.to_path_buf(),
            custom_scan_directory: None,
            configured_documents_root: Some(disabled_root.join("Documents")),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );
    let disabled_result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            disabled_request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(disabled_root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("run with Simplify Logs off should complete");

    assert_eq!(
        disabled_result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(
        !disabled_root
            .join("Simplified Logs")
            .join("crash-simplify-simple.log")
            .exists(),
        "Simplify Logs off must not write a simplified copy"
    );
    assert_eq!(
        std::fs::read_to_string(&disabled_log).expect("fixture should stay readable"),
        BENCH_FIXTURE_LOG_SMALL,
        "analysis must never rewrite the Crash Log"
    );

    let temp_enabled = tempdir().expect("tempdir should succeed");
    let enabled_root = temp_enabled.path();
    write_minimal_yaml_tree(enabled_root, &enabled_root.join("CLASSIC Data"));
    let enabled_log = enabled_root.join("Crash Logs").join("crash-simplify.log");
    std::fs::create_dir_all(enabled_log.parent().unwrap()).expect("Crash Logs should be created");
    std::fs::write(&enabled_log, BENCH_FIXTURE_LOG_SMALL).expect("fixture should be written");

    let enabled_result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            simplify_logs_standard_request(enabled_root, None),
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(enabled_root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("run with Simplify Logs on should complete");

    assert_eq!(
        enabled_result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    let copy_text = std::fs::read_to_string(
        enabled_root
            .join("Simplified Logs")
            .join("crash-simplify-simple.log"),
    )
    .expect("Simplify Logs on should write the reformatted copy");
    assert!(!copy_text.is_empty());
    assert!(copy_text.lines().all(|line| !line.contains("(void*)")));
    assert_eq!(
        std::fs::read_to_string(&enabled_log).expect("fixture should stay readable"),
        BENCH_FIXTURE_LOG_SMALL,
        "analysis must never rewrite the Crash Log"
    );
}

#[test]
fn targeted_run_plugin_limit_notice_leads_the_plugin_section_for_an_og_log() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-plugin-limit.log",
        &crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &[
                "[00] Fallout4.esm",
                "[FE] FullPlugin.esp",
                "[FF] LastPlugin.esp",
            ],
        ),
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    let section = report
        .find("Checking for Plugin-related Errors")
        .expect("plugin section should be rendered");
    let notice = report
        .find(TEST_PLUGIN_LIMIT_NOTICE)
        .expect("plugin-limit notice should be rendered");
    assert!(
        notice > section,
        "notice should sit inside the plugin section"
    );
    assert_eq!(report.matches(TEST_PLUGIN_LIMIT_NOTICE).count(), 1);
}

#[test]
fn targeted_run_plugin_limit_uses_the_logs_own_versions_not_the_configured_game() {
    // The installation YAML is configured for OG, where [FF] means the limit was hit. This log
    // was written by NG with a pre-1.37 Buffout, whose [FF] does not, so no notice.
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-ng-ff.log",
        &crash_log_text(
            "Fallout 4 v1.10.984",
            "Buffout 4 v1.36.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] LastPlugin.esp"],
        ),
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(!report.contains(TEST_PLUGIN_LIMIT_NOTICE));
}

#[test]
fn targeted_run_plugin_limit_notice_renders_for_a_vr_log() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-vr-ff.log",
        &crash_log_text(
            "Fallout 4 VR v1.2.72",
            "Buffout 4 v1.36.0",
            Some("[0] Fallout4VR.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] PluginLimit.esp"],
        ),
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report.contains(TEST_PLUGIN_LIMIT_NOTICE));
}

#[test]
fn targeted_run_plugin_limit_notice_renders_for_a_vr_log_under_fallout4vr_game_id() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected directory should be created");
    let log_path = log_dir.join("crash-fallout4vr-ff.log");
    std::fs::write(
        &log_path,
        crash_log_text(
            "Fallout 4 VR v1.2.72",
            "Buffout 4 v1.38.1",
            Some("[0] Fallout4VR.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] PluginLimit.esp"],
        ),
    )
    .expect("fixture crash log should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4VR,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("Fallout4VR targeted scan run should succeed");
    let report = std::fs::read_to_string(
        result.logs[0]
            .autoscan_report
            .as_ref()
            .expect("successful log should write an Autoscan Report"),
    )
    .expect("autoscan report should be readable");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report.contains(TEST_PLUGIN_LIMIT_NOTICE));
}

#[test]
fn targeted_run_plugin_limit_notice_does_not_trigger_for_ng_with_crashgen_137_or_newer() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-ng-137-ff.log",
        &crash_log_text(
            "Fallout 4 v1.10.984",
            "Buffout 4 v1.37.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] LastPlugin.esp"],
        ),
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(!report.contains(TEST_PLUGIN_LIMIT_NOTICE));
}

#[test]
fn targeted_run_plugin_limit_notice_renders_for_an_ae_log() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        &format!("Mods_Warn:\n  Mods_Plugin_Limit: \"{TEST_PLUGIN_LIMIT_NOTICE}\"\n"),
        "  - '(void*)'\n",
        "",
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-ae-ff.log",
        &crash_log_text(
            "Fallout 4 v1.11.191",
            "Buffout 4 v1.36.0",
            Some("[0] Fallout4.exe+0733512"),
            &["[00] Fallout4.esm", "[FF] PluginLimit.esp"],
        ),
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report.contains(TEST_PLUGIN_LIMIT_NOTICE));
}

#[test]
fn targeted_run_fallout4vr_matches_fo4_vr_crashgen_version_rules() {
    for (buffout_version, expect_valid) in [("1.38.1", true), ("1.28.6", false)] {
        let temp = tempdir().expect("tempdir should succeed");
        let root = temp.path();
        write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

        let log_dir = root.join("Selected");
        std::fs::create_dir_all(&log_dir).expect("selected directory should be created");
        let log_path = log_dir.join(format!("crash-vr-version-{buffout_version}.log"));
        let log_contents = [
            "Fallout 4 VR v1.2.72",
            &format!("Buffout 4 v{buffout_version}"),
            "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4VR.exe+0000000",
            "",
            "[Compatibility]",
            "Achievements: true",
            "SYSTEM SPECS:",
            "GPU #1: NVIDIA GeForce RTX 4090",
            "PROBABLE CALL STACK:",
            "    [0] Fallout4VR.exe+0733512",
            "MODULES:",
            "    Fallout4VR.exe v1.2.72.0",
            "F4SE PLUGINS:",
            &format!("    buffout4.dll v{buffout_version}"),
            "PLUGINS:",
            "    [00] Fallout4.esm",
        ]
        .join("\n");
        std::fs::write(&log_path, log_contents).expect("fixture crash log should be written");

        let request = contract::Request::targeted(
            contract::Configuration {
                installation_root: root.to_path_buf(),
                game: GameId::Fallout4VR,
                game_version: "auto".to_string(),
                options: contract::Options::default(),
                scan_facts: CrashLogScanFacts::default(),
                max_concurrent: Some(1),
            },
            TargetedCrashLogScanSource {
                inputs: vec![log_path],
            },
        );

        let result = get_runtime()
            .block_on(contract::execute_with_test_hooks(
                request,
                &contract::Cancellation::new(),
                None,
                ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("Fallout4VR targeted scan run should succeed");
        let report = std::fs::read_to_string(
            result.logs[0]
                .autoscan_report
                .as_ref()
                .expect("successful log should write an Autoscan Report"),
        )
        .expect("autoscan report should be readable");

        assert_eq!(
            result.logs[0].disposition,
            contract::LogDisposition::Succeeded
        );
        if expect_valid {
            assert!(
                report.contains("✅ *You have a valid version of Buffout 4!*"),
                "Buffout {buffout_version} on Fallout4VR should be valid:\n{report}"
            );
        } else {
            assert!(
                report.contains("***❌ WARNING: YOUR Buffout 4 IS OUTDATED!"),
                "Buffout {buffout_version} on Fallout4VR should be outdated:\n{report}"
            );
        }
    }
}

#[test]
fn targeted_run_uppercase_nvidia_gpu_activates_gpu_gated_mod_guidance() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        concat!(
            "Mods_CORE:\n",
            "  - detect: WeaponDebrisCrashFix\n",
            "    name: Weapon Debris Crash Fix\n",
            "    description: |\n",
            "      Recommended for Nvidia GPUs.\n",
            "    gpu: nvidia\n",
        ),
        None,
    );

    let log_contents = [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.38.1",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "SYSTEM SPECS:",
        "    GPU #1: NVIDIA GeForce RTX 4090",
        "PROBABLE CALL STACK:",
        "    [0] Fallout4.exe+0733512",
        "MODULES:",
        "    Fallout4.exe v1.10.163.0",
        "F4SE PLUGINS:",
        "    buffout4.dll v1.38.1",
        "PLUGINS:",
        "    [00] Fallout4.esm",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-uppercase-nvidia.log",
        &log_contents,
        contract::Options::default(),
    );
    let report = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(
        report.contains("Weapon Debris Crash Fix"),
        "uppercase NVIDIA GPU #1 line should trigger Nvidia-gated Mod Guidance:\n{report}"
    );
    assert!(report.contains("Recommended for Nvidia GPUs."));
}

#[test]
fn targeted_run_reports_monotonic_progress_phases_for_fixture() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let log_path = root.join("Selected").join("crash-progress-fixture.log");
    std::fs::create_dir_all(log_path.parent().unwrap()).expect("selected dir should be created");
    std::fs::write(&log_path, BENCH_FIXTURE_LOG_SMALL).expect("fixture should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );
    let mut phases = Vec::new();
    let mut observer = |event| {
        if let contract::Event::LogPhase { phase, .. } = event {
            phases.push(phase);
        }
    };

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("fixture run should succeed");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert_eq!(
        phases,
        vec![
            contract::ScanProgressPhase::Setup,
            contract::ScanProgressPhase::Parse,
            contract::ScanProgressPhase::Analyze,
            contract::ScanProgressPhase::Finalize,
        ]
    );
}

#[test]
fn targeted_run_missing_log_after_discovery_fails_after_setup_phase() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));
    let log_path = root.join("Selected").join("crash-vanishing-fixture.log");
    std::fs::create_dir_all(log_path.parent().unwrap()).expect("selected dir should be created");
    std::fs::write(&log_path, BENCH_FIXTURE_LOG_SMALL).expect("fixture should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::default(),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );
    let mut phases = Vec::new();
    let mut observer = |event| match event {
        contract::Event::LogQueued(log) => {
            std::fs::remove_file(&log.crash_log)
                .expect("fixture should be removable before analysis reads it");
        }
        contract::Event::LogPhase { phase, .. } => {
            phases.push(phase);
        }
        _ => {}
    };

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            Some(&mut observer),
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("per-log missing file should stay terminal result data");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!(result.failed, 1);
    assert_eq!(result.logs[0].disposition, contract::LogDisposition::Failed);
    assert_eq!(
        result.logs[0]
            .failures
            .iter()
            .map(|failure| failure.stage)
            .collect::<Vec<_>>(),
        vec![contract::LogFailureStage::Analysis]
    );
    assert_eq!(phases, vec![contract::ScanProgressPhase::Setup]);
}

#[test]
fn targeted_run_large_fixture_preserves_basic_report_shape() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_minimal_yaml_tree(root, &root.join("CLASSIC Data"));

    let (result, report) = run_single_targeted_log(
        root,
        "crash-heavy-fixture.log",
        BENCH_FIXTURE_LOG_LARGE,
        contract::Options::default(),
    );
    let report_text = report.expect("large fixture should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("Generated by CLASSIC"));
    assert!(report_text.contains("Checking for Known Crash Messages, Errors and Suspects"));
    assert!(report_text.contains("### End of Report"));
}

#[test]
fn targeted_run_ignores_legacy_mods_opc2_yaml_entries() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        concat!("Mods_OPC2:\n", "  OpcMod: \"OPC2 mod\"\n"),
        None,
    );

    let log_contents = [
        "Fallout 4 v1.11.191",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "PROBABLE CALL STACK:",
        "stack frame",
        "MODULES:",
        "kernel32.dll v10.0.0",
        "F4SE PLUGINS:",
        "buffout4.dll v1.28.6",
        "PLUGINS:",
        "[00] Fallout4.esm",
        "[01] OpcMod.esp",
        "REGISTERS:",
        "RAX 0x0",
        "STACK:",
        "stack dump line",
    ]
    .join("\n");

    let (result, report) = run_single_targeted_log(
        root,
        "crash-legacy-opc2.log",
        &log_contents,
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(
        !report_text.contains(
            "### Checking For Mods That Are Outdated, Redundant, or Have Community Patches"
        )
    );
}

#[test]
fn targeted_run_renders_structured_mods_solu_any_matches() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        concat!(
            "Mods_SOLU:\n",
            "  - id: high-resolution-dlc\n",
            "    criteria:\n",
            "      any:\n",
            "        - DLCUltraHighResolution\n",
            "        - HighResPack\n",
            "    name: High Resolution DLC\n",
            "    description: |\n",
            "      Disable the official texture pack.\n",
            "      It causes crashes and stutter.\n",
        ),
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-mods-solu-any.log",
        &structured_mods_solu_log(&[("01", "DLCUltraHighResolution.esp")]),
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
    assert!(report_text.contains("FOUND : [01] High Resolution DLC"));
    assert!(report_text.contains("Disable the official texture pack."));
    assert!(report_text.contains("It causes crashes and stutter."));
}

#[test]
fn targeted_run_requires_all_structured_mods_solu_criteria() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        concat!(
            "Mods_SOLU:\n",
            "  - id: bodyslide-patch\n",
            "    criteria:\n",
            "      all:\n",
            "        - LooksMenu\n",
            "        - CBBE\n",
            "    name: BodySlide Patch\n",
            "    description: |\n",
            "      Install the compatibility patch.\n",
        ),
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-mods-solu-all.log",
        &structured_mods_solu_log(&[("02", "LooksMenu.esp")]),
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(!report_text.contains("BodySlide Patch"));
    assert!(!report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
}

#[test]
fn targeted_run_suppresses_structured_mods_solu_exceptions() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_custom_yaml_tree(
        &root.join("CLASSIC Data"),
        "",
        "  - '(void*)'\n",
        concat!(
            "Mods_SOLU:\n",
            "  - id: ebf-redux\n",
            "    criteria:\n",
            "      any:\n",
            "        - EveryonesBestFriend\n",
            "    exceptions:\n",
            "      - UFO4P\n",
            "    name: Everyone's Best Friend\n",
            "    description: |\n",
            "      Install the compatibility patch.\n",
        ),
        None,
    );

    let (result, report) = run_single_targeted_log(
        root,
        "crash-mods-solu-exception.log",
        &structured_mods_solu_log(&[("03", "EveryonesBestFriend.esp"), ("04", "UFO4P.esp")]),
        contract::Options::default(),
    );
    let report_text = report.expect("successful log should write an Autoscan Report");

    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(!report_text.contains("Everyone's Best Friend"));
    assert!(!report_text.contains("### Checking For Mods That HAVE SOLUTIONS"));
}

async fn create_formid_sqlite_db(path: &std::path::Path, entries: &[(&str, &str, &str)]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("database parent directory should be created");
    }
    let connection = format!("sqlite://{}?mode=rwc", path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&connection)
        .await
        .expect("fixture FormID SQLite database should open");
    sqlx::query(
        "CREATE TABLE Fallout4 (\
            formid TEXT NOT NULL, \
            plugin TEXT NOT NULL, \
            entry TEXT NOT NULL, \
            PRIMARY KEY (formid, plugin)\
        )",
    )
    .execute(&pool)
    .await
    .expect("fixture FormID table should be created");
    for (formid, plugin, entry) in entries {
        sqlx::query("INSERT INTO Fallout4 (formid, plugin, entry) VALUES (?, ?, ?)")
            .bind(formid)
            .bind(plugin)
            .bind(entry)
            .execute(&pool)
            .await
            .expect("fixture FormID row should be inserted");
    }
    pool.close().await;
}

fn formid_lookup_fixture_log() -> String {
    [
        "Fallout 4 v1.10.163",
        "Buffout 4 v1.28.6",
        "Unhandled exception \"EXCEPTION_ACCESS_VIOLATION\" at 0x0 Fallout4.exe+0000000",
        "",
        "PROBABLE CALL STACK:",
        "    [0] AlphaMod.esp Form ID: 0x01001234",
        "    [1] BetaMod.esp Form ID: 0x02005678",
        "MODULES:",
        "    Fallout4.exe v1.10.163.0",
        "F4SE PLUGINS:",
        "    buffout4.dll v1.28.6",
        "PLUGINS:",
        "    [01] AlphaMod.esp",
        "    [02] BetaMod.esp",
    ]
    .join("\n")
}

#[test]
fn scan_run_formid_lookup_resolves_across_multiple_databases_and_skips_missing_candidates() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let main_db = data.join("databases").join("Fallout4 FormIDs Main.db");
    let secondary_db = data.join("databases").join("secondary.db");
    get_runtime().block_on(async {
        create_formid_sqlite_db(
            &main_db,
            &[("001234", "AlphaMod.esp", "Alpha Record Description")],
        )
        .await;
        create_formid_sqlite_db(
            &secondary_db,
            &[("005678", "BetaMod.esp", "Beta Record Description")],
        )
        .await;
    });

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected dir should be created");
    let log_path = log_dir.join("crash-multi-db.log");
    std::fs::write(&log_path, formid_lookup_fixture_log()).expect("crash log should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(true, false),
            scan_facts: CrashLogScanFacts {
                formid_database_paths: vec![
                    PathBuf::from("databases/missing-extra.db"),
                    PathBuf::from("databases/secondary.db"),
                ],
                unsolved_logs_destination: None,
            },
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    let captured_lookup: Arc<std::sync::Mutex<Option<FormIdValueLookup>>> =
        Arc::new(std::sync::Mutex::new(None));
    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default()
                .with_yaml_cache_root(root.join("yaml-cache"))
                .with_formid_lookup_capture(Arc::clone(&captured_lookup)),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("multi-database scan run should succeed");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!((result.total, result.succeeded, result.failed), (1, 1, 0));
    assert_eq!(result.logs.len(), 1);
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert!(result.logs[0].failures.is_empty());
    assert_eq!(result.logs[0].formid_count, 2);

    let report_path = result.logs[0]
        .autoscan_report
        .as_ref()
        .expect("Autoscan Report path should be recorded");
    let report = std::fs::read_to_string(report_path).expect("Autoscan Report should be readable");
    assert!(
        report.contains("Alpha Record Description"),
        "report should contain primary DB hit:\n{report}"
    );
    assert!(
        report.contains("Beta Record Description"),
        "report should contain secondary DB hit:\n{report}"
    );

    let lookup = captured_lookup
        .lock()
        .expect("captured lookup lock should not be poisoned")
        .take()
        .expect("scan run should capture its FormID Value Lookup handle");
    let post_run_error = get_runtime()
        .block_on(lookup.lookup("001234", "AlphaMod.esp"))
        .expect_err("FormID Value Lookup must be closed before execute() returns");
    assert_eq!(post_run_error.code(), "operational_failure");

    // Deterministic close() releases SQLite file handles before execute() returns.
    std::fs::remove_file(&main_db)
        .expect("primary SQLite DB file should be removable after run closes lookup");
    std::fs::remove_file(&secondary_db)
        .expect("secondary SQLite DB file should be removable after run closes lookup");
}

#[test]
fn scan_run_formid_lookup_with_all_missing_candidates_succeeds_cleanly_as_disabled() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected dir should be created");
    let log_one = log_dir.join("crash-missing-db-1.log");
    let log_two = log_dir.join("crash-missing-db-2.log");
    std::fs::write(&log_one, formid_lookup_fixture_log()).expect("log 1 should be written");
    std::fs::write(&log_two, formid_lookup_fixture_log()).expect("log 2 should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(true, false),
            scan_facts: CrashLogScanFacts {
                formid_database_paths: vec![PathBuf::from("databases/missing-only.db")],
                unsolved_logs_destination: None,
            },
            max_concurrent: Some(2),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_one, log_two],
        },
    );

    let captured_lookup: Arc<std::sync::Mutex<Option<FormIdValueLookup>>> =
        Arc::new(std::sync::Mutex::new(None));
    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default()
                .with_yaml_cache_root(root.join("yaml-cache"))
                .with_formid_lookup_capture(Arc::clone(&captured_lookup)),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("all-missing FormID candidate paths should succeed as disabled");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!((result.total, result.succeeded, result.failed), (2, 2, 0));
    let lookup = captured_lookup
        .lock()
        .expect("captured lookup lock should not be poisoned")
        .take()
        .expect("scan run should capture its FormID Value Lookup handle");
    assert_eq!(
        get_runtime()
            .block_on(lookup.lookup("001234", "AlphaMod.esp"))
            .expect("all-missing candidates should resolve to a disabled lookup without errors"),
        FormIdValueLookupOutcome::Disabled
    );
    for log in &result.logs {
        assert_eq!(log.disposition, contract::LogDisposition::Succeeded);
        assert!(log.failures.is_empty());
        assert_eq!(log.formid_count, 2);
        let report_path = log
            .autoscan_report
            .as_ref()
            .expect("Autoscan Report path should be recorded");
        let report =
            std::fs::read_to_string(report_path).expect("Autoscan Report should be readable");
        assert!(report.contains("01001234"));
        assert!(report.contains("02005678"));
        assert!(!report.contains("Alpha Record Description"));
    }
}

#[test]
fn scan_run_formid_lookup_corrupt_existing_database_surfaces_formid_database_access() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let corrupt_secondary = data.join("databases").join("corrupt-extra.db");
    std::fs::write(&corrupt_secondary, b"not a valid sqlite database file")
        .expect("corrupt DB fixture should be written");

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected dir should be created");
    let log_path = log_dir.join("crash-corrupt-db.log");
    std::fs::write(&log_path, formid_lookup_fixture_log()).expect("crash log should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(true, false),
            scan_facts: CrashLogScanFacts {
                formid_database_paths: vec![PathBuf::from("databases/corrupt-extra.db")],
                unsolved_logs_destination: None,
            },
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let error = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("yaml-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect_err("corrupt existing FormID database should fail run-wide");

    assert_eq!(
        error.stage,
        contract::InfrastructureErrorStage::FormIdDatabaseAccess
    );
    assert!(error.path.is_some());
}

#[test]
fn scan_run_formid_lookup_disabled_does_not_open_corrupt_database() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let corrupt_main = data.join("databases").join("Fallout4 FormIDs Main.db");
    std::fs::write(&corrupt_main, b"not a valid sqlite database file")
        .expect("corrupt DB fixture should be written");

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected dir should be created");
    let log_path = log_dir.join("crash-disabled-db.log");
    std::fs::write(&log_path, formid_lookup_fixture_log()).expect("crash log should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("yaml-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("disabled FormID lookup should not open existing SQLite files");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!((result.total, result.succeeded, result.failed), (1, 1, 0));
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
}

#[test]
fn scan_run_closes_formid_lookup_deterministically_after_cancellation() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);

    let main_db = data.join("databases").join("Fallout4 FormIDs Main.db");
    get_runtime().block_on(create_formid_sqlite_db(
        &main_db,
        &[("001234", "AlphaMod.esp", "Alpha Record Description")],
    ));

    let log_dir = root.join("Selected");
    std::fs::create_dir_all(&log_dir).expect("selected dir should be created");
    let log_one = log_dir.join("crash-cancel-1.log");
    let log_two = log_dir.join("crash-cancel-2.log");
    std::fs::write(&log_one, formid_lookup_fixture_log()).expect("log 1 should be written");
    std::fs::write(&log_two, formid_lookup_fixture_log()).expect("log 2 should be written");

    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(true, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_one, log_two],
        },
    );

    let cancellation = contract::Cancellation::new();
    let cancel_handle = cancellation.clone();
    let mut observer = move |event: contract::Event| {
        if let contract::Event::LogStarted(log) = event
            && log.discovery_index == 0
        {
            cancel_handle.cancel();
        }
    };

    let captured_lookup: Arc<std::sync::Mutex<Option<FormIdValueLookup>>> =
        Arc::new(std::sync::Mutex::new(None));
    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &cancellation,
            Some(&mut observer),
            ScanRunTestHooks::default()
                .with_yaml_cache_root(root.join("yaml-cache"))
                .with_formid_lookup_capture(Arc::clone(&captured_lookup)),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("cancelled FormID scan run should settle cleanly");

    assert_eq!(result.status, contract::RunStatus::Cancelled);
    assert_eq!(
        (result.total, result.succeeded, result.cancelled),
        (2, 1, 1)
    );
    assert_eq!(
        result.logs[0].disposition,
        contract::LogDisposition::Succeeded
    );
    assert_eq!(
        result.logs[1].disposition,
        contract::LogDisposition::CancelledBeforeStart
    );

    let report_path = result.logs[0]
        .autoscan_report
        .as_ref()
        .expect("admitted log should write its Autoscan Report");
    let report = std::fs::read_to_string(report_path).expect("Autoscan Report should be readable");
    assert!(report.contains("Alpha Record Description"));

    let lookup = captured_lookup
        .lock()
        .expect("captured lookup lock should not be poisoned")
        .take()
        .expect("cancelled scan run should capture its FormID Value Lookup handle");
    let post_cancel_error = get_runtime()
        .block_on(lookup.lookup("001234", "AlphaMod.esp"))
        .expect_err("FormID Value Lookup must be closed even after mid-run cancellation");
    assert_eq!(post_cancel_error.code(), "operational_failure");

    // Deterministic close() after cancellation releases SQLite file handles before execute() returns.
    std::fs::remove_file(&main_db)
        .expect("FormID SQLite DB file should be removable after cancelled run closes lookup");
}

/// Writes an isolated CLASSIC installation tree exercising all six Focused Semantic Analyzers
/// so Local Ignore YAML Data filtering and recovery transitions are observable in report output.
fn write_local_ignore_filtering_fixture(
    root: &std::path::Path,
    default_ignorefile_yaml: &str,
    local_ignore_bytes: Option<&[u8]>,
) -> PathBuf {
    let data = root.join("CLASSIC Data");
    let databases = data.join("databases");
    std::fs::create_dir_all(&databases).expect("fixture databases directory should be created");

    let indented_default_ignore = default_ignorefile_yaml
        .lines()
        .map(|line| format!("    {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(
        databases.join("CLASSIC Main.yaml"),
        format!(
            concat!(
                "schema_version: \"2.0\"\n",
                "CLASSIC_Info:\n",
                "  version: \"9.2.0\"\n",
                "  version_date: \"2026-12-18\"\n",
                "  default_ignorefile: |\n",
                "{}\n",
                "CLASSIC_Interface:\n",
                "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
                "catch_log_records:\n",
                "  - NamedTarget\n",
                "exclude_log_records: []\n",
            ),
            indented_default_ignore
        ),
    )
    .expect("fixture Main YAML should be written");

    std::fs::write(
        databases.join("CLASSIC Fallout4.yaml"),
        concat!(
            "schema_version: \"1.0\"\n",
            "Game_Info:\n",
            "  XSE_Acronym: F4SE\n",
            "  GameVersion: \"1.10.163\"\n",
            "  GameVersionNEW: \"1.10.984\"\n",
            "  CRASHGEN_LatestVer: \"1.37.0\"\n",
            "  CRASHGEN_LogName: \"Buffout 4\"\n",
            "  Main_Root_Name: Fallout4\n",
            "Warnings_CRASHGEN:\n",
            "  Warn_NOPlugins: \"No plugins found\"\n",
            "  Warn_Outdated: \"Outdated\"\n",
            "Crashlog_Plugins_Exclude: []\n",
            "Crashlog_Records_Exclude: []\n",
            "Crashlog_Error_Check:\n",
            "  - id: main-error-rule\n",
            "    name: Main Signal Suspect\n",
            "    severity: 5\n",
            "    main_error_contains_any: [MainSignal]\n",
            "Crashlog_Stack_Check: []\n",
            "Mods_CONF:\n",
            "  - mod_a: AlphaConflict\n",
            "    mod_b: BetaConflict\n",
            "    name_a: Alpha Conflict Mod\n",
            "    name_b: Beta Conflict Mod\n",
            "    description: \"Plugin conflict description.\"\n",
            "  - mod_a: Upscaling.dll\n",
            "    mod_b: FSR3_AA.dll\n",
            "    name_a: Upscaling DLL\n",
            "    name_b: FSR3 Antialiasing DLL\n",
            "    description: \"DLL conflict description.\"\n",
            "Mods_CORE:\n",
            "  - detect: InstalledCore.dll\n",
            "    name: Installed Core Mod\n",
            "    description: \"Installed core mod description.\"\n",
            "  - detect: GpuOnly.dll\n",
            "    name: GPU-Specific Important Mod\n",
            "    description: \"GPU core mod description.\"\n",
            "    gpu: nvidia\n",
            "    gpu_mismatch_warning: \"Authored GPU mismatch notice\"\n",
            "  - detect: MissingCore\n",
            "    name: Missing Core Mod\n",
            "    description: \"Install Missing Core Mod.\"\n",
            "Mods_FREQ:\n",
            "  - id: frequent-entry\n",
            "    criteria:\n",
            "      any: [FrequentMod]\n",
            "    name: Frequent Crash Guidance\n",
            "    description: \"Frequent crash description.\"\n",
            "Mods_SOLU:\n",
            "  - id: solution-entry\n",
            "    criteria:\n",
            "      any: [SolutionMod]\n",
            "    name: Solution Mod Guidance\n",
            "    description: \"Solution guidance description.\"\n",
            "Crashgen_Registry:\n",
            "  \"Buffout 4\":\n",
            "    display_section: \"[Patches]\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
            "    settings_rules_version: 1\n",
            "    settings_rules:\n",
            "      preflight: []\n",
            "      checks:\n",
            "        - id: settings-check\n",
            "          target:\n",
            "            section: Patches\n",
            "            key: StableSetting\n",
            "            type: bool\n",
            "          when:\n",
            "            plugin_any: [expectation-trigger.dll]\n",
            "          expect:\n",
            "            equals: true\n",
            "          messages:\n",
            "            fail: \"StableSetting should be true\"\n",
            "            fix: \"Enable StableSetting\"\n",
            "            pass: \"StableSetting passed for expectation-trigger\"\n",
            "          severity: warning\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        ),
    )
    .expect("fixture Game YAML should be written");

    if let Some(bytes) = local_ignore_bytes {
        std::fs::write(data.join("CLASSIC Ignore.yaml"), bytes)
            .expect("fixture Local Ignore YAML should be written");
    }

    let log_path = root.join("crash-local-ignore.log");
    std::fs::write(
        &log_path,
        concat!(
            "Fallout 4 v1.10.163\n",
            "Buffout 4 v1.37.0\n",
            "\n",
            "Unhandled exception \"MainSignal Problematic.dll\" at 0x7FF6EF4C3512 Fallout4.exe+0733512\n",
            "\n",
            "[Patches]\n",
            "StableSetting: true\n",
            "DisabledSetting: false\n",
            "\n",
            "SYSTEM SPECS:\n",
            "    OS: Microsoft Windows 11 Pro\n",
            "    CPU: AMD Ryzen 7 7800X3D\n",
            "    GPU #1: AMD Radeon RX 7900 XTX\n",
            "\n",
            "PROBABLE CALL STACK:\n",
            "    [0] AlphaConflict.esp Form ID: 0x01ABCDEF\n",
            "    [1] AlphaConflict.esp Form ID: 0x01ABCDEF\n",
            "    [2] SolutionMod.esp\n",
            "    NamedTarget: RecordEvidence\n",
            "\n",
            "MODULES:\n",
            "    Fallout4.exe v1.10.163.0\n",
            "F4SE PLUGINS:\n",
            "    buffout4.dll v1.37.0\n",
            "    expectation-trigger.dll v1.0.0\n",
            "    InstalledCore.dll v1.0.0\n",
            "    GpuOnly.dll v1.0.0\n",
            "    Upscaling.dll v1.0.0\n",
            "    FSR3_AA.dll v1.0.0\n",
            "\n",
            "PLUGINS:\n",
            "    [01] AlphaConflict.esp\n",
            "    [02] BetaConflict.esp\n",
            "    [03] FrequentMod.esp\n",
            "    [04] SolutionMod.esp\n",
        ),
    )
    .expect("fixture Crash Log should be written");

    log_path
}

#[test]
fn local_ignore_existing_suppresses_plugin_evidence_and_mod_guidance_only() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let local_ignore = concat!(
        "CLASSIC_Ignore_Fallout4:\n",
        "  - \"\"\n",
        "  - \"   \"\n",
        "  - alphaconflict.esp\n",
        "  - UPSCALING.DLL\n",
        "  - FrequentMod.esp\n",
        "  - solutionmod.esp\n",
        "  - InstalledCore.dll\n",
        "  - gpuonly.dll\n",
        "  - MissingCore.esp\n",
        "  - expectation-trigger.dll\n",
        "  - Problematic.dll\n",
    );
    let log_path = write_local_ignore_filtering_fixture(
        root,
        "CLASSIC_Ignore_Fallout4: []\n",
        Some(local_ignore.as_bytes()),
    );
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("existing Local Ignore run should complete");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!(
        result
            .installed_yaml_data
            .as_ref()
            .expect("intake metadata should be present")
            .local_ignore_state,
        contract::LocalIgnoreRunState::Existing
    );
    assert_eq!(result.logs[0].plugin_count, 4);
    assert_eq!(result.logs[0].formid_count, 2);
    assert_eq!(result.logs[0].suspect_count, 2);

    let report = std::fs::read_to_string(
        result.logs[0]
            .autoscan_report
            .as_ref()
            .expect("Autoscan Report should be persisted"),
    )
    .expect("Autoscan Report should be readable");

    // Plugin Evidence suppresses ignored plugins cleanly.
    assert!(report.contains("* COULDN'T FIND ANY PLUGIN SUSPECTS *"));
    assert!(!report.contains("- alphaconflict.esp |"));
    assert!(!report.contains("- solutionmod.esp |"));

    // Mod Guidance suppresses plugin conflicts, DLL conflicts, frequent crashes, solutions,
    // and important mods (without flipping InstalledCore.dll to Missing).
    assert!(!report.contains("Alpha Conflict Mod"));
    assert!(!report.contains("Upscaling DLL"));
    assert!(!report.contains("Frequent Crash Guidance"));
    assert!(!report.contains("Solution Mod Guidance"));
    assert!(!report.contains("Installed Core Mod"));
    assert!(!report.contains("Authored GPU mismatch notice"));
    assert!(!report.contains("Missing Core Mod"));

    // FormID Finding, Crash Suspects, Crashgen Settings, and Named Records stay unaffected.
    assert!(report.contains("- AlphaConflict.esp | 01ABCDEF | 2"));
    assert!(report.contains("Main Signal Suspect"));
    assert!(report.contains("MAIN ERROR REPORTS THAT A DLL FILE WAS INVOLVED"));
    assert!(report.contains("StableSetting passed for expectation-trigger"));
    assert!(report.contains("DisabledSetting is disabled"));
    assert!(report.contains("- NamedTarget: RecordEvidence | 1"));
}

#[test]
fn local_ignore_recovery_proceed_without_ignore_retains_findings_and_reset_applies_defaults() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    let default_ignore = concat!(
        "CLASSIC_Ignore_Fallout4:\n",
        "  - AlphaConflict.esp\n",
        "  - Upscaling.dll\n",
        "  - GpuOnly.dll\n",
    );
    let log_path =
        write_local_ignore_filtering_fixture(root, default_ignore, Some(malformed_ignore));
    let ignore_path = root.join("CLASSIC Data/CLASSIC Ignore.yaml");
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path.clone()],
        },
    );

    // 1) ProceedWithoutIgnore retains all findings and leaves the malformed file untouched.
    let mut paused_proceed = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request.clone(),
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("malformed Local Ignore should pause for recovery");
    assert_eq!(
        paused_proceed.status,
        contract::RunStatus::LocalIgnoreRecoveryRequired
    );
    let pending_proceed = paused_proceed
        .take_pending_recovery()
        .expect("pending recovery should be offered");
    let proceeded = get_runtime()
        .block_on(pending_proceed.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("ProceedWithoutIgnore should complete");
    assert_eq!(
        proceeded
            .installed_yaml_data
            .as_ref()
            .expect("settled metadata should be present")
            .local_ignore_state,
        contract::LocalIgnoreRunState::ProceedWithoutIgnore
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should stay readable"),
        malformed_ignore
    );
    let proceed_report = std::fs::read_to_string(
        proceeded.logs[0]
            .autoscan_report
            .as_ref()
            .expect("ProceedWithoutIgnore should write report"),
    )
    .expect("ProceedWithoutIgnore report should be readable");
    assert!(proceed_report.contains("- alphaconflict.esp | 2"));
    assert!(proceed_report.contains("- solutionmod.esp | 1"));
    assert!(proceed_report.contains("Alpha Conflict Mod"));
    assert!(proceed_report.contains("Upscaling DLL"));
    assert!(proceed_report.contains("Authored GPU mismatch notice"));
    assert!(proceed_report.contains("Frequent Crash Guidance"));
    assert!(proceed_report.contains("Solution Mod Guidance"));

    // 2) ResetToDefault repairs Local Ignore and applies the reset defaults in the resumed run.
    let mut paused_reset = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("unchanged malformed Local Ignore should pause again");
    assert_eq!(
        paused_reset.status,
        contract::RunStatus::LocalIgnoreRecoveryRequired
    );
    let pending_reset = paused_reset
        .take_pending_recovery()
        .expect("pending recovery should be offered for reset");
    let reset = get_runtime()
        .block_on(pending_reset.settle(
            Some(contract::LocalIgnoreRecoveryDecision::ResetToDefault),
            None,
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("ResetToDefault should complete");
    assert_eq!(
        reset
            .installed_yaml_data
            .as_ref()
            .expect("reset metadata should be present")
            .local_ignore_state,
        contract::LocalIgnoreRunState::ResetToDefault
    );
    assert_eq!(
        std::fs::read_to_string(&ignore_path).expect("reset Local Ignore should be readable"),
        default_ignore
    );
    let reset_report = std::fs::read_to_string(
        reset.logs[0]
            .autoscan_report
            .as_ref()
            .expect("ResetToDefault should write report"),
    )
    .expect("ResetToDefault report should be readable");

    assert_ne!(proceed_report, reset_report);
    // Reset default entries took effect immediately during the resumed run.
    assert!(!reset_report.contains("- alphaconflict.esp |"));
    assert!(!reset_report.contains("Alpha Conflict Mod"));
    assert!(!reset_report.contains("Upscaling DLL"));
    assert!(!reset_report.contains("Authored GPU mismatch notice"));
    // Non-ignored entries and FormID attribution remained intact.
    assert!(reset_report.contains("- solutionmod.esp | 1"));
    assert!(reset_report.contains("Frequent Crash Guidance"));
    assert!(reset_report.contains("Solution Mod Guidance"));
    assert!(reset_report.contains("✔️ Installed Core Mod is installed!"));
    assert!(reset_report.contains("❌ Missing Core Mod is not installed!"));
    assert!(reset_report.contains("- AlphaConflict.esp | 01ABCDEF | 2"));
}

#[test]
fn local_ignore_generated_from_main_defaults_takes_effect_in_same_run() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    let default_ignore = concat!(
        "CLASSIC_Ignore_Fallout4:\n",
        "  - AlphaConflict.esp\n",
        "  - SolutionMod.esp\n",
    );
    let log_path = write_local_ignore_filtering_fixture(root, default_ignore, None);
    let request = contract::Request::targeted(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "Original".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        TargetedCrashLogScanSource {
            inputs: vec![log_path],
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(root.join("isolated-cache")),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("generated Local Ignore run should complete");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!(
        result
            .installed_yaml_data
            .as_ref()
            .expect("generated metadata should be present")
            .local_ignore_state,
        contract::LocalIgnoreRunState::Generated
    );
    let report = std::fs::read_to_string(
        result.logs[0]
            .autoscan_report
            .as_ref()
            .expect("generated run should write report"),
    )
    .expect("generated report should be readable");

    assert!(report.contains("* COULDN'T FIND ANY PLUGIN SUSPECTS *"));
    assert!(!report.contains("Alpha Conflict Mod"));
    assert!(!report.contains("Solution Mod Guidance"));
    assert!(report.contains("Frequent Crash Guidance"));
    assert!(report.contains("- AlphaConflict.esp | 01ABCDEF | 2"));
}

fn write_version_registry_e2e_installation(root: &std::path::Path, bundled_main_yaml: &str) {
    let data = root.join("CLASSIC Data");
    write_minimal_yaml_tree(root, &data);
    std::fs::write(
        data.join("databases").join("CLASSIC Main.yaml"),
        bundled_main_yaml,
    )
    .expect("bundled CLASSIC Main.yaml should be written");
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
            "Mods_Plugin_Limit: \"PLUGIN LIMIT NOTICE SENTINEL\"\n",
            "Crashlog_Plugins_Exclude: []\n",
            "Crashlog_Records_Exclude: []\n",
            "Crashgen_Registry:\n",
            "  default:\n",
            "    display_section: \"\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
            "  Buffout 4:\n",
            "    display_section: \"[Compatibility]\"\n",
            "    ignore_keys: []\n",
            "    checks: []\n",
        ),
    )
    .expect("game YAML with plugin limit notice should be written");
}

const BUNDLED_MAIN_WITH_REGISTRY_YAML: &str = concat!(
    "schema_version: \"2.0\"\n",
    "CLASSIC_Info:\n",
    "  version: \"v9.2.0\"\n",
    "  version_date: \"2026-07-01\"\n",
    "  default_ignorefile: |\n",
    "    CLASSIC_Ignore_Fallout4:\n",
    "      - BundledIgnored.esp\n",
    "CLASSIC_Interface:\n",
    "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
    "Mods_Warn:\n",
    "  Mods_Plugin_Limit: \"PLUGIN LIMIT NOTICE SENTINEL\"\n",
    "catch_log_records:\n",
    "  - TESObjectREFR\n",
    "exclude_log_records:\n",
    "  - '(void*)'\n",
    "Version_Registry:\n",
    "  schema_version: \"1.0\"\n",
    "  versions:\n",
    "    - id: \"FO4_BUNDLED\"\n",
    "      game: \"Fallout4\"\n",
    "      is_vr: false\n",
    "      version: \"1.10.163.0\"\n",
    "      display_name: \"Fallout 4 Bundled\"\n",
    "      short_name: \"OG\"\n",
    "      docs_name: \"Fallout4\"\n",
    "      steam_id: 377160\n",
    "      compatible_range:\n",
    "        min: \"1.10.163.0\"\n",
    "        max: \"1.10.163.0\"\n",
    "      priority: 100\n",
    "      xse:\n",
    "        acronym: \"F4SE_BUNDLED\"\n",
    "        full_name: \"Fallout 4 Script Extender\"\n",
    "        compatible_version: \"0.6.23\"\n",
    "        loader: \"f4se_loader.exe\"\n",
    "        file_count: 1\n",
    "      crashgen_versions:\n",
    "        - version: \"1.28.6\"\n",
    "          name: \"Buffout 4\"\n",
    "          acronym: \"BO4\"\n",
    "  unknown_version_handling:\n",
    "    strategy: \"nearest_match\"\n",
    "    defaults:\n",
    "      Fallout4: \"FO4_BUNDLED\"\n",
);

const UPDATED_MAIN_WITH_CUSTOM_REGISTRY_YAML: &str = concat!(
    "schema_version: \"2.0\"\n",
    "CLASSIC_Info:\n",
    "  version: \"v9.2.1\"\n",
    "  version_date: \"2026-07-02\"\n",
    "  default_ignorefile: |\n",
    "    CLASSIC_Ignore_Fallout4:\n",
    "      - UpdatedIgnored.esp\n",
    "CLASSIC_Interface:\n",
    "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
    "Mods_Warn:\n",
    "  Mods_Plugin_Limit: \"PLUGIN LIMIT NOTICE SENTINEL\"\n",
    "catch_log_records:\n",
    "  - TESObjectREFR\n",
    "exclude_log_records:\n",
    "  - '(void*)'\n",
    "Version_Registry:\n",
    "  schema_version: \"1.0\"\n",
    "  versions:\n",
    "    - id: \"FO4_FUTURE_AE\"\n",
    "      game: \"Fallout4\"\n",
    "      is_vr: false\n",
    "      version: \"1.12.500.0\"\n",
    "      display_name: \"Fallout 4 Future AE\"\n",
    "      short_name: \"AE\"\n",
    "      docs_name: \"Fallout4Updated\"\n",
    "      steam_id: 377160\n",
    "      compatible_range:\n",
    "        min: \"1.12.500.0\"\n",
    "        max: \"1.12.599.9\"\n",
    "      priority: 300\n",
    "      xse:\n",
    "        acronym: \"F4SE_UPDATED\"\n",
    "        full_name: \"Fallout 4 Script Extender Updated\"\n",
    "        compatible_version: \"0.7.99\"\n",
    "        loader: \"f4se_updated_loader.exe\"\n",
    "        file_count: 1\n",
    "      address_library:\n",
    "        filename: \"version-1-12-500-0.bin\"\n",
    "        format: \"bin\"\n",
    "        nexus_url: \"https://example.invalid/address-library\"\n",
    "      crashgen_versions:\n",
    "        - version: \"1.45.0\"\n",
    "          name: \"Buffout 4\"\n",
    "          acronym: \"BO4\"\n",
    "  unknown_version_handling:\n",
    "    strategy: \"nearest_match\"\n",
    "    defaults:\n",
    "      Fallout4: \"FO4_FUTURE_AE\"\n",
);

#[test]
fn updated_main_yaml_in_cache_governs_xse_discovery_fcx_setup_plugin_limit_and_crashgen_floor() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_version_registry_e2e_installation(root, BUNDLED_MAIN_WITH_REGISTRY_YAML);

    // Install updated CLASSIC Main.yaml into the isolated update cache.
    let cache_root = root.join("isolated-cache");
    let cache_dir = cache_root.join("CLASSIC").join("yaml-cache");
    std::fs::create_dir_all(&cache_dir).expect("cache dir should be created");
    std::fs::write(
        cache_dir.join("CLASSIC Main.yaml"),
        UPDATED_MAIN_WITH_CUSTOM_REGISTRY_YAML,
    )
    .expect("updated CLASSIC Main.yaml should be written");

    // Place two crash logs strictly in the updated XSE folder (`<docs_root>/F4SE_UPDATED`)
    // so discovery proves `discover_scan_source` used the updated cache registry.
    let docs_root = root.join("DocumentsRoot");
    let updated_xse_dir = docs_root.join("F4SE_UPDATED");
    std::fs::create_dir_all(&updated_xse_dir).expect("updated XSE dir should be created");

    let outdated_log_path = updated_xse_dir.join("crash-outdated.log");
    std::fs::write(
        &outdated_log_path,
        crash_log_text(
            "Fallout 4 v1.12.500.3",
            "Buffout 4 v1.38.1",
            Some("[0] Fallout4.exe+0001000"),
            &["[00] Fallout4.esm", "[FF] Limit.esp"],
        )
        .replace(
            "MODULES:\n    Fallout4.exe v1.10.163.0",
            "MODULES:\n    Fallout4.exe v1.12.500.3\n    Buffout4.dll v1.38.1",
        ),
    )
    .expect("outdated crash log should be written");

    let valid_log_path = updated_xse_dir.join("crash-valid.log");
    std::fs::write(
        &valid_log_path,
        crash_log_text(
            "Fallout 4 v1.12.500.3",
            "Buffout 4 v1.45.0",
            Some("[0] Fallout4.exe+0001000"),
            &["[00] Fallout4.esm"],
        )
        .replace(
            "MODULES:\n    Fallout4.exe v1.10.163.0",
            "MODULES:\n    Fallout4.exe v1.12.500.3\n    Buffout4.dll v1.45.0",
        ),
    )
    .expect("valid crash log should be written");

    // Provision a game root containing the executable named by the updated registry's
    // `docs_name: Fallout4Updated`, proving FCX Mode's GameSetupIntake used the updated registry.
    let game_root = root.join("GameRoot");
    std::fs::create_dir_all(game_root.join("Data").join("F4SE_UPDATED").join("Plugins"))
        .expect("game root layout should be created");
    let updated_exe = game_root.join("Fallout4Updated.exe");
    std::fs::write(&updated_exe, b"stub executable").expect("stub exe should be written");
    std::fs::write(
        game_root.join("f4se_updated_loader.exe"),
        b"stub xse loader",
    )
    .expect("stub xse loader should be written");
    std::fs::write(
        game_root
            .join("Data")
            .join("F4SE_UPDATED")
            .join("Plugins")
            .join("version-1-12-500-0.bin"),
        b"stub address library",
    )
    .expect("stub address library should be written");

    let scan_base = root.join("ScanBase");
    std::fs::create_dir_all(&scan_base).expect("scan base should be created");

    let request = contract::Request::standard_with_fcx(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "AE".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: scan_base,
            custom_scan_directory: None,
            configured_documents_root: Some(docs_root.clone()),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
        CrashLogScanSetupContext {
            game_root: Some(game_root.clone()),
            docs_root: Some(docs_root),
            game_exe_path: None,
            xse_log_path: None,
        },
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(&cache_root),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("standard FCX scan run with updated cache should execute");

    assert_eq!(
        result.status,
        contract::RunStatus::Completed,
        "unexpected status; setup={:?}, message={:?}",
        result.setup,
        result.message
    );
    assert_eq!(
        (result.total, result.succeeded, result.failed),
        (2, 2, 0),
        "Standard discovery should find both logs under updated XSE folder F4SE_UPDATED"
    );

    // Verify FCX Mode evaluated setup against the updated Version_Registry (Fallout4Updated.exe &
    // f4se_updated_loader.exe & version-1-12-500-0.bin).
    let setup = result
        .setup
        .as_ref()
        .expect("FCX setup result should be attached");
    assert_eq!(setup.status, crate::GameSetupIntakeStatus::Ready);
    assert!(
        setup.rendered_report.contains("Fallout4Updated.exe")
            || setup.checks.iter().any(|c| {
                c.message.contains("Fallout4Updated.exe")
                    || c.details.iter().any(|d| d.contains("Fallout4Updated.exe"))
            }),
        "FCX setup should resolve Fallout4Updated.exe from updated cache registry; checks: {:?}",
        setup.checks
    );
    assert!(
        setup.checks.iter().any(|c| {
            c.kind == crate::GameSetupCheckKind::RegistryMetadata
                && c.state == crate::GameSetupCheckState::Passed
                && c.message.contains("Fallout 4 Future AE")
        }),
        "FCX setup should use updated RegistryMetadata; checks: {:?}",
        setup.checks
    );
    assert!(
        setup.checks.iter().any(|c| {
            c.kind == crate::GameSetupCheckKind::AddressLibrary
                && c.state == crate::GameSetupCheckState::Passed
        }),
        "Address Library check should pass for updated version-1-12-500-0.bin; checks: {:?}",
        setup.checks
    );

    // Verify Autoscan Reports reflect updated [FF] classification and raised 1.45.0 floor.
    let report_for = |target: &std::path::Path| {
        let log = result
            .logs
            .iter()
            .find(|entry| entry.crash_log.file_name() == target.file_name())
            .unwrap_or_else(|| {
                panic!(
                    "missing log result for {}; found {:?}",
                    target.display(),
                    result
                        .logs
                        .iter()
                        .map(|entry| &entry.crash_log)
                        .collect::<Vec<_>>()
                )
            });
        std::fs::read_to_string(
            log.autoscan_report
                .as_ref()
                .expect("succeeded log should have report"),
        )
        .expect("report should be readable")
    };

    let outdated_report = report_for(&outdated_log_path);
    assert!(
        outdated_report.contains("PLUGIN LIMIT NOTICE SENTINEL"),
        "Updated 1.12.500.x AE range must trigger [FF] plugin limit notice:\n{outdated_report}"
    );
    assert!(
        outdated_report.contains("IS OUTDATED"),
        "Buffout 4 v1.38.1 must be reported outdated against raised 1.45.0 floor:\n{outdated_report}"
    );

    let valid_report = report_for(&valid_log_path);
    assert!(
        !valid_report.contains("IS OUTDATED"),
        "Buffout 4 v1.45.0 must satisfy raised 1.45.0 floor:\n{valid_report}"
    );
    assert!(
        valid_report.contains("You have a valid version of Buffout 4"),
        "Buffout 4 v1.45.0 should be reported valid:\n{valid_report}"
    );
}

#[test]
fn malformed_version_registry_in_cache_emits_invalid_role_data_and_falls_back_to_bundled() {
    let temp = tempdir().expect("tempdir should succeed");
    let root = temp.path();
    write_version_registry_e2e_installation(root, BUNDLED_MAIN_WITH_REGISTRY_YAML);

    // Write a malformed Version_Registry (empty versions list) into the update cache.
    let cache_root = root.join("isolated-cache");
    let cache_dir = cache_root.join("CLASSIC").join("yaml-cache");
    std::fs::create_dir_all(&cache_dir).expect("cache dir should be created");
    std::fs::write(
        cache_dir.join("CLASSIC Main.yaml"),
        concat!(
            "schema_version: \"2.0\"\n",
            "CLASSIC_Info:\n",
            "  version: \"v9.9.9\"\n",
            "  version_date: \"2026-07-03\"\n",
            "CLASSIC_Interface:\n",
            "  autoscan_text_Fallout4: \"Autoscan Fallout 4\"\n",
            "Version_Registry:\n",
            "  schema_version: \"1.0\"\n",
            "  versions: []\n",
        ),
    )
    .expect("malformed updated Main YAML should be written");

    // Place a crash log in the BUNDLED XSE folder (`<docs_root>/F4SE_BUNDLED`) so standard
    // discovery proves `load_installed_version_registry_for_run` rejected the malformed cache
    // and fell back cleanly to the bundled Main YAML.
    let docs_root = root.join("DocumentsRoot");
    let bundled_xse_dir = docs_root.join("F4SE_BUNDLED");
    std::fs::create_dir_all(&bundled_xse_dir).expect("bundled XSE dir should be created");
    let log_path = bundled_xse_dir.join("crash-bundled.log");
    std::fs::write(
        &log_path,
        crash_log_text(
            "Fallout 4 v1.10.163",
            "Buffout 4 v1.28.6",
            Some("[0] Fallout4.exe+0001000"),
            &["[00] Fallout4.esm", "[FF] Limit.esp"],
        )
        .replace(
            "MODULES:\n    Fallout4.exe v1.10.163.0",
            "MODULES:\n    Fallout4.exe v1.10.163.0\n    Buffout4.dll v1.28.6",
        ),
    )
    .expect("bundled crash log should be written");

    let scan_base = root.join("ScanBase");
    std::fs::create_dir_all(&scan_base).expect("scan base should be created");
    let request = contract::Request::standard(
        contract::Configuration {
            installation_root: root.to_path_buf(),
            game: GameId::Fallout4,
            game_version: "auto".to_string(),
            options: contract::Options::new(false, false),
            scan_facts: CrashLogScanFacts::default(),
            max_concurrent: Some(1),
        },
        StandardCrashLogScanSource {
            base_directory: scan_base,
            custom_scan_directory: None,
            configured_documents_root: Some(docs_root),
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    );

    let result = get_runtime()
        .block_on(contract::execute_with_test_hooks(
            request,
            &contract::Cancellation::new(),
            None,
            ScanRunTestHooks::default().with_yaml_cache_root(&cache_root),
            contract::ObserverFailurePolicy::ContinueRun,
        ))
        .expect("scan run should fall back cleanly to bundled Main YAML");

    assert_eq!(result.status, contract::RunStatus::Completed);
    assert_eq!((result.total, result.succeeded, result.failed), (1, 1, 0));

    let yaml_data = result
        .installed_yaml_data
        .as_ref()
        .expect("installed YAML data summary should be present");
    assert_eq!(
        yaml_data.main.provenance(),
        classic_config_core::InstalledYamlDataProvenance::Bundled
    );
    assert!(
        yaml_data.diagnostics.iter().any(|diag| {
            diag.role() == Some(classic_config_core::InstalledYamlDataRole::Main)
                && diag.kind()
                    == classic_config_core::InstalledYamlDataDiagnosticKind::InvalidRoleData
        }),
        "Malformed Version_Registry in update cache must emit InvalidRoleData diagnostic: {:?}",
        yaml_data.diagnostics
    );

    let report = std::fs::read_to_string(
        result.logs[0]
            .autoscan_report
            .as_ref()
            .expect("bundled fallback should write report"),
    )
    .expect("report should be readable");
    assert!(report.contains("PLUGIN LIMIT NOTICE SENTINEL"));
    assert!(report.contains("You have a valid version of Buffout 4"));
    assert!(!report.contains("IS OUTDATED"));
}

#[test]
fn local_ignore_recovery_continuations_preserve_updated_version_registry_after_cache_change() {
    for decision in [
        contract::LocalIgnoreRecoveryDecision::ProceedWithoutIgnore,
        contract::LocalIgnoreRecoveryDecision::ResetToDefault,
    ] {
        let temp = tempdir().expect("tempdir should succeed");
        let root = temp.path();
        write_version_registry_e2e_installation(root, BUNDLED_MAIN_WITH_REGISTRY_YAML);
        std::fs::write(
            root.join("CLASSIC Data").join("CLASSIC Ignore.yaml"),
            ":\n  - [unterminated\n",
        )
        .expect("malformed Local Ignore should be written");

        let cache_root = root.join("isolated-cache");
        let cache_dir = cache_root.join("CLASSIC").join("yaml-cache");
        std::fs::create_dir_all(&cache_dir).expect("cache dir should be created");
        let cached_main = cache_dir.join("CLASSIC Main.yaml");
        std::fs::write(&cached_main, UPDATED_MAIN_WITH_CUSTOM_REGISTRY_YAML)
            .expect("updated CLASSIC Main.yaml should be written");

        let log_path = root.join("crash-recovery.log");
        std::fs::write(
            &log_path,
            crash_log_text(
                "Fallout 4 v1.12.500.3",
                "Buffout 4 v1.38.1",
                Some("[0] Fallout4.exe+0001000"),
                &["[00] Fallout4.esm", "[FF] Limit.esp"],
            )
            .replace(
                "MODULES:\n    Fallout4.exe v1.10.163.0",
                "MODULES:\n    Fallout4.exe v1.12.500.3\n    Buffout4.dll v1.38.1",
            ),
        )
        .expect("crash log should be written");

        let request = contract::Request::targeted(
            contract::Configuration {
                installation_root: root.to_path_buf(),
                game: GameId::Fallout4,
                game_version: "auto".to_string(),
                options: contract::Options::new(false, false),
                scan_facts: CrashLogScanFacts::default(),
                max_concurrent: Some(1),
            },
            TargetedCrashLogScanSource {
                inputs: vec![log_path],
            },
        );

        let mut paused = get_runtime()
            .block_on(contract::execute_with_test_hooks(
                request,
                &contract::Cancellation::new(),
                None,
                ScanRunTestHooks::default().with_yaml_cache_root(&cache_root),
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("malformed Local Ignore should pause for recovery");
        assert_eq!(
            paused.status,
            contract::RunStatus::LocalIgnoreRecoveryRequired
        );

        // Remove the updated Main YAML from cache while paused to prove the continuation
        // retains the exact snapshot-scoped Arc<VersionRegistry> without re-reading disk.
        std::fs::remove_file(&cached_main).expect("cached Main YAML should be removable");

        let pending = paused
            .take_pending_recovery()
            .expect("pending recovery should be offered");
        let settled = get_runtime()
            .block_on(pending.settle(
                Some(decision),
                None,
                contract::ObserverFailurePolicy::ContinueRun,
            ))
            .expect("recovery continuation should complete");
        assert_eq!(settled.status, contract::RunStatus::Completed);
        assert_eq!((settled.total, settled.succeeded), (1, 1));

        let report = std::fs::read_to_string(
            settled.logs[0]
                .autoscan_report
                .as_ref()
                .expect("resumed run should write report"),
        )
        .expect("resumed report should be readable");
        assert!(
            report.contains("PLUGIN LIMIT NOTICE SENTINEL"),
            "Decision {decision:?} must keep updated [FF] classification:\n{report}"
        );
        assert!(
            report.contains("IS OUTDATED"),
            "Decision {decision:?} must keep updated 1.45.0 Crashgen floor:\n{report}"
        );
    }
}
