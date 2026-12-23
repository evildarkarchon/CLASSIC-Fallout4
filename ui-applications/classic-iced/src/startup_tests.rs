use tempfile::TempDir;

use super::*;

#[test]
fn parse_cli_probe_recognizes_version_and_help_flags() {
    assert_eq!(parse_cli_probe(["--version"]), Some(CliProbe::Version));
    assert_eq!(parse_cli_probe(["-V"]), Some(CliProbe::Version));
    assert_eq!(parse_cli_probe(["--help"]), Some(CliProbe::Help));
    assert_eq!(parse_cli_probe(["-h"]), Some(CliProbe::Help));
    assert_eq!(parse_cli_probe(["--unknown"]), None);
    assert_eq!(parse_cli_probe(Vec::<String>::new()), None);
}

#[test]
fn cli_probe_output_includes_compiled_classic_app_version() {
    let version_out = format_cli_probe_output(CliProbe::Version);
    assert_eq!(version_out, format!("classic-iced {CLASSIC_APP_VERSION}"));

    let help_out = format_cli_probe_output(CliProbe::Help);
    assert!(help_out.contains(CLASSIC_APP_VERSION));
    assert!(help_out.contains("--version"));
    assert!(help_out.contains("--help"));
}

#[test]
fn rotate_log_file_moves_existing_log_to_prev_log() {
    let temp = TempDir::new().expect("temp dir should be created");
    let current = temp.path().join(LOG_FILENAME);
    let previous = temp.path().join(PREV_LOG_FILENAME);

    fs::write(&current, "session-1").expect("write initial log");
    rotate_log_file(temp.path()).expect("first rotation should succeed");
    assert!(!current.exists());
    assert_eq!(
        fs::read_to_string(&previous).expect("prev log should exist"),
        "session-1"
    );

    fs::write(&current, "session-2").expect("write second log");
    rotate_log_file(temp.path()).expect("second rotation should replace prev log");
    assert_eq!(
        fs::read_to_string(&previous).expect("prev log should be replaced"),
        "session-2"
    );
}

#[test]
fn prepare_startup_settings_bootstraps_missing_root_silently() {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings = prepare_startup_settings(temp.path());
    assert!(
        temp.path().join("CLASSIC Settings.yaml").exists(),
        "Silent Startup Bootstrap should create canonical CLASSIC Settings.yaml"
    );
    assert_eq!(
        settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::Eligible
    );
    assert_eq!(
        settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert_eq!(
        crate::shell::state::ShellState::from_settings(&settings).bottom_status_text,
        "Ready"
    );
}

#[test]
fn prepare_startup_settings_migrates_legacy_flat_document_before_bootstrap() {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings_path = temp.path().join("CLASSIC Settings.yaml");
    fs::write(
        &settings_path,
        "CLASSIC_Settings:\n  FCX Mode: true\n  Simplify Logs: true\n",
    )
    .expect("write legacy flat settings");

    let settings = prepare_startup_settings(temp.path());
    assert_eq!(
        settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert_eq!(
        settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::Eligible
    );
    assert!(settings.crash_log_scan_settings().fcx_mode());
    assert!(settings.crash_log_scan_settings().simplify_logs());
}

#[test]
fn prepare_startup_settings_leaves_malformed_document_untouched() {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings_path = temp.path().join("CLASSIC Settings.yaml");
    let malformed = "CLASSIC_Settings: [unterminated";
    fs::write(&settings_path, malformed).expect("write malformed settings");

    let settings = prepare_startup_settings(temp.path());
    assert_eq!(
        settings.commit_eligibility(),
        classic_user_settings_core::CommitEligibility::BlockedUntrusted
    );
    assert_eq!(
        fs::read_to_string(&settings_path).expect("read malformed settings"),
        malformed
    );
}

#[test]
fn prepare_startup_settings_preserves_current_canonical_document() {
    let temp = TempDir::new().expect("temp dir should be created");
    let settings_path = temp.path().join("CLASSIC Settings.yaml");
    let canonical = "schema_version: \"1.0\"\nCLASSIC_Settings:\n  FCX Mode: true\n";
    fs::write(&settings_path, canonical).expect("write canonical settings");

    let settings = prepare_startup_settings(temp.path());
    assert_eq!(
        settings.classification(),
        classic_user_settings_core::DocumentClassification::Current
    );
    assert!(settings.crash_log_scan_settings().fcx_mode());
    assert_eq!(
        fs::read_to_string(&settings_path).expect("read canonical settings"),
        canonical
    );
}

#[test]
fn installation_root_not_found_formats_canonical_layout_for_classic_iced() {
    let present = InstallationRootNotFound {
        executable_dir: Some(PathBuf::from("C:/Tools/CLASSIC/bin")),
        working_dir: Some(PathBuf::from("C:/Users/player")),
    };
    assert_eq!(
        format_installation_root_not_found(&present),
        "CLASSIC Data not found. Run classic-iced from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: C:/Tools/CLASSIC/bin\n  Working directory: C:/Users/player"
    );

    let unavailable = InstallationRootNotFound {
        executable_dir: None,
        working_dir: None,
    };
    assert_eq!(
        format_installation_root_not_found(&unavailable),
        "CLASSIC Data not found. Run classic-iced from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: (unavailable)\n  Working directory: (unavailable)"
    );
}

#[test]
fn startup_log_entries_emit_info_and_every_warning_diagnostic_via_tracing() {
    use classic_user_settings_core::{
        AutomaticBootstrapOutcome, AutomaticMigrationOutcome, MigrationPlanningOutcome, Revision,
    };
    use std::io;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    struct GuardWriter(Arc<Mutex<Vec<u8>>>);

    impl io::Write for GuardWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedBuf {
        type Writer = GuardWriter;

        fn make_writer(&'a self) -> Self::Writer {
            GuardWriter(Arc::clone(&self.0))
        }
    }

    // Build two genuine MigrationDiagnostics from real unsupported migration plans.
    let older_root = TempDir::new().expect("older root");
    fs::write(
        older_root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"0.5\"\nCLASSIC_Settings:\n  FCX Mode: true\n",
    )
    .expect("write older schema");
    let MigrationPlanningOutcome::Unsupported(mut diagnostics) =
        UserSettings::open(older_root.path()).plan_migration()
    else {
        panic!("older schema must return Unsupported diagnostics");
    };

    let future_root = TempDir::new().expect("future root");
    fs::write(
        future_root.path().join("CLASSIC Settings.yaml"),
        "schema_version: \"2.0\"\nCLASSIC_Settings:\n  FCX Mode: true\n",
    )
    .expect("write future schema");
    let MigrationPlanningOutcome::Unsupported(future_diagnostics) =
        UserSettings::open(future_root.path()).plan_migration()
    else {
        panic!("future major schema must return Unsupported diagnostics");
    };
    diagnostics.extend(future_diagnostics);
    assert_eq!(diagnostics.len(), 2);

    let buffer = SharedBuf::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(buffer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        log_startup_entries(
            &AutomaticBootstrapOutcome::Bootstrapped {
                revision: Revision::Missing,
            }
            .startup_log_entries(),
        );
        log_startup_entries(
            &AutomaticMigrationOutcome::Unavailable(diagnostics).startup_log_entries(),
        );
        log_startup_entries(
            &AutomaticMigrationOutcome::Unavailable(Vec::new()).startup_log_entries(),
        );
        log_startup_entries(
            &AutomaticMigrationOutcome::Conflict {
                expected_revision: Revision::Missing,
                actual_revision: Revision::Unavailable,
            }
            .startup_log_entries(),
        );
        log_startup_entries(
            &AutomaticBootstrapOutcome::Conflict {
                expected_revision: Revision::Missing,
                actual_revision: Revision::Unavailable,
            }
            .startup_log_entries(),
        );
    });

    let captured = String::from_utf8(buffer.0.lock().unwrap().clone()).expect("utf8 logs");
    assert!(
        captured.contains("INFO")
            && captured
                .contains("Silent Startup Bootstrap created canonical CLASSIC Settings.yaml"),
        "expected Bootstrapped to log at INFO: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured
                .contains("User Settings migration unavailable [unsupported_schema_version_gap]:"),
        "expected first Unavailable [code]: message diagnostic at WARN: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured
                .contains("User Settings migration unavailable [future_major_schema_read_only]:"),
        "expected second Unavailable [code]: message diagnostic at WARN: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured.contains("User Settings migration unavailable; continuing read-only"),
        "expected empty Unavailable fallback at WARN: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured
                .contains("User Settings migration conflict (expected missing, found unavailable)"),
        "expected migration Conflict at WARN: {captured}"
    );
    assert!(
        captured.contains("WARN")
            && captured
                .contains("User Settings bootstrap conflict (expected missing, found unavailable)"),
        "expected bootstrap Conflict at WARN: {captured}"
    );
}
