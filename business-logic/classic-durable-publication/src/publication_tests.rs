use std::path::{Path, PathBuf};

use super::{
    Durability, PublishIfAbsent, Rollback, STAGING_PREFIX, VerifiedBackup, fault, install_verified,
    publish, publish_if_absent, publish_verified_backup, publish_with_verified_backup,
    rollback_generation_path, rollback_installed, stage,
};
use crate::error::{PublicationError, PublicationStage};
use crate::identity::ContentIdentity;
use crate::lock::LockPolicy;

/// Render the lowercase digest of `bytes`, as an expected-digest argument.
fn digest_of(bytes: &[u8]) -> String {
    ContentIdentity::from_bytes(bytes).sha256_hex()
}

/// List leftover staging artifacts in one directory.
///
/// A failed publication must remove the staging file it took ownership of, and
/// a successful one must have had it consumed by the move.
fn staging_artifacts(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(STAGING_PREFIX))
        })
        .collect()
}

/// An owned temporary directory that files under test are published into.
struct Fixture {
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            directory: tempfile::tempdir().expect("temporary directory"),
        }
    }

    fn root(&self) -> &Path {
        self.directory.path()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    /// Write `bytes` at `name` without going through the module under test.
    fn seed(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, bytes).expect("seeding a fixture file");
        path
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.path(name)).expect("reading a fixture file")
    }
}

// ---------------------------------------------------------------------------
// publish
// ---------------------------------------------------------------------------

#[test]
fn publish_makes_complete_bytes_visible_at_an_absent_target() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");

    let publication = publish(&target, b"complete bytes", &LockPolicy::none())
        .expect("publication to an absent target");

    assert_eq!(fixture.read("CLASSIC Ignore.yaml"), b"complete bytes");
    assert_eq!(publication.identity().byte_len(), 14);
    assert_eq!(
        publication.identity().sha256_hex(),
        crate::ContentIdentity::from_bytes(b"complete bytes").sha256_hex()
    );
}

#[test]
fn publish_replaces_existing_content_wholesale() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the much longer previous content");

    let _publication = publish(&target, b"short", &LockPolicy::none()).expect("replacement");

    assert_eq!(
        fixture.read("target.yaml"),
        b"short",
        "a replacement must not leave a tail of the previous content"
    );
}

#[test]
fn publish_always_reports_a_durability_outcome() {
    let fixture = Fixture::new();
    let target = fixture.path("target.yaml");

    let publication = publish(&target, b"bytes", &LockPolicy::none()).expect("publication");

    assert!(
        publication.durability().is_durable(),
        "an ordinary publication on a healthy filesystem is durable"
    );
    assert!(publication.into_durability().is_durable());
}

#[test]
fn publish_leaves_no_staging_artifact_behind_on_success() {
    let fixture = Fixture::new();
    let target = fixture.path("target.yaml");

    let _publication = publish(&target, b"bytes", &LockPolicy::none()).expect("publication");

    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "the staging file must be consumed by the publish step"
    );
}

#[test]
fn publish_takes_and_releases_the_requested_sibling_lock() {
    let fixture = Fixture::new();
    let target = fixture.path("target.yaml");
    let policy = LockPolicy::sibling(".commit.lock");

    let _first = publish(&target, b"first", &policy).expect("first publication");
    let _second = publish(&target, b"second", &policy).expect("second publication must not block");

    assert_eq!(fixture.read("target.yaml"), b"second");
    assert!(
        policy
            .lock_path(&target)
            .expect("sibling lock path")
            .exists()
    );
}

// ---------------------------------------------------------------------------
// Real filesystem failures
// ---------------------------------------------------------------------------

#[test]
fn a_missing_parent_directory_fails_at_the_create_stage() {
    let fixture = Fixture::new();
    let target = fixture.path("absent-directory").join("target.yaml");

    let error =
        publish(&target, b"bytes", &LockPolicy::none()).expect_err("staging has nowhere to land");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(error.path(), target);
    assert_eq!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::NotFound)
    );
}

#[test]
fn a_parent_path_that_is_a_file_fails_at_the_create_stage() {
    let fixture = Fixture::new();
    let blocking_file = fixture.seed("not-a-directory", b"occupied");
    let target = blocking_file.join("target.yaml");

    let error = publish(&target, b"bytes", &LockPolicy::none())
        .expect_err("a regular file cannot hold a staging file");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
}

#[cfg(unix)]
#[test]
fn a_read_only_parent_directory_fails_at_the_create_stage() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new();
    let parent = fixture.path("read-only");
    std::fs::create_dir(&parent).expect("creating the parent");
    let target = parent.join("target.yaml");
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o555))
        .expect("making the parent read-only");

    let error = publish(&target, b"bytes", &LockPolicy::none())
        .expect_err("staging cannot be created in a read-only directory");

    // Restore write permission so the fixture's own cleanup can succeed.
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755))
        .expect("restoring the parent");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::PermissionDenied)
    );
}

#[cfg(windows)]
#[test]
fn a_read_only_target_fails_at_the_publish_stage_and_keeps_its_content() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"protected");
    let mut permissions = std::fs::metadata(&target)
        .expect("target metadata")
        .permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&target, permissions).expect("marking the target read-only");

    let error = publish(&target, b"replacement", &LockPolicy::none())
        .expect_err("a write-through move cannot replace a read-only destination");

    let mut permissions = std::fs::metadata(&target)
        .expect("target metadata")
        .permissions();
    // The lint warns that clearing the read-only flag makes a file world
    // writable on Unix; this test is `cfg(windows)`, where the flag is a
    // single file attribute with no group or other bits behind it.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&target, permissions).expect("restoring the target");

    assert_eq!(error.stage(), Some(PublicationStage::Publish));
    assert_eq!(
        fixture.read("target.yaml"),
        b"protected",
        "a failed publication must leave the previous content in place"
    );
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "a failed publish must remove the staging file it took ownership of"
    );
}

#[test]
fn a_directory_synchronization_failure_is_reported_as_uncertain_not_as_an_error() {
    let fixture = Fixture::new();
    let target = fixture.path("target.yaml");

    let _fault = fault::fail_directory_sync();
    let publication =
        publish(&target, b"bytes", &LockPolicy::none()).expect("the bytes are still published");

    assert_eq!(
        fixture.read("target.yaml"),
        b"bytes",
        "complete bytes are visible even when the barrier is unconfirmed"
    );
    assert!(!publication.durability().is_durable());
    assert!(matches!(publication.durability(), Durability::Unknown(_)));
    assert_eq!(
        publication
            .durability()
            .unknown_source()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::PermissionDenied)
    );
}

// ---------------------------------------------------------------------------
// publish_with_verified_backup
// ---------------------------------------------------------------------------

#[test]
fn a_verified_backup_precedes_the_replacement_and_reports_both_identities() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("target.yaml.bak");

    let result = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the original"),
        &LockPolicy::sibling(".reset.lock"),
    )
    .expect("verified backup publication");

    assert_eq!(fixture.read("target.yaml.bak"), b"the original");
    assert_eq!(fixture.read("target.yaml"), b"the replacement");
    assert_eq!(
        result.backup_identity(),
        &crate::ContentIdentity::from_bytes(b"the original")
    );
    assert_eq!(
        result.replacement().identity(),
        &crate::ContentIdentity::from_bytes(b"the replacement")
    );
    assert!(result.into_replacement().durability().is_durable());
}

#[test]
fn a_backup_whose_reread_bytes_do_not_match_aborts_the_replacement() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the only copy");
    let backup_path = fixture.path("target.yaml.bak");

    // Model a backup that appeared to write but landed empty.
    let _fault = fault::corrupt_published_backups(b"");
    let error = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the only copy"),
        &LockPolicy::none(),
    )
    .expect_err("replacement must abort when the backup cannot be trusted");

    assert_eq!(
        fixture.read("target.yaml"),
        b"the only copy",
        "aborting is what stops an accepted recovery destroying the only copy"
    );
    let PublicationError::BackupMismatch {
        path,
        expected,
        actual,
    } = &error
    else {
        panic!("expected a backup mismatch, got: {error}")
    };
    assert_eq!(path, &backup_path);
    assert_eq!(
        expected,
        &crate::ContentIdentity::from_bytes(b"the only copy")
    );
    assert_eq!(actual.byte_len(), 0);
}

#[test]
fn a_backup_path_that_already_exists_is_refused_rather_than_clobbered() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.seed("target.yaml.bak", b"an earlier backup");

    let error = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the original"),
        &LockPolicy::none(),
    )
    .expect_err("a unique-path publication must not overwrite");

    assert_eq!(error.stage(), Some(PublicationStage::Publish));
    assert_eq!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(fixture.read("target.yaml.bak"), b"an earlier backup");
    assert_eq!(fixture.read("target.yaml"), b"the original");
}

#[test]
fn a_backup_that_cannot_be_staged_leaves_the_target_untouched() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("absent-directory").join("target.yaml.bak");

    let error = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the original"),
        &LockPolicy::none(),
    )
    .expect_err("the backup cannot be staged");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(error.path(), backup_path);
    assert_eq!(fixture.read("target.yaml"), b"the original");
}

#[test]
fn the_replacement_still_reports_durability_after_a_verified_backup() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("target.yaml.bak");

    let _fault = fault::fail_directory_sync();
    let result = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the original"),
        &LockPolicy::none(),
    )
    .expect("the replacement is still published");

    assert_eq!(fixture.read("target.yaml"), b"the replacement");
    assert!(
        !result.replacement().durability().is_durable(),
        "uncertainty on the replacement is a value the caller must decide about"
    );
}

#[test]
fn the_lock_is_taken_on_the_target_and_not_on_the_backup_path() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("target.yaml.bak");
    let policy = LockPolicy::sibling(".reset.lock");

    let _result = publish_with_verified_backup(
        &target,
        b"the replacement",
        VerifiedBackup::new(&backup_path, b"the original"),
        &policy,
    )
    .expect("verified backup publication");

    assert!(fixture.path("target.yaml.reset.lock").exists());
    assert!(
        !fixture.path("target.yaml.bak.reset.lock").exists(),
        "one lock spans the whole operation, so the backup path is not locked separately"
    );
}

// ---------------------------------------------------------------------------
// stage
// ---------------------------------------------------------------------------

#[test]
fn staging_makes_nothing_visible_at_the_target() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");

    let staged = stage(&target, b"the replacement").expect("staging");

    assert_eq!(
        fixture.read("target.yaml"),
        b"the original",
        "nothing is visible at the target until the staged publication is published"
    );
    assert_eq!(staged.target(), target);
    assert_eq!(
        staged.identity(),
        &crate::ContentIdentity::from_bytes(b"the replacement")
    );
    assert_eq!(
        staging_artifacts(fixture.root()).len(),
        1,
        "the staging file exists while the handle is held"
    );
}

#[test]
fn publishing_a_staged_publication_replaces_the_target() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");

    let publication = stage(&target, b"the replacement")
        .expect("staging")
        .publish()
        .expect("publishing the staged bytes");

    assert_eq!(fixture.read("target.yaml"), b"the replacement");
    assert!(publication.durability().is_durable());
    assert!(staging_artifacts(fixture.root()).is_empty());
}

#[test]
fn dropping_a_staged_publication_leaves_the_target_and_the_directory_clean() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");

    drop(stage(&target, b"the replacement").expect("staging"));

    assert_eq!(fixture.read("target.yaml"), b"the original");
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "an abandoned staging file must not accumulate beside a user's data"
    );
}

#[test]
fn staging_reports_its_own_failures_before_anything_is_committed_to() {
    let fixture = Fixture::new();
    let target = fixture.path("absent-directory").join("target.yaml");

    let error = stage(&target, b"bytes").expect_err("staging has nowhere to land");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(error.path(), target);
}

#[test]
fn a_staged_publication_only_leaves_the_final_move_between_a_check_and_the_target() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");

    // The shape the Local Ignore reset relies on: stage everything fallible, run the caller's own
    // check, then publish. The check sees the pre-replacement bytes, and only the move follows it.
    let staged = stage(&target, b"the replacement").expect("staging");
    let observed = std::fs::read(&target).expect("the caller's own check");
    assert_eq!(observed, b"the original");
    let publication = staged.publish().expect("publishing after the check");

    assert_eq!(fixture.read("target.yaml"), b"the replacement");
    assert_eq!(
        publication.identity(),
        &crate::ContentIdentity::from_bytes(b"the replacement")
    );
}

// ---------------------------------------------------------------------------
// publish_verified_backup
// ---------------------------------------------------------------------------

#[test]
fn a_standalone_verified_backup_publishes_and_attests_the_bytes_on_disk() {
    let fixture = Fixture::new();
    let backup_path = fixture.path("target.yaml.bak");

    let published = publish_verified_backup(VerifiedBackup::new(&backup_path, b"the original"))
        .expect("standalone verified backup");

    assert_eq!(fixture.read("target.yaml.bak"), b"the original");
    assert_eq!(
        published.identity(),
        &crate::ContentIdentity::from_bytes(b"the original")
    );
    assert!(
        published.durability().is_durable(),
        "a cooperating filesystem reaches the barrier, and the caller must be able to see that"
    );
    assert!(staging_artifacts(fixture.root()).is_empty());
}

#[test]
fn a_standalone_verified_backup_replaces_nothing() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("target.yaml.bak");

    let _published = publish_verified_backup(VerifiedBackup::new(&backup_path, b"the original"))
        .expect("standalone verified backup");

    assert_eq!(
        std::fs::read(&target).expect("target"),
        b"the original",
        "this half of the sequence never touches a target; the caller decides"
    );
}

#[test]
fn a_standalone_backup_whose_reread_bytes_do_not_match_is_rejected() {
    let fixture = Fixture::new();
    let backup_path = fixture.path("target.yaml.bak");

    // Model a backup that appeared to write but landed empty.
    let _fault = fault::corrupt_published_backups(b"");
    let error = publish_verified_backup(VerifiedBackup::new(&backup_path, b"the only copy"))
        .expect_err("a backup that cannot be trusted must be reported, not returned");

    let PublicationError::BackupMismatch {
        path,
        expected,
        actual,
    } = &error
    else {
        panic!("expected a backup mismatch, got: {error}")
    };
    assert_eq!(path, &backup_path);
    assert_eq!(
        expected,
        &crate::ContentIdentity::from_bytes(b"the only copy")
    );
    assert_eq!(actual.byte_len(), 0);
}

#[test]
fn a_standalone_backup_path_that_already_exists_is_refused_rather_than_clobbered() {
    let fixture = Fixture::new();
    let backup_path = fixture.seed("target.yaml.bak", b"an earlier backup");

    let error = publish_verified_backup(VerifiedBackup::new(&backup_path, b"the original"))
        .expect_err("a unique-path publication must not overwrite");

    assert_eq!(error.stage(), Some(PublicationStage::Publish));
    assert_eq!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(fixture.read("target.yaml.bak"), b"an earlier backup");
}

#[test]
fn a_standalone_backup_that_cannot_be_staged_reports_the_create_stage() {
    let fixture = Fixture::new();
    let backup_path = fixture.path("absent-directory").join("target.yaml.bak");

    let error = publish_verified_backup(VerifiedBackup::new(&backup_path, b"the original"))
        .expect_err("the backup cannot be staged");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(error.path(), backup_path);
}

#[test]
fn splitting_the_sequence_yields_the_same_bytes_as_the_combined_operation() {
    let fixture = Fixture::new();
    let target = fixture.seed("target.yaml", b"the original");
    let backup_path = fixture.path("target.yaml.bak");

    // What a caller with a policy check in the middle does: verify the backup,
    // decide, then replace. The observable result must match the welded form.
    let published_backup =
        publish_verified_backup(VerifiedBackup::new(&backup_path, b"the original"))
            .expect("standalone verified backup");
    let replacement = publish(&target, b"the replacement", &LockPolicy::none())
        .expect("replacement after the caller's own policy check");

    assert_eq!(fixture.read("target.yaml.bak"), b"the original");
    assert_eq!(fixture.read("target.yaml"), b"the replacement");
    assert_eq!(
        published_backup.identity(),
        &crate::ContentIdentity::from_bytes(b"the original")
    );
    assert_eq!(
        replacement.identity(),
        &crate::ContentIdentity::from_bytes(b"the replacement")
    );
    assert!(staging_artifacts(fixture.root()).is_empty());
}

// ---------------------------------------------------------------------------
// install_verified
// ---------------------------------------------------------------------------

#[test]
fn a_verified_install_over_an_absent_target_creates_no_rollback_generation() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"the delivered payload");

    let install = install_verified(
        &target,
        &staged,
        &digest_of(b"the delivered payload"),
        &LockPolicy::none(),
    )
    .expect("install over an absent target");

    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"the delivered payload");
    assert!(
        !install.created_rollback_generation(),
        "there was no target to preserve"
    );
    assert!(!rollback_generation_path(&target).exists());
    assert!(!staged.exists(), "the staged file is moved, not copied");
}

#[test]
fn a_verified_install_preserves_the_replaced_target_as_a_rollback_generation() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"the installed generation");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"the delivered payload");

    let install = install_verified(
        &target,
        &staged,
        &digest_of(b"the delivered payload"),
        &LockPolicy::none(),
    )
    .expect("install over an existing target");

    assert!(install.created_rollback_generation());
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"the delivered payload");
    assert_eq!(
        std::fs::read(rollback_generation_path(&target)).expect("the rollback generation"),
        b"the installed generation"
    );
}

#[test]
fn a_verified_install_keeps_exactly_one_rollback_generation() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"generation two");
    fixture.seed("CLASSIC Main.yaml.prev", b"generation zero");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"generation three");

    let _install = install_verified(
        &target,
        &staged,
        &digest_of(b"generation three"),
        &LockPolicy::none(),
    )
    .expect("install over an existing rollback generation");

    assert_eq!(
        fixture.read("CLASSIC Main.yaml.prev"),
        b"generation two",
        "the rollback generation holds the version installed immediately before"
    );
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"generation three");
}

#[test]
fn a_verified_install_attests_the_bytes_it_installed() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"the delivered payload");

    let install = install_verified(
        &target,
        &staged,
        &digest_of(b"the delivered payload"),
        &LockPolicy::none(),
    )
    .expect("install");

    assert_eq!(
        install.identity(),
        &ContentIdentity::from_bytes(b"the delivered payload")
    );
    assert_eq!(install.identity().byte_len(), 21);
}

#[test]
fn a_verified_install_accepts_an_expected_digest_in_any_letter_case() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"the delivered payload");

    let _install = install_verified(
        &target,
        &staged,
        &digest_of(b"the delivered payload").to_uppercase(),
        &LockPolicy::none(),
    )
    .expect("an uppercase manifest digest is the same digest");

    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"the delivered payload");
}

#[test]
fn a_digest_mismatch_deletes_the_staged_file_and_preserves_every_existing_file() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"keep the installed bytes");
    fixture.seed("CLASSIC Main.yaml.prev", b"keep the rollback generation");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"the tampered payload");

    let error = install_verified(
        &target,
        &staged,
        &digest_of(b"the payload the manifest promised"),
        &LockPolicy::none(),
    )
    .expect_err("a digest mismatch must abort the install");

    match error {
        PublicationError::DigestMismatch {
            path,
            expected,
            actual,
        } => {
            assert_eq!(path, staged);
            assert_eq!(expected, digest_of(b"the payload the manifest promised"));
            assert_eq!(actual, ContentIdentity::from_bytes(b"the tampered payload"));
        }
        other => panic!("expected a digest mismatch, got {other:?}"),
    }

    assert!(
        !staged.exists(),
        "bytes that failed verification must not survive beside the target"
    );
    assert_eq!(
        fixture.read("CLASSIC Main.yaml"),
        b"keep the installed bytes"
    );
    assert_eq!(
        fixture.read("CLASSIC Main.yaml.prev"),
        b"keep the rollback generation"
    );
}

#[test]
fn a_staged_file_that_cannot_be_read_is_reported_without_touching_the_target() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"the installed bytes");
    let staged = fixture.path("CLASSIC Main.yaml.new");

    let error = install_verified(
        &target,
        &staged,
        &digest_of(b"anything"),
        &LockPolicy::none(),
    )
    .expect_err("an absent staged file cannot be verified");

    assert!(matches!(error, PublicationError::StagedUnreadable { .. }));
    assert_eq!(error.path(), staged);
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"the installed bytes");
    assert!(!rollback_generation_path(&target).exists());
}

#[test]
fn a_verified_install_of_a_caller_written_file_needs_no_synchronization_from_the_caller() {
    use std::io::Write as _;

    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.path("CLASSIC Main.yaml.new");

    // The shape an async downloader produces: open, write, drop — user-space
    // buffers drained, nothing pushed to the durability barrier. Owning that
    // synchronization is why the staged file is adopted rather than trusted.
    {
        let mut file = std::fs::File::create(&staged).expect("creating the staged file");
        file.write_all(b"the downloaded payload")
            .expect("writing the staged file");
    }

    let _install = install_verified(
        &target,
        &staged,
        &digest_of(b"the downloaded payload"),
        &LockPolicy::none(),
    )
    .expect("install of an unsynchronized staged file");

    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"the downloaded payload");
}

#[test]
fn a_verified_install_always_reports_a_durability_outcome() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"payload");

    let install = install_verified(
        &target,
        &staged,
        &digest_of(b"payload"),
        &LockPolicy::none(),
    )
    .expect("install");

    assert!(install.durability().is_durable());
    assert!(install.into_durability().is_durable());
}

#[test]
fn a_verified_install_reports_an_uncertain_barrier_rather_than_failing() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let staged = fixture.seed("CLASSIC Main.yaml.new", b"payload");

    let install = {
        let _fault = fault::fail_directory_sync();
        install_verified(
            &target,
            &staged,
            &digest_of(b"payload"),
            &LockPolicy::none(),
        )
        .expect("an uncertain barrier is a value, not a failure")
    };

    assert_eq!(
        fixture.read("CLASSIC Main.yaml"),
        b"payload",
        "the bytes are visible even when the namespace entry is unconfirmed"
    );
    assert!(matches!(install.durability(), Durability::Unknown(_)));
    assert_eq!(
        install
            .durability()
            .unknown_source()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::PermissionDenied)
    );
}

#[test]
fn a_verified_install_takes_and_releases_the_requested_sibling_lock() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    let policy = LockPolicy::sibling(".install.lock");

    let first = fixture.seed("CLASSIC Main.yaml.a", b"first payload");
    let _first = install_verified(&target, &first, &digest_of(b"first payload"), &policy)
        .expect("first install");
    let second = fixture.seed("CLASSIC Main.yaml.b", b"second payload");
    let _second = install_verified(&target, &second, &digest_of(b"second payload"), &policy)
        .expect("the second install must not block on a released lock");

    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"second payload");
    assert!(
        policy
            .lock_path(&target)
            .expect("sibling lock path")
            .exists()
    );
}

#[test]
fn the_rollback_generation_path_is_a_sibling_of_the_whole_target_name() {
    let target = Path::new("cache").join("CLASSIC Main.yaml");

    assert_eq!(
        rollback_generation_path(&target),
        Path::new("cache").join("CLASSIC Main.yaml.prev"),
        "the suffix appends to the full name, never replacing the extension"
    );
}

#[test]
fn no_publication_operation_can_produce_a_rollback_generation() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Ignore.yaml", b"the malformed original");
    let absent_target = fixture.path("CLASSIC Ignore Created.yaml");
    let backup_path = fixture.path("CLASSIC Ignore.yaml.bak");
    let standalone_backup_path = fixture.path("CLASSIC Ignore.yaml.standalone.bak");

    let _created = publish_if_absent(&absent_target, b"seeded defaults", &LockPolicy::none())
        .expect("no-clobber creation");
    let _existing = publish_if_absent(&target, b"ignored defaults", &LockPolicy::none())
        .expect("no-clobber existing check");
    let _replacement =
        publish(&target, b"the defaults", &LockPolicy::none()).expect("plain publication");
    let _staged = stage(&target, b"the staged defaults")
        .expect("staging")
        .publish()
        .expect("staged publication");
    let _standalone_backup = publish_verified_backup(VerifiedBackup::new(
        &standalone_backup_path,
        b"the staged defaults",
    ))
    .expect("standalone verified backup");
    let _backed = publish_with_verified_backup(
        &target,
        b"the defaults again",
        VerifiedBackup::new(&backup_path, b"the staged defaults"),
        &LockPolicy::none(),
    )
    .expect("verified-backup publication");

    // ADR-0006 prohibits creating a rollback generation for Local Ignore YAML
    // Data. That holds because the operations that path uses cannot express
    // one, not because the caller remembers not to ask.
    assert!(
        !rollback_generation_path(&absent_target).exists(),
        "publish_if_absent must never create a rollback generation"
    );
    assert!(
        !rollback_generation_path(&target).exists(),
        "only install_verified may create a rollback generation"
    );
    assert!(
        !rollback_generation_path(&backup_path).exists(),
        "verified backup publication must never create a rollback generation"
    );
    assert!(
        !rollback_generation_path(&standalone_backup_path).exists(),
        "standalone verified backup must never create a rollback generation"
    );

    // Structural guard: the `.prev` string literal is defined in exactly one
    // place in `publication.rs` (`ROLLBACK_GENERATION_SUFFIX`).
    let source = include_str!("publication.rs");
    assert_eq!(
        source.matches("\".prev\"").count(),
        1,
        "`.prev` literal must appear only at ROLLBACK_GENERATION_SUFFIX"
    );
}

// ---------------------------------------------------------------------------
// rollback_installed
// ---------------------------------------------------------------------------

#[test]
fn rollback_installed_returns_no_previous_version_without_modifying_disk_when_prev_is_absent() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"only installed copy");

    let outcome = rollback_installed(&target, &LockPolicy::none())
        .expect("rollback without .prev should succeed as NoPreviousVersion");

    assert!(matches!(outcome, Rollback::NoPreviousVersion));
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"only installed copy");
    assert!(!rollback_generation_path(&target).exists());
    assert!(!fixture.path("CLASSIC Main.yaml.rollback.tmp").exists());

    // Also when neither target nor .prev exists, nothing is created.
    let absent = fixture.path("CLASSIC Fallout4.yaml");
    let absent_outcome = rollback_installed(&absent, &LockPolicy::none())
        .expect("rollback of absent target without .prev should return NoPreviousVersion");
    assert!(matches!(absent_outcome, Rollback::NoPreviousVersion));
    assert!(!absent.exists());
    assert!(!rollback_generation_path(&absent).exists());
}

#[test]
fn rollback_installed_swaps_target_and_prev_and_reports_durability() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"current generation");
    fixture.seed("CLASSIC Main.yaml.prev", b"previous generation");

    let Rollback::RolledBack(first) =
        rollback_installed(&target, &LockPolicy::none()).expect("rollback swap")
    else {
        panic!("expected Rollback::RolledBack");
    };

    assert!(first.durability().is_durable());
    assert!(first.into_durability().is_durable());
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"previous generation");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"current generation");
    assert!(
        !fixture.path("CLASSIC Main.yaml.rollback.tmp").exists(),
        "rollback scratch file must not remain after swap"
    );

    // A second rollback swaps the pair back cleanly.
    let Rollback::RolledBack(second) =
        rollback_installed(&target, &LockPolicy::none()).expect("second rollback swap")
    else {
        panic!("expected Rollback::RolledBack on second swap");
    };

    assert!(second.into_durability().is_durable());
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"current generation");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"previous generation");
    assert!(!fixture.path("CLASSIC Main.yaml.rollback.tmp").exists());
}

#[test]
fn rollback_installed_promotes_prev_when_target_is_absent() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Main.yaml");
    fixture.seed("CLASSIC Main.yaml.prev", b"interrupted install previous");

    let Rollback::RolledBack(outcome) =
        rollback_installed(&target, &LockPolicy::none()).expect("absent-target promotion")
    else {
        panic!("expected Rollback::RolledBack when promoting .prev");
    };

    assert!(outcome.durability().is_durable());
    assert!(outcome.into_durability().is_durable());
    assert_eq!(
        fixture.read("CLASSIC Main.yaml"),
        b"interrupted install previous"
    );
    assert!(
        !rollback_generation_path(&target).exists(),
        "promoting .prev moves it onto target without leaving .prev behind"
    );
}

#[test]
fn rollback_installed_recovers_from_stale_rollback_tmp_file() {
    // Case 1: both target and .prev exist alongside a leftover .rollback.tmp.
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"current");
    fixture.seed("CLASSIC Main.yaml.prev", b"previous");
    let stale_scratch = fixture.seed("CLASSIC Main.yaml.rollback.tmp", b"stale leftover");

    let Rollback::RolledBack(outcome) = rollback_installed(&target, &LockPolicy::none())
        .expect("rollback must clear stale .rollback.tmp before swapping")
    else {
        panic!("expected Rollback::RolledBack");
    };
    assert!(outcome.into_durability().is_durable());
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"previous");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"current");
    assert!(!stale_scratch.exists());

    // Case 2: prior swap was interrupted after moving target -> .rollback.tmp,
    // leaving target absent, .prev present, and .rollback.tmp stale.
    let interrupted = Fixture::new();
    let target2 = interrupted.path("CLASSIC Fallout4.yaml");
    interrupted.seed("CLASSIC Fallout4.yaml.prev", b"previous generation");
    let stale_scratch2 = interrupted.seed("CLASSIC Fallout4.yaml.rollback.tmp", b"interrupted target");

    let Rollback::RolledBack(outcome2) = rollback_installed(&target2, &LockPolicy::none())
        .expect("rollback must clean up stale .rollback.tmp when promoting .prev")
    else {
        panic!("expected Rollback::RolledBack");
    };
    assert!(outcome2.into_durability().is_durable());
    assert_eq!(
        interrupted.read("CLASSIC Fallout4.yaml"),
        b"previous generation"
    );
    assert!(!rollback_generation_path(&target2).exists());
    assert!(
        !stale_scratch2.exists(),
        "stale .rollback.tmp from an interrupted swap must be removed"
    );
}

#[test]
fn rollback_installed_reports_uncertain_durability_rather_than_failing() {
    // Swap case
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"current");
    fixture.seed("CLASSIC Main.yaml.prev", b"previous");

    let Rollback::RolledBack(swapped) = ({
        let _fault = fault::fail_directory_sync();
        rollback_installed(&target, &LockPolicy::none())
            .expect("an uncertain barrier during swap is a value, not an error")
    }) else {
        panic!("expected Rollback::RolledBack");
    };
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"previous");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"current");
    assert!(matches!(swapped.durability(), Durability::Unknown(_)));
    assert_eq!(
        swapped
            .into_durability()
            .unknown_source()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::PermissionDenied)
    );

    // Absent-target promotion case
    let promoted_fixture = Fixture::new();
    let absent_target = promoted_fixture.path("CLASSIC Fallout4.yaml");
    promoted_fixture.seed("CLASSIC Fallout4.yaml.prev", b"previous only");

    let Rollback::RolledBack(promoted) = ({
        let _fault = fault::fail_directory_sync();
        rollback_installed(&absent_target, &LockPolicy::none())
            .expect("an uncertain barrier during promotion is a value, not an error")
    }) else {
        panic!("expected Rollback::RolledBack");
    };
    assert_eq!(
        promoted_fixture.read("CLASSIC Fallout4.yaml"),
        b"previous only"
    );
    assert!(!rollback_generation_path(&absent_target).exists());
    assert!(matches!(promoted.durability(), Durability::Unknown(_)));
}

#[test]
fn rollback_installed_takes_and_releases_the_requested_sibling_lock() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"v2");
    fixture.seed("CLASSIC Main.yaml.prev", b"v1");
    let policy = LockPolicy::sibling(".install.lock");

    let _first = rollback_installed(&target, &policy).expect("first rollback");
    let _second = rollback_installed(&target, &policy)
        .expect("second rollback must not block on a released lock");

    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"v2");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"v1");
    assert!(
        policy
            .lock_path(&target)
            .expect("sibling lock path")
            .exists()
    );

    let missing_dir_target = fixture.path("missing-dir").join("CLASSIC Main.yaml");
    let lock_error = rollback_installed(&missing_dir_target, &policy)
        .expect_err("missing lock parent directory must surface as LockOpen");
    assert!(matches!(lock_error, PublicationError::LockOpen { .. }));
}

#[test]
fn rollback_installed_serializes_against_install_verified_under_the_same_lock() {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"V2");
    let prev = fixture.seed("CLASSIC Main.yaml.prev", b"V1");
    let staged = fixture.seed("CLASSIC Main.yaml.tmp.V3", b"V3");
    let policy = LockPolicy::sibling(".install.lock");

    let barrier = Arc::new(Barrier::new(2));

    let barrier_install = Arc::clone(&barrier);
    let target_install = target.clone();
    let policy_install = policy.clone();
    let handle_install = thread::spawn(move || {
        let digest = digest_of(b"V3");
        barrier_install.wait();
        install_verified(&target_install, &staged, &digest, &policy_install)
    });

    let barrier_rollback = Arc::clone(&barrier);
    let target_rollback = target.clone();
    let policy_rollback = policy.clone();
    let handle_rollback = thread::spawn(move || {
        barrier_rollback.wait();
        rollback_installed(&target_rollback, &policy_rollback)
    });

    let install_result = handle_install.join().expect("install thread");
    let rollback_result = handle_rollback.join().expect("rollback thread");

    assert!(install_result.is_ok(), "install failed: {install_result:?}");
    assert!(
        rollback_result.is_ok(),
        "rollback failed: {rollback_result:?}"
    );

    // Either install ran first (target=V2, .prev=V3) or rollback ran first (target=V3, .prev=V1).
    let final_target = std::fs::read(&target).expect("final target");
    let final_prev = std::fs::read(&prev).expect("final .prev");
    let pair = (final_target.as_slice(), final_prev.as_slice());
    assert!(
        pair == (b"V2".as_slice(), b"V3".as_slice())
            || pair == (b"V3".as_slice(), b"V1".as_slice()),
        "expected serialized install/rollback pair, got target={:?}, prev={:?}",
        String::from_utf8_lossy(&final_target),
        String::from_utf8_lossy(&final_prev)
    );
}

#[test]
fn rollback_installed_reports_publish_stage_failure_when_stale_scratch_cannot_be_removed() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Main.yaml", b"current");
    fixture.seed("CLASSIC Main.yaml.prev", b"previous");
    let blocking_dir = fixture.path("CLASSIC Main.yaml.rollback.tmp");
    std::fs::create_dir(&blocking_dir).expect("create blocking directory at scratch path");

    let error = rollback_installed(&target, &LockPolicy::none())
        .expect_err("a directory at the scratch path cannot be removed with remove_file");

    assert_eq!(error.stage(), Some(PublicationStage::Publish));
    assert_eq!(error.path(), blocking_dir);
    assert_eq!(fixture.read("CLASSIC Main.yaml"), b"current");
    assert_eq!(fixture.read("CLASSIC Main.yaml.prev"), b"previous");
}

// ---------------------------------------------------------------------------
// publish_if_absent
// ---------------------------------------------------------------------------

#[test]
fn publish_if_absent_creates_an_absent_target_and_reports_identity_and_durability() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");

    let outcome = publish_if_absent(&target, b"seeded defaults", &LockPolicy::none())
        .expect("no-clobber creation into an absent path");

    let PublishIfAbsent::Published(publication) = outcome else {
        panic!("expected Published for an absent target");
    };
    assert_eq!(fixture.read("CLASSIC Ignore.yaml"), b"seeded defaults");
    assert_eq!(
        publication.identity(),
        &ContentIdentity::from_bytes(b"seeded defaults")
    );
    assert!(publication.durability().is_durable());
    assert!(publication.into_durability().is_durable());
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "the staging file must be consumed by publication"
    );
}

#[test]
fn publish_if_absent_does_not_clobber_an_existing_target_and_cleans_up_staging() {
    let fixture = Fixture::new();
    let target = fixture.seed("CLASSIC Ignore.yaml", b"existing winner");

    let outcome = publish_if_absent(&target, b"losing defaults", &LockPolicy::none())
        .expect("an existing target is an expected AlreadyExists outcome");

    assert!(
        matches!(outcome, PublishIfAbsent::AlreadyExists),
        "expected AlreadyExists, got {outcome:?}"
    );
    assert_eq!(
        fixture.read("CLASSIC Ignore.yaml"),
        b"existing winner",
        "existing content must never be clobbered"
    );
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "the losing staging file must be cleaned up best-effort"
    );
}

#[test]
fn publish_if_absent_concurrent_creators_preserve_one_winner_without_leftover_staging() {
    use std::sync::{Arc, Barrier};

    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");
    let payloads: [&'static [u8]; 4] = [
        b"winner-candidate-one",
        b"winner-candidate-two",
        b"winner-candidate-three",
        b"winner-candidate-four",
    ];
    let barrier = Arc::new(Barrier::new(payloads.len()));

    let handles: Vec<_> = payloads
        .into_iter()
        .map(|payload| {
            let target = target.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                let outcome = publish_if_absent(&target, payload, &LockPolicy::none())
                    .expect("concurrent no-clobber creator must not fail");
                (payload, outcome)
            })
        })
        .collect();

    let mut published_winners = Vec::new();
    let mut already_exists_count = 0usize;
    for handle in handles {
        let (payload, outcome) = handle.join().expect("creator thread must not panic");
        match outcome {
            PublishIfAbsent::Published(publication) => {
                assert_eq!(publication.identity(), &ContentIdentity::from_bytes(payload));
                assert!(publication.into_durability().is_durable());
                published_winners.push(payload);
            }
            PublishIfAbsent::AlreadyExists => {
                already_exists_count += 1;
            }
        }
    }

    assert_eq!(
        published_winners.len(),
        1,
        "exactly one concurrent creator must win"
    );
    assert_eq!(
        already_exists_count,
        payloads.len() - 1,
        "every other concurrent creator must observe AlreadyExists"
    );
    assert_eq!(
        fixture.read("CLASSIC Ignore.yaml"),
        published_winners[0],
        "on-disk bytes must match the winning creator verbatim"
    );
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "all losing creators must clean up their staging files"
    );
}

#[test]
fn publish_if_absent_reports_create_stage_error_when_parent_is_missing() {
    let fixture = Fixture::new();
    let target = fixture.path("missing-parent").join("CLASSIC Ignore.yaml");

    let error = publish_if_absent(&target, b"seeded", &LockPolicy::none())
        .expect_err("a missing parent directory cannot hold a staging file");

    assert_eq!(error.stage(), Some(PublicationStage::Create));
    assert_eq!(error.path(), target);
    assert_eq!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::NotFound)
    );
}

#[test]
fn publish_if_absent_cleans_up_staging_artifact_when_publish_step_fails() {
    let fixture = Fixture::new();
    // Staging uses a short unique prefix in `fixture.root()`, so Create/Write/Flush/Sync all
    // succeed while moving onto an overlong filename fails at the Publish stage on both Windows
    // and Unix without returning AlreadyExists.
    let target = fixture.path(&"a".repeat(300));

    let error = publish_if_absent(&target, b"seeded", &LockPolicy::none())
        .expect_err("an overlong target filename must fail at the publish stage");

    assert_eq!(error.stage(), Some(PublicationStage::Publish));
    assert_eq!(error.path(), target);
    assert_ne!(
        error.io_source().map(std::io::Error::kind),
        Some(std::io::ErrorKind::AlreadyExists)
    );
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "a failed publish step must remove its staging file best-effort"
    );
}

#[test]
fn publish_if_absent_reports_uncertain_durability_without_failing() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");

    let _fault = fault::fail_directory_sync();
    let outcome = publish_if_absent(&target, b"seeded", &LockPolicy::none())
        .expect("uncertain namespace durability is reported as data, not an error");

    let PublishIfAbsent::Published(publication) = outcome else {
        panic!("expected Published when target was absent");
    };
    assert_eq!(fixture.read("CLASSIC Ignore.yaml"), b"seeded");
    assert!(matches!(publication.durability(), Durability::Unknown(_)));
    assert_eq!(
        publication
            .durability()
            .unknown_source()
            .map(std::io::Error::kind),
        Some(std::io::ErrorKind::PermissionDenied)
    );
}

#[test]
fn publish_if_absent_takes_and_releases_the_requested_lock() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");
    let policy = LockPolicy::sibling(".create.lock");

    let first = publish_if_absent(&target, b"first", &policy).expect("first creation");
    assert!(matches!(first, PublishIfAbsent::Published(_)));

    let second = publish_if_absent(&target, b"second", &policy)
        .expect("second creation must not block on a released lock");
    assert!(matches!(second, PublishIfAbsent::AlreadyExists));
    assert_eq!(fixture.read("CLASSIC Ignore.yaml"), b"first");
    assert!(
        policy
            .lock_path(&target)
            .expect("sibling lock path")
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn publish_if_absent_falls_back_to_create_new_when_unix_atomic_move_is_unsupported() {
    let fixture = Fixture::new();
    let target = fixture.path("CLASSIC Ignore.yaml");

    let _fault = fault::fail_unix_atomic_move();
    let first = publish_if_absent(&target, b"fallback winner", &LockPolicy::none())
        .expect("Unix create_new fallback should publish into an absent target");
    let PublishIfAbsent::Published(publication) = first else {
        panic!("expected Published from Unix create_new fallback");
    };
    assert_eq!(fixture.read("CLASSIC Ignore.yaml"), b"fallback winner");
    assert_eq!(
        publication.identity(),
        &ContentIdentity::from_bytes(b"fallback winner")
    );
    assert!(publication.into_durability().is_durable());
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "Unix create_new fallback must remove the staging file after publishing"
    );

    let second = publish_if_absent(&target, b"fallback loser", &LockPolicy::none())
        .expect("Unix create_new fallback must treat an existing target as AlreadyExists");
    assert!(matches!(second, PublishIfAbsent::AlreadyExists));
    assert_eq!(
        fixture.read("CLASSIC Ignore.yaml"),
        b"fallback winner",
        "Unix create_new fallback must not clobber an existing file"
    );
    assert!(
        staging_artifacts(fixture.root()).is_empty(),
        "Unix create_new fallback must clean up the staging file on AlreadyExists"
    );
}
