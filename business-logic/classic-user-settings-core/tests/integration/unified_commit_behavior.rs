//! Behavioral checks for unified post-consent User Settings commits (ADR-0016).

use classic_shared_core::yaml::{Yaml, parse_yaml_content};
use classic_user_settings_core::{
    CommitEligibility, DocumentClassification, Revision, SourceLocation, UserSettings,
    UserSettingsUpdate, UserSettingsUpdateCommitOutcome,
};
use std::path::{Path, PathBuf};

/// Returns one checked-in User Settings compatibility fixture.
fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/user_settings_compatibility")
        .join(name)
}

/// Installs one fixture at the canonical settings location.
fn install_fixture(root: &Path, name: &str) -> PathBuf {
    let destination = root.join("CLASSIC Settings.yaml");
    std::fs::copy(fixture_path(name), &destination).unwrap();
    destination
}

/// Parses the single YAML document at `path` for semantic comparisons.
fn parsed_document(path: &Path) -> Yaml {
    let content = std::fs::read_to_string(path).unwrap();
    let mut documents = parse_yaml_content(path.display().to_string(), &content).unwrap();
    assert_eq!(documents.len(), 1);
    documents.remove(0)
}

#[test]
fn commit_update_commits_matching_revision_returns_reopened_snapshot_and_effect_diagnostics() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &path,
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Update Check: true\n",
            "  Custom Scan Folder: D:/LegacyCustom\n",
            "  FormID Databases:\n",
            "    Fallout4:\n",
            "      - databases/Fallout4 FormIDs.db\n",
            "    Fallout4VR:\n",
            "      - databases/LegacyVR.db\n",
            "ExternalSection:\n",
            "  preserved: yes\n",
        ),
    )
    .unwrap();
    let opened = UserSettings::open(root.path());

    let outcome = UserSettings::commit_update(
        root.path(),
        opened.revision(),
        UserSettingsUpdate::new()
            .with_update_check(false)
            .with_formid_databases_for_game(
                "Fallout 4 VR",
                vec!["databases/Fallout4 FormIDs.db".to_string()],
            ),
    )
    .unwrap();

    let UserSettingsUpdateCommitOutcome::Committed {
        settings,
        diagnostics,
    } = outcome
    else {
        panic!("matching current revision must commit: {outcome:?}");
    };
    assert_eq!(
        diagnostics.iter().map(|d| d.code()).collect::<Vec<_>>(),
        vec!["legacy_formid_databases_key_removed"]
    );
    assert!(!settings.update_preferences().update_check());
    assert_ne!(settings.revision(), opened.revision());
    assert_eq!(
        settings.revision(),
        UserSettings::open(root.path()).revision()
    );

    let raw = parsed_document(&path);
    assert_eq!(
        raw["CLASSIC_Settings"]["Custom Scan Folder"],
        Yaml::String("D:/LegacyCustom".to_string())
    );
    assert_eq!(
        raw["ExternalSection"]["preserved"],
        Yaml::String("yes".to_string())
    );
}

#[test]
fn commit_update_authorizes_bootstrap_when_both_expected_and_disk_are_missing() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");

    // Invalid fields on (Missing, Missing) reject all-or-nothing without creating files or lock.
    let rejected = UserSettings::commit_update(
        root.path(),
        &Revision::Missing,
        UserSettingsUpdate::new()
            .with_update_check(false)
            .with_max_concurrent_scans(99),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = rejected else {
        panic!("invalid field on missing bootstrap must reject: {rejected:?}");
    };
    assert_eq!(diagnostics[0].code(), "invalid_range_max_concurrent_scans");
    assert!(!settings_path.exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);

    // Valid update on (Missing, Missing) creates canonical 1.0 document and returns reopened snapshot.
    let committed = UserSettings::commit_update(
        root.path(),
        &Revision::Missing,
        UserSettingsUpdate::new()
            .with_update_check(false)
            .with_max_concurrent_scans(4),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Committed {
        settings,
        diagnostics,
    } = committed
    else {
        panic!("(Missing, Missing) must authorize bootstrap-with-update: {committed:?}");
    };
    assert!(diagnostics.is_empty());
    assert!(settings_path.exists());
    assert_eq!(settings.source().location(), SourceLocation::Canonical);
    assert_eq!(settings.classification(), DocumentClassification::Current);
    assert_eq!(settings.commit_eligibility(), CommitEligibility::Eligible);
    assert!(!settings.update_preferences().update_check());
    assert_eq!(settings.crash_log_scan_settings().max_concurrent_scans(), 4);
    assert_eq!(
        settings.revision(),
        UserSettings::open(root.path()).revision()
    );
}

#[test]
fn commit_update_checks_revision_before_validation_and_returns_conflict_without_lock_file() {
    // 1. (Sha256(a), Sha256(b)) — external edit, even with invalid update fields
    let edit_root = tempfile::tempdir().unwrap();
    let edit_path = edit_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &edit_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let rev_a = UserSettings::open(edit_root.path()).revision().clone();
    std::fs::write(
        &edit_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: false\n",
    )
    .unwrap();
    let rev_b = UserSettings::open(edit_root.path()).revision().clone();

    let edit_conflict = UserSettings::commit_update(
        edit_root.path(),
        &rev_a,
        UserSettingsUpdate::new().with_max_concurrent_scans(999),
    )
    .unwrap();
    assert_eq!(
        edit_conflict,
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision: rev_a.clone(),
            actual_revision: rev_b,
        }
    );
    assert_eq!(std::fs::read_dir(edit_root.path()).unwrap().count(), 1);

    // 2. (Sha256(a), Missing) — external deletion
    let del_root = tempfile::tempdir().unwrap();
    let del_path = del_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &del_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let del_rev = UserSettings::open(del_root.path()).revision().clone();
    std::fs::remove_file(&del_path).unwrap();

    let del_conflict = UserSettings::commit_update(
        del_root.path(),
        &del_rev,
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    assert_eq!(
        del_conflict,
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision: del_rev,
            actual_revision: Revision::Missing,
        }
    );
    assert_eq!(std::fs::read_dir(del_root.path()).unwrap().count(), 0);

    // 3. (Sha256(a), Malformed) — external corruption
    let corrupt_root = tempfile::tempdir().unwrap();
    let corrupt_path = corrupt_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &corrupt_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let before_corrupt_rev = UserSettings::open(corrupt_root.path()).revision().clone();
    std::fs::write(&corrupt_path, ":\n  - [broken yaml\n").unwrap();
    let malformed_rev = UserSettings::open(corrupt_root.path()).revision().clone();

    let corrupt_conflict = UserSettings::commit_update(
        corrupt_root.path(),
        &before_corrupt_rev,
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    assert_eq!(
        corrupt_conflict,
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision: before_corrupt_rev,
            actual_revision: malformed_rev,
        }
    );
    assert_eq!(std::fs::read_dir(corrupt_root.path()).unwrap().count(), 1);

    // 4. (Missing, Existing) — external creation
    let create_root = tempfile::tempdir().unwrap();
    let create_path = create_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &create_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let existing_rev = UserSettings::open(create_root.path()).revision().clone();

    let create_conflict = UserSettings::commit_update(
        create_root.path(),
        &Revision::Missing,
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    assert_eq!(
        create_conflict,
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision: Revision::Missing,
            actual_revision: existing_rev,
        }
    );
    assert_eq!(std::fs::read_dir(create_root.path()).unwrap().count(), 1);
}

#[test]
fn commit_update_rejects_matching_untrusted_or_migration_bases_and_errors_on_unavailable() {
    // Matching malformed revision returns Rejected (not Conflict), without lock file.
    let malformed_root = tempfile::tempdir().unwrap();
    install_fixture(malformed_root.path(), "malformed.yaml");
    let malformed = UserSettings::open(malformed_root.path());
    let malformed_outcome = UserSettings::commit_update(
        malformed_root.path(),
        malformed.revision(),
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = malformed_outcome else {
        panic!("matching malformed base must reject: {malformed_outcome:?}");
    };
    assert_eq!(diagnostics[0].code(), "update_base_not_commit_eligible");
    assert_eq!(std::fs::read_dir(malformed_root.path()).unwrap().count(), 1);

    // Matching migration-required base returns Rejected without lock file.
    let legacy_root = tempfile::tempdir().unwrap();
    install_fixture(legacy_root.path(), "flat_classic_config.yaml");
    let legacy = UserSettings::open(legacy_root.path());
    let legacy_outcome = UserSettings::commit_update(
        legacy_root.path(),
        legacy.revision(),
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = legacy_outcome else {
        panic!("matching legacy base must reject: {legacy_outcome:?}");
    };
    assert_eq!(diagnostics[0].code(), "update_base_not_commit_eligible");
    assert_eq!(std::fs::read_dir(legacy_root.path()).unwrap().count(), 1);

    // Unreadable disk source returns Err(commit_source_unavailable).
    let unavailable_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(unavailable_root.path().join("CLASSIC Settings.yaml")).unwrap();
    let error = UserSettings::commit_update(
        unavailable_root.path(),
        &Revision::Missing,
        UserSettingsUpdate::new().with_update_check(false),
    )
    .expect_err("unreadable disk source must return commit_source_unavailable");
    assert_eq!(error.code(), "commit_source_unavailable");
}

#[test]
fn commit_current_update_bootstraps_missing_and_patches_current_preserving_unknowns_and_aliases() {
    // 1. Missing root bootstraps canonical 1.0 with requested overrides.
    let missing_root = tempfile::tempdir().unwrap();
    let bootstrap_outcome = UserSettings::commit_current_update(
        missing_root.path(),
        UserSettingsUpdate::new()
            .with_unsolved_logs_destination(Some("D:/UnsolvedLogs".to_string())),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Committed {
        settings: bootstrapped,
        diagnostics,
    } = bootstrap_outcome
    else {
        panic!("commit_current_update on missing root must bootstrap: {bootstrap_outcome:?}");
    };
    assert!(diagnostics.is_empty());
    assert_eq!(bootstrapped.source().location(), SourceLocation::Canonical);
    assert_eq!(
        bootstrapped.classification(),
        DocumentClassification::Current
    );
    assert_eq!(
        bootstrapped.commit_eligibility(),
        CommitEligibility::Eligible
    );
    assert_eq!(
        bootstrapped
            .crash_log_scan_settings()
            .unsolved_logs_destination(),
        Some("D:/UnsolvedLogs")
    );
    assert_eq!(
        bootstrapped.revision(),
        UserSettings::open(missing_root.path()).revision()
    );

    // 2. Existing canonical document patches requested field while preserving unknown entries and aliases.
    let current_root = tempfile::tempdir().unwrap();
    let path = current_root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &path,
        concat!(
            "schema_version: \"1.0\"\n",
            "CLASSIC_Settings:\n",
            "  Update Check: true\n",
            "  Staging Mods Folder: D:/LegacyMods\n",
            "  Custom Scan Folder: D:/LegacyCustom\n",
            "ThirdParty:\n",
            "  keep_me: 42\n",
        ),
    )
    .unwrap();

    let patch_outcome = UserSettings::commit_current_update(
        current_root.path(),
        UserSettingsUpdate::new()
            .with_unsolved_logs_destination(Some("E:/NewUnsolved".to_string())),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Committed { settings, .. } = patch_outcome else {
        panic!("commit_current_update on current document must commit: {patch_outcome:?}");
    };
    assert_eq!(
        settings
            .crash_log_scan_settings()
            .unsolved_logs_destination(),
        Some("E:/NewUnsolved")
    );
    assert_eq!(
        settings.revision(),
        UserSettings::open(current_root.path()).revision()
    );

    let raw = parsed_document(&path);
    assert_eq!(
        raw["CLASSIC_Settings"]["Staging Mods Folder"],
        Yaml::String("D:/LegacyMods".to_string())
    );
    assert_eq!(
        raw["CLASSIC_Settings"]["Custom Scan Folder"],
        Yaml::String("D:/LegacyCustom".to_string())
    );
    assert_eq!(raw["ThirdParty"]["keep_me"], Yaml::Integer(42));
}

#[test]
fn commit_current_update_rejects_invalid_fields_untrusted_and_migration_bases_and_errors_on_unavailable()
 {
    // Invalid field rejects all-or-nothing without writing or creating a lock file.
    let invalid_root = tempfile::tempdir().unwrap();
    let invalid = UserSettings::commit_current_update(
        invalid_root.path(),
        UserSettingsUpdate::new().with_unsolved_logs_destination(Some("relative/path".to_string())),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = invalid else {
        panic!("relative path must be rejected: {invalid:?}");
    };
    assert_eq!(
        diagnostics[0].code(),
        "invalid_path_unsolved_logs_destination"
    );
    assert_eq!(std::fs::read_dir(invalid_root.path()).unwrap().count(), 0);

    // Migration-required base rejects without writing or creating a lock file.
    let legacy_root = tempfile::tempdir().unwrap();
    let legacy_path = install_fixture(legacy_root.path(), "flat_classic_config.yaml");
    let legacy_before = std::fs::read(&legacy_path).unwrap();
    let legacy_outcome = UserSettings::commit_current_update(
        legacy_root.path(),
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = legacy_outcome else {
        panic!("migration-required base must reject: {legacy_outcome:?}");
    };
    assert_eq!(diagnostics[0].code(), "update_base_not_commit_eligible");
    assert_eq!(std::fs::read(&legacy_path).unwrap(), legacy_before);
    assert_eq!(std::fs::read_dir(legacy_root.path()).unwrap().count(), 1);

    // BlockedUntrusted (malformed) base rejects without writing or creating a lock file.
    let malformed_root = tempfile::tempdir().unwrap();
    let malformed_path = install_fixture(malformed_root.path(), "malformed.yaml");
    let malformed_before = std::fs::read(&malformed_path).unwrap();
    let malformed_outcome = UserSettings::commit_current_update(
        malformed_root.path(),
        UserSettingsUpdate::new().with_update_check(false),
    )
    .unwrap();
    let UserSettingsUpdateCommitOutcome::Rejected { diagnostics } = malformed_outcome else {
        panic!("malformed base must reject: {malformed_outcome:?}");
    };
    assert_eq!(diagnostics[0].code(), "update_base_not_commit_eligible");
    assert_eq!(std::fs::read(&malformed_path).unwrap(), malformed_before);
    assert_eq!(std::fs::read_dir(malformed_root.path()).unwrap().count(), 1);

    // Unreadable source returns Err(commit_source_unavailable).
    let unavailable_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(unavailable_root.path().join("CLASSIC Settings.yaml")).unwrap();
    let error = UserSettings::commit_current_update(
        unavailable_root.path(),
        UserSettingsUpdate::new().with_update_check(false),
    )
    .expect_err("unreadable disk source must return commit_source_unavailable");
    assert_eq!(error.code(), "commit_source_unavailable");
}

#[test]
fn commit_current_update_detects_mid_commit_race_as_conflict() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("CLASSIC Settings.yaml");
    std::fs::write(
        &settings_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n",
    )
    .unwrap();
    let initial_rev = UserSettings::open(root.path()).revision().clone();

    // Hold the sibling coordination lock while the worker opens the initial revision and blocks
    // waiting to acquire the commit lock; advance the file before releasing the lock.
    let lock_path = root.path().join("CLASSIC Settings.yaml.commit.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    lock_file.lock().unwrap();

    let root_path = root.path().to_path_buf();
    let started = std::sync::Arc::new(std::sync::Barrier::new(2));
    let worker_started = std::sync::Arc::clone(&started);
    let worker = std::thread::spawn(move || {
        worker_started.wait();
        UserSettings::commit_current_update(
            &root_path,
            UserSettingsUpdate::new().with_simplify_logs(true),
        )
        .unwrap()
    });

    // Wait for the worker thread to start, then give it a brief window to open the initial
    // revision and block on the held commit lock before advancing the file.
    started.wait();
    std::thread::sleep(std::time::Duration::from_millis(100));
    std::fs::write(
        &settings_path,
        "schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: false\n",
    )
    .unwrap();
    let external_rev = UserSettings::open(root.path()).revision().clone();
    drop(lock_file);

    let outcome = worker.join().unwrap();
    assert_eq!(
        outcome,
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision: initial_rev,
            actual_revision: external_rev,
        }
    );
    let final_settings = UserSettings::open(root.path());
    assert!(!final_settings.update_preferences().update_check());
    assert!(!final_settings.crash_log_scan_settings().simplify_logs());
}
