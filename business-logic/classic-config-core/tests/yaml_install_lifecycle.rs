//! Public-seam probe for config's ownership of YAML Data install and rollback
//! (#248, ADR-0017).
//!
//! The per-module unit tests (`src/atomic_install_tests.rs`) pin each
//! operation's edge cases. This file asserts that a caller outside the crate
//! reaches the install/rollback lifecycle through `classic_config_core`'s root
//! exports, and that the durable effects compose: an install leaves a one-step
//! rollback generation, rollback swaps it back, and rollback promotes `.prev`
//! when the canonical file is missing.

use classic_config_core::{RollbackOutcome, install_atomic, rollback};
use classic_file_io_core::FileIOError;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Lowercase hex SHA-256 of `bytes`, the digest form manifests publish.
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The `<target>.prev` rollback generation path, spelled from the documented
/// contract rather than through the implementation's helper.
fn prev_of(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".prev");
    PathBuf::from(os)
}

#[test]
fn install_and_rollback_compose_through_config() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("CLASSIC Main.yaml");
    let staged = dir.path().join("CLASSIC Main.yaml.new");
    std::fs::write(&target, b"bundled").unwrap();
    std::fs::write(&staged, b"updated").unwrap();

    let installed = install_atomic(&target, &staged, &sha256_hex(b"updated")).unwrap();
    assert!(installed.created_prev);
    assert_eq!(installed.sha256, sha256_hex(b"updated"));
    assert_eq!(std::fs::read(&target).unwrap(), b"updated");
    assert_eq!(std::fs::read(prev_of(&target)).unwrap(), b"bundled");

    // Rollback swaps, keeping one step available in the other direction.
    assert_eq!(
        rollback(&target).unwrap(),
        RollbackOutcome::RolledBack {
            target: target.clone()
        }
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"bundled");
    assert_eq!(std::fs::read(prev_of(&target)).unwrap(), b"updated");

    // Interrupted-install state: canonical file missing, `.prev` present.
    std::fs::remove_file(&target).unwrap();
    assert_eq!(
        rollback(&target).unwrap(),
        RollbackOutcome::RolledBack {
            target: target.clone()
        }
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"updated");
    assert!(!prev_of(&target).exists());
}

#[test]
fn digest_mismatch_keeps_typed_error_and_leaves_target_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("CLASSIC Main.yaml");
    let staged = dir.path().join("CLASSIC Main.yaml.new");
    std::fs::write(&target, b"bundled").unwrap();
    std::fs::write(&staged, b"tampered").unwrap();

    let error = install_atomic(&target, &staged, &sha256_hex(b"expected")).unwrap_err();
    assert!(matches!(error, FileIOError::ChecksumMismatch { .. }));
    assert!(!staged.exists(), "a rejected staged file is deleted");
    assert_eq!(std::fs::read(&target).unwrap(), b"bundled");
    assert!(!prev_of(&target).exists());
}
