use std::path::PathBuf;

use classic_scan_presentation::{DisplayLine, DisplaySegment, DisplaySeverity};

use super::*;

#[test]
fn flatten_preserves_segment_order_counts_and_paths() {
    let line = DisplayLine {
        severity: DisplaySeverity::Warning,
        segments: vec![
            DisplaySegment::Text("Processed"),
            DisplaySegment::Count {
                value: 1,
                noun: "crash log",
            },
            DisplaySegment::Text("at"),
            DisplaySegment::Path(PathBuf::from(r"C:\Logs\crash-1.log")),
        ],
    };

    assert_eq!(
        flatten_line(&line, true),
        r"Processed 1 crash log at C:\Logs\crash-1.log"
    );
    assert_eq!(
        flatten_line(&line, false),
        "Processed 1 crash log at crash-1.log"
    );
}

#[test]
fn format_event_status_and_headline_sentence_case_first_character() {
    let lines = vec![
        DisplayLine {
            severity: DisplaySeverity::Info,
            segments: vec![
                DisplaySegment::Label("completed"),
                DisplaySegment::Text("run"),
            ],
        },
        DisplayLine {
            severity: DisplaySeverity::Info,
            segments: vec![DisplaySegment::Text("extra detail")],
        },
    ];

    assert_eq!(format_headline(&lines), "Completed run");
    assert_eq!(format_event_status(&lines), "Completed run - extra detail");
    assert_eq!(format_lines_plain(&lines), "completed run\nextra detail");
}
