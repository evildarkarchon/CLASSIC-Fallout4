//! Explicit, conflict-safe publication and restoration of approved User Settings migrations.

use crate::commit::{acquire_commit_lock, format_publication_error};
use crate::{MigrationEndpoint, Revision, SourceLocation, UserSettings, UserSettingsMigrationPlan};
use classic_durable_publication as durable_publication;
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::{Path, PathBuf};

const CANONICAL_RELATIVE_PATH: &str = "CLASSIC Settings.yaml";
const LEGACY_RELATIVE_PATH: &str = "CLASSIC Data/CLASSIC Settings.yaml";
const BACKUP_RELATIVE_DIRECTORY: &str = "CLASSIC Backup/User Settings/Migrations";

/// Result of explicitly applying an approved User Settings migration plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsMigrationApplyOutcome {
    /// The backup was verified and the migrated document was published and reopened.
    Applied(UserSettingsMigrationReceipt),
    /// The opened source changed after planning, so migration did not begin.
    Conflict {
        /// Revision against which the caller approved the plan.
        expected_revision: Revision,
        /// Revision found after acquiring cross-process coordination.
        actual_revision: Revision,
    },
}

/// Result of explicitly restoring a successfully applied User Settings migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsMigrationRestoreOutcome {
    /// The verified backup was atomically republished and reopened at this revision.
    Restored {
        /// SHA-256 revision of the byte-exact restored document.
        revision: Revision,
    },
    /// The migrated document changed after apply, so restore did not overwrite it.
    Conflict {
        /// Revision produced and verified by the successful migration.
        expected_revision: Revision,
        /// Revision found after acquiring cross-process coordination.
        actual_revision: Revision,
    },
}

/// Verified record of one successfully applied User Settings migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettingsMigrationReceipt {
    source_path: PathBuf,
    destination_path: PathBuf,
    backup_path: PathBuf,
    source: MigrationEndpoint,
    target: MigrationEndpoint,
    backup_revision: Revision,
    published_revision: Revision,
}

impl UserSettingsMigrationReceipt {
    /// Returns the document path selected when the migration was planned and applied.
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    /// Returns the canonical path at which the migrated document was published.
    pub fn destination_path(&self) -> &Path {
        &self.destination_path
    }

    /// Returns the retained, byte-exact backup path verified before publication.
    pub fn backup_path(&self) -> &Path {
        &self.backup_path
    }

    /// Returns the source version/location endpoint recorded by the approved plan.
    pub const fn source(&self) -> &MigrationEndpoint {
        &self.source
    }

    /// Returns the destination version/location endpoint recorded by the approved plan.
    pub const fn target(&self) -> &MigrationEndpoint {
        &self.target
    }

    /// Returns the exact-byte revision attested by the retained backup.
    pub const fn backup_revision(&self) -> &Revision {
        &self.backup_revision
    }

    /// Returns the exact-byte revision verified by reopening after publication.
    pub const fn published_revision(&self) -> &Revision {
        &self.published_revision
    }

    /// Explicitly restores this migration's retained, verified backup.
    ///
    /// Restore reacquires the same User Settings lock, refuses a stale migrated revision, rereads
    /// and verifies the retained backup, atomically republishes it, and reopens the restored
    /// document before reporting success.
    pub fn restore(
        &self,
        classic_root: impl AsRef<Path>,
    ) -> Result<UserSettingsMigrationRestoreOutcome, UserSettingsMigrationError> {
        let classic_root = classic_root.as_ref();
        let expected_source = path_for_location(classic_root, self.source.location())?;
        let expected_destination = classic_root.join(CANONICAL_RELATIVE_PATH);
        if self.source_path != expected_source || self.destination_path != expected_destination {
            return Err(UserSettingsMigrationError::new(
                "migration_restore_root_mismatch",
                "the restore root does not match the root recorded by this migration receipt",
            ));
        }
        let _lock = acquire_commit_lock(&self.destination_path).map_err(map_lock_error)?;
        let latest = UserSettings::open(classic_root);
        if latest.revision() != &self.published_revision
            || latest.source().location() != self.target.location()
        {
            return Ok(UserSettingsMigrationRestoreOutcome::Conflict {
                expected_revision: self.published_revision.clone(),
                actual_revision: latest.revision().clone(),
            });
        }

        let backup_bytes = std::fs::read(&self.backup_path).map_err(|error| {
            UserSettingsMigrationError::new(
                "migration_restore_backup_read_failed",
                format!("could not read {}: {error}", self.backup_path.display()),
            )
        })?;
        let restored_revision = content_revision(&backup_bytes);
        if restored_revision != self.backup_revision {
            return Err(UserSettingsMigrationError::new(
                "migration_restore_backup_verify_failed",
                format!(
                    "retained backup {} no longer matches its verified revision",
                    self.backup_path.display()
                ),
            ));
        }

        let migrated_bytes = latest.original_bytes().ok_or_else(|| {
            UserSettingsMigrationError::new(
                "migration_restore_source_unavailable",
                "the migrated document had no retained bytes while the restore lock was held",
            )
        })?;
        if self.source.location() == SourceLocation::Legacy {
            let legacy_revision = revision_at_path(&self.source_path)?;
            if legacy_revision != self.backup_revision {
                return Ok(UserSettingsMigrationRestoreOutcome::Conflict {
                    expected_revision: self.backup_revision.clone(),
                    actual_revision: legacy_revision,
                });
            }
        }

        let restored = durable_publication::publish(
            &self.source_path,
            &backup_bytes,
            &durable_publication::LockPolicy::none(),
        )
        .map_err(|error| map_restore_publication_error(&error))?;
        let _restore_durability = restored.into_durability();
        if self.source.location() == SourceLocation::Legacy {
            std::fs::remove_file(&self.destination_path).map_err(|error| {
                UserSettingsMigrationError::new(
                    "migration_restore_remove_destination_failed",
                    format!(
                        "could not retire migrated document {}: {error}",
                        self.destination_path.display()
                    ),
                )
            })?;
        }

        #[cfg(test)]
        fault::after_restore_publish();

        let reopened = UserSettings::open(classic_root);
        if reopened.revision() != &restored_revision
            || reopened.source().location() != self.source.location()
            || reopened.original_bytes() != Some(backup_bytes.as_slice())
        {
            let verification = UserSettingsMigrationError::new(
                "migration_restore_reopen_verify_failed",
                format!(
                    "restored User Settings at {} did not reopen as the verified backup",
                    self.source_path.display()
                ),
            );
            return Err(rollback_after_failed_verification(
                classic_root,
                &self.destination_path,
                migrated_bytes,
                &self.published_revision,
                self.target.location(),
                verification,
            ));
        }

        Ok(UserSettingsMigrationRestoreOutcome::Restored {
            revision: restored_revision,
        })
    }
}

/// Operational failure encountered while applying or restoring a User Settings migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettingsMigrationError {
    code: &'static str,
    message: String,
}

impl UserSettingsMigrationError {
    /// Builds one stage-specific migration persistence failure.
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Returns the stable programmatic category for this failure.
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// Returns human-readable context for the failed persistence stage.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for UserSettingsMigrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for UserSettingsMigrationError {}

impl UserSettingsMigrationPlan {
    /// Explicitly applies this caller-approved plan under User Settings coordination.
    ///
    /// The operation reopens and compares the planned revision before creating any backup,
    /// retains and rereads a byte-exact backup, atomically publishes the proposed bytes, and
    /// reopens the document before returning an [`UserSettingsMigrationReceipt`].
    pub fn apply(
        &self,
        classic_root: impl AsRef<Path>,
    ) -> Result<UserSettingsMigrationApplyOutcome, UserSettingsMigrationError> {
        let classic_root = classic_root.as_ref();
        if !self.persistence_attested {
            return Err(UserSettingsMigrationError::new(
                "migration_plan_unattested",
                "review-only reconstructed plans cannot authorize migration persistence",
            ));
        }
        if self.target().location() != SourceLocation::Canonical {
            return Err(UserSettingsMigrationError::new(
                "migration_plan_direction_unsupported",
                "inverse review plans cannot be applied; restore requires a verified receipt",
            ));
        }
        let destination_path = classic_root.join(CANONICAL_RELATIVE_PATH);
        let _lock = acquire_commit_lock(&destination_path).map_err(map_lock_error)?;
        let latest = UserSettings::open(classic_root);
        if latest.revision() != self.base_revision()
            || latest.source().location() != self.source().location()
        {
            return Ok(UserSettingsMigrationApplyOutcome::Conflict {
                expected_revision: self.base_revision().clone(),
                actual_revision: latest.revision().clone(),
            });
        }

        let source_path = path_for_location(classic_root, self.source().location())?;
        let backup_path = backup_path(classic_root, self.original_bytes());
        let backup_parent = backup_path.parent().ok_or_else(|| {
            UserSettingsMigrationError::new(
                "migration_backup_directory_failed",
                format!("backup path has no parent: {}", backup_path.display()),
            )
        })?;
        std::fs::create_dir_all(backup_parent).map_err(|error| {
            UserSettingsMigrationError::new(
                "migration_backup_directory_failed",
                format!("could not create {}: {error}", backup_parent.display()),
            )
        })?;
        let published_backup = durable_publication::publish_verified_backup(
            durable_publication::VerifiedBackup::content_addressed(
                &backup_path,
                self.original_bytes(),
            ),
        )
        .map_err(|error| map_backup_publication_error(&error))?;

        let backup_durability = {
            #[cfg(test)]
            if fault::backup_durability_unknown() {
                durable_publication::Durability::Unknown(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "injected migration backup directory synchronization failure",
                ))
            } else {
                published_backup.into_durability()
            }
            #[cfg(not(test))]
            published_backup.into_durability()
        };
        if let durable_publication::Durability::Unknown(source) = backup_durability {
            return Err(UserSettingsMigrationError::new(
                "migration_backup_sync_failed",
                format!(
                    "durable backup synchronization unconfirmed for {}: {source}",
                    backup_path.display()
                ),
            ));
        }

        let published = durable_publication::publish(
            &destination_path,
            self.proposed_bytes(),
            &durable_publication::LockPolicy::none(),
        )
        .map_err(|error| map_publish_publication_error(&error))?;
        let _publish_durability = published.into_durability();

        #[cfg(test)]
        fault::after_publish_destination();

        let published_revision = content_revision(self.proposed_bytes());
        let reopened = UserSettings::open(classic_root);
        if reopened.revision() != &published_revision
            || reopened.source().location() != self.target().location()
            || reopened.original_bytes() != Some(self.proposed_bytes())
        {
            let verification = UserSettingsMigrationError::new(
                "migration_reopen_verify_failed",
                format!(
                    "published User Settings at {} did not reopen as the approved plan",
                    destination_path.display()
                ),
            );
            return Err(rollback_after_failed_apply_verification(
                classic_root,
                &destination_path,
                self.source().location(),
                self.original_bytes(),
                self.base_revision(),
                verification,
            ));
        }

        Ok(UserSettingsMigrationApplyOutcome::Applied(
            UserSettingsMigrationReceipt {
                source_path,
                destination_path,
                backup_path,
                source: *self.source(),
                target: *self.target(),
                backup_revision: self.base_revision().clone(),
                published_revision,
            },
        ))
    }
}

/// Resolves one supported migration endpoint to its concrete root-relative path.
fn path_for_location(
    classic_root: &Path,
    location: SourceLocation,
) -> Result<PathBuf, UserSettingsMigrationError> {
    match location {
        SourceLocation::Canonical => Ok(classic_root.join(CANONICAL_RELATIVE_PATH)),
        SourceLocation::Legacy => Ok(classic_root.join(LEGACY_RELATIVE_PATH)),
        SourceLocation::Missing => Err(UserSettingsMigrationError::new(
            "migration_source_unavailable",
            "a migration plan cannot originate from a missing document",
        )),
    }
}

/// Returns the content-addressed retained backup path for exact source bytes.
fn backup_path(classic_root: &Path, bytes: &[u8]) -> PathBuf {
    let digest = Sha256::digest(bytes);
    let name = format!("{}.yaml", hex_digest(&digest));
    classic_root.join(BACKUP_RELATIVE_DIRECTORY).join(name)
}

/// Converts exact bytes into the crate's content-derived revision.
fn content_revision(bytes: &[u8]) -> Revision {
    Revision::ContentSha256(Sha256::digest(bytes).into())
}

/// Reads the exact-byte revision at one path without changing User Settings discovery precedence.
fn revision_at_path(path: &Path) -> Result<Revision, UserSettingsMigrationError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(content_revision(&bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Revision::Missing),
        Err(error) => Err(UserSettingsMigrationError::new(
            "migration_restore_source_read_failed",
            format!("could not read {}: {error}", path.display()),
        )),
    }
}

/// Restores the last accepted migrated bytes after post-publication verification fails.
fn rollback_after_failed_verification(
    classic_root: &Path,
    destination_path: &Path,
    migrated_bytes: &[u8],
    migrated_revision: &Revision,
    migrated_location: SourceLocation,
    verification: UserSettingsMigrationError,
) -> UserSettingsMigrationError {
    match durable_publication::publish(
        destination_path,
        migrated_bytes,
        &durable_publication::LockPolicy::none(),
    ) {
        Ok(published) => {
            let _rollback_durability = published.into_durability();
        }
        Err(rollback) => {
            return UserSettingsMigrationError::new(
                "migration_restore_rollback_failed",
                format!(
                    "{verification}; rollback also failed: {}",
                    format_publication_error(&rollback)
                ),
            );
        }
    }
    let reopened = UserSettings::open(classic_root);
    if reopened.revision() != migrated_revision
        || reopened.source().location() != migrated_location
        || reopened.original_bytes() != Some(migrated_bytes)
    {
        return UserSettingsMigrationError::new(
            "migration_restore_rollback_verify_failed",
            format!("{verification}; rollback did not reopen the migrated document"),
        );
    }
    verification
}

/// Restores the planned source after a migrated publication cannot be verified.
fn rollback_after_failed_apply_verification(
    classic_root: &Path,
    destination_path: &Path,
    source_location: SourceLocation,
    original_bytes: &[u8],
    original_revision: &Revision,
    verification: UserSettingsMigrationError,
) -> UserSettingsMigrationError {
    let rollback = match source_location {
        SourceLocation::Canonical => durable_publication::publish(
            destination_path,
            original_bytes,
            &durable_publication::LockPolicy::none(),
        )
        .map(|published| {
            let _rollback_durability = published.into_durability();
        })
        .map_err(|error| format_publication_error(&error)),
        SourceLocation::Legacy => {
            std::fs::remove_file(destination_path).map_err(|error| error.to_string())
        }
        SourceLocation::Missing => {
            Err("migration plan originated from a missing source".to_string())
        }
    };
    if let Err(rollback) = rollback {
        return UserSettingsMigrationError::new(
            "migration_rollback_failed",
            format!("{verification}; rollback also failed: {rollback}"),
        );
    }
    let restored = UserSettings::open(classic_root);
    if restored.revision() != original_revision
        || restored.source().location() != source_location
        || restored.original_bytes() != Some(original_bytes)
    {
        return UserSettingsMigrationError::new(
            "migration_rollback_verify_failed",
            format!("{verification}; rollback did not reopen the last accepted document"),
        );
    }
    verification
}

/// Formats a digest without adding a dependency to the public persistence path.
fn hex_digest(bytes: &[u8]) -> String {
    use fmt::Write as _;

    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}

/// Projects a neutral verified-backup failure onto this crate's stable migration backup codes.
fn map_backup_publication_error(
    error: &durable_publication::PublicationError,
) -> UserSettingsMigrationError {
    let code = match error {
        durable_publication::PublicationError::Stage { stage, .. } => match stage {
            durable_publication::PublicationStage::Create => "migration_backup_create_failed",
            durable_publication::PublicationStage::Write => "migration_backup_write_failed",
            durable_publication::PublicationStage::Flush => "migration_backup_flush_failed",
            durable_publication::PublicationStage::Sync => "migration_backup_sync_failed",
            durable_publication::PublicationStage::Publish => "migration_backup_replace_failed",
        },
        durable_publication::PublicationError::BackupUnreadable { .. }
        | durable_publication::PublicationError::BackupMismatch { .. } => {
            "migration_backup_verify_failed"
        }
        durable_publication::PublicationError::LockOpen { .. } => "migration_lock_open_failed",
        durable_publication::PublicationError::LockAcquire { .. } => "migration_lock_failed",
        durable_publication::PublicationError::StagedUnreadable { .. }
        | durable_publication::PublicationError::DigestMismatch { .. } => {
            "migration_persistence_failed"
        }
    };
    UserSettingsMigrationError::new(code, format_publication_error(error))
}

/// Projects a neutral durable publication failure onto this crate's stable migration publish codes.
fn map_publish_publication_error(
    error: &durable_publication::PublicationError,
) -> UserSettingsMigrationError {
    let code = match error {
        durable_publication::PublicationError::Stage { stage, .. } => match stage {
            durable_publication::PublicationStage::Create => "migration_publish_create_failed",
            durable_publication::PublicationStage::Write => "migration_publish_write_failed",
            durable_publication::PublicationStage::Flush => "migration_publish_flush_failed",
            durable_publication::PublicationStage::Sync => "migration_publish_sync_failed",
            durable_publication::PublicationStage::Publish => "migration_publish_replace_failed",
        },
        durable_publication::PublicationError::LockOpen { .. } => "migration_lock_open_failed",
        durable_publication::PublicationError::LockAcquire { .. } => "migration_lock_failed",
        durable_publication::PublicationError::BackupUnreadable { .. }
        | durable_publication::PublicationError::BackupMismatch { .. }
        | durable_publication::PublicationError::StagedUnreadable { .. }
        | durable_publication::PublicationError::DigestMismatch { .. } => {
            "migration_persistence_failed"
        }
    };
    UserSettingsMigrationError::new(code, format_publication_error(error))
}

/// Projects a neutral durable publication failure onto this crate's stable migration restore codes.
fn map_restore_publication_error(
    error: &durable_publication::PublicationError,
) -> UserSettingsMigrationError {
    let code = match error {
        durable_publication::PublicationError::Stage { stage, .. } => match stage {
            durable_publication::PublicationStage::Create => "migration_restore_create_failed",
            durable_publication::PublicationStage::Write => "migration_restore_write_failed",
            durable_publication::PublicationStage::Flush => "migration_restore_flush_failed",
            durable_publication::PublicationStage::Sync => "migration_restore_sync_failed",
            durable_publication::PublicationStage::Publish => "migration_restore_replace_failed",
        },
        durable_publication::PublicationError::LockOpen { .. } => "migration_lock_open_failed",
        durable_publication::PublicationError::LockAcquire { .. } => "migration_lock_failed",
        durable_publication::PublicationError::BackupUnreadable { .. }
        | durable_publication::PublicationError::BackupMismatch { .. }
        | durable_publication::PublicationError::StagedUnreadable { .. }
        | durable_publication::PublicationError::DigestMismatch { .. } => {
            "migration_persistence_failed"
        }
    };
    UserSettingsMigrationError::new(code, format_publication_error(error))
}

/// Maps the shared coordination failure into the migration error namespace.
fn map_lock_error(error: crate::UserSettingsCommitError) -> UserSettingsMigrationError {
    UserSettingsMigrationError::new(
        match error.code() {
            "commit_lock_open_failed" => "migration_lock_open_failed",
            "commit_lock_failed" => "migration_lock_failed",
            _ => "migration_lock_failed",
        },
        error.message().to_string(),
    )
}

#[rustfmt::skip]
#[cfg(test)] #[path = "migration_persistence_fault.rs"] mod fault;

#[rustfmt::skip]
#[cfg(test)] #[path = "migration_persistence_tests.rs"] mod tests;
