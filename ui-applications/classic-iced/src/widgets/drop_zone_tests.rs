use std::path::Path;

use super::*;

#[test]
fn mode_label_and_chip_name_format_standard_and_targeted_items() {
    assert_eq!(format_queue_mode_label(0), "Mode: Standard");
    assert_eq!(format_queue_mode_label(3), "Mode: Targeted (3)");

    assert_eq!(
        chip_display_name(Path::new(r"C:\CrashLogs\crash-2026-01-01.log")),
        "crash-2026-01-01.log"
    );
    assert_eq!(chip_display_name(Path::new(r"C:\")), r"C:\");
}
