use super::*;
use tempfile::TempDir;

#[test]
fn check_fcx_config_issues_detects_all_four_fallout4_mod_issues() {
    let temp = TempDir::new().unwrap();
    let plugins = temp.path().join("Data").join("F4SE").join("Plugins");
    std::fs::create_dir_all(&plugins).unwrap();

    std::fs::write(
        plugins.join("ESPExplorer.ini"),
        "[General]\nHotKey = ; F10\n",
    )
    .unwrap();
    std::fs::write(plugins.join("EPO.ini"), "[Particles]\niMaxDesired = 8000\n").unwrap();
    std::fs::write(
        plugins.join("F4EE.ini"),
        "[CharGen]\nbUnlockHeadParts = 0\nbUnlockTints = 0\n",
    )
    .unwrap();
    std::fs::write(
        plugins.join("HighFPSPhysicsFix.ini"),
        "[Limiter]\nLoadingScreenFPS = 350.0\n",
    )
    .unwrap();

    let issues = check_fcx_config_issues(temp.path(), GameId::Fallout4).unwrap();
    assert_eq!(issues.len(), 5);
    assert!(
        issues
            .iter()
            .any(|i| i.setting == "HotKey" && i.recommended_value == "0x79")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.setting == "iMaxDesired" && i.recommended_value == "5000")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.setting == "bUnlockHeadParts" && i.recommended_value == "1")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.setting == "bUnlockTints" && i.recommended_value == "1")
    );
    assert!(
        issues
            .iter()
            .any(|i| i.setting == "LoadingScreenFPS" && i.recommended_value == "600.0")
    );

    // Fallout 4 VR shares the Fallout 4 mod INI checks.
    let vr_issues = check_fcx_config_issues(temp.path(), GameId::Fallout4VR).unwrap();
    assert_eq!(vr_issues.len(), 5);
}

#[test]
fn check_fcx_config_issues_ignores_compliant_settings_and_empty_roots() {
    let temp = TempDir::new().unwrap();
    assert!(
        check_fcx_config_issues(temp.path(), GameId::Fallout4)
            .unwrap()
            .is_empty()
    );

    let plugins = temp.path().join("Data").join("F4SE").join("Plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    std::fs::write(
        plugins.join("ESPExplorer.ini"),
        "[General]\nHotKey = 0x79\n",
    )
    .unwrap();
    std::fs::write(plugins.join("EPO.ini"), "[Particles]\niMaxDesired = 5000\n").unwrap();
    std::fs::write(
        plugins.join("F4EE.ini"),
        "[CharGen]\nbUnlockHeadParts = 1\nbUnlockTints = 1\n",
    )
    .unwrap();
    std::fs::write(
        plugins.join("HighFPSPhysicsFix.ini"),
        "[Limiter]\nLoadingScreenFPS = 600.0\n",
    )
    .unwrap();

    let issues = check_fcx_config_issues(temp.path(), GameId::Fallout4).unwrap();
    assert!(issues.is_empty());
}

#[test]
fn check_fcx_config_issues_propagates_missing_root_and_malformed_targeted_ini() {
    let temp = TempDir::new().unwrap();
    let missing = temp.path().join("missing-root");
    let err = check_fcx_config_issues(&missing, GameId::Fallout4).unwrap_err();
    assert!(matches!(err, FcxConfigError::GameRootNotFound(path) if path == missing));

    // Malformed targeted INI must fail rather than silently returning Ok(vec![]).
    let bad_ini = temp.path().join("f4ee.ini");
    std::fs::write(&bad_ini, "[CharGen\nbUnlockHeadParts = 0\n").unwrap();
    let err = check_fcx_config_issues(temp.path(), GameId::Fallout4).unwrap_err();
    assert!(matches!(err, FcxConfigError::ParseIni { path, .. } if path == bad_ini));
}

#[test]
fn check_fcx_config_issues_ignores_malformed_unrelated_ini_files() {
    let temp = TempDir::new().unwrap();
    std::fs::write(temp.path().join("unrelated.ini"), "[Broken\nkey = val\n").unwrap();

    let issues = check_fcx_config_issues(temp.path(), GameId::Fallout4).unwrap();
    assert!(issues.is_empty());
}
