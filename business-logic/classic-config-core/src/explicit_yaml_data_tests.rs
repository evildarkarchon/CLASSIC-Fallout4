// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::{
    ExplicitYamlDataLoadError, ExplicitYamlDataRequest, ExplicitYamlDataRole, GameDataRole,
    load_explicit_yaml_data,
};
use classic_shared_core::GameId;
use std::path::PathBuf;
use tempfile::tempdir;

const MAIN_YAML: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Explicit autoscan"
catch_log_records: []
"#;

const GAME_YAML: &str = r#"schema_version: "1.0"
Game_Info:
  Main_Root_Name: "Fallout 4"
  XSE_Acronym: "F4SE"
  GameVersion: "1.10.163"
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_FREQ: []
Mods_SOLU: []
"#;

const EMPTY_IGNORE_YAML: &str = "CLASSIC_Ignore_Fallout4: []\n";

fn write_explicit_files(
    root: &std::path::Path,
    main: &[u8],
    game: &[u8],
    ignore: &[u8],
) -> (PathBuf, PathBuf, PathBuf) {
    let main_path = root.join("tool-selected-main.fixture");
    let game_path = root.join("tool-selected-game.fixture");
    let ignore_path = root.join("tool-selected-ignore.fixture");
    std::fs::write(&main_path, main).expect("main fixture should be written");
    std::fs::write(&game_path, game).expect("game fixture should be written");
    std::fs::write(&ignore_path, ignore).expect("ignore fixture should be written");
    (main_path, game_path, ignore_path)
}

#[tokio::test]
async fn explicit_loader_uses_caller_selected_files_and_accepts_empty_local_ignore() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("strict explicit YAML Data should load");

    assert_eq!(snapshot.game_data_role(), GameDataRole::Fallout4);
    assert_eq!(snapshot.yaml_data().classic_version, "9.1.0");
    assert_eq!(snapshot.yaml_data().autoscan_text, "Explicit autoscan");
    assert!(snapshot.yaml_data().ignore_list.is_empty());
    assert_eq!(snapshot.main_identity().byte_len(), MAIN_YAML.len() as u64);
    assert_eq!(snapshot.game_identity().byte_len(), GAME_YAML.len() as u64);
    assert_eq!(
        snapshot.ignore_identity().byte_len(),
        EMPTY_IGNORE_YAML.len() as u64,
    );
}

#[tokio::test]
async fn explicit_loader_accepts_mod_conflict_without_optional_fix() {
    let temp = tempdir().expect("temporary directory should be created");
    let game_with_optional_fix = GAME_YAML.replace(
        "Mods_FREQ: []",
        r#"Mods_CONF:
  - mod_a: Upscaling.dll
    mod_b: FSR3_AA.dll
    name_a: Upscaling
    name_b: FSR 3 Antialiasing
    description: The mods are redundant with each other.
Mods_FREQ: []"#,
    );
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        game_with_optional_fix.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("a Mods_CONF entry may omit optional remediation guidance");

    assert_eq!(snapshot.yaml_data().game_mods_conf.len(), 1);
    assert_eq!(snapshot.yaml_data().game_mods_conf[0].fix, None);
}

#[tokio::test]
async fn explicit_loader_preserves_present_mod_conflict_fix() {
    let temp = tempdir().expect("temporary directory should be created");
    let game_with_fix = GAME_YAML.replace(
        "Mods_FREQ: []",
        r#"Mods_CONF:
  - mod_a: Upscaling.dll
    mod_b: FSR3_AA.dll
    name_a: Upscaling
    name_b: FSR 3 Antialiasing
    description: The mods are redundant with each other.
    fix: Remove one of the conflicting mods.
Mods_FREQ: []"#,
    );
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        game_with_fix.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("a present non-empty Mods_CONF fix should remain valid");

    assert_eq!(
        snapshot.yaml_data().game_mods_conf[0].fix.as_deref(),
        Some("Remove one of the conflicting mods.")
    );
}

#[tokio::test]
async fn explicit_loader_rejects_malformed_present_mod_conflict_fix() {
    for invalid_fix in ["fix: \"   \"", "fix: 42", "fix: null"] {
        let temp = tempdir().expect("temporary directory should be created");
        let game_with_invalid_fix = GAME_YAML.replace(
            "Mods_FREQ: []",
            &format!(
                r#"Mods_CONF:
  - mod_a: Upscaling.dll
    mod_b: FSR3_AA.dll
    name_a: Upscaling
    name_b: FSR 3 Antialiasing
    description: The mods are redundant with each other.
    {invalid_fix}
Mods_FREQ: []"#
            ),
        );
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            MAIN_YAML.as_bytes(),
            game_with_invalid_fix.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path,
            game_path: game_path.clone(),
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("a present Mods_CONF fix must be a non-empty string");

        assert!(matches!(
            error,
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Game,
                path,
                reason,
            } if path == game_path
                && reason
                    == "`Mods_CONF[0].fix` must be a non-empty string when present"
        ));
    }
}

#[tokio::test]
async fn fallout4_vr_selects_the_shared_fallout4_game_data_role() {
    let temp = tempdir().expect("temporary directory should be created");
    let ignore = "CLASSIC_Ignore_Fallout4:\n  - shared-entry\n";
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        ignore.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4VR,
        selected_game_version: "VR".to_string(),
    })
    .await
    .expect("Fallout 4 VR should use the shared Fallout 4 role");

    assert_eq!(snapshot.game(), GameId::Fallout4VR);
    assert_eq!(snapshot.game_data_role(), GameDataRole::Fallout4);
    assert_eq!(snapshot.yaml_data().ignore_list, ["shared-entry"]);
}

/// Migrated from the removed positional loader's three `missing_*_file` cases.
/// That loader reported one untyped `ConfigError::IOError` whichever file was
/// absent; the retained explicit seam must name the exact role and path so a
/// tooling caller can tell which of its three selections was wrong.
#[tokio::test]
async fn a_missing_file_is_attributed_to_its_exact_role_and_path() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    for (role, absent) in [
        (
            ExplicitYamlDataRole::Main,
            temp.path().join("absent-main.fixture"),
        ),
        (
            ExplicitYamlDataRole::Game,
            temp.path().join("absent-game.fixture"),
        ),
        (
            ExplicitYamlDataRole::LocalIgnore,
            temp.path().join("absent-ignore.fixture"),
        ),
    ] {
        // Start from the fully present triple and knock out exactly the role
        // under test, so the loader has one and only one reason to fail and the
        // reported role cannot be an accident of read order. The match is
        // deliberately exhaustive: a new role must fail to compile here rather
        // than silently reuse another role's slot.
        let mut request = ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path: game_path.clone(),
            ignore_path: ignore_path.clone(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        };
        match role {
            ExplicitYamlDataRole::Main => request.main_path = absent.clone(),
            ExplicitYamlDataRole::Game => request.game_path = absent.clone(),
            ExplicitYamlDataRole::LocalIgnore => request.ignore_path = absent.clone(),
        }

        let error = load_explicit_yaml_data(request)
            .await
            .expect_err("an absent caller-selected file must fail");

        match error {
            ExplicitYamlDataLoadError::Read {
                role: reported_role,
                path,
                ..
            } => {
                assert_eq!(
                    reported_role,
                    role,
                    "role attribution for {}",
                    absent.display()
                );
                assert_eq!(path, absent, "path attribution for {role}");
            }
            other => panic!("expected a typed Read failure for {role}, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn unregistered_game_returns_typed_unsupported_game_without_reading_paths() {
    let missing = PathBuf::from("paths-must-not-be-read-for-an-unsupported-game");
    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path: missing.join("main.yaml"),
        game_path: missing.join("game.yaml"),
        ignore_path: missing.join("ignore.yaml"),
        game: GameId::Skyrim,
        selected_game_version: "AnniversaryEdition".to_string(),
    })
    .await
    .expect_err("an unregistered YAML Data role must be rejected");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::UnsupportedGame {
            game: GameId::Skyrim
        }
    ));
}

#[tokio::test]
async fn malformed_local_ignore_is_distinct_from_a_valid_empty_sequence() {
    let temp = tempdir().expect("temporary directory should be created");
    let malformed_ignore = "CLASSIC_Ignore_Fallout4: not-a-sequence\n";
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        malformed_ignore.as_bytes(),
    );

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path: ignore_path.clone(),
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("a scalar Local Ignore value must be rejected");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::LocalIgnore,
            path,
            ..
        } if path == ignore_path
    ));
}

#[tokio::test]
async fn snapshot_data_and_identity_remain_bound_to_the_original_owned_bytes() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path: main_path.clone(),
        game_path: game_path.clone(),
        ignore_path: ignore_path.clone(),
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("explicit snapshot should load");
    let original_identities = (
        snapshot.main_identity().clone(),
        snapshot.game_identity().clone(),
        snapshot.ignore_identity().clone(),
    );

    std::fs::write(&main_path, b"replacement main bytes").expect("main source should be replaced");
    std::fs::write(&game_path, b"replacement game bytes").expect("game source should be replaced");
    std::fs::write(&ignore_path, b"replacement ignore bytes")
        .expect("ignore source should be replaced");

    assert_eq!(snapshot.yaml_data().classic_version, "9.1.0");
    assert_eq!(snapshot.main_identity(), &original_identities.0);
    assert_eq!(snapshot.game_identity(), &original_identities.1);
    assert_eq!(snapshot.ignore_identity(), &original_identities.2);
    assert_eq!(snapshot.main_identity().sha256_hex().len(), 64);
}

#[tokio::test]
async fn explicit_loading_does_not_fallback_generate_or_self_heal() {
    let temp = tempdir().expect("temporary directory should be created");
    let explicit_root = temp.path().join("explicit");
    let installed_databases = temp.path().join("CLASSIC Data").join("databases");
    let cache_root = temp.path().join("yaml-cache");
    std::fs::create_dir_all(&explicit_root).expect("explicit root should be created");
    std::fs::create_dir_all(&installed_databases)
        .expect("installed decoy directory should be created");
    std::fs::create_dir_all(&cache_root).expect("cache decoy directory should be created");

    let missing_main = explicit_root.join("missing-main.yaml");
    let explicit_game = explicit_root.join("game.yaml");
    let missing_ignore = explicit_root.join("missing-ignore.yaml");
    std::fs::write(&explicit_game, GAME_YAML).expect("explicit game should be written");
    std::fs::write(installed_databases.join("CLASSIC Main.yaml"), MAIN_YAML)
        .expect("bundled decoy should be written");
    let previous_cache = cache_root.join("CLASSIC Main.yaml.prev");
    std::fs::write(&previous_cache, b"previous-cache-sentinel")
        .expect("previous cache decoy should be written");

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path: missing_main.clone(),
        game_path: explicit_game,
        ignore_path: missing_ignore.clone(),
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("missing explicit inputs must not fall back to installed data");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::Read {
            role: ExplicitYamlDataRole::Main,
            path,
            ..
        } if path == missing_main
    ));
    assert!(
        !missing_ignore.exists(),
        "Local Ignore must not be generated"
    );
    assert_eq!(
        std::fs::read(&previous_cache).expect("previous cache decoy should remain"),
        b"previous-cache-sentinel",
    );
    assert!(
        !cache_root.join("CLASSIC Main.yaml").exists(),
        ".prev must not be promoted by explicit loading",
    );
    assert!(
        !explicit_root.join("missing-main.yaml.bak").exists(),
        "explicit loading must not create backups",
    );
}

#[tokio::test]
async fn local_ignore_syntax_failure_reports_the_local_ignore_role() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        b"CLASSIC_Ignore_Fallout4: [unterminated",
    );

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path: ignore_path.clone(),
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("malformed Local Ignore syntax must be rejected");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::Parse {
            role: ExplicitYamlDataRole::LocalIgnore,
            path,
            ..
        } if path == ignore_path
    ));
}

#[tokio::test]
async fn game_file_must_semantically_match_the_selected_game_data_role() {
    let temp = tempdir().expect("temporary directory should be created");
    let wrong_game = GAME_YAML.replace(
        "Main_Root_Name: \"Fallout 4\"",
        "Main_Root_Name: \"Skyrim\"",
    );
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        wrong_game.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path: game_path.clone(),
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("the game document must match the registered Fallout 4 role");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::Game,
            path,
            ..
        } if path == game_path
    ));
}

#[tokio::test]
async fn local_ignore_rejects_missing_null_and_non_string_entries() {
    let invalid_documents = [
        "unrelated: []\n",
        "CLASSIC_Ignore_Fallout4: null\n",
        "CLASSIC_Ignore_Fallout4:\n  - valid\n  - 42\n",
    ];

    for invalid_ignore in invalid_documents {
        let temp = tempdir().expect("temporary directory should be created");
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            MAIN_YAML.as_bytes(),
            GAME_YAML.as_bytes(),
            invalid_ignore.as_bytes(),
        );
        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path,
            game_path,
            ignore_path: ignore_path.clone(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("malformed Local Ignore shape must be rejected");

        assert!(matches!(
            error,
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::LocalIgnore,
                path,
                ..
            } if path == ignore_path
        ));
    }
}

#[tokio::test]
async fn invalid_utf8_is_attributed_to_the_exact_role_and_path() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        &[0xff, 0xfe, 0xfd],
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path: game_path.clone(),
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("invalid UTF-8 must be rejected before YAML parsing");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::InvalidUtf8 {
            role: ExplicitYamlDataRole::Game,
            path,
            ..
        } if path == game_path
    ));
}

#[tokio::test]
async fn main_file_requires_the_schema_two_release_semver_shape() {
    for legacy in ["CLASSIC v9.1.0", "CLASSIC 9.1.0", "CLASSIC"] {
        let temp = tempdir().expect("temporary directory should be created");
        let decorated_main =
            MAIN_YAML.replace("version: \"9.1.0\"", &format!("version: \"{legacy}\""));
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            decorated_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("decorated legacy version text must fail strict Main semantics");

        match error {
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Main,
                path,
                reason,
            } => {
                assert_eq!(path, main_path);
                assert!(
                    reason.contains("legacy `CLASSIC `"),
                    "reason must name the legacy prefix for `{legacy}`, got: {reason}",
                );
            }
            other => panic!("expected InvalidRoleData(Main) for `{legacy}`, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn main_version_rejects_prerelease_and_build_metadata_suffixes() {
    for bad in [
        "v9.2.0-beta.1",
        "v9.2.0-beta",
        "9.2.0-rc.1",
        "v9.2.0+build.5",
        "9.1.0+build.5",
        "v9.2.0+build",
    ] {
        let temp = tempdir().expect("temporary directory should be created");
        let bad_main = MAIN_YAML.replace("version: \"9.1.0\"", &format!("version: \"{bad}\""));
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            bad_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("prerelease and build metadata suffixes must fail Main validation");

        match error {
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Main,
                path,
                reason,
            } => {
                assert_eq!(path, main_path);
                assert!(
                    reason.contains("three dot-separated")
                        || reason.contains("non-digit")
                        || reason.contains("prerelease")
                        || reason.contains("build metadata"),
                    "reason must explain the suffix/arity violation for `{bad}`, got: {reason}",
                );
            }
            other => panic!("expected InvalidRoleData(Main) for `{bad}`, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn main_version_rejects_leading_zeros_and_accepts_single_digit_zeros() {
    for bad in [
        "v01.2.3", "v1.02.3", "v1.2.03", "01.2.3", "1.02.3", "1.2.03",
    ] {
        let temp = tempdir().expect("temporary directory should be created");
        let bad_main = MAIN_YAML.replace("version: \"9.1.0\"", &format!("version: \"{bad}\""));
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            bad_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("leading-zero numeric identifiers must fail Main validation");

        match error {
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Main,
                path,
                reason,
            } => {
                assert_eq!(path, main_path);
                assert!(
                    reason.contains("leading zero"),
                    "reason must name the leading-zero rule for `{bad}`, got: {reason}",
                );
            }
            other => panic!("expected InvalidRoleData(Main) for `{bad}`, got {other:?}"),
        }
    }

    for good in [
        "0.0.0",
        "v0.1.0",
        "V9.0.1",
        "v9.1.0",
        "0.99.0",
        "4294967295.0.0",
    ] {
        let temp = tempdir().expect("temporary directory should be created");
        let good_main = MAIN_YAML.replace("version: \"9.1.0\"", &format!("version: \"{good}\""));
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            good_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path,
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .unwrap_or_else(|err| panic!("valid release SemVer `{good}` must load: {err:?}"));
        assert_eq!(snapshot.yaml_data().classic_version, good);
    }
}

#[tokio::test]
async fn main_version_rejects_wrong_arity_empty_nonnumeric_and_u32_overflow() {
    for (bad, expected_fragment) in [
        ("9.1", "three dot-separated"),
        ("v9.1", "three dot-separated"),
        ("9.1.2.3", "three dot-separated"),
        ("garbage", "three dot-separated"),
        ("v", "three dot-separated"),
        ("1..2", "non-empty"),
        (".1.2", "non-empty"),
        ("1.2.", "non-empty"),
        ("1.2.a", "non-digit"),
        ("v1.x.0", "non-digit"),
        ("4294967296.0.0", "32-bit"),
        ("0.4294967296.0", "32-bit"),
        ("0.0.4294967296", "32-bit"),
        ("99999999999.0.0", "32-bit"),
    ] {
        let temp = tempdir().expect("temporary directory should be created");
        let bad_main = MAIN_YAML.replace("version: \"9.1.0\"", &format!("version: \"{bad}\""));
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            bad_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("malformed or overflowing version must fail Main validation");

        match error {
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Main,
                path,
                reason,
            } => {
                assert_eq!(path, main_path);
                assert!(
                    reason.contains(expected_fragment),
                    "expected `{expected_fragment}` in reason for `{bad}`, got: {reason}",
                );
            }
            other => panic!("expected InvalidRoleData(Main) for `{bad}`, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn explicit_game_validation_rejects_lossy_structured_and_list_entries() {
    let malformed_sections = [
        (
            "Crashlog_Error_Check: []",
            r#"Crashlog_Error_Check:
  - id: malformed-severity
    name: Malformed severity
    severity: high
    main_error_contains_any: [valid]
"#,
        ),
        (
            "Mods_FREQ: []",
            r#"Mods_FREQ:
  - id: malformed-criteria
    name: Malformed criteria
    description: Must not silently discard non-string criteria
    criteria:
      any: [valid, 42]
"#,
        ),
        (
            "Mods_SOLU: []",
            r#"Mods_SOLU: []
Crashlog_Plugins_Exclude:
  - valid.dll
  - 42
"#,
        ),
        (
            "Mods_SOLU: []",
            r#"Mods_SOLU: []
Crashgen_Registry:
  default:
    checks: [valid, 42]
"#,
        ),
        (
            "Mods_SOLU: []",
            r#"Mods_SOLU: []
Crashgen_Registry:
  default:
    settings_rules:
      preflight:
        - id: bad_placement
          action:
            placement: not_valid
            bucket: error_information
            message: "bad placement"
"#,
        ),
        ("XSE_Acronym: \"F4SE\"", "XSE_Acronym: [F4SE]"),
    ];

    for (valid_section, malformed_section) in malformed_sections {
        let temp = tempdir().expect("temporary directory should be created");
        let malformed_game = GAME_YAML.replace(valid_section, malformed_section);
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            MAIN_YAML.as_bytes(),
            malformed_game.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path,
            game_path: game_path.clone(),
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err("malformed game entries must not be silently discarded");

        assert!(matches!(
            error,
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Game,
                path,
                ..
            } if path == game_path
        ));
    }
}

#[tokio::test]
async fn explicit_main_validation_rejects_lossy_consumed_fields() {
    let malformed_main =
        MAIN_YAML.replace("version_date: \"2026-07-17\"", "version_date: [2026-07-17]");
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        malformed_main.as_bytes(),
        GAME_YAML.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path: main_path.clone(),
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect_err("malformed consumed Main fields must not silently default");

    assert!(matches!(
        error,
        ExplicitYamlDataLoadError::InvalidRoleData {
            role: ExplicitYamlDataRole::Main,
            path,
            ..
        } if path == main_path
    ));
}

const CUSTOM_VERSION_REGISTRY_SECTION: &str = r#"Version_Registry:
  schema_version: "1.0"
  versions:
    - id: FO4_CUSTOM
      game: Fallout4
      is_vr: false
      version: "1.99.42.0"
      display_name: "Fallout 4 Custom Test Edition"
      short_name: "CUSTOM"
      docs_name: "Fallout4"
      crashgen_versions:
        - version: "9.9.9"
          name: "CustomCrashgen"
          acronym: "CCG"
      xse:
        acronym: "CF4SE"
        full_name: "Custom Fallout 4 Script Extender"
        compatible_version: "0.9.9"
        loader: "f4se_loader.exe"
      compatible_range:
        min: "1.99.0.0"
        max: "1.99.999.0"
      priority: 500
  unknown_version_handling:
    strategy: nearest_match
    defaults:
      Fallout4: FO4_CUSTOM
    log_level: warning
"#;

#[tokio::test]
async fn explicit_loader_falls_back_to_embedded_version_registry_when_omitted() {
    let temp = tempdir().expect("temporary directory should be created");
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        GAME_YAML.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("minimal Main YAML omitting Version_Registry should load");

    assert!(std::sync::Arc::ptr_eq(
        snapshot.version_registry(),
        &classic_version_registry_core::VersionRegistry::embedded_arc(),
    ));
    assert_eq!(
        snapshot
            .version_registry()
            .get_by_id("FO4_OG")
            .expect("embedded fallback must include FO4_OG")
            .version
            .to_compact_string(),
        "1.10.163"
    );
}

#[tokio::test]
async fn explicit_loader_owns_parsed_version_registry_and_threads_it_into_yaml_data() {
    let temp = tempdir().expect("temporary directory should be created");
    let main_with_registry = format!("{MAIN_YAML}{CUSTOM_VERSION_REGISTRY_SECTION}");
    let minimal_game_yaml = r#"schema_version: "1.0"
Game_Info:
  Main_Root_Name: "Fallout 4"
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_FREQ: []
Mods_SOLU: []
"#;
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        main_with_registry.as_bytes(),
        minimal_game_yaml.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "auto".to_string(),
    })
    .await
    .expect("Main YAML with valid custom Version_Registry should load");

    assert!(!std::sync::Arc::ptr_eq(
        snapshot.version_registry(),
        &classic_version_registry_core::VersionRegistry::embedded_arc(),
    ));
    let custom = snapshot
        .version_registry()
        .get_by_id("FO4_CUSTOM")
        .expect("snapshot must expose custom Version_Registry entry");
    assert_eq!(custom.version.to_compact_string(), "1.99.42");

    // YamlDataCore metadata fallbacks must resolve through the snapshot's registry,
    // not embedded defaults.
    assert_eq!(snapshot.yaml_data().game_version, "1.99.42");
    assert_eq!(snapshot.yaml_data().xse_acronym, "CF4SE");
    assert_eq!(snapshot.yaml_data().crashgen_name, "CustomCrashgen");
    assert_eq!(snapshot.yaml_data().crashgen_latest_og, "9.9.9");
}

#[tokio::test]
async fn explicit_loader_rejects_malformed_version_registry_as_main_invalid_role_data() {
    let malformed_cases = [
        ("null Version_Registry", "Version_Registry: null\n"),
        (
            "non-mapping Version_Registry",
            "Version_Registry: [not-a-map]\n",
        ),
        (
            "empty versions list",
            "Version_Registry:\n  versions: []\n",
        ),
        (
            "duplicate version id",
            r#"Version_Registry:
  versions:
    - id: FO4_DUP
      game: Fallout4
      version: "1.10.163.0"
    - id: FO4_DUP
      game: Fallout4
      version: "1.10.984.0"
"#,
        ),
        (
            "invalid version string",
            r#"Version_Registry:
  versions:
    - id: FO4_BAD_VER
      game: Fallout4
      version: "not-a-version"
"#,
        ),
        (
            "malformed compatible_range (min > max)",
            r#"Version_Registry:
  versions:
    - id: FO4_BAD_RANGE
      game: Fallout4
      version: "1.10.163.0"
      compatible_range:
        min: "1.10.984.0"
        max: "1.10.163.0"
"#,
        ),
        (
            "malformed crashgen_versions item",
            r#"Version_Registry:
  versions:
    - id: FO4_BAD_CG
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions:
        - name: "MissingVersionField"
"#,
        ),
        (
            "non-mapping unknown_version_handling",
            r#"Version_Registry:
  versions:
    - id: FO4_OK
      game: Fallout4
      version: "1.10.163.0"
  unknown_version_handling: "nearest_match"
"#,
        ),
    ];

    for (label, section) in malformed_cases {
        let temp = tempdir().expect("temporary directory should be created");
        let malformed_main = format!("{MAIN_YAML}{section}");
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            malformed_main.as_bytes(),
            GAME_YAML.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path: main_path.clone(),
            game_path,
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err(&format!(
            "case `{label}` with malformed Version_Registry must fail"
        ));

        assert!(
            matches!(
                error,
                ExplicitYamlDataLoadError::InvalidRoleData {
                    role: ExplicitYamlDataRole::Main,
                    ref path,
                    ..
                } if path == &main_path
            ),
            "case `{label}` must return InvalidRoleData for Main role, got: {error:?}"
        );
    }
}

#[tokio::test]
async fn explicit_loader_rejects_empty_criteria_empty_error_patterns_and_blank_plugin_any() {
    let cases = [
        (
            "empty Mods_FREQ criteria.any",
            GAME_YAML.replace(
                "Mods_FREQ: []",
                r#"Mods_FREQ:
  - id: empty-any
    name: Empty Any
    description: Must not silently drop
    criteria:
      any: []"#,
            ),
            "Mods_FREQ[0].criteria.any",
        ),
        (
            "empty Mods_SOLU criteria.all",
            GAME_YAML.replace(
                "Mods_SOLU: []",
                r#"Mods_SOLU:
  - id: empty-all
    name: Empty All
    description: Must not silently drop
    criteria:
      all: []"#,
            ),
            "Mods_SOLU[0].criteria.all",
        ),
        (
            "empty Crashlog_Error_Check main_error_contains_any",
            GAME_YAML.replace(
                "Crashlog_Error_Check: []",
                r#"Crashlog_Error_Check:
  - id: empty-error-rule
    name: Empty Error Rule
    severity: 3
    main_error_contains_any: []"#,
            ),
            "Crashlog_Error_Check[0].main_error_contains_any",
        ),
        (
            "whitespace-only Mods_CORE exclude_when.plugin_any",
            GAME_YAML.replace(
                "Mods_FREQ: []",
                r#"Mods_CORE:
  - detect: CoreMod.esp
    name: Core Mod
    description: Core description
    exclude_when:
      plugin_any:
        - "   "
Mods_FREQ: []"#,
            ),
            "Mods_CORE[0].exclude_when.plugin_any",
        ),
    ];

    for (label, malformed_game, expected_fragment) in cases {
        let temp = tempdir().expect("temporary directory should be created");
        let (main_path, game_path, ignore_path) = write_explicit_files(
            temp.path(),
            MAIN_YAML.as_bytes(),
            malformed_game.as_bytes(),
            EMPTY_IGNORE_YAML.as_bytes(),
        );

        let error = load_explicit_yaml_data(ExplicitYamlDataRequest {
            main_path,
            game_path: game_path.clone(),
            ignore_path,
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        })
        .await
        .expect_err(&format!("case `{label}` must be rejected strictly"));

        match error {
            ExplicitYamlDataLoadError::InvalidRoleData {
                role: ExplicitYamlDataRole::Game,
                path,
                reason,
            } => {
                assert_eq!(path, game_path, "case `{label}`");
                assert!(
                    reason.contains(expected_fragment),
                    "case `{label}` expected `{expected_fragment}` in `{reason}`"
                );
            }
            other => panic!("case `{label}` expected InvalidRoleData(Game), got {other:?}"),
        }
    }
}

#[tokio::test]
async fn explicit_loader_trims_mods_core_exclude_when_plugin_any() {
    let temp = tempdir().expect("temporary directory should be created");
    let game_with_padded_exclude = GAME_YAML.replace(
        "Mods_FREQ: []",
        r#"Mods_CORE:
  - detect: CoreMod.esp
    name: Core Mod
    description: Core description
    exclude_when:
      plugin_any:
        - "  SomeWorldspace.esm  "
Mods_FREQ: []"#,
    );
    let (main_path, game_path, ignore_path) = write_explicit_files(
        temp.path(),
        MAIN_YAML.as_bytes(),
        game_with_padded_exclude.as_bytes(),
        EMPTY_IGNORE_YAML.as_bytes(),
    );

    let snapshot = load_explicit_yaml_data(ExplicitYamlDataRequest {
        main_path,
        game_path,
        ignore_path,
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    })
    .await
    .expect("padded non-empty exclude_when.plugin_any should load and trim");

    assert_eq!(
        snapshot.yaml_data().game_mods_core[0].exclude_when,
        Some(crate::CoreModExclude::PluginAny(vec![
            "SomeWorldspace.esm".to_string()
        ]))
    );
}
