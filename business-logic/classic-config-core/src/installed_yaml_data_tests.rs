use super::{
    LocalIgnoreResetPublicationKind, project_local_ignore_create_error, project_publication_error,
    project_reset_lock_error, reset_fault,
};
use crate::{
    InspectedYamlDataFile, InstalledHelpPopupMainError, InstalledVersionRegistryError,
    InstalledYamlDataDiagnostic, InstalledYamlDataDiagnosticKind,
    InstalledYamlDataInspectionError, InstalledYamlDataInspectionRequest,
    InstalledYamlDataLoadError, InstalledYamlDataLoadOutcome, InstalledYamlDataLoadRequest,
    InstalledYamlDataProvenance, InstalledYamlDataRole, LocalIgnoreResetError,
    LocalIgnoreResetOutcome, LocalIgnoreResetPublicationStage, LocalIgnoreYamlDataState,
    YamlDataContentIdentity, inspect_installed_yaml_data_with_env, load_installed_help_popup_main,
    load_installed_help_popup_main_with_env, load_installed_version_registry,
    load_installed_version_registry_or_embedded, load_installed_version_registry_with_env,
    load_installed_version_registry_with_env_or_embedded, load_installed_yaml_data_with_env,
};
use classic_shared_core::GameId;
use classic_shared_core::yaml::SchemaVersion;
use classic_vocabulary::{Vocabulary, assert_vocabulary_conformance, from_token};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Barrier,
    atomic::{AtomicBool, Ordering},
};
use tempfile::tempdir;

const MAIN_YAML: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Bundled autoscan"
catch_log_records: []
"#;

const DEFAULT_IGNORE_YAML: &str = "CLASSIC_Ignore_Fallout4:\n  - SelectedMainDefault.dll\n";

const MAIN_WITH_DEFAULT_YAML: &str = r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-17"
  default_ignorefile: |
    CLASSIC_Ignore_Fallout4:
      - SelectedMainDefault.dll
CLASSIC_Interface:
  autoscan_text_Fallout4: "Bundled autoscan"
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

const IGNORE_YAML: &str = "CLASSIC_Ignore_Fallout4:\r\n  - ExistingUserEntry.dll\r\n";
const MAIN_SHA256: &str = "a1cc5332af4aeaaf0ddf8c8f4f151c5c445657ada5e2823b45ccf1a135c3bcde";
const GAME_SHA256: &str = "1bc32a693c96e4d51adce3d0f44f8ca02eac953dbcbb78f6898be56577aa7e08";
const IGNORE_SHA256: &str = "8876f72865dba00b7a7bf3dac0081d383a9b85053e5935d551e03b228d6e4743";
const UPDATED_MAIN_SHA256: &str =
    "e2cef80697286fa0e374b3f2eb1f10dd8f5fa5cf10d58ff3a94c0465a809da75";

fn bundled_dir(installation_root: &Path) -> PathBuf {
    installation_root.join("CLASSIC Data").join("databases")
}

fn cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("CLASSIC").join("yaml-cache")
}

fn isolated_cache_env(cache_root: &Path) -> impl Fn(&str) -> Option<String> + use<> {
    let cache_root = cache_root.to_string_lossy().into_owned();
    move |name| match name {
        #[cfg(target_os = "windows")]
        "LOCALAPPDATA" => Some(cache_root.clone()),
        #[cfg(not(target_os = "windows"))]
        "XDG_CACHE_HOME" => Some(cache_root.clone()),
        _ => None,
    }
}

fn write_bundled_install(installation_root: &Path) {
    write_bundled_install_with_main(installation_root, MAIN_YAML);
}

/// Write one isolated bundled installation using the caller-selected Main fixture.
fn write_bundled_install_with_main(installation_root: &Path, main_yaml: &str) {
    let databases = bundled_dir(installation_root);
    std::fs::create_dir_all(&databases).expect("bundled YAML Data directory should be created");
    std::fs::write(databases.join("CLASSIC Main.yaml"), main_yaml)
        .expect("bundled Main should be written");
    std::fs::write(databases.join("CLASSIC Fallout4.yaml"), GAME_YAML)
        .expect("bundled game should be written");
}

/// Build valid Main YAML whose retained Local Ignore default identifies one entry.
fn main_with_default(entry: &str, autoscan_text: &str) -> String {
    format!(
        r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.1.0"
  version_date: "2026-07-17"
  default_ignorefile: |
    CLASSIC_Ignore_Fallout4:
      - {entry}
CLASSIC_Interface:
  autoscan_text_Fallout4: "{autoscan_text}"
catch_log_records: []
"#
    )
}

fn write_existing_local_ignore(installation_root: &Path) -> PathBuf {
    let path = installation_root
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    std::fs::write(&path, IGNORE_YAML).expect("existing Local Ignore should be written");
    path
}

#[test]
/// Missing Local Ignore is initialized from the exact selected Main defaults.
fn missing_local_ignore_is_generated_from_the_selected_main_snapshot() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("a missing Local Ignore should be generated from selected Main defaults");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("generated Local Ignore should return a Ready snapshot");
    };

    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::Generated
    );
    assert_eq!(
        snapshot.yaml_data().ignore_list,
        ["SelectedMainDefault.dll"]
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("generated Local Ignore should be readable"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
    assert!(snapshot.diagnostics().iter().any(|diagnostic| {
        diagnostic.role().is_none()
            && diagnostic.candidate().is_none()
            && diagnostic.path() == Some(ignore_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
    }));
}

#[test]
/// Invalid selected Main defaults fail before staging or publishing any filesystem content.
fn invalid_selected_main_defaults_fail_before_any_generation_attempt() {
    let invalid_mains = [
        ("missing", MAIN_YAML.to_string()),
        (
            "non-string",
            MAIN_WITH_DEFAULT_YAML.replace(
                "default_ignorefile: |\n    CLASSIC_Ignore_Fallout4:\n      - SelectedMainDefault.dll",
                "default_ignorefile: [not, a, string]",
            ),
        ),
        (
            "empty",
            MAIN_WITH_DEFAULT_YAML.replace(
                "default_ignorefile: |\n    CLASSIC_Ignore_Fallout4:\n      - SelectedMainDefault.dll",
                "default_ignorefile: \"\"",
            ),
        ),
        (
            "malformed-role",
            MAIN_WITH_DEFAULT_YAML.replace(
                "CLASSIC_Ignore_Fallout4:\n      - SelectedMainDefault.dll",
                "CLASSIC_Ignore_Fallout4: not-a-sequence",
            ),
        ),
        (
            "malformed-yaml",
            MAIN_WITH_DEFAULT_YAML.replace(
                "CLASSIC_Ignore_Fallout4:\n      - SelectedMainDefault.dll",
                "CLASSIC_Ignore_Fallout4: [unterminated",
            ),
        ),
    ];

    for (case, main_yaml) in invalid_mains {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install_with_main(installation.path(), &main_yaml);
        let ignore_path = installation
            .path()
            .join("CLASSIC Data")
            .join("CLASSIC Ignore.yaml");

        let error = load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "Original".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .expect_err("invalid defaults must prevent Local Ignore generation");

        assert!(
            matches!(
                error,
                InstalledYamlDataLoadError::LocalIgnoreDefaultInvalid { path, .. }
                    if path == ignore_path
            ),
            "case `{case}` should return the typed default-validation failure"
        );
        assert!(
            !ignore_path.exists(),
            "case `{case}` must not publish partial Local Ignore content"
        );
        let data_entries = std::fs::read_dir(installation.path().join("CLASSIC Data"))
            .expect("CLASSIC Data should remain readable")
            .map(|entry| {
                entry
                    .expect("directory entry should be readable")
                    .file_name()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            data_entries,
            [std::ffi::OsString::from("databases")],
            "case `{case}` must fail before creating a staging file"
        );
    }
}

#[test]
/// Accidental deletion follows the same successful generation path on the next load.
fn deleting_local_ignore_regenerates_it_from_the_new_selected_snapshot() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let main_path = bundled_dir(installation.path()).join("CLASSIC Main.yaml");
    write_bundled_install_with_main(
        installation.path(),
        &main_with_default("FirstDefault.dll", "First snapshot"),
    );
    let request = InstalledYamlDataLoadRequest {
        installation_root: installation.path().to_path_buf(),
        game: GameId::Fallout4,
        selected_game_version: "Original".to_string(),
    };
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let first =
        load_installed_yaml_data_with_env(request.clone(), isolated_cache_env(cache_root.path()))
            .expect("first run should generate Local Ignore");
    let InstalledYamlDataLoadOutcome::Ready(first) = first else {
        panic!("the initial generated Local Ignore should return Ready");
    };
    assert_eq!(first.yaml_data().ignore_list, ["FirstDefault.dll"]);

    std::fs::remove_file(&ignore_path).expect("generated Local Ignore should be deletable");
    std::fs::write(
        &main_path,
        main_with_default("RegeneratedDefault.dll", "Second snapshot"),
    )
    .expect("selected Main should be replaceable before the next load");

    let second = load_installed_yaml_data_with_env(request, isolated_cache_env(cache_root.path()))
        .expect("accidental deletion should use the successful generation path");
    let InstalledYamlDataLoadOutcome::Ready(second) = second else {
        panic!("the valid generated Local Ignore should return Ready on reload");
    };

    assert_eq!(
        second.local_ignore_state(),
        LocalIgnoreYamlDataState::Generated
    );
    assert_eq!(second.yaml_data().ignore_list, ["RegeneratedDefault.dll"]);
    assert_eq!(second.yaml_data().autoscan_text, "Second snapshot");
}

#[test]
/// Concurrent loaders preserve one complete winner and all snapshots reread its bytes.
fn concurrent_generation_preserves_one_winner_and_every_loader_rereads_it() {
    let installation = tempdir().expect("installation root should be created");
    let cache_a = tempdir().expect("first cache root should be created");
    let cache_b = tempdir().expect("second cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    for (cache_root, entry, autoscan) in [
        (cache_a.path(), "ConcurrentA.dll", "Selected A"),
        (cache_b.path(), "ConcurrentB.dll", "Selected B"),
    ] {
        let cache = cache_dir(cache_root);
        std::fs::create_dir_all(&cache).expect("updated cache should be created");
        std::fs::write(
            cache.join("CLASSIC Main.yaml"),
            main_with_default(entry, autoscan),
        )
        .expect("updated Main should be written");
    }
    let installation_root = installation.path().to_path_buf();
    let start_barrier = Arc::new(Barrier::new(3));
    let publish_barrier = Arc::new(Barrier::new(2));
    let spawn_loader = |cache_root: PathBuf, expected_default: &'static str| {
        let installation_root = installation_root.clone();
        let start_barrier = Arc::clone(&start_barrier);
        let publish_barrier = Arc::clone(&publish_barrier);
        std::thread::spawn(move || {
            let _faults = reset_fault::install(reset_fault::ResetFaults {
                before_local_ignore_publish: Some(Box::new(move || {
                    publish_barrier.wait();
                })),
                ..reset_fault::ResetFaults::default()
            });
            start_barrier.wait();
            let outcome = load_installed_yaml_data_with_env(
                InstalledYamlDataLoadRequest {
                    installation_root,
                    game: GameId::Fallout4,
                    selected_game_version: "Original".to_string(),
                },
                isolated_cache_env(&cache_root),
            )
            .expect("each concurrent loader should become Ready");
            let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
                panic!("a valid concurrent Local Ignore winner should return Ready");
            };
            (expected_default, snapshot)
        })
    };
    let loader_a = spawn_loader(cache_a.path().to_path_buf(), "ConcurrentA.dll");
    let loader_b = spawn_loader(cache_b.path().to_path_buf(), "ConcurrentB.dll");

    start_barrier.wait();
    let results = [
        loader_a.join().expect("first loader should not panic"),
        loader_b.join().expect("second loader should not panic"),
    ];
    let ignore_path = installation_root
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let winning_bytes = std::fs::read(&ignore_path).expect("winning Local Ignore should exist");
    let winning_default =
        if winning_bytes == b"CLASSIC_Ignore_Fallout4:\n  - ConcurrentA.dll\n".as_slice() {
            "ConcurrentA.dll"
        } else {
            assert_eq!(
                winning_bytes, b"CLASSIC_Ignore_Fallout4:\n  - ConcurrentB.dll\n",
                "the canonical file must be one complete selected-Main default"
            );
            "ConcurrentB.dll"
        };
    let winning_digest = Sha256::digest(&winning_bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    assert_eq!(
        results
            .iter()
            .filter(|(_, snapshot)| {
                snapshot.local_ignore_state() == LocalIgnoreYamlDataState::Generated
            })
            .count(),
        1,
        "exactly one no-clobber publisher should win"
    );
    for (selected_default, snapshot) in results {
        assert_eq!(
            snapshot.yaml_data().ignore_list,
            [winning_default],
            "every caller must reread the authoritative winner"
        );
        assert_eq!(
            snapshot.local_ignore_identity().sha256_hex(),
            winning_digest,
            "snapshot identity must derive from the reread winner bytes"
        );
        assert_eq!(
            snapshot.local_ignore_identity().byte_len(),
            winning_bytes.len() as u64
        );
        if snapshot.local_ignore_state() == LocalIgnoreYamlDataState::Generated {
            assert_eq!(
                selected_default, winning_default,
                "published content must come from the winner's retained Main snapshot"
            );
            assert!(snapshot.diagnostics().iter().any(|diagnostic| {
                diagnostic.kind() == InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
                    && diagnostic.path() == Some(ignore_path.as_path())
            }));
        }
    }
    let data_entries = std::fs::read_dir(installation_root.join("CLASSIC Data"))
        .expect("CLASSIC Data should remain readable")
        .map(|entry| {
            entry
                .expect("directory entry should be readable")
                .file_name()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        data_entries.len(),
        2,
        "the losing publisher must clean its caller-owned staging file"
    );
    assert!(data_entries.contains(&std::ffi::OsString::from("databases")));
    assert!(data_entries.contains(&std::ffi::OsString::from("CLASSIC Ignore.yaml")));
}

#[test]
/// Publication failures return the typed creation error and leave no canonical or staging content.
fn publication_failure_leaves_no_local_ignore_or_staging_content() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let data_dir = installation.path().join("CLASSIC Data");
    let ignore_path = data_dir.join("CLASSIC Ignore.yaml");
    let hook_data_dir = data_dir.clone();

    let _faults = reset_fault::install(reset_fault::ResetFaults {
        before_local_ignore_publish: Some(Box::new(move || {
            std::fs::remove_dir_all(&hook_data_dir)
                .expect("CLASSIC Data should be removable after Main/game selection");
        })),
        ..reset_fault::ResetFaults::default()
    });
    let error = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("a missing CLASSIC Data directory during creation should abort the load");

    match error {
        InstalledYamlDataLoadError::LocalIgnoreCreate { path, source } => {
            assert_eq!(path, ignore_path);
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("publication should return LocalIgnoreCreate, got {other:?}"),
    }
    assert!(
        !ignore_path.exists(),
        "failed publication must not expose partial canonical content"
    );
}

#[test]
/// Authoritative reread failures return a typed read error after complete publication.
fn authoritative_reread_failure_returns_error_after_complete_publication() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let data_dir = installation.path().join("CLASSIC Data");
    let ignore_path = data_dir.join("CLASSIC Ignore.yaml");
    let hook_data_dir = data_dir.clone();
    let hook_ignore_path = ignore_path.clone();

    let _faults = reset_fault::install(reset_fault::ResetFaults {
        after_local_ignore_publish: Some(Box::new(move || {
            // Confirm Durable Publication genuinely wrote complete bytes and left no staging file
            // before an external removal causes the authoritative reread to fail.
            assert_eq!(
                std::fs::read(&hook_ignore_path)
                    .expect("published canonical bytes should be complete"),
                DEFAULT_IGNORE_YAML.as_bytes()
            );
            let mut data_entries = std::fs::read_dir(&hook_data_dir)
                .expect("CLASSIC Data should remain readable")
                .map(|entry| {
                    entry
                        .expect("directory entry should be readable")
                        .file_name()
                })
                .collect::<Vec<_>>();
            data_entries.sort();
            assert_eq!(
                data_entries,
                [
                    std::ffi::OsString::from("CLASSIC Ignore.yaml"),
                    std::ffi::OsString::from("databases"),
                ],
                "publication must leave no temporary or partial artifact"
            );
            std::fs::remove_file(&hook_ignore_path)
                .expect("published Local Ignore should be removable before authoritative reread");
        })),
        ..reset_fault::ResetFaults::default()
    });
    let error = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("an interleaved authoritative reread failure should abort the load");

    match error {
        InstalledYamlDataLoadError::LocalIgnoreRead { path, source } => {
            assert_eq!(path, ignore_path);
            assert_eq!(source.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("reread should return LocalIgnoreRead, got {other:?}"),
    }
}

#[test]
/// Main replacement during generation cannot change retained defaults or snapshot identity.
fn generation_uses_retained_main_when_selected_path_changes_before_publication() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let selected_main = main_with_default("RetainedDefault.dll", "Retained snapshot");
    let replacement_main = main_with_default("ReplacementDefault.dll", "Replacement snapshot");
    write_bundled_install_with_main(installation.path(), &selected_main);
    let main_path = bundled_dir(installation.path()).join("CLASSIC Main.yaml");
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let expected_main_digest = Sha256::digest(selected_main.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let hook_main_path = main_path.clone();
    let hook_replacement_main = replacement_main.as_bytes().to_vec();

    let _faults = reset_fault::install(reset_fault::ResetFaults {
        before_local_ignore_publish: Some(Box::new(move || {
            std::fs::write(&hook_main_path, &hook_replacement_main)
                .expect("selected Main should be replaceable before Local Ignore publication");
        })),
        ..reset_fault::ResetFaults::default()
    });
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("generation should remain bound to the retained selected Main bytes");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("a generated Local Ignore from retained Main should return Ready");
    };

    assert_eq!(
        std::fs::read(&main_path).expect("replacement Main should be readable"),
        replacement_main.as_bytes(),
        "the test hook must replace Main during generation"
    );
    assert_eq!(snapshot.yaml_data().autoscan_text, "Retained snapshot");
    assert_eq!(snapshot.yaml_data().ignore_list, ["RetainedDefault.dll"]);
    assert_eq!(
        snapshot.main().identity().sha256_hex(),
        expected_main_digest
    );
    assert_eq!(
        std::fs::read(ignore_path).expect("generated Local Ignore should be readable"),
        b"CLASSIC_Ignore_Fallout4:\n  - RetainedDefault.dll\n"
    );
    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::Generated
    );
}

#[test]
/// Unconfirmed parent-directory durability during Local Ignore creation logs and returns Ready.
fn local_ignore_creation_durability_unknown_still_returns_ready_generated_snapshot() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let _faults = reset_fault::install(reset_fault::ResetFaults {
        local_ignore_create_durability_unknown: true,
        ..reset_fault::ResetFaults::default()
    });
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("Durability::Unknown on missing Local Ignore creation must warn and succeed");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("generated Local Ignore should return Ready even when durability is Unknown");
    };

    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::Generated
    );
    assert_eq!(
        snapshot.yaml_data().ignore_list,
        ["SelectedMainDefault.dll"]
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("generated Local Ignore should be readable"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
    assert!(snapshot.diagnostics().iter().any(|diagnostic| {
        diagnostic.kind() == InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
            && diagnostic.path() == Some(ignore_path.as_path())
    }));
}

#[test]
/// Neutral Durable Publication failures project onto `InstalledYamlDataLoadError::LocalIgnoreCreate`.
fn local_ignore_create_publication_failures_project_to_local_ignore_create_error() {
    let ignore_path = Path::new("CLASSIC Data/CLASSIC Ignore.yaml");

    for stage in [
        classic_durable_publication::PublicationStage::Create,
        classic_durable_publication::PublicationStage::Write,
        classic_durable_publication::PublicationStage::Flush,
        classic_durable_publication::PublicationStage::Sync,
        classic_durable_publication::PublicationStage::Publish,
    ] {
        let error = classic_durable_publication::PublicationError::Stage {
            stage,
            path: ignore_path.to_path_buf(),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        };
        match project_local_ignore_create_error(ignore_path, error) {
            InstalledYamlDataLoadError::LocalIgnoreCreate { path, source } => {
                assert_eq!(path, ignore_path);
                assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
            }
            other => panic!("expected LocalIgnoreCreate for stage {stage}, got {other:?}"),
        }
    }
}

#[test]
fn installed_loading_returns_ready_snapshot_with_valid_existing_local_ignore() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let ignore_path = write_existing_local_ignore(installation.path());

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("a valid installation should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("valid existing Local Ignore should return Ready");
    };

    assert_eq!(snapshot.game(), GameId::Fallout4);
    assert_eq!(snapshot.game_data_role(), crate::GameDataRole::Fallout4);
    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::Existing
    );
    assert_eq!(snapshot.yaml_data().ignore_list, ["ExistingUserEntry.dll"]);
    assert_eq!(
        snapshot.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        snapshot.game_file().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(snapshot.main().schema_version().to_string(), "2.0");
    assert_eq!(snapshot.game_file().schema_version().to_string(), "1.0");
    assert_eq!(
        snapshot.local_ignore_identity().byte_len(),
        IGNORE_YAML.len() as u64
    );
    assert!(snapshot.diagnostics().is_empty());
    assert_eq!(
        std::fs::read(ignore_path).expect("existing Local Ignore should remain readable"),
        IGNORE_YAML.as_bytes()
    );
}

#[test]
/// An upgrading install keeps the exclusions it already had at the pre-`CLASSIC Data/` location.
///
/// The regression this pins is silent: generating defaults at the new path instead of adopting the
/// old file leaves the user's `CLASSIC Ignore.yaml` intact one directory up while quietly changing
/// every scan result, with nothing to attribute the change to.
fn legacy_root_level_local_ignore_is_adopted_instead_of_generating_defaults() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let legacy_path = installation.path().join("CLASSIC Ignore.yaml");
    std::fs::write(&legacy_path, IGNORE_YAML).expect("legacy Local Ignore should be written");
    let canonical_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("an installation with only a legacy Local Ignore should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("an adopted legacy Local Ignore should return Ready");
    };

    assert_eq!(
        snapshot.yaml_data().ignore_list,
        ["ExistingUserEntry.dll"],
        "the user's own exclusions must survive the layout move"
    );
    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::Existing,
        "adopted user content is not generated defaults, and must not be reported as such"
    );
    assert_eq!(
        std::fs::read(&canonical_path).expect("canonical Local Ignore should be published"),
        IGNORE_YAML.as_bytes()
    );
    assert_eq!(
        std::fs::read(&legacy_path).expect("legacy Local Ignore should remain readable"),
        IGNORE_YAML.as_bytes(),
        "adoption copies rather than moves, so a downgrade still finds the original"
    );
    assert!(
        snapshot.diagnostics().iter().any(|diagnostic| {
            diagnostic.kind == InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
                && diagnostic.message.contains("legacy root-level")
        }),
        "adoption must be attributable in diagnostics, got {:?}",
        snapshot.diagnostics()
    );
}

#[test]
fn installed_snapshot_debug_does_not_expose_retained_content() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    write_existing_local_ignore(installation.path());

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("a valid installation should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("valid existing Local Ignore should return Ready");
    };
    let debug = format!("{snapshot:?}");

    assert!(!debug.contains("Bundled autoscan"));
    assert!(!debug.contains("ExistingUserEntry.dll"));
}

#[test]
fn installed_snapshot_drops_blank_simplify_remove_entries() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    // Removal tests `line.contains(entry)`, so a blank entry would strip every line.
    let main_yaml = format!(
        "{MAIN_YAML}exclude_log_records:\n  - '(void*)'\n  - ''\n  - '   '\n  - Basic Render Driver\n"
    );
    write_bundled_install_with_main(installation.path(), &main_yaml);
    write_existing_local_ignore(installation.path());

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("a valid installation should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("valid existing Local Ignore should return Ready");
    };

    assert_eq!(
        snapshot.simplify_remove_list(),
        ["(void*)", "Basic Render Driver"]
    );
}

#[test]
fn installed_loading_selects_main_and_game_independently() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    write_existing_local_ignore(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let updated_main = MAIN_YAML.replace("Bundled autoscan", "Updated installed autoscan");
    std::fs::write(cache.join("CLASSIC Main.yaml"), updated_main)
        .expect("updated Main should be written");
    std::fs::write(
        cache.join("CLASSIC Fallout4.yaml"),
        GAME_YAML.replace(
            "Main_Root_Name: \"Fallout 4\"",
            "Main_Root_Name: \"Skyrim\"",
        ),
    )
    .expect("semantically invalid updated game should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("independently selectable candidates should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("independently selected valid data should return Ready");
    };

    assert_eq!(
        snapshot.main().provenance(),
        InstalledYamlDataProvenance::Updated
    );
    assert_eq!(
        snapshot.game_file().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(snapshot.main().identity().sha256_hex(), UPDATED_MAIN_SHA256);
    assert_eq!(snapshot.game_file().identity().sha256_hex(), GAME_SHA256);
    assert_eq!(
        snapshot.yaml_data().autoscan_text,
        "Updated installed autoscan"
    );
    assert!(snapshot.diagnostics().iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Game)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
}

#[test]
fn installed_snapshot_remains_stable_after_selected_files_change() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let ignore_path = write_existing_local_ignore(installation.path());

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("valid selected files should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("valid selected files should return Ready");
    };

    let databases = bundled_dir(installation.path());
    std::fs::write(databases.join("CLASSIC Main.yaml"), "changed after loading")
        .expect("selected Main path should be replaceable");
    std::fs::write(
        databases.join("CLASSIC Fallout4.yaml"),
        "changed after loading",
    )
    .expect("selected game path should be replaceable");
    std::fs::write(&ignore_path, "changed after loading")
        .expect("selected Local Ignore path should be replaceable");

    assert_eq!(snapshot.yaml_data().autoscan_text, "Bundled autoscan");
    assert_eq!(snapshot.yaml_data().game_root_name, "Fallout 4");
    assert_eq!(snapshot.yaml_data().ignore_list, ["ExistingUserEntry.dll"]);
    assert_eq!(snapshot.main().identity().sha256_hex(), MAIN_SHA256);
    assert_eq!(snapshot.game_file().identity().sha256_hex(), GAME_SHA256);
    assert_eq!(snapshot.local_ignore_identity().sha256_hex(), IGNORE_SHA256);
}

#[test]
/// Proceed Without Ignore uses retained data and leaves every installation file untouched.
fn malformed_local_ignore_can_proceed_without_ignore_from_retained_snapshot_without_writes() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require an expected recovery decision");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };

    assert_eq!(plan.local_ignore_path(), ignore_path);
    assert_eq!(
        plan.malformed_local_ignore_identity().sha256_hex(),
        Sha256::digest(malformed_ignore)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(
        plan.default_local_ignore_identity()
            .expect("valid selected-Main defaults should retain an identity")
            .sha256_hex(),
        Sha256::digest(DEFAULT_IGNORE_YAML.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert!(plan.diagnostics().iter().any(|diagnostic| {
        diagnostic.role().is_none()
            && diagnostic.candidate().is_none()
            && diagnostic.path() == Some(ignore_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Parse
    }));

    let databases = bundled_dir(installation.path());
    let main_path = databases.join("CLASSIC Main.yaml");
    let game_path = databases.join("CLASSIC Fallout4.yaml");
    std::fs::write(&main_path, "changed after recovery was requested")
        .expect("selected Main path should be replaceable");
    std::fs::write(&game_path, "changed after recovery was requested")
        .expect("selected game path should be replaceable");
    let before_proceed = [
        std::fs::read(&main_path).expect("changed Main should remain readable"),
        std::fs::read(&game_path).expect("changed game should remain readable"),
        std::fs::read(&ignore_path).expect("malformed Local Ignore should remain readable"),
    ];

    let snapshot = plan.proceed_without_ignore();

    assert_eq!(snapshot.yaml_data().autoscan_text, "Bundled autoscan");
    assert_eq!(snapshot.yaml_data().game_root_name, "Fallout 4");
    assert!(snapshot.yaml_data().ignore_list.is_empty());
    assert_eq!(
        snapshot.local_ignore_state(),
        LocalIgnoreYamlDataState::ProceedWithoutIgnore
    );
    assert_eq!(
        snapshot.local_ignore_identity().sha256_hex(),
        Sha256::digest(malformed_ignore)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(
        [
            std::fs::read(&main_path).expect("Main should remain readable after proceeding"),
            std::fs::read(&game_path).expect("game should remain readable after proceeding"),
            std::fs::read(&ignore_path)
                .expect("Local Ignore should remain readable after proceeding"),
        ],
        before_proceed
    );
}

#[test]
/// Reset retains an exact durable backup and publishes the already selected Main defaults.
fn malformed_local_ignore_can_reset_to_retained_defaults_with_verified_backup_metadata() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let databases = bundled_dir(installation.path());
    let main_path = databases.join("CLASSIC Main.yaml");
    let game_path = databases.join("CLASSIC Fallout4.yaml");
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"\xffuser-edit\0\r\nCLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    let malformed_sha256 = Sha256::digest(malformed_ignore)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let backup_directory = installation
        .path()
        .join("CLASSIC Backup")
        .join("YAML Data")
        .join("Local Ignore");
    std::fs::create_dir_all(&backup_directory)
        .expect("legacy backup directory should be creatable");
    let legacy_content_path =
        backup_directory.join(format!("CLASSIC Ignore.yaml.{malformed_sha256}.bak"));
    std::fs::write(&legacy_content_path, b"untrusted prior backup")
        .expect("legacy content-addressed path should be writable");

    std::fs::write(
        &main_path,
        main_with_default("ChangedAfterDecision.dll", "Changed autoscan"),
    )
    .expect("selected Main path should be replaceable after planning");
    std::fs::write(&game_path, "changed after recovery decision")
        .expect("selected game path should be replaceable after planning");

    let reset = plan
        .reset_to_default()
        .expect("retained defaults should reset Local Ignore");
    let LocalIgnoreResetOutcome::Reset(result) = reset else {
        panic!("unchanged malformed Local Ignore should reset successfully");
    };

    assert_eq!(result.local_ignore_path(), ignore_path);
    assert_ne!(result.backup_path(), legacy_content_path);
    assert_eq!(
        std::fs::read(&legacy_content_path)
            .expect("untrusted prior backup should remain untouched"),
        b"untrusted prior backup"
    );
    let backup_name = result
        .backup_path()
        .file_name()
        .expect("owned backup should have a filename")
        .to_string_lossy();
    assert!(backup_name.starts_with(&format!("CLASSIC Ignore.yaml.{malformed_sha256}.")));
    assert!(backup_name.ends_with(".bak"));
    assert_eq!(
        std::fs::read(result.backup_path()).expect("verified backup should remain readable"),
        malformed_ignore
    );
    assert_eq!(
        result.backup_identity(),
        result.malformed_local_ignore_identity()
    );
    assert_eq!(result.backup_identity().sha256_hex(), malformed_sha256);
    assert_eq!(
        std::fs::read(&ignore_path).expect("reset Local Ignore should remain readable"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
    assert_eq!(
        result.replacement_identity().sha256_hex(),
        Sha256::digest(DEFAULT_IGNORE_YAML.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    assert_eq!(
        result.snapshot().local_ignore_state(),
        LocalIgnoreYamlDataState::ResetToDefault
    );
    assert_eq!(
        result.snapshot().yaml_data().ignore_list,
        ["SelectedMainDefault.dll"]
    );
    assert_eq!(
        result.snapshot().yaml_data().autoscan_text,
        "Bundled autoscan"
    );
    assert_eq!(result.snapshot().yaml_data().game_root_name, "Fallout 4");
    assert!(result.snapshot().diagnostics().iter().any(|diagnostic| {
        diagnostic.kind() == InstalledYamlDataDiagnosticKind::LocalIgnoreReset
            && diagnostic.path() == Some(ignore_path.as_path())
    }));
    assert!(
        !PathBuf::from(format!("{}.prev", ignore_path.display())).exists(),
        "Local Ignore reset must not publish update-channel rollback state"
    );

    std::fs::write(&main_path, MAIN_WITH_DEFAULT_YAML)
        .expect("bundled Main should be restored for durable reload");
    std::fs::write(&game_path, GAME_YAML)
        .expect("bundled game should be restored for durable reload");
    let reloaded = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("durably reset Local Ignore should load normally");
    let InstalledYamlDataLoadOutcome::Ready(reloaded) = reloaded else {
        panic!("durably reset Local Ignore should no longer require recovery");
    };
    assert_eq!(
        reloaded.local_ignore_state(),
        LocalIgnoreYamlDataState::Existing
    );
    assert_eq!(
        reloaded.yaml_data().ignore_list,
        ["SelectedMainDefault.dll"]
    );
}

#[cfg(unix)]
#[test]
/// A legacy content-addressed symlink can never become the verified reset backup.
fn local_ignore_reset_owns_a_unique_backup_instead_of_following_a_legacy_symlink() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    let malformed_sha256 = Sha256::digest(malformed_ignore)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let backup_directory = installation
        .path()
        .join("CLASSIC Backup")
        .join("YAML Data")
        .join("Local Ignore");
    std::fs::create_dir_all(&backup_directory).expect("backup directory should be creatable");
    let legacy_symlink =
        backup_directory.join(format!("CLASSIC Ignore.yaml.{malformed_sha256}.bak"));
    std::os::unix::fs::symlink(&ignore_path, &legacy_symlink)
        .expect("legacy backup symlink should be creatable");

    let reset = plan
        .reset_to_default()
        .expect("untrusted legacy symlink should not block an owned backup");
    let LocalIgnoreResetOutcome::Reset(result) = reset else {
        panic!("unchanged Local Ignore should reset successfully");
    };

    assert_ne!(result.backup_path(), legacy_symlink);
    assert_eq!(
        std::fs::read(result.backup_path()).expect("owned backup should remain readable"),
        malformed_ignore
    );
    assert_eq!(
        std::fs::read(&legacy_symlink).expect("legacy symlink should still follow canonical state"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
}

#[test]
/// Changed or removed malformed bytes conflict before backup or replacement publication.
fn stale_local_ignore_reset_plan_returns_typed_conflict_without_overwriting_current_state() {
    for (defaults_case, main_yaml) in [
        ("valid", MAIN_WITH_DEFAULT_YAML),
        ("unavailable", MAIN_YAML),
    ] {
        for (mutation_case, replacement, remove_parent) in [
            ("changed", Some(b"newer user edit".as_slice()), false),
            ("removed", None, false),
            ("parent-removed", None, true),
        ] {
            let installation = tempdir().expect("installation root should be created");
            let cache_root = tempdir().expect("cache root should be created");
            write_bundled_install_with_main(installation.path(), main_yaml);
            let ignore_path = installation
                .path()
                .join("CLASSIC Data")
                .join("CLASSIC Ignore.yaml");
            let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
            std::fs::write(&ignore_path, malformed_ignore)
                .expect("malformed Local Ignore should be written");
            let outcome = load_installed_yaml_data_with_env(
                InstalledYamlDataLoadRequest {
                    installation_root: installation.path().to_path_buf(),
                    game: GameId::Fallout4,
                    selected_game_version: "Original".to_string(),
                },
                isolated_cache_env(cache_root.path()),
            )
            .expect("malformed Local Ignore should require recovery");
            let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
                panic!("malformed Local Ignore should return a recovery plan");
            };

            if remove_parent {
                std::fs::remove_dir_all(
                    ignore_path
                        .parent()
                        .expect("Local Ignore should have a containing directory"),
                )
                .expect("Local Ignore containing directory should be removable");
            } else if let Some(bytes) = replacement {
                std::fs::write(&ignore_path, bytes).expect("newer Local Ignore should be written");
            } else {
                std::fs::remove_file(&ignore_path).expect("Local Ignore should be removable");
            }

            let reset = plan.reset_to_default().unwrap_or_else(|error| {
                panic!(
                    "{defaults_case} defaults with {mutation_case} file should be typed conflict, got {error}"
                )
            });
            let LocalIgnoreResetOutcome::Conflict(conflict) = reset else {
                panic!(
                    "{defaults_case} defaults with {mutation_case} file should not reset stale Local Ignore bytes"
                );
            };

            assert_eq!(
                conflict.expected_identity().sha256_hex(),
                Sha256::digest(malformed_ignore)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
                "{defaults_case} defaults with {mutation_case} file"
            );
            assert_eq!(
                conflict.actual_identity().is_some(),
                replacement.is_some(),
                "{defaults_case} defaults with {mutation_case} file"
            );
            assert!(
                conflict.backup_path().is_none(),
                "{defaults_case} defaults with {mutation_case} file"
            );
            assert_eq!(
                std::fs::read(&ignore_path).ok().as_deref(),
                replacement,
                "{defaults_case} defaults with {mutation_case} file"
            );
            assert!(
                !installation.path().join("CLASSIC Backup").exists(),
                "{defaults_case} defaults with {mutation_case} file must conflict before backup publication"
            );
        }
    }
}

#[test]
/// Every neutral publication failure reaches the published reset code the bindings expect.
///
/// The failures themselves are provoked against real files in `classic-durable-publication`. What
/// stays this crate's responsibility, and what this covers directly rather than through a fake, is
/// the projection: which published error code a failure becomes, which stage it carries, and which
/// path it names.
fn every_publication_failure_projects_onto_its_published_reset_code() {
    let backup = Path::new("CLASSIC Backup/YAML Data/Local Ignore/CLASSIC Ignore.yaml.bak");
    let canonical = Path::new("CLASSIC Data/CLASSIC Ignore.yaml");

    for (publication_stage, reset_stage) in [
        (
            classic_durable_publication::PublicationStage::Create,
            LocalIgnoreResetPublicationStage::Create,
        ),
        (
            classic_durable_publication::PublicationStage::Write,
            LocalIgnoreResetPublicationStage::Write,
        ),
        (
            classic_durable_publication::PublicationStage::Flush,
            LocalIgnoreResetPublicationStage::Flush,
        ),
        (
            classic_durable_publication::PublicationStage::Sync,
            LocalIgnoreResetPublicationStage::Sync,
        ),
        (
            classic_durable_publication::PublicationStage::Publish,
            LocalIgnoreResetPublicationStage::Publish,
        ),
    ] {
        let stage_failure = || classic_durable_publication::PublicationError::Stage {
            stage: publication_stage,
            path: PathBuf::from("ignored; the reset names its own path"),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        };

        // The same stage means different things depending on which publication failed, which is
        // exactly why the kind is threaded through the projection.
        match project_publication_error(
            LocalIgnoreResetPublicationKind::Backup,
            backup,
            stage_failure(),
        ) {
            LocalIgnoreResetError::BackupPublication {
                path,
                stage,
                source,
            } => {
                assert_eq!(path, backup);
                assert_eq!(stage, reset_stage);
                assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
            }
            other => panic!("expected a backup publication failure, got {other}"),
        }
        match project_publication_error(
            LocalIgnoreResetPublicationKind::Replacement,
            canonical,
            stage_failure(),
        ) {
            LocalIgnoreResetError::ReplacementPublication {
                path,
                stage,
                source,
            } => {
                assert_eq!(path, canonical);
                assert_eq!(stage, reset_stage);
                assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
            }
            other => panic!("expected a replacement publication failure, got {other}"),
        }
    }

    // Verification failures carry no stage at all, and their reason strings are published contract.
    match project_publication_error(
        LocalIgnoreResetPublicationKind::Backup,
        backup,
        classic_durable_publication::PublicationError::BackupUnreadable {
            path: backup.to_path_buf(),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        },
    ) {
        LocalIgnoreResetError::BackupVerification { path, reason } => {
            assert_eq!(path, backup);
            assert_eq!(reason, "denied");
        }
        other => panic!("expected a backup verification failure, got {other}"),
    }
    match project_publication_error(
        LocalIgnoreResetPublicationKind::Backup,
        backup,
        classic_durable_publication::PublicationError::BackupMismatch {
            path: backup.to_path_buf(),
            expected: classic_durable_publication::ContentIdentity::from_bytes(b"original"),
            actual: classic_durable_publication::ContentIdentity::from_bytes(b"corrupted"),
        },
    ) {
        LocalIgnoreResetError::BackupVerification { path, reason } => {
            assert_eq!(path, backup);
            assert_eq!(
                reason,
                "published backup bytes differ from the retained malformed bytes"
            );
        }
        other => panic!("expected a backup verification failure, got {other}"),
    }
}

#[test]
/// The shared terminal stage keeps this crate's published `Publish` spelling.
///
/// Stated on its own, outside the table above, because the other caller of the shared module —
/// `classic-user-settings-core` — names this same terminal stage `Replace` for its own published
/// codes. The two vocabularies agreeing here is a fact about these enums, not a rule, so it is
/// checked rather than assumed. If it ever stopped holding, the CXX bridge's frozen FFI enum and
/// the scan-run contract's `Publish` failure stage would both shift together and silently.
fn the_shared_terminal_publish_stage_keeps_this_crates_publish_spelling() {
    let projected = project_publication_error(
        LocalIgnoreResetPublicationKind::Replacement,
        Path::new("CLASSIC Data/CLASSIC Ignore.yaml"),
        classic_durable_publication::PublicationError::Stage {
            stage: classic_durable_publication::PublicationStage::Publish,
            path: PathBuf::from("ignored; the reset names its own path"),
            source: io::Error::other("terminal stage failure"),
        },
    );

    let LocalIgnoreResetError::ReplacementPublication { stage, .. } = &projected else {
        panic!("expected a replacement publication failure, got {projected}");
    };
    assert_eq!(*stage, LocalIgnoreResetPublicationStage::Publish);
    // The published message renders the stage with `{stage:?}`, so the variant's *spelling* is
    // contract too, not only its identity.
    assert_eq!(format!("{stage:?}"), "Publish");
    assert!(projected.to_string().contains("at Publish"));
}

#[test]
/// A post-publish sync failure reports that canonical defaults are already authoritative.
fn local_ignore_reset_types_durability_unknown_after_canonical_replacement() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    let _faults = reset_fault::install(reset_fault::ResetFaults {
        replacement_durability_unknown: true,
        ..reset_fault::ResetFaults::default()
    });

    let error = plan
        .reset_to_default()
        .expect_err("post-publish directory sync failure should remain typed");

    match error {
        LocalIgnoreResetError::ReplacementDurabilityUnknown { receipt, .. } => {
            assert_eq!(receipt.path, ignore_path);
            assert_eq!(
                std::fs::read(&receipt.backup_path)
                    .expect("verified backup should remain readable"),
                malformed_ignore
            );
            assert_eq!(
                receipt.malformed_identity,
                YamlDataContentIdentity::from_bytes(malformed_ignore)
            );
            assert_eq!(receipt.backup_identity, receipt.malformed_identity);
            assert_eq!(
                receipt.replacement_identity,
                YamlDataContentIdentity::from_bytes(DEFAULT_IGNORE_YAML.as_bytes())
            );
        }
        other => panic!("expected replacement durability uncertainty, got {other}"),
    }
    assert_eq!(
        std::fs::read(&ignore_path).expect("published defaults should remain authoritative"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
}

#[test]
/// Unavailable retained defaults reject reset before backup while Proceed Without Ignore remains valid.
fn local_ignore_reset_reports_unavailable_defaults_without_mutation() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };

    let error = plan
        .reset_to_default()
        .expect_err("unavailable retained defaults should reject reset");

    assert!(matches!(
        error,
        LocalIgnoreResetError::DefaultsUnavailable { .. }
    ));
    assert_eq!(
        std::fs::read(&ignore_path).expect("original Local Ignore should remain readable"),
        malformed_ignore
    );
    assert!(!installation.path().join("CLASSIC Backup").exists());
}

#[test]
/// A change during durable backup is preserved and reported with the verified backup location.
fn local_ignore_reset_rechecks_conflict_immediately_before_atomic_replacement() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    let newer_bytes = b"newer edit made while backup was publishing".to_vec();
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    // Land a user edit in the window the verified backup occupies, which is exactly what the
    // recheck adjacent to the replacement exists to catch.
    let racing_path = ignore_path.clone();
    let racing_bytes = newer_bytes.clone();
    let _faults = reset_fault::install(reset_fault::ResetFaults {
        after_verified_backup: Some(Box::new(move || {
            std::fs::write(&racing_path, &racing_bytes)
                .expect("a racing edit should be writable during backup publication");
        })),
        ..reset_fault::ResetFaults::default()
    });

    let reset = plan
        .reset_to_default()
        .expect("late file change should be a typed conflict");
    let LocalIgnoreResetOutcome::Conflict(conflict) = reset else {
        panic!("late file change must not be overwritten");
    };

    assert_eq!(
        conflict
            .actual_identity()
            .expect("changed file should expose its identity")
            .sha256_hex(),
        Sha256::digest(&newer_bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let backup_path = conflict
        .backup_path()
        .expect("late conflict should expose the already verified backup");
    assert_eq!(
        std::fs::read(backup_path).expect("verified backup should remain readable"),
        malformed_ignore
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("newer Local Ignore should remain authoritative"),
        newer_bytes
    );
}

#[test]
/// Once entered, reset reaches a complete durable result without observing cancellation state.
fn local_ignore_reset_critical_section_is_explicitly_non_interruptible() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, b"CLASSIC_Ignore_Fallout4: [unterminated")
        .expect("malformed Local Ignore should be written");
    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let cancellation = Arc::new(AtomicBool::new(false));
    let worker_entered = Arc::clone(&entered);
    let worker_release = Arc::clone(&release);

    // Faults are thread-local, so the hook is installed on the worker thread rather than here.
    // It parks the reset between the verified backup and the replacement, which is the middle of
    // the critical section, and holds it there while cancellation is requested.
    let resetter = std::thread::spawn(move || {
        let _faults = reset_fault::install(reset_fault::ResetFaults {
            after_verified_backup: Some(Box::new(move || {
                worker_entered.wait();
                worker_release.wait();
            })),
            ..reset_fault::ResetFaults::default()
        });
        plan.reset_to_default()
    });
    entered.wait();
    cancellation.store(true, Ordering::Release);
    release.wait();
    let reset = resetter
        .join()
        .expect("reset worker should not panic")
        .expect("critical section should finish successfully");

    assert!(cancellation.load(Ordering::Acquire));
    assert!(matches!(reset, LocalIgnoreResetOutcome::Reset(_)));
    assert_eq!(
        std::fs::read(&ignore_path).expect("reset Local Ignore should remain readable"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
}

#[test]
/// Removing the installation root surfaces LockOpen(NotFound) as a typed reset conflict.
fn removed_installation_root_maps_lock_open_not_found_to_reset_conflict() {
    let workspace = tempdir().expect("temporary workspace should be created");
    let install_root = workspace.path().join("installation");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(&install_root, MAIN_WITH_DEFAULT_YAML);
    let ignore_path = install_root.join("CLASSIC Data").join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: install_root.clone(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };

    std::fs::remove_dir_all(&install_root)
        .expect("entire installation root should be removable before reset");

    let reset = plan
        .reset_to_default()
        .expect("removed installation root should become a typed reset conflict");
    let LocalIgnoreResetOutcome::Conflict(conflict) = reset else {
        panic!("removed installation root must conflict instead of resetting");
    };
    assert_eq!(
        conflict.expected_identity(),
        &YamlDataContentIdentity::from_bytes(malformed_ignore)
    );
    assert!(conflict.actual_identity().is_none());
    assert!(conflict.backup_path().is_none());
}

#[test]
/// Reset acquires `.classic-local-ignore-reset.lock` through Durable Publication's LockPolicy::at.
fn local_ignore_reset_serializes_on_installation_root_lock_policy() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should require recovery");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };

    let lock_path = installation.path().join(".classic-local-ignore-reset.lock");
    let held_lock = classic_durable_publication::LockPolicy::at(&lock_path)
        .acquire(&ignore_path)
        .expect("test should acquire the installation-root reset lock");
    let started = Arc::new(Barrier::new(2));
    let completed = Arc::new(AtomicBool::new(false));
    let worker_started = Arc::clone(&started);
    let worker_completed = Arc::clone(&completed);

    let worker = std::thread::spawn(move || {
        worker_started.wait();
        let outcome = plan.reset_to_default();
        worker_completed.store(true, Ordering::Release);
        outcome
    });

    started.wait();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(
        !completed.load(Ordering::Acquire),
        "reset must block while another holder owns `.classic-local-ignore-reset.lock`"
    );
    assert_eq!(
        std::fs::read(&ignore_path).expect("malformed Local Ignore should stay untouched"),
        malformed_ignore
    );

    drop(held_lock);
    let reset = worker
        .join()
        .expect("reset worker should not panic")
        .expect("reset should succeed once the lock is released");
    assert!(matches!(reset, LocalIgnoreResetOutcome::Reset(_)));
    assert_eq!(
        std::fs::read(&ignore_path).expect("reset Local Ignore should be readable"),
        DEFAULT_IGNORE_YAML.as_bytes()
    );
}

#[test]
/// Non-NotFound lock failures project onto `LocalIgnoreResetError::Lock` with the canonical path.
fn reset_lock_failures_project_to_reset_lock_error() {
    let canonical = Path::new("CLASSIC Data/CLASSIC Ignore.yaml");
    let lock_file = PathBuf::from(".classic-local-ignore-reset.lock");

    for error in [
        classic_durable_publication::PublicationError::LockOpen {
            path: lock_file.clone(),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "lock open denied"),
        },
        classic_durable_publication::PublicationError::LockAcquire {
            path: lock_file,
            source: io::Error::new(io::ErrorKind::WouldBlock, "lock acquire failed"),
        },
    ] {
        let expected_kind = error
            .io_source()
            .expect("lock error carries an io source")
            .kind();
        match project_reset_lock_error(canonical, error) {
            LocalIgnoreResetError::Lock { path, source } => {
                assert_eq!(path, canonical);
                assert_eq!(source.kind(), expected_kind);
            }
            other => panic!("expected LocalIgnoreResetError::Lock, got {other}"),
        }
    }
}

#[test]
/// Invalid selected-Main defaults do not block the non-mutating proceed recovery decision.
fn malformed_local_ignore_can_proceed_when_selected_main_defaults_are_unavailable() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), MAIN_YAML);
    let databases = bundled_dir(installation.path());
    let main_path = databases.join("CLASSIC Main.yaml");
    let game_path = databases.join("CLASSIC Fallout4.yaml");
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&ignore_path, malformed_ignore)
        .expect("malformed Local Ignore should be written");
    let original_files = [
        std::fs::read(&main_path).expect("Main should remain readable"),
        std::fs::read(&game_path).expect("game should remain readable"),
        std::fs::read(&ignore_path).expect("Local Ignore should remain readable"),
    ];

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("malformed Local Ignore should remain recoverable without usable defaults");
    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = outcome else {
        panic!("malformed Local Ignore should return a recovery plan");
    };
    assert!(plan.default_local_ignore_identity().is_none());

    let snapshot = plan.proceed_without_ignore();

    assert!(snapshot.yaml_data().ignore_list.is_empty());
    assert_eq!(
        [
            std::fs::read(&main_path).expect("Main should remain readable after proceed"),
            std::fs::read(&game_path).expect("game should remain readable after proceed"),
            std::fs::read(&ignore_path).expect("Local Ignore should remain readable after proceed"),
        ],
        original_files
    );
}

#[test]
/// Every malformed Local Ignore shape requires recovery again after operation-scoped proceed.
fn malformed_local_ignore_recovery_is_operation_scoped_and_never_mutates_files() {
    let cases = [
        (
            "invalid-utf8",
            vec![0xff],
            InstalledYamlDataDiagnosticKind::InvalidUtf8,
        ),
        (
            "malformed-yaml",
            b"CLASSIC_Ignore_Fallout4: [unterminated".to_vec(),
            InstalledYamlDataDiagnosticKind::Parse,
        ),
        (
            "invalid-role-data",
            b"CLASSIC_Ignore_Fallout4: not-a-sequence\n".to_vec(),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
    ];

    for (case, malformed_ignore, expected_kind) in cases {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install_with_main(installation.path(), MAIN_WITH_DEFAULT_YAML);
        let databases = bundled_dir(installation.path());
        let main_path = databases.join("CLASSIC Main.yaml");
        let game_path = databases.join("CLASSIC Fallout4.yaml");
        let ignore_path = installation
            .path()
            .join("CLASSIC Data")
            .join("CLASSIC Ignore.yaml");
        std::fs::write(&ignore_path, &malformed_ignore)
            .expect("malformed Local Ignore should be written");
        let original_files = [
            std::fs::read(&main_path).expect("Main should remain readable"),
            std::fs::read(&game_path).expect("game should remain readable"),
            std::fs::read(&ignore_path).expect("Local Ignore should remain readable"),
        ];
        let request = InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        };

        let first = load_installed_yaml_data_with_env(
            request.clone(),
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|error| panic!("{case} should require recovery, got {error}"));
        let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) = first else {
            panic!("{case} should return Local Ignore recovery required");
        };
        assert_eq!(
            plan.malformed_local_ignore_identity().byte_len(),
            malformed_ignore.len() as u64,
            "{case}"
        );
        assert!(
            plan.diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.kind() == expected_kind),
            "{case}"
        );

        let snapshot = plan.proceed_without_ignore();
        assert!(snapshot.yaml_data().ignore_list.is_empty(), "{case}");
        assert_eq!(
            [
                std::fs::read(&main_path).expect("Main should remain readable after proceed"),
                std::fs::read(&game_path).expect("game should remain readable after proceed"),
                std::fs::read(&ignore_path)
                    .expect("Local Ignore should remain readable after proceed"),
            ],
            original_files,
            "{case}"
        );

        let second =
            load_installed_yaml_data_with_env(request, isolated_cache_env(cache_root.path()))
                .unwrap_or_else(|error| {
                    panic!("{case} should require recovery again, got {error}")
                });
        let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(second_plan) = second else {
            panic!("{case} should require a new recovery decision on the next operation");
        };
        assert_eq!(
            second_plan.malformed_local_ignore_identity(),
            snapshot.local_ignore_identity(),
            "{case}"
        );
        assert_eq!(
            std::fs::read(&ignore_path)
                .expect("malformed Local Ignore should remain readable after reload"),
            malformed_ignore,
            "{case}"
        );
    }
}

#[test]
fn installed_loading_rejects_unsupported_games_before_file_io() {
    let error = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: PathBuf::from("paths-must-not-be-read"),
            game: GameId::Skyrim,
            selected_game_version: "auto".to_string(),
        },
        |_| panic!("unsupported game must fail before cache resolution"),
    )
    .expect_err("unsupported game should return a typed fatal result");

    assert!(matches!(
        error,
        InstalledYamlDataLoadError::UnsupportedGame {
            game: GameId::Skyrim
        }
    ));
}

#[test]
fn installed_loading_reports_no_usable_required_source() {
    let installation = tempdir().expect("installation root should be created");

    let error = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        |_| None,
    )
    .expect_err("missing required Main data should return a typed fatal result");

    let InstalledYamlDataLoadError::NoUsableSource { role, diagnostics } = error else {
        panic!("missing required Main should report no usable source");
    };
    assert_eq!(role, InstalledYamlDataRole::Main);
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Bundled)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Missing
    }));
}

#[test]
fn inspection_selects_updated_main_and_bundled_game_independently() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let updated_main = MAIN_YAML.replace("Bundled autoscan", "Updated autoscan");
    std::fs::write(cache.join("CLASSIC Main.yaml"), &updated_main)
        .expect("updated Main should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("compatible updated Main and bundled game should be inspected");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Updated
    );
    assert_eq!(
        inspection.game_file().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        inspection.main().identity().byte_len(),
        updated_main.len() as u64
    );
    assert_eq!(
        inspection.game_file().identity().byte_len(),
        GAME_YAML.len() as u64
    );
}

#[test]
fn invalid_previous_candidate_is_attributed_before_bundled_fallback() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let previous = cache.join("CLASSIC Main.yaml.prev");
    std::fs::write(&previous, "schema_version: [unterminated")
        .expect("invalid previous candidate should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("invalid previous candidate should fall back to bundled data");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert!(inspection.diagnostics().iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Previous)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Parse
            && diagnostic.path() == Some(previous.as_path())
    }));
}

#[test]
fn incompatible_and_semantically_invalid_updated_candidates_fall_back_independently() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        MAIN_YAML.replace("schema_version: \"2.0\"", "schema_version: \"3.0\""),
    )
    .expect("incompatible updated Main should be written");
    std::fs::write(
        cache.join("CLASSIC Fallout4.yaml"),
        GAME_YAML.replace(
            "Main_Root_Name: \"Fallout 4\"",
            "Main_Root_Name: \"Skyrim\"",
        ),
    )
    .expect("semantically invalid updated game should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("both rejected updates should fall back independently");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        inspection.game_file().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert!(inspection.diagnostics().iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::IncompatibleSchema
    }));
    assert!(inspection.diagnostics().iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Game)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
}

#[test]
fn missing_canonical_selects_previous_without_promoting_it() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let previous = cache.join("CLASSIC Main.yaml.prev");
    let previous_main = MAIN_YAML.replace("Bundled autoscan", "Recovered autoscan");
    std::fs::write(&previous, &previous_main).expect("previous Main should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("valid previous candidate should be selected read-only");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Previous
    );
    assert_eq!(
        inspection.main().identity().byte_len(),
        previous_main.len() as u64
    );
    assert!(
        previous.exists(),
        "inspection must preserve the previous sibling"
    );
    assert!(
        !cache.join("CLASSIC Main.yaml").exists(),
        "inspection must not promote the previous sibling"
    );
}

#[test]
fn present_invalid_canonical_never_selects_valid_previous() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let previous = cache.join("CLASSIC Main.yaml.prev");
    std::fs::write(&canonical, "schema_version: [invalid")
        .expect("invalid canonical should be written");
    std::fs::write(&previous, MAIN_YAML).expect("valid previous should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("present invalid canonical should fall back to bundled data");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert!(inspection.diagnostics().iter().any(|diagnostic| {
        diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Parse
    }));
    assert!(
        !inspection.diagnostics().iter().any(|diagnostic| {
            diagnostic.candidate() == Some(InstalledYamlDataProvenance::Previous)
        }),
        "a previous sibling must not participate while canonical exists"
    );
    assert_eq!(
        std::fs::read(&previous).expect("previous sibling should remain readable"),
        MAIN_YAML.as_bytes()
    );
}

#[test]
fn unavailable_cache_uses_bundled_data_with_structured_diagnostic() {
    let installation = tempdir().expect("installation root should be created");
    write_bundled_install(installation.path());

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        |_| None,
    )
    .expect("unavailable cache should leave bundled data eligible");

    assert_eq!(
        inspection.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert_eq!(
        inspection.game_file().provenance(),
        InstalledYamlDataProvenance::Bundled
    );
    assert!(inspection.diagnostics().iter().any(|diagnostic| {
        diagnostic.role().is_none()
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::CacheUnavailable
    }));
}

#[test]
fn fallout4_vr_maps_to_fallout4_and_unsupported_games_fail_before_file_io() {
    let installation = tempdir().expect("installation root should be created");
    write_bundled_install(installation.path());

    let vr = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4VR,
        },
        |_| None,
    )
    .expect("Fallout 4 VR should inspect Fallout 4 YAML Data");
    assert_eq!(vr.game(), GameId::Fallout4VR);
    assert_eq!(vr.game_data_role(), crate::GameDataRole::Fallout4);

    let unsupported = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: PathBuf::from("paths-must-not-be-read"),
            game: GameId::Skyrim,
        },
        |_| panic!("unsupported game must fail before cache resolution"),
    )
    .expect_err("unsupported game should return a typed error");
    assert!(matches!(
        unsupported,
        InstalledYamlDataInspectionError::UnsupportedGame {
            game: GameId::Skyrim
        }
    ));
}

#[test]
fn identity_is_derived_from_selected_bytes_and_local_ignore_is_untouched() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let updated_main = MAIN_YAML.replace("Bundled autoscan", "Exact owned bytes");
    std::fs::write(&canonical, &updated_main).expect("updated Main should be written");
    let local_ignore = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    let malformed_ignore = b"CLASSIC_Ignore_Fallout4: [unterminated";
    std::fs::write(&local_ignore, malformed_ignore)
        .expect("Local Ignore sentinel should be written");

    let inspection = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("Local Ignore must not participate in inspection");
    let expected_digest = Sha256::digest(updated_main.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();

    std::fs::write(&canonical, MAIN_YAML).expect("selected path should be replaceable afterward");

    assert_eq!(inspection.main().identity().sha256_hex(), expected_digest);
    assert_eq!(
        std::fs::read(&local_ignore).expect("Local Ignore should remain readable"),
        malformed_ignore
    );
}

// --- Vocabulary naming contract -------------------------------------------
//
// These sit in the owning crate because they assert what only the owner can:
// that the names this crate now owns satisfy the contract, and that the frozen
// tokens are the exact bytes the bindings already published. Every per-binding
// assertion about these strings derives its expectation from here.

#[test]
fn installed_yaml_data_provenance_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<InstalledYamlDataProvenance>();
}

#[test]
fn installed_yaml_data_diagnostic_kind_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<InstalledYamlDataDiagnosticKind>();
}

#[test]
fn local_ignore_yaml_data_state_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<LocalIgnoreYamlDataState>();
}

#[test]
fn every_installed_yaml_data_provenance_variant_is_listed_for_iteration() {
    // Nothing can ask a Rust enum how many variants it has, so this count is the
    // only guard against a variant that compiles - because `as_str` and `label`
    // are exhaustive matches - yet never appears in an exhaustive iteration. A
    // contributor adding a variant lands here and is told to add it to
    // `VARIANTS` too.
    assert_eq!(InstalledYamlDataProvenance::VARIANTS.len(), 3);
}

#[test]
fn every_installed_yaml_data_diagnostic_kind_variant_is_listed_for_iteration() {
    assert_eq!(InstalledYamlDataDiagnosticKind::VARIANTS.len(), 10);
}

#[test]
fn every_local_ignore_yaml_data_state_variant_is_listed_for_iteration() {
    assert_eq!(LocalIgnoreYamlDataState::VARIANTS.len(), 4);
}

#[test]
fn installed_yaml_data_provenance_tokens_are_the_frozen_published_spelling() {
    // One of the few places in the workspace where these literals are
    // legitimate: this is the definition of the frozen identifiers, not a
    // restatement of them. A change to any arm below is a breaking change to
    // every binding consumer and must fail loudly right now.
    assert_eq!(InstalledYamlDataProvenance::Updated.as_str(), "updated");
    assert_eq!(InstalledYamlDataProvenance::Previous.as_str(), "previous");
    assert_eq!(InstalledYamlDataProvenance::Bundled.as_str(), "bundled");
}

#[test]
fn installed_yaml_data_diagnostic_kind_tokens_are_the_frozen_published_spelling() {
    use InstalledYamlDataDiagnosticKind as Kind;
    assert_eq!(Kind::CacheUnavailable.as_str(), "cache_unavailable");
    assert_eq!(Kind::Missing.as_str(), "missing");
    assert_eq!(Kind::Read.as_str(), "read");
    // Not `invalid_utf_8`: the published spelling wins over what a mechanical
    // snake_case of the variant name would produce.
    assert_eq!(Kind::InvalidUtf8.as_str(), "invalid_utf8");
    assert_eq!(Kind::Parse.as_str(), "parse");
    assert_eq!(Kind::InvalidSchema.as_str(), "invalid_schema");
    assert_eq!(Kind::IncompatibleSchema.as_str(), "incompatible_schema");
    assert_eq!(Kind::InvalidRoleData.as_str(), "invalid_role_data");
    assert_eq!(
        Kind::LocalIgnoreGenerated.as_str(),
        "local_ignore_generated"
    );
    assert_eq!(Kind::LocalIgnoreReset.as_str(), "local_ignore_reset");
}

#[test]
fn local_ignore_yaml_data_state_tokens_are_the_frozen_published_spelling() {
    use LocalIgnoreYamlDataState as State;
    assert_eq!(State::Existing.as_str(), "existing");
    assert_eq!(State::Generated.as_str(), "generated");
    assert_eq!(
        State::ProceedWithoutIgnore.as_str(),
        "proceed_without_ignore"
    );
    assert_eq!(State::ResetToDefault.as_str(), "reset_to_default");
}

#[test]
fn the_five_conflicting_variants_carry_the_descriptive_display_label() {
    // The wording decision this crate is the arbiter of. The CLI and GUI printed
    // the terse form and the TUI printed the descriptive one; the descriptive
    // form is canonical because a frontend renders this label as a bare prefix
    // before a message, where the terse form reads as a status rather than a
    // fault. Pinned exactly, unlike the other labels, because these five are the
    // settled decision rather than free prose.
    assert_eq!(
        LocalIgnoreYamlDataState::Generated.label(),
        "generated from selected Main defaults"
    );
    assert_eq!(
        InstalledYamlDataDiagnosticKind::Parse.label(),
        "parse failure"
    );
    assert_eq!(
        InstalledYamlDataDiagnosticKind::Read.label(),
        "read failure"
    );
    assert_eq!(
        InstalledYamlDataDiagnosticKind::Missing.label(),
        "missing candidate"
    );
    assert_eq!(
        InstalledYamlDataDiagnosticKind::CacheUnavailable.label(),
        "update cache unavailable"
    );
}

#[test]
fn local_ignore_display_labels_use_glossary_capitalization() {
    // The reason a Display Label cannot be derived from its Vocabulary Token:
    // `Local Ignore` is a domain term, and no mechanical transform of
    // `local_ignore_reset` could know to capitalize it. Both variants below are
    // *named* for that term, which is what makes capitalizing it the glossary
    // spelling rather than a reword.
    assert_eq!(
        InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated.label(),
        "Local Ignore generated"
    );
    assert_eq!(
        InstalledYamlDataDiagnosticKind::LocalIgnoreReset.label(),
        "Local Ignore reset"
    );
}

#[test]
fn the_sixth_diverging_variant_takes_the_descriptive_form_verbatim() {
    // Issue #163's table settles five variants; this one also diverges between
    // the terse C++ frontends and the descriptive TUI but was not named there.
    // The standing rule decides it, and the TUI string is adopted exactly as it
    // reads today rather than being improved in passing — this same wording is
    // what the Crash Log Scan Run twin will delegate to, so any change here
    // would pre-empt that ticket's decision.
    assert_eq!(
        LocalIgnoreYamlDataState::ProceedWithoutIgnore.label(),
        "proceeded without ignore entries"
    );
}

#[test]
fn every_config_vocabulary_token_resolves_back_to_its_variant() {
    for variant in InstalledYamlDataProvenance::VARIANTS.iter().copied() {
        assert_eq!(
            from_token::<InstalledYamlDataProvenance>(variant.as_str()),
            Some(variant),
            "token `{}` did not resolve back to its own variant",
            variant.as_str()
        );
    }
    for variant in InstalledYamlDataDiagnosticKind::VARIANTS.iter().copied() {
        assert_eq!(
            from_token::<InstalledYamlDataDiagnosticKind>(variant.as_str()),
            Some(variant),
            "token `{}` did not resolve back to its own variant",
            variant.as_str()
        );
    }
    for variant in LocalIgnoreYamlDataState::VARIANTS.iter().copied() {
        assert_eq!(
            from_token::<LocalIgnoreYamlDataState>(variant.as_str()),
            Some(variant),
            "token `{}` did not resolve back to its own variant",
            variant.as_str()
        );
    }
}

#[test]
fn no_config_display_label_looks_like_a_vocabulary_token() {
    // Deliberately weaker than the tracer enum's equivalent, which also asserts
    // that a label never equals its own token. Three provenance labels and
    // `existing` legitimately do: all three frontends already render exactly
    // those words, and inventing prose to force a difference would make the
    // labels worse. What must still hold is that a label is never a token
    // *spelling* that leaked into presentation.
    let labels = InstalledYamlDataProvenance::VARIANTS
        .iter()
        .map(|variant| variant.label())
        .chain(
            InstalledYamlDataDiagnosticKind::VARIANTS
                .iter()
                .map(|variant| variant.label()),
        )
        .chain(
            LocalIgnoreYamlDataState::VARIANTS
                .iter()
                .map(|variant| variant.label()),
        )
        .chain(
            InstalledYamlDataRole::VARIANTS
                .iter()
                .map(|variant| variant.label()),
        );
    for label in labels {
        assert!(
            !label.contains('_'),
            "Display Label `{label}` looks like a Vocabulary Token"
        );
    }
}

#[test]
fn installed_yaml_data_role_satisfies_the_vocabulary_contract() {
    assert_vocabulary_conformance::<InstalledYamlDataRole>();
}

#[test]
fn every_installed_yaml_data_role_variant_is_listed_for_iteration() {
    assert_eq!(InstalledYamlDataRole::VARIANTS.len(), 2);
}

#[test]
fn installed_yaml_data_role_tokens_are_the_frozen_published_spelling() {
    // This enum never had a token method, so these are not a respelling of one -
    // they are the exact strings the Python and Node surfaces (since retired)
    // published from their own hand-written tables, adopted here so those
    // tables could be deleted without moving a single byte on either surface.
    assert_eq!(InstalledYamlDataRole::Main.as_str(), "main");
    assert_eq!(InstalledYamlDataRole::Game.as_str(), "game");
}

#[test]
fn every_installed_yaml_data_role_label_stays_distinct_from_its_token() {
    // The per-variant shape of the infrastructure-stage test in the TUI, applied
    // where this crate can assert it: exhaustive over `VARIANTS` rather than over
    // a literal table, so a variant added later is covered from the day it lands.
    //
    // The negative half is what carries the weight. `Main` is the variant whose
    // two forms differ, and they differ only by case, which is exactly the
    // difference a mechanical derivation would erase - so asserting the label is
    // not the token catches a future contributor who decides the two forms are
    // redundant. `Game` is pinned as a known equality for the same reason the
    // provenance labels are: `game` is already the right word in both roles.
    for role in InstalledYamlDataRole::VARIANTS.iter().copied() {
        let token = Vocabulary::as_str(role);
        let label = role.label();
        match role {
            InstalledYamlDataRole::Main => assert_ne!(
                label, token,
                "the Main role's Display Label should keep its glossary capitalization"
            ),
            InstalledYamlDataRole::Game => assert_eq!(
                label, token,
                "the game role's two forms are deliberately the same word"
            ),
        }
    }
}

#[test]
fn the_installed_yaml_data_role_display_renders_the_label_not_the_token() {
    // `Display` is spliced into user-facing prose - the `no usable Installed YAML
    // Data source for {role}` load errors, and `parse_candidate`'s parse and
    // empty-file labels - so it must render the Display Label. Adopting the
    // contract left this output byte-identical; this pins that, because routing
    // `Display` through `as_str` instead would silently downcase `Main`.
    assert_eq!(InstalledYamlDataRole::Main.to_string(), "Main");
    assert_eq!(InstalledYamlDataRole::Game.to_string(), "game");
}

fn main_yaml_with_help(version: &str, help_yaml: Option<&str>) -> String {
    let mut doc = format!(
        "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"{version}\"\n  version_date: \"2026-07-17\"\n"
    );
    if let Some(help) = help_yaml {
        doc.push_str("CLASSIC_Interface:\n");
        doc.push_str("  autoscan_text_Fallout4: \"Autoscan\"\n");
        doc.push_str("  help_popup_main: ");
        doc.push_str(help);
        doc.push('\n');
    }
    doc.push_str("catch_log_records: []\n");
    doc
}

#[test]
fn load_installed_help_popup_main_selects_compatible_updated_candidate_and_trims_text() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_help("9.1.0", Some("\"  Bundled help prose  \"")),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        main_yaml_with_help("9.2.0", Some(r#""\n  Updated help prose  \n""#)),
    )
    .expect("updated Main should be written");

    let loaded = load_installed_help_popup_main_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("compatible updated Main with help text should win");

    assert_eq!(loaded.text(), "Updated help prose");
    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Updated);
    assert!(loaded.diagnostics().is_empty());
}

#[test]
fn load_installed_help_popup_main_reads_previous_candidate_without_promoting_when_canonical_absent()
{
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_help("9.1.0", Some("\"Bundled help\"")),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical_path = cache.join("CLASSIC Main.yaml");
    let previous_path = cache.join("CLASSIC Main.yaml.prev");
    let previous_content = main_yaml_with_help("9.1.5", Some("\"  Previous help prose  \""));
    std::fs::write(&previous_path, &previous_content).expect("previous Main should be written");

    let loaded = load_installed_help_popup_main_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("valid .prev should be selected read-only when canonical is absent");

    assert_eq!(loaded.text(), "Previous help prose");
    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Previous);
    assert!(loaded.diagnostics().is_empty());
    assert!(
        !canonical_path.exists(),
        "read-only .prev fallback must never promote .prev into canonical path"
    );
    assert_eq!(
        std::fs::read_to_string(&previous_path).expect(".prev should remain readable"),
        previous_content,
        ".prev bytes must remain untouched"
    );
}

#[test]
fn load_installed_help_popup_main_falls_back_to_bundled_when_canonical_absent_and_previous_invalid()
{
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_help("9.1.0", Some("\"Bundled help after invalid prev\"")),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical_path = cache.join("CLASSIC Main.yaml");
    let previous_path = cache.join("CLASSIC Main.yaml.prev");
    let invalid_previous = main_yaml_with_help("9.1.5", Some("\"   \\n\\t  \""));
    std::fs::write(&previous_path, &invalid_previous).expect("invalid previous Main should be written");

    let loaded = load_installed_help_popup_main_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("absent canonical + invalid .prev should fall back to bundled");

    assert_eq!(loaded.text(), "Bundled help after invalid prev");
    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Bundled);
    assert!(
        loaded.diagnostics().iter().any(|diagnostic| {
            diagnostic.role() == Some(InstalledYamlDataRole::Main)
                && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Previous)
                && diagnostic.path() == Some(previous_path.as_path())
                && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
        }),
        "expected Previous InvalidRoleData diagnostic, got {:?}",
        loaded.diagnostics()
    );
    assert!(
        !canonical_path.exists(),
        "fallback after invalid .prev must not create or promote canonical cache file"
    );
    assert_eq!(
        std::fs::read_to_string(&previous_path).expect("invalid .prev should remain readable"),
        invalid_previous,
        "rejected .prev file must remain untouched on disk"
    );
}

#[test]
fn load_installed_help_popup_main_falls_back_directly_to_bundled_skipping_prev_without_mutating_cache()
{
    let cases = [
        (
            "incompatible schema_version",
            "schema_version: \"99.0\"\nCLASSIC_Info:\n  version: \"9.2.0\"\nCLASSIC_Interface:\n  help_popup_main: \"Too new\"\n".to_string(),
            InstalledYamlDataDiagnosticKind::IncompatibleSchema,
        ),
        (
            "validate_main invalid release semver",
            main_yaml_with_help("9.2.0-rc1", Some("\"Prerelease help\"")),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            "missing CLASSIC_Interface section",
            main_yaml_with_help("9.2.0", None),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            "missing help_popup_main key",
            "schema_version: \"2.0\"\nCLASSIC_Info:\n  version: \"9.2.0\"\nCLASSIC_Interface:\n  autoscan_text_Fallout4: \"Autoscan\"\n".to_string(),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            "null help_popup_main",
            main_yaml_with_help("9.2.0", Some("null")),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            "blank help_popup_main",
            main_yaml_with_help("9.2.0", Some("\"   \\n\\t  \"")),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
        (
            "non-string help_popup_main",
            main_yaml_with_help("9.2.0", Some("42")),
            InstalledYamlDataDiagnosticKind::InvalidRoleData,
        ),
    ];

    for (label, invalid_updated, expected_kind) in cases {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install_with_main(
            installation.path(),
            &main_yaml_with_help("9.1.0", Some("\"Bundled fallback help\"")),
        );
        let cache = cache_dir(cache_root.path());
        std::fs::create_dir_all(&cache).expect("cache dir should be created");
        let canonical_path = cache.join("CLASSIC Main.yaml");
        let previous_path = cache.join("CLASSIC Main.yaml.prev");
        let previous_content =
            main_yaml_with_help("9.1.5", Some("\"Previous help must be skipped\""));
        std::fs::write(&canonical_path, &invalid_updated)
            .expect("invalid updated Main should be written");
        std::fs::write(&previous_path, &previous_content).expect("previous Main should be written");

        let loaded = load_installed_help_popup_main_with_env(
            installation.path(),
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|err| panic!("case `{label}` should fall back to bundled: {err}"));

        assert_eq!(
            loaded.text(),
            "Bundled fallback help",
            "case `{label}` must fall back to bundled, not .prev"
        );
        assert_eq!(
            loaded.provenance(),
            InstalledYamlDataProvenance::Bundled,
            "case `{label}` provenance should be Bundled"
        );
        assert!(
            loaded.diagnostics().iter().any(|diagnostic| {
                diagnostic.role() == Some(InstalledYamlDataRole::Main)
                    && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
                    && diagnostic.path() == Some(canonical_path.as_path())
                    && diagnostic.kind() == expected_kind
            }),
            "case `{label}` expected candidate-attributed {expected_kind:?} diagnostic, got {:?}",
            loaded.diagnostics()
        );
        assert_eq!(
            std::fs::read_to_string(&canonical_path)
                .expect("rejected updated file should remain readable"),
            invalid_updated,
            "case `{label}` must preserve rejected cache file untouched"
        );
        assert_eq!(
            std::fs::read_to_string(&previous_path).expect("previous file should remain readable"),
            previous_content,
            "case `{label}` must preserve .prev untouched"
        );
    }
}

#[test]
fn load_installed_help_popup_main_records_cache_unavailable_and_falls_back_to_bundled() {
    let installation = tempdir().expect("installation root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_help("9.1.0", Some("\"Bundled offline help\"")),
    );

    let loaded = load_installed_help_popup_main_with_env(installation.path(), |_| None)
        .expect("unresolvable cache directory should still succeed from bundled");

    assert_eq!(loaded.text(), "Bundled offline help");
    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Bundled);
    assert!(loaded.diagnostics().iter().any(|diagnostic| {
        diagnostic.role().is_none()
            && diagnostic.candidate().is_none()
            && diagnostic.path().is_none()
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::CacheUnavailable
    }));
}

#[test]
fn load_installed_help_popup_main_returns_no_usable_source_with_accumulated_diagnostics() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical_path = cache.join("CLASSIC Main.yaml");
    std::fs::write(&canonical_path, main_yaml_with_help("9.2.0", Some("\"  \"")))
        .expect("blank updated Main should be written");

    let error = load_installed_help_popup_main_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("blank cache and missing bundled must return NoUsableSource");

    let InstalledHelpPopupMainError::NoUsableSource { ref diagnostics } = error;
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
            && diagnostic.path() == Some(canonical_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
    let bundled_path = bundled_dir(installation.path()).join("CLASSIC Main.yaml");
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Bundled)
            && diagnostic.path() == Some(bundled_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Missing
    }));
    let rendered = error.to_string();
    assert!(rendered.contains("invalid role data"));
    assert!(rendered.contains("missing candidate"));
}

#[test]
fn load_installed_help_popup_main_rejects_empty_installation_root_without_cwd_fallback() {
    let cache_root = tempdir().expect("cache root should be created");
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        main_yaml_with_help("9.2.0", Some("\"Cache help\"")),
    )
    .expect("cache Main should be written");

    let error = load_installed_help_popup_main_with_env(
        Path::new(""),
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("empty installation root must never fall back to CWD or cache");

    let InstalledHelpPopupMainError::NoUsableSource { diagnostics } = error;
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Missing
    }));

    // Also verify the production entry point rejects empty Installation Root without CWD fallback.
    assert!(matches!(
        load_installed_help_popup_main(Path::new("")),
        Err(InstalledHelpPopupMainError::NoUsableSource { .. })
    ));
}

#[test]
fn load_installed_help_popup_main_returns_no_usable_source_when_bundled_lacks_help_text() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(installation.path(), &main_yaml_with_help("9.1.0", None));
    let bundled_path = bundled_dir(installation.path()).join("CLASSIC Main.yaml");

    let error = load_installed_help_popup_main_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("bundled Main omitting help_popup_main must return NoUsableSource");

    let InstalledHelpPopupMainError::NoUsableSource { diagnostics } = error;
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Bundled)
            && diagnostic.path() == Some(bundled_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
}

#[test]
fn scan_and_inspection_loaders_still_accept_valid_main_without_help_popup_main() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let main_without_help = main_yaml_with_help("9.1.0", None);
    write_bundled_install_with_main(installation.path(), &main_without_help);
    write_existing_local_ignore(installation.path());

    let inspected = inspect_installed_yaml_data_with_env(
        InstalledYamlDataInspectionRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("inspection should accept valid Main YAML omitting CLASSIC_Interface.help_popup_main");
    assert_eq!(
        inspected.main().provenance(),
        InstalledYamlDataProvenance::Bundled
    );

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "1.10.163".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("scan load should accept valid Main YAML omitting CLASSIC_Interface.help_popup_main");
    assert!(matches!(outcome, InstalledYamlDataLoadOutcome::Ready(_)));
}

#[test]
fn read_only_prev_fallback_uses_durable_publication_rollback_generation_path() {
    // Structural check: `installed_yaml_data.rs` delegates `.prev` derivation
    // to `classic_durable_publication::rollback_generation_path` rather than
    // spelling `.prev` inline.
    let source = include_str!("installed_yaml_data.rs");
    assert!(
        !source.contains(".prev\""),
        "installed_yaml_data.rs must derive `.prev` via rollback_generation_path, not spell the suffix inline"
    );
    assert!(
        source.contains("rollback_generation_path("),
        "installed_yaml_data.rs must delegate `.prev` path lookup to rollback_generation_path"
    );

    // Behavioral check: load_installed_yaml_data reads the `.prev` path derived
    // by `rollback_generation_path` read-only when the canonical file is absent.
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    write_existing_local_ignore(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let previous = classic_durable_publication::rollback_generation_path(&canonical);
    let previous_main = MAIN_YAML.replace("Bundled autoscan", "Previous fallback autoscan");
    std::fs::write(&previous, &previous_main).expect("previous Main should be written");

    let InstalledYamlDataLoadOutcome::Ready(snapshot) = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "1.10.163".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("valid .prev should be loaded read-only when canonical is absent") else {
        panic!("expected Ready snapshot");
    };

    assert_eq!(
        snapshot.main().provenance(),
        InstalledYamlDataProvenance::Previous
    );
    assert!(!canonical.exists(), "load must never promote .prev");
    assert_eq!(
        std::fs::read_to_string(&previous).expect(".prev must remain on disk"),
        previous_main
    );
}

fn main_yaml_with_version_registry(
    classic_version: &str,
    entry_id: &str,
    game_version: &str,
    xse_acronym: &str,
) -> String {
    format!(
        r#"schema_version: "2.0"
CLASSIC_Info:
  version: "{classic_version}"
  version_date: "2026-07-17"
  default_ignorefile: |
    CLASSIC_Ignore_Fallout4:
      - SelectedMainDefault.dll
CLASSIC_Interface:
  autoscan_text_Fallout4: "Autoscan"
catch_log_records: []
Version_Registry:
  schema_version: "1.0"
  versions:
    - id: {entry_id}
      game: Fallout4
      is_vr: false
      version: "{game_version}"
      display_name: "Fallout 4 ({entry_id})"
      short_name: "CUSTOM"
      docs_name: "Fallout4"
      crashgen_versions:
        - version: "9.8.7"
          name: "CustomCrashgen"
          acronym: "CCG"
      xse:
        acronym: "{xse_acronym}"
        full_name: "Custom Script Extender"
        compatible_version: "0.9.9"
        loader: "f4se_loader.exe"
      compatible_range:
        min: "{game_version}"
        max: "{game_version}"
      priority: 500
  unknown_version_handling:
    strategy: nearest_match
    defaults:
      Fallout4: {entry_id}
    log_level: warning
"#
    )
}

const MINIMAL_GAME_YAML_FOR_REGISTRY_FALLBACK: &str = r#"schema_version: "1.0"
Game_Info:
  Main_Root_Name: "Fallout 4"
Crashlog_Error_Check: []
Crashlog_Stack_Check: []
Mods_FREQ: []
Mods_SOLU: []
"#;

#[test]
fn installed_snapshot_falls_back_to_embedded_version_registry_when_main_omits_it() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    write_existing_local_ignore(installation.path());

    let InstalledYamlDataLoadOutcome::Ready(snapshot) = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("minimal Main omitting Version_Registry should load") else {
        panic!("expected Ready snapshot");
    };

    assert!(Arc::ptr_eq(
        snapshot.version_registry(),
        &classic_version_registry_core::VersionRegistry::embedded_arc(),
    ));
}

#[test]
fn installed_snapshot_owns_updated_and_previous_version_registry_and_threads_into_yaml_data() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let databases = bundled_dir(installation.path());
    std::fs::create_dir_all(&databases).expect("databases dir should be created");
    std::fs::write(
        databases.join("CLASSIC Main.yaml"),
        main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
    )
    .expect("bundled Main should be written");
    std::fs::write(
        databases.join("CLASSIC Fallout4.yaml"),
        MINIMAL_GAME_YAML_FOR_REGISTRY_FALLBACK,
    )
    .expect("minimal game YAML should be written");
    write_existing_local_ignore(installation.path());

    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let previous = classic_durable_publication::rollback_generation_path(&canonical);
    let previous_content =
        main_yaml_with_version_registry("9.1.5", "FO4_PREV", "1.85.2.0", "PF4SE");
    std::fs::write(
        &canonical,
        main_yaml_with_version_registry("9.2.0", "FO4_UPDATED", "1.99.42.0", "UF4SE"),
    )
    .expect("updated Main should be written");
    std::fs::write(&previous, &previous_content).expect("previous Main should be written");

    // Updated wins when present and valid.
    let InstalledYamlDataLoadOutcome::Ready(updated_snapshot) = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "auto".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("updated Main with Version_Registry should load") else {
        panic!("expected Ready snapshot");
    };
    assert_eq!(
        updated_snapshot.main().provenance(),
        InstalledYamlDataProvenance::Updated
    );
    assert!(updated_snapshot.version_registry().get_by_id("FO4_UPDATED").is_some());
    assert!(updated_snapshot.version_registry().get_by_id("FO4_BUNDLED").is_none());
    assert_eq!(updated_snapshot.yaml_data().game_version, "1.99.42");
    assert_eq!(updated_snapshot.yaml_data().xse_acronym, "UF4SE");

    // Removing canonical falls back read-only to Previous without promoting `.prev`.
    std::fs::remove_file(&canonical).expect("canonical should be removed");
    let InstalledYamlDataLoadOutcome::Ready(previous_snapshot) =
        load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "auto".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .expect("previous Main with Version_Registry should load")
    else {
        panic!("expected Ready snapshot");
    };
    assert_eq!(
        previous_snapshot.main().provenance(),
        InstalledYamlDataProvenance::Previous
    );
    assert!(previous_snapshot.version_registry().get_by_id("FO4_PREV").is_some());
    assert_eq!(previous_snapshot.yaml_data().game_version, "1.85.2");
    assert_eq!(previous_snapshot.yaml_data().xse_acronym, "PF4SE");
    assert!(!canonical.exists(), ".prev must never be promoted");
    assert_eq!(
        std::fs::read_to_string(&previous).expect(".prev must remain untouched"),
        previous_content
    );
}

#[test]
fn installed_snapshot_rejects_malformed_updated_version_registry_and_falls_back_to_bundled() {
    let malformed_cases = [
        ("non-mapping Version_Registry", "Version_Registry: 123\n"),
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
      version: "bad"
"#,
        ),
        (
            "malformed compatible_range",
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
            "malformed crashgen_versions",
            r#"Version_Registry:
  versions:
    - id: FO4_BAD_CG
      game: Fallout4
      version: "1.10.163.0"
      crashgen_versions: "not-a-sequence"
"#,
        ),
        (
            "non-mapping unknown_version_handling",
            r#"Version_Registry:
  versions:
    - id: FO4_OK
      game: Fallout4
      version: "1.10.163.0"
  unknown_version_handling: []
"#,
        ),
    ];

    for (label, malformed_section) in malformed_cases {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install_with_main(
            installation.path(),
            &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
        );
        write_existing_local_ignore(installation.path());

        let cache = cache_dir(cache_root.path());
        std::fs::create_dir_all(&cache).expect("cache dir should be created");
        let canonical = cache.join("CLASSIC Main.yaml");
        let previous = classic_durable_publication::rollback_generation_path(&canonical);
        let invalid_updated = format!("{MAIN_YAML}{malformed_section}");
        let previous_content =
            main_yaml_with_version_registry("9.1.5", "FO4_PREV", "1.85.2.0", "PF4SE");
        std::fs::write(&canonical, &invalid_updated).expect("invalid updated should be written");
        std::fs::write(&previous, &previous_content).expect("previous should be written");

        let InstalledYamlDataLoadOutcome::Ready(snapshot) = load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "auto".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|err| panic!("case `{label}` should fall back to bundled: {err}")) else {
            panic!("case `{label}` expected Ready snapshot");
        };

        assert_eq!(
            snapshot.main().provenance(),
            InstalledYamlDataProvenance::Bundled,
            "case `{label}` must fall back to Bundled (skipping .prev)"
        );
        assert!(
            snapshot.version_registry().get_by_id("FO4_BUNDLED").is_some(),
            "case `{label}` must expose bundled Version_Registry"
        );
        assert!(
            snapshot.diagnostics().iter().any(|diagnostic| {
                diagnostic.role() == Some(InstalledYamlDataRole::Main)
                    && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
                    && diagnostic.path() == Some(canonical.as_path())
                    && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
            }),
            "case `{label}` expected InvalidRoleData diagnostic for Updated Main, got {:?}",
            snapshot.diagnostics()
        );
        assert_eq!(
            std::fs::read_to_string(&canonical).expect("rejected cache file must remain readable"),
            invalid_updated,
            "case `{label}` must not mutate rejected updated file"
        );
        assert_eq!(
            std::fs::read_to_string(&previous).expect(".prev must remain readable"),
            previous_content,
            "case `{label}` must not mutate .prev"
        );
    }
}

#[test]
fn local_ignore_recovery_retains_same_selected_version_registry_across_decisions() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_version_registry("9.1.0", "FO4_RECOVERY", "1.77.3.0", "RF4SE"),
    );
    let ignore_path = installation
        .path()
        .join("CLASSIC Data")
        .join("CLASSIC Ignore.yaml");
    std::fs::write(&ignore_path, "not: [valid: yaml").expect("malformed ignore should be written");

    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) =
        load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "auto".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .expect("malformed Local Ignore should yield recovery plan")
    else {
        panic!("expected LocalIgnoreRecoveryRequired");
    };

    let proceed_snapshot = plan.proceed_without_ignore();
    assert!(
        proceed_snapshot
            .version_registry()
            .get_by_id("FO4_RECOVERY")
            .is_some()
    );

    let InstalledYamlDataLoadOutcome::LocalIgnoreRecoveryRequired(plan) =
        load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "auto".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .expect("malformed Local Ignore should still yield recovery plan")
    else {
        panic!("expected LocalIgnoreRecoveryRequired");
    };

    let LocalIgnoreResetOutcome::Reset(reset_result) = plan
        .reset_to_default()
        .expect("reset_to_default should succeed")
    else {
        panic!("expected Reset outcome");
    };
    assert!(
        reset_result
            .snapshot()
            .version_registry()
            .get_by_id("FO4_RECOVERY")
            .is_some()
    );
}

#[test]
fn load_installed_version_registry_selects_updated_candidate() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        main_yaml_with_version_registry("9.2.0", "FO4_UPDATED", "1.99.42.0", "UF4SE"),
    )
    .expect("updated Main should be written");

    let loaded = load_installed_version_registry_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("compatible updated Main with Version_Registry should be selected");

    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Updated);
    assert!(loaded.diagnostics().is_empty());
    assert!(loaded.registry().get_by_id("FO4_UPDATED").is_some());
    assert!(loaded.registry().get_by_id("FO4_BUNDLED").is_none());
    let registry_ptr = Arc::clone(loaded.registry());
    let owned_registry = loaded.into_registry();
    assert!(Arc::ptr_eq(&registry_ptr, &owned_registry));
}

#[test]
fn load_installed_version_registry_reads_previous_without_promoting_when_canonical_absent() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let previous = classic_durable_publication::rollback_generation_path(&canonical);
    let previous_content =
        main_yaml_with_version_registry("9.1.5", "FO4_PREV", "1.85.2.0", "PF4SE");
    std::fs::write(&previous, &previous_content).expect("previous Main should be written");

    let loaded = load_installed_version_registry_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("valid .prev should be selected read-only when canonical is absent");

    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Previous);
    assert!(loaded.registry().get_by_id("FO4_PREV").is_some());
    assert!(!canonical.exists(), ".prev must never be promoted");
    assert_eq!(
        std::fs::read_to_string(&previous).expect(".prev must remain readable"),
        previous_content
    );
}

#[test]
fn load_installed_version_registry_falls_back_to_bundled_when_canonical_absent_and_previous_lacks_registry()
{
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
    );
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    let canonical = cache.join("CLASSIC Main.yaml");
    let previous = classic_durable_publication::rollback_generation_path(&canonical);
    std::fs::write(&previous, MAIN_YAML).expect("previous Main without registry should be written");

    let loaded = load_installed_version_registry_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect("invalid .prev omitting Version_Registry should fall back to Bundled");

    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Bundled);
    assert!(loaded.registry().get_by_id("FO4_BUNDLED").is_some());
    assert!(loaded.diagnostics().iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Previous)
            && diagnostic.path() == Some(previous.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
    assert!(!canonical.exists(), "must not promote or create canonical");
    assert_eq!(
        std::fs::read_to_string(&previous).expect(".prev must remain untouched"),
        MAIN_YAML
    );
}

#[test]
fn load_installed_version_registry_falls_back_to_bundled_skipping_prev_for_incomplete_or_malformed_updated()
{
    let cases = [
        ("missing Version_Registry section", MAIN_YAML.to_string()),
        (
            "invalid release semver in CLASSIC_Info",
            main_yaml_with_version_registry("CLASSIC v9.2.0", "FO4_BAD", "1.99.0.0", "UF4SE"),
        ),
        (
            "duplicate version id",
            format!(
                "{MAIN_YAML}Version_Registry:\n  versions:\n    - id: FO4_DUP\n      game: Fallout4\n      version: \"1.10.163.0\"\n    - id: FO4_DUP\n      game: Fallout4\n      version: \"1.10.984.0\"\n"
            ),
        ),
        (
            "invalid version string",
            format!(
                "{MAIN_YAML}Version_Registry:\n  versions:\n    - id: FO4_BAD\n      game: Fallout4\n      version: \"nope\"\n"
            ),
        ),
        (
            "malformed compatible_range",
            format!(
                "{MAIN_YAML}Version_Registry:\n  versions:\n    - id: FO4_BAD\n      game: Fallout4\n      version: \"1.10.163.0\"\n      compatible_range:\n        min: \"2.0.0.0\"\n        max: \"1.0.0.0\"\n"
            ),
        ),
        (
            "malformed crashgen_versions item",
            format!(
                "{MAIN_YAML}Version_Registry:\n  versions:\n    - id: FO4_BAD\n      game: Fallout4\n      version: \"1.10.163.0\"\n      crashgen_versions:\n        - name: \"NoVersion\"\n"
            ),
        ),
        (
            "non-mapping unknown_version_handling",
            format!(
                "{MAIN_YAML}Version_Registry:\n  versions:\n    - id: FO4_OK\n      game: Fallout4\n      version: \"1.10.163.0\"\n  unknown_version_handling: 42\n"
            ),
        ),
    ];

    for (label, invalid_updated) in cases {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install_with_main(
            installation.path(),
            &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
        );
        let cache = cache_dir(cache_root.path());
        std::fs::create_dir_all(&cache).expect("cache dir should be created");
        let canonical = cache.join("CLASSIC Main.yaml");
        let previous = classic_durable_publication::rollback_generation_path(&canonical);
        let previous_content =
            main_yaml_with_version_registry("9.1.5", "FO4_PREV", "1.85.2.0", "PF4SE");
        std::fs::write(&canonical, &invalid_updated).expect("updated Main should be written");
        std::fs::write(&previous, &previous_content).expect("previous Main should be written");

        let loaded = load_installed_version_registry_with_env(
            installation.path(),
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|err| panic!("case `{label}` should fall back to bundled: {err}"));

        assert_eq!(
            loaded.provenance(),
            InstalledYamlDataProvenance::Bundled,
            "case `{label}` must fall back to Bundled (skipping .prev)"
        );
        assert!(
            loaded.registry().get_by_id("FO4_BUNDLED").is_some(),
            "case `{label}` must return Bundled registry"
        );
        assert!(
            loaded.diagnostics().iter().any(|diagnostic| {
                diagnostic.role() == Some(InstalledYamlDataRole::Main)
                    && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
                    && diagnostic.path() == Some(canonical.as_path())
                    && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
            }),
            "case `{label}` expected InvalidRoleData diagnostic for Updated Main, got {:?}",
            loaded.diagnostics()
        );
        assert_eq!(
            std::fs::read_to_string(&canonical).expect("rejected cache file must remain readable"),
            invalid_updated,
            "case `{label}` must not mutate rejected cache file"
        );
        assert_eq!(
            std::fs::read_to_string(&previous).expect(".prev must remain readable"),
            previous_content,
            "case `{label}` must not mutate .prev"
        );
    }
}

#[test]
fn load_installed_version_registry_records_cache_unavailable_and_falls_back_to_bundled() {
    let installation = tempdir().expect("installation root should be created");
    write_bundled_install_with_main(
        installation.path(),
        &main_yaml_with_version_registry("9.1.0", "FO4_BUNDLED", "1.80.1.0", "BF4SE"),
    );

    let loaded = load_installed_version_registry_with_env(installation.path(), |_| None)
        .expect("unavailable cache should fall back to bundled");

    assert_eq!(loaded.provenance(), InstalledYamlDataProvenance::Bundled);
    assert!(loaded.registry().get_by_id("FO4_BUNDLED").is_some());
    assert!(loaded.diagnostics().iter().any(|diagnostic| {
        diagnostic.role().is_none()
            && diagnostic.candidate().is_none()
            && diagnostic.path().is_none()
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::CacheUnavailable
    }));
}

#[test]
fn load_installed_version_registry_rejects_empty_installation_root_without_cwd_fallback() {
    let cache_root = tempdir().expect("cache root should be created");
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache dir should be created");
    std::fs::write(
        cache.join("CLASSIC Main.yaml"),
        main_yaml_with_version_registry("9.2.0", "FO4_UPDATED", "1.99.42.0", "UF4SE"),
    )
    .expect("cache Main should be written");

    let error = load_installed_version_registry_with_env(
        Path::new(""),
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("empty installation root must never fall back to CWD or cache");

    let InstalledVersionRegistryError::NoUsableSource { diagnostics } = error;
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::Missing
    }));

    assert!(matches!(
        load_installed_version_registry(Path::new("")),
        Err(InstalledVersionRegistryError::NoUsableSource { .. })
    ));
}

#[test]
fn load_installed_version_registry_returns_no_usable_source_when_bundled_omits_version_registry() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    let bundled_path = bundled_dir(installation.path()).join("CLASSIC Main.yaml");

    let error = load_installed_version_registry_with_env(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    )
    .expect_err("bundled Main omitting Version_Registry must return NoUsableSource");

    let rendered = error.to_string();
    assert!(rendered.contains("invalid role data"));
    let InstalledVersionRegistryError::NoUsableSource { diagnostics } = error;
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.role() == Some(InstalledYamlDataRole::Main)
            && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Bundled)
            && diagnostic.path() == Some(bundled_path.as_path())
            && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
    }));
}

#[test]
fn load_installed_version_registry_or_embedded_returns_installed_or_falls_back_fail_soft() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    let bundled_databases = bundled_dir(installation.path());
    std::fs::create_dir_all(&bundled_databases).expect("bundled dir should be created");
    std::fs::write(
        bundled_databases.join("CLASSIC Main.yaml"),
        main_yaml_with_version_registry("9.2.0", "FO4_CUSTOM_BUNDLED", "1.88.1.0", "BF4SE"),
    )
    .expect("bundled Main should be written");

    let installed = load_installed_version_registry_with_env_or_embedded(
        installation.path(),
        isolated_cache_env(cache_root.path()),
    );
    assert!(
        installed.get_by_id("FO4_CUSTOM_BUNDLED").is_some(),
        "usable installed Main YAML should supply its VersionRegistry"
    );

    let missing_root = tempdir().expect("empty installation root should be created");
    let fallback = load_installed_version_registry_with_env_or_embedded(
        missing_root.path(),
        isolated_cache_env(cache_root.path()),
    );
    assert!(
        fallback.get_by_id("FO4_OG").is_some(),
        "missing installed Main YAML must fall back fail-soft to embedded defaults"
    );

    let empty_root_fallback = load_installed_version_registry_or_embedded(Path::new(""));
    assert!(
        empty_root_fallback.get_by_id("FO4_OG").is_some(),
        "empty installation root must fall back fail-soft to embedded defaults"
    );
}

#[test]
fn installed_selection_falls_back_to_bundled_on_drift_cases_and_malformed_settings_rules() {
    let cases = [
        (
            "empty Mods_FREQ criteria.any",
            GAME_YAML.replace(
                "Mods_FREQ: []",
                r#"Mods_FREQ:
  - id: empty-any
    name: Empty Any
    description: Must fall back to bundled
    criteria:
      any: []"#,
            ),
        ),
        (
            "empty Mods_SOLU criteria.all",
            GAME_YAML.replace(
                "Mods_SOLU: []",
                r#"Mods_SOLU:
  - id: empty-all
    name: Empty All
    description: Must fall back to bundled
    criteria:
      all: []"#,
            ),
        ),
        (
            "empty Crashlog_Error_Check main_error_contains_any",
            GAME_YAML.replace(
                "Crashlog_Error_Check: []",
                r#"Crashlog_Error_Check:
  - id: empty-error
    name: Empty Error
    severity: 2
    main_error_contains_any: []"#,
            ),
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
        ),
        (
            "invalid settings_rules placement alongside valid bucket",
            GAME_YAML.replace(
                "Mods_SOLU: []",
                r#"Mods_SOLU: []
Crashgen_Registry:
  "Buffout 4":
    settings_rules:
      preflight:
        - id: bad_placement
          action:
            placement: invalid_placement
            bucket: error_information
            message: "bad placement""#,
            ),
        ),
        (
            "invalid settings_rules target.type alongside valid value_type",
            GAME_YAML.replace(
                "Mods_SOLU: []",
                r#"Mods_SOLU: []
Crashgen_Registry:
  "Buffout 4":
    settings_rules:
      checks:
        - id: bad_type
          target:
            section: Fixes
            key: ActorIsHostileToActor
            type: invalid_type
            value_type: bool
          expect:
            equals: true
          messages:
            fail: "bad type""#,
            ),
        ),
    ];

    for (label, invalid_updated_game) in cases {
        let installation = tempdir().expect("installation root should be created");
        let cache_root = tempdir().expect("cache root should be created");
        write_bundled_install(installation.path());
        write_existing_local_ignore(installation.path());
        let cache = cache_dir(cache_root.path());
        std::fs::create_dir_all(&cache).expect("cache directory should be created");
        let updated_game_path = cache.join("CLASSIC Fallout4.yaml");
        std::fs::write(&updated_game_path, &invalid_updated_game)
            .expect("invalid updated game should be written");

        let inspected = inspect_installed_yaml_data_with_env(
            InstalledYamlDataInspectionRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
            },
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|err| panic!("case `{label}` inspection should fall back: {err}"));
        assert_eq!(
            inspected.game_file().provenance(),
            InstalledYamlDataProvenance::Bundled,
            "case `{label}` inspection must fall back to Bundled"
        );
        assert!(
            inspected.diagnostics().iter().any(|diagnostic| {
                diagnostic.role() == Some(InstalledYamlDataRole::Game)
                    && diagnostic.candidate() == Some(InstalledYamlDataProvenance::Updated)
                    && diagnostic.path() == Some(updated_game_path.as_path())
                    && diagnostic.kind() == InstalledYamlDataDiagnosticKind::InvalidRoleData
            }),
            "case `{label}` inspection must report InvalidRoleData for Updated game candidate, got {:?}",
            inspected.diagnostics()
        );

        let outcome = load_installed_yaml_data_with_env(
            InstalledYamlDataLoadRequest {
                installation_root: installation.path().to_path_buf(),
                game: GameId::Fallout4,
                selected_game_version: "Original".to_string(),
            },
            isolated_cache_env(cache_root.path()),
        )
        .unwrap_or_else(|err| panic!("case `{label}` load should fall back: {err}"));
        let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
            panic!("case `{label}` expected Ready snapshot from bundled fallback");
        };
        assert_eq!(
            snapshot.game_file().provenance(),
            InstalledYamlDataProvenance::Bundled,
            "case `{label}` load must fall back to Bundled"
        );
    }
}

#[test]
fn installed_loading_trims_mods_core_exclude_when_plugin_any_and_deduplicates_mods_conf() {
    let installation = tempdir().expect("installation root should be created");
    let cache_root = tempdir().expect("cache root should be created");
    write_bundled_install(installation.path());
    write_existing_local_ignore(installation.path());
    let cache = cache_dir(cache_root.path());
    std::fs::create_dir_all(&cache).expect("cache directory should be created");
    let updated_game = GAME_YAML.replace(
        "Mods_FREQ: []",
        r#"Mods_CONF:
  - mod_a: Alpha.esp
    mod_b: Beta.esp
    name_a: Alpha
    name_b: Beta
    description: First definition
  - mod_a: beta.esp
    mod_b: ALPHA.ESP
    name_a: Beta
    name_b: Alpha
    description: Duplicate reversed definition
Mods_CORE:
  - detect: CoreMod.esp
    name: Core Mod
    description: Core description
    exclude_when:
      plugin_any:
        - "  SomeWorldspace.esm  "
Mods_FREQ: []"#,
    );
    std::fs::write(cache.join("CLASSIC Fallout4.yaml"), updated_game)
        .expect("updated game should be written");

    let outcome = load_installed_yaml_data_with_env(
        InstalledYamlDataLoadRequest {
            installation_root: installation.path().to_path_buf(),
            game: GameId::Fallout4,
            selected_game_version: "Original".to_string(),
        },
        isolated_cache_env(cache_root.path()),
    )
    .expect("updated game with padded plugin_any and duplicate Mods_CONF should load");
    let InstalledYamlDataLoadOutcome::Ready(snapshot) = outcome else {
        panic!("expected Ready snapshot");
    };
    assert_eq!(
        snapshot.game_file().provenance(),
        InstalledYamlDataProvenance::Updated
    );
    assert_eq!(snapshot.yaml_data().game_mods_conf.len(), 1);
    assert_eq!(
        snapshot.yaml_data().game_mods_core[0].exclude_when,
        Some(crate::CoreModExclude::PluginAny(vec![
            "SomeWorldspace.esm".to_string()
        ]))
    );
}

#[test]
fn inspected_yaml_data_file_new_round_trips_through_getters() {
    const fn construct(
        role: InstalledYamlDataRole,
        provenance: InstalledYamlDataProvenance,
        schema_version: SchemaVersion,
        identity: YamlDataContentIdentity,
    ) -> InspectedYamlDataFile {
        InspectedYamlDataFile::new(role, provenance, schema_version, identity)
    }

    let main_identity = YamlDataContentIdentity::from_bytes(b"main yaml bytes");
    let main_file = construct(
        InstalledYamlDataRole::Main,
        InstalledYamlDataProvenance::Bundled,
        SchemaVersion::new(2, 0),
        main_identity.clone(),
    );
    assert_eq!(main_file.role(), InstalledYamlDataRole::Main);
    assert_eq!(main_file.provenance(), InstalledYamlDataProvenance::Bundled);
    assert_eq!(main_file.schema_version(), SchemaVersion::new(2, 0));
    assert_eq!(main_file.identity(), &main_identity);

    let game_identity = YamlDataContentIdentity::from_bytes(b"game yaml bytes");
    let game_file = InspectedYamlDataFile::new(
        InstalledYamlDataRole::Game,
        InstalledYamlDataProvenance::Updated,
        SchemaVersion::new(1, 0),
        game_identity.clone(),
    );
    assert_eq!(game_file.role(), InstalledYamlDataRole::Game);
    assert_eq!(game_file.provenance(), InstalledYamlDataProvenance::Updated);
    assert_eq!(game_file.schema_version(), SchemaVersion::new(1, 0));
    assert_eq!(game_file.identity(), &game_identity);
}

#[test]
fn installed_yaml_data_diagnostic_new_round_trips_through_getters() {
    let path = PathBuf::from("C:/CLASSIC/CLASSIC Data/databases/CLASSIC Fallout4.yaml");
    let with_context = InstalledYamlDataDiagnostic::new(
        Some(InstalledYamlDataRole::Game),
        Some(InstalledYamlDataProvenance::Updated),
        Some(path.clone()),
        InstalledYamlDataDiagnosticKind::IncompatibleSchema,
        "schema 10.0 is newer than this client understands",
    );
    assert_eq!(with_context.role(), Some(InstalledYamlDataRole::Game));
    assert_eq!(
        with_context.candidate(),
        Some(InstalledYamlDataProvenance::Updated)
    );
    assert_eq!(with_context.path(), Some(path.as_path()));
    assert_eq!(
        with_context.kind(),
        InstalledYamlDataDiagnosticKind::IncompatibleSchema
    );
    assert_eq!(
        with_context.message(),
        "schema 10.0 is newer than this client understands"
    );

    let without_context = InstalledYamlDataDiagnostic::new(
        None,
        None,
        None,
        InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated,
        String::from("Local Ignore was generated from Main defaults"),
    );
    assert_eq!(without_context.role(), None);
    assert_eq!(without_context.candidate(), None);
    assert_eq!(without_context.path(), None);
    assert_eq!(
        without_context.kind(),
        InstalledYamlDataDiagnosticKind::LocalIgnoreGenerated
    );
    assert_eq!(
        without_context.message(),
        "Local Ignore was generated from Main defaults"
    );
}
