use super::*;

#[test]
fn settings_section_all_matches_expected_order_and_labels() {
    let labels: Vec<&str> = SettingsSection::ALL
        .into_iter()
        .map(SettingsSection::label)
        .collect();
    assert_eq!(labels, vec!["General", "Scanning", "Paths", "Updates"]);
}

#[test]
fn shell_signal_variants_are_clone_and_eq() {
    let signal = ShellSignal::OpenSettingsSection(SettingsSection::Paths);
    assert_eq!(signal.clone(), signal);

    let copy = ShellSignal::CopyToClipboard {
        label: "Path".to_string(),
        text: "C:/report.md".to_string(),
    };
    assert_eq!(copy.clone(), copy);
}
