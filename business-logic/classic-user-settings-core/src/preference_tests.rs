//! Unit tests for cross-platform absolute User Settings path validation.

use super::*;

#[test]
fn is_absolute_user_path_accepts_unix_proton_windows_drive_and_unc_paths() {
    for accepted in [
        "/",
        "/home/deck/.local/share/Steam/steamapps/compatdata/377160/pfx/drive_c/Unsolved",
        "/tmp/unsolved",
        "C:/CLASSIC/Unsolved",
        "c:/classic/unsolved",
        r"D:\CLASSIC\Unsolved",
        r"\\server\share\Unsolved",
        "//server/share/Unsolved",
    ] {
        assert!(
            is_absolute_user_path(accepted),
            "expected {accepted:?} to be accepted as an absolute user path"
        );
    }
}

#[test]
fn is_absolute_user_path_rejects_empty_relative_and_drive_relative_paths() {
    for rejected in [
        "",
        "relative/path",
        "./relative/path",
        "../relative/path",
        r"relative\path",
        "C:relative/path",
        r"\single-backslash-rooted",
    ] {
        assert!(
            !is_absolute_user_path(rejected),
            "expected {rejected:?} to be rejected as a non-absolute user path"
        );
    }
}
