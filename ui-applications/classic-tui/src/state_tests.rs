use std::path::PathBuf;

use super::{InstallationRootNotFound, format_installation_root_not_found};

// Which folder is the Installation Root is decided by `classic_config_core::locate_installation_root`
// and its not-found wording is owned by `classic_config_core::InstallationRootNotFound`.

#[test]
fn missing_installation_root_message_names_classic_data_and_both_search_starts() {
    let not_found = InstallationRootNotFound {
        executable_dir: Some(PathBuf::from("C:/Tools/CLASSIC/bin")),
        working_dir: Some(PathBuf::from("C:/Users/player")),
    };

    assert_eq!(
        format_installation_root_not_found(&not_found),
        "CLASSIC Data not found. Run classic-tui from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: C:/Tools/CLASSIC/bin\n  Working directory: C:/Users/player"
    );
}

#[test]
fn missing_installation_root_message_reports_unavailable_search_starts() {
    let not_found = InstallationRootNotFound {
        executable_dir: None,
        working_dir: None,
    };

    assert_eq!(
        format_installation_root_not_found(&not_found),
        "CLASSIC Data not found. Run classic-tui from the CLASSIC installation folder, or place it next to the CLASSIC Data folder.\n  Executable folder: (unavailable)\n  Working directory: (unavailable)"
    );
}
