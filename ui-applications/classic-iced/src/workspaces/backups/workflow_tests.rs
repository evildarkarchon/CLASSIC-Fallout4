use classic_shared_core::get_runtime;
use tempfile::TempDir;

use super::*;

#[test]
fn query_create_restore_and_remove_backup_round_trip() {
    let temp = TempDir::new().expect("temp dir");
    let game_root = temp.path().to_path_buf();
    let xse_dll = game_root.join("f4se_1_10_163.dll");
    std::fs::write(&xse_dll, b"original-f4se-bytes").expect("write f4se dll");

    get_runtime().block_on(async {
        let initial = query_all_backup_infos(game_root.clone()).await;
        assert!(initial.iter().all(|s| !s.exists));

        // Create backup
        let created = execute_backup_operation(
            game_root.clone(),
            BackupType::XSE,
            BackupOperationKind::Create,
        )
        .await;
        assert!(
            created.result.is_ok(),
            "create should succeed: {:?}",
            created.result
        );
        assert!(created.refreshed_snapshots[0].exists);
        assert_eq!(created.refreshed_snapshots[0].file_count, 1);
        assert!(created.refreshed_snapshots[0].last_snapshot.is_some());

        // Modify game-root file, then restore
        std::fs::write(&xse_dll, b"corrupted").expect("overwrite dll");
        let restored = execute_backup_operation(
            game_root.clone(),
            BackupType::XSE,
            BackupOperationKind::Restore,
        )
        .await;
        assert!(
            restored.result.is_ok(),
            "restore should succeed: {:?}",
            restored.result
        );
        assert_eq!(std::fs::read(&xse_dll).unwrap(), b"original-f4se-bytes");

        // Remove backup
        let removed = execute_backup_operation(
            game_root.clone(),
            BackupType::XSE,
            BackupOperationKind::Remove,
        )
        .await;
        assert!(
            removed.result.is_ok(),
            "remove should succeed: {:?}",
            removed.result
        );
        assert!(!removed.refreshed_snapshots[0].exists);
        assert_eq!(removed.refreshed_snapshots[0].file_count, 0);
    });
}
