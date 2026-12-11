// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::TempDir;

#[tokio::test]
async fn test_ensure_directories() {
    let temp = TempDir::new().unwrap();
    let collector = LogCollector::new(temp.path().to_path_buf(), None, None);

    assert!(collector.ensure_directories(None).await.unwrap());

    assert!(collector.crash_logs_dir().exists());
    assert!(collector.pastebin_dir().exists());
}

#[tokio::test]
async fn test_move_files() {
    let temp = TempDir::new().unwrap();
    let base = temp.path();

    // Create a test crash log file
    let test_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&test_log, b"test crash log")
        .await
        .unwrap();

    let crash_logs = base.join("Crash Logs");
    tokio::fs::create_dir_all(&crash_logs).await.unwrap();

    let collector = LogCollector::new(base.to_path_buf(), None, None);
    let moved = collector.move_from_base_folder().await.unwrap();

    assert_eq!(moved, 1);
    assert!(!test_log.exists()); // Original should be gone
    assert!(crash_logs.join("crash-2024-01-01-12-00-00.log").exists()); // Moved to Crash Logs
}

#[tokio::test]
async fn test_copy_files() {
    let temp = TempDir::new().unwrap();
    let base = temp.path();

    // Create XSE folder with test log
    let xse_folder = base.join("XSE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    let xse_log = xse_folder.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&xse_log, b"test xse log").await.unwrap();

    let crash_logs = base.join("Crash Logs");
    tokio::fs::create_dir_all(&crash_logs).await.unwrap();

    let collector = LogCollector::new(base.to_path_buf(), Some(xse_folder.clone()), None);
    let copied = collector.copy_from_xse_folder().await.unwrap();

    assert_eq!(copied, 1);
    assert!(xse_log.exists()); // Original should still exist
    assert!(crash_logs.join("crash-2024-01-01-12-00-00.log").exists()); // Copied to Crash Logs
}

#[tokio::test]
async fn test_collect_all() {
    let temp = TempDir::new().unwrap();
    let base = temp.path();

    // Create test logs in various locations
    let log1 = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log1, b"log1").await.unwrap();

    let xse_folder = base.join("XSE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    let log2 = xse_folder.join("crash-2024-01-01-13-00-00.log");
    tokio::fs::write(&log2, b"log2").await.unwrap();

    let custom_folder = base.join("Custom");
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();
    let log3 = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&log3, b"log3").await.unwrap();

    let collector = LogCollector::new(
        base.to_path_buf(),
        Some(xse_folder),
        Some(custom_folder.clone()),
    );

    let logs = collector.collect_all().await.unwrap();

    // Should find all 3 logs
    assert_eq!(logs.len(), 3);

    // log1 should be moved to Crash Logs
    assert!(!log1.exists());

    // log2 should be copied to Crash Logs (original still exists)
    assert!(log2.exists());

    // log3 should remain in custom folder
    assert!(log3.exists());
}

#[tokio::test]
async fn test_new_for_scan_keeps_custom_folder_additive_to_xse_folder() {
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("app");
    let data = temp.path().join("CLASSIC Data");
    let xse_folder = temp.path().join("docs").join("F4SE");
    let custom_folder = temp.path().join("custom");

    tokio::fs::create_dir_all(&base).await.unwrap();
    tokio::fs::create_dir_all(&data).await.unwrap();
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();

    let xse_path_for_yaml = xse_folder.to_string_lossy().replace('\\', "/");
    tokio::fs::write(
        data.join("CLASSIC Fallout4 Local.yaml"),
        format!("Game_Info:\n  Docs_Folder_XSE: {xse_path_for_yaml}\n"),
    )
    .await
    .unwrap();

    let xse_log = xse_folder.join("crash-2024-01-01-13-00-00.log");
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&xse_log, b"xse log").await.unwrap();
    tokio::fs::write(&custom_log, b"custom log").await.unwrap();

    let collector = LogCollector::new_for_scan(
        base.clone(),
        &data,
        "Fallout4",
        "auto",
        None,
        Some(custom_folder.clone()),
    );

    let logs = collector.collect_all().await.unwrap();

    assert_eq!(logs.len(), 2);
    assert!(
        xse_log.exists(),
        "XSE source log should be copied, not moved"
    );
    assert!(
        base.join("Crash Logs")
            .join("crash-2024-01-01-13-00-00.log")
            .exists(),
        "standard XSE crash logs should still be imported"
    );
    assert!(
        logs.contains(&custom_log),
        "custom folder logs should remain part of discovery"
    );
}

// ── Targeted input resolution tests ─────────────────────────────

#[tokio::test]
async fn test_targeted_explicit_file() {
    let temp = TempDir::new().unwrap();
    let log = temp.path().join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log, b"log data").await.unwrap();

    let res = resolve_targeted_inputs(vec![log.clone()]).await;
    assert_eq!(res.logs.len(), 1);
    assert_eq!(res.logs[0], log);
    assert!(res.rejected.is_empty());
}

#[tokio::test]
async fn test_targeted_rejects_inputs_inside_simplified_logs() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let simplified = root.join("Simplified Logs");
    tokio::fs::create_dir_all(&simplified).await.unwrap();
    let copy = simplified.join("crash-2024-01-01-12-00-00-simple.log");
    tokio::fs::write(&copy, b"simplified copy").await.unwrap();

    let res = resolve_targeted_inputs_excluding_simplified_logs(
        vec![copy.clone(), simplified.clone()],
        root,
        None,
    )
    .await
    .expect("uncancelled resolution should complete");

    assert!(res.logs.is_empty());
    let rejected: Vec<_> = res.rejected.iter().map(|r| r.path.clone()).collect();
    assert_eq!(rejected, vec![copy, simplified]);
    assert!(
        res.rejected
            .iter()
            .all(|r| r.reason == SIMPLIFIED_LOGS_REJECTION)
    );
}

#[tokio::test]
async fn test_targeted_root_directory_skips_simplified_logs_copies() {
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

    let excluding =
        resolve_targeted_inputs_excluding_simplified_logs(vec![root.to_path_buf()], root, None)
            .await
            .expect("uncancelled resolution should complete");
    let unrestricted = resolve_targeted_inputs(vec![root.to_path_buf()]).await;

    assert_eq!(excluding.logs, vec![original]);
    assert!(excluding.rejected.is_empty());
    assert_eq!(
        unrestricted.logs.len(),
        2,
        "the public resolver keeps its documented behavior and finds both files"
    );
}

#[tokio::test]
async fn test_targeted_directory_recursive() {
    let temp = TempDir::new().unwrap();
    let sub = temp.path().join("a").join("b");
    tokio::fs::create_dir_all(&sub).await.unwrap();
    tokio::fs::write(sub.join("crash-2024-01-01-12-00-00.log"), b"log1")
        .await
        .unwrap();
    tokio::fs::write(temp.path().join("crash-2024-01-01-13-00-00.log"), b"log2")
        .await
        .unwrap();
    tokio::fs::write(sub.join("Buffout4.log"), b"explicit files only")
        .await
        .unwrap();

    let res = resolve_targeted_inputs(vec![temp.path().to_path_buf()]).await;
    assert_eq!(res.logs.len(), 2);
    assert!(res.rejected.is_empty());
    assert!(
        res.logs
            .iter()
            .all(|path| matches_crash_log_pattern(path.as_path())),
        "directory inputs should still resolve only crash-*.log files"
    );
}

#[tokio::test]
async fn test_targeted_directory_with_glob_metacharacters() {
    let temp = TempDir::new().unwrap();
    let sub = temp.path().join("mods[1]").join("nested");
    tokio::fs::create_dir_all(&sub).await.unwrap();
    let log = sub.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log, b"log1").await.unwrap();

    let res = resolve_targeted_inputs(vec![temp.path().join("mods[1]")]).await;
    assert_eq!(res.logs, vec![log]);
    assert!(res.rejected.is_empty());
}

#[test]
fn test_literal_dir_glob_escapes_directory_only() {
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
async fn test_standard_collection_with_glob_metacharacters_in_paths() {
    // Standard discovery builds its globs from configured directories, so a
    // balanced `[...]` in any of them must stay literal rather than becoming
    // a character class that matches nothing.
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("[Modding]").join("CLASSIC");
    tokio::fs::create_dir_all(&base).await.unwrap();
    let base_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&base_log, b"log1").await.unwrap();
    let base_report = base.join("crash-2024-01-01-12-00-00-AUTOSCAN.md");
    tokio::fs::write(&base_report, b"report").await.unwrap();

    let xse_folder = temp.path().join("My Games [F4]").join("F4SE");
    tokio::fs::create_dir_all(&xse_folder).await.unwrap();
    let xse_log = xse_folder.join("crash-2024-01-01-13-00-00.log");
    tokio::fs::write(&xse_log, b"log2").await.unwrap();

    let custom_folder = temp.path().join("custom[1]");
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&custom_log, b"log3").await.unwrap();

    let collector = LogCollector::new(base.clone(), Some(xse_folder), Some(custom_folder.clone()));
    let logs = collector.collect_all().await.unwrap();

    let crash_logs = base.join("Crash Logs");
    assert!(!base_log.exists());
    assert!(!base_report.exists());
    assert!(
        crash_logs
            .join("crash-2024-01-01-12-00-00-AUTOSCAN.md")
            .exists()
    );
    assert!(xse_log.exists());
    assert_eq!(logs.len(), 3);
    assert!(logs.contains(&crash_logs.join("crash-2024-01-01-12-00-00.log")));
    assert!(logs.contains(&crash_logs.join("crash-2024-01-01-13-00-00.log")));
    assert!(logs.contains(&custom_log));
}

#[tokio::test]
async fn test_standard_collection_with_unbalanced_bracket_in_paths() {
    // An unescaped lone `[` makes the whole pattern invalid, which used to
    // surface as an infrastructure error instead of a normal scan.
    let temp = TempDir::new().unwrap();
    let base = temp.path().join("CLASSIC [beta");
    tokio::fs::create_dir_all(&base).await.unwrap();
    let base_log = base.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&base_log, b"log1").await.unwrap();

    let custom_folder = temp.path().join("logs [old");
    tokio::fs::create_dir_all(&custom_folder).await.unwrap();
    let custom_log = custom_folder.join("crash-2024-01-01-14-00-00.log");
    tokio::fs::write(&custom_log, b"log3").await.unwrap();

    let collector = LogCollector::new(base.clone(), None, Some(custom_folder));
    let logs = collector.collect_all().await.unwrap();

    assert_eq!(
        logs,
        vec![
            base.join("Crash Logs")
                .join("crash-2024-01-01-12-00-00.log"),
            custom_log,
        ]
    );
}

#[tokio::test]
async fn test_targeted_duplicate_file() {
    let temp = TempDir::new().unwrap();
    let log = temp.path().join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log, b"data").await.unwrap();

    let res = resolve_targeted_inputs(vec![log.clone(), log.clone()]).await;
    assert_eq!(res.logs.len(), 1, "duplicate file should be deduplicated");
    assert!(res.rejected.is_empty());
}

#[tokio::test]
async fn test_targeted_file_plus_parent_dir_deduplicates() {
    let temp = TempDir::new().unwrap();
    let log = temp.path().join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&log, b"data").await.unwrap();

    let res = resolve_targeted_inputs(vec![log.clone(), temp.path().to_path_buf()]).await;
    assert_eq!(
        res.logs.len(),
        1,
        "file + parent dir should deduplicate to one entry"
    );
}

#[tokio::test]
async fn test_targeted_explicit_regular_file_accepts_any_name() {
    let temp = TempDir::new().unwrap();
    let txt = temp.path().join("notes.txt");
    tokio::fs::write(&txt, b"not a log").await.unwrap();

    let res = resolve_targeted_inputs(vec![txt.clone()]).await;
    assert_eq!(res.logs, vec![txt]);
    assert!(res.rejected.is_empty());
}

#[tokio::test]
async fn test_targeted_missing_path_rejected() {
    let missing = PathBuf::from("nonexistent_dir_xyz_123/crash-foo.log");
    let res = resolve_targeted_inputs(vec![missing]).await;
    assert!(res.logs.is_empty());
    assert_eq!(res.rejected.len(), 1);
    assert!(res.rejected[0].reason.contains("does not exist"));
}

#[tokio::test]
async fn test_targeted_empty_dir_rejected() {
    let temp = TempDir::new().unwrap();
    let res = resolve_targeted_inputs(vec![temp.path().to_path_buf()]).await;
    assert!(res.logs.is_empty());
    assert_eq!(res.rejected.len(), 1);
    assert!(res.rejected[0].reason.contains("no crash-*.log"));
}

#[tokio::test]
async fn test_targeted_explicit_file_and_directory_resolve_independently() {
    let temp = TempDir::new().unwrap();
    let arbitrary = temp.path().join("my-notes.txt");
    tokio::fs::write(&arbitrary, b"explicit file intent")
        .await
        .unwrap();

    let nested = temp.path().join("logs");
    tokio::fs::create_dir_all(&nested).await.unwrap();
    let crash_log = nested.join("crash-2024-01-01-12-00-00.log");
    tokio::fs::write(&crash_log, b"crash data").await.unwrap();

    let res = resolve_targeted_inputs(vec![arbitrary.clone(), nested]).await;
    assert_eq!(
        res.logs.len(),
        2,
        "explicit file and directory crash log should both resolve"
    );
    assert!(
        res.logs.contains(&arbitrary),
        "explicit files keep arbitrary names"
    );
    assert!(
        res.logs.contains(&crash_log),
        "directories still filter to crash-*.log"
    );
    assert!(res.rejected.is_empty());
}

#[tokio::test]
async fn test_targeted_empty_inputs() {
    let res = resolve_targeted_inputs(vec![]).await;
    assert!(res.logs.is_empty());
    assert!(res.rejected.is_empty());
}

#[tokio::test]
async fn test_collect_all_unchanged_regression() {
    let temp = TempDir::new().unwrap();
    let base = temp.path();

    let log = base.join("crash-2024-06-01-10-00-00.log");
    tokio::fs::write(&log, b"regression test").await.unwrap();

    let collector = LogCollector::new(base.to_path_buf(), None, None);
    let logs = collector.collect_all().await.unwrap();

    assert_eq!(logs.len(), 1);
    assert!(!log.exists(), "log should be moved into Crash Logs");
    assert!(
        base.join("Crash Logs")
            .join("crash-2024-06-01-10-00-00.log")
            .exists()
    );
}

#[tokio::test]
async fn cancellable_standard_collection_stops_between_file_moves() {
    let temp = TempDir::new().unwrap();
    let base = temp.path();
    for index in 0..256 {
        tokio::fs::write(
            base.join(format!("crash-cancellable-standard-{index}.log")),
            b"cancellable standard fixture",
        )
        .await
        .unwrap();
    }
    let collector = LogCollector::new(base.to_path_buf(), None, None);
    let cancellation = Arc::new(AtomicBool::new(false));
    let watcher_cancellation = Arc::clone(&cancellation);
    let crash_logs_dir = collector.crash_logs_dir().to_path_buf();
    let watcher = tokio::spawn(async move {
        loop {
            if crash_logs_dir
                .read_dir()
                .is_ok_and(|mut entries| entries.next().is_some())
            {
                watcher_cancellation.store(true, Ordering::Release);
                break;
            }
            tokio::task::yield_now().await;
        }
    });

    let result = collector
        .collect_all_with_cancellation(Some(&cancellation))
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

#[tokio::test]
async fn cancellable_targeted_resolution_stops_inside_one_recursive_directory() {
    let temp = TempDir::new().unwrap();
    let nested = temp.path().join("nested");
    tokio::fs::create_dir_all(&nested).await.unwrap();
    for index in 0..2_000 {
        tokio::fs::write(
            nested.join(format!("crash-cancellable-targeted-{index}.log")),
            b"cancellable targeted fixture",
        )
        .await
        .unwrap();
    }
    let cancellation = Arc::new(AtomicBool::new(false));
    let watcher_cancellation = Arc::clone(&cancellation);
    let watcher = tokio::spawn(async move {
        tokio::task::yield_now().await;
        watcher_cancellation.store(true, Ordering::Release);
    });

    let result = resolve_targeted_inputs_until_cancelled(
        vec![temp.path().to_path_buf()],
        None,
        Some(&cancellation),
    )
    .await;
    watcher.await.unwrap();

    assert!(result.is_none());
}
