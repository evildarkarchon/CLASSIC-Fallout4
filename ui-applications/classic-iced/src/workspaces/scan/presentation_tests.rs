use std::path::PathBuf;

use classic_scan_presentation::{DisplayLine, DisplaySegment, DisplaySeverity};
use iced_test::Simulator;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
enum TestMsg {
    Open(PathBuf),
    Copy(String, String),
}

#[test]
fn severity_color_maps_all_five_severities_to_distinct_palette_colors() {
    let colors = [
        severity_color(DisplaySeverity::Info),
        severity_color(DisplaySeverity::Notice),
        severity_color(DisplaySeverity::Warning),
        severity_color(DisplaySeverity::Failure),
        severity_color(DisplaySeverity::Success),
    ];
    for (i, a) in colors.iter().enumerate() {
        for (j, b) in colors.iter().enumerate() {
            if i != j {
                assert_ne!(a, b, "severities {i} and {j} must map to distinct colors");
            }
        }
    }
}

#[test]
fn view_display_lines_renders_plain_and_path_segments_skipping_empty_payloads() {
    let path = PathBuf::from(r"C:\Logs\crash-1.log");
    let lines = vec![
        DisplayLine {
            severity: DisplaySeverity::Info,
            segments: vec![
                DisplaySegment::Text(""),
                DisplaySegment::Label("completed"),
                DisplaySegment::Emphasis(String::new()),
                DisplaySegment::Count {
                    value: 1,
                    noun: "log",
                },
                DisplaySegment::Text(""),
            ],
        },
        DisplayLine {
            severity: DisplaySeverity::Warning,
            segments: vec![
                DisplaySegment::Text(""),
                DisplaySegment::Text("Processed"),
                DisplaySegment::Count {
                    value: 1,
                    noun: "crash log",
                },
                DisplaySegment::Text("at"),
                DisplaySegment::Path(path.clone()),
            ],
        },
    ];

    let view = view_display_lines(&lines, TestMsg::Open, TestMsg::Copy);
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(900.0, 200.0),
        view,
    );

    assert!(
        ui.find("completed 1 log").is_ok(),
        "non-path display line should project via core plain_text without empty-segment spaces"
    );
    assert!(
        ui.find("Processed 1 crash log at").is_ok(),
        "prefix run around a Path segment should project via core format_segments_plain"
    );
    assert!(
        ui.find(r"C:\Logs\crash-1.log").is_ok(),
        "Path segment must remain whole and clickable"
    );
    assert!(
        ui.find("Copy Path").is_ok(),
        "Path segment must pair with an inline Copy Path button"
    );
}
