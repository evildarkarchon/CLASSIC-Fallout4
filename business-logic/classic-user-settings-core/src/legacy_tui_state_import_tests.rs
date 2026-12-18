use super::*;
use classic_durable_publication::{ContentIdentity, PublicationError, PublicationStage};
use std::io;

/// Helper that builds a synthetic stage failure for error-mapper unit tests.
fn stage_error(stage: PublicationStage) -> PublicationError {
    PublicationError::Stage {
        stage,
        path: PathBuf::from("backup.json"),
        source: io::Error::other("injected io failure"),
    }
}

/// Writes a trusted settings base and valid legacy TUI source for conflict and fault tests.
fn install_sources(root: &Path) -> (PathBuf, PathBuf, Vec<u8>, Vec<u8>) {
    let settings_path = root.join("CLASSIC Settings.yaml");
    let settings_bytes = br#"schema_version: "1.0"
CLASSIC_Settings:
  Update Check: true
"#
    .to_vec();
    std::fs::write(&settings_path, &settings_bytes).unwrap();
    let legacy_path = root.join("state.json");
    let legacy_bytes = br#"{"active_tab":2,"results_panel_width":44,"sort_ascending":true}"#.to_vec();
    std::fs::write(&legacy_path, &legacy_bytes).unwrap();
    (settings_path, legacy_path, settings_bytes, legacy_bytes)
}

#[test]
fn settings_edit_during_backup_returns_a_settings_conflict_without_overwrite() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, _, _) = install_sources(root.path());
    let newer = br#"schema_version: "1.0"
CLASSIC_Settings:
  Update Check: false
External:
  edit: concurrent
"#
    .to_vec();

    let edit_target = settings_path.clone();
    let edit_bytes = newer.clone();
    let _faults = fault::install(fault::ImportFaults {
        after_backups: Some(Box::new(move || {
            std::fs::write(&edit_target, &edit_bytes).unwrap();
        })),
        ..fault::ImportFaults::default()
    });
    let outcome = import_legacy_tui_state(root.path(), &legacy_path).unwrap();

    assert!(matches!(
        outcome,
        LegacyTuiStateImportOutcome::SettingsConflict { .. }
    ));
    assert_eq!(std::fs::read(settings_path).unwrap(), newer);
}

#[test]
fn legacy_edit_during_backup_returns_a_source_conflict_and_leaves_it_dormant() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, _) = install_sources(root.path());
    let newer = br#"{"active_tab":1,"results_panel_width":12,"sort_ascending":false}"#.to_vec();

    let edit_target = legacy_path.clone();
    let edit_bytes = newer.clone();
    let _faults = fault::install(fault::ImportFaults {
        after_backups: Some(Box::new(move || {
            std::fs::write(&edit_target, &edit_bytes).unwrap();
        })),
        ..fault::ImportFaults::default()
    });
    let outcome = import_legacy_tui_state(root.path(), &legacy_path).unwrap();

    assert!(matches!(
        outcome,
        LegacyTuiStateImportOutcome::LegacySourceConflict { .. }
    ));
    assert_eq!(std::fs::read(&legacy_path).unwrap(), newer);
    assert_eq!(std::fs::read(settings_path).unwrap(), settings_bytes);
}

#[test]
fn tampered_on_disk_legacy_backup_fails_verification_before_settings_publication() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, legacy_bytes) = install_sources(root.path());

    let target_backup = backup_path(root.path(), &legacy_bytes);
    std::fs::create_dir_all(target_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_backup, b"tampered legacy backup").unwrap();

    let error = import_legacy_tui_state(root.path(), &legacy_path)
        .expect_err("a tampered on-disk legacy backup must abort import");

    assert_eq!(error.code(), "legacy_tui_state_backup_verify_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
    assert_eq!(
        std::fs::read(&target_backup).unwrap(),
        b"tampered legacy backup",
        "content-addressed backup verification must not clobber tampered bytes"
    );
}

#[test]
fn tampered_on_disk_settings_backup_fails_verification_before_settings_publication() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, _) = install_sources(root.path());

    let target_settings_backup = settings_backup_path(root.path(), &settings_bytes);
    std::fs::create_dir_all(target_settings_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_settings_backup, b"tampered settings backup").unwrap();

    let error = import_legacy_tui_state(root.path(), &legacy_path)
        .expect_err("a tampered on-disk pre-import settings backup must abort import");

    assert_eq!(
        error.code(),
        "legacy_tui_state_settings_backup_verify_failed"
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
    assert_eq!(
        std::fs::read(&target_settings_backup).unwrap(),
        b"tampered settings backup",
        "content-addressed backup verification must not clobber tampered bytes"
    );
}

#[test]
fn legacy_backup_durability_unknown_fails_closed_before_modifying_live_settings() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, _) = install_sources(root.path());

    let _faults = fault::install(fault::ImportFaults {
        legacy_backup_durability_unknown: true,
        ..fault::ImportFaults::default()
    });
    let error = import_legacy_tui_state(root.path(), &legacy_path)
        .expect_err("unproven legacy backup durability must abort before replacing settings");

    assert_eq!(error.code(), "legacy_tui_state_backup_temp_sync_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
}

#[test]
fn settings_backup_durability_unknown_fails_closed_before_modifying_live_settings() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, _) = install_sources(root.path());

    let _faults = fault::install(fault::ImportFaults {
        settings_backup_durability_unknown: true,
        ..fault::ImportFaults::default()
    });
    let error = import_legacy_tui_state(root.path(), &legacy_path).expect_err(
        "unproven pre-import settings backup durability must abort before replacing settings",
    );

    assert_eq!(
        error.code(),
        "legacy_tui_state_settings_backup_temp_sync_failed"
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
}

#[test]
fn legacy_backup_durability_unknown_on_content_addressed_reuse_fails_closed_before_modifying_live_settings()
 {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, legacy_bytes) = install_sources(root.path());

    // Pre-seed a byte-exact existing backup so import hits the content-addressed reuse path.
    let target_backup = backup_path(root.path(), &legacy_bytes);
    std::fs::create_dir_all(target_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_backup, &legacy_bytes).unwrap();

    let _faults = fault::install(fault::ImportFaults {
        legacy_backup_durability_unknown: true,
        ..fault::ImportFaults::default()
    });
    let error = import_legacy_tui_state(root.path(), &legacy_path)
        .expect_err("unproven legacy backup durability on reuse must fail closed");

    assert_eq!(error.code(), "legacy_tui_state_backup_temp_sync_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
    assert_eq!(std::fs::read(&target_backup).unwrap(), legacy_bytes);
}

#[test]
fn settings_backup_durability_unknown_on_content_addressed_reuse_fails_closed_before_modifying_live_settings()
 {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, settings_bytes, _) = install_sources(root.path());

    // Pre-seed a byte-exact existing pre-import settings backup so import hits reuse.
    let target_settings_backup = settings_backup_path(root.path(), &settings_bytes);
    std::fs::create_dir_all(target_settings_backup.parent().unwrap()).unwrap();
    std::fs::write(&target_settings_backup, &settings_bytes).unwrap();

    let _faults = fault::install(fault::ImportFaults {
        settings_backup_durability_unknown: true,
        ..fault::ImportFaults::default()
    });
    let error = import_legacy_tui_state(root.path(), &legacy_path)
        .expect_err("unproven pre-import settings backup durability on reuse must fail closed");

    assert_eq!(
        error.code(),
        "legacy_tui_state_settings_backup_temp_sync_failed"
    );
    assert_eq!(std::fs::read(&settings_path).unwrap(), settings_bytes);
    assert_eq!(
        std::fs::read(&target_settings_backup).unwrap(),
        settings_bytes
    );
}

#[test]
fn failed_restore_reopen_verification_rolls_back_the_imported_document() {
    let root = tempfile::tempdir().unwrap();
    let (settings_path, legacy_path, _, _) = install_sources(root.path());
    let LegacyTuiStateImportOutcome::Applied(receipt) =
        import_legacy_tui_state(root.path(), &legacy_path).unwrap()
    else {
        panic!("valid import must apply");
    };
    let imported = std::fs::read(&settings_path).unwrap();

    let corrupt_target = settings_path.clone();
    let _faults = fault::install(fault::ImportFaults {
        after_restore_publish: Some(Box::new(move || {
            std::fs::write(&corrupt_target, b"not: [valid YAML").unwrap();
        })),
        ..fault::ImportFaults::default()
    });
    let error = receipt.restore(root.path()).unwrap_err();

    assert_eq!(error.code(), "legacy_tui_state_restore_reopen_verify_failed");
    assert_eq!(std::fs::read(&settings_path).unwrap(), imported);
    assert_eq!(
        UserSettings::open(root.path()).revision(),
        receipt.published_settings_revision()
    );
}

#[test]
fn map_backup_and_settings_backup_errors_project_every_stage_and_verification_failure() {
    for (stage, legacy_code, settings_code) in [
        (
            PublicationStage::Create,
            "legacy_tui_state_backup_temp_create_failed",
            "legacy_tui_state_settings_backup_temp_create_failed",
        ),
        (
            PublicationStage::Write,
            "legacy_tui_state_backup_temp_write_failed",
            "legacy_tui_state_settings_backup_temp_write_failed",
        ),
        (
            PublicationStage::Flush,
            "legacy_tui_state_backup_temp_flush_failed",
            "legacy_tui_state_settings_backup_temp_flush_failed",
        ),
        (
            PublicationStage::Sync,
            "legacy_tui_state_backup_temp_sync_failed",
            "legacy_tui_state_settings_backup_temp_sync_failed",
        ),
        (
            PublicationStage::Publish,
            "legacy_tui_state_backup_replace_failed",
            "legacy_tui_state_settings_backup_replace_failed",
        ),
    ] {
        assert_eq!(
            map_backup_publication_error(&stage_error(stage)).code(),
            legacy_code,
            "legacy backup stage={stage:?}"
        );
        assert_eq!(
            map_settings_backup_publication_error(&stage_error(stage)).code(),
            settings_code,
            "settings backup stage={stage:?}"
        );
    }

    let unreadable = PublicationError::BackupUnreadable {
        path: PathBuf::from("backup"),
        source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
    };
    let mismatch = PublicationError::BackupMismatch {
        path: PathBuf::from("backup"),
        expected: ContentIdentity::from_bytes(b"expected"),
        actual: ContentIdentity::from_bytes(b"actual"),
    };
    assert_eq!(
        map_backup_publication_error(&unreadable).code(),
        "legacy_tui_state_backup_verify_failed"
    );
    assert_eq!(
        map_backup_publication_error(&mismatch).code(),
        "legacy_tui_state_backup_verify_failed"
    );
    assert_eq!(
        map_settings_backup_publication_error(&unreadable).code(),
        "legacy_tui_state_settings_backup_verify_failed"
    );
    assert_eq!(
        map_settings_backup_publication_error(&mismatch).code(),
        "legacy_tui_state_settings_backup_verify_failed"
    );

    let lock_open = PublicationError::LockOpen {
        path: PathBuf::from("lock"),
        source: io::Error::other("lock"),
    };
    let lock_acquire = PublicationError::LockAcquire {
        path: PathBuf::from("lock"),
        source: io::Error::other("lock"),
    };
    assert_eq!(
        map_backup_publication_error(&lock_open).code(),
        "legacy_tui_state_backup_publish_failed"
    );
    assert_eq!(
        map_backup_publication_error(&lock_acquire).code(),
        "legacy_tui_state_backup_publish_failed"
    );
    assert_eq!(
        map_settings_backup_publication_error(&lock_open).code(),
        "legacy_tui_state_settings_backup_publish_failed"
    );
    assert_eq!(
        map_settings_backup_publication_error(&lock_acquire).code(),
        "legacy_tui_state_settings_backup_publish_failed"
    );
}

#[test]
fn map_restore_and_commit_errors_project_every_stage_and_lock_error() {
    for (stage, restore_code, commit_code) in [
        (
            PublicationStage::Create,
            "legacy_tui_state_restore_temp_create_failed",
            "legacy_tui_state_commit_temp_create_failed",
        ),
        (
            PublicationStage::Write,
            "legacy_tui_state_restore_temp_write_failed",
            "legacy_tui_state_commit_temp_write_failed",
        ),
        (
            PublicationStage::Flush,
            "legacy_tui_state_restore_temp_flush_failed",
            "legacy_tui_state_commit_temp_flush_failed",
        ),
        (
            PublicationStage::Sync,
            "legacy_tui_state_restore_temp_sync_failed",
            "legacy_tui_state_commit_temp_sync_failed",
        ),
        (
            PublicationStage::Publish,
            "legacy_tui_state_restore_replace_failed",
            "legacy_tui_state_commit_replace_failed",
        ),
    ] {
        assert_eq!(
            map_restore_publication_error(&stage_error(stage)).code(),
            restore_code,
            "restore stage={stage:?}"
        );
        let commit_err = crate::commit::map_publication_error(&stage_error(stage));
        assert_eq!(
            map_settings_commit_error(commit_err).code(),
            commit_code,
            "commit stage={stage:?}"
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
        map_restore_publication_error(&lock_open).code(),
        "legacy_tui_state_restore_lock_open_failed"
    );
    assert_eq!(
        map_restore_publication_error(&lock_acquire).code(),
        "legacy_tui_state_restore_lock_failed"
    );
    assert_eq!(
        map_restore_commit_error(crate::commit::map_lock_error(lock_open)).code(),
        "legacy_tui_state_restore_lock_open_failed"
    );
    assert_eq!(
        map_restore_commit_error(crate::commit::map_lock_error(lock_acquire)).code(),
        "legacy_tui_state_restore_lock_failed"
    );
}
