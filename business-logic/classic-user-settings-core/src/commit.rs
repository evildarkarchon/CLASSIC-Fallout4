//! Conflict-safe publication of accepted User Settings Updates.

use crate::default_settings::published_defaults_document;
use crate::{
    AcceptedUserSettingsUpdate, FrontendStateTransition, Revision, UpdateDiagnostic, UserSettings,
    UserSettingsUpdate, UserSettingsUpdateField, UserSettingsUpdatePreview,
};
use classic_durable_publication as durable_publication;
use classic_shared_core::yaml::YamlOperations;
use classic_shared_core::yaml::{Yaml, parse_yaml_content};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

const CANONICAL_FILENAME: &str = "CLASSIC Settings.yaml";
const COMMIT_LOCK_SUFFIX: &str = ".commit.lock";

/// Result of attempting to publish a previously accepted User Settings Update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsCommitOutcome {
    /// Every accepted field was published together at the returned content revision.
    Committed {
        /// SHA-256 revision of the newly published document.
        revision: Revision,
        /// Non-rejecting effect diagnostics carried over from the accepted preview, such as the
        /// removal of a legacy `Fallout4VR` FormID Databases key; empty for ordinary updates.
        diagnostics: Vec<UpdateDiagnostic>,
    },
    /// The document changed after preview, so the newer bytes were left untouched.
    Conflict {
        /// Revision against which the update was accepted.
        expected_revision: Revision,
        /// Revision observed when the stale update was rejected.
        actual_revision: Revision,
    },
}

/// Result of validating and publishing a post-consent User Settings Update (ADR-0016).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsUpdateCommitOutcome {
    /// Every requested field was published together and the canonical document was reopened.
    Committed {
        /// Freshly reopened User Settings snapshot at the newly published revision.
        settings: Box<UserSettings>,
        /// Non-rejecting effect diagnostics carried over from validation, such as the removal of
        /// a legacy `Fallout4VR` FormID Databases key; empty for ordinary updates.
        diagnostics: Vec<UpdateDiagnostic>,
    },
    /// The matching base snapshot was not commit-eligible or one or more requested fields failed
    /// all-or-nothing validation; nothing was written.
    Rejected {
        /// Structured validation diagnostics for the rejected request.
        diagnostics: Vec<UpdateDiagnostic>,
    },
    /// Disk did not match the expected revision (either before locking or after acquiring the
    /// cross-process commit lock), so the newer bytes were left untouched.
    Conflict {
        /// Revision expected by the caller.
        expected_revision: Revision,
        /// Revision observed on disk.
        actual_revision: Revision,
    },
}

/// Result of publishing one replay-safe Frontend State Transition (ADR-0016).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserSettingsFrontendTransitionOutcome {
    /// The transition was published, possibly after one conflict retry, and the canonical document
    /// was reopened.
    Committed {
        /// Freshly reopened User Settings snapshot at the newly published revision.
        settings: Box<UserSettings>,
    },
    /// The transition was invalid against the snapshot used by the final attempt.
    Rejected {
        /// Structured validation diagnostics for the complete transition.
        diagnostics: Vec<UpdateDiagnostic>,
    },
    /// A second concurrent edit won after the one allowed replay attempt.
    Conflict {
        /// Revision against which the final retry was accepted.
        expected_revision: Revision,
        /// Newer revision found while publishing the retry.
        actual_revision: Revision,
    },
}

/// Operational failure encountered before an accepted update could be published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettingsCommitError {
    code: &'static str,
    message: String,
}

impl UserSettingsCommitError {
    /// Returns the stable programmatic category for this failure.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Returns human-readable context for the failed commit stage.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Builds one failure while retaining the stage-specific stable code.
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for UserSettingsCommitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for UserSettingsCommitError {}

impl UserSettings {
    /// Validates and commits a post-consent User Settings Update against `expected_revision`
    /// (ADR-0016).
    ///
    /// - Returns [`UserSettingsCommitError`] (`commit_source_unavailable`) when disk is
    ///   unreadable (`Revision::Unavailable`).
    /// - Compares the observed disk revision against `expected_revision` **before** running
    ///   validation so any drift (external edit, deletion, creation, or corruption) returns
    ///   [`UserSettingsUpdateCommitOutcome::Conflict`] without creating a lock file.
    /// - Authorizes bootstrap-with-update when both `expected_revision` and disk are
    ///   [`Revision::Missing`].
    /// - Rejects invalid fields or matching untrusted/migration-required bases all-or-nothing
    ///   without creating a lock file.
    /// - Reopens the published document under the commit lock and returns it on
    ///   [`UserSettingsUpdateCommitOutcome::Committed`] alongside any non-rejecting effect
    ///   diagnostics.
    pub fn commit_update(
        classic_root: impl AsRef<Path>,
        expected_revision: &Revision,
        update: UserSettingsUpdate,
    ) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError> {
        let classic_root = classic_root.as_ref();
        let observed = UserSettings::open(classic_root);
        if matches!(observed.revision(), Revision::Unavailable) {
            return Err(UserSettingsCommitError::new(
                "commit_source_unavailable",
                "User Settings could not be opened before the update commit",
            ));
        }
        if observed.revision() != expected_revision {
            return Ok(UserSettingsUpdateCommitOutcome::Conflict {
                expected_revision: expected_revision.clone(),
                actual_revision: observed.revision().clone(),
            });
        }
        commit_observed_update(classic_root, &observed, update)
    }

    /// Validates and commits a one-shot non-interactive User Settings Update against whatever
    /// current state is on disk (ADR-0016).
    ///
    /// Intended for one-shot non-interactive CLI flag writes that have no prior displayed revision:
    /// - Opens User Settings once and returns [`UserSettingsCommitError`]
    ///   (`commit_source_unavailable`) when disk is unreadable (`Revision::Unavailable`).
    /// - Bootstraps from published defaults when disk is [`Revision::Missing`], or patches the
    ///   existing document when current, preserving unknown entries and compatibility aliases.
    /// - Rejects invalid fields or `RequiresMigration` / `BlockedUntrusted` bases all-or-nothing
    ///   without creating a lock file.
    /// - Detects mid-commit races under the cross-process lock as
    ///   [`UserSettingsUpdateCommitOutcome::Conflict`], and returns the freshly reopened snapshot
    ///   on [`UserSettingsUpdateCommitOutcome::Committed`].
    pub fn commit_current_update(
        classic_root: impl AsRef<Path>,
        update: UserSettingsUpdate,
    ) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError> {
        let classic_root = classic_root.as_ref();
        let observed = UserSettings::open(classic_root);
        if matches!(observed.revision(), Revision::Unavailable) {
            return Err(UserSettingsCommitError::new(
                "commit_source_unavailable",
                "User Settings could not be opened before the current-document update commit",
            ));
        }
        commit_observed_update(classic_root, &observed, update)
    }

    /// Publishes one compile-time-scoped Frontend State Transition with at most one conflict
    /// replay (ADR-0016).
    ///
    /// - Rejects an empty [`crate::IcedStateTransition`] before touching disk with
    ///   `iced_transition_requires_iced_fields`.
    /// - Reopens, validates, and publishes the transition with at most one conflict retry; a
    ///   second concurrent edit returns [`UserSettingsFrontendTransitionOutcome::Conflict`].
    /// - Never auto-bootstraps a [`Revision::Missing`] document (returns `Rejected` with
    ///   `update_base_requires_bootstrap`).
    /// - Preserves behavioral settings, sibling frontend namespaces, unknown YAML entries, and
    ///   compatibility aliases losslessly, and returns the freshly reopened [`UserSettings`]
    ///   snapshot on [`UserSettingsFrontendTransitionOutcome::Committed`].
    pub fn commit_frontend_state_transition(
        classic_root: impl AsRef<Path>,
        expected_revision: &Revision,
        transition: FrontendStateTransition,
    ) -> Result<UserSettingsFrontendTransitionOutcome, UserSettingsCommitError> {
        if let FrontendStateTransition::Iced(ref iced) = transition
            && !iced.has_changes()
        {
            return Ok(UserSettingsFrontendTransitionOutcome::Rejected {
                diagnostics: vec![UpdateDiagnostic::for_preview(
                    "iced_transition_requires_iced_fields",
                    "Iced state transitions must specify at least one field under UI.iced",
                )],
            });
        }
        commit_frontend_transition_with_single_retry(
            classic_root.as_ref(),
            expected_revision,
            transition.into_update(),
        )
    }
}

/// Validates `update` against an already-opened snapshot and publishes it under the commit lock,
/// reopening the freshly published snapshot on success.
fn commit_observed_update(
    classic_root: &Path,
    observed: &UserSettings,
    update: UserSettingsUpdate,
) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError> {
    let preview = if matches!(observed.revision(), Revision::Missing) {
        observed.preview_bootstrap(update)
    } else {
        observed.preview_update(update)
    };
    let accepted = match preview {
        UserSettingsUpdatePreview::Accepted(accepted) => accepted,
        UserSettingsUpdatePreview::Rejected(diagnostics) => {
            return Ok(UserSettingsUpdateCommitOutcome::Rejected { diagnostics });
        }
    };
    commit_accepted_locked_and_reopen(&accepted, classic_root)
}

/// Result of acquiring the commit lock, verifying the base revision, and publishing patched bytes.
enum LockedPublishOutcome {
    /// Patched bytes were durably published; the commit lock guard remains held until the caller
    /// finishes any post-publish reopen and drops it.
    Published {
        revision: Revision,
        lock: durable_publication::PublicationLock,
    },
    /// Another writer changed the document before the commit lock was acquired.
    Conflict {
        expected_revision: Revision,
        actual_revision: Revision,
    },
}

/// Acquires the commit lock, verifies `accepted`'s base revision, patches the latest document,
/// and durably publishes the serialized bytes through `classic-durable-publication`.
fn publish_accepted_locked(
    accepted: &AcceptedUserSettingsUpdate,
    classic_root: &Path,
) -> Result<LockedPublishOutcome, UserSettingsCommitError> {
    let target = classic_root.join(CANONICAL_FILENAME);
    let lock = acquire_commit_lock(&target)?;
    // The unlocked observation cannot authorize publication: another writer may have won
    // before this lock was acquired, so reopen and compare again while holding the lock.
    let latest = UserSettings::open(classic_root);
    if matches!(latest.revision(), Revision::Unavailable) {
        return Err(UserSettingsCommitError::new(
            "commit_source_unavailable",
            "User Settings could not be reopened while the commit lock was held",
        ));
    }
    if latest.revision() != accepted.base_revision() {
        return Ok(LockedPublishOutcome::Conflict {
            expected_revision: accepted.base_revision().clone(),
            actual_revision: latest.revision().clone(),
        });
    }
    let document = latest_document(&latest, accepted.is_bootstrap())?;
    let patched = patch_accepted_fields(document, accepted.fields())?;
    let serialized = YamlOperations::new().dump_yaml(&patched).map_err(|error| {
        UserSettingsCommitError::new("commit_serialize_failed", error.to_string())
    })?;
    let bytes = serialized.as_bytes();

    // `acquire_commit_lock` already spans this entire commit sequence, so the publication takes
    // no lock of its own.
    let publication =
        durable_publication::publish(&target, bytes, &durable_publication::LockPolicy::none())
            .map_err(|error| map_publication_error(&error))?;
    // Durability uncertainty on target replacement is deliberately discarded rather than reported.
    // Surfacing it would require new stable codes across the C++ bridge and its frontends
    // (tracked separately under GitHub issue #153).
    let _commit_durability = publication.into_durability();

    Ok(LockedPublishOutcome::Published {
        revision: Revision::ContentSha256(Sha256::digest(bytes).into()),
        lock,
    })
}

/// Acquires the commit lock, verifies `accepted`'s base revision, publishes the patched document,
/// and reopens the newly published [`UserSettings`] snapshot before releasing the lock.
fn commit_accepted_locked_and_reopen(
    accepted: &AcceptedUserSettingsUpdate,
    classic_root: &Path,
) -> Result<UserSettingsUpdateCommitOutcome, UserSettingsCommitError> {
    match publish_accepted_locked(accepted, classic_root)? {
        LockedPublishOutcome::Published { lock, .. } => {
            let reopened = UserSettings::open(classic_root);
            drop(lock);
            if matches!(reopened.revision(), Revision::Unavailable) {
                return Err(UserSettingsCommitError::new(
                    "commit_source_unavailable",
                    "User Settings could not be reopened after durable publication",
                ));
            }
            Ok(UserSettingsUpdateCommitOutcome::Committed {
                settings: Box::new(reopened),
                diagnostics: accepted.diagnostics().to_vec(),
            })
        }
        LockedPublishOutcome::Conflict {
            expected_revision,
            actual_revision,
        } => Ok(UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        }),
    }
}

/// Runs one replay-safe frontend transition with at most one reopen/re-preview conflict retry.
fn commit_frontend_transition_with_single_retry(
    classic_root: &Path,
    expected_revision: &Revision,
    update: UserSettingsUpdate,
) -> Result<UserSettingsFrontendTransitionOutcome, UserSettingsCommitError> {
    let first =
        commit_frontend_transition_attempt(classic_root, expected_revision, update.clone())?;
    let UserSettingsFrontendTransitionOutcome::Conflict {
        actual_revision, ..
    } = first
    else {
        return Ok(first);
    };

    commit_frontend_transition_attempt(classic_root, &actual_revision, update)
}

/// Reopens, validates, and publishes one geometry transition against one expected revision.
fn commit_frontend_transition_attempt(
    classic_root: &Path,
    expected_revision: &Revision,
    update: UserSettingsUpdate,
) -> Result<UserSettingsFrontendTransitionOutcome, UserSettingsCommitError> {
    let settings = UserSettings::open(classic_root);
    if matches!(settings.revision(), Revision::Unavailable) {
        return Err(UserSettingsCommitError::new(
            "commit_source_unavailable",
            "User Settings could not be reopened before the frontend transition commit",
        ));
    }
    if settings.revision() != expected_revision {
        return Ok(UserSettingsFrontendTransitionOutcome::Conflict {
            expected_revision: expected_revision.clone(),
            actual_revision: settings.revision().clone(),
        });
    }

    let accepted = match settings.preview_update(update) {
        UserSettingsUpdatePreview::Accepted(accepted) => accepted,
        UserSettingsUpdatePreview::Rejected(diagnostics) => {
            return Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics });
        }
    };
    match commit_accepted_locked_and_reopen(&accepted, classic_root)? {
        UserSettingsUpdateCommitOutcome::Committed { settings, .. } => {
            Ok(UserSettingsFrontendTransitionOutcome::Committed { settings })
        }
        UserSettingsUpdateCommitOutcome::Rejected { diagnostics } => {
            Ok(UserSettingsFrontendTransitionOutcome::Rejected { diagnostics })
        }
        UserSettingsUpdateCommitOutcome::Conflict {
            expected_revision,
            actual_revision,
        } => Ok(UserSettingsFrontendTransitionOutcome::Conflict {
            expected_revision,
            actual_revision,
        }),
    }
}

impl AcceptedUserSettingsUpdate {
    /// Commits this accepted update against the latest canonical document.
    ///
    /// An already-stale revision returns a conflict before creating a lock file. Otherwise the
    /// operation holds a cross-process sibling lock while reopening and comparing the exact
    /// content revision, patches only the accepted canonical fields, and publishes all fields in
    /// one durable atomic replacement. A revision mismatch is returned as data; operational
    /// failures are returned as [`UserSettingsCommitError`].
    pub fn commit(
        &self,
        classic_root: impl AsRef<Path>,
    ) -> Result<UserSettingsCommitOutcome, UserSettingsCommitError> {
        let classic_root = classic_root.as_ref();
        let observed = UserSettings::open(classic_root);
        // Known-stale requests must leave even lock-file creation untouched across bindings.
        // Unreadable sources retain the existing locked operational-error handling below.
        if !matches!(observed.revision(), Revision::Unavailable)
            && observed.revision() != self.base_revision()
        {
            return Ok(UserSettingsCommitOutcome::Conflict {
                expected_revision: self.base_revision().clone(),
                actual_revision: observed.revision().clone(),
            });
        }
        match publish_accepted_locked(self, classic_root)? {
            LockedPublishOutcome::Published { revision, lock } => {
                drop(lock);
                // The preview computed these effects against `base_revision`, and publication only
                // happens when the locked reopen still matches it, so they describe this commit
                // exactly.
                Ok(UserSettingsCommitOutcome::Committed {
                    revision,
                    diagnostics: self.diagnostics().to_vec(),
                })
            }
            LockedPublishOutcome::Conflict {
                expected_revision,
                actual_revision,
            } => Ok(UserSettingsCommitOutcome::Conflict {
                expected_revision,
                actual_revision,
            }),
        }
    }
}

/// Returns the one cross-process lock policy every User Settings publication shares.
///
/// The suffix is appended to the whole target path, so the lock file is exactly the
/// `CLASSIC Settings.yaml.commit.lock` sibling this crate has always used. Nothing on disk moved
/// when the implementation behind it did.
fn commit_lock_policy() -> durable_publication::LockPolicy {
    durable_publication::LockPolicy::sibling(COMMIT_LOCK_SUFFIX)
}

/// Opens and exclusively locks the persistent sibling coordination file.
///
/// The lock itself is the workspace's single cross-process implementation, from
/// `classic-durable-publication`. Because this guard already spans every publication in a commit,
/// migration, or import sequence, the publications made underneath it pass
/// [`durable_publication::LockPolicy::none`]: a second lock scoped to one publication would
/// release before the sequence it exists to protect had finished.
pub(crate) fn acquire_commit_lock(
    target: &Path,
) -> Result<durable_publication::PublicationLock, UserSettingsCommitError> {
    let lock = commit_lock_policy()
        .acquire(target)
        .map_err(map_lock_error)?;
    // Only `LockPolicy::none` yields `None`, and this policy is always a sibling.
    Ok(lock.expect("a sibling lock policy always names a lock file"))
}

/// Preserves this crate's two published lock codes, and their messages, across the adoption.
pub(crate) fn map_lock_error(
    error: durable_publication::PublicationError,
) -> UserSettingsCommitError {
    match error {
        durable_publication::PublicationError::LockOpen { path, source } => {
            UserSettingsCommitError::new(
                "commit_lock_open_failed",
                format!("could not open {}: {source}", path.display()),
            )
        }
        durable_publication::PublicationError::LockAcquire { path, source } => {
            UserSettingsCommitError::new(
                "commit_lock_failed",
                format!("could not lock {}: {source}", path.display()),
            )
        }
        // Every remaining variant belongs to a publication, and this function only ever acquires
        // a lock, so none of them can arrive here. They are listed rather than caught by a
        // wildcard so that a new variant in the shared module fails this build instead of being
        // silently absorbed — and mapped rather than panicked on so that reaching one somehow
        // cannot turn into an abort.
        other @ (durable_publication::PublicationError::Stage { .. }
        | durable_publication::PublicationError::BackupUnreadable { .. }
        | durable_publication::PublicationError::StagedUnreadable { .. }
        | durable_publication::PublicationError::DigestMismatch { .. }
        | durable_publication::PublicationError::BackupMismatch { .. }) => {
            UserSettingsCommitError::new("commit_lock_failed", other.to_string())
        }
    }
}

/// Reconstructs the latest trusted YAML document, including first-run missing state.
fn latest_document(
    settings: &UserSettings,
    bootstrap: bool,
) -> Result<Yaml, UserSettingsCommitError> {
    let Some(bytes) = settings.original_bytes() else {
        if matches!(settings.revision(), Revision::Missing) {
            if bootstrap {
                return published_defaults_document().map_err(|error| {
                    UserSettingsCommitError::new("commit_bootstrap_defaults_failed", error)
                });
            }
            return Err(UserSettingsCommitError::new(
                "commit_missing_requires_bootstrap",
                "Missing User Settings cannot be created by an ordinary update",
            ));
        }
        return Err(UserSettingsCommitError::new(
            "commit_source_unavailable",
            "User Settings source bytes were unavailable after reopening",
        ));
    };
    let content = std::str::from_utf8(bytes)
        .map_err(|error| UserSettingsCommitError::new("commit_parse_failed", error.to_string()))?;
    let mut documents = parse_yaml_content("User Settings commit source", content)
        .map_err(|error| UserSettingsCommitError::new("commit_parse_failed", error.to_string()))?;
    if documents.len() != 1 {
        return Err(UserSettingsCommitError::new(
            "commit_parse_failed",
            format!("expected one YAML document, found {}", documents.len()),
        ));
    }
    Ok(documents.remove(0))
}

/// Applies exactly the accepted canonical fields to the preserved YAML tree.
fn patch_accepted_fields(
    document: Yaml,
    fields: &[UserSettingsUpdateField],
) -> Result<Yaml, UserSettingsCommitError> {
    let settings = fields
        .iter()
        .map(|field| (field.canonical_key_path(), field_yaml_value(field)))
        .collect::<Vec<_>>();
    YamlOperations::new()
        .set_settings_batch(&document, &settings)
        .map_err(|error| UserSettingsCommitError::new("commit_patch_failed", error.to_string()))
}

/// Converts one validated domain value into its canonical YAML representation.
fn field_yaml_value(field: &UserSettingsUpdateField) -> Yaml {
    match field {
        UserSettingsUpdateField::UpdateCheck(value)
        | UserSettingsUpdateField::AutoSwitchAfterScan(value)
        | UserSettingsUpdateField::WindowMaximized(_, value)
        | UserSettingsUpdateField::TuiSortAscending(value)
        | UserSettingsUpdateField::IcedMainWindowMaximized(value)
        | UserSettingsUpdateField::FcxMode(value)
        | UserSettingsUpdateField::SimplifyLogs(value)
        | UserSettingsUpdateField::ShowStatistics(value)
        | UserSettingsUpdateField::FormIdValueLookup(value)
        | UserSettingsUpdateField::MoveUnsolvedLogs(value) => Yaml::Boolean(*value),
        UserSettingsUpdateField::ManagedGame(value) => Yaml::String(value.as_str().to_string()),
        UserSettingsUpdateField::UpdateSource(value) => Yaml::String(value.as_str().to_string()),
        UserSettingsUpdateField::GameVersionSelection(value) => {
            Yaml::String(value.as_str().to_string())
        }
        UserSettingsUpdateField::GameRoot(value)
        | UserSettingsUpdateField::GameExecutable(value)
        | UserSettingsUpdateField::DocumentsRoot(value)
        | UserSettingsUpdateField::IniFolder(value)
        | UserSettingsUpdateField::ModsFolder(value)
        | UserSettingsUpdateField::PapyrusLogPath(value)
        | UserSettingsUpdateField::UnsolvedLogsDestination(value)
        | UserSettingsUpdateField::CustomScanInput(value) => value
            .as_ref()
            .map_or(Yaml::Null, |value| Yaml::String(value.clone())),
        UserSettingsUpdateField::FormIdDatabases(databases) => Yaml::Hash(
            databases
                .iter()
                .map(|(game, paths)| {
                    (
                        Yaml::String(game.clone()),
                        Yaml::Array(paths.iter().cloned().map(Yaml::String).collect()),
                    )
                })
                .collect(),
        ),
        UserSettingsUpdateField::MaxConcurrentScans(value)
        | UserSettingsUpdateField::WindowWidth(_, value)
        | UserSettingsUpdateField::WindowHeight(_, value)
        | UserSettingsUpdateField::IcedMainWindowWidth(value)
        | UserSettingsUpdateField::IcedMainWindowHeight(value)
        | UserSettingsUpdateField::IcedPapyrusWindowWidth(value)
        | UserSettingsUpdateField::IcedPapyrusWindowHeight(value) => {
            Yaml::Integer(i64::from(*value))
        }
        UserSettingsUpdateField::TuiActiveTab(value)
        | UserSettingsUpdateField::IcedResultsListWidthPercent(value) => {
            Yaml::Integer(i64::from(*value))
        }
        UserSettingsUpdateField::TuiResultsPanelWidth(value)
        | UserSettingsUpdateField::IcedResultsZoomPercent(value) => {
            Yaml::Integer(i64::from(*value))
        }
    }
}

/// The workspace's single publication stage vocabulary, under this crate's local name.
///
/// This crate keeps no stage definition of its own. What it keeps is the projection below: the
/// shared module owns the five-state sequence, and this crate owns what each state is *called* on
/// the way out.
use durable_publication::PublicationStage;

/// Projects a publication stage onto the error code this crate publishes for commit operations.
///
/// This is an extension rather than a rename because the two vocabularies genuinely disagree at
/// the end. The shared module's terminal stage is `Publish`, while this crate has always
/// published `commit_replace_failed` for User Settings commits (and `legacy_tui_state_import`
/// derives its commit-stage error codes from that code). Collapsing onto the shared type must
/// not collapse that name with it.
trait CommitPublicationStage {
    /// Returns the public error code corresponding to this publication stage.
    fn error_code(self) -> &'static str;

    /// Builds the failure this crate reports when a publication fails at this stage.
    fn failure(self, detail: impl fmt::Display) -> UserSettingsCommitError;
}

impl CommitPublicationStage for PublicationStage {
    fn error_code(self) -> &'static str {
        match self {
            Self::Create => "commit_temp_create_failed",
            Self::Write => "commit_temp_write_failed",
            Self::Flush => "commit_temp_flush_failed",
            Self::Sync => "commit_temp_sync_failed",
            // The shared vocabulary calls this stage `Publish`. Mapping it to anything but
            // `commit_replace_failed` would silently retire that published code across every
            // binding at once.
            Self::Publish => "commit_replace_failed",
        }
    }

    fn failure(self, detail: impl fmt::Display) -> UserSettingsCommitError {
        UserSettingsCommitError::new(self.error_code(), detail.to_string())
    }
}

/// Stable error-code table for projecting a neutral [`durable_publication::PublicationError`]
/// into an operation-specific error namespace without repeating the variant match.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PublicationErrorCodes {
    pub(crate) create: &'static str,
    pub(crate) write: &'static str,
    pub(crate) flush: &'static str,
    pub(crate) sync: &'static str,
    pub(crate) publish: &'static str,
    pub(crate) backup_verify: &'static str,
    pub(crate) lock_open: &'static str,
    pub(crate) lock_acquire: &'static str,
    pub(crate) other: &'static str,
}

impl PublicationErrorCodes {
    /// Selects the stable error code for `error` exhaustively so any new shared error variant
    /// fails compilation here rather than silently inheriting a fallback code.
    pub(crate) const fn code_for(
        &self,
        error: &durable_publication::PublicationError,
    ) -> &'static str {
        match error {
            durable_publication::PublicationError::Stage { stage, .. } => match stage {
                durable_publication::PublicationStage::Create => self.create,
                durable_publication::PublicationStage::Write => self.write,
                durable_publication::PublicationStage::Flush => self.flush,
                durable_publication::PublicationStage::Sync => self.sync,
                durable_publication::PublicationStage::Publish => self.publish,
            },
            durable_publication::PublicationError::BackupUnreadable { .. }
            | durable_publication::PublicationError::BackupMismatch { .. } => self.backup_verify,
            durable_publication::PublicationError::LockOpen { .. } => self.lock_open,
            durable_publication::PublicationError::LockAcquire { .. } => self.lock_acquire,
            durable_publication::PublicationError::StagedUnreadable { .. }
            | durable_publication::PublicationError::DigestMismatch { .. } => self.other,
        }
    }
}

/// Formats a neutral durable publication failure while retaining its underlying I/O source.
pub(crate) fn format_publication_error(error: &durable_publication::PublicationError) -> String {
    match error.io_source() {
        Some(source) => format!("{error}: {source}"),
        None => error.to_string(),
    }
}

/// Projects a neutral durable publication failure onto this crate's stable commit codes.
///
/// The message keeps the underlying filesystem failure, which the shared module carries as a
/// `#[source]` and therefore leaves out of its own `Display`.
pub(crate) fn map_publication_error(
    error: &durable_publication::PublicationError,
) -> UserSettingsCommitError {
    let message = format_publication_error(error);
    match error {
        // Built through `CommitPublicationStage::failure` so every commit stage projection goes
        // through the single stage-to-code mapping above.
        durable_publication::PublicationError::Stage { stage, .. } => stage.failure(message),
        // Unreachable while this seam passes `LockPolicy::none`, but mapped rather than panicked
        // on so that a future policy change cannot turn into an abort.
        durable_publication::PublicationError::LockOpen { .. } => {
            UserSettingsCommitError::new("commit_lock_open_failed", message)
        }
        durable_publication::PublicationError::LockAcquire { .. } => {
            UserSettingsCommitError::new("commit_lock_failed", message)
        }
        // The verified-backup and verified-install operations are not reachable through this
        // seam, which only ever calls `publish`, so none of these can arrive. They are listed
        // rather than caught by a wildcard so that a new variant in the shared module fails this
        // build and gets a deliberate code, instead of silently inheriting one. The terminal stage
        // is the honest fallback for the ones that exist today: no replacement took place.
        durable_publication::PublicationError::BackupUnreadable { .. }
        | durable_publication::PublicationError::StagedUnreadable { .. }
        | durable_publication::PublicationError::DigestMismatch { .. }
        | durable_publication::PublicationError::BackupMismatch { .. } => {
            PublicationStage::Publish.failure(message)
        }
    }
}

#[cfg(test)]
#[path = "commit_tests.rs"]
mod tests;
