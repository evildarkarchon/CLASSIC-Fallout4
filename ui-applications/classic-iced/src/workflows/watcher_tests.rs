use tempfile::TempDir;

use super::*;

#[test]
fn watch_directories_subscription_constructs_for_paused_empty_and_active_dirs() {
    let temp = TempDir::new().expect("temp dir should be created");
    let _paused = watch_directories_subscription(vec![temp.path().to_path_buf()], true);
    let _empty = watch_directories_subscription(Vec::new(), false);
    let _active = watch_directories_subscription(vec![temp.path().to_path_buf()], false);
}
