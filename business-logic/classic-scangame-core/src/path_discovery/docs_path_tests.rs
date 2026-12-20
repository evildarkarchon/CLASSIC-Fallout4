use super::*;
use std::fs;
use tempfile::TempDir;

fn create_test_docs_structure(temp_dir: &Path, relative_path: &str) -> PathBuf {
    let docs_path = temp_dir.join(relative_path);
    fs::create_dir_all(&docs_path).unwrap();
    docs_path
}

fn local_share(home: &Path, relative_path: &str) -> PathBuf {
    home.join(".local/share").join(relative_path)
}

fn proton_docs_root(steam_library: &Path, relative_path: &str) -> PathBuf {
    steam_library
        .join("steamapps/compatdata/377160/pfx/drive_c/users/steamuser/My Documents")
        .join(relative_path)
}

#[test]
fn test_validate_docs_path_success() {
    let temp_dir = TempDir::new().unwrap();
    let docs_path = create_test_docs_structure(temp_dir.path(), "My Games/Fallout4");

    let finder = DocsPathFinder::new("My Games/Fallout4");
    assert!(finder.validate_docs_path(&docs_path).is_ok());
}

#[test]
fn test_validate_docs_path_not_found() {
    let finder = DocsPathFinder::new("My Games/Fallout4");
    let result = finder.validate_docs_path(Path::new("/nonexistent/path"));

    assert!(matches!(
        result,
        Err(DocsPathError::PathError(
            classic_shared_core::path_core::PathError::NotFound(_)
        ))
    ));
}

#[test]
fn test_find_docs_path_with_valid_cache() {
    let temp_dir = TempDir::new().unwrap();
    let docs_path = create_test_docs_structure(temp_dir.path(), "My Games/Fallout4");

    let finder = DocsPathFinder::new("My Games/Fallout4");
    assert_eq!(
        finder
            .find_docs_path(Some(docs_path.to_str().unwrap()))
            .unwrap(),
        docs_path
    );
}

#[test]
fn test_find_docs_path_fallback_to_platform_detection() {
    let finder = DocsPathFinder::new("NonExistentGame/VeryUnlikelyTestPath");
    let result = finder.find_docs_path(Some("/invalid/cache/path"));

    match result {
        Ok(path) => assert!(path.is_dir()),
        Err(e) => assert!(matches!(
            e,
            DocsPathError::NotFound
                | DocsPathError::PathError(classic_shared_core::path_core::PathError::NotFound(_))
        )),
    }
}

#[cfg(target_os = "windows")]
const DISCOVERABLE_RELATIVE_PATH: &str = "";

#[cfg(target_os = "windows")]
#[test]
fn valid_cached_docs_path_wins_over_a_discoverable_platform_path() {
    let finder = DocsPathFinder::new(DISCOVERABLE_RELATIVE_PATH);
    let discovered = finder
        .find_docs_path(None)
        .expect("platform discovery must find the Documents folder on Windows");
    let temp_dir = TempDir::new().unwrap();
    let cached = temp_dir.path().to_path_buf();
    assert_ne!(cached, discovered);

    let resolved = finder
        .find_docs_path(Some(cached.to_str().unwrap()))
        .expect("valid cached path resolves");

    assert_eq!(resolved, cached);
}

#[cfg(target_os = "windows")]
#[test]
fn invalid_cached_docs_path_falls_back_to_platform_discovery() {
    let finder = DocsPathFinder::new(DISCOVERABLE_RELATIVE_PATH);
    let discovered = finder
        .find_docs_path(None)
        .expect("platform discovery must find the Documents folder on Windows");
    let temp_dir = TempDir::new().unwrap();
    let missing = temp_dir.path().join("missing-cached-docs");

    let resolved = finder
        .find_docs_path(Some(missing.to_str().unwrap()))
        .expect("invalid cache falls back to discovery");

    assert_eq!(resolved, discovered);
}

#[test]
fn proton_docs_path_wins_over_valid_local_share() {
    let temp_dir = TempDir::new().unwrap();
    let home = temp_dir.path();
    let relative_path = "My Games/Fallout4";
    let steam_library = home.join("steam-library");
    let proton_path = proton_docs_root(&steam_library, relative_path);
    let local_share_path = local_share(home, relative_path);

    fs::create_dir_all(&proton_path).unwrap();
    fs::create_dir_all(&local_share_path).unwrap();

    let finder = DocsPathFinder::new(relative_path).with_steam_app_id(377160);
    assert_eq!(
        finder
            .find_docs_path_linux_with(home, Ok(steam_library))
            .unwrap(),
        proton_path
    );
}

#[test]
fn steam_lookup_failure_proton_falls_back_to_local_share() {
    let temp_dir = TempDir::new().unwrap();
    let home = temp_dir.path();
    let relative_path = "My Games/Fallout4";
    let local_share_path = local_share(home, relative_path);

    fs::create_dir_all(&local_share_path).unwrap();

    let finder = DocsPathFinder::new(relative_path).with_steam_app_id(377160);
    assert_eq!(
        finder
            .find_docs_path_linux_with(home, Err(DocsPathError::NotFound))
            .unwrap(),
        local_share_path
    );
}

#[test]
fn invalid_proton_docs_path_falls_back_to_local_share() {
    let temp_dir = TempDir::new().unwrap();
    let home = temp_dir.path();
    let relative_path = "My Games/Fallout4";
    let steam_library = home.join("steam-library");
    let local_share_path = local_share(home, relative_path);

    fs::create_dir_all(&steam_library).unwrap();
    fs::create_dir_all(&local_share_path).unwrap();

    let finder = DocsPathFinder::new(relative_path).with_steam_app_id(377160);
    assert_eq!(
        finder
            .find_docs_path_linux_with(home, Ok(steam_library))
            .unwrap(),
        local_share_path
    );
}

#[test]
fn legacy_local_share_regression_still_works_without_proton() {
    let temp_dir = TempDir::new().unwrap();
    let home = temp_dir.path();
    let relative_path = "My Games/Fallout4";
    let local_share_path = local_share(home, relative_path);

    fs::create_dir_all(&local_share_path).unwrap();

    let finder = DocsPathFinder::new(relative_path).with_steam_app_id(377160);
    assert_eq!(
        finder
            .find_docs_path_linux_with(
                home,
                Err(DocsPathError::SteamLibraryNotFound(
                    home.join(".local/share/Steam/steamapps/libraryfolders.vdf"),
                )),
            )
            .unwrap(),
        local_share_path
    );
}

#[test]
fn proton_path_ignored_when_steam_app_id_unset() {
    let temp_dir = TempDir::new().unwrap();
    let home = temp_dir.path();
    let relative_path = "My Games/Fallout4";
    let steam_library = home.join("steam-library");
    let proton_path = proton_docs_root(&steam_library, relative_path);
    let local_share_path = local_share(home, relative_path);

    fs::create_dir_all(&proton_path).unwrap();
    fs::create_dir_all(&local_share_path).unwrap();

    let finder = DocsPathFinder::new(relative_path);
    assert_eq!(
        finder
            .find_docs_path_linux_with(home, Ok(steam_library))
            .unwrap(),
        local_share_path
    );
}
