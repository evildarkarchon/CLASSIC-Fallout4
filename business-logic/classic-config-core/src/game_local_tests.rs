use super::{GameLocalFacts, game_local_yaml_path, read_game_local_facts};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn write_game_local(game: &str, contents: &str) -> tempfile::TempDir {
    let temp_dir = tempdir().unwrap();
    let data = temp_dir.path().join("CLASSIC Data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(format!("CLASSIC {game} Local.yaml")), contents).unwrap();
    temp_dir
}

#[test]
fn game_local_yaml_path_names_the_per_game_document_in_the_data_dir() {
    assert_eq!(
        game_local_yaml_path(Path::new("CLASSIC Data"), "Fallout4"),
        PathBuf::from("CLASSIC Data/CLASSIC Fallout4 Local.yaml")
    );
    // Unlike the shared game database, Fallout 4 VR keeps its own Local file.
    assert_eq!(
        game_local_yaml_path(Path::new("CLASSIC Data"), "Fallout4VR"),
        PathBuf::from("CLASSIC Data/CLASSIC Fallout4VR Local.yaml")
    );
}

#[test]
fn read_game_local_facts_reports_recorded_folders() {
    let temp_dir = write_game_local(
        "Fallout4",
        r#"
Game_Info:
  Root_Folder_Game: C:\Games\Fallout4
  Root_Folder_Docs: C:\Users\Test\Documents\My Games\Fallout4
  Docs_Folder_XSE: C:\Users\Test\Documents\My Games\Fallout4\CustomXSE
"#,
    );

    let facts = read_game_local_facts(&temp_dir.path().join("CLASSIC Data"), "Fallout4");

    assert_eq!(
        facts,
        GameLocalFacts {
            root_folder_game: Some(PathBuf::from(r"C:\Games\Fallout4")),
            root_folder_docs: Some(PathBuf::from(r"C:\Users\Test\Documents\My Games\Fallout4")),
            docs_folder_xse: Some(PathBuf::from(
                r"C:\Users\Test\Documents\My Games\Fallout4\CustomXSE"
            )),
        }
    );
}

#[test]
fn read_game_local_facts_trims_values_and_treats_blank_as_absent() {
    let temp_dir = write_game_local(
        "Fallout4",
        "Game_Info:\n  Root_Folder_Game: \"  C:/Games/Fallout4  \"\n  Root_Folder_Docs: \"   \"\n  Docs_Folder_XSE: \"\"\n",
    );

    let facts = read_game_local_facts(&temp_dir.path().join("CLASSIC Data"), "Fallout4");

    assert_eq!(
        facts,
        GameLocalFacts {
            root_folder_game: Some(PathBuf::from("C:/Games/Fallout4")),
            root_folder_docs: None,
            docs_folder_xse: None,
        }
    );
}

#[test]
fn read_game_local_facts_ignores_non_string_values() {
    let temp_dir = write_game_local(
        "Fallout4",
        "Game_Info:\n  Root_Folder_Game: 42\n  Root_Folder_Docs: [a, b]\n  Docs_Folder_XSE: true\n",
    );

    let facts = read_game_local_facts(&temp_dir.path().join("CLASSIC Data"), "Fallout4");

    assert_eq!(facts, GameLocalFacts::default());
}

#[test]
fn read_game_local_facts_is_fail_soft_for_missing_or_malformed_documents() {
    let missing = tempdir().unwrap();
    assert_eq!(
        read_game_local_facts(&missing.path().join("CLASSIC Data"), "Fallout4"),
        GameLocalFacts::default()
    );

    let malformed = write_game_local("Fallout4", "Game_Info: [unclosed\n");
    assert_eq!(
        read_game_local_facts(&malformed.path().join("CLASSIC Data"), "Fallout4"),
        GameLocalFacts::default()
    );
}

#[test]
fn read_game_local_facts_reads_only_the_named_game() {
    let temp_dir = write_game_local(
        "Fallout4",
        "Game_Info:\n  Root_Folder_Docs: C:/Docs/Fallout4\n",
    );

    let facts = read_game_local_facts(&temp_dir.path().join("CLASSIC Data"), "Fallout4VR");

    assert_eq!(facts, GameLocalFacts::default());
}

#[test]
fn read_game_local_facts_observes_same_tick_in_place_overwrite_immediately() {
    let temp_dir = write_game_local(
        "Fallout4",
        "Game_Info:\n  Docs_Folder_XSE: C:/Docs/Fallout4/OldXSE\n",
    );
    let data_dir = temp_dir.path().join("CLASSIC Data");
    let local_path = game_local_yaml_path(&data_dir, "Fallout4");

    let initial = read_game_local_facts(&data_dir, "Fallout4");
    assert_eq!(
        initial.docs_folder_xse,
        Some(PathBuf::from("C:/Docs/Fallout4/OldXSE"))
    );

    // Overwrite the file in place on the same tick without any cache invalidation.
    // Explicitly preserve the original mtime as well so the test reliably proves
    // direct reads even on high-resolution filesystems where sequential writes
    // might otherwise advance the timestamp.
    let original_mtime = std::fs::metadata(&local_path).unwrap().modified().unwrap();
    let updated_file = std::fs::File::create(&local_path).unwrap();
    std::io::Write::write_all(
        &mut &updated_file,
        b"Game_Info:\n  Docs_Folder_XSE: C:/Docs/Fallout4/NewXSE\n",
    )
    .unwrap();
    updated_file.set_modified(original_mtime).unwrap();
    drop(updated_file);

    let reread = read_game_local_facts(&data_dir, "Fallout4");
    assert_eq!(
        reread.docs_folder_xse,
        Some(PathBuf::from("C:/Docs/Fallout4/NewXSE"))
    );
}
