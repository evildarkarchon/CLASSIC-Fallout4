use super::*;

#[test]
fn validate_https_url_accepts_https_and_rejects_other_schemes() {
    assert_eq!(
        validate_https_url("https://github.com/evildarkarchon/CLASSIC-Fallout4"),
        Ok("https://github.com/evildarkarchon/CLASSIC-Fallout4".to_string())
    );
    assert_eq!(
        validate_https_url("  HTTPS://rsms.me/inter/  "),
        Ok("https://rsms.me/inter/".to_string())
    );

    for bad in [
        "",
        "https://",
        "http://example.com",
        "file:///C:/Windows/System32/cmd.exe",
        "javascript:alert(1)",
        "ms-msdt:foo",
    ] {
        assert!(
            validate_https_url(bad).is_err(),
            "expected `{bad}` to be rejected"
        );
    }
}

#[test]
fn open_and_reveal_missing_paths_without_existing_parent_return_error() {
    let nonexistent = Path::new(r"Z:\__classic_nonexistent_dir__\__missing__\report.md");
    assert!(open_path_blocking(nonexistent).is_err());
    assert!(reveal_path_blocking(nonexistent).is_err());
}

#[test]
fn picker_request_builders_and_result_extractors_preserve_mode_and_filters() {
    let folder = PickerRequest::folder("Select Folder", None);
    assert_eq!(folder.kind, PickerKind::Folder);
    assert!(folder.filters.is_empty());

    let single = PickerRequest::single_file(
        "Select Game Executable",
        None,
        "Executables (*.exe)",
        &["exe"],
    );
    assert_eq!(single.kind, PickerKind::SingleFile);
    assert_eq!(single.filters.len(), 2);
    assert_eq!(single.filters[0].extensions, &["exe"]);
    assert_eq!(single.filters[1], FileFilter::ALL_FILES);

    let multi = PickerRequest::multiple_files(
        "Select Additional FormID Databases",
        None,
        "Database Files (*.db, *.sqlite)",
        &["db", "sqlite"],
    );
    assert_eq!(multi.kind, PickerKind::MultipleFiles);
    assert_eq!(multi.filters.len(), 2);
    assert_eq!(multi.filters[0].extensions, &["db", "sqlite"]);

    let path = PathBuf::from("C:/Games/Fallout4/Fallout4.exe");
    assert_eq!(
        PickerResult::Single(Some(path.clone())).into_single(),
        Some(path.clone())
    );
    assert_eq!(
        PickerResult::Single(None).into_multiple(),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        PickerResult::Multiple(vec![path.clone()]).into_multiple(),
        vec![path]
    );
}
