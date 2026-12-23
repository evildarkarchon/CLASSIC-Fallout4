// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use crate::scan_run::types::{
    Configuration, CrashLogScanDiscoverySource, CrashLogScanFacts, Options,
    StandardCrashLogScanSource, StandardUnsolvedLogsIntent, TargetedCrashLogScanSource,
};
use classic_shared_core::GameId;
use classic_version_registry_core::VersionRegistry;
use tempfile::TempDir;

fn test_configuration(installation_root: PathBuf) -> Configuration {
    Configuration {
        installation_root,
        game: GameId::Fallout4,
        game_version: "OG".to_string(),
        options: Options::new(false, false),
        scan_facts: CrashLogScanFacts::default(),
        max_concurrent: None,
    }
}

fn test_standard_request(
    installation_root: PathBuf,
    base_directory: PathBuf,
    configured_documents_root: Option<PathBuf>,
    custom_scan_directory: Option<PathBuf>,
) -> Request {
    Request::standard(
        test_configuration(installation_root),
        StandardCrashLogScanSource {
            base_directory,
            custom_scan_directory,
            configured_documents_root,
        },
        StandardUnsolvedLogsIntent::LeaveInPlace,
    )
}

fn test_targeted_request(installation_root: PathBuf, inputs: Vec<PathBuf>) -> Request {
    Request::targeted(
        test_configuration(installation_root),
        TargetedCrashLogScanSource { inputs },
    )
}

fn matches_crash_log_pattern(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.starts_with("crash-") && name.ends_with(".log") && name.len() > "crash-.log".len()
        })
}

#[test]
fn discovery_relevant_path_picks_base_dir_for_standard_and_first_input_for_targeted() {
    let base = PathBuf::from("C:/CLASSIC");
    let standard = test_standard_request(base.clone(), base.clone(), None, None);
    assert_eq!(discovery_relevant_path(&standard), Some(base.clone()));

    let first = PathBuf::from("D:/picked/crash-1.log");
    let second = PathBuf::from("D:/picked/crash-2.log");
    let targeted = test_targeted_request(base.clone(), vec![first.clone(), second]);
    assert_eq!(discovery_relevant_path(&targeted), Some(first));

    let empty_targeted = test_targeted_request(base, vec![]);
    assert_eq!(discovery_relevant_path(&empty_targeted), None);
}

#[test]
fn literal_dir_glob_escapes_directory_only() {
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        literal_dir_glob(Path::new("a[1]"), &["**", CRASH_LOG_PATTERN]),
        format!("a[[]1[]]{sep}**{sep}crash-*.log")
    );
    // A root already ends in a separator, and an empty base folder has no
    // directory part at all; neither may gain a stray separator.
    assert_eq!(
        literal_dir_glob(
            Path::new(std::path::MAIN_SEPARATOR_STR),
            &[CRASH_LOG_PATTERN]
        ),
        format!("{sep}crash-*.log")
    );
    assert_eq!(
        literal_dir_glob(Path::new(""), &[CRASH_LOG_PATTERN]),
        "crash-*.log"
    );
}

#[tokio::test]
async fn standard_discovery_creates_directories_organizes_and_collects() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("CLASSIC");
    tokio::fs::create_dir_all(&base).await.unwrap();

    // Base folder log and AUTOSCAN report (moved into Crash Logs).
    let base_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&base_log, b"base log").await.unwrap();
    let base_report = base.join("crash-2024-01-01-12-00-00-AUTOSCAN.md");
    tokio::fs::write(&base_report, b"base report")
        .await
        .unwrap();

    // XSE folder log (copied into Crash Logs; original preserved).
    let docs_root = temp.path().join("DocsRoot");
    let xse_folder = docs_root.join("F4SE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    let xse_log = xse_folder.join("crash-2024-01-01-13-00-00.log");
    tokio::fs::write(&xse_log, b"xse log").await.unwrap();

    // Custom scan folder log (scanned in place; non-recursive).
    let custom_folder = temp.path().join("Custom");
    let custom_nested = custom_folder.join("nested");
    tokio::fs::create_dir_all(&custom_nested).await.unwrap();
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&custom_log, b"custom log").await.unwrap();
    tokio::fs::write(
        custom_nested.join("crash-2024-01-01-15-00-00.log"),
        b"nested custom log should be ignored",
    )
    .await
    .unwrap();

    let request = test_standard_request(
        base.clone(),
        base.clone(),
        Some(docs_root.clone()),
        Some(custom_folder.clone()),
    );
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled standard discovery should complete");

    let crash_logs = base.join("Crash Logs");
    assert_eq!(result.source, CrashLogScanDiscoverySource::Standard);
    assert!(result.rejected_inputs.is_empty());
    assert!(crash_logs.exists());
    assert!(crash_logs.join("Pastebin").exists());

    // Base log and report moved.
    assert!(!base_log.exists());
    assert!(!base_report.exists());
    assert!(crash_logs.join("crash-2024-01-01-12-00-00.log").exists());
    assert!(
        crash_logs
            .join("crash-2024-01-01-12-00-00-AUTOSCAN.md")
            .exists()
    );

    // XSE log copied, original intact.
    assert!(xse_log.exists());
    assert!(crash_logs.join("crash-2024-01-01-13-00-00.log").exists());

    // Custom log left in place; nested custom log not collected.
    assert!(custom_log.exists());
    assert_eq!(result.accepted_logs.len(), 3);
    assert!(
        result
            .accepted_logs
            .contains(&crash_logs.join("crash-2024-01-01-12-00-00.log"))
    );
    assert!(
        result
            .accepted_logs
            .contains(&crash_logs.join("crash-2024-01-01-13-00-00.log"))
    );
    assert!(result.accepted_logs.contains(&custom_log));
    assert_eq!(
        result.searched_locations,
        vec![base, crash_logs, custom_folder, docs_root]
    );
}

#[tokio::test]
async fn standard_discovery_never_overwrites_existing_crash_logs() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("CLASSIC");
    let crash_logs = base.join("Crash Logs");
    tokio::fs::create_dir_all(&crash_logs).await.unwrap();

    // Existing Crash Log in Crash Logs/ must not be overwritten by base move or XSE copy.
    let existing_from_base = crash_logs.join("crash-existing-base.log");
    tokio::fs::write(&existing_from_base, b"keep-base")
        .await
        .unwrap();
    let conflicting_base = base.join("crash-existing-base.log");
    tokio::fs::write(&conflicting_base, b"new-base")
        .await
        .unwrap();

    let existing_from_xse = crash_logs.join("crash-existing-xse.log");
    tokio::fs::write(&existing_from_xse, b"keep-xse")
        .await
        .unwrap();
    let docs_root = temp.path().join("DocsRoot");
    let xse_folder = docs_root.join("F4SE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    tokio::fs::write(xse_folder.join("crash-existing-xse.log"), b"new-xse")
        .await
        .unwrap();

    let request = test_standard_request(base.clone(), base.clone(), Some(docs_root), None);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled standard discovery should complete");

    assert_eq!(
        tokio::fs::read(&existing_from_base).await.unwrap(),
        b"keep-base"
    );
    assert!(
        conflicting_base.exists(),
        "conflicting base file must remain untouched rather than overwriting Crash Logs/"
    );
    assert_eq!(
        tokio::fs::read(&existing_from_xse).await.unwrap(),
        b"keep-xse"
    );
    assert_eq!(result.accepted_logs.len(), 2);
}

#[tokio::test]
async fn standard_discovery_with_glob_metacharacters_in_paths() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("[Modding]").join("CLASSIC");
    tokio::fs::create_dir_all(&base).await.unwrap();
    let base_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&base_log, b"log1").await.unwrap();
    let base_report = base.join("crash-2024-01-01-12-00-00-AUTOSCAN.md");
    tokio::fs::write(&base_report, b"report").await.unwrap();

    let docs_root = temp.path().join("My Games [F4]");
    let xse_folder = docs_root.join("F4SE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    let xse_log = xse_folder.join("crash-2024-01-01-13-00-00.log");
    tokio::fs::write(&xse_log, b"log2").await.unwrap();

    let custom_folder = temp.path().join("custom[1]");
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&custom_log, b"log3").await.unwrap();

    let request = test_standard_request(
        base.clone(),
        base.clone(),
        Some(docs_root),
        Some(custom_folder),
    );
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled standard discovery should complete");

    let crash_logs = base.join("Crash Logs");
    assert!(!base_log.exists());
    assert!(!base_report.exists());
    assert!(
        crash_logs
            .join("crash-2024-01-01-12-00-00-AUTOSCAN.md")
            .exists()
    );
    assert!(xse_log.exists());
    assert_eq!(result.accepted_logs.len(), 3);
    assert!(
        result
            .accepted_logs
            .contains(&crash_logs.join("crash-2024-01-01-12-00-00.log"))
    );
    assert!(
        result
            .accepted_logs
            .contains(&crash_logs.join("crash-2024-01-01-13-00-00.log"))
    );
    assert!(result.accepted_logs.contains(&custom_log));
}

#[tokio::test]
async fn standard_discovery_with_unbalanced_bracket_in_paths() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("CLASSIC [beta");
    tokio::fs::create_dir_all(&base).await.unwrap();
    let base_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&base_log, b"log1").await.unwrap();

    let custom_folder = temp.path().join("logs [old");
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&custom_log, b"log3").await.unwrap();

    let docs_root = temp.path().join("DocsRoot");
    let request = test_standard_request(
        base.clone(),
        base.clone(),
        Some(docs_root),
        Some(custom_folder),
    );
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled standard discovery should complete");

    assert_eq!(
        result.accepted_logs,
        vec![
            base.join("Crash Logs")
                .join("crash-2024-01-01-12-00-00.log"),
            custom_log,
        ]
    );
}

#[tokio::test]
async fn standard_discovery_skips_custom_folder_inside_simplified_logs() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let simplified = root.join("Simplified Logs");
    tokio::fs::create_dir_all(&simplified).await.unwrap();
    tokio::fs::write(
        simplified.join("crash-2024-01-01-12-00-00-simple.log"),
        b"simplified copy",
    )
    .await
    .unwrap();

    let docs_root = temp.path().join("DocsRoot");
    let request = test_standard_request(
        root.clone(),
        root.clone(),
        Some(docs_root),
        Some(simplified.clone()),
    );
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled standard discovery should complete");

    assert!(result.accepted_logs.is_empty());
    assert!(!result.searched_locations.contains(&simplified));
}

#[tokio::test]
async fn standard_discovery_io_error_preserves_file_io_error_prefix() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    tokio::fs::create_dir_all(&root).await.unwrap();

    // Blocking file at base_directory prevents creating `base_directory/Crash Logs`.
    let not_a_directory = temp.path().join("file-as-base");
    tokio::fs::write(&not_a_directory, b"blocking file")
        .await
        .unwrap();

    let docs_root = temp.path().join("DocsRoot");
    let request = test_standard_request(root, not_a_directory, Some(docs_root), None);
    let registry = VersionRegistry::embedded();
    let error = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .expect_err("file base directory must fail with a discovery I/O error");

    assert!(
        error.to_string().starts_with("File I/O error: "),
        "discovery error must preserve the 'File I/O error: ' prefix, got: {error}"
    );
}

#[tokio::test]
async fn cancellable_standard_discovery_stops_between_file_moves() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("CLASSIC");
    tokio::fs::create_dir_all(&base).await.unwrap();
    for index in 0..256 {
        tokio::fs::write(
            base.join(format!("crash-cancellable-standard-{index}.log")),
            b"cancellable standard fixture",
        )
        .await
        .unwrap();
    }

    let docs_root = temp.path().join("DocsRoot");
    let request = test_standard_request(base.clone(), base.clone(), Some(docs_root), None);
    let registry = VersionRegistry::embedded();
    let cancellation = Cancellation::new();
    let watcher_cancellation = cancellation.clone();
    let crash_logs_dir = base.join("Crash Logs");
    let watcher = tokio::spawn(async move {
        loop {
            if crash_logs_dir
                .read_dir()
                .is_ok_and(|mut entries| entries.next().is_some())
            {
                watcher_cancellation.cancel();
                break;
            }
            tokio::task::yield_now().await;
        }
    });

    let result = discover_scan_source(&request, registry, &cancellation)
        .await
        .unwrap();
    watcher.await.unwrap();

    assert!(result.is_none());
    let remaining = glob::glob(
        base.join("crash-*.log")
            .to_str()
            .expect("temporary path should be UTF-8"),
    )
    .unwrap()
    .count();
    assert!(
        remaining > 0,
        "cancellation should stop the move phase early"
    );
}

// ── Targeted discovery tests ────────────────────────────────────

#[tokio::test]
async fn targeted_explicit_file_accepts_any_name() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let log = temp.path().join("crash-2024-01-01-12-00-00.log");
    let txt = temp.path().join("notes.txt");
    tokio::fs::write(&log, b"log data").await.unwrap();
    tokio::fs::write(&txt, b"not a crash log name")
        .await
        .unwrap();

    let request = test_targeted_request(root, vec![log.clone(), txt.clone()]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.source, CrashLogScanDiscoverySource::Targeted);
    assert_eq!(result.accepted_logs, vec![log.clone(), txt.clone()]);
    assert!(result.rejected_inputs.is_empty());
    assert_eq!(result.searched_locations, vec![log, txt]);
}

#[tokio::test]
async fn targeted_rejects_inputs_inside_simplified_logs() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let simplified = root.join("Simplified Logs");
    tokio::fs::create_dir_all(&simplified).await.unwrap();
    let copy = simplified.join("crash-2024-01-01-12-00-00-simple.log");
    tokio::fs::write(&copy, b"simplified copy").await.unwrap();

    let request = test_targeted_request(root.to_path_buf(), vec![copy.clone(), simplified.clone()]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert!(result.accepted_logs.is_empty());
    let rejected: Vec<_> = result
        .rejected_inputs
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    assert_eq!(rejected, vec![copy, simplified]);
    assert!(
        result
            .rejected_inputs
            .iter()
            .all(|entry| entry.reason == SIMPLIFIED_LOGS_REJECTION)
    );
}

#[tokio::test]
async fn targeted_root_directory_skips_simplified_logs_copies() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let crash_logs = root.join("Crash Logs");
    let simplified = root.join("Simplified Logs");
    tokio::fs::create_dir_all(&crash_logs).await.unwrap();
    tokio::fs::create_dir_all(&simplified).await.unwrap();
    let original = crash_logs.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&original, b"crash log").await.unwrap();
    tokio::fs::write(
        simplified.join("crash-2024-01-01-12-00-00-simple.log"),
        b"simplified copy",
    )
    .await
    .unwrap();

    let request = test_targeted_request(root.to_path_buf(), vec![root.to_path_buf()]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.accepted_logs, vec![original]);
    assert!(result.rejected_inputs.is_empty());
}

#[tokio::test]
async fn targeted_directory_recursive_filters_crash_log_pattern() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let target = temp.path().join("logs");
    let sub = target.join("a").join("b");
    tokio::fs::create_dir_all(&sub).await.unwrap();
    tokio::fs::write(sub.join("crash-2024-01-01-12-00-00.log"), b"log1")
        .await
        .unwrap();
    tokio::fs::write(target.join("crash-2024-01-01-13-00-00.log"), b"log2")
        .await
        .unwrap();
    tokio::fs::write(sub.join("Buffout4.log"), b"explicit files only")
        .await
        .unwrap();

    let request = test_targeted_request(root, vec![target]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.accepted_logs.len(), 2);
    assert!(result.rejected_inputs.is_empty());
    assert!(
        result
            .accepted_logs
            .iter()
            .all(|path| matches_crash_log_pattern(path.as_path())),
        "directory inputs should resolve only crash-*.log files"
    );
}

#[tokio::test]
async fn targeted_directory_with_glob_metacharacters() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let sub = temp.path().join("mods[1]").join("nested");
    tokio::fs::create_dir_all(&sub).await.unwrap();
    let log = sub.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log, b"log1").await.unwrap();

    let request = test_targeted_request(root, vec![temp.path().join("mods[1]")]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.accepted_logs, vec![log]);
    assert!(result.rejected_inputs.is_empty());
}

#[tokio::test]
async fn targeted_deduplicates_preserving_first_seen_order() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let dir = temp.path().join("logs");
    tokio::fs::create_dir_all(&dir).await.unwrap();
    let first = dir.join("crash-2024-01-02-12-00-00.log");
    let second = dir.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&first, b"first").await.unwrap();
    tokio::fs::write(&second, b"second").await.unwrap();

    // Explicit `first`, duplicate via `..` segment, then parent directory containing both.
    let dotdot_first = dir
        .join("..")
        .join("logs")
        .join("crash-2024-01-02-12-00-00.log");
    let request = test_targeted_request(root, vec![first.clone(), dotdot_first, dir]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.accepted_logs, vec![first, second]);
    assert!(result.rejected_inputs.is_empty());
}

#[tokio::test]
async fn targeted_rejects_missing_path_and_empty_directory() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let empty_dir = temp.path().join("empty");
    tokio::fs::create_dir_all(&empty_dir).await.unwrap();
    let missing = temp.path().join("nonexistent_dir_xyz_123/crash-foo.log");

    let request = test_targeted_request(root, vec![missing.clone(), empty_dir.clone()]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert!(result.accepted_logs.is_empty());
    assert_eq!(result.rejected_inputs.len(), 2);
    assert_eq!(result.rejected_inputs[0].path, missing);
    assert!(result.rejected_inputs[0].reason.contains("does not exist"));
    assert_eq!(result.rejected_inputs[1].path, empty_dir);
    assert!(result.rejected_inputs[1].reason.contains("no crash-*.log"));
}

#[tokio::test]
async fn targeted_explicit_file_and_directory_resolve_independently() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let arbitrary = temp.path().join("my-notes.txt");
    tokio::fs::write(&arbitrary, b"explicit file intent")
        .await
        .unwrap();

    let nested = temp.path().join("logs");
    tokio::fs::create_dir_all(&nested).await.unwrap();
    let crash_log = nested.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&crash_log, b"crash data").await.unwrap();

    let request = test_targeted_request(root, vec![arbitrary.clone(), nested]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.accepted_logs, vec![arbitrary, crash_log]);
    assert!(result.rejected_inputs.is_empty());
}

#[tokio::test]
async fn targeted_empty_inputs_returns_empty_result() {
    let temp = TempDir::new().unwrap();
    let request = test_targeted_request(temp.path().to_path_buf(), vec![]);
    let registry = VersionRegistry::embedded();
    let result = discover_scan_source(&request, registry, &Cancellation::new())
        .await
        .unwrap()
        .expect("uncancelled targeted discovery should complete");

    assert_eq!(result.source, CrashLogScanDiscoverySource::Targeted);
    assert!(result.accepted_logs.is_empty());
    assert!(result.rejected_inputs.is_empty());
    assert!(result.searched_locations.is_empty());
}

#[tokio::test]
async fn cancellable_targeted_discovery_stops_inside_one_recursive_directory() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("CLASSIC");
    let target = temp.path().join("logs");
    let nested = target.join("nested");
    tokio::fs::create_dir_all(&nested).await.unwrap();
    for index in 0..2_000 {
        tokio::fs::write(
            nested.join(format!("crash-cancellable-targeted-{index}.log")),
            b"cancellable targeted fixture",
        )
        .await
        .unwrap();
    }

    let request = test_targeted_request(root, vec![target]);
    let registry = VersionRegistry::embedded();
    let cancellation = Cancellation::new();
    let watcher_cancellation = cancellation.clone();
    let watcher = tokio::spawn(async move {
        tokio::task::yield_now().await;
        watcher_cancellation.cancel();
    });

    let result = discover_scan_source(&request, registry, &cancellation)
        .await
        .unwrap();
    watcher.await.unwrap();

    assert!(result.is_none());
}
