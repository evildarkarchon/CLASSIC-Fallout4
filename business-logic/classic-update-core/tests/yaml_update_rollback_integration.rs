//! Standalone isolated-cache integration tests for single-file and first-party bulk
//! YAML Data rollback (`rollback_yaml_update` and `rollback_yaml_data_update`).
//!
//! Runs in its own integration test binary with a mutex around `temp_env::with_vars`
//! so process-level cache-root overrides never touch the host's real cache directory
//! or race with sibling tests.

use classic_shared_core::get_runtime;
use classic_update_core::yaml_update::rollback_yaml_data_update;
use classic_update_core::{RollbackOutcome, UpdateError, rollback_yaml_update};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tempfile::TempDir;

static CACHE_ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_isolated_cache<T>(action: impl FnOnce(&Path) -> T) -> T {
    let _guard = CACHE_ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let temp = TempDir::new().expect("isolated cache root should be created");
    let cache_root = temp.path().join("cache");
    fs::create_dir_all(&cache_root).expect("cache root should be created");
    let cache_str = cache_root.to_string_lossy().into_owned();
    temp_env::with_vars(
        [
            ("LOCALAPPDATA", Some(cache_str.as_str())),
            ("APPDATA", Some(cache_str.as_str())),
            ("XDG_CACHE_HOME", Some(cache_str.as_str())),
            ("HOME", Some(cache_str.as_str())),
        ],
        || action(&cache_root),
    )
}

fn yaml_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("CLASSIC").join("yaml-cache")
}

fn write_file(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent dir should be created");
    }
    fs::write(path, content).expect("fixture file should be written");
}

#[test]
fn rollback_yaml_update_swaps_current_and_previous_generations() {
    with_isolated_cache(|cache_root| {
        let dir = yaml_cache_dir(cache_root);
        let current = dir.join("fixture.yaml");
        let previous = dir.join("fixture.yaml.prev");
        write_file(&current, b"current\n");
        write_file(&previous, b"previous\n");

        let outcome =
            rollback_yaml_update("fixture.yaml").expect("rollback with .prev should succeed");
        assert!(matches!(
            outcome,
            RollbackOutcome::RolledBack { ref file_name } if file_name == "fixture.yaml"
        ));
        assert_eq!(fs::read(&current).unwrap(), b"previous\n");
        assert_eq!(fs::read(&previous).unwrap(), b"current\n");
    });
}

#[test]
fn rollback_yaml_update_reports_no_previous_and_leaves_current_intact() {
    with_isolated_cache(|cache_root| {
        let dir = yaml_cache_dir(cache_root);
        let current = dir.join("fixture.yaml");
        write_file(&current, b"current\n");

        let outcome = rollback_yaml_update("fixture.yaml")
            .expect("rollback without .prev should return NoPreviousVersion");
        assert!(matches!(
            outcome,
            RollbackOutcome::NoPreviousVersion { ref file_name } if file_name == "fixture.yaml"
        ));
        assert_eq!(fs::read(&current).unwrap(), b"current\n");
    });
}

#[test]
fn rollback_yaml_update_refuses_traversal_and_leaves_outside_files_intact() {
    with_isolated_cache(|cache_root| {
        let outside = cache_root.join("CLASSIC").join("outside.yaml");
        let outside_prev = cache_root.join("CLASSIC").join("outside.yaml.prev");
        write_file(&outside, b"outside-current\n");
        write_file(&outside_prev, b"outside-previous\n");

        let err = rollback_yaml_update("../outside.yaml")
            .expect_err("path traversal name must be refused");
        assert!(
            matches!(
                err,
                UpdateError::ManifestInvalid { ref reason }
                    if reason.contains("not a valid plain cache-dir basename")
            ),
            "expected ManifestInvalid basename refusal, got {err:?}"
        );
        assert_eq!(fs::read(&outside).unwrap(), b"outside-current\n");
        assert_eq!(fs::read(&outside_prev).unwrap(), b"outside-previous\n");
    });
}

#[test]
fn rollback_yaml_update_refuses_local_ignore_and_leaves_files_intact() {
    with_isolated_cache(|cache_root| {
        let dir = yaml_cache_dir(cache_root);
        let current = dir.join("CLASSIC Ignore.yaml");
        let previous = dir.join("CLASSIC Ignore.yaml.prev");
        write_file(&current, b"private\n");
        write_file(&previous, b"older private\n");

        let err = rollback_yaml_update("CLASSIC Ignore.yaml")
            .expect_err("Local Ignore rollback must be refused");
        assert!(
            matches!(
                err,
                UpdateError::Generic(ref msg)
                    if msg == "rollback refused: Local Ignore YAML Data is user-owned"
            ),
            "expected user-owned refusal, got {err:?}"
        );
        assert_eq!(fs::read(&current).unwrap(), b"private\n");
        assert_eq!(fs::read(&previous).unwrap(), b"older private\n");
    });
}

#[test]
fn rollback_yaml_data_update_rolls_back_present_and_reports_absent_in_order() {
    with_isolated_cache(|cache_root| {
        let dir = yaml_cache_dir(cache_root);
        let main = dir.join("CLASSIC Main.yaml");
        let main_prev = dir.join("CLASSIC Main.yaml.prev");
        write_file(&main, b"current-main\n");
        write_file(&main_prev, b"previous-main\n");

        let outcomes = get_runtime().block_on(rollback_yaml_data_update());
        assert_eq!(outcomes.len(), 2);

        assert_eq!(outcomes[0].0, "CLASSIC Main.yaml");
        assert!(matches!(
            outcomes[0].1,
            Ok(RollbackOutcome::RolledBack { ref file_name }) if file_name == "CLASSIC Main.yaml"
        ));

        assert_eq!(outcomes[1].0, "CLASSIC Fallout4.yaml");
        assert!(matches!(
            outcomes[1].1,
            Ok(RollbackOutcome::NoPreviousVersion { ref file_name })
                if file_name == "CLASSIC Fallout4.yaml"
        ));

        assert_eq!(fs::read(&main).unwrap(), b"previous-main\n");
        assert_eq!(fs::read(&main_prev).unwrap(), b"current-main\n");
    });
}

#[test]
fn rollback_yaml_data_update_reports_no_previous_for_empty_cache() {
    with_isolated_cache(|_cache_root| {
        let outcomes = get_runtime().block_on(rollback_yaml_data_update());
        assert_eq!(outcomes.len(), 2);

        assert_eq!(outcomes[0].0, "CLASSIC Main.yaml");
        assert!(matches!(
            outcomes[0].1,
            Ok(RollbackOutcome::NoPreviousVersion { ref file_name })
                if file_name == "CLASSIC Main.yaml"
        ));

        assert_eq!(outcomes[1].0, "CLASSIC Fallout4.yaml");
        assert!(matches!(
            outcomes[1].1,
            Ok(RollbackOutcome::NoPreviousVersion { ref file_name })
                if file_name == "CLASSIC Fallout4.yaml"
        ));
    });
}
