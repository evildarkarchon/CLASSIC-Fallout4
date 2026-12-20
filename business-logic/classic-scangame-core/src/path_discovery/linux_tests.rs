use super::*;

#[test]
fn test_parse_vdf_content() {
    let vdf_content = r#"
"libraryfolders"
{
    "0"
    {
        "path"    "/home/user/.local/share/Steam"
        "label"   ""
        "apps"
        {
            "377160"    "12345"
            "489830"    "67890"
        }
    }
    "1"
    {
        "path"    "/mnt/games/SteamLibrary"
        "label"   "Games"
        "apps"
        {
            "22380"     "111111"
        }
    }
}
"#;

    assert_eq!(
        parse_vdf_content(vdf_content, 377160).unwrap(),
        PathBuf::from("/home/user/.local/share/Steam")
    );
    assert_eq!(
        parse_vdf_content(vdf_content, 489830).unwrap(),
        PathBuf::from("/home/user/.local/share/Steam")
    );
    assert_eq!(
        parse_vdf_content(vdf_content, 22380).unwrap(),
        PathBuf::from("/mnt/games/SteamLibrary")
    );
    assert!(matches!(
        parse_vdf_content(vdf_content, 999999),
        Err(DocsPathError::GameNotInSteamLibrary(999999))
    ));
}

#[test]
fn test_extract_vdf_value() {
    assert_eq!(
        extract_vdf_value(r#""path"    "/home/user/Steam""#),
        Some("/home/user/Steam".to_string())
    );
    assert_eq!(
        extract_vdf_value(r#""label"   "Games Drive""#),
        Some("Games Drive".to_string())
    );
    assert_eq!(
        extract_vdf_value(r#""377160"    "12345""#),
        Some("12345".to_string())
    );
    assert_eq!(extract_vdf_value("invalid"), None);
}

#[test]
fn test_construct_proton_docs_path() {
    let library = PathBuf::from("/home/user/.local/share/Steam");
    let docs_path = construct_proton_docs_path(&library, 377160, "My Games/Fallout4");

    assert_eq!(
        docs_path,
        PathBuf::from(
            "/home/user/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/users/steamuser/My Documents/My Games/Fallout4"
        )
    );
}

#[test]
fn test_get_home_directory() {
    let home = get_home_directory().expect("home directory should resolve");
    assert!(home.is_absolute());
}
