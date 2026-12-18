use super::{
    CANONICAL_FILENAME, CommitPublicationStage, PublicationStage, commit_lock_policy,
    durable_publication, map_lock_error, map_publication_error,
};
use classic_durable_publication::{ContentIdentity, LockPolicy, PublicationError};
use std::io;
use std::path::PathBuf;

/// Helper that builds a synthetic stage failure for error-mapper unit tests.
fn stage_error(stage: PublicationStage) -> PublicationError {
    PublicationError::Stage {
        stage,
        path: PathBuf::from(CANONICAL_FILENAME),
        source: io::Error::other("injected io failure"),
    }
}

#[test]
fn map_publication_error_projects_every_stage_lock_and_verification_error() {
    // This crate shares the stage vocabulary but not the terminal naming: the shared module's
    // terminal stage is `Publish`, while the code this crate publishes for it is
    // `commit_replace_failed`. Every operation-specific code in this crate is derived from these
    // five, so a drift here silently retires a published contract in every binding at once.
    for (shared, code) in [
        (PublicationStage::Create, "commit_temp_create_failed"),
        (PublicationStage::Write, "commit_temp_write_failed"),
        (PublicationStage::Flush, "commit_temp_flush_failed"),
        (PublicationStage::Sync, "commit_temp_sync_failed"),
        (PublicationStage::Publish, "commit_replace_failed"),
    ] {
        assert_eq!(shared.error_code(), code);
        assert_eq!(shared.failure("injected").code(), code);
        let mapped = map_publication_error(&stage_error(shared));
        assert_eq!(mapped.code(), code, "stage={shared:?}");
        assert!(
            mapped.message().contains("injected io failure"),
            "mapped message must retain underlying io source"
        );
    }

    // Stated on its own so that deleting the loop's last row cannot quietly drop the one mapping
    // that is not a mechanical rename of the shared variant's spelling.
    assert_eq!(
        PublicationStage::Publish.error_code(),
        "commit_replace_failed",
        "the shared terminal stage is named `Publish`, but this crate publishes `replace`"
    );

    let lock_open = PublicationError::LockOpen {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::new(io::ErrorKind::NotFound, "missing"),
    };
    assert_eq!(
        map_publication_error(&lock_open).code(),
        "commit_lock_open_failed"
    );

    let lock_acquire = PublicationError::LockAcquire {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::other("busy"),
    };
    assert_eq!(
        map_publication_error(&lock_acquire).code(),
        "commit_lock_failed"
    );

    let unreadable = PublicationError::BackupUnreadable {
        path: PathBuf::from("backup.yaml"),
        source: io::Error::other("denied"),
    };
    assert_eq!(
        map_publication_error(&unreadable).code(),
        "commit_replace_failed"
    );

    let mismatch = PublicationError::BackupMismatch {
        path: PathBuf::from("backup.yaml"),
        expected: ContentIdentity::from_bytes(b"expected"),
        actual: ContentIdentity::from_bytes(b"actual"),
    };
    assert_eq!(
        map_publication_error(&mismatch).code(),
        "commit_replace_failed"
    );

    let staged_unreadable = PublicationError::StagedUnreadable {
        path: PathBuf::from("staged"),
        source: io::Error::other("unreadable"),
    };
    assert_eq!(
        map_publication_error(&staged_unreadable).code(),
        "commit_replace_failed"
    );

    let digest_mismatch = PublicationError::DigestMismatch {
        path: PathBuf::from("staged"),
        expected: "0".repeat(64),
        actual: ContentIdentity::from_bytes(b"actual"),
    };
    assert_eq!(
        map_publication_error(&digest_mismatch).code(),
        "commit_replace_failed"
    );
}

#[test]
fn map_lock_error_projects_open_acquire_and_fallback_variants() {
    let lock_open = PublicationError::LockOpen {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::new(io::ErrorKind::NotFound, "missing"),
    };
    assert_eq!(map_lock_error(lock_open).code(), "commit_lock_open_failed");

    let lock_acquire = PublicationError::LockAcquire {
        path: PathBuf::from("CLASSIC Settings.yaml.commit.lock"),
        source: io::Error::other("busy"),
    };
    assert_eq!(map_lock_error(lock_acquire).code(), "commit_lock_failed");

    assert_eq!(
        map_lock_error(stage_error(PublicationStage::Create)).code(),
        "commit_lock_failed"
    );
}

#[test]
fn direct_durable_publication_projects_a_real_create_failure_without_leaving_artifacts() {
    // A missing parent directory is the one publication stage a portable filesystem condition can
    // provoke, proving the error projection handles a real `classic-durable-publication` error.
    let root = tempfile::tempdir().unwrap();
    let unreachable_target = root
        .path()
        .join("absent directory")
        .join(CANONICAL_FILENAME);

    let error = durable_publication::publish(&unreachable_target, b"bytes", &LockPolicy::none())
        .map_err(|error| map_publication_error(&error))
        .expect_err("a missing parent directory cannot be staged into");

    assert_eq!(error.code(), "commit_temp_create_failed");
    assert!(!unreachable_target.exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn real_read_only_target_commit_fails_with_replace_code_and_preserves_original_without_temp_files()
{
    use crate::{UserSettings, UserSettingsUpdate, UserSettingsUpdatePreview};

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(CANONICAL_FILENAME);
    let original = b"schema_version: \"1.0\"\nCLASSIC_Settings:\n  Update Check: true\n";
    std::fs::write(&path, original).unwrap();
    let settings = UserSettings::open(root.path());
    let UserSettingsUpdatePreview::Accepted(accepted) = settings.preview_update(
        UserSettingsUpdate::new().with_unsolved_logs_destination(Some("D:/Unsolved".to_string())),
    ) else {
        panic!("valid destination should be accepted");
    };

    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();

    let error = accepted
        .commit(root.path())
        .expect_err("read-only target must fail at replace stage");

    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();

    assert_eq!(error.code(), "commit_replace_failed");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(matches!(
        UserSettings::open(root.path()).revision(),
        crate::Revision::ContentSha256(_)
    ));
    let temp_files = std::fs::read_dir(root.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(".classic-user-settings-")
                || name.starts_with(".classic-durable-publication-")
        })
        .collect::<Vec<_>>();
    assert!(temp_files.is_empty(), "commit left temporary files behind");
}

#[test]
fn the_commit_lock_keeps_its_established_sibling_filename() {
    // The lock implementation moved to the shared module; the lock *file* must not. Two CLASSIC
    // processes only serialize if they agree on this name, and one of them may be an older build.
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join(CANONICAL_FILENAME);

    let lock_path = commit_lock_policy().lock_path(&target);

    // The suffix is appended to the whole path, not to the file stem.
    assert_eq!(
        lock_path,
        Some(root.path().join("CLASSIC Settings.yaml.commit.lock"))
    );
}
