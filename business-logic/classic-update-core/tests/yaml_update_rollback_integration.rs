//! Isolated-cache integration tests for synchronous first-party YAML Data
//! rollback through [`UpdateChannel::rollback_yaml_data_updates`].
//!
//! Zero process environment mutation (`std::env::set_var` / `temp_env`): every
//! test runs in parallel against its own sandboxed [`TempDir`] cache root.

use classic_update_core::{
    UpdateChannel, UpdateDisplaySeverity, UpdateOverrides, YamlRollbackOutcome,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn yaml_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("CLASSIC").join("yaml-cache")
}

fn write_file(path: &Path, content: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent dir should be created");
    }
    fs::write(path, content).expect("fixture file should be written");
}

fn channel_for_cache(cache_root: &Path) -> UpdateChannel {
    UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1").with_cache_root(cache_root),
    )
    .expect("custom channel should build")
}

#[test]
fn rollback_swaps_present_and_reports_absent_in_canonical_target_order() {
    let temp = TempDir::new().expect("tempdir");
    let dir = yaml_cache_dir(temp.path());
    let main = dir.join("CLASSIC Main.yaml");
    let main_prev = dir.join("CLASSIC Main.yaml.prev");
    write_file(&main, b"current-main\n");
    write_file(&main_prev, b"previous-main\n");

    let channel = channel_for_cache(temp.path());
    let result = channel.rollback_yaml_data_updates();

    assert_eq!(result.outcome, YamlRollbackOutcome::RolledBack);
    assert_eq!(result.display.severity, UpdateDisplaySeverity::Success);
    assert_eq!(result.display.rolled_back, vec!["CLASSIC Main.yaml"]);
    assert_eq!(
        result.display.no_previous_version,
        vec!["CLASSIC Fallout4.yaml"]
    );
    assert!(result.display.failed.is_empty());
    assert!(result.errors().is_empty());
    assert_eq!(fs::read(&main).unwrap(), b"previous-main\n");
    assert_eq!(fs::read(&main_prev).unwrap(), b"current-main\n");
}

#[test]
fn rollback_restores_both_first_party_files_when_both_have_prev() {
    let temp = TempDir::new().expect("tempdir");
    let dir = yaml_cache_dir(temp.path());
    let main = dir.join("CLASSIC Main.yaml");
    let main_prev = dir.join("CLASSIC Main.yaml.prev");
    let game = dir.join("CLASSIC Fallout4.yaml");
    let game_prev = dir.join("CLASSIC Fallout4.yaml.prev");
    write_file(&main, b"new-main\n");
    write_file(&main_prev, b"old-main\n");
    write_file(&game, b"new-game\n");
    write_file(&game_prev, b"old-game\n");

    let channel = channel_for_cache(temp.path());
    let result = channel.rollback_yaml_data_updates();

    assert_eq!(result.outcome, YamlRollbackOutcome::RolledBack);
    assert_eq!(
        result.display.rolled_back,
        vec!["CLASSIC Main.yaml", "CLASSIC Fallout4.yaml"]
    );
    assert!(result.display.no_previous_version.is_empty());
    assert!(result.errors().is_empty());
    assert_eq!(fs::read(&main).unwrap(), b"old-main\n");
    assert_eq!(fs::read(&game).unwrap(), b"old-game\n");
}

#[test]
fn rollback_reports_no_previous_version_for_empty_cache_and_leaves_local_ignore_untouched() {
    let temp = TempDir::new().expect("tempdir");
    let dir = yaml_cache_dir(temp.path());
    let ignore = dir.join("CLASSIC Ignore.yaml");
    let ignore_prev = dir.join("CLASSIC Ignore.yaml.prev");
    write_file(&ignore, b"private\n");
    write_file(&ignore_prev, b"older-private\n");

    let channel = channel_for_cache(temp.path());
    let result = channel.rollback_yaml_data_updates();

    assert_eq!(result.outcome, YamlRollbackOutcome::NoPreviousVersion);
    assert_eq!(result.display.severity, UpdateDisplaySeverity::Info);
    assert!(result.display.rolled_back.is_empty());
    assert_eq!(
        result.display.no_previous_version,
        vec!["CLASSIC Main.yaml", "CLASSIC Fallout4.yaml"]
    );
    assert!(result.errors().is_empty());
    assert_eq!(fs::read(&ignore).unwrap(), b"private\n");
    assert_eq!(fs::read(&ignore_prev).unwrap(), b"older-private\n");
}

#[test]
fn rollback_reports_failed_when_cache_root_is_unset_without_reading_os_env() {
    let channel = UpdateChannel::custom(
        UpdateOverrides::for_local_server("http://127.0.0.1:1").without_cache(),
    )
    .expect("custom channel should build");

    let result = channel.rollback_yaml_data_updates();
    assert_eq!(result.outcome, YamlRollbackOutcome::Failed);
    assert_eq!(result.display.severity, UpdateDisplaySeverity::Failure);
    assert_eq!(result.errors().len(), 2);
    assert_eq!(result.errors()[0].0, "CLASSIC Main.yaml");
    assert_eq!(result.errors()[1].0, "CLASSIC Fallout4.yaml");
}

#[test]
fn rollback_reports_partial_failure_when_one_target_rollback_scratch_is_blocked() {
    let temp = TempDir::new().expect("tempdir");
    let dir = yaml_cache_dir(temp.path());
    write_file(&dir.join("CLASSIC Main.yaml"), b"new-main\n");
    write_file(&dir.join("CLASSIC Main.yaml.prev"), b"old-main\n");
    write_file(&dir.join("CLASSIC Fallout4.yaml"), b"new-game\n");
    write_file(&dir.join("CLASSIC Fallout4.yaml.prev"), b"old-game\n");
    // Planting a directory at `<target>.rollback.tmp` causes `remove_file` on the
    // rollback scratch path to fail deterministically on both Windows and POSIX.
    fs::create_dir_all(dir.join("CLASSIC Fallout4.yaml.rollback.tmp")).expect("blocking dir");

    let channel = channel_for_cache(temp.path());
    let result = channel.rollback_yaml_data_updates();

    assert_eq!(result.outcome, YamlRollbackOutcome::PartialFailure);
    assert_eq!(result.display.severity, UpdateDisplaySeverity::Warning);
    assert_eq!(result.display.rolled_back, vec!["CLASSIC Main.yaml"]);
    assert_eq!(result.display.failed.len(), 1);
    assert_eq!(result.display.failed[0].file_name, "CLASSIC Fallout4.yaml");
    assert_eq!(result.errors().len(), 1);
    assert_eq!(result.errors()[0].0, "CLASSIC Fallout4.yaml");
    assert_eq!(
        fs::read(dir.join("CLASSIC Main.yaml")).unwrap(),
        b"old-main\n"
    );
    assert_eq!(
        fs::read(dir.join("CLASSIC Fallout4.yaml")).unwrap(),
        b"new-game\n"
    );
}
