//! Behavioral checks for single-pass interactive User Settings startup (ADR-0016).

use classic_shared_core::yaml::{Yaml, parse_yaml_content};
use classic_user_settings_core::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, CommitEligibility,
    DocumentClassification, InteractiveStartupOutcome, Revision, SourceLocation, UserSettings,
    prepare_interactive_startup,
};
use std::path::{Path, PathBuf};

/// Returns one checked-in User Settings compatibility fixture.
fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/user_settings_compatibility")
        .join(name)
}

/// Installs a compatibility fixture at one root-relative source location.
fn install_fixture(root: &Path, relative_path: &Path, fixture: &str) -> PathBuf {
    let destination = root.join(relative_path);
    std::fs::create_dir_all(destination.parent().expect("fixture must have a parent")).unwrap();
    std::fs::copy(fixture_path(fixture), &destination).unwrap();
    destination
}

#[test]
fn current_canonical_document_opens_without_writing_or_creating_side_artifacts() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = install_fixture(
        root.path(),
        Path::new("CLASSIC Settings.yaml"),
        "canonical_current_nested.yaml",
    );
    let original = std::fs::read(&settings_path).unwrap();

    let InteractiveStartupOutcome {
        settings,
        migration,
        bootstrap,
    } = prepare_interactive_startup(root.path());

    assert_eq!(migration, AutomaticMigrationOutcome::NotRequired);
    assert_eq!(bootstrap, AutomaticBootstrapOutcome::NotRequired);
    assert_eq!(settings.source().location(), SourceLocation::Canonical);
    assert_eq!(settings.classification(), DocumentClassification::Current);
    assert_eq!(settings.commit_eligibility(), CommitEligibility::Eligible);
    assert_eq!(settings.original_bytes(), Some(original.as_slice()));
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
    assert_eq!(
        std::fs::read_dir(root.path()).unwrap().count(),
        1,
        "a current canonical startup must not create lock files or backup directories"
    );
}

/// Parses the single YAML document at `path` for semantic comparisons.
fn parsed_document(path: &Path) -> Yaml {
    let content = std::fs::read_to_string(path).unwrap();
    let mut documents = parse_yaml_content(path.display().to_string(), &content).unwrap();
    assert_eq!(documents.len(), 1);
    documents.remove(0)
}

/// Parses the checked-in compatibility mirror generated from the Rust-owned default registry.
fn published_defaults_document() -> Yaml {
    let main_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("CLASSIC Data/databases/CLASSIC Main.yaml");
    let main = parsed_document(&main_path);
    let defaults = main["CLASSIC_Info"]["default_settings"]
        .as_str()
        .expect("default_settings must remain a YAML document literal");
    let mut documents = parse_yaml_content("published User Settings defaults", defaults).unwrap();
    assert_eq!(documents.len(), 1);
    documents.remove(0)
}

#[test]
fn missing_document_runs_silent_bootstrap_and_returns_reopened_canonical_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    let outcome = prepare_interactive_startup(root.path());

    assert_eq!(outcome.migration, AutomaticMigrationOutcome::NotRequired);
    let AutomaticBootstrapOutcome::Bootstrapped { revision } = outcome.bootstrap else {
        panic!("missing root must bootstrap: {:?}", outcome.bootstrap);
    };
    assert!(settings_path.exists());
    assert_eq!(
        parsed_document(&settings_path),
        published_defaults_document()
    );
    assert_eq!(
        outcome.settings.source().location(),
        SourceLocation::Canonical
    );
    assert_eq!(
        outcome.settings.classification(),
        DocumentClassification::Current
    );
    assert_eq!(
        outcome.settings.commit_eligibility(),
        CommitEligibility::Eligible
    );
    assert_eq!(outcome.settings.revision(), &revision);
    assert!(outcome.settings.diagnostics().is_empty());

    // A second interactive startup sees the existing canonical document and does neither migration nor bootstrap.
    let second = prepare_interactive_startup(root.path());
    assert_eq!(second.migration, AutomaticMigrationOutcome::NotRequired);
    assert_eq!(second.bootstrap, AutomaticBootstrapOutcome::NotRequired);
    assert_eq!(second.settings.revision(), &revision);
}

#[test]
fn unwritable_missing_root_returns_failed_bootstrap_and_in_memory_published_defaults() {
    let root = tempfile::tempdir().unwrap();
    let nonexistent = root.path().join("unwritable-missing-root");

    let outcome = prepare_interactive_startup(&nonexistent);

    assert_eq!(outcome.migration, AutomaticMigrationOutcome::NotRequired);
    let AutomaticBootstrapOutcome::Failed(error) = outcome.bootstrap else {
        panic!(
            "missing root directory must fail bootstrap: {:?}",
            outcome.bootstrap
        );
    };
    assert!(!error.code().is_empty());
    assert!(!nonexistent.exists());
    assert_eq!(outcome.settings, UserSettings::published_defaults());
    assert_eq!(outcome.settings.revision(), &Revision::Missing);
    assert_eq!(
        outcome.settings.classification(),
        DocumentClassification::Missing
    );
}

#[test]
fn concurrent_missing_startup_bootstraps_once_and_both_callers_get_current_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let root_path = root.path();

    let (first, second) = std::thread::scope(|scope| {
        let b1 = std::sync::Arc::clone(&barrier);
        let t1 = scope.spawn(move || {
            b1.wait();
            prepare_interactive_startup(root_path)
        });
        let t2 = scope.spawn(move || {
            barrier.wait();
            prepare_interactive_startup(root_path)
        });
        (t1.join().unwrap(), t2.join().unwrap())
    });

    let outcomes = [first, second];
    let bootstrapped = outcomes
        .iter()
        .filter(|o| matches!(o.bootstrap, AutomaticBootstrapOutcome::Bootstrapped { .. }))
        .count();
    let benign_loser = outcomes
        .iter()
        .filter(|o| {
            matches!(
                o.bootstrap,
                AutomaticBootstrapOutcome::Conflict {
                    expected_revision: Revision::Missing,
                    actual_revision: Revision::ContentSha256(_),
                } | AutomaticBootstrapOutcome::NotRequired
            )
        })
        .count();
    assert_eq!(bootstrapped, 1, "exactly one caller must win: {outcomes:?}");
    assert_eq!(
        benign_loser, 1,
        "second caller must observe Conflict or NotRequired: {outcomes:?}"
    );

    let on_disk = UserSettings::open(root.path());
    for outcome in &outcomes {
        assert_eq!(outcome.migration, AutomaticMigrationOutcome::NotRequired);
        assert_eq!(
            outcome.settings.classification(),
            DocumentClassification::Current
        );
        assert_eq!(
            outcome.settings.commit_eligibility(),
            CommitEligibility::Eligible
        );
        assert_eq!(outcome.settings.revision(), on_disk.revision());
    }
}

#[test]
fn legacy_flat_and_previous_location_documents_migrate_before_bootstrap_and_reopen_canonical() {
    for (relative_path, fixture) in [
        ("CLASSIC Settings.yaml", "flat_classic_config.yaml"),
        (
            "CLASSIC Data/CLASSIC Settings.yaml",
            "previous_location_nested.yaml",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let legacy_path = install_fixture(root.path(), Path::new(relative_path), fixture);
        let original = std::fs::read(&legacy_path).unwrap();

        let outcome = prepare_interactive_startup(root.path());

        let AutomaticMigrationOutcome::Applied(receipt) = outcome.migration else {
            panic!(
                "{fixture} must run silent startup migration: {:?}",
                outcome.migration
            );
        };
        assert_eq!(
            outcome.bootstrap,
            AutomaticBootstrapOutcome::NotRequired,
            "{fixture} must skip silent startup bootstrap after migration"
        );
        assert_eq!(std::fs::read(receipt.backup_path()).unwrap(), original);
        assert_eq!(
            outcome.settings.source().location(),
            SourceLocation::Canonical
        );
        assert_eq!(
            outcome.settings.classification(),
            DocumentClassification::Current
        );
        assert_eq!(
            outcome.settings.commit_eligibility(),
            CommitEligibility::Eligible
        );
        assert_eq!(outcome.settings.revision(), receipt.published_revision());
    }
}

#[test]
fn concurrent_legacy_startup_migrates_once_and_both_callers_get_migrated_snapshot() {
    let root = tempfile::tempdir().unwrap();
    install_fixture(
        root.path(),
        Path::new("CLASSIC Settings.yaml"),
        "flat_classic_config.yaml",
    );
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let root_path = root.path();

    let (first, second) = std::thread::scope(|scope| {
        let b1 = std::sync::Arc::clone(&barrier);
        let t1 = scope.spawn(move || {
            b1.wait();
            prepare_interactive_startup(root_path)
        });
        let t2 = scope.spawn(move || {
            barrier.wait();
            prepare_interactive_startup(root_path)
        });
        (t1.join().unwrap(), t2.join().unwrap())
    });

    let outcomes = [first, second];
    let applied = outcomes
        .iter()
        .filter(|o| matches!(o.migration, AutomaticMigrationOutcome::Applied(_)))
        .count();
    let benign_loser = outcomes
        .iter()
        .filter(|o| {
            matches!(
                o.migration,
                AutomaticMigrationOutcome::Conflict { .. } | AutomaticMigrationOutcome::NotRequired
            )
        })
        .count();
    assert_eq!(applied, 1, "exactly one migrator must win: {outcomes:?}");
    assert_eq!(
        benign_loser, 1,
        "second caller must observe Conflict or NotRequired: {outcomes:?}"
    );

    let on_disk = UserSettings::open(root.path());
    for outcome in &outcomes {
        assert_eq!(outcome.bootstrap, AutomaticBootstrapOutcome::NotRequired);
        assert_eq!(
            outcome.settings.classification(),
            DocumentClassification::Current
        );
        assert_eq!(
            outcome.settings.commit_eligibility(),
            CommitEligibility::Eligible
        );
        assert_eq!(outcome.settings.revision(), on_disk.revision());
    }
}

#[test]
fn malformed_future_major_alias_and_unreadable_documents_are_left_untouched() {
    for (fixture, expected_classification, expected_eligibility) in [
        (
            "malformed.yaml",
            DocumentClassification::Malformed,
            CommitEligibility::BlockedUntrusted,
        ),
        (
            "newer_major_schema.yaml",
            DocumentClassification::FutureMajor,
            CommitEligibility::BlockedUntrusted,
        ),
        (
            "alias_only.yaml",
            DocumentClassification::Current,
            CommitEligibility::Eligible,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = install_fixture(root.path(), Path::new("CLASSIC Settings.yaml"), fixture);
        let original = std::fs::read(&path).unwrap();

        let outcome = prepare_interactive_startup(root.path());

        assert_eq!(
            outcome.migration,
            AutomaticMigrationOutcome::NotRequired,
            "{fixture}"
        );
        assert_eq!(
            outcome.bootstrap,
            AutomaticBootstrapOutcome::NotRequired,
            "{fixture}"
        );
        assert_eq!(
            outcome.settings.classification(),
            expected_classification,
            "{fixture}"
        );
        assert_eq!(
            outcome.settings.commit_eligibility(),
            expected_eligibility,
            "{fixture}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), original, "{fixture}");
        assert!(!root.path().join("CLASSIC Backup").exists(), "{fixture}");
    }

    // Unreadable canonical path must not fall through to legacy or bootstrap.
    let unreadable_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(unreadable_root.path().join("CLASSIC Settings.yaml")).unwrap();
    let legacy = install_fixture(
        unreadable_root.path(),
        Path::new("CLASSIC Data/CLASSIC Settings.yaml"),
        "previous_location_nested.yaml",
    );
    let legacy_original = std::fs::read(&legacy).unwrap();

    let unreadable = prepare_interactive_startup(unreadable_root.path());
    assert_eq!(unreadable.migration, AutomaticMigrationOutcome::NotRequired);
    assert_eq!(unreadable.bootstrap, AutomaticBootstrapOutcome::NotRequired);
    assert_eq!(unreadable.settings.revision(), &Revision::Unavailable);
    assert_eq!(
        unreadable.settings.commit_eligibility(),
        CommitEligibility::BlockedUntrusted
    );
    assert_eq!(std::fs::read(&legacy).unwrap(), legacy_original);
}

#[test]
fn failed_migration_skips_bootstrap_and_returns_read_only_legacy_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let legacy_path = install_fixture(
        root.path(),
        Path::new("CLASSIC Data/CLASSIC Settings.yaml"),
        "previous_location_nested.yaml",
    );
    let original = std::fs::read(&legacy_path).unwrap();
    // Block backup directory creation so migration fails before touching the canonical target.
    std::fs::write(root.path().join("CLASSIC Backup"), b"blocking file").unwrap();

    let outcome = prepare_interactive_startup(root.path());

    assert!(
        matches!(outcome.migration, AutomaticMigrationOutcome::Failed(_)),
        "blocked backup path must fail migration: {:?}",
        outcome.migration
    );
    assert_eq!(outcome.bootstrap, AutomaticBootstrapOutcome::NotRequired);
    assert_eq!(outcome.settings.source().location(), SourceLocation::Legacy);
    assert_eq!(
        outcome.settings.commit_eligibility(),
        CommitEligibility::RequiresMigration
    );
    assert!(!root.path().join("CLASSIC Settings.yaml").exists());
    assert_eq!(std::fs::read(&legacy_path).unwrap(), original);
}
