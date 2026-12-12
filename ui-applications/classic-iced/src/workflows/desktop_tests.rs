use super::*;

#[test]
fn validate_https_url_accepts_https_and_rejects_other_schemes() {
    assert_eq!(
        validate_https_url("https://github.com/evildarkarchon/CLASSIC-Fallout4"),
        Ok("https://github.com/evildarkarchon/CLASSIC-Fallout4")
    );
    assert_eq!(
        validate_https_url("  HTTPS://rsms.me/inter/  "),
        Ok("HTTPS://rsms.me/inter/")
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
