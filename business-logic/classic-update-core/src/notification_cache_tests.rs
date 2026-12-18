use super::*;
use std::collections::HashMap;

const TEST_OWNER: &str = "evildarkarchon";
const TEST_REPO: &str = "CLASSIC-Fallout4";

fn env_from_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    move |key: &str| map.get(key).cloned()
}

#[cfg(target_os = "windows")]
#[test]
fn windows_prefers_localappdata_over_appdata() {
    let env = env_from_map(&[
        ("LOCALAPPDATA", "C:\\Users\\me\\AppData\\Local"),
        ("APPDATA", "C:\\Users\\me\\AppData\\Roaming"),
    ]);
    let dir = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap();
    let dir_str = dir.to_string_lossy();
    assert!(
        dir_str.contains("AppData\\Local\\CLASSIC\\app-notification"),
        "LOCALAPPDATA must win over APPDATA, got {dir_str}",
    );
}

#[cfg(target_os = "windows")]
#[test]
fn windows_falls_back_to_appdata_when_localappdata_missing() {
    let env = env_from_map(&[("APPDATA", "C:\\Users\\me\\AppData\\Roaming")]);
    let dir = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap();
    assert!(
        dir.ends_with(format!(
            "CLASSIC\\app-notification\\{TEST_OWNER}\\{TEST_REPO}"
        )),
        "expected owner/repo-namespaced path, got {}",
        dir.display(),
    );
}

#[cfg(target_os = "windows")]
#[test]
fn windows_errors_when_both_env_vars_missing() {
    let env = env_from_map(&[]);
    let err = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap_err();
    assert!(
        matches!(err, PathError::InvalidPath(_)),
        "missing LOCALAPPDATA+APPDATA must yield InvalidPath, got {err:?}"
    );
}

#[cfg(not(target_os = "windows"))]
#[test]
fn unix_prefers_xdg_cache_home_over_home() {
    let env = env_from_map(&[
        ("XDG_CACHE_HOME", "/var/cache/custom"),
        ("HOME", "/home/me"),
    ]);
    let dir = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap();
    assert!(dir.starts_with("/var/cache/custom/CLASSIC/app-notification"));
    assert!(dir.ends_with(format!("{TEST_OWNER}/{TEST_REPO}")));
}

#[cfg(not(target_os = "windows"))]
#[test]
fn unix_falls_back_to_home_dot_cache_when_xdg_missing() {
    let env = env_from_map(&[("HOME", "/home/me")]);
    let dir = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap();
    assert_eq!(
        dir,
        std::path::PathBuf::from(format!(
            "/home/me/.cache/CLASSIC/app-notification/{TEST_OWNER}/{TEST_REPO}"
        ))
    );
}

#[cfg(not(target_os = "windows"))]
#[test]
fn unix_errors_when_both_env_vars_missing() {
    let env = env_from_map(&[]);
    let err = notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env).unwrap_err();
    assert!(matches!(err, PathError::InvalidPath(_)));
}

#[test]
fn missing_cache_root_error_message_is_unchanged() {
    let err =
        notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env_from_map(&[])).unwrap_err();
    #[cfg(target_os = "windows")]
    let missing = "neither LOCALAPPDATA nor APPDATA is set";
    #[cfg(not(target_os = "windows"))]
    let missing = "neither XDG_CACHE_HOME nor HOME is set";
    assert_eq!(
        err.to_string(),
        format!("Invalid path: {missing}; cannot resolve notification cache directory")
    );
}

#[test]
fn notification_cache_is_disjoint_from_yaml_data_cache() {
    #[cfg(target_os = "windows")]
    let (env_pairs, root) = (
        [("LOCALAPPDATA", "C:\\Users\\me\\AppData\\Local")],
        PathBuf::from("C:\\Users\\me\\AppData\\Local"),
    );
    #[cfg(not(target_os = "windows"))]
    let (env_pairs, root) = ([("HOME", "/home/me")], PathBuf::from("/home/me/.cache"));

    let yaml = classic_config_core::yaml_cache_dir_with_env(env_from_map(&env_pairs)).unwrap();
    let notification =
        notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env_from_map(&env_pairs)).unwrap();

    assert_eq!(yaml, root.join("CLASSIC").join("yaml-cache"));
    assert_eq!(
        notification,
        root.join("CLASSIC")
            .join("app-notification")
            .join(TEST_OWNER)
            .join(TEST_REPO)
    );
    assert!(!notification.starts_with(&yaml));
    assert!(!yaml.starts_with(&notification));
}

#[test]
fn notification_cache_namespaces_by_owner_repo() {
    #[cfg(target_os = "windows")]
    let env_pairs = [("LOCALAPPDATA", "C:\\Users\\me\\AppData\\Local")];
    #[cfg(not(target_os = "windows"))]
    let env_pairs = [("HOME", "/home/me")];

    let dir_a =
        notification_cache_dir_with_env(TEST_OWNER, "repo-a", env_from_map(&env_pairs)).unwrap();
    let dir_b =
        notification_cache_dir_with_env(TEST_OWNER, "repo-b", env_from_map(&env_pairs)).unwrap();
    let dir_c =
        notification_cache_dir_with_env("other-owner", "repo-a", env_from_map(&env_pairs)).unwrap();

    assert_ne!(dir_a, dir_b);
    assert_ne!(dir_a, dir_c);
    assert_ne!(dir_b, dir_c);
}

fn invalid_owner_err(owner: &str, repo: &str) -> PathError {
    let env = env_from_map(&[("LOCALAPPDATA", "C:\\tmp"), ("HOME", "/tmp")]);
    notification_cache_dir_with_env(owner, repo, env).unwrap_err()
}

#[test]
fn rejects_empty_owner_and_repo() {
    let err = invalid_owner_err("", TEST_REPO);
    assert!(
        matches!(err, PathError::InvalidPath(ref m) if m.contains("owner") && m.contains("empty"))
    );
    let err = invalid_owner_err(TEST_OWNER, "");
    assert!(matches!(err, PathError::InvalidPath(ref m) if m.contains("repo")));
}

#[test]
fn rejects_path_separators_traversal_whitespace_and_oversized_segments() {
    for poisoned in [
        "bad/seg", "bad\\seg", "bad:seg", "bad\0seg", ".", "..", "bad seg",
    ] {
        assert!(matches!(
            invalid_owner_err(poisoned, TEST_REPO),
            PathError::InvalidPath(_)
        ));
        assert!(matches!(
            invalid_owner_err(TEST_OWNER, poisoned),
            PathError::InvalidPath(_)
        ));
    }

    let too_long = "a".repeat(MAX_SEGMENT_LEN + 1);
    let err = invalid_owner_err(&too_long, TEST_REPO);
    assert!(matches!(err, PathError::InvalidPath(ref m) if m.contains("exceeds")));

    let at_limit = "a".repeat(MAX_SEGMENT_LEN);
    #[cfg(target_os = "windows")]
    let env_pairs = [("LOCALAPPDATA", "C:\\tmp")];
    #[cfg(not(target_os = "windows"))]
    let env_pairs = [("HOME", "/tmp")];
    notification_cache_dir_with_env(&at_limit, TEST_REPO, env_from_map(&env_pairs)).unwrap();
}

#[test]
fn ensure_notification_cache_dir_with_env_creates_namespaced_directory() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().to_string_lossy().to_string();
    #[cfg(target_os = "windows")]
    let env_pairs = [("LOCALAPPDATA", root.as_str())];
    #[cfg(not(target_os = "windows"))]
    let env_pairs = [("XDG_CACHE_HOME", root.as_str())];

    let dir =
        ensure_notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env_from_map(&env_pairs))
            .unwrap();
    assert!(dir.exists() && dir.is_dir());
    let dir2 =
        ensure_notification_cache_dir_with_env(TEST_OWNER, TEST_REPO, env_from_map(&env_pairs))
            .unwrap();
    assert_eq!(dir, dir2);
}
