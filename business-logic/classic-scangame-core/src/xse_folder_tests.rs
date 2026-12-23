use super::*;
use std::path::PathBuf;

/// Writes `CLASSIC {game} Local.yaml` under `<installation_root>/CLASSIC Data`.
fn write_local(installation_root: &Path, game: &str, contents: &str) {
    let data = installation_root.join("CLASSIC Data");
    std::fs::create_dir_all(&data).expect("create CLASSIC Data");
    std::fs::write(data.join(format!("CLASSIC {game} Local.yaml")), contents)
        .expect("write Local.yaml");
}

/// Writes `CLASSIC Main.yaml` under `<installation_root>/CLASSIC Data/databases`.
fn write_bundled_main(installation_root: &Path, contents: &str) {
    let databases = installation_root.join("CLASSIC Data").join("databases");
    std::fs::create_dir_all(&databases).expect("create databases dir");
    std::fs::write(databases.join("CLASSIC Main.yaml"), contents).expect("write CLASSIC Main.yaml");
}

fn custom_main_yaml_with_xse_acronym(acronym: &str) -> String {
    format!(
        r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.2.0"
  version_date: "2026-07-17"
CLASSIC_Interface:
  autoscan_text_Fallout4: "Custom autoscan"
catch_log_records: []
Version_Registry:
  schema_version: "1.0"
  versions:
    - id: "FO4_OG"
      game: "Fallout4"
      is_vr: false
      version: "1.10.163.0"
      display_name: "Fallout 4 Custom"
      short_name: "OG"
      description: "Custom test entry"
      docs_name: "Fallout4"
      steam_id: 377160
      exe_hash: null
      xse:
        acronym: "{acronym}"
        full_name: "Custom Script Extender"
        compatible_version: "0.9.9"
        loader: "custom_loader.exe"
        file_count: 1
      priority: 100
      deprecated: false
  unknown_version_handling:
    strategy: "nearest_match"
    defaults:
      Fallout4: "FO4_OG"
    log_level: "warning"
"#
    )
}

#[test]
fn resolve_xse_folder_prefers_explicit_local_yaml_xse_folder() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(
        temp.path(),
        "Fallout4",
        r#"
Game_Info:
  Docs_Folder_XSE: C:\Users\Test\Documents\My Games\Fallout4\CustomXSE
  Root_Folder_Docs: C:\Users\Test\Documents\My Games\Fallout4
"#,
    );

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "auto",
        None,
        VersionRegistry::embedded(),
    )
    .expect("expected explicit XSE Folder");

    assert_eq!(
        folder,
        PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4\CustomXSE")
    );
}

#[test]
fn resolve_xse_folder_trims_the_explicit_xse_folder() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(
        temp.path(),
        "Fallout4",
        "Game_Info:\n  Docs_Folder_XSE: \"  D:/Custom/XSE  \"\n  Root_Folder_Docs: C:/Docs/Fallout4\n",
    );

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "auto",
        None,
        VersionRegistry::embedded(),
    );

    assert_eq!(folder, Some(PathBuf::from("D:/Custom/XSE")));
}

#[test]
fn resolve_xse_folder_derives_local_docs_root_from_registry_xse_acronym() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(
        temp.path(),
        "Fallout4",
        r#"
Game_Info:
  Root_Folder_Docs: C:\Users\Test\Documents\My Games\Fallout4VR
"#,
    );

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "VR",
        None,
        VersionRegistry::embedded(),
    )
    .expect("expected derived XSE Folder");

    // F4SEVR writes crash logs under F4SE.
    assert_eq!(
        folder,
        PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR\F4SE")
    );
}

#[test]
fn resolve_xse_folder_treats_blank_local_values_as_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(
        temp.path(),
        "Fallout4",
        r#"
Game_Info:
  Docs_Folder_XSE: "   "
  Root_Folder_Docs: "   "
"#,
    );

    let configured_docs_root = PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4");
    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(configured_docs_root.as_path()),
        VersionRegistry::embedded(),
    )
    .expect("expected configured docs root fallback");

    assert_eq!(
        folder,
        PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4\F4SE")
    );
}

#[test]
fn resolve_xse_folder_uses_configured_docs_root_when_local_yaml_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let configured_docs_root = PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "VR",
        Some(configured_docs_root.as_path()),
        VersionRegistry::embedded(),
    )
    .expect("expected configured docs root fallback");

    assert_eq!(
        folder,
        PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR\F4SE")
    );
}

#[test]
fn resolve_xse_folder_ignores_malformed_local_yaml() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(temp.path(), "Fallout4", "[invalid: yaml");
    let configured_docs_root = PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(configured_docs_root.as_path()),
        VersionRegistry::embedded(),
    );

    assert_eq!(
        folder,
        Some(PathBuf::from(
            r"C:\Users\Test\Documents\My Games\Fallout4\F4SE"
        ))
    );
}

#[test]
fn resolve_xse_folder_treats_fallout4vr_auto_as_vr() {
    let temp = tempfile::tempdir().expect("tempdir");
    let configured_docs_root = PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4VR",
        "auto",
        Some(configured_docs_root.as_path()),
        VersionRegistry::embedded(),
    )
    .expect("expected Fallout4VR auto fallback");

    assert_eq!(
        folder,
        PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR\F4SE")
    );
}

#[test]
fn resolve_xse_folder_reads_only_the_named_games_local_yaml() {
    // Fallout 4 VR keeps its own `CLASSIC Fallout4VR Local.yaml`; the flat
    // Fallout 4 document must not leak into a VR resolution.
    let temp = tempfile::tempdir().expect("tempdir");
    write_local(
        temp.path(),
        "Fallout4",
        "Game_Info:\n  Docs_Folder_XSE: D:/Flat/XSE\n",
    );
    let configured_docs_root = PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4VR");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4VR",
        "auto",
        Some(configured_docs_root.as_path()),
        VersionRegistry::embedded(),
    );

    assert_eq!(
        folder,
        Some(PathBuf::from(
            r"C:\Users\Test\Documents\My Games\Fallout4VR\F4SE"
        ))
    );
}

#[test]
fn resolve_xse_folder_returns_none_for_unknown_games_without_local_facts() {
    let temp = tempfile::tempdir().expect("tempdir");

    assert_eq!(
        resolve_xse_folder_for_scan_with_registry(
            temp.path(),
            "Unknown",
            "auto",
            None,
            VersionRegistry::embedded(),
        ),
        None
    );
}

/// Creates `<root>/<relative>` as an empty file, creating its parent folders.
fn touch(root: &Path, relative: &str) -> PathBuf {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("log has a parent")).expect("create folder");
    std::fs::write(&path, b"").expect("write log");
    path
}

#[test]
fn resolve_xse_log_uses_the_recorded_game_local_xse_folder() {
    let temp = tempfile::tempdir().expect("tempdir");
    let explicit = temp.path().join("explicit");
    let log = touch(&explicit, "f4se.log");
    touch(temp.path(), "configured/F4SE/f4se.log");
    write_local(
        temp.path(),
        "Fallout4",
        &format!("Game_Info:\n  Docs_Folder_XSE: '{}'\n", explicit.display()),
    );
    let configured = temp.path().join("configured");

    let located = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&configured),
        VersionRegistry::embedded(),
    )
    .expect("probe succeeds");

    assert_eq!(located, Some(log));
}

#[test]
fn resolve_xse_log_reads_fallout4_vr_from_its_own_local_yaml_and_log() {
    let temp = tempfile::tempdir().expect("tempdir");
    let vr_docs = temp.path().join("vr-docs");
    touch(&vr_docs, "F4SE/f4se.log");
    let vr_log = touch(&vr_docs, "F4SE/f4sevr.log");
    write_local(
        temp.path(),
        "Fallout4VR",
        &format!("Game_Info:\n  Root_Folder_Docs: '{}'\n", vr_docs.display()),
    );

    let located = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4VR",
        "auto",
        None,
        VersionRegistry::embedded(),
    )
    .expect("probe succeeds");

    assert_eq!(located, Some(vr_log));
}

#[test]
fn resolve_xse_log_returns_nothing_when_the_log_is_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let configured = temp.path().join("configured");
    std::fs::create_dir_all(configured.join("F4SE")).expect("create XSE folder");

    let located = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&configured),
        VersionRegistry::embedded(),
    )
    .expect("absence is not a failure");

    assert_eq!(located, None);
}

#[test]
fn resolve_xse_log_reports_an_uninspectable_recorded_folder_as_a_typed_error() {
    let temp = tempfile::tempdir().expect("tempdir");
    // The YAML `\0` escape records a folder no platform can inspect.
    write_local(
        temp.path(),
        "Fallout4",
        "Game_Info:\n  Docs_Folder_XSE: \"bad\\0xse\"\n",
    );

    let error = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        None,
        VersionRegistry::embedded(),
    )
    .expect_err("an uninspectable log is an operational failure");

    assert!(matches!(error, XseLogError::Inspect { .. }), "{error}");
}

#[test]
fn resolve_xse_with_registry_ignores_disk_main_yaml_and_honors_caller_registry() {
    let temp = tempfile::tempdir().expect("tempdir");
    // Place a different custom Main YAML on disk to prove explicit-registry lookup
    // never reloads Installed YAML Data behind the caller's back.
    write_bundled_main(temp.path(), &custom_main_yaml_with_xse_acronym("F4SE_DISK"));
    let docs = temp.path().join("docs");
    touch(&docs, "F4SE_DISK/f4se_disk.log");
    let expected_log = touch(&docs, "F4SE_PRELOADED/f4se_preloaded.log");

    let parsed = classic_shared_core::yaml::YamlOperations::new()
        .parse_yaml(&custom_main_yaml_with_xse_acronym("F4SE_PRELOADED"))
        .expect("valid custom yaml");
    let preloaded = VersionRegistry::from_parsed_yaml(&parsed)
        .expect("valid registry")
        .expect("registry present");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&docs),
        &preloaded,
    );
    assert_eq!(folder, Some(docs.join("F4SE_PRELOADED")));

    let located = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&docs),
        &preloaded,
    )
    .expect("probe succeeds");
    assert_eq!(located, Some(expected_log));
}

#[test]
fn resolve_xse_with_registry_stays_unaffected_by_malformed_main_yaml_on_disk() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_bundled_main(
        temp.path(),
        r#"schema_version: "2.0"
CLASSIC_Info:
  version: "9.2.0"
Version_Registry:
  versions: []
"#,
    );
    let docs = temp.path().join("docs");
    let embedded_log = touch(&docs, "F4SE/f4se.log");

    let folder = resolve_xse_folder_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&docs),
        VersionRegistry::embedded(),
    );
    assert_eq!(folder, Some(docs.join("F4SE")));

    let located = resolve_xse_log_for_scan_with_registry(
        temp.path(),
        "Fallout4",
        "Original",
        Some(&docs),
        VersionRegistry::embedded(),
    )
    .expect("probe succeeds");
    assert_eq!(located, Some(embedded_log));
}

#[test]
fn docs_relative_path_uses_proton_safe_separator() {
    assert_eq!(docs_relative_path("Fallout4"), "My Games/Fallout4");
    assert_eq!(docs_relative_path("Fallout4VR"), "My Games/Fallout4VR");
}

#[test]
fn resolve_xse_log_never_borrows_other_editions_log_or_treats_directory_as_log() {
    let root = tempfile::tempdir().expect("tempdir");
    touch(root.path(), "vr-only/F4SE/f4sevr.log");
    std::fs::create_dir_all(root.path().join("dir-log/F4SE/f4se.log")).expect("create dir");

    assert_eq!(
        resolve_xse_log_from_facts(
            &GameLocalFacts::default(),
            "Fallout4",
            "Original",
            Some(&root.path().join("vr-only")),
            VersionRegistry::embedded(),
        )
        .expect("probe succeeds"),
        None
    );

    assert_eq!(
        resolve_xse_log_from_facts(
            &GameLocalFacts::default(),
            "Fallout4",
            "Original",
            Some(&root.path().join("dir-log")),
            VersionRegistry::embedded(),
        )
        .expect("probe succeeds"),
        None
    );
}

#[test]
fn resolve_xse_folder_and_log_preserve_strict_precedence_and_unknown_game_handling() {
    let root = tempfile::tempdir().expect("tempdir");
    touch(root.path(), "recorded/F4SE/f4se.log");
    touch(root.path(), "configured/F4SE/f4se.log");
    let explicit_dir = root.path().join("explicit");
    std::fs::create_dir_all(&explicit_dir).expect("create explicit dir");

    // Explicit folder has no log -> never falls through to lower-precedence folders.
    let facts = GameLocalFacts {
        docs_folder_xse: Some(explicit_dir.clone()),
        root_folder_docs: Some(root.path().join("recorded")),
        root_folder_game: None,
    };
    let configured = root.path().join("configured");
    assert_eq!(
        resolve_xse_log_from_facts(
            &facts,
            "Fallout4",
            "Original",
            Some(&configured),
            VersionRegistry::embedded(),
        )
        .expect("probe succeeds"),
        None
    );

    // Explicit folder still resolves for unknown games, but log resolution returns None without metadata.
    touch(&explicit_dir, "f4se.log");
    assert_eq!(
        resolve_xse_folder_from_facts(&facts, "Unknown", "auto", None, VersionRegistry::embedded(),),
        Some(explicit_dir)
    );
    assert_eq!(
        resolve_xse_log_from_facts(&facts, "Unknown", "auto", None, VersionRegistry::embedded(),)
            .expect("probe succeeds"),
        None
    );
}
