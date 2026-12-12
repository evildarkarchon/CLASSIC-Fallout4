use super::normalize_report_content;

#[test]
fn test_normalize_star_patterns() {
    let input = "* **SUSPECTS DETECTED!** *\nSome text after";
    let normalized = normalize_report_content(input);
    assert!(
        !normalized.starts_with("* "),
        "Should strip leading asterisk framing: {normalized:?}"
    );
    assert!(
        normalized.contains("**SUSPECTS DETECTED!**"),
        "Should preserve inner bold content: {normalized:?}"
    );
}

#[test]
fn test_normalize_preserves_real_list_items() {
    let input = "* Item one\n* Item two";
    let normalized = normalize_report_content(input);
    assert!(
        normalized.contains("* Item one"),
        "Should NOT strip real list items: {normalized:?}"
    );
}

#[test]
fn test_normalize_indented_separator() {
    let input = "    -----";
    let normalized = normalize_report_content(input);
    assert_eq!(normalized.trim(), "-----");
}

#[test]
fn test_normalize_indented_separator_trailing_whitespace() {
    let input = "    -----  ";
    let normalized = normalize_report_content(input);
    assert_eq!(normalized.trim(), "-----");
}

#[test]
fn test_normalize_thematic_break_before_heading() {
    let input = "-----\n### My Heading";
    let normalized = normalize_report_content(input);
    assert!(
        normalized.contains("-----\n\n### My Heading"),
        "Should insert blank line: {normalized:?}"
    );
}

#[test]
fn test_normalize_three_dash_before_heading() {
    let input = "---\n### My Heading";
    let normalized = normalize_report_content(input);
    assert!(
        normalized.contains("---\n\n### My Heading"),
        "Should insert blank line: {normalized:?}"
    );
}

#[test]
fn test_normalize_star_sub_items_not_stripped() {
    let input = "* - subitem here *";
    let normalized = normalize_report_content(input);
    assert!(
        normalized.contains("* - subitem here *"),
        "Should NOT strip list items with sub-items: {normalized:?}"
    );
}

#[test]
fn test_normalize_preserves_regular_content() {
    let input = "# Title\n\nSome paragraph text\n\n- Item one\n- Item two";
    let normalized = normalize_report_content(input);
    assert!(normalized.contains("# Title"));
    assert!(normalized.contains("Some paragraph text"));
    assert!(normalized.contains("- Item one"));
}

#[test]
fn empty_decorative_framing_does_not_panic() {
    assert_eq!(normalize_report_content("* *"), "* *");
}

#[test]
fn empty_input_returns_empty_string() {
    assert_eq!(normalize_report_content(""), "");
}
