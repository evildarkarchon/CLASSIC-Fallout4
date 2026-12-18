use super::*;
use crate::MigrationPlanningOutcome;
use classic_durable_publication::{ContentIdentity, PublicationError, PublicationStage};
use std::io;
use std::path::PathBuf;

/// Helper that builds a synthetic stage failure for error-mapper unit tests.
fn stage_error(stage: PublicationStage) -> PublicationError {
    PublicationError::Stage {
        stage,
        path: PathBuf::from("CLASSIC Settings.yaml"),
        source: io::Error::other("injected io failure"),
    }
}

#[test]
fn reconstructed_review_plans_reverse_in_core_but_cannot_authorize_persistence() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    std::fs::write(&settings_path, b"update_check: true\nfcx_mode: false\n").unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };
    let reconstructed = UserSettingsMigrationPlan::from((
        plan.required(),
        (plan.source().location(), plan.source().schema_version()),
        (plan.target().location(), plan.target().schema_version()),
        plan.changes()
            .iter()
            .map(|change| {
                (
                    change.kind(),
                    change.source_path().map(str::to_string),
                    change.target_path().map(str::to_string),
                    change.before().map(str::to_string),
                    change.after().map(str::to_string),
                )
            })
            .collect::<Vec<_>>(),
        plan.original_bytes().to_vec(),
        plan.proposed_bytes().to_vec(),
    ));

    let reconstructed_reverse = reconstructed.reverse_in_memory();
    let planned_reverse = plan.reverse_in_memory();
    assert_eq!(reconstructed_reverse.required(), planned_reverse.required());
    assert_eq!(
        reconstructed_reverse.base_revision(),
        planned_reverse.base_revision()
    );
    assert_eq!(reconstructed_reverse.source(), planned_reverse.source());
    assert_eq!(reconstructed_reverse.target(), planned_reverse.target());
    assert_eq!(reconstructed_reverse.changes(), planned_reverse.changes());
    assert_eq!(
        reconstructed_reverse.original_bytes(),
        planned_reverse.original_bytes()
    );
    assert_eq!(
        reconstructed_reverse.proposed_bytes(),
        planned_reverse.proposed_bytes(),
        "binding review reconstruction must delegate exact reversal semantics to core"
    );
    let error = reconstructed.apply(root.path()).unwrap_err();
    assert_eq!(error.code(), "migration_plan_unattested");
    assert_eq!(std::fs::read(settings_path).unwrap(), plan.original_bytes());
}

#[test]
fn tampered_on_disk_content_addressed_backup_aborts_apply_without_overwriting_settings_or_backup() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    let original = b"update_check: true\nfcx_mode: false\n";
    std::fs::write(&settings_path, original).unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };

    // Pre-seed the deterministic content-addressed backup path with tampered bytes.
    let target_backup = backup_path(root.path(), original);
    std::fs::create_dir_all(target_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_backup, b"tampered backup bytes").unwrap();

    let error = plan
        .apply(root.path())
        .expect_err("a tampered on-disk backup must abort migration apply");

    assert_eq!(error.code(), "migration_backup_verify_failed");
    assert_eq!(
        std::fs::read(&settings_path).unwrap(),
        original,
        "live User Settings must remain untouched when backup verification fails"
    );
    assert_eq!(
        std::fs::read(&target_backup).unwrap(),
        b"tampered backup bytes",
        "content-addressed verified backup must not clobber a tampered file"
    );
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        plan.base_revision()
    );
}

#[test]
fn backup_durability_unknown_fails_closed_before_modifying_live_user_settings() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    let original = b"update_check: true\nfcx_mode: false\n";
    std::fs::write(&settings_path, original).unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };

    let _faults = fault::install(fault::MigrationFaults {
        backup_durability_unknown: true,
        ..fault::MigrationFaults::default()
    });
    let error = plan
        .apply(root.path())
        .expect_err("unproven backup durability must abort before replacing live settings");

    assert_eq!(error.code(), "migration_backup_sync_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        plan.base_revision()
    );
}

#[test]
fn backup_durability_unknown_on_content_addressed_reuse_fails_closed_before_modifying_settings() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    let original = b"update_check: true\nfcx_mode: false\n";
    std::fs::write(&settings_path, original).unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };

    // Pre-seed a byte-exact existing backup so apply hits the content-addressed reuse path.
    let target_backup = backup_path(root.path(), original);
    std::fs::create_dir_all(target_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_backup, original).unwrap();

    let _faults = fault::install(fault::MigrationFaults {
        backup_durability_unknown: true,
        ..fault::MigrationFaults::default()
    });
    let error = plan
        .apply(root.path())
        .expect_err("unproven backup durability on reuse must fail closed");

    assert_eq!(error.code(), "migration_backup_sync_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
    assert_eq!(std::fs::read(&target_backup).unwrap(), original);
}

#[test]
fn failed_post_publication_verification_rolls_back_the_last_accepted_document() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    let original = b"update_check: true\nfcx_mode: false\n";
    std::fs::write(&settings_path, original).unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };

    let corrupt_target = settings_path.clone();
    let _faults = fault::install(fault::MigrationFaults {
        after_publish_destination: Some(Box::new(move || {
            std::fs::write(&corrupt_target, b"not: [valid YAML").unwrap();
        })),
        ..fault::MigrationFaults::default()
    });
    let error = plan.apply(root.path()).unwrap_err();

    assert_eq!(error.code(), "migration_reopen_verify_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), original);
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        plan.base_revision()
    );
}

#[test]
fn failed_restore_reopen_verification_rolls_back_the_migrated_document() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    std::fs::write(&settings_path, b"update_check: true\nfcx_mode: false\n").unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };
    let UserSettingsMigrationApplyOutcome::Applied(receipt) = plan.apply(root.path()).unwrap()
    else {
        panic!("the unchanged migration must apply");
    };
    let migrated = std::fs::read(&settings_path).unwrap();

    let corrupt_target = settings_path.clone();
    let _faults = fault::install(fault::MigrationFaults {
        after_restore_publish: Some(Box::new(move || {
            std::fs::write(&corrupt_target, b"not: [valid YAML").unwrap();
        })),
        ..fault::MigrationFaults::default()
    });
    let error = receipt.restore(root.path()).unwrap_err();

    assert_eq!(error.code(), "migration_restore_reopen_verify_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), migrated);
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        receipt.published_revision()
    );
}

#[test]
fn map_backup_publication_error_projects_every_stage_verification_and_lock_error() {
    for (stage, expected_code) in [
        (PublicationStage::Create, "migration_backup_create_failed"),
        (PublicationStage::Write, "migration_backup_write_failed"),
        (PublicationStage::Flush, "migration_backup_flush_failed"),
        (PublicationStage::Sync, "migration_backup_sync_failed"),
        (PublicationStage::Publish, "migration_backup_replace_failed"),
    ] {
        let mapped = map_backup_publication_error(&stage_error(stage));
        assert_eq!(mapped.code(), expected_code, "stage={stage:?}");
    }

    let unreadable = PublicationError::BackupUnreadable {
        path: PathBuf::from("backup.yaml"),
        source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
    };
    assert_eq!(
        map_backup_publication_error(&unreadable).code(),
        "migration_backup_verify_failed"
    );

    let mismatch = PublicationError::BackupMismatch {
        path: PathBuf::from("backup.yaml"),
        expected: ContentIdentity::from_bytes(b"expected"),
        actual: ContentIdentity::from_bytes(b"actual"),
    };
    assert_eq!(
        map_backup_publication_error(&mismatch).code(),
        "migration_backup_verify_failed"
    );

    let lock_open = PublicationError::LockOpen {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::new(io::ErrorKind::NotFound, "missing"),
    };
    assert_eq!(
        map_backup_publication_error(&lock_open).code(),
        "migration_lock_open_failed"
    );

    let lock_acquire = PublicationError::LockAcquire {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::other("busy"),
    };
    assert_eq!(
        map_backup_publication_error(&lock_acquire).code(),
        "migration_lock_failed"
    );

    let staged_unreadable = PublicationError::StagedUnreadable {
        path: PathBuf::from("staged"),
        source: io::Error::other("unreadable"),
    };
    assert_eq!(
        map_backup_publication_error(&staged_unreadable).code(),
        "migration_persistence_failed"
    );

    let digest_mismatch = PublicationError::DigestMismatch {
        path: PathBuf::from("staged"),
        expected: "0".repeat(64),
        actual: ContentIdentity::from_bytes(b"actual"),
    };
    assert_eq!(
        map_backup_publication_error(&digest_mismatch).code(),
        "migration_persistence_failed"
    );
}

#[test]
fn map_publish_and_restore_publication_errors_project_every_stage_and_lock_error() {
    for (stage, publish_code, restore_code) in [
        (
            PublicationStage::Create,
            "migration_publish_create_failed",
            "migration_restore_create_failed",
        ),
        (
            PublicationStage::Write,
            "migration_publish_write_failed",
            "migration_restore_write_failed",
        ),
        (
            PublicationStage::Flush,
            "migration_publish_flush_failed",
            "migration_restore_flush_failed",
        ),
        (
            PublicationStage::Sync,
            "migration_publish_sync_failed",
            "migration_restore_sync_failed",
        ),
        (
            PublicationStage::Publish,
            "migration_publish_replace_failed",
            "migration_restore_replace_failed",
        ),
    ] {
        assert_eq!(
            map_publish_publication_error(&stage_error(stage)).code(),
            publish_code,
            "publish stage={stage:?}"
        );
        assert_eq!(
            map_restore_publication_error(&stage_error(stage)).code(),
            restore_code,
            "restore stage={stage:?}"
        );
    }

    let lock_open = PublicationError::LockOpen {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::new(io::ErrorKind::NotFound, "missing"),
    };
    let lock_acquire = PublicationError::LockAcquire {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::other("busy"),
    };
    assert_eq!(
        map_publish_publication_error(&lock_open).code(),
        "migration_lock_open_failed"
    );
    assert_eq!(
        map_publish_publication_error(&lock_acquire).code(),
        "migration_lock_failed"
    );
    assert_eq!(
        map_restore_publication_error(&lock_open).code(),
        "migration_lock_open_failed"
    );
    assert_eq!(
        map_restore_publication_error(&lock_acquire).code(),
        "migration_lock_failed"
    );
}

#[test]
fn map_lock_error_projects_open_and_acquire_failures() {
    let open = crate::commit::map_lock_error(PublicationError::LockOpen {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::new(io::ErrorKind::NotFound, "missing"),
    });
    assert_eq!(map_lock_error(open).code(), "migration_lock_open_failed");

    let acquire = crate::commit::map_lock_error(PublicationError::LockAcquire {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::other("busy"),
    });
    assert_eq!(map_lock_error(acquire).code(), "migration_lock_failed");
}

#[test]
fn held_commit_lock_blocks_migration_apply_until_released() {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join(CANONICAL_RELATIVE_PATH);
    let original = b"update_check: true\nfcx_mode: false\n";
    std::fs::write(&settings_path, original).unwrap();
    let MigrationPlanningOutcome::Planned(plan) = UserSettings::open(root.path()).plan_migration()
    else {
        panic!("the supported flat shape must produce a migration plan");
    };

    let held_lock = acquire_commit_lock(&settings_path).unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let root_path = root.path().to_path_buf();

    let worker = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        let outcome = plan.apply(&root_path);
        done_tx.send(outcome).unwrap();
    });

    started_rx.recv().unwrap();
    assert!(
        matches!(
            done_rx.recv_timeout(std::time::Duration::from_millis(100)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "migration apply must block while the User Settings commit lock is held"
    );
    assert_eq!(
        std::fs::read(&settings_path).unwrap(),
        original,
        "blocked migration apply must not modify live settings before acquiring the lock"
    );

    drop(held_lock);

    let outcome = done_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("migration apply must unblock once the commit lock is released")
        .expect("unblocked migration apply must succeed");
    worker.join().unwrap();

    let UserSettingsMigrationApplyOutcome::Applied(receipt) = outcome else {
        panic!("unchanged migration must apply after lock release");
    };
    assert_eq!(std::fs::read(receipt.backup_path()).unwrap(), original);
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        receipt.published_revision()
    );
}
