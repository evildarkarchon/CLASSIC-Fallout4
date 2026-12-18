//! Atomic install and rollback helpers for the YAML update delivery flow.
//!
//! These helpers implement the D-06 install-flow contract from the YAML update
//! delivery change: a downloaded file lands in a temporary path inside the
//! target's own directory, has its SHA-256 digest verified against the
//! manifest-declared value, and — only on success — is promoted to the target
//! via an atomic rename while the previous copy is preserved as `<target>.prev`
//! for one-step rollback.
//!
//! # Ownership
//!
//! YAML Data install and rollback policy belongs to config, which also owns
//! the YAML cache location these operations write into (#248, ADR-0017). The
//! module moved here from `classic-file-io-core`;
//! `classic_file_io_core::install_atomic` and its siblings no longer exist,
//! and file I/O does not re-export them because config depends on file I/O
//! and the re-export would close a cycle. The error type stays [`FileIOError`]
//! so the published error codes and every binding's projection of them are
//! unchanged by the move.
//!
//! # Flow
//!
//! [`install_atomic`] validates what only this module can know, then hands the
//! durability sequence to `classic-durable-publication`:
//!
//! 1. Validate that `source_tmp` lives in the same directory as `target` so the
//!    final rename stays cross-platform-atomic (NTFS/ext4 guarantee same-volume
//!    same-directory rename atomicity). This precondition stays here because
//!    the shared module adopts the staged file where the caller put it and has
//!    no way to check it.
//! 2. Call `durable_publication::install_verified`, which takes the install
//!    lock, verifies the digest case-insensitively, deletes `source_tmp` and
//!    aborts on mismatch, synchronizes the staged bytes, rotates `<target>` to
//!    `<target>.prev`, and moves `source_tmp` onto `target`.
//! 3. Map the neutral publication failure back onto the published
//!    [`FileIOError`] codes, which are unchanged by that move.
//!
//! The rollback generation is the shared module's, not this module's: `.prev`
//! is reachable only through `install_verified`, `rollback_installed`, and
//! `rollback_generation_path`, which is what keeps ADR-0006's prohibition on
//! creating that state for Local Ignore YAML Data structural.
//!
//! [`rollback`] delegates to `durable_publication::rollback_installed` under
//! the same install lock policy, which swaps `<target>` ↔ `<target>.prev` via
//! a sibling `.rollback.tmp` scratch file (clearing any stale scratch file
//! first) when both exist, promotes `<target>.prev` when `target` is missing
//! (interrupted-install recovery), or returns
//! [`RollbackOutcome::NoPreviousVersion`] without modifying disk when none
//! exists. Read-path selection in [`crate::installed_yaml_data`] never mutates
//! `.prev`; only explicit [`install_atomic`] and [`rollback`] calls mutate
//! cache generations.
//!
//! # Error surface
//!
//! SHA-256 mismatch is surfaced via the [`FileIOError::ChecksumMismatch`]
//! variant so callers can distinguish integrity failures from ordinary I/O
//! errors without pattern-matching on error strings.
//!
//! # Concurrency
//!
//! Both [`install_atomic`] and [`rollback`] acquire an exclusive OS-level lock
//! on a `<target>.install.lock` sibling file before any rename. The lock is
//! held for the full sequence `<target>` → `<target>.prev` → install/rollback
//! and released when the lock handle drops (including on process crash). Two
//! processes or two threads racing on the same target therefore serialize, so
//! the one-step rollback invariant — `<target>.prev` always holds the content
//! that was at `<target>` immediately before the most recent install — cannot
//! be corrupted by interleaved renames. The lock file itself is left on disk
//! after release; deleting it would race with concurrent acquirers.
//!
//! Both take that lock through the one shared implementation in
//! `classic-durable-publication`, on the same lock filename as before, by
//! passing [`install_lock_policy`] into `install_verified` and
//! `rollback_installed`.

use classic_durable_publication::{self as durable_publication, LockPolicy};
use classic_file_io_core::FileIOError;
use std::path::{Path, PathBuf};

/// Outcome of a successful [`install_atomic`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    /// Absolute path to the installed file (same as the `target` argument).
    pub target: PathBuf,
    /// `true` when a pre-existing target was renamed to `<target>.prev` during
    /// install (i.e., a rollback copy is now available).
    pub created_prev: bool,
    /// The verified SHA-256 digest (lowercase hex) of the installed file.
    pub sha256: String,
}

/// Outcome of a [`rollback`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollbackOutcome {
    /// Rollback completed: the previous copy is now the canonical target.
    RolledBack {
        /// The path whose content was restored from `.prev`.
        target: PathBuf,
    },
    /// No `.prev` file existed for the target; nothing changed on disk.
    NoPreviousVersion {
        /// The path that was queried.
        target: PathBuf,
    },
}

/// Suffix appended to the canonical target path to name the per-target
/// install/rollback lock file. Chosen to be unusual enough that it will
/// never collide with a legitimate cache file a manifest might publish.
const LOCK_SUFFIX: &str = ".install.lock";

/// The lock every operation in this module serializes on.
///
/// One policy value rather than separate call sites spelling [`LOCK_SUFFIX`],
/// so an install and a concurrent rollback cannot drift onto different lock
/// files.
fn install_lock_policy() -> LockPolicy {
    LockPolicy::sibling(LOCK_SUFFIX)
}

/// Map a neutral durable-publication failure onto the published [`FileIOError`] codes.
///
/// The published error surface of [`install_atomic`] is unchanged by moving
/// onto the shared module, so this is a translation of an existing contract
/// rather than a new one: every stage failure and every lock failure was
/// already a [`FileIOError::WriteError`] naming the same path, and a digest
/// mismatch was already a [`FileIOError::ChecksumMismatch`] carrying the
/// caller's expected digest verbatim.
///
/// The two backup variants are unreachable here — `install_verified` publishes
/// no backup — but they are mapped rather than panicked on, so that a change in
/// the shared enum cannot turn into an abort in an install path.
fn map_publication_error(error: durable_publication::PublicationError) -> FileIOError {
    use durable_publication::PublicationError as Failure;

    match error {
        Failure::Stage { path, source, .. }
        | Failure::LockOpen { path, source }
        | Failure::LockAcquire { path, source } => FileIOError::WriteError { path, source },
        Failure::DigestMismatch {
            path,
            expected,
            actual,
        } => FileIOError::ChecksumMismatch {
            path,
            expected,
            actual: actual.sha256_hex(),
        },
        // The prior implementation reached the staged bytes through the shared
        // file hasher, whose open and read failures surfaced as `IoError`.
        Failure::StagedUnreadable { source, .. } | Failure::BackupUnreadable { source, .. } => {
            FileIOError::IoError(source)
        }
        Failure::BackupMismatch { path, .. } => FileIOError::WriteError {
            path,
            source: std::io::Error::other(
                "published backup bytes differ from the retained original",
            ),
        },
    }
}

/// Install `source_tmp` as `target` atomically, preserving the previous copy as
/// `<target>.prev` and verifying the SHA-256 digest before any rename.
///
/// `expected_sha256` is compared case-insensitively so callers can pass either
/// the lowercase `FileHasher` output or an uppercase manifest value.
///
/// # Errors
///
/// - [`FileIOError::InvalidPath`] — `source_tmp` does not live in the same
///   directory as `target` (same-directory rename invariant), or `target` has
///   no parent directory.
/// - [`FileIOError::NotFound`] — `source_tmp` does not exist.
/// - [`FileIOError::ChecksumMismatch`] — SHA-256 of `source_tmp` does not match
///   `expected_sha256`. The temporary file is deleted before this error is
///   returned.
/// - [`FileIOError::WriteError`] — the install lock could not be taken, or any
///   of the underlying renames or synchronization calls failed.
/// - [`FileIOError::IoError`] — `source_tmp` could not be read for digest
///   verification.
pub fn install_atomic(
    target: &Path,
    source_tmp: &Path,
    expected_sha256: &str,
) -> Result<InstallOutcome, FileIOError> {
    let parent = target.parent().ok_or_else(|| {
        FileIOError::InvalidPath(format!(
            "target has no parent directory: {}",
            target.display()
        ))
    })?;

    let tmp_parent = source_tmp.parent().ok_or_else(|| {
        FileIOError::InvalidPath(format!(
            "source_tmp has no parent directory: {}",
            source_tmp.display()
        ))
    })?;

    if !paths_refer_to_same_directory(parent, tmp_parent) {
        return Err(FileIOError::InvalidPath(format!(
            "source_tmp must live in the same directory as target (target parent: {}, tmp parent: {})",
            parent.display(),
            tmp_parent.display(),
        )));
    }

    if !source_tmp.exists() {
        return Err(FileIOError::NotFound(source_tmp.display().to_string()));
    }

    // A directory (or anything else that is not a regular file) at the staged
    // path is a caller mistake rather than an integrity failure, and it was
    // already reported this way when the shared file hasher validated its
    // target. Keep it here, where "what counts as an installable file" belongs.
    if !source_tmp.is_file() {
        return Err(FileIOError::InvalidPath(format!(
            "Path is not a file: {}",
            source_tmp.display()
        )));
    }

    // Everything from the install lock onward is the shared durability
    // sequence: verify the digest, delete the staged file and abort on
    // mismatch, synchronize it, rotate `<target>` to its rollback generation,
    // and move the staged file onto `target`.
    //
    // Integrity verification deliberately does not go through `FileHasher`.
    // That constraint predates this module's move onto the shared crate — a
    // one-shot install must not perturb the process-global hash cache that
    // dedicated cache tests assert on — and it now holds structurally rather
    // than by remembering to call the uncached entry point: the shared module
    // knows nothing about file I/O's hash cache and streams the digest itself.
    let install = durable_publication::install_verified(
        target,
        source_tmp,
        expected_sha256,
        &install_lock_policy(),
    )
    .map_err(map_publication_error)?;

    let outcome = InstallOutcome {
        target: target.to_path_buf(),
        created_prev: install.created_rollback_generation(),
        sha256: install.identity().sha256_hex(),
    };

    // Post-rename durability uncertainty is deliberately discarded on this
    // path, and named here rather than dropped so the decision is reviewable.
    // Surfacing it would mean a new stable outcome across the C++ bridge and
    // its frontends, which is out of scope for a behaviour-preserving change.
    //
    // Follow-up: GitHub issue #153 ("Deepen Durable Publication"), under
    // "Out of Scope" — "Surfacing durability uncertainty on User Settings
    // commit or YAML Data Update Channel install ... tracked separately".
    //
    // The previous implementation discarded the same signal by not checking
    // the parent-directory fsync at all, which was invisible.
    let _install_durability = install.into_durability();

    Ok(outcome)
}

/// Roll back `target` to its previous copy stored at `<target>.prev`.
///
/// Semantics:
///
/// - If `<target>.prev` does not exist: no filesystem changes;
///   [`RollbackOutcome::NoPreviousVersion`].
/// - If `<target>.prev` exists and `target` also exists: the two are swapped,
///   so the caller retains one rollback step in the other direction.
/// - If `<target>.prev` exists but `target` does not (interrupted-install
///   recovery): the previous copy is promoted to the canonical path without
///   swapping.
pub fn rollback(target: &Path) -> Result<RollbackOutcome, FileIOError> {
    if target.parent().is_none() {
        return Err(FileIOError::InvalidPath(format!(
            "target has no parent directory: {}",
            target.display()
        )));
    }

    match durable_publication::rollback_installed(target, &install_lock_policy())
        .map_err(map_publication_error)?
    {
        durable_publication::Rollback::NoPreviousVersion => {
            Ok(RollbackOutcome::NoPreviousVersion {
                target: target.to_path_buf(),
            })
        }
        durable_publication::Rollback::RolledBack(publication) => {
            // Post-rollback durability uncertainty is logged and explicitly
            // consumed rather than changing `RollbackOutcome` or `FileIOError`
            // (tracked separately under #153).
            if let durable_publication::Durability::Unknown(source) = publication.into_durability()
            {
                log::warn!(
                    "YAML Data rollback completed for {}, but parent-directory durability is unconfirmed: {source}",
                    target.display()
                );
            }
            Ok(RollbackOutcome::RolledBack {
                target: target.to_path_buf(),
            })
        }
    }
}

/// Canonicalize parent directories before comparing them so that
/// `./cache/CLASSIC Main.yaml.new` and `cache/CLASSIC Main.yaml` are recognized
/// as siblings under the same directory. Falls back to a plain equality check
/// when canonicalization fails (e.g., the temp dir isn't accessible in the
/// unusual way tests sometimes arrange).
fn paths_refer_to_same_directory(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

#[cfg(test)]
#[path = "atomic_install_tests.rs"]
mod tests;
