//! Behavioral checks for Silent Startup Bootstrap of User Settings (ADR-0016).

use classic_shared_core::yaml::{Yaml, parse_yaml_content};
use classic_user_settings_core::{
    AutomaticBootstrapOutcome, AutomaticMigrationOutcome, CommitEligibility,
    DocumentClassification, Revision, SourceLocation, UserSettings, prepare_interactive_startup,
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
fn missing_document_is_bootstrapped_from_published_defaults_while_open_stays_read_only() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    let before_open = UserSettings::open(root.path());
    assert_eq!(
        before_open.classification(),
        DocumentClassification::Missing
    );
    assert!(
        !settings_path.exists(),
        "UserSettings::open must stay strictly read-only"
    );

    let outcome = prepare_interactive_startup(root.path());
    assert_eq!(outcome.migration, AutomaticMigrationOutcome::NotRequired);
    let AutomaticBootstrapOutcome::Bootstrapped { revision } = outcome.bootstrap else {
        panic!("a missing Installation Root must bootstrap cleanly");
    };

    assert!(settings_path.exists());
    assert_eq!(
        parsed_document(&settings_path),
        published_defaults_document()
    );
    assert_eq!(outcome.settings.revision(), &revision);

    let reopened = UserSettings::open(root.path());
    assert_eq!(reopened.source().location(), SourceLocation::Canonical);
    assert_eq!(reopened.classification(), DocumentClassification::Current);
    assert_eq!(reopened.commit_eligibility(), CommitEligibility::Eligible);
    assert_eq!(reopened.revision(), &revision);
    assert!(reopened.diagnostics().is_empty());

    // A second startup sees the created document and does nothing.
    let second = prepare_interactive_startup(root.path());
    assert_eq!(second.migration, AutomaticMigrationOutcome::NotRequired);
    assert_eq!(second.bootstrap, AutomaticBootstrapOutcome::NotRequired);
}

#[test]
fn existing_legacy_and_degraded_documents_never_trigger_bootstrap() {
    for (relative_path, fixture) in [
        ("CLASSIC Settings.yaml", "canonical_current_nested.yaml"),
        ("CLASSIC Settings.yaml", "alias_only.yaml"),
        ("CLASSIC Settings.yaml", "malformed.yaml"),
        ("CLASSIC Settings.yaml", "newer_major_schema.yaml"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let settings_path = install_fixture(root.path(), Path::new(relative_path), fixture);
        let original = std::fs::read(&settings_path).unwrap();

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
            std::fs::read(&settings_path).unwrap(),
            original,
            "{fixture} must remain byte-for-byte unchanged"
        );
    }

    for (relative_path, fixture) in [
        ("CLASSIC Settings.yaml", "flat_classic_config.yaml"),
        (
            "CLASSIC Data/CLASSIC Settings.yaml",
            "previous_location_nested.yaml",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let settings_path = install_fixture(root.path(), Path::new(relative_path), fixture);
        let original = std::fs::read(&settings_path).unwrap();

        let outcome = prepare_interactive_startup(root.path());
        let AutomaticMigrationOutcome::Applied(receipt) = outcome.migration else {
            panic!(
                "{fixture} must migrate before bootstrap: {:?}",
                outcome.migration
            );
        };
        assert_eq!(
            outcome.bootstrap,
            AutomaticBootstrapOutcome::NotRequired,
            "{fixture} must never run bootstrap after migration"
        );
        assert_eq!(std::fs::read(receipt.backup_path()).unwrap(), original);
        assert_eq!(
            outcome.settings.classification(),
            DocumentClassification::Current
        );
    }
}

#[test]
fn concurrent_bootstrap_allows_one_creator_and_handles_conflict_gracefully() {
    let root = tempfile::tempdir().unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let root_path = root.path();

    let (first, second) = std::thread::scope(|scope| {
        let first_barrier = std::sync::Arc::clone(&barrier);
        let t1 = scope.spawn(move || {
            first_barrier.wait();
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
        .filter(|outcome| {
            matches!(
                outcome.bootstrap,
                AutomaticBootstrapOutcome::Bootstrapped { .. }
            )
        })
        .count();
    let benign_loser = outcomes
        .iter()
        .filter(|outcome| {
            matches!(
                outcome.bootstrap,
                AutomaticBootstrapOutcome::Conflict {
                    expected_revision: Revision::Missing,
                    actual_revision: Revision::ContentSha256(_),
                } | AutomaticBootstrapOutcome::NotRequired
            )
        })
        .count();
    assert_eq!(
        bootstrapped, 1,
        "exactly one creator must win: {outcomes:?}"
    );
    assert_eq!(
        benign_loser, 1,
        "concurrent second caller must report Conflict or NotRequired: {outcomes:?}"
    );

    let reopened = UserSettings::open(root.path());
    assert_eq!(reopened.classification(), DocumentClassification::Current);
    assert_eq!(reopened.commit_eligibility(), CommitEligibility::Eligible);
}

#[test]
fn unwritable_missing_root_returns_failed_without_panicking() {
    let root = tempfile::tempdir().unwrap();
    let nonexistent = root.path().join("does-not-exist-yet");

    let outcome = prepare_interactive_startup(&nonexistent);
    assert_eq!(outcome.migration, AutomaticMigrationOutcome::NotRequired);
    let AutomaticBootstrapOutcome::Failed(error) = outcome.bootstrap else {
        panic!("bootstrap against a missing root directory must return Failed: {outcome:?}");
    };
    assert!(!error.code().is_empty());
    assert!(!nonexistent.exists());
    assert_eq!(outcome.settings.revision(), &Revision::Missing);
}
